//! The client: one account on one device, backed by one SQLite file.
//!
//! Locking: all state lives behind one mutex. Network calls are made without
//! holding it, so a long-poll in `sync` never blocks `send_text`. Every state
//! change happens in a SQLite transaction together with the OpenMLS writes it
//! depends on (see `provider.rs`), so a crash at any point leaves the client
//! in a state it can resume from.

use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

use messenger_protocol::{
    api::{MessageKind, NewRecoveryKeyRequest, RecoverRequest, RegisterRequest, ServerInfo, UploadKeyPackagesRequest},
    auth::{new_recovery_key_payload, recover_payload, register_payload},
    invite::normalize_invite,
    normalize_username, padding,
    v1::{
        content::Body, group_meta::Kind, receipt, text::Via, Content, Delete, Edit, GroupMeta, MemberIdentity, Poll,
        Reaction, Receipt, Text, Typing,
    },
    CONTENT_ID_LEN, MAX_TEXT_BYTES, RESERVED_USERNAMES,
};
use openmls::prelude::KeyPackage;
use openmls_basic_credential::SignatureKeyPair;
use openmls_libcrux_crypto::CryptoProvider;
use prost::Message;
use rusqlite::{Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::{
    ahead::ReadAhead,
    api::{Api, RequestSigner},
    backup, calls,
    chats::check_can_send,
    connector, disappearing, drafts,
    error::mls,
    expenses,
    group_pictures::{self, NewGroupPicture},
    info,
    keys::{self, RecoveryKey, CIPHERSUITE},
    later, mentions,
    mls::{self as group_ops, MemberInfo},
    outgoing::{self, Turns, What},
    pins, polls,
    previews::{self, NewPreview},
    provider::Provider,
    rules::{self, Act, RuleChange},
    saved,
    store::{self, conversation_kind, message_status, outbox_state, ConversationRow, NewMessage, OutboxRow},
    views::{AccountInfo, Invite, PrivacySettings, Registration},
    Error, Result,
};

/// How long a typing indicator lasts without a refresh.
pub(crate) const TYPING_TTL_MS: i64 = 6_000;
/// How long after we stopped typing that's said, if an app waits for nothing.
const TYPING_ENDS_AFTER: Duration = Duration::from_millis(300);
/// Minimum gap between two "typing" messages to the same conversation.
const TYPING_RESEND_MS: i64 = 4_000;
/// Most messages one read receipt covers.
const RECEIPT_BATCH: u32 = 200;

pub(crate) mod meta_key {
    pub const ACCOUNT_ID: &str = "account_id";
    pub const USERNAME: &str = "username";
    pub const IDENTITY_KEY: &str = "identity_key";
    pub const INTRO_INBOX: &str = "intro_inbox";
    pub const SERVER_URL: &str = "server_url";
    pub const INTRO_CURSOR: &str = "intro_cursor";
    pub const KP_CHECKED_AT: &str = "kp_checked_at";
    /// The key packages on the server say that we know chat rules.
    pub const KP_SAY_RULES: &str = "kp_say_rules";
    /// And so do our leaves in chats, or it's queued (see rules.rs).
    pub const SAID_IT_KNOWS_RULES: &str = "said_it_knows_rules";
    pub const LAST_RESORT_AT: &str = "last_resort_at";
    /// Recovery key kept until the user confirms they wrote it down.
    pub const PENDING_RECOVERY: &str = "pending_recovery";
    /// What this device knows of the chat backup (see backup.rs).
    pub const BACKUP: &str = "backup";
    /// Username of a registration that was sent but not yet confirmed.
    pub const PENDING_USERNAME: &str = "pending_username";
    /// Set once the server has deleted the account (or this device's key
    /// packages) and only the local wipe is left. Finished on the next open.
    pub const PENDING_REMOVAL: &str = "pending_removal";
    pub const READ_RECEIPTS: &str = "read_receipts";
    /// Our profile came from a version before names, and our other devices
    /// haven't been told what's in it (see profile.rs).
    pub const PROFILE_UNTOLD: &str = "profile_untold";
    /// Where this device's clock was when the app last said (an IANA name).
    pub const DEVICE_TIME_ZONE: &str = "device_time_zone";
    pub const TYPING_INDICATORS: &str = "typing_indicators";
    /// Show and make previews of links. Off unless it's there and true.
    pub const LINK_PREVIEWS: &str = "link_previews";
    /// Sites whose links open without asking, one on each line (see
    /// opening.rs).
    pub const TRUSTED_SITES: &str = "trusted_sites";
    /// The folder this device's files were in when the app last opened (see
    /// media::follow_files).
    pub const MEDIA_FOLDER: &str = "media_folder";
    /// Where pushes for this device go (JSON of the protocol's PushTarget).
    pub const PUSH_TARGET: &str = "push_target";
    /// Our wake token, shared in every conversation.
    pub const WAKE_TOKEN: &str = "wake_token";
    /// A linked device's certificate (JSON of keys::DeviceCert). Absent on an
    /// account's first device.
    pub const DEVICE_CERT: &str = "device_cert";
    /// A linked device's copy of the account key pair (TLS-serialized). On
    /// the first device the account key is the device key.
    pub const ACCOUNT_KEY: &str = "account_key";
    /// Devices we approved that still need adding to our chats (JSON list
    /// of devices::PendingDevice).
    pub const DEVICES_TO_ADD: &str = "devices_to_add";
    /// A link this (new) device is waiting for (JSON of devices::PendingLink).
    pub const PENDING_LINK: &str = "pending_link";
    /// This app takes calls, and says so in every chat.
    pub const CALLS: &str = "calls";
    /// How many wake tokens the server takes with a post, and when we asked.
    pub const MAX_WAKE: &str = "max_wake";
    pub const MAX_WAKE_AT: &str = "max_wake_at";
    /// Something that has disappeared is still in the database's log file (see
    /// disappearing.rs).
    pub const LOG_HOLDS_GONE: &str = "log_holds_gone";
    /// Since when this device rings for reminders (reminders.rs).
    pub const RINGS_SINCE: &str = "rings_since";
    /// We asked our other devices for the settings they share (settings.rs).
    pub const SETTINGS_ASKED: &str = "settings_asked";
    /// This device may have missed what the others of ours told it (JSON of
    /// sync::OutOfStep).
    pub const OUT_OF_STEP: &str = "out_of_step";
    /// Who asked to be let back into our chats, and what this device asked
    /// itself (JSON of back::State).
    pub const BACK: &str = "back";
    /// Invitations that wait for what's in the chat they're to (JSON, see
    /// inviters.rs).
    pub const HELD_INVITATIONS: &str = "held_invitations";
    /// A connector's own: what it asked for and waits on, and its connection
    /// once it has one (JSON; see connector.rs).
    pub const CONNECT_REQUEST: &str = "connect_request";
    pub const CONNECTION: &str = "connection";
    /// `connector_leaves` covers the chats from before there was such a table.
    pub const CONNECTOR_LEAVES_NOTED: &str = "connector_leaves_noted";
}

#[derive(Debug, Clone)]
pub(crate) struct Account {
    pub account_id: Vec<u8>,
    pub username: String,
    pub intro_inbox: Vec<u8>,
    /// Set on a linked device: the account key's certificate for it.
    pub device: Option<keys::DeviceCert>,
}

impl Account {
    /// The device id requests carry: empty on the first device, whose
    /// requests the account key signs.
    pub fn device_id(&self) -> &[u8] {
        self.device.as_ref().map(|d| d.device_id.as_slice()).unwrap_or(&[])
    }

    /// The account key, which vouches for every device; `own_key` is this
    /// device's.
    pub fn account_key<'a>(&'a self, own_key: &'a [u8]) -> &'a [u8] {
        self.device.as_ref().map_or(own_key, |d| d.account_key.as_slice())
    }
}

pub(crate) struct State {
    pub conn: Connection,
    pub account: Option<Account>,
    pub signer: Option<Arc<SignatureKeyPair>>,
    /// After `conn`, so that it's dropped after it.
    pub ahead: Option<ReadAhead>,
}

impl State {
    /// Whether this is a connector, not one of our devices (see
    /// connector.rs).
    pub fn is_connector(&self) -> bool {
        let device = self.account.as_ref().and_then(|a| a.device.as_ref());
        device.zip(self.signer.as_ref()).is_some_and(|(d, own)| d.device_id == keys::connector_id(own.public()))
    }
}

/// Everything a state change needs, valid for one transaction.
pub(crate) struct Ctx<'a> {
    pub conn: &'a Connection,
    pub provider: &'a Provider<'a>,
    pub signer: &'a SignatureKeyPair,
    pub account: &'a Account,
    pub fault: Option<&'a str>,
    /// The time for calls: they ring, and change keys, by the clock.
    pub now: i64,
}

impl Ctx<'_> {
    /// Whether a member is ours: one of our devices, or a connector we let
    /// in. Anyone can write our account's id in a credential; only our
    /// account key can vouch for a device.
    pub fn is_ours(&self, identity: &MemberIdentity, signature_key: &[u8]) -> bool {
        identity.account_id == self.account.account_id
            && keys::member_is_valid(identity, signature_key)
            && keys::account_key_of(identity, signature_key) == self.account.account_key(self.signer.public())
    }

    /// Whether a member is one of our own devices, which can tell this one
    /// what to do. A connector can't.
    pub fn is_our_device(&self, identity: &MemberIdentity, signature_key: &[u8]) -> bool {
        self.is_ours(identity, signature_key) && !keys::is_connector(identity, signature_key)
    }

    /// Whether this client is a connector itself.
    pub fn is_connector(&self) -> bool {
        self.account.device.as_ref().is_some_and(|d| d.device_id == keys::connector_id(self.signer.public()))
    }
}

/// A group change that is retried in the next epoch if another member's
/// commit wins the race.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) enum Op {
    Add {
        members: Vec<Invitee>,
    },
    /// The same where some of them are in the chat already, by account keys
    /// from before they used their recovery key. Those devices go in the same
    /// step. They're named here because whoever comes in with other keys after
    /// we asked is newer than what we know.
    AddAgain {
        members: Vec<Invitee>,
        old_keys: BTreeSet<Vec<u8>>,
    },
    Remove {
        account_ids: Vec<Vec<u8>>,
    },
    /// Leave the group: a proposal to remove ourselves, which another member
    /// commits. Proposed again in each new epoch until that commit arrives.
    Leave,
    /// Commit the proposals we've stored (other members leaving).
    CommitProposals,
    /// Let one of our devices into the chat that ought to be in it: in place
    /// of its old self, if that still has the key `place` names, or anew if
    /// it isn't there at all (see back.rs).
    LetBack {
        device: Invitee,
        place: Option<String>,
    },
    /// Take these devices (by their keys) out of the group: one of ours
    /// that was removed.
    RemoveDevices {
        device_keys: Vec<Vec<u8>>,
    },
    /// Give the group a new name (the rest stays).
    Rename {
        title: String,
    },
    /// Give the group another colour, and unless it's `None` another
    /// picture (the protocol's `GroupPicture`).
    Look {
        colour: String,
        picture: Option<Vec<u8>>,
    },
    /// The group's photo went up again: say where it is now, unless the
    /// group has another picture by then.
    RenewPhoto {
        picture: Vec<u8>,
    },
    /// Give a call new keys, if it's still in this epoch.
    Rekey {
        epoch: u64,
    },
    /// Change one of a chat's rules.
    Rules {
        change: RuleChange,
    },
    /// Tell the others what this device's app knows by now.
    Refresh,
}

/// The colours a group can be made in.
pub const GROUP_COLOURS: [&str; 6] = ["rose", "blue", "green", "marigold", "lilac", "graphite"];

fn check_group_title(title: &str) -> Result<&str> {
    let title = title.trim();
    if title.is_empty() || title.len() > 128 {
        return Err(Error::InvalidInput("group names are 1 to 128 characters".into()));
    }
    Ok(title)
}

pub(crate) fn check_group_colour(colour: &str) -> Result<&str> {
    if colour.is_empty() || GROUP_COLOURS.contains(&colour) {
        Ok(colour)
    } else {
        Err(Error::InvalidInput(format!("unknown group colour {colour}")))
    }
}

/// `Op::Leave` as stored in the ops table, for lookups in SQL.
pub(crate) const LEAVE_OP: &str = "\"Leave\"";
/// `Op::CommitProposals` as stored in the ops table.
pub(crate) const COMMIT_PROPOSALS_OP: &str = "\"CommitProposals\"";
/// `Op::Refresh` as stored in the ops table.
pub(crate) const REFRESH_OP: &str = "\"Refresh\"";

/// Typing indicators: who is typing where, and when we last said we were.
/// Kept in memory only.
#[derive(Default)]
pub(crate) struct TypingState {
    /// (conversation, sender account) → (username, expires at, ms)
    pub incoming: HashMap<(Vec<u8>, Vec<u8>), (String, i64)>,
    /// conversation → when we last sent "typing"
    pub sent: HashMap<Vec<u8>, i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Invitee {
    pub username: String,
    pub account_id: Vec<u8>,
    /// The account key.
    pub identity_key: Vec<u8>,
    /// This device's invitation inbox.
    pub intro_inbox: Vec<u8>,
    pub key_package: Vec<u8>,
    /// This device's own key; the account key for a first device (and for
    /// ops stored before devices).
    #[serde(default)]
    pub device_key: Vec<u8>,
}

impl Invitee {
    pub fn device_key(&self) -> &[u8] {
        if self.device_key.is_empty() {
            &self.identity_key
        } else {
            &self.device_key
        }
    }

    /// Whether a device in a chat is this person's from before they had to use
    /// their recovery key. It may be in anyone's hands.
    pub fn has_new_keys_since(&self, member: &MemberInfo) -> bool {
        member.identity.account_id == self.account_id && member.account_key() != self.identity_key
    }

    /// Its key package, if it's really this device's.
    pub fn checked(&self, crypto: &CryptoProvider) -> Result<KeyPackage> {
        let Self { username, account_id, identity_key, key_package, .. } = self;
        group_ops::check_key_package(crypto, key_package, account_id, username, identity_key, self.device_key())
    }
}

pub struct Client {
    pub(crate) state: Mutex<State>,
    /// Whoever waits for the state holds this. A mutex goes back to the thread
    /// that just had it, so someone opening a chat would wait for as long as a
    /// sync goes on.
    next: Mutex<()>,
    pub(crate) api: Api,
    pub(crate) crypto: CryptoProvider,
    pub(crate) fault: Mutex<Option<String>>,
    /// Set once an injected fault fires: like a crashed process, the client
    /// refuses all further work until it is reopened.
    pub(crate) crashed: Mutex<Option<String>>,
    pub(crate) typing: Mutex<TypingState>,
    /// Files being uploaded or fetched right now.
    pub(crate) transfers: Mutex<crate::media::Transfers>,
    /// Held while a chat backup is made or brought back: one at a time.
    pub(crate) backing_up: Mutex<()>,
    pub(crate) data_dir: PathBuf,
    /// The database's key, if it's encrypted; a wipe makes the new one with it.
    db_key: Option<Vec<u8>>,
    /// How far ahead tests have moved the clock, in ms.
    clock_ahead: AtomicI64,
    /// When this device last had everything there was; 0 before it has once.
    caught_up_at: AtomicI64,
    /// Until when invitations wait, as the server couldn't say who one is
    /// from (see inviters.rs).
    pub(crate) invitations_wait: AtomicI64,
    /// Whether it tells chats that it knows their rules.
    knows_rules: AtomicBool,
    /// Chats in which messages disappeared since the app last heard of that.
    pub(crate) lost_messages: Mutex<BTreeSet<Vec<u8>>>,
    /// The app sends what people do itself (see [`Client::leave_sending`]).
    leaves_sending: AtomicBool,
    pub(crate) turns: Turns,
    /// Something went out, or can't, that the app shows, since
    /// [`Client::send_queued`] last said so.
    pub(crate) shows_news: AtomicBool,
}

const DB_FILE: &str = "messenger.db";

impl Client {
    /// Opens (or creates) the client stored in `data_dir`. `server_url` is
    /// used until an account is registered; after that the stored one wins.
    pub fn open(data_dir: impl AsRef<Path>, server_url: &str) -> Result<Self> {
        Self::open_with_key(data_dir, server_url, None)
    }

    /// Like [`Self::open`], with the database encrypted (SQLCipher) with
    /// `db_key`, 32 bytes the app keeps in the Keychain or the Android
    /// Keystore. A database from before it was encrypted is encrypted first.
    pub fn open_with_key(data_dir: impl AsRef<Path>, server_url: &str, db_key: Option<&[u8]>) -> Result<Self> {
        let dir = data_dir.as_ref();
        std::fs::create_dir_all(dir).map_err(|e| Error::Storage(format!("create {}: {e}", dir.display())))?;
        let mut ahead = ReadAhead::of(&dir.join(DB_FILE));
        let mut conn = store::open_with_key(&dir.join(DB_FILE), db_key)?;
        if store::meta_get(&conn, meta_key::PENDING_REMOVAL)?.is_some() {
            // The server side of a deletion or sign-out went through, then the
            // app stopped before the local wipe.
            conn = wipe_database(conn, dir, db_key)?;
            ahead = None;
        }
        sweep_history_leftovers(dir);
        if let Err(e) = crate::media::follow_files(&mut conn, dir) {
            log::warn!("finding this device's files: {e}");
        }
        if let Err(e) = crate::profile::adopt_old_profiles(&mut conn, dir) {
            log::warn!("moving profiles: {e}");
        }
        let crypto = CryptoProvider::new().map_err(mls)?;
        let url = store::meta_get_string(&conn, meta_key::SERVER_URL)?.unwrap_or_else(|| server_url.to_string());
        let (account, signer) = load_account(&conn, &crypto)?;
        let client = Self {
            state: Mutex::new(State { conn, account, signer: signer.map(Arc::new), ahead }),
            next: Mutex::new(()),
            api: Api::new(&url),
            crypto,
            fault: Mutex::new(None),
            crashed: Mutex::new(None),
            typing: Mutex::new(TypingState::default()),
            transfers: Mutex::new(Default::default()),
            backing_up: Mutex::new(()),
            data_dir: dir.to_path_buf(),
            db_key: db_key.map(<[u8]>::to_vec),
            clock_ahead: AtomicI64::new(0),
            caught_up_at: AtomicI64::new(0),
            invitations_wait: AtomicI64::new(0),
            knows_rules: AtomicBool::new(rules::READY || tries_rules()),
            lost_messages: Mutex::default(),
            leaves_sending: AtomicBool::new(false),
            turns: Turns::default(),
            shows_news: AtomicBool::new(false),
        };
        // Before anything is shown.
        client.let_due_messages_go();
        Ok(client)
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, State>> {
        let _next = self.next.lock().map_err(|_| Error::Internal("state lock poisoned".into()))?;
        self.state.lock().map_err(|_| Error::Internal("state lock poisoned".into()))
    }

    /// Makes the next pass through checkpoint `name` fail (tests only).
    #[cfg(feature = "fault-injection")]
    pub fn inject_fault(&self, name: Option<&str>) {
        *self.fault.lock().unwrap() = name.map(str::to_string);
    }

    /// Moves the clock ahead, for calls and whatever else waits for its time
    /// (tests only).
    #[cfg(feature = "fault-injection")]
    pub fn skip_time(&self, ms: i64) {
        self.clock_ahead.fetch_add(ms, Ordering::Relaxed);
    }

    /// Plays an app that knows chat rules, or one from before them (tests
    /// only).
    #[cfg(feature = "fault-injection")]
    pub fn play_knowing_rules(&self, knows: bool) {
        self.knows_rules.store(knows, Ordering::Relaxed);
    }

    pub(crate) fn knows_rules(&self) -> bool {
        self.knows_rules.load(Ordering::Relaxed)
    }

    /// The time, as tests may have moved it.
    pub(crate) fn now(&self) -> i64 {
        store::now_ms() + self.clock_ahead.load(Ordering::Relaxed)
    }

    /// This device has fetched everything there is.
    pub(crate) fn note_caught_up(&self) {
        self.caught_up_at.store(self.now(), Ordering::Relaxed);
    }

    pub(crate) fn caught_up_at(&self) -> i64 {
        self.caught_up_at.load(Ordering::Relaxed)
    }

    /// Latches the client as crashed when `result` is an injected fault.
    pub(crate) fn note_fault<T>(&self, result: Result<T>) -> Result<T> {
        if let Err(Error::InjectedFault(point)) = &result {
            if let Ok(mut crashed) = self.crashed.lock() {
                crashed.get_or_insert_with(|| point.clone());
            }
        }
        result
    }

    /// Named crash point outside a transaction.
    pub(crate) fn checkpoint(&self, name: &str) -> Result<()> {
        let fault = self.fault.lock().map_err(|_| Error::Internal("fault lock".into()))?.clone();
        self.note_fault(crate::engine::checkpoint(fault.as_deref(), name))
    }

    fn check_crashed(&self) -> Result<()> {
        match self.crashed.lock().map_err(|_| Error::Internal("fault lock".into()))?.as_ref() {
            Some(point) => Err(Error::InjectedFault(point.clone())),
            None => Ok(()),
        }
    }

    /// Runs `f` in one immediate SQLite transaction with an OpenMLS provider
    /// bound to it. Any error rolls back everything `f` wrote.
    pub(crate) fn with_tx<T>(&self, f: impl FnOnce(&Ctx<'_>) -> Result<T>) -> Result<T> {
        self.check_crashed()?;
        let result = self.with_tx_inner(f);
        self.note_fault(result)
    }

    fn with_tx_inner<T>(&self, f: impl FnOnce(&Ctx<'_>) -> Result<T>) -> Result<T> {
        let fault = self.fault.lock().map_err(|_| Error::Internal("fault lock".into()))?.clone();
        let now = self.now();
        let mut guard = self.lock()?;
        let State { conn, account, signer, .. } = &mut *guard;
        let account = account.as_ref().ok_or(Error::NotRegistered)?;
        let signer = signer.as_deref().ok_or(Error::NotRegistered)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = {
            let provider = Provider::new(&self.crypto, &tx).saying(self.knows_rules());
            let ctx = Ctx { conn: &tx, provider: &provider, signer, account, fault: fault.as_deref(), now };
            f(&ctx)?
        };
        tx.commit()?;
        Ok(value)
    }

    /// Who we are, for signing requests and starting chats. A connector does
    /// neither.
    pub(crate) fn identity(&self) -> Result<(Account, Arc<SignatureKeyPair>)> {
        let state = self.lock()?;
        if state.is_connector() {
            return Err(Error::InvalidInput("a connector can't do that".into()));
        }
        match (&state.account, &state.signer) {
            (Some(account), Some(signer)) => Ok((account.clone(), signer.clone())),
            _ => Err(Error::NotRegistered),
        }
    }

    pub fn account(&self) -> Result<Option<AccountInfo>> {
        let state = self.lock()?;
        Ok(state.account.as_ref().map(|a| AccountInfo {
            account_id: hex::encode(&a.account_id),
            username: a.username.clone(),
            server_url: self.api.base_url().to_string(),
        }))
    }

    // ---- registration ----

    /// Creates an account. Returns the recovery key, which the app must show
    /// once; it stays available from [`Client::pending_recovery_key`] until
    /// [`Client::confirm_recovery_key_saved`] is called.
    pub fn register(&self, username: &str) -> Result<Registration> {
        self.register_with_invite(username, None)
    }

    /// Signs up as `username`, with an invite code when the server lets
    /// people in by invitation (see [`Self::server_info`]).
    pub fn register_with_invite(&self, username: &str, invite: Option<&str>) -> Result<Registration> {
        let username = normalize_username(username).map_err(|e| Error::InvalidInput(e.to_string()))?;
        // An older server would take it.
        if RESERVED_USERNAMES.contains(&username.as_str()) {
            return Err(Error::UsernameTaken);
        }
        // A typo is caught here, before any keys are made.
        let invite = match invite.map(str::trim).filter(|code| !code.is_empty()) {
            Some(code) => Some(normalize_invite(code).ok_or(Error::InviteInvalid)?),
            None => None,
        };

        // Reuse the keys of an earlier attempt for the same name, so a lost
        // response can be recovered from instead of burning the username.
        let (signer, recovery, intro_inbox, retrying) = {
            let state = self.lock()?;
            if let Some(account) = &state.account {
                return Err(Error::AlreadyRegistered(account.username.clone()));
            }
            let conn = &state.conn;
            let pending = store::meta_get_string(conn, meta_key::PENDING_USERNAME)?;
            let previous = match (pending, store::meta_get_string(conn, meta_key::PENDING_RECOVERY)?) {
                (Some(name), Some(recovery)) if name == username => {
                    let identity = store::meta_get(conn, meta_key::IDENTITY_KEY)?;
                    let inbox = store::meta_get(conn, meta_key::INTRO_INBOX)?;
                    let provider = Provider::new(&self.crypto, conn);
                    match (identity, inbox) {
                        (Some(identity), Some(inbox)) => SignatureKeyPair::read(
                            openmls_traits::OpenMlsProvider::storage(&provider),
                            &identity,
                            CIPHERSUITE.signature_algorithm(),
                        )
                        .map(|signer| (signer, RecoveryKey::parse(&recovery), inbox)),
                        _ => None,
                    }
                }
                _ => None,
            };
            match previous {
                Some((signer, Ok(recovery), inbox)) => (signer, recovery, inbox, true),
                _ => {
                    let signer = keys::new_signer()?;
                    let recovery = RecoveryKey::generate()?;
                    let inbox = keys::random_bytes::<32>()?.to_vec();
                    let provider = Provider::new(&self.crypto, conn);
                    signer.store(openmls_traits::OpenMlsProvider::storage(&provider)).map_err(mls)?;
                    store::meta_set(conn, meta_key::PENDING_USERNAME, username.as_bytes())?;
                    store::meta_set(conn, meta_key::PENDING_RECOVERY, recovery.display().as_bytes())?;
                    store::meta_set(conn, meta_key::IDENTITY_KEY, signer.public())?;
                    store::meta_set(conn, meta_key::INTRO_INBOX, &inbox)?;
                    (signer, recovery, inbox, false)
                }
            }
        };

        let timestamp_ms = store::now_ms() as u64;
        let payload = register_payload(&username, signer.public(), &recovery.public_key(), &intro_inbox, timestamp_ms);
        let request = RegisterRequest {
            username: username.clone(),
            identity_key: signer.public().to_vec(),
            recovery_key: recovery.public_key(),
            intro_inbox: intro_inbox.clone(),
            timestamp_ms,
            identity_signature: keys::sign(&signer, &payload)?,
            recovery_signature: recovery.sign(&payload),
            invite,
        };
        let account_id = match self.api.register(&request) {
            Ok(response) => response.account_id,
            // Our earlier attempt may have gone through; the recovery key proves it.
            Err(Error::UsernameTaken) if retrying => {
                self.recover_request(&username, &recovery, &signer, &intro_inbox).map_err(|_| Error::UsernameTaken)?
            }
            Err(e) => return Err(e),
        };

        let account = Account { account_id, username, intro_inbox, device: None };
        {
            let mut state = self.lock()?;
            let conn = &state.conn;
            store::meta_set(conn, meta_key::ACCOUNT_ID, &account.account_id)?;
            store::meta_set(conn, meta_key::USERNAME, account.username.as_bytes())?;
            store::meta_set(conn, meta_key::SERVER_URL, self.api.base_url().as_bytes())?;
            backup::keep_key(conn, &recovery)?;
            conn.execute("DELETE FROM meta WHERE key = ?1", [meta_key::PENDING_USERNAME])?;
            state.account = Some(account);
            state.signer = Some(Arc::new(signer));
        }
        if let Err(e) = self.top_up_key_packages(true) {
            log::warn!("key package upload failed, will retry on sync: {e}");
        }
        Ok(Registration { account: self.account()?.expect("just registered"), recovery_key: recovery.display() })
    }

    /// What the server asks of people signing up. Works before signing up.
    pub fn server_info(&self) -> Result<ServerInfo> {
        self.api.server_info()
    }

    /// A new invite code for someone to sign up with. It works once, for a
    /// week; an account can have 10 waiting at a time.
    pub fn create_invite(&self) -> Result<Invite> {
        let (account, signer) = self.identity()?;
        let sign = |payload: &[u8]| keys::sign(&signer, payload);
        let request_signer =
            RequestSigner { account_id: &account.account_id, device_id: account.device_id(), sign: &sign };
        let invite = self.api.new_invite(&request_signer)?;
        Ok(Invite { code: invite.code, expires_at_ms: invite.expires_at_ms })
    }

    pub(crate) fn recover_request(
        &self,
        username: &str,
        recovery: &RecoveryKey,
        signer: &SignatureKeyPair,
        intro_inbox: &[u8],
    ) -> Result<Vec<u8>> {
        let timestamp_ms = store::now_ms() as u64;
        let payload = recover_payload(username, signer.public(), intro_inbox, timestamp_ms);
        let request = RecoverRequest {
            username: username.to_string(),
            identity_key: signer.public().to_vec(),
            intro_inbox: intro_inbox.to_vec(),
            timestamp_ms,
            identity_signature: keys::sign(signer, &payload)?,
            recovery_signature: recovery.sign(&payload),
        };
        Ok(self.api.recover(&request)?.account_id)
    }

    /// Moves an account to this (fresh) device with its recovery key. Its
    /// chats come back if there's a backup of them (see backup.rs); contacts
    /// see a new safety number.
    pub fn recover(&self, username: &str, recovery_key: &str) -> Result<AccountInfo> {
        let username = normalize_username(username).map_err(|e| Error::InvalidInput(e.to_string()))?;
        let recovery = RecoveryKey::parse(recovery_key)?;
        if self.lock()?.account.is_some() {
            return Err(Error::InvalidInput("this device already has an account".into()));
        }
        let signer = keys::new_signer()?;
        let intro_inbox = keys::random_bytes::<32>()?.to_vec();
        let account_id = self.recover_request(&username, &recovery, &signer, &intro_inbox)?;
        {
            let mut state = self.lock()?;
            let conn = &state.conn;
            let provider = Provider::new(&self.crypto, conn);
            signer.store(openmls_traits::OpenMlsProvider::storage(&provider)).map_err(mls)?;
            store::meta_set(conn, meta_key::IDENTITY_KEY, signer.public())?;
            store::meta_set(conn, meta_key::INTRO_INBOX, &intro_inbox)?;
            store::meta_set(conn, meta_key::ACCOUNT_ID, &account_id)?;
            store::meta_set(conn, meta_key::USERNAME, username.as_bytes())?;
            store::meta_set(conn, meta_key::SERVER_URL, self.api.base_url().as_bytes())?;
            conn.execute("DELETE FROM meta WHERE key IN (?1, ?2)", [meta_key::DEVICE_CERT, meta_key::ACCOUNT_KEY])?;
            backup::look_for_one(conn, &recovery)?;
            state.account = Some(Account { account_id, username, intro_inbox, device: None });
            state.signer = Some(Arc::new(signer));
        }
        if let Err(e) = self.top_up_key_packages(true) {
            log::warn!("key package upload failed, will retry on sync: {e}");
        }
        if let Err(e) = self.restore_backup() {
            log::warn!("couldn't bring the chats back yet: {e}");
        }
        Ok(self.account()?.expect("just recovered"))
    }

    /// The recovery key from sign-up, until the user confirms they saved it.
    pub fn pending_recovery_key(&self) -> Result<Option<String>> {
        let state = self.lock()?;
        if state.account.is_none() {
            return Ok(None);
        }
        store::meta_get_string(&state.conn, meta_key::PENDING_RECOVERY)
    }

    pub fn confirm_recovery_key_saved(&self) -> Result<()> {
        let state = self.lock()?;
        state.conn.execute("DELETE FROM meta WHERE key = ?1", [meta_key::PENDING_RECOVERY])?;
        Ok(())
    }

    /// Replaces the recovery key and returns the new one. The old key stops
    /// working at once. Like the first one, the new key stays available from
    /// [`Client::pending_recovery_key`] until it is confirmed saved.
    pub fn new_recovery_key(&self) -> Result<String> {
        let (account, signer) = self.identity()?;
        let recovery = RecoveryKey::generate()?;
        let timestamp_ms = store::now_ms() as u64;
        let payload = new_recovery_key_payload(&account.account_id, &recovery.public_key(), timestamp_ms);
        let request = NewRecoveryKeyRequest {
            recovery_key: recovery.public_key(),
            timestamp_ms,
            recovery_signature: recovery.sign(&payload),
        };
        let sign = |payload: &[u8]| keys::sign(&signer, payload);
        self.api.new_recovery_key(
            &request,
            &RequestSigner { account_id: &account.account_id, device_id: account.device_id(), sign: &sign },
        )?;
        let display = recovery.display();
        let state = self.lock()?;
        store::meta_set(&state.conn, meta_key::PENDING_RECOVERY, display.as_bytes())?;
        // The server dropped the backup the old key opened: the next one is due.
        backup::keep_key(&state.conn, &recovery)?;
        Ok(display)
    }

    // ---- leaving ----

    /// Deletes the account: leaves every conversation, frees the username on
    /// the server, and erases everything on this device. Needs the server.
    pub fn delete_account(&self) -> Result<()> {
        self.remove_account(true)
    }

    /// Signs this device out: leaves every conversation, withdraws this
    /// device's invitation keys, and erases everything on this device. The
    /// account stays, and the recovery key moves it onto a device again
    /// (without the old messages). Needs the server.
    pub fn remove_from_device(&self) -> Result<()> {
        self.remove_account(false)
    }

    fn remove_account(&self, delete: bool) -> Result<()> {
        let (account, signer) = self.identity()?;
        let sign = |payload: &[u8]| keys::sign(&signer, payload);
        let request_signer =
            RequestSigner { account_id: &account.account_id, device_id: account.device_id(), sign: &sign };
        // The server goes first: if it can't be reached, nothing has changed.
        if delete {
            self.api.delete_account(&request_signer)?;
        } else {
            self.api.delete_key_packages(&request_signer)?;
            // The account stays; pushes to this device mustn't.
            if let Err(e) = self.api.delete_push(&request_signer) {
                log::info!("couldn't stop pushes to this device: {e}");
            }
        }
        // Connectors go with the last device: nobody would look after them.
        let last = delete || self.api.devices(&request_signer).is_ok_and(|list| list.devices.len() < 2);
        self.with_tx(|ctx| {
            calls::leave_all(ctx)?;
            if last {
                connector::forget_all(ctx)?;
            }
            store::meta_set(ctx.conn, meta_key::PENDING_REMOVAL, if delete { b"delete" } else { b"device" })?;
            for conv in store::conversations(ctx.conn)? {
                if conv.active {
                    queue_leave(ctx, &conv)?;
                }
            }
            Ok(())
        })?;
        // Best effort: post the leave proposals so the others can drop us.
        // Mailboxes need no account, so this works after a deletion too.
        for _ in 0..2 {
            if let Err(e) = self.sync_once(0, true) {
                log::info!("couldn't announce leaving: {e}");
                break;
            }
        }
        // Signed out with other devices still on the account: this one
        // comes off its device list.
        if !delete {
            if let Ok(list) = self.api.devices(&request_signer) {
                let this = list.devices.iter().find(|d| d.device_key == signer.public());
                if let (Some(this), true) = (this, list.devices.len() > 1) {
                    if let Err(e) = self.api.remove_device(&this.device_id, &request_signer) {
                        log::info!("couldn't take this device off the list: {e}");
                    }
                }
            }
        }
        self.erase_local_data()
    }

    /// Erases everything on this device at once: keys, chats and messages.
    /// Unlike [`Client::remove_from_device`] it doesn't touch the network or
    /// leave any chat, so it works with no connection and takes no time. The
    /// account stays on the server, and the recovery key brings it back
    /// (without the old messages); contacts then see a new safety number.
    pub fn wipe_this_device(&self) -> Result<()> {
        self.erase_local_data()
    }

    /// Wipes the database and starts over with an empty one, as on a fresh
    /// install.
    pub(crate) fn erase_local_data(&self) -> Result<()> {
        let mut state = self.lock()?;
        let conn = std::mem::replace(&mut state.conn, Connection::open_in_memory()?);
        let wiped = wipe_database(conn, &self.data_dir, self.db_key.as_deref());
        // The old file isn't gone while this has it open.
        state.ahead = None;
        state.conn = wiped?;
        state.account = None;
        state.signer = None;
        drop(state);
        if let Ok(mut typing) = self.typing.lock() {
            *typing = TypingState::default();
        }
        Ok(())
    }

    /// Leaves a conversation. Others see "you left" once one of them has
    /// processed it; until then the conversation shows as leaving and takes
    /// no new messages from us.
    pub fn leave_conversation(&self, conversation_id: &str) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        self.with_tx(|ctx| {
            let conv = store::conversation(ctx.conn, &id)?.ok_or(Error::ConversationNotFound)?;
            if !conv.active {
                return Ok(());
            }
            queue_leave(ctx, &conv)
        })?;
        self.settle_unless_left();
        Ok(())
    }

    // ---- privacy ----

    pub fn privacy_settings(&self) -> Result<PrivacySettings> {
        let state = self.lock()?;
        privacy_settings(&state.conn)
    }

    /// Read receipts and typing indicators work both ways: with one off, we
    /// neither send ours nor show other people's.
    pub fn set_privacy_settings(&self, settings: PrivacySettings) -> Result<()> {
        let state = self.lock()?;
        store::meta_set_bool(&state.conn, meta_key::READ_RECEIPTS, settings.read_receipts)?;
        store::meta_set_bool(&state.conn, meta_key::TYPING_INDICATORS, settings.typing_indicators)?;
        if !settings.read_receipts {
            state.conn.execute("DELETE FROM read_receipts", [])?;
            info::receipts_off(&state.conn)?;
        }
        drop(state);
        if !settings.typing_indicators {
            if let Ok(mut typing) = self.typing.lock() {
                *typing = TypingState::default();
            }
        }
        Ok(())
    }

    /// Tells the others whether we're typing. Call it as the draft changes;
    /// repeated calls are throttled, and a sent message clears it for them.
    pub fn set_typing(&self, conversation_id: &str, typing: bool) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        if !self.privacy_settings()?.typing_indicators {
            return Ok(());
        }
        let now = store::now_ms();
        {
            let mut state = self.typing.lock().map_err(|_| Error::Internal("typing lock".into()))?;
            match (typing, state.sent.get(&id)) {
                (true, Some(&last)) if now - last < TYPING_RESEND_MS => return Ok(()),
                (false, None) => return Ok(()),
                (true, _) => {
                    state.sent.insert(id.clone(), now);
                }
                (false, Some(_)) => {
                    state.sent.remove(&id);
                }
            }
        }
        let content = Content {
            id: keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec(),
            sent_at_ms: now as u64,
            body: Some(Body::Typing(Typing { typing })),
        };
        let queued = self.with_tx(|ctx| {
            let Some(conv) = store::conversation(ctx.conn, &id)? else { return Ok(false) };
            if !conv.active || leaving(ctx.conn, &conv.id)? {
                return Ok(false);
            }
            queue_content(ctx, &conv, &content, true)?;
            Ok(true)
        })?;
        if queued {
            // A message sent just now says it too, and needn't wait for this.
            if !typing && self.leaves_sending() {
                std::thread::sleep(TYPING_ENDS_AFTER);
            }
            // By itself: nobody but us knows if there was anything to say.
            self.send_quietly(What::In(&id));
        }
        Ok(())
    }

    /// Usernames of the people typing in a conversation right now.
    pub fn typing_users(&self, conversation_id: &str) -> Result<Vec<String>> {
        let id = self.chat_id(conversation_id)?;
        let now = store::now_ms();
        let mut state = self.typing.lock().map_err(|_| Error::Internal("typing lock".into()))?;
        state.incoming.retain(|_, (_, expires)| *expires > now);
        let mut names: Vec<String> =
            state.incoming.iter().filter(|((conv, _), _)| *conv == id).map(|(_, (name, _))| name.clone()).collect();
        names.sort();
        Ok(names)
    }

    // ---- key packages ----

    /// Tops up our key packages if it's time to. While the account is being
    /// removed they must stay gone.
    pub(crate) fn look_after_key_packages(&self) -> Result<()> {
        {
            let state = self.lock()?;
            let removing = store::meta_get(&state.conn, meta_key::PENDING_REMOVAL)?.is_some();
            if state.account.is_none() || state.is_connector() || removing {
                return Ok(());
            }
        }
        if let Err(e) = self.top_up_key_packages(false) {
            log::warn!("key package top-up failed: {e}");
        }
        Ok(())
    }

    /// Keeps enough key packages on the server for others to add us. They also
    /// say what this app knows: once it knows more, new ones go before the old.
    pub(crate) fn top_up_key_packages(&self, force: bool) -> Result<()> {
        let (account, signer) = self.identity()?;
        let now = store::now_ms() as u64;
        let (checked_at, last_resort_at, say_rules) = {
            let state = self.lock()?;
            (
                store::meta_get_u64(&state.conn, meta_key::KP_CHECKED_AT)?,
                store::meta_get_u64(&state.conn, meta_key::LAST_RESORT_AT)?,
                store::meta_get_bool(&state.conn, meta_key::KP_SAY_RULES, false)?,
            )
        };
        let outdated = self.knows_rules() && !say_rules;
        if !force && !outdated && now.saturating_sub(checked_at) < 6 * 3600 * 1000 {
            return Ok(());
        }
        let sign = |payload: &[u8]| keys::sign(&signer, payload);
        let request_signer =
            RequestSigner { account_id: &account.account_id, device_id: account.device_id(), sign: &sign };
        let count = self.api.key_package_count(&request_signer)?;
        let refresh_last_resort =
            outdated || !count.has_last_resort || now.saturating_sub(last_resort_at) > 14 * 24 * 3600 * 1000;
        let missing = keys::KEY_PACKAGE_TARGET.saturating_sub(if outdated { 0 } else { count.count as usize });
        if count.count >= keys::KEY_PACKAGE_LOW_WATER && !refresh_last_resort {
            self.with_tx(|ctx| store::meta_set_u64(ctx.conn, meta_key::KP_CHECKED_AT, now))?;
            return Ok(());
        }
        let (key_packages, last_resort) = self.with_tx(|ctx| {
            let credential = keys::credential(
                &ctx.account.account_id,
                &ctx.account.username,
                ctx.signer,
                ctx.account.device.as_ref(),
            );
            keys::generate_key_packages(ctx.provider, ctx.signer, &credential, missing, refresh_last_resort)
        })?;
        self.api.upload_key_packages(&UploadKeyPackagesRequest { key_packages, last_resort }, &request_signer)?;
        self.with_tx(|ctx| {
            store::meta_set_u64(ctx.conn, meta_key::KP_CHECKED_AT, now)?;
            if refresh_last_resort {
                store::meta_set_u64(ctx.conn, meta_key::LAST_RESORT_AT, now)?;
            }
            if outdated {
                store::meta_set_bool(ctx.conn, meta_key::KP_SAY_RULES, true)?;
            }
            Ok(())
        })
    }

    // ---- conversations ----

    /// Looks a user up and claims a key package for each of their devices
    /// (just one, from a server before linked devices). A device whose key
    /// package is too old is left out if another of theirs can come.
    pub(crate) fn invitees(&self, username: &str) -> Result<Vec<Invitee>> {
        // Neither needs the other's answer, and each takes a trip to the server.
        let (entry, claimed) = std::thread::scope(|s| {
            let entry = s.spawn(|| self.api.directory(username));
            let claimed = self.api.claim_device_key_packages(username);
            (entry.join(), claimed)
        });
        let entry = entry.map_err(|_| Error::Internal("looking someone up stopped".into()))??;
        let claimed = match claimed {
            Ok(devices) => devices.devices.into_iter().map(|d| (d.device, d.key_package)).collect::<Vec<_>>(),
            // A server from before linked devices: one key package, for the
            // account's one device.
            Err(Error::Server { status: 404 | 405, .. }) => {
                let key_package = self.api.claim_key_package(username)?;
                let device = messenger_protocol::api::DeviceInfo {
                    device_id: Vec::new(),
                    device_key: entry.identity_key.clone(),
                    certificate: Vec::new(),
                    intro_inbox: entry.intro_inbox.clone(),
                    name: String::new(),
                    added_at_ms: 0,
                    last_seen_ms: 0,
                };
                vec![(device, key_package)]
            }
            Err(e) => return Err(e),
        };
        let current: Vec<_> =
            claimed.into_iter().filter(|(_, package)| !group_ops::has_expired(&self.crypto, package)).collect();
        if current.is_empty() {
            return Err(Error::NoKeyPackages(username.to_string()));
        }
        current
            .into_iter()
            .map(|(device, key_package)| {
                let invitee = Invitee {
                    username: entry.username.clone(),
                    account_id: entry.account_id.clone(),
                    identity_key: entry.identity_key.clone(),
                    intro_inbox: device.intro_inbox,
                    key_package,
                    device_key: device.device_key,
                };
                invitee.checked(&self.crypto)?;
                Ok(invitee)
            })
            .collect()
    }

    /// The same for several people, a few at a time.
    fn invitees_of_all(&self, usernames: &[String]) -> Result<Vec<Invitee>> {
        let mut invitees = Vec::new();
        for some in usernames.chunks(8) {
            let found: Vec<_> = std::thread::scope(|s| {
                let asked: Vec<_> = some.iter().map(|name| s.spawn(|| self.invitees(name))).collect();
                asked.into_iter().map(|one| one.join()).collect()
            });
            for one in found {
                invitees.extend(one.map_err(|_| Error::Internal("looking someone up stopped".into()))??);
            }
        }
        Ok(invitees)
    }

    /// Our own other devices, to bring into a chat we start: one key package
    /// each, claimed only if we have more than this device.
    fn own_other_devices(&self) -> Result<Vec<Invitee>> {
        let (account, signer) = self.identity()?;
        let devices = match self.api.directory_devices(&account.username) {
            Ok(list) => list.devices,
            Err(Error::Server { status: 404 | 405, .. }) => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        if devices.len() < 2 {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for device in devices.into_iter().filter(|d| d.device_key != signer.public()) {
            match self.device_invitee(&account.username, &device) {
                Ok(invitee) => out.push(invitee),
                // That device can join later, when it has key packages.
                Err(e) => log::warn!("can't bring one of our devices into the chat yet: {e}"),
            }
        }
        Ok(out)
    }

    /// One device of `username`, with a key package claimed for it.
    pub(crate) fn device_invitee(
        &self,
        username: &str,
        device: &messenger_protocol::api::DeviceInfo,
    ) -> Result<Invitee> {
        let entry = self.api.directory(username)?;
        let key_package = self.api.claim_device_key_package(username, &device.device_id)?;
        if group_ops::has_expired(&self.crypto, &key_package) {
            return Err(Error::NoKeyPackages(username.to_string()));
        }
        group_ops::check_key_package(
            &self.crypto,
            &key_package,
            &entry.account_id,
            &entry.username,
            &entry.identity_key,
            &device.device_key,
        )?;
        Ok(Invitee {
            username: entry.username,
            account_id: entry.account_id,
            identity_key: entry.identity_key,
            intro_inbox: device.intro_inbox.clone(),
            key_package,
            device_key: device.device_key.clone(),
        })
    }

    /// Opens the 1:1 chat with `username`, creating it if needed. Returns the
    /// conversation id.
    pub fn start_direct_chat(&self, username: &str) -> Result<String> {
        let username = normalize_username(username).map_err(|e| Error::InvalidInput(e.to_string()))?;
        let (account, _) = self.identity()?;
        if username == account.username {
            return Err(Error::InvalidInput("that's you".into()));
        }
        let going = |ended: bool| -> Result<Option<Vec<u8>>> {
            let state = self.lock()?;
            for chat in store::unmerged_directs_with(&state.conn, &username)? {
                if leaving(&state.conn, &chat.id)? == ended {
                    return Ok(Some(chat.id));
                }
            }
            Ok(None)
        };
        if let Some(existing) = going(false)? {
            return Ok(hex::encode(existing));
        }
        // They may have started one with us that's waiting to be fetched. We
        // ask for what a new one needs meanwhile: both take a while.
        let found = std::thread::scope(|s| {
            s.spawn(|| self.settle());
            self.for_a_chat_with(&username)
        });
        if let Some(existing) = going(false)? {
            return Ok(hex::encode(existing));
        }
        // We may have ended one, and none of their devices has seen that yet.
        self.new_direct_chat(&username, going(true)?, found?)
    }

    /// Whom to bring into a new 1:1 chat: the devices of `peer`, then our
    /// other ones.
    fn for_a_chat_with(&self, peer: &str) -> Result<Vec<Invitee>> {
        let (theirs, ours) = std::thread::scope(|s| {
            let ours = s.spawn(|| self.own_other_devices());
            (self.invitees(peer), ours.join())
        });
        let mut invitees = theirs?;
        invitees.extend(ours.map_err(|_| Error::Internal("looking up our devices stopped".into()))??);
        Ok(invitees)
    }

    /// Makes a 1:1 chat, in place of `old` if there is one: that's over here,
    /// and `peer`'s devices and our others fold it into the new one when they
    /// see that. `invitees` come from [`Self::for_a_chat_with`].
    fn new_direct_chat(&self, peer: &str, old: Option<Vec<u8>>, invitees: Vec<Invitee>) -> Result<String> {
        let their_key = invitees.first().map(|i| i.identity_key.clone());
        let id = self.with_tx(|ctx| {
            let mut meta = GroupMeta { kind: Kind::Direct as i32, made_at_ms: ctx.now, ..GroupMeta::default() };
            if let Some(old) = &old {
                // It's over already if this was asked for twice at once.
                if !store::conversation(ctx.conn, old)?.is_some_and(|c| c.active) {
                    return Err(Error::ConversationNotFound);
                }
                (meta.replaces, meta.was_ended) = (old.clone(), leaving(ctx.conn, old)?);
            }
            let id = create(ctx, &meta, Some(peer), invitees)?;
            if let Some(old) = &old {
                let goes_on = !meta.was_ended && store::peer_key(ctx.conn, old)? == their_key;
                connector::chat_moved(ctx, old, &id, goes_on)?;
                store::end_conversation_locally(ctx.conn, old)?;
            }
            // A chat that ended before carries on in this one.
            disappearing::carry_on(ctx, peer, &id, true)?;
            Ok(id)
        })?;
        self.settle_unless_left();
        // If theirs crossed ours, the two were merged: this is the one kept.
        Ok(hex::encode(store::resolve_merged(&self.lock()?.conn, &id)?))
    }

    /// Starts a 1:1 chat again after this device fell behind in it, or that
    /// came back from a backup (see `fell_behind` and `restored` on the chat):
    /// a new chat with the same person, carrying on from the old one, which
    /// their devices fold into the new one when they see it. Returns the new
    /// chat's id.
    pub fn start_over(&self, conversation_id: &str) -> Result<String> {
        let id = self.chat_id(conversation_id)?;
        let peer = {
            let state = self.lock()?;
            let conv = store::conversation(&state.conn, &id)?.ok_or(Error::ConversationNotFound)?;
            if let (true, Some(peer)) = (backup::waits_to_go_on(&state.conn, &conv)?, &conv.peer_username) {
                let peer = peer.clone();
                drop(state);
                // The old one folds into the new.
                return self.start_direct_chat(&peer);
            }
            if conv.kind != conversation_kind::DIRECT || !store::fell_behind(&state.conn, &id)? {
                return Err(Error::InvalidInput(
                    "only a 1:1 chat this device fell behind in can be started again".into(),
                ));
            }
            conv.peer_username.ok_or(Error::ConversationNotFound)?
        };
        self.new_direct_chat(&peer, Some(id), self.for_a_chat_with(&peer)?)
    }

    /// Creates a group with the given members, in one of [`GROUP_COLOURS`]
    /// (or none). Returns the conversation id.
    pub fn create_group(&self, title: &str, usernames: &[String], colour: &str) -> Result<String> {
        self.create_group_with(title, usernames, colour, NewGroupPicture::Initials)
    }

    /// Like [`Client::create_group`], with a picture from the start.
    pub fn create_group_with(
        &self,
        title: &str,
        usernames: &[String],
        colour: &str,
        picture: NewGroupPicture,
    ) -> Result<String> {
        let title = check_group_title(title)?.to_string();
        let colour = check_group_colour(colour)?.to_string();
        let (account, _) = self.identity()?;
        let mut others = dedupe_usernames(usernames)?;
        others.retain(|name| *name != account.username);
        let mut invitees = self.invitees_of_all(&others)?;
        invitees.extend(self.own_other_devices()?);
        let picture = self.new_group_picture(&picture)?;
        let meta = GroupMeta { kind: Kind::Group as i32, title, colour, picture, ..GroupMeta::default() };
        let id = self.create_conversation(meta, None, invitees)?;
        self.settle_unless_left();
        Ok(hex::encode(id))
    }

    /// Renames a group, if its rules let us. Everyone in it sees the new name
    /// once the change is committed.
    pub fn rename_group(&self, conversation_id: &str, title: &str) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        let title = check_group_title(title)?.to_string();
        self.with_tx(|ctx| {
            let conv = store::conversation(ctx.conn, &id)?.ok_or(Error::ConversationNotFound)?;
            if !conv.active {
                return Err(Error::NotAMember);
            }
            if conv.kind != conversation_kind::GROUP {
                return Err(Error::InvalidInput("only groups have names".into()));
            }
            rules::check(ctx, &id, Act::Edit)?;
            store::insert_op(ctx.conn, &id, &serde_json::to_string(&Op::Rename { title })?)?;
            Ok(())
        })?;
        self.settle();
        Ok(())
    }

    /// Makes a chat, or our devices' group, of the kind `meta` says.
    pub(crate) fn create_conversation(
        &self,
        meta: GroupMeta,
        peer: Option<&str>,
        invitees: Vec<Invitee>,
    ) -> Result<Vec<u8>> {
        self.with_tx(|ctx| create(ctx, &meta, peer, invitees))
    }

    pub fn add_members(&self, conversation_id: &str, usernames: &[String]) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        let conv = self.conversation_row(&id)?;
        if conv.kind == conversation_kind::DIRECT {
            return Err(Error::InvalidInput("start a group to chat with more people".into()));
        }
        // Before anyone's keys are taken from the server for nothing.
        self.with_tx(|ctx| rules::check(ctx, &id, Act::Add))?;
        let invitees = self.invitees_of_all(&dedupe_usernames(usernames)?)?;
        if invitees.is_empty() {
            return Ok(());
        }
        self.with_tx(|ctx| {
            rules::can_come(ctx, &id, &invitees)?;
            let there = group_ops::members(&group_ops::load_group(ctx.provider, &id)?);
            let old = there.iter().filter(|m| invitees.iter().any(|w| w.has_new_keys_since(m)));
            let old_keys: BTreeSet<_> = old.map(MemberInfo::account_key).collect();
            let op = match old_keys.is_empty() {
                true => Op::Add { members: invitees },
                false => Op::AddAgain { members: invitees, old_keys },
            };
            store::insert_op(ctx.conn, &id, &serde_json::to_string(&op)?)?;
            Ok(())
        })?;
        self.settle();
        Ok(())
    }

    pub fn remove_member(&self, conversation_id: &str, username: &str) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        let username = normalize_username(username).map_err(|e| Error::InvalidInput(e.to_string()))?;
        self.with_tx(|ctx| {
            let conv = store::conversation(ctx.conn, &id)?.ok_or(Error::ConversationNotFound)?;
            if !conv.active {
                return Err(Error::NotAMember);
            }
            if conv.kind == conversation_kind::DIRECT {
                return Err(Error::InvalidInput("can't remove people from a 1:1 chat".into()));
            }
            let group = group_ops::load_group(ctx.provider, &id)?;
            let member = group_ops::members(&group)
                .into_iter()
                .find(|m| m.identity.username == username)
                .ok_or_else(|| Error::InvalidInput(format!("{username} is not in this group")))?;
            if member.identity.account_id == ctx.account.account_id {
                return queue_leave(ctx, &conv);
            }
            rules::check(ctx, &id, Act::Remove)?;
            let op = Op::Remove { account_ids: vec![member.identity.account_id] };
            store::insert_op(ctx.conn, &id, &serde_json::to_string(&op)?)?;
            Ok(())
        })?;
        self.settle();
        Ok(())
    }

    pub(crate) fn conversation_row(&self, id: &[u8]) -> Result<ConversationRow> {
        store::conversation(&self.lock()?.conn, id)?.ok_or(Error::ConversationNotFound)
    }

    // ---- sending ----

    /// Queues a text message and tries to send it. Returns its id. Offline
    /// it stays queued, and goes out on the next successful sync.
    pub fn send(&self, conversation_id: &str, text: &str, how: &SendOptions<'_>) -> Result<String> {
        self.send_with_preview(conversation_id, text, how, None)
    }

    /// The same, with a preview of a link in it. It goes without one if the
    /// preview isn't right, or previews are off.
    pub fn send_with_preview(
        &self,
        conversation_id: &str,
        text: &str,
        how: &SendOptions<'_>,
        preview: Option<NewPreview>,
    ) -> Result<String> {
        self.send_message(conversation_id, NewText { text, preview, ..NewText::default() }, how)
    }

    /// Sends a message to the chat, maybe as a reply to `reply_to`.
    pub fn send_text(&self, conversation_id: &str, text: &str, reply_to: Option<&str>) -> Result<String> {
        self.send(conversation_id, text, &SendOptions { reply_to, ..SendOptions::default() })
    }

    /// Replies in the thread under `message_id` (or the thread it's in).
    pub fn reply_in_thread(&self, conversation_id: &str, message_id: &str, text: &str) -> Result<String> {
        self.send(conversation_id, text, &SendOptions::in_thread(message_id))
    }

    /// A forwarded copy of a text message, with the preview it had.
    pub(crate) fn send_forwarded_text(
        &self,
        conversation_id: &str,
        text: &str,
        preview: Option<NewPreview>,
    ) -> Result<String> {
        let copy = NewText { text, preview, forwarded: true, ..NewText::default() };
        self.send_message(conversation_id, copy, &SendOptions::default())
    }

    /// With a time in `how`, the message waits for it (see later.rs).
    pub(crate) fn send_message(
        &self,
        conversation_id: &str,
        new: NewText<'_>,
        how: &SendOptions<'_>,
    ) -> Result<String> {
        let text = check_text(new.text)?;
        let reply_to = how.reply_to.map(parse_id).transpose()?;
        let id = self.chat_id(conversation_id)?;
        let content_id = keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec();
        self.with_tx(|ctx| {
            let conv = active_conversation(ctx.conn, &id)?;
            check_can_send(ctx.conn, &conv)?;
            let (reply_to, thread_root) = reply_target(ctx.conn, &conv.id, reply_to.clone(), how.in_thread)?;
            if thread_root.is_none() || how.also_in_chat {
                rules::check(ctx, &conv.id, Act::Post)?;
            }
            let message = Text {
                text: text.to_string(),
                reply_to: reply_to.unwrap_or_default(),
                in_thread: thread_root.is_some(),
                also_in_chat: thread_root.is_some() && how.also_in_chat,
                poll: new.poll.clone(),
                preview: previews::to_send(ctx.conn, text, new.preview.clone())?,
                forwarded: new.forwarded,
                silent: how.silent,
                ..Text::default()
            };
            match how.at_ms {
                Some(at_ms) => later::keep(ctx, &conv, &content_id, message, at_ms)?,
                None => send_in(ctx, &conv, &content_id, message)?,
            }
            drafts::sent(ctx.conn, &conv.id, thread_root.as_deref(), text)?;
            if let Ok(mut typing) = self.typing.lock() {
                typing.sent.remove(&conv.id);
            }
            Ok(())
        })?;
        self.send_unless_left();
        Ok(hex::encode(content_id))
    }

    /// Adds a reaction, or removes ours when `emoji` is `None`.
    pub fn react(&self, conversation_id: &str, message_id: &str, emoji: Option<&str>) -> Result<()> {
        if emoji.is_some_and(|e| !is_one_emoji(e)) {
            return Err(Error::InvalidInput("reactions are one emoji".into()));
        }
        let emoji = emoji.map(plain_emoji);
        let emoji = emoji.as_deref();
        let target = parse_id(message_id)?;
        let body = Body::Reaction(Reaction {
            target: target.clone(),
            emoji: emoji.unwrap_or_default().to_string(),
            remove: emoji.is_none(),
        });
        self.send_control(conversation_id, body, |ctx, conv| {
            disappearing::check_still_here(ctx.conn, &conv.id, &target)?;
            store::set_reaction(ctx.conn, &conv.id, &target, &ctx.account.account_id, &ctx.account.username, emoji)
        })
    }

    pub fn edit_message(&self, conversation_id: &str, message_id: &str, text: &str) -> Result<()> {
        let text = check_text(text)?;
        let target = parse_id(message_id)?;
        let body = Body::Edit(Edit { target: target.clone(), text: text.to_string(), mentions: Vec::new() });
        self.send_changed(conversation_id, body, |ctx, conv, content| {
            disappearing::check_still_here(ctx.conn, &conv.id, &target)?;
            if polls::is_poll(ctx.conn, &conv.id, &target)? {
                return Err(Error::InvalidInput("a poll can't be edited: people voted on what it says".into()));
            }
            if expenses::is_one(ctx.conn, &conv.id, &target)? {
                return Err(Error::InvalidInput("change the expense itself, not its message".into()));
            }
            if !store::edit_message(ctx.conn, &conv.id, &target, &ctx.account.account_id, text)? {
                return Err(Error::InvalidInput("you can only edit your own messages".into()));
            }
            // The new text's mentions take the place of the old one's.
            let found = match store::is_forwarded_message(ctx.conn, &conv.id, &target)? {
                true => Vec::new(),
                false => mentions::in_our_text(ctx, conv, text)?,
            };
            mentions::keep(ctx.conn, &conv.id, &target, &found)?;
            previews::edited(ctx.conn, &conv.id, &target, text)?;
            pins::look_after(ctx, conv, Some(&target), true)?;
            if let Some(Body::Edit(edit)) = &mut content.body {
                edit.mentions = mentions::to_proto(&found);
            }
            Ok(())
        })
    }

    /// Deletes a message for everyone in the conversation, and its files from
    /// this device: one of ours, or anyone's if we're an admin (see
    /// `RulesView::may_delete`).
    pub fn delete_message(&self, conversation_id: &str, message_id: &str) -> Result<()> {
        let target = parse_id(message_id)?;
        let id = self.chat_id(conversation_id)?;
        {
            let state = self.lock()?;
            if store::deleted_by(&state.conn, &id, &target)? != 0 || disappearing::has_gone(&state.conn, &id, &target)?
            {
                return Ok(());
            }
        }
        let body = Body::Delete(Delete { target: target.clone() });
        let mut files = Vec::new();
        self.send_control(conversation_id, body, |ctx, conv| {
            let me = &ctx.account.account_id;
            let anyones = rules::of(ctx.conn, &conv.id)?.may_delete(me) || ctx.fault == Some(rules::BREAK_THE_RULES);
            if !store::delete_message(ctx.conn, &conv.id, &target, me, anyones)? {
                return Err(Error::InvalidInput("you can only delete your own messages".into()));
            }
            saved::deleted(ctx, &conv.id, &target)?;
            pins::look_after(ctx, conv, None, true)?;
            files = store::take_attachments(ctx.conn, &conv.id, &target)?;
            Ok(())
        })?;
        crate::media::remove_files(&files);
        Ok(())
    }

    pub(crate) fn send_control(
        &self,
        conversation_id: &str,
        body: Body,
        apply_locally: impl FnOnce(&Ctx<'_>, &ConversationRow) -> Result<()>,
    ) -> Result<()> {
        self.send_changed(conversation_id, body, |ctx, conv, _| apply_locally(ctx, conv))
    }

    /// [`Self::send_control`], for a content that's finished with what's in
    /// the chat as it's sent.
    pub(crate) fn send_changed(
        &self,
        conversation_id: &str,
        body: Body,
        apply_locally: impl FnOnce(&Ctx<'_>, &ConversationRow, &mut Content) -> Result<()>,
    ) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        let content_id = keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec();
        self.with_tx(|ctx| {
            let conv = active_conversation(ctx.conn, &id)?;
            let mut content = Content { id: content_id, sent_at_ms: store::now_ms() as u64, body: Some(body) };
            apply_locally(ctx, &conv, &mut content)?;
            queue_content(ctx, &conv, &content, false)
        })?;
        self.send_unless_left();
        Ok(())
    }

    /// Marks a conversation read, and sends a read receipt for the messages
    /// in it if read receipts are on. Replies in threads are read in their
    /// thread (see `mark_thread_read`).
    pub fn mark_read(&self, conversation_id: &str) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        let queued = self.with_tx(|ctx| {
            store::mark_read(ctx.conn, &id, None)?;
            // Read here is read on our other devices too.
            let synced = crate::sync::queue_read_sync(ctx, &id, None)?;
            let targets = store::unreceipted_incoming(ctx.conn, &id, RECEIPT_BATCH)?;
            Ok(send_receipts(ctx, &id, targets)? || synced)
        })?;
        if queued {
            self.send_unless_left();
        }
        Ok(())
    }

    /// Marks the replies in a thread read, with a read receipt for them if
    /// read receipts are on. `message_id` is the thread's first message.
    pub fn mark_thread_read(&self, conversation_id: &str, message_id: &str) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        let root = parse_id(message_id)?;
        let queued = self.with_tx(|ctx| {
            let synced = store::mark_thread_read(ctx.conn, &id, &root, None)?
                && crate::sync::queue_read_sync(ctx, &id, Some(&root))?;
            let targets = store::unreceipted_in_thread(ctx.conn, &id, &root, RECEIPT_BATCH)?;
            Ok(send_receipts(ctx, &id, targets)? || synced)
        })?;
        if queued {
            self.send_unless_left();
        }
        Ok(())
    }

    /// The chat an app means by `conversation_id`: that chat, or, if it was
    /// merged into another with the same person, that one. So a chat that's
    /// open on screen while it's merged carries on.
    pub(crate) fn chat_id(&self, conversation_id: &str) -> Result<Vec<u8>> {
        let id = parse_id(conversation_id)?;
        store::resolve_merged(&self.lock()?.conn, &id)
    }

    /// Runs the outbox and a non-waiting sync, ignoring network errors: the
    /// work is saved and the next sync picks it up.
    pub(crate) fn settle(&self) {
        if let Err(e) = self.sync_once(0, true) {
            log::info!("sync after change failed, will retry: {e}");
        }
    }

    /// With `on`, the app sends by itself, so that nothing it shows waits for
    /// that: what people do returns as soon as it's kept here, and
    /// [`Self::sync`] only takes in. After either the app calls
    /// [`Self::send_queued`] until that returns false, or [`Self::catch_up`]
    /// if something was done to a call. What needs the server's answer first
    /// (new members, a group's name) still waits.
    pub fn leave_sending(&self, on: bool) {
        self.leaves_sending.store(on, Ordering::Relaxed);
    }

    pub(crate) fn leaves_sending(&self) -> bool {
        self.leaves_sending.load(Ordering::Relaxed)
    }

    /// The device is on another network now, or back on one: connections
    /// from before aren't used any more.
    pub fn network_changed(&self) {
        self.api.forget_connections();
        self.turns.forget();
    }

    /// Sends what's queued, first what people did. Returns true once some of
    /// it went that the app shows, like a message that is now sent: show that,
    /// and call this again for the rest, until it returns false. It fails
    /// offline, and what didn't go stays queued.
    pub fn send_queued(&self) -> Result<bool> {
        self.retry_ops()?;
        if self.send_some(What::FirstOnly)? {
            return Ok(true);
        }
        // Only now: one read by now needs no word that it came.
        self.queue_confirmations()?;
        if self.send_some(What::Everything)? {
            return Ok(true);
        }
        self.look_after_key_packages()?;
        Ok(false)
    }

    /// Returns whether some of it went that the app shows.
    fn send_some(&self, what: What<'_>) -> Result<bool> {
        let sent = twice(|| self.send_out(what));
        // What did go is shown even if the rest failed: the next call fails
        // too then.
        if self.shows_news.swap(false, Ordering::Relaxed) {
            return Ok(true);
        }
        sent.map(|_| false)
    }

    /// Sends what people did, and fetches what's new without waiting for
    /// more. Offline it does nothing: the next sync sees to it.
    pub fn catch_up(&self) {
        let sent = self.retry_ops().and_then(|()| self.send_out(What::FirstOnly));
        if let Err(e @ Error::Network(_)) = sent {
            log::info!("catching up failed, will retry: {e}");
            return;
        }
        if let Err(e) = self.sync_once(0, !self.leaves_sending()) {
            log::info!("catching up failed, will retry: {e}");
        }
    }

    /// After something was done in a chat.
    pub(crate) fn send_unless_left(&self) {
        if !self.leaves_sending() {
            self.send_quietly(What::Everything);
        }
    }

    /// After something was done to a call.
    pub(crate) fn settle_unless_left(&self) {
        if !self.leaves_sending() {
            self.settle();
        }
    }

    /// Whether something is still waiting to go out.
    pub fn waiting_to_send(&self) -> Result<bool> {
        Ok(store::outbox_len(&self.lock()?.conn)? > 0)
    }

    pub(crate) fn send_quietly(&self, what: What<'_>) {
        if let Err(e) = self.send_out(what) {
            log::info!("send deferred: {e}");
        }
    }
}

/// Asks again if that failed quickly for want of a connection: one kept from
/// before may have gone stale without us noticing.
pub(crate) fn twice<T>(ask: impl Fn() -> Result<T>) -> Result<T> {
    let asked = Instant::now();
    match ask() {
        Err(Error::Network(e)) if asked.elapsed() < Duration::from_secs(5) => {
            log::info!("asking again: {e}");
            ask()
        }
        answer => answer,
    }
}

/// Whether to try chat rules out before this app is ready for them (tests
/// only).
fn tries_rules() -> bool {
    cfg!(feature = "fault-injection") && std::env::var_os("MESSENGER_RULES").is_some()
}

fn load_account(conn: &Connection, crypto: &CryptoProvider) -> Result<(Option<Account>, Option<SignatureKeyPair>)> {
    let Some(account_id) = store::meta_get(conn, meta_key::ACCOUNT_ID)? else {
        return Ok((None, None));
    };
    let username =
        store::meta_get_string(conn, meta_key::USERNAME)?.ok_or_else(|| Error::Storage("username missing".into()))?;
    let identity_key =
        store::meta_get(conn, meta_key::IDENTITY_KEY)?.ok_or_else(|| Error::Storage("identity key missing".into()))?;
    let intro_inbox =
        store::meta_get(conn, meta_key::INTRO_INBOX)?.ok_or_else(|| Error::Storage("intro inbox missing".into()))?;
    let provider = Provider::new(crypto, conn);
    let signer = SignatureKeyPair::read(
        openmls_traits::OpenMlsProvider::storage(&provider),
        &identity_key,
        CIPHERSUITE.signature_algorithm(),
    )
    .ok_or_else(|| Error::Storage("identity key pair missing".into()))?;
    let device = store::meta_get(conn, meta_key::DEVICE_CERT)?.map(|json| serde_json::from_slice(&json)).transpose()?;
    Ok((Some(Account { account_id, username, intro_inbox, device }), Some(signer)))
}

pub(crate) fn parse_id(text: &str) -> Result<Vec<u8>> {
    let bytes = hex::decode(text.trim()).map_err(|_| Error::InvalidInput(format!("not an id: {text}")))?;
    if bytes.is_empty() || bytes.len() > 64 {
        return Err(Error::InvalidInput(format!("not an id: {text}")));
    }
    Ok(bytes)
}

fn dedupe_usernames(usernames: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for name in usernames {
        let name = normalize_username(name).map_err(|e| Error::InvalidInput(format!("{name}: {e}")))?;
        if !out.contains(&name) {
            out.push(name);
        }
    }
    Ok(out)
}

pub(crate) fn active_conversation(conn: &Connection, id: &[u8]) -> Result<ConversationRow> {
    let conv = store::conversation(conn, id)?.ok_or(Error::ConversationNotFound)?;
    if store::fell_behind(conn, &conv.id)? {
        return Err(Error::FellBehind);
    }
    if !conv.active || leaving(conn, &conv.id)? {
        return Err(Error::NotAMember);
    }
    Ok(conv)
}

/// Makes a chat, and queues adding the others to it.
fn create(ctx: &Ctx<'_>, meta: &GroupMeta, peer: Option<&str>, invitees: Vec<Invitee>) -> Result<Vec<u8>> {
    let id = make_chat(ctx, meta, peer)?;
    if !invitees.is_empty() {
        store::insert_op(ctx.conn, &id, &serde_json::to_string(&Op::Add { members: invitees })?)?;
    }
    Ok(id)
}

/// Makes a chat with only this device in it.
pub(crate) fn make_chat(ctx: &Ctx<'_>, meta: &GroupMeta, peer: Option<&str>) -> Result<Vec<u8>> {
    let group = group_ops::create_group(
        ctx.provider,
        ctx.signer,
        &ctx.account.account_id,
        &ctx.account.username,
        ctx.account.device.as_ref(),
        meta,
    )?;
    let now = store::now_ms();
    let id = group.group_id().as_slice().to_vec();
    store::insert_conversation(
        ctx.conn,
        &ConversationRow {
            id: id.clone(),
            kind: match meta.kind() {
                Kind::Direct => conversation_kind::DIRECT,
                Kind::Devices => conversation_kind::DEVICES,
                _ => conversation_kind::GROUP,
            },
            title: meta.title.clone(),
            peer_username: peer.map(str::to_string),
            mailbox: group_ops::delivery_id(ctx.provider, &group)?,
            cursor: 0,
            prev_commit_seq: None,
            epoch: group.epoch().as_u64(),
            member_count: 1,
            active: true,
            unread: 0,
            created_at: now,
            updated_at: now,
        },
    )?;
    if !meta.colour.is_empty() {
        store::set_conversation_meta(ctx.conn, &id, &meta.title, &meta.colour)?;
    }
    group_pictures::keep(ctx.conn, &id, meta)?;
    expenses::starts(ctx.conn, &id)?;
    Ok(id)
}

/// Whether we've asked to leave a conversation and are waiting for it to
/// happen.
pub(crate) fn leaving(conn: &Connection, conversation_id: &[u8]) -> Result<bool> {
    store::has_open_op(conn, conversation_id, LEAVE_OP)
}

/// Queues leaving a conversation, unless already queued.
pub(crate) fn queue_leave(ctx: &Ctx<'_>, conv: &ConversationRow) -> Result<()> {
    if leaving(ctx.conn, &conv.id)? {
        return Ok(());
    }
    // Group changes we haven't made yet no longer matter. A commit already
    // in flight stays: it settles the current epoch either way.
    let stale: Vec<i64> = store::pending_ops(ctx.conn, i64::MAX)?
        .into_iter()
        .filter(|op| op.conversation_id == conv.id)
        .map(|op| op.id)
        .collect();
    store::delete_open_ops(ctx.conn, &stale)?;
    store::insert_op(ctx.conn, &conv.id, LEAVE_OP)?;
    // Nothing more goes out there, and nobody's location stays behind.
    store::delete_unsent_latest_only(ctx.conn, &conv.id, store::latest_only::LOCATION)?;
    store::delete_unsent_latest_only(ctx.conn, &conv.id, store::latest_only::WAKE)?;
    store::delete_conversation_locations(ctx.conn, &conv.id)?;
    store::delete_conversation_wake_tokens(ctx.conn, &conv.id)?;
    Ok(())
}

pub(crate) fn privacy_settings(conn: &Connection) -> Result<PrivacySettings> {
    Ok(PrivacySettings {
        read_receipts: store::meta_get_bool(conn, meta_key::READ_RECEIPTS, true)?,
        typing_indicators: store::meta_get_bool(conn, meta_key::TYPING_INDICATORS, true)?,
    })
}

/// History archives a link left behind when the app stopped halfway: sealed
/// ones are useless without the key, which was only in memory, and versions
/// before 0.1.1 also wrote the whole history out in the clear.
fn sweep_history_leftovers(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir.join(crate::media::TRANSIT_DIR)) else { return };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with("history-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Closes and deletes the database files, then opens a fresh empty database.
fn wipe_database(conn: Connection, dir: &Path, db_key: Option<&[u8]>) -> Result<Connection> {
    conn.close().map_err(|(_, e)| Error::Storage(format!("closing the database: {e}")))?;
    for name in [DB_FILE.to_string(), format!("{DB_FILE}-wal"), format!("{DB_FILE}-shm")] {
        match std::fs::remove_file(dir.join(&name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::Storage(format!("deleting {name}: {e}"))),
        }
    }
    // Photos, videos and files, sent and received.
    for folder in [crate::media::MEDIA_DIR, crate::media::TRANSIT_DIR] {
        match std::fs::remove_dir_all(dir.join(folder)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::Storage(format!("deleting {folder}: {e}"))),
        }
    }
    store::open_with_key(&dir.join(DB_FILE), db_key)
}

/// How a message is sent, besides what it says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SendOptions<'a> {
    /// The message it answers.
    pub reply_to: Option<&'a str>,
    /// In the thread under that message (or the one it's in) rather than in
    /// the chat.
    pub in_thread: bool,
    /// From there it shows in the chat too.
    pub also_in_chat: bool,
    /// Nobody's device is woken for it, and none makes a sound. It's unread
    /// like any other.
    pub silent: bool,
    /// Not now but at this time (ms since the epoch): until then it's one of
    /// `Client::later_messages`.
    pub at_ms: Option<i64>,
}

impl<'a> SendOptions<'a> {
    /// A reply in the thread under a message.
    pub fn in_thread(message_id: &'a str) -> Self {
        Self { reply_to: Some(message_id), in_thread: true, ..Self::default() }
    }
}

/// What a new message says.
#[derive(Default)]
pub(crate) struct NewText<'a> {
    pub text: &'a str,
    /// The poll that `text` writes out.
    pub poll: Option<Poll>,
    /// Of a link in the text.
    pub preview: Option<NewPreview>,
    /// A copy of a message from another chat.
    pub forwarded: bool,
}

/// A message's text without what trails it, if it can be sent.
pub(crate) fn check_text(text: &str) -> Result<&str> {
    let text = text.trim_end();
    if text.trim().is_empty() {
        return Err(Error::InvalidInput("message is empty".into()));
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(Error::InvalidInput("message is too long".into()));
    }
    Ok(text)
}

/// Puts a message of ours in a chat, and queues it to go out. `text` is all of
/// it but what depends on this moment: who it mentions, whether the chat is in
/// vanish mode, and what writes it.
pub(crate) fn send_in(ctx: &Ctx<'_>, conv: &ConversationRow, content_id: &[u8], mut text: Text) -> Result<()> {
    text.vanish = store::is_vanish(ctx.conn, &conv.id)?;
    // A forwarded copy mentions nobody: it wasn't written for them.
    let found = if text.forwarded { Vec::new() } else { mentions::in_our_text(ctx, conv, &text.text)? };
    text.mentions = mentions::to_proto(&found);
    // What a connector sends says so.
    let via = if ctx.is_connector() { Via::Claude } else { Via::Nothing };
    text.via = via.into();
    let sent_at_ms = store::now_ms();
    let reply_to = (!text.reply_to.is_empty()).then_some(text.reply_to.as_slice());
    let thread_root = reply_to.filter(|_| text.in_thread);
    if let Some(root) = thread_root {
        // One that waited for its time may find its thread gone.
        disappearing::make_place(ctx, &conv.id, root, sent_at_ms, None)?;
    }
    store::insert_message(
        ctx.conn,
        &NewMessage {
            conversation_id: &conv.id,
            content_id,
            sender_account: &ctx.account.account_id,
            sender_username: &ctx.account.username,
            outgoing: true,
            system: false,
            sent_at: sent_at_ms,
            text: &text.text,
            reply_to,
            thread_root,
            status: message_status::SENDING,
            position: None,
        },
    )?;
    mentions::keep(ctx.conn, &conv.id, content_id, &found)?;
    if let Some(poll) = &text.poll {
        polls::keep(ctx.conn, &conv.id, content_id, poll)?;
    }
    if text.also_in_chat {
        store::show_in_chat(ctx.conn, &conv.id, content_id)?;
    }
    previews::keep(ctx.conn, &conv.id, content_id, &text.text, text.preview.as_ref())?;
    if via != Via::Nothing {
        store::set_via(ctx.conn, &conv.id, content_id, via.into())?;
    }
    if text.vanish {
        store::mark_vanish_message(ctx.conn, &conv.id, content_id)?;
    }
    if text.forwarded {
        store::mark_forwarded_message(ctx.conn, &conv.id, content_id)?;
    }
    store::touch_conversation(ctx.conn, &conv.id, 0)?;
    let silent = text.silent;
    let content =
        Content { id: content_id.to_vec(), sent_at_ms: sent_at_ms.max(0) as u64, body: Some(Body::Text(text)) };
    let row = queue_content(ctx, conv, &content, false)?;
    if silent {
        return store::mark_silent(ctx.conn, &conv.id, content_id);
    }
    // A message is worth waking the others for (in a thread, the people
    // following it: see store::wake_tokens_for_message).
    store::set_outbox_notify(ctx.conn, row)
}

/// A message's `(reply_to, thread_root)`.
pub(crate) type ReplyTarget = (Option<Vec<u8>>, Option<Vec<u8>>);

/// What a message replies to, and the thread it goes in: every reply in a
/// thread names the thread's first message.
pub(crate) fn reply_target(
    conn: &Connection,
    conversation_id: &[u8],
    reply_to: Option<Vec<u8>>,
    in_thread: bool,
) -> Result<ReplyTarget> {
    match (reply_to, in_thread) {
        (Some(target), true) => match store::thread_root_of(conn, conversation_id, &target)? {
            Some(root) => Ok((Some(root.clone()), Some(root))),
            None => {
                disappearing::check_still_here(conn, conversation_id, &target)?;
                Err(Error::InvalidInput("that message isn't in this chat".into()))
            }
        },
        (reply_to, _) => Ok((reply_to, None)),
    }
}

/// Records that we've read `targets`, and tells the others if read receipts
/// are on. Returns whether a receipt was queued.
fn send_receipts(ctx: &Ctx<'_>, conversation_id: &[u8], targets: Vec<Vec<u8>>) -> Result<bool> {
    let Some(conv) = store::conversation(ctx.conn, conversation_id)? else { return Ok(false) };
    if targets.is_empty() {
        return Ok(false);
    }
    // Messages read with receipts off never get one later.
    store::set_receipt_sent(ctx.conn, conversation_id, &targets)?;
    if !conv.active || leaving(ctx.conn, &conv.id)? {
        return Ok(false);
    }
    // With receipts off, vanish-mode messages still say they were seen:
    // that's what lets the sender's copy go.
    let targets = if privacy_settings(ctx.conn)?.read_receipts {
        targets
    } else {
        store::vanish_only(ctx.conn, conversation_id, &targets)?
    };
    if targets.is_empty() {
        return Ok(false);
    }
    let content = Content {
        id: keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec(),
        sent_at_ms: store::now_ms() as u64,
        body: Some(Body::Receipt(Receipt { kind: receipt::Kind::Read as i32, targets })),
    };
    queue_content(ctx, &conv, &content, false)?;
    Ok(true)
}

/// Longest reaction, in bytes: enough for the longest emoji sequences, such
/// as a couple with two skin tones.
pub(crate) const MAX_EMOJI_BYTES: usize = 64;

/// Whether `text` is an emoji (or a short run of them), joined sequences,
/// skin tones, flags and keycaps included, rather than words: reactions
/// are emoji.
pub(crate) fn is_one_emoji(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() || text.len() > MAX_EMOJI_BYTES || chars.len() > 16 {
        return false;
    }
    let modifier = |c: char| matches!(c as u32, 0x200D | 0xFE0E | 0xFE0F | 0x20E3 | 0xE0020..=0xE007F);
    let allowed = chars.iter().enumerate().all(|(i, &c)| match c as u32 {
        // Keycap bases count only as part of a keycap.
        0x23 | 0x2A | 0x30..=0x39 => matches!(chars.get(i + 1), Some('\u{FE0F}' | '\u{20E3}')),
        0xA9
        | 0xAE
        | 0x203C
        | 0x2049
        | 0x2122
        | 0x2139
        | 0x2194..=0x21AA
        | 0x231A..=0x23FF
        | 0x24C2
        | 0x25AA..=0x27BF
        | 0x2934
        | 0x2935
        | 0x2B05..=0x2B55
        | 0x3030
        | 0x303D
        | 0x3297
        | 0x3299
        | 0x1F000..=0x1FAFF => true,
        _ => i > 0 && modifier(c),
    });
    allowed && !modifier(chars[0])
}

/// One pictograph outside the Basic Multilingual Plane with an emoji
/// variation selector, without it: 👍 and 👍 + U+FE0F are one reaction.
pub(crate) fn plain_emoji(emoji: &str) -> String {
    let mut chars = emoji.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(c), Some('\u{FE0F}'), None) if c as u32 >= 0x1F000 => c.to_string(),
        _ => emoji.to_string(),
    }
}

/// Puts content in the outbox; it is encrypted as it goes out, when the group
/// has no commit in flight (see outgoing.rs). Ephemeral content (typing) is
/// dropped rather than re-sent if it goes stale.
pub(crate) fn queue_content(ctx: &Ctx<'_>, conv: &ConversationRow, content: &Content, ephemeral: bool) -> Result<i64> {
    if ctx.is_connector() {
        connector::check_saying(ctx, conv, &content.body)?;
    }
    if matches!(content.body, Some(Body::Text(_) | Body::Typing(_))) {
        store::delete_unsent_typing(ctx.conn, &conv.id)?;
    }
    let row = store::insert_outbox(
        ctx.conn,
        &OutboxRow {
            id: 0,
            conversation_id: conv.id.clone(),
            kind: MessageKind::Application.as_i64(),
            state: outbox_state::QUEUED,
            mailbox: None,
            client_msg_id: keys::random_bytes::<16>()?.to_vec(),
            prev_commit_seq: None,
            payload: None,
            plaintext: Some(padding::pad(&content.encode_to_vec())),
            content_id: Some(content.id.clone()),
            depends_on: None,
            op_id: None,
            epoch: None,
            seq: None,
            ephemeral,
            notify: false,
            ring: false,
        },
    )?;
    let rank = outgoing::rank_of(content.body.as_ref());
    if rank != store::rank::FIRST {
        store::set_outbox_rank(ctx.conn, row, rank)?;
    }
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever waits for the state has it next, and not the thread that just
    /// had it: a sync takes it again and again.
    #[test]
    fn nobody_is_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let client = Client::open(dir.path(), "http://127.0.0.1:1").unwrap();
        let had = AtomicBool::new(false);
        let state = client.lock().unwrap();
        std::thread::scope(|s| {
            s.spawn(|| {
                let _state = client.lock().unwrap();
                had.store(true, Ordering::Relaxed);
            });
            while client.next.try_lock().is_ok() {
                std::thread::yield_now();
            }
            drop(state);
            let _again = client.lock().unwrap();
            assert!(had.load(Ordering::Relaxed));
        });
    }
}
