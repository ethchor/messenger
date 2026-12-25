//! Connectors: Claude on a computer, in the chats its person picked for it
//! (docs/TEAMS.md, "Claude's apps reading Messenger").
//!
//! A connector is a device of ours with much less to it. Our account key
//! vouches for it, so it's in a chat with keys of its own, like any device,
//! and nobody reads along who wasn't let in. But:
//! - the server isn't told: it isn't on the account's list of devices, and
//!   signs no requests;
//! - it never gets the account key, and isn't in our devices' own group;
//! - its device id is made from its key ([`keys::connector_id`]), so it can't
//!   pass for a phone or a computer.
//!
//! Connecting:
//! 1. The connector makes its keys, and leaves a request in a mailbox whose
//!    name and key come from the request's hash. The code it shows is that
//!    hash ([`Client::begin_connect`]): nobody can put another request in its
//!    place.
//! 2. One of our devices scans the code, shows who asks, and lets us pick the
//!    chats. It vouches for the connector's key, and leaves an answer that
//!    only the connector can open ([`Client::approve_connector`]).
//! 3. The connector opens it ([`Client::finish_connect`]). From then on the
//!    two sides have two mailboxes, named by a secret from the answer. The
//!    connector leaves a [`Hello`] in one: how to bring it into chats. Our
//!    devices leave a [`Note`] in the other: all it may do, each time anew.
//!
//! What we decided is kept in the settings all our devices share (see
//! settings.rs), and each of them sees to it ([`Client::tend_connectors`]):
//! it brings the connector into the chats on its list, takes it out of all
//! others, and tells it.

use std::collections::{BTreeMap, BTreeSet};

use hkdf::Hkdf;
use messenger_protocol::{
    api::{Cursor, FetchRequest, MailboxBatch, MessageKind, PostMessage},
    auth::device_certificate_payload,
    b64, padding,
    v1::{content::Body, setting::Kind},
    CLIENT_MSG_ID_LEN,
};
use openmls::prelude::KeyPackageRef;
use openmls_basic_credential::SignatureKeyPair;
use openmls_libcrux_crypto::CryptoProvider;
use openmls_traits::{
    crypto::OpenMlsCrypto,
    storage::StorageProvider as _,
    types::{AeadType, HpkeCiphertext},
    OpenMlsProvider,
};
use rusqlite::{params, Connection as Db, OptionalExtension};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tls_codec::{DeserializeBytes, Serialize as _};

use crate::{
    api::PostResult,
    client::{leaving, meta_key, parse_id, queue_leave, Account, Client, Ctx, Invitee, Op},
    devices::{key_pair_bytes, same_server},
    engine::system_message,
    error::mls,
    keys::{self, DeviceCert, CIPHERSUITE},
    mls::{self as group_ops, MemberInfo},
    names::one_line,
    provider::Provider,
    rules, settings,
    store::{self, conversation_kind, op_state, AttachmentRow, ConversationRow},
    sync::HistoryRef,
    views::{ConversationSummary, SyncReport},
    Error, Result,
};

/// What a connector's code starts with. Not what a link code does, so an app
/// from before connectors says it isn't one, instead of linking Claude as a
/// whole device.
const CODE_PREFIX: &str = "messenger-connect:";
/// The version of what the two sides send each other.
const VERSION: u32 = 1;
/// Most connectors, and most chats one may see.
pub const MAX_CONNECTORS: usize = 5;
pub const MAX_CONNECTOR_CHATS: usize = 50;
/// Longest name, in characters.
const MAX_NAME_CHARS: usize = 64;

const MINUTE_MS: i64 = 60 * 1000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;
/// A code is good for this long.
const REQUEST_TTL_MS: i64 = DAY_MS;
/// Both sides say everything again this often: well within the 30 days the
/// server keeps messages, and the 28 an invitation is good for.
const RENEW_MS: i64 = 14 * DAY_MS;
/// A connector in our chats that none of our devices has told us of goes
/// after this long. Until then, word of it may still be on its way.
const UNKNOWN_MS: i64 = DAY_MS;
/// How long to wait before trying again what failed.
const RETRY_MS: i64 = 10 * MINUTE_MS;
/// How long a connector waits to be brought into a chat before it asks.
const PATIENCE_MS: i64 = 15 * MINUTE_MS;
/// Fetch rounds per sync, as for our devices.
const MAX_ROUNDS: usize = 16;

/// Values of a `CONNECTOR_CHAT` setting: it sees what's written from now on,
/// or what was written before too.
const FROM_NOW_ON: u8 = 1;
const WITH_EARLIER: u8 = 2;

// ---- what the two sides say ----

/// What a connector asks for.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Request {
    v: u32,
    name: String,
    #[serde(with = "b64")]
    device_key: Vec<u8>,
    #[serde(with = "b64")]
    intro_inbox: Vec<u8>,
    /// The one-time key the answer is sealed to.
    #[serde(with = "b64")]
    hpke_public: Vec<u8>,
    made_at_ms: i64,
    /// Whether its app knows chat rules, and so that messages can disappear.
    /// Apps from before don't say.
    #[serde(default)]
    knows_rules: bool,
}

/// What it gets.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Answer {
    v: u32,
    #[serde(with = "b64")]
    account_id: Vec<u8>,
    username: String,
    /// The account's public key.
    #[serde(with = "b64")]
    account_key: Vec<u8>,
    #[serde(with = "b64")]
    certificate: Vec<u8>,
    /// Names the two mailboxes, and opens what's in them.
    #[serde(with = "b64")]
    secret: Vec<u8>,
    note: Note,
}

/// From our devices to a connector: all it may do. Each one takes the place
/// of the last.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Note {
    v: u32,
    /// When the last thing in it was decided. One of our devices that was
    /// away may send an older one after a newer one.
    version: i64,
    /// The chats it may see (hex).
    chats: Vec<String>,
    may_send: bool,
    /// Those in vanish mode, as it joins them: it doesn't write there.
    vanish: Vec<String>,
    /// People we blocked, as [`name_tag`]s.
    blocked: Vec<String>,
    /// It's over: it forgets everything.
    #[serde(default)]
    removed: bool,
    /// Earlier messages, for chats that come with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    history: Option<HistoryRef>,
}

/// From a connector to our devices.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Hello {
    v: u32,
    /// Its clock; a later one takes an earlier one's place.
    at_ms: i64,
    /// Brings it into a chat. It can be used more than once, so two of our
    /// devices can't use up the same one.
    #[serde(with = "b64")]
    key_package: Vec<u8>,
    /// Chats on its list it can't follow (any more).
    behind: Vec<String>,
    /// It missed what we told it.
    wants_note: bool,
    /// It was disconnected on its computer.
    #[serde(default)]
    gone: bool,
}

/// A mailbox that only those who share a secret can find and read.
#[derive(Clone)]
pub(crate) struct Channel {
    pub mailbox: Vec<u8>,
    key: [u8; 32],
}

impl Channel {
    pub fn new(secret: &[u8], name: &str) -> Self {
        let hk = Hkdf::<Sha256>::new(Some(b"messenger connector v1"), secret);
        let part = |what: &str| {
            let mut out = [0u8; 32];
            hk.expand(format!("{name} {what}").as_bytes(), &mut out).expect("32 bytes is a valid HKDF length");
            out
        };
        Self { mailbox: part("mailbox").to_vec(), key: part("key") }
    }

    pub fn seal(&self, crypto: &CryptoProvider, plain: &[u8]) -> Result<Vec<u8>> {
        let nonce = keys::random_bytes::<12>()?;
        let sealed = crypto
            .aead_encrypt(AeadType::ChaCha20Poly1305, &self.key, &padding::pad(plain), &nonce, &self.mailbox)
            .map_err(mls)?;
        Ok([&nonce[..], &sealed].concat())
    }

    fn open(&self, crypto: &CryptoProvider, payload: &[u8]) -> Option<Vec<u8>> {
        let (nonce, sealed) = payload.split_at_checked(12)?;
        let plain = crypto.aead_decrypt(AeadType::ChaCha20Poly1305, &self.key, sealed, nonce, &self.mailbox).ok()?;
        padding::unpad(&plain).ok().map(<[u8]>::to_vec)
    }

    pub fn open_json<T: DeserializeOwned>(&self, crypto: &CryptoProvider, payload: &[u8]) -> Option<T> {
        serde_json::from_slice(&self.open(crypto, payload)?).ok()
    }
}

/// The mailboxes of a request, by its hash.
fn requests(hash: &[u8]) -> Channel {
    Channel::new(hash, "request")
}

fn answers(hash: &[u8]) -> Channel {
    Channel::new(hash, "answer")
}

/// The secret of the connection a code makes. Whichever of our devices lets a
/// connector in, and however often, it's the same one, since the connector
/// takes the first answer it sees.
fn connection_secret(account_key: &SignatureKeyPair, hash: &[u8]) -> Result<Vec<u8>> {
    let hk = Hkdf::<Sha256>::new(Some(b"messenger connector v1 secret"), &key_pair_bytes(account_key)?);
    let mut secret = vec![0u8; 32];
    hk.expand(hash, &mut secret).expect("32 bytes is a valid HKDF length");
    Ok(secret)
}

/// The mailboxes of a connection, by its secret.
fn hellos(secret: &[u8]) -> Channel {
    Channel::new(secret, "hello")
}

fn notes(secret: &[u8]) -> Channel {
    Channel::new(secret, "note")
}

/// A name for the connector to recognise someone by who isn't named to it.
fn name_tag(secret: &[u8], username: &str) -> String {
    let hash = Sha256::new().chain_update(b"blocked").chain_update(secret).chain_update(username).finalize();
    hex::encode(&hash[..16])
}

/// Whether a text (from a camera, or pasted) is a connector's code.
pub fn is_connector_code(text: &str) -> bool {
    text.trim().starts_with(CODE_PREFIX)
}

/// A code's request, by its hash, and the server it's on.
fn parse_code(text: &str) -> Result<(Vec<u8>, String)> {
    let bad = || Error::InvalidInput("that isn't a code from Claude".into());
    let (hash, server) = text.trim().strip_prefix(CODE_PREFIX).and_then(|t| t.split_once(':')).ok_or_else(bad)?;
    let hash = b64::decode(hash).ok().filter(|h| h.len() == 32).ok_or_else(bad)?;
    Ok((hash, server.to_string()))
}

/// A name to show, without line breaks and what nobody would see.
fn clean_name(name: &str) -> String {
    let name: String = one_line(name).chars().take(MAX_NAME_CHARS).collect();
    if name.is_empty() {
        "Claude".into()
    } else {
        name
    }
}

impl Client {
    /// Leaves something in a mailbox that isn't a chat's.
    pub(crate) fn leave_in(&self, mailbox: &[u8], payload: Vec<u8>) -> Result<()> {
        let post = PostMessage {
            client_msg_id: keys::random_bytes::<CLIENT_MSG_ID_LEN>()?.to_vec(),
            kind: MessageKind::Application,
            prev_commit_seq: None,
            payload,
            wake: Vec::new(),
            ring: false,
        };
        match self.api.post(mailbox, &post)? {
            PostResult::Accepted(_) => Ok(()),
            PostResult::Conflict(_) => Err(Error::Internal("a chat's mailbox where there's none".into())),
        }
    }

    /// What's in such a mailbox after `after`.
    fn look_in(&self, mailbox: &[u8], after: u64) -> Result<Option<MailboxBatch>> {
        let cursors = vec![Cursor { mailbox: mailbox.to_vec(), after }];
        let response = self.api.fetch(&FetchRequest { cursors, wait_ms: 0 })?;
        Ok(response.batches.into_iter().find(|b| b.mailbox == mailbox))
    }

    fn is_connector(&self) -> Result<bool> {
        Ok(self.lock()?.is_connector())
    }
}

// ---- on our devices ----

/// A connector as one of our devices shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connector {
    pub id: String,
    pub name: String,
    /// Whether it may write, not just read.
    pub may_send: bool,
    /// The chats it may see (hex), of those on this device.
    pub chats: Vec<String>,
    pub added_at_ms: i64,
    /// It answered after we let it in. Until then its computer hasn't
    /// collected the answer yet.
    pub connected: bool,
}

/// Who asks to be let in, to show before anything is approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectRequest {
    /// What it calls itself, such as "Claude on Maya's MacBook".
    pub name: String,
    pub made_at_ms: i64,
}

/// A connector, as the settings keep it (the value of a `CONNECTOR`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Info {
    name: String,
    #[serde(with = "b64")]
    device_key: Vec<u8>,
    #[serde(with = "b64")]
    intro_inbox: Vec<u8>,
    #[serde(with = "b64")]
    secret: Vec<u8>,
    may_send: bool,
    added_at_ms: i64,
    /// What a newer app adds stays when this one changes something.
    #[serde(flatten)]
    more: serde_json::Map<String, serde_json::Value>,
}

struct Known {
    id: Vec<u8>,
    info: Info,
    /// The chats on its list, and whether it gets their earlier messages.
    chats: BTreeMap<Vec<u8>, bool>,
}

/// What this device knows of a connector besides.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// How far its hellos were read, and what the newest one says.
    read_to: u64,
    hello_at_ms: i64,
    #[serde(with = "b64")]
    key_package: Vec<u8>,
    behind: BTreeSet<String>,
    /// The hash of what we last told it, and when.
    #[serde(with = "b64")]
    told: Vec<u8>,
    told_at_ms: i64,
    /// Chats whose earlier messages it gets from this device, and when we
    /// last tried to send them.
    history: BTreeSet<String>,
    history_tried_ms: i64,
    /// It was removed on this device: its secret, to tell it so.
    #[serde(with = "b64")]
    farewell: Vec<u8>,
}

/// A connector's mailbox, and where we are in it.
pub(crate) struct ConnectorMailbox {
    pub cursor: Cursor,
    id: Vec<u8>,
    channel: Channel,
}

/// A chat on a connector's list, as the settings name it.
fn list_item(id: &[u8], chat: &[u8]) -> Vec<u8> {
    [id, chat].concat()
}

/// The connectors we let in. One from a newer app that this one can't make
/// sense of is left out, and left alone.
fn known(conn: &Db) -> Result<Vec<Known>> {
    let mut all = Vec::new();
    for id in settings::items(conn, Kind::Connector)? {
        let Ok(info) = serde_json::from_slice::<Info>(&settings::get(conn, Kind::Connector, &id)?) else { continue };
        let sound =
            id == keys::connector_id(&info.device_key) && info.secret.len() == 32 && info.intro_inbox.len() == 32;
        if sound {
            all.push(Known { id, info, chats: BTreeMap::new() });
        }
    }
    if !all.is_empty() {
        for item in settings::items(conn, Kind::ConnectorChat)? {
            if let Some(c) = all.iter_mut().find(|c| item.starts_with(&c.id)) {
                let how = settings::get(conn, Kind::ConnectorChat, &item)?;
                c.chats.insert(item[c.id.len()..].to_vec(), how == [WITH_EARLIER]);
            }
        }
    }
    Ok(all)
}

fn state(conn: &Db, id: &[u8]) -> Result<State> {
    let json: Option<Vec<u8>> = conn
        .query_row("SELECT state FROM connector_state WHERE device_id = ?1", params![id], |r| r.get(0))
        .optional()?;
    Ok(json.map(|j| serde_json::from_slice(&j)).transpose()?.unwrap_or_default())
}

fn save(conn: &Db, id: &[u8], state: &State) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO connector_state (device_id, state) VALUES (?1, ?2)",
        params![id, serde_json::to_vec(state)?],
    )?;
    Ok(())
}

/// Unsets a connector and its list. `tell` leaves word for it; one that left
/// by itself needs none.
fn forget(ctx: &Ctx<'_>, known: &Known, tell: bool) -> Result<()> {
    let mut changes = vec![(Kind::Connector, known.id.clone(), Vec::new())];
    changes.extend(known.chats.keys().map(|chat| (Kind::ConnectorChat, list_item(&known.id, chat), Vec::new())));
    settings::set_all(ctx, &changes)?;
    if tell {
        save(ctx.conn, &known.id, &State { farewell: known.info.secret.clone(), ..Default::default() })
    } else {
        ctx.conn.execute("DELETE FROM connector_state WHERE device_id = ?1", params![known.id])?;
        Ok(())
    }
}

/// Another of our devices changed a connector, which was `was` before. If it
/// removed it, this one says so to it too: the other may be switched off
/// before it can.
pub(crate) fn changed_elsewhere(ctx: &Ctx<'_>, id: &[u8], was: &[u8]) -> Result<()> {
    if was.is_empty() || !settings::get(ctx.conn, Kind::Connector, id)?.is_empty() {
        return Ok(());
    }
    match serde_json::from_slice::<Info>(was) {
        Ok(info) => save(ctx.conn, id, &State { farewell: info.secret, ..Default::default() }),
        Err(_) => Ok(()),
    }
}

/// All our connectors go: the account is, or is getting other keys.
pub(crate) fn forget_all(ctx: &Ctx<'_>) -> Result<()> {
    for connector in known(ctx.conn)? {
        forget(ctx, &connector, true)?;
    }
    Ok(())
}

/// A 1:1 chat carries on in another: so does its place on the lists, unless
/// the other person's key changed. Then it may be someone else, and we're to
/// say so again.
pub(crate) fn chat_moved(ctx: &Ctx<'_>, from: &[u8], into: &[u8], same_person: bool) -> Result<()> {
    let mut changes = Vec::new();
    for connector in known(ctx.conn)? {
        let Some(&earlier) = connector.chats.get(from) else { continue };
        changes.push((Kind::ConnectorChat, list_item(&connector.id, from), Vec::new()));
        if !same_person {
            continue;
        }
        let earlier = earlier || connector.chats.get(into) == Some(&true);
        let how = if earlier { WITH_EARLIER } else { FROM_NOW_ON };
        changes.push((Kind::ConnectorChat, list_item(&connector.id, into), vec![how]));
        if earlier {
            let mut state = state(ctx.conn, &connector.id)?;
            state.history.insert(hex::encode(into));
            save(ctx.conn, &connector.id, &state)?;
        }
    }
    settings::set_all(ctx, &changes).map(|_| ())
}

/// Notes which of our connectors are in a chat, whenever its members change.
pub(crate) fn note_leaves(ctx: &Ctx<'_>, conv: &ConversationRow, members: &[MemberInfo]) -> Result<()> {
    if ctx.is_connector() || !is_chat(conv) {
        return Ok(());
    }
    let here: Vec<&[u8]> = members
        .iter()
        .filter(|m| m.is_connector() && ctx.is_ours(&m.identity, &m.signature_key))
        .map(|m| m.signature_key.as_slice())
        .collect();
    for (key, _) in leaves(ctx.conn, &conv.id)? {
        if !here.contains(&key.as_slice()) {
            ctx.conn.execute(
                "DELETE FROM connector_leaves WHERE conversation_id = ?1 AND device_key = ?2",
                params![conv.id, key],
            )?;
        }
    }
    for key in here {
        ctx.conn.execute(
            "INSERT OR IGNORE INTO connector_leaves (conversation_id, device_key, since) VALUES (?1, ?2, ?3)",
            params![conv.id, key, ctx.now],
        )?;
    }
    Ok(())
}

/// Our connectors in a chat (their keys), and since when.
fn leaves(conn: &Db, conversation_id: &[u8]) -> Result<Vec<(Vec<u8>, i64)>> {
    let mut stmt = conn.prepare_cached("SELECT device_key, since FROM connector_leaves WHERE conversation_id = ?1")?;
    let rows = stmt.query_map(params![conversation_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn is_chat(conv: &ConversationRow) -> bool {
    matches!(conv.kind, conversation_kind::DIRECT | conversation_kind::GROUP)
}

/// Whether this device can change who's in a chat.
fn in_hand(conn: &Db, conv: &ConversationRow) -> Result<bool> {
    Ok(conv.active && is_chat(conv) && !leaving(conn, &conv.id)? && !store::fell_behind(conn, &conv.id)?)
}

/// Whether a chat is over, or locked: then it comes off every list for good.
/// One this device hasn't joined yet, or fell behind in, isn't over.
fn comes_off(conn: &Db, chat: &[u8]) -> Result<bool> {
    let Some(conv) = store::conversation(conn, chat)? else { return Ok(false) };
    let prefs = store::conversation_prefs(conn, chat)?;
    let over = if conv.active {
        prefs.hidden || leaving(conn, chat)?
    } else {
        !conv.not_joined_yet() && !store::fell_behind(conn, chat)?
    };
    Ok(over || prefs.locked)
}

/// Whether a connector's place in a chat is being changed already, or that
/// just failed.
fn busy(conn: &Db, conversation_id: &[u8], device_key: &[u8]) -> Result<bool> {
    let mut stmt = conn.prepare_cached(
        "SELECT op FROM ops WHERE conversation_id = ?1 AND (state IN (?2, ?3) OR (state = ?4 AND created_at > ?5))",
    )?;
    let recently = store::now_ms() - RETRY_MS;
    let ops = stmt
        .query_map(params![conversation_id, op_state::PENDING, op_state::COMMITTED, op_state::FAILED, recently], |r| {
            r.get::<_, String>(0)
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ops.iter().filter_map(|op| serde_json::from_str(op).ok()).any(|op| match op {
        Op::Add { members } => members.iter().any(|m| m.device_key() == device_key),
        Op::RemoveDevices { device_keys } => device_keys.iter().any(|k| k == device_key),
        _ => false,
    }))
}

/// All a connector may do, as things stand.
fn note_for(conn: &Db, connector: &Known) -> Result<Note> {
    // Taking something off the list counts as well.
    let version: Option<i64> = conn.query_row(
        "SELECT MAX(changed_at) FROM settings WHERE (kind = ?1 AND item = ?3) \
         OR (kind = ?2 AND substr(item, 1, length(?3)) = ?3)",
        params![Kind::Connector as i32, Kind::ConnectorChat as i32, connector.id],
        |r| r.get(0),
    )?;
    let mut vanish = Vec::new();
    for chat in connector.chats.keys() {
        if store::is_vanish(conn, chat)? {
            vanish.push(hex::encode(chat));
        }
    }
    let mut blocked: Vec<String> =
        store::blocked_users(conn)?.iter().map(|name| name_tag(&connector.info.secret, name)).collect();
    blocked.sort();
    Ok(Note {
        v: VERSION,
        version: version.unwrap_or(0),
        chats: connector.chats.keys().map(hex::encode).collect(),
        may_send: connector.info.may_send,
        vanish,
        blocked,
        removed: false,
        history: None,
    })
}

/// The request with this hash, among what was left in its mailbox. Anyone who
/// saw the code could leave something else there, but not with the same hash.
fn request_among<'a>(
    crypto: &CryptoProvider,
    hash: &[u8],
    left: impl IntoIterator<Item = &'a [u8]>,
) -> Option<Vec<u8>> {
    let channel = requests(hash);
    left.into_iter()
        .filter_map(|payload| channel.open(crypto, payload))
        .find(|bytes| Sha256::digest(bytes).as_slice() == hash)
}

impl Client {
    /// Who shows `code`, asking to be let in. Fails if it isn't a
    /// connector's code, or is too old.
    pub fn connector_request(&self, code: &str) -> Result<ConnectRequest> {
        let request = self.request_by(&self.check_code(code)?)?;
        Ok(ConnectRequest { name: clean_name(&request.name), made_at_ms: request.made_at_ms })
    }

    fn check_code(&self, code: &str) -> Result<Vec<u8>> {
        let (hash, server) = parse_code(code)?;
        if !same_server(&server, self.api.base_url()) {
            return Err(Error::InvalidInput("that computer uses another server".into()));
        }
        self.identity()?;
        Ok(hash)
    }

    fn request_by(&self, hash: &[u8]) -> Result<Request> {
        let old = || Error::InvalidInput("that code is too old; show a new one on the computer".into());
        let left = self.look_in(&requests(hash).mailbox, 0)?.map(|batch| batch.messages).unwrap_or_default();
        let request = request_among(&self.crypto, hash, left.iter().map(|m| m.payload.as_slice())).ok_or_else(old)?;
        let request: Request = serde_json::from_slice(&request).map_err(|_| {
            Error::InvalidInput("that computer's connector is newer than this app; update the app".into())
        })?;
        if request.v != VERSION {
            return Err(Error::InvalidInput("that computer's connector is newer than this app; update the app".into()));
        }
        if (self.now() - request.made_at_ms).abs() > REQUEST_TTL_MS {
            return Err(old());
        }
        if request.device_key.len() != 32 || request.intro_inbox.len() != 32 {
            return Err(Error::InvalidInput("that isn't a code from Claude".into()));
        }
        Ok(request)
    }

    /// The chats a connector can be given: going on, and neither locked nor
    /// in vanish mode.
    pub fn chats_for_connector(&self) -> Result<Vec<ConversationSummary>> {
        let mut chats = self.conversations()?;
        chats.retain(|c| c.active && !c.leaving && !c.locked && !c.vanish_mode && !c.fell_behind && !c.blocked);
        Ok(chats)
    }

    fn check_chats(&self, chats: &[String]) -> Result<Vec<Vec<u8>>> {
        let allowed = self.chats_for_connector()?;
        let mut ids = BTreeSet::new();
        for chat in chats {
            let id = self.chat_id(chat)?;
            if !allowed.iter().any(|c| c.id == hex::encode(&id)) {
                return Err(Error::InvalidInput("Claude can't be given that chat".into()));
            }
            ids.insert(id);
        }
        if ids.len() > MAX_CONNECTOR_CHATS {
            return Err(Error::InvalidInput(format!("Claude can be given up to {MAX_CONNECTOR_CHATS} chats")));
        }
        Ok(ids.into_iter().collect())
    }

    /// Lets in the connector showing `code`: it may see `chats`, with their
    /// earlier messages if `with_earlier`, and write in them if `may_send`.
    /// It's brought into them once its computer has the answer, with this
    /// device's next syncs. Returns its id.
    pub fn approve_connector(
        &self,
        code: &str,
        chats: &[String],
        may_send: bool,
        with_earlier: bool,
    ) -> Result<String> {
        let hash = self.check_code(code)?;
        let request = self.request_by(&hash)?;
        let chats = self.check_chats(chats)?;
        let id = keys::connector_id(&request.device_key);
        // Let in before, with the same code: this takes the place of that.
        let before = {
            let state = self.lock()?;
            let mut known = known(&state.conn)?;
            let before = known.iter().position(|k| k.id == id).map(|at| known.swap_remove(at));
            if before.is_none() && known.len() >= MAX_CONNECTORS {
                return Err(Error::InvalidInput(format!(
                    "you can connect up to {MAX_CONNECTORS} computers; remove one first"
                )));
            }
            before
        };
        let (account, _) = self.identity()?;
        let account_key = self.account_signer()?;
        let payload = device_certificate_payload(&account.account_id, &id, &request.device_key, &request.intro_inbox);
        let secret = connection_secret(&account_key, &hash)?;
        // It learns what it may do from the answer. If there's one already,
        // it may have taken that; then the note that follows tells it, and
        // brings the earlier messages.
        let answered = self.look_in(&answers(&hash).mailbox, 0)?.is_some_and(|b| !b.messages.is_empty());
        let mut note =
            Note { v: VERSION, chats: chats.iter().map(hex::encode).collect(), may_send, ..Default::default() };
        if with_earlier && !chats.is_empty() {
            note.history = Some(self.upload_history_of(&chats, request.knows_rules)?);
        }
        let answer = Answer {
            v: VERSION,
            account_id: account.account_id.clone(),
            username: account.username.clone(),
            account_key: account_key.public().to_vec(),
            certificate: keys::sign(&account_key, &payload)?,
            secret: secret.clone(),
            note,
        };
        let sealed = self
            .crypto
            .hpke_seal(
                CIPHERSUITE.hpke_config(),
                &request.hpke_public,
                b"messenger connector v1",
                &hash,
                &padding::pad(&serde_json::to_vec(&answer)?),
            )
            .map_err(mls)?;
        self.leave_in(&answers(&hash).mailbox, sealed.tls_serialize_detached().map_err(mls)?)?;

        self.with_tx(|ctx| {
            let info = Info {
                name: clean_name(&request.name),
                device_key: request.device_key,
                intro_inbox: request.intro_inbox,
                secret,
                may_send,
                added_at_ms: ctx.now,
                more: Default::default(),
            };
            let how = if with_earlier { WITH_EARLIER } else { FROM_NOW_ON };
            let mut changes = vec![(Kind::Connector, id.clone(), serde_json::to_vec(&info)?)];
            let off = before.iter().flat_map(|b| b.chats.keys()).filter(|chat| !chats.contains(chat));
            changes.extend(off.map(|chat| (Kind::ConnectorChat, list_item(&id, chat), Vec::new())));
            changes.extend(chats.iter().map(|chat| (Kind::ConnectorChat, list_item(&id, chat), vec![how])));
            let history =
                if answered && with_earlier { chats.iter().map(hex::encode).collect() } else { BTreeSet::new() };
            save(ctx.conn, &id, &State { history, ..Default::default() })?;
            settings::set_all(ctx, &changes)
        })?;
        self.settle();
        Ok(hex::encode(id))
    }

    /// The connectors we let in, on any of our devices.
    pub fn connectors(&self) -> Result<Vec<Connector>> {
        let db = self.lock()?;
        let mut all = Vec::new();
        for connector in known(&db.conn)? {
            let mut chats = Vec::new();
            for chat in connector.chats.keys() {
                if store::conversation(&db.conn, chat)?.is_some() && !comes_off(&db.conn, chat)? {
                    chats.push(hex::encode(chat));
                }
            }
            all.push(Connector {
                connected: state(&db.conn, &connector.id)?.hello_at_ms > 0,
                id: hex::encode(&connector.id),
                name: connector.info.name,
                may_send: connector.info.may_send,
                chats,
                added_at_ms: connector.info.added_at_ms,
            });
        }
        all.sort_by_key(|c| c.added_at_ms);
        Ok(all)
    }

    fn known_connector(&self, id: &str) -> Result<Known> {
        let id = parse_id(id)?;
        let all = known(&self.lock()?.conn)?;
        all.into_iter().find(|c| c.id == id).ok_or_else(|| Error::InvalidInput("no such connection".into()))
    }

    /// Changes what a connector may do. `chats` is its whole list; those new
    /// on it come with their earlier messages if `with_earlier`.
    pub fn set_connector(&self, id: &str, chats: &[String], may_send: bool, with_earlier: bool) -> Result<()> {
        self.identity()?;
        let connector = self.known_connector(id)?;
        let mut on_it = Vec::new();
        let mut new = Vec::new();
        for chat in chats {
            let chat_id = self.chat_id(chat)?;
            if connector.chats.contains_key(&chat_id) {
                on_it.push(chat_id);
            } else {
                new.push(chat.clone());
            }
        }
        let new = self.check_chats(&new)?;
        if on_it.len() + new.len() > MAX_CONNECTOR_CHATS {
            return Err(Error::InvalidInput(format!("Claude can be given up to {MAX_CONNECTOR_CHATS} chats")));
        }
        self.with_tx(|ctx| {
            let mut changes = Vec::new();
            if connector.info.may_send != may_send {
                let info = Info { may_send, ..connector.info.clone() };
                changes.push((Kind::Connector, connector.id.clone(), serde_json::to_vec(&info)?));
            }
            // A chat that isn't on this device can't be shown to be taken
            // off here, so it stays.
            for chat in connector.chats.keys().filter(|c| !on_it.contains(c)) {
                if store::conversation(ctx.conn, chat)?.is_some() {
                    changes.push((Kind::ConnectorChat, list_item(&connector.id, chat), Vec::new()));
                }
            }
            let how = if with_earlier { WITH_EARLIER } else { FROM_NOW_ON };
            changes.extend(new.iter().map(|chat| (Kind::ConnectorChat, list_item(&connector.id, chat), vec![how])));
            if with_earlier && !new.is_empty() {
                let mut state = state(ctx.conn, &connector.id)?;
                state.history.extend(new.iter().map(hex::encode));
                state.history_tried_ms = 0;
                save(ctx.conn, &connector.id, &state)?;
            }
            settings::set_all(ctx, &changes)
        })?;
        self.settle();
        Ok(())
    }

    /// Ends a connection: the connector is taken out of every chat, and told
    /// to forget what it has.
    pub fn remove_connector(&self, id: &str) -> Result<()> {
        self.identity()?;
        let connector = self.known_connector(id)?;
        self.with_tx(|ctx| forget(ctx, &connector, true))?;
        self.settle();
        Ok(())
    }

    /// Where our connectors leave us word.
    pub(crate) fn connector_mailboxes(&self) -> Result<Vec<ConnectorMailbox>> {
        let db = self.lock()?;
        known(&db.conn)?
            .into_iter()
            .map(|c| {
                let channel = hellos(&c.info.secret);
                let cursor = Cursor { mailbox: channel.mailbox.clone(), after: state(&db.conn, &c.id)?.read_to };
                Ok(ConnectorMailbox { cursor, id: c.id, channel })
            })
            .collect()
    }

    /// Takes in what a connector says.
    pub(crate) fn hear_connector(&self, from: &ConnectorMailbox, batch: &MailboxBatch) -> Result<()> {
        self.with_tx(|ctx| {
            let Some(connector) = known(ctx.conn)?.into_iter().find(|c| c.id == from.id) else { return Ok(()) };
            let mut state = state(ctx.conn, &from.id)?;
            for message in batch.messages.iter().filter(|m| m.seq > from.cursor.after) {
                if message.seq <= state.read_to {
                    continue;
                }
                state.read_to = message.seq;
                let Some(hello) = from.channel.open_json::<Hello>(ctx.provider.crypto_ref(), &message.payload) else {
                    continue;
                };
                if hello.gone {
                    return forget(ctx, &connector, false);
                }
                if hello.at_ms <= state.hello_at_ms {
                    continue;
                }
                state.hello_at_ms = hello.at_ms;
                state.key_package = hello.key_package;
                state.behind = hello.behind.into_iter().collect();
                if hello.wants_note {
                    state.told.clear();
                }
            }
            if let (true, Some(last)) = (batch.missed && batch.messages.is_empty(), batch.last_seq) {
                state.read_to = state.read_to.max(last);
            }
            save(ctx.conn, &from.id, &state)
        })
    }

    /// Keeps our connectors to what we decided: in the chats on their lists
    /// and no others, and told so. Returns whether a chat's members are to
    /// change.
    pub(crate) fn tend_connectors(&self) -> Result<bool> {
        // Most people have none.
        let any: bool = self.lock()?.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM settings WHERE kind = ?1) OR EXISTS (SELECT 1 FROM connector_state) \
             OR EXISTS (SELECT 1 FROM connector_leaves)",
            params![Kind::Connector as i32],
            |r| r.get(0),
        )?;
        if !any {
            return Ok(false);
        }
        self.say_farewell()?;
        // Signing out of this device leaves every chat, which says nothing
        // about the lists: our other devices look after them.
        if store::meta_get(&self.lock()?.conn, meta_key::PENDING_REMOVAL)?.is_some() {
            return Ok(false);
        }
        self.with_tx(|ctx| {
            note_all_leaves(ctx)?;
            take_off_lists(ctx)
        })?;
        // A connector hears that a chat is on its list before it's brought
        // into it, or it wouldn't go.
        let mut told = BTreeSet::new();
        let connectors = known(&self.lock()?.conn)?;
        for connector in connectors {
            match self.tell(&connector) {
                Ok(()) => {
                    told.insert(connector.id);
                }
                Err(e) => log::warn!("telling a connector what it may do failed, will retry: {e}"),
            }
        }
        self.with_tx(|ctx| keep_to_lists(ctx, &told))
    }

    /// Tells connectors we removed that they are.
    fn say_farewell(&self) -> Result<()> {
        let gone: Vec<(Vec<u8>, State)> = {
            let db = self.lock()?;
            let mut stmt = db.conn.prepare_cached("SELECT device_id, state FROM connector_state")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
                .into_iter()
                .filter_map(|(id, json)| Some((id, serde_json::from_slice::<State>(&json).ok()?)))
                .filter(|(_, state)| !state.farewell.is_empty())
                .collect()
        };
        for (id, state) in gone {
            let channel = notes(&state.farewell);
            let note = Note { v: VERSION, version: self.now(), removed: true, ..Default::default() };
            let sealed = channel.seal(&self.crypto, &serde_json::to_vec(&note)?)?;
            if let Err(e) = self.leave_in(&channel.mailbox, sealed) {
                log::warn!("telling a connector it was removed failed, will retry: {e}");
                continue;
            }
            self.lock()?.conn.execute("DELETE FROM connector_state WHERE device_id = ?1", params![id])?;
        }
        Ok(())
    }

    /// Tells a connector what it may do, if that changed or it's been a
    /// while.
    fn tell(&self, connector: &Known) -> Result<()> {
        let now = self.now();
        let (mut note, state) = {
            let db = self.lock()?;
            (note_for(&db.conn, connector)?, state(&db.conn, &connector.id)?)
        };
        let hash = Sha256::digest(serde_json::to_vec(&note)?).to_vec();
        // Earlier messages go along. It does without if they can't be sent.
        let mut history = BTreeSet::new();
        if !state.history.is_empty() && now - state.history_tried_ms > RETRY_MS {
            history = state.history.iter().filter(|c| note.chats.contains(c)).cloned().collect();
            let ids: Vec<Vec<u8>> = history.iter().filter_map(|c| hex::decode(c).ok()).collect();
            if !ids.is_empty() {
                // Its newest invitation says what its app knows by now.
                let (account, signer) = self.identity()?;
                let invitee = invitee(&account, account.account_key(signer.public()), connector, &state);
                match self.upload_history_of(&ids, rules::knows_rules(&self.crypto, &invitee)) {
                    Ok(reference) => note.history = Some(reference),
                    Err(e) => log::warn!("sending a connector the earlier messages failed, will retry: {e}"),
                }
            }
        }
        let due = state.told != hash || now - state.told_at_ms > RENEW_MS || note.history.is_some();
        let sent = note.history.is_some();
        if due {
            let channel = notes(&connector.info.secret);
            self.leave_in(&channel.mailbox, channel.seal(&self.crypto, &serde_json::to_vec(&note)?)?)?;
        } else if history.is_empty() && state.history.is_empty() {
            return Ok(());
        }
        self.with_tx(|ctx| {
            let mut state = self::state(ctx.conn, &connector.id)?;
            if due {
                state.told = hash;
                state.told_at_ms = now;
            }
            if sent {
                state.history.retain(|c| !history.contains(c));
            } else {
                // Off the list meanwhile: nothing to send.
                state.history.retain(|c| note.chats.contains(c));
                state.history_tried_ms = if history.is_empty() { state.history_tried_ms } else { now };
            }
            save(ctx.conn, &connector.id, &state)
        })
    }
}

/// Looks through the chats from before this device noted who's a connector
/// in them, once; and lets go of those that ended.
fn note_all_leaves(ctx: &Ctx<'_>) -> Result<()> {
    ctx.conn.execute(
        "DELETE FROM connector_leaves WHERE conversation_id NOT IN (SELECT id FROM conversations WHERE active = 1)",
        [],
    )?;
    if store::meta_get_bool(ctx.conn, meta_key::CONNECTOR_LEAVES_NOTED, false)? {
        return Ok(());
    }
    for conv in store::conversations(ctx.conn)?.into_iter().filter(|c| c.active && is_chat(c)) {
        let group = group_ops::load_group(ctx.provider, &conv.id)?;
        note_leaves(ctx, &conv, &group_ops::members(&group))?;
    }
    store::meta_set_bool(ctx.conn, meta_key::CONNECTOR_LEAVES_NOTED, true)
}

/// Takes chats that ended, or were locked, off every list. They don't come
/// back by themselves.
fn take_off_lists(ctx: &Ctx<'_>) -> Result<()> {
    let mut changes = Vec::new();
    for connector in known(ctx.conn)? {
        for chat in connector.chats.keys() {
            if comes_off(ctx.conn, chat)? {
                changes.push((Kind::ConnectorChat, list_item(&connector.id, chat), Vec::new()));
            }
        }
    }
    settings::set_all(ctx, &changes).map(|_| ())
}

/// How a connector is brought into a chat, by its newest invitation.
fn invitee(account: &Account, account_key: &[u8], connector: &Known, state: &State) -> Invitee {
    Invitee {
        username: account.username.clone(),
        account_id: account.account_id.clone(),
        identity_key: account_key.to_vec(),
        intro_inbox: connector.info.intro_inbox.clone(),
        key_package: state.key_package.clone(),
        device_key: connector.info.device_key.clone(),
    }
}

/// Queues bringing connectors into the chats on their lists (those `told`),
/// and taking them out of the others.
fn keep_to_lists(ctx: &Ctx<'_>, told: &BTreeSet<Vec<u8>>) -> Result<bool> {
    let mut changed = false;
    let connectors = known(ctx.conn)?;
    let account_key = ctx.account.account_key(ctx.signer.public());
    let mut states = Vec::new();
    for connector in &connectors {
        let state = state(ctx.conn, &connector.id)?;
        // One made for our account, by it, and not run out.
        let invitee = invitee(ctx.account, account_key, connector, &state);
        let invitable = told.contains(&connector.id) && invitee.checked(ctx.provider.crypto_ref()).is_ok();
        states.push((state, invitable));
    }
    let mut queue = |chat: &[u8], op: Op| -> Result<()> {
        changed = true;
        store::insert_op(ctx.conn, chat, &serde_json::to_string(&op)?).map(|_| ())
    };
    for conv in store::conversations(ctx.conn)? {
        if !in_hand(ctx.conn, &conv)? {
            continue;
        }
        let here = leaves(ctx.conn, &conv.id)?;
        let mut out = Vec::new();
        for (key, since) in &here {
            let id = keys::connector_id(key);
            let stays = match connectors.iter().find(|c| c.id == id) {
                Some(connector) => connector.chats.contains_key(&conv.id),
                // Removed, or never heard of. One a newer app keeps in its
                // own way stays.
                None if settings::known(ctx.conn, Kind::Connector, &id)? => {
                    !settings::get(ctx.conn, Kind::Connector, &id)?.is_empty()
                }
                None => ctx.now - since < UNKNOWN_MS,
            };
            if !stays && !busy(ctx.conn, &conv.id, key)? {
                out.push(key.clone());
            }
        }
        if !out.is_empty() {
            queue(&conv.id, Op::RemoveDevices { device_keys: out })?;
        }
        for (connector, (state, invitable)) in connectors.iter().zip(&mut states) {
            let key = &connector.info.device_key;
            let chat = hex::encode(&conv.id);
            let present = here.iter().any(|(k, _)| k == key);
            let wanted = connector.chats.get(&conv.id);
            let missing = wanted.is_some() && (!present || state.behind.contains(&chat));
            if !missing || !*invitable || busy(ctx.conn, &conv.id, key)? {
                continue;
            }
            if present {
                queue(&conv.id, Op::RemoveDevices { device_keys: vec![key.clone()] })?;
            }
            let invitee = invitee(ctx.account, account_key, connector, state);
            queue(&conv.id, Op::Add { members: vec![invitee] })?;
            if state.behind.remove(&chat) {
                // What was said while it was out.
                if wanted == Some(&true) {
                    state.history.insert(chat);
                }
                save(ctx.conn, &connector.id, state)?;
            }
        }
    }
    Ok(changed)
}

// ---- on a connector ----

/// What a connector says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// The account it's connected to.
    pub username: String,
    pub may_send: bool,
    /// How many chats it may see, and how many it's in so far.
    pub chats: u32,
    pub chats_joined: u32,
    pub connected_at_ms: i64,
    /// When it last heard all there was from the server; 0 before the first
    /// time.
    pub synced_at_ms: i64,
    /// It missed what it may do now, and serves nothing until one of our
    /// devices has told it again.
    pub out_of_touch: bool,
}

/// A request that's waiting for an answer.
#[derive(Debug, Serialize, Deserialize)]
struct Waiting {
    code: String,
    #[serde(with = "b64")]
    hash: Vec<u8>,
    request: Request,
    #[serde(with = "b64")]
    hpke_private: Vec<u8>,
}

/// What a connector keeps of its connection.
#[derive(Debug, Serialize, Deserialize)]
struct Link {
    #[serde(with = "b64")]
    secret: Vec<u8>,
    connected_at_ms: i64,
    synced_at_ms: i64,
    /// The newest note, and how far they were read.
    note: Note,
    notes_to: u64,
    /// Notes were gone before it read them, and none came since.
    lost_notes: bool,
    asked_for_note_ms: i64,
    /// Earlier messages still to fetch.
    history: Vec<HistoryRef>,
    /// Its invitations, the newest last; it's the one our devices have.
    invitations: Vec<Invitation>,
    /// The newest one was used.
    used: bool,
    hello_at_ms: i64,
    missing: BTreeMap<String, Missing>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Invitation {
    #[serde(with = "b64")]
    key_package: Vec<u8>,
    hash_ref: KeyPackageRef,
    made_at_ms: i64,
    replaced_at_ms: Option<i64>,
    /// It says that this program knows chat rules.
    #[serde(default)]
    says_rules: bool,
}

/// A chat on its list that it isn't in.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Missing {
    since_ms: i64,
    asked_ms: i64,
}

fn link(conn: &Db) -> Result<Link> {
    let json = store::meta_get(conn, meta_key::CONNECTION)?.ok_or(Error::NotRegistered)?;
    Ok(serde_json::from_slice(&json)?)
}

fn save_link(conn: &Db, link: &Link) -> Result<()> {
    store::meta_set(conn, meta_key::CONNECTION, &serde_json::to_vec(link)?)
}

/// What a connector can say in a chat. It changes and deletes nothing.
pub(crate) fn can_say(body: &Option<Body>) -> bool {
    matches!(body, Some(Body::Text(_) | Body::Reaction(_)))
}

/// What a connector keeps of what others say: messages, unless they vanish,
/// what people call themselves, and whom to wake for its own.
pub(crate) fn keeps(body: &Option<Body>) -> bool {
    match body {
        Some(Body::Text(text)) => !text.vanish,
        Some(Body::Reaction(_) | Body::Vote(_) | Body::Edit(_) | Body::Delete(_)) => true,
        Some(Body::VanishMode(_) | Body::Wake(_) | Body::Profile(_)) => true,
        _ => false,
    }
}

/// A file, for a connector: that there is one, without what it takes to
/// fetch or open it.
pub(crate) fn name_only(row: AttachmentRow) -> AttachmentRow {
    AttachmentRow { blob_id: None, key: Vec::new(), digest: None, thumbnail: None, waveform: None, ..row }
}

/// Whether a connector was told that we blocked someone.
pub(crate) fn is_blocked(ctx: &Ctx<'_>, username: &str) -> Result<bool> {
    if !ctx.is_connector() {
        return Ok(false);
    }
    let link = link(ctx.conn)?;
    Ok(!link.note.blocked.is_empty() && link.note.blocked.contains(&name_tag(&link.secret, username)))
}

/// A connector only goes where one of our own devices brings it, and only
/// into chats on its list.
pub(crate) fn check_invitation(ctx: &Ctx<'_>, id: &[u8], ours: bool) -> Result<()> {
    if ours && link(ctx.conn)?.note.chats.contains(&hex::encode(id)) {
        return Ok(());
    }
    Err(Error::Mls("an invitation to a chat that isn't on the list".into()))
}

/// A connector was brought into a chat.
pub(crate) fn joined(ctx: &Ctx<'_>, conv: &ConversationRow, again: bool) -> Result<()> {
    if !is_chat(conv) {
        return Err(Error::Mls("an invitation to something that isn't a chat".into()));
    }
    let mut link = link(ctx.conn)?;
    link.used = true;
    link.missing.remove(&hex::encode(&conv.id));
    // From here on the chat itself says when that changes.
    store::set_vanish(ctx.conn, &conv.id, link.note.vanish.contains(&hex::encode(&conv.id)))?;
    if again {
        let text = "Some messages from before this point may be missing";
        system_message(ctx, &conv.id, None, text, Some((conv.epoch, 0)))?;
    }
    save_link(ctx.conn, &link)
}

/// Drops the chats a connector may no longer see, with all that's in them.
fn drop_unlisted(ctx: &Ctx<'_>, note: &Note) -> Result<()> {
    for conv in store::conversations(ctx.conn)? {
        if note.chats.contains(&hex::encode(&conv.id)) {
            continue;
        }
        if let Ok(mut group) = group_ops::load_group(ctx.provider, &conv.id) {
            group.delete(ctx.provider.storage()).map_err(mls)?;
        }
        store::purge_conversation(ctx.conn, &conv.id)?;
    }
    Ok(())
}

/// Whether a connector can work in a chat: it's on its list, and in it, and
/// knows what it may do.
fn is_open(conn: &Db, link: &Link, conv: &ConversationRow) -> Result<bool> {
    Ok(!link.lost_notes && link.note.chats.contains(&hex::encode(&conv.id)) && in_hand(conn, conv)?)
}

/// The chats a connector can work in.
pub(crate) fn open_chats(conn: &Db) -> Result<Vec<ConversationRow>> {
    let link = link(conn)?;
    let mut open = Vec::new();
    for conv in store::conversations(conn)? {
        if is_open(conn, &link, &conv)? {
            open.push(conv);
        }
    }
    Ok(open)
}

/// Whether a connector may say this here. All it sends goes through this.
pub(crate) fn check_saying(ctx: &Ctx<'_>, conv: &ConversationRow, body: &Option<Body>) -> Result<()> {
    let link = link(ctx.conn)?;
    let refusal = if !can_say(body) {
        "a connector can't send that"
    } else if !is_open(ctx.conn, &link, conv)? {
        "that chat isn't open to this connection"
    } else if !link.note.may_send {
        "this connection may only read; its owner can change that in Messenger, under Linked devices"
    } else if store::is_vanish(ctx.conn, &conv.id)? {
        "that chat is in vanish mode, so nothing can be sent there from here"
    } else {
        return Ok(());
    };
    Err(Error::InvalidInput(refusal.into()))
}

impl Client {
    /// Starts connecting this computer, as `name`. Returns the text for the
    /// code to show; one of the account's devices scans it and answers.
    /// Calling it again starts over.
    pub fn begin_connect(&self, name: &str) -> Result<String> {
        if let Some(account) = &self.lock()?.account {
            return Err(Error::AlreadyRegistered(account.username.clone()));
        }
        let signer = keys::new_signer()?;
        let seed = keys::random_bytes::<32>()?;
        let hpke = self.crypto.derive_hpke_keypair(CIPHERSUITE.hpke_config(), &seed).map_err(mls)?;
        let request = Request {
            v: VERSION,
            name: clean_name(name),
            device_key: signer.public().to_vec(),
            intro_inbox: keys::random_bytes::<32>()?.to_vec(),
            hpke_public: hpke.public,
            made_at_ms: self.now(),
            knows_rules: self.knows_rules(),
        };
        let bytes = serde_json::to_vec(&request)?;
        let hash = Sha256::digest(&bytes).to_vec();
        let channel = requests(&hash);
        self.leave_in(&channel.mailbox, channel.seal(&self.crypto, &bytes)?)?;
        let code = format!("{CODE_PREFIX}{}:{}", b64::encode(&hash), self.api.base_url());
        let waiting = Waiting { code: code.clone(), hash, request, hpke_private: hpke.private.to_vec() };
        let db = self.lock()?;
        let provider = Provider::new(&self.crypto, &db.conn);
        signer.store(provider.storage()).map_err(mls)?;
        store::meta_set(&db.conn, meta_key::CONNECT_REQUEST, &serde_json::to_vec(&waiting)?)?;
        Ok(code)
    }

    fn waiting(&self) -> Result<Option<Waiting>> {
        let json = store::meta_get(&self.lock()?.conn, meta_key::CONNECT_REQUEST)?;
        Ok(json.map(|j| serde_json::from_slice(&j)).transpose()?)
    }

    /// The code being shown, and when it was made, while waiting for an
    /// answer.
    pub fn connect_code(&self) -> Result<Option<(String, i64)>> {
        Ok(self.waiting()?.map(|w| (w.code, w.request.made_at_ms)))
    }

    /// Looks for the answer. `false` means there's none yet: ask again in a
    /// moment. `true` means it's connected; the chats follow with the next
    /// syncs, as one of the account's devices brings it into them.
    pub fn finish_connect(&self) -> Result<bool> {
        if self.lock()?.account.is_some() {
            return Ok(true);
        }
        let waiting = self.waiting()?.ok_or_else(|| Error::InvalidInput("nothing is being connected".into()))?;
        let Some(batch) = self.look_in(&answers(&waiting.hash).mailbox, 0)? else { return Ok(false) };
        // Anyone who saw the code can leave something here. What isn't an
        // answer from an account the server knows by that name is skipped.
        let mut problem = None;
        for message in batch.messages {
            match self.check_answer(&waiting, &message.payload) {
                Ok(answer) => {
                    self.take_answer(&waiting, answer)?;
                    if let Err(e) = self.sync(0) {
                        log::info!("the first sync failed, will retry: {e}");
                    }
                    return Ok(true);
                }
                Err(e) => problem = Some(e),
            }
        }
        match problem {
            Some(e) => Err(e),
            None => Ok(false),
        }
    }

    fn check_answer(&self, waiting: &Waiting, sealed: &[u8]) -> Result<Answer> {
        let bad = |_| Error::InvalidInput("the answer couldn't be opened".into());
        let ciphertext = HpkeCiphertext::tls_deserialize_exact_bytes(sealed).map_err(mls).map_err(bad)?;
        let info = b"messenger connector v1";
        let config = CIPHERSUITE.hpke_config();
        let plain = self.crypto.hpke_open(config, &ciphertext, &waiting.hpke_private, info, &waiting.hash);
        let plain = plain.map_err(mls).map_err(bad)?;
        let json = padding::unpad(&plain).map_err(|e| Error::Mls(e.to_string())).map_err(bad)?;
        let answer: Answer = serde_json::from_slice(json)?;
        let request = &waiting.request;
        let id = keys::connector_id(&request.device_key);
        let payload = device_certificate_payload(&answer.account_id, &id, &request.device_key, &request.intro_inbox);
        if answer.secret.len() != 32 || !keys::verify(&answer.account_key, &payload, &answer.certificate) {
            return Err(Error::InvalidInput("the answer isn't signed by the account it names".into()));
        }
        let entry = self.api.directory(&answer.username)?;
        if entry.account_id != answer.account_id || entry.identity_key != answer.account_key {
            return Err(Error::InvalidInput("the answer came from an account the server doesn't know".into()));
        }
        Ok(answer)
    }

    fn take_answer(&self, waiting: &Waiting, answer: Answer) -> Result<()> {
        let request = &waiting.request;
        let now = self.now();
        let mut state = self.lock()?;
        let provider = Provider::new(&self.crypto, &state.conn);
        let signer = SignatureKeyPair::read(provider.storage(), &request.device_key, CIPHERSUITE.signature_algorithm())
            .ok_or_else(|| Error::Storage("the connector's key pair is missing".into()))?;
        let device = DeviceCert {
            device_id: keys::connector_id(&request.device_key),
            account_key: answer.account_key,
            intro_inbox: request.intro_inbox.clone(),
            certificate: answer.certificate,
        };
        let mut note = answer.note;
        let link = Link {
            secret: answer.secret,
            connected_at_ms: now,
            synced_at_ms: 0,
            history: note.history.take().into_iter().collect(),
            note,
            notes_to: 0,
            lost_notes: false,
            asked_for_note_ms: 0,
            invitations: Vec::new(),
            used: false,
            hello_at_ms: 0,
            missing: BTreeMap::new(),
        };
        let tx = state.conn.transaction()?;
        store::meta_set(&tx, meta_key::ACCOUNT_ID, &answer.account_id)?;
        store::meta_set(&tx, meta_key::USERNAME, answer.username.as_bytes())?;
        store::meta_set(&tx, meta_key::SERVER_URL, self.api.base_url().as_bytes())?;
        store::meta_set(&tx, meta_key::IDENTITY_KEY, &request.device_key)?;
        store::meta_set(&tx, meta_key::INTRO_INBOX, &request.intro_inbox)?;
        store::meta_set(&tx, meta_key::DEVICE_CERT, &serde_json::to_vec(&device)?)?;
        save_link(&tx, &link)?;
        store::meta_delete(&tx, meta_key::CONNECT_REQUEST)?;
        tx.commit()?;
        state.account = Some(Account {
            account_id: answer.account_id,
            username: answer.username,
            intro_inbox: request.intro_inbox.clone(),
            device: Some(device),
        });
        state.signer = Some(std::sync::Arc::new(signer));
        Ok(())
    }

    /// What this connector is connected to; `None` if it isn't.
    pub fn connection(&self) -> Result<Option<Connection>> {
        let state = self.lock()?;
        if !state.is_connector() {
            return Ok(None);
        }
        let link = link(&state.conn)?;
        Ok(Some(Connection {
            username: state.account.as_ref().map(|a| a.username.clone()).unwrap_or_default(),
            may_send: link.note.may_send,
            chats: link.note.chats.len() as u32,
            chats_joined: open_chats(&state.conn)?.len() as u32,
            connected_at_ms: link.connected_at_ms,
            synced_at_ms: link.synced_at_ms,
            out_of_touch: link.lost_notes,
        }))
    }

    /// A connector's sync: first what it may do, then the chats it's in.
    /// It asks the server for nothing that needs signing.
    pub(crate) fn sync_connector(&self, wait_ms: u32) -> Result<SyncReport> {
        let mut report = SyncReport::default();
        self.fetch_earlier();
        self.speak_up_everywhere()?;
        self.retry_ops()?;
        self.flush()?;
        let mut wait = wait_ms;
        let channel = notes(&link(&self.lock()?.conn)?.secret);
        for _ in 0..MAX_ROUNDS {
            let (intro, mut cursors) = self.cursors()?;
            let notes_to = link(&self.lock()?.conn)?.notes_to;
            // The server reads mailboxes in this order, and stops when it
            // has enough.
            cursors.insert(0, Cursor { mailbox: channel.mailbox.clone(), after: notes_to });
            let response = self.api.fetch(&FetchRequest { cursors, wait_ms: wait })?;
            wait = 0;
            let news = !response.batches.is_empty();
            let mut again = false;
            for batch in response.batches.iter().filter(|b| b.mailbox == channel.mailbox) {
                again |= batch.more;
                self.take_notes(&channel, batch)?;
            }
            // An invitation may have come just after the server looked at the
            // notes, and the note that allows it just before.
            if response.batches.iter().any(|b| b.mailbox == intro) {
                let after = link(&self.lock()?.conn)?.notes_to;
                if let Some(batch) = self.look_in(&channel.mailbox, after)? {
                    self.take_notes(&channel, &batch)?;
                }
            }
            if link(&self.lock()?.conn)?.note.removed {
                log::info!("this connection was removed");
                self.erase_local_data()?;
                return Ok(report);
            }
            for batch in response.batches {
                if batch.mailbox == channel.mailbox {
                    continue;
                }
                again |= batch.more;
                if batch.mailbox == intro {
                    again |= self.process_intro(batch, &mut report)?;
                } else {
                    again |= self.process_mailbox(batch, &mut report)?;
                }
            }
            again |= self.process_held_invitations(&mut report)?;
            if news {
                self.with_tx(|ctx| store::release_conflicts(ctx.conn).map(|_| ()))?;
                self.retry_ops()?;
                again |= self.flush()?;
            }
            if !again {
                break;
            }
        }
        self.fetch_earlier();
        self.with_tx(|ctx| {
            let mut link = link(ctx.conn)?;
            link.synced_at_ms = ctx.now;
            save_link(ctx.conn, &link)
        })?;
        self.say_hello()?;
        report.pending_outbox = store::outbox_len(&self.lock()?.conn)?;
        report.updated_conversations.sort();
        report.updated_conversations.dedup();
        Ok(report)
    }

    fn take_notes(&self, channel: &Channel, batch: &MailboxBatch) -> Result<()> {
        self.with_tx(|ctx| {
            let mut link = link(ctx.conn)?;
            let mut fresh = false;
            for message in &batch.messages {
                if message.seq <= link.notes_to {
                    continue;
                }
                link.notes_to = message.seq;
                let Some(mut note) = channel.open_json::<Note>(ctx.provider.crypto_ref(), &message.payload) else {
                    continue;
                };
                link.history.extend(note.history.take());
                if note.removed || note.version >= link.note.version {
                    link.note = note;
                    fresh = true;
                }
            }
            if batch.missed {
                link.notes_to = link.notes_to.max(batch.last_seq.unwrap_or(0));
                link.lost_notes = true;
            }
            if fresh {
                link.lost_notes = false;
                drop_unlisted(ctx, &link.note)?;
            }
            save_link(ctx.conn, &link)
        })
    }

    /// Fetches earlier messages it was given. It does without if they can't
    /// be had: they stay on the server only so long.
    fn fetch_earlier(&self) {
        let fetch = || -> Result<()> {
            let waiting = link(&self.lock()?.conn)?.history;
            for reference in waiting {
                match self.import_history(&reference) {
                    Ok(()) => {}
                    Err(e @ Error::Network(_)) => return Err(e),
                    Err(e) => log::warn!("the earlier messages can't be had: {e}"),
                }
                self.with_tx(|ctx| {
                    let mut link = link(ctx.conn)?;
                    link.history.retain(|r| *r != reference);
                    // A chat may have come off the list meanwhile.
                    drop_unlisted(ctx, &link.note)?;
                    save_link(ctx.conn, &link)
                })?;
            }
            Ok(())
        };
        if let Err(e) = fetch() {
            log::info!("fetching the earlier messages failed, will retry: {e}");
        }
    }

    /// Tells our devices how to bring this connector into chats, and what it
    /// needs, when there's something new to say or it's been a while.
    fn say_hello(&self) -> Result<()> {
        let say = self.with_tx(|ctx| {
            let now = ctx.now;
            let mut link = link(ctx.conn)?;
            // Chats it should be in and isn't. One just put on the list needs
            // a moment.
            let mut behind = Vec::new();
            let mut missing = BTreeMap::new();
            for chat in &link.note.chats {
                let id = hex::decode(chat).unwrap_or_default();
                let conv = store::conversation(ctx.conn, &id)?;
                if conv.is_some_and(|c| c.active) && !store::fell_behind(ctx.conn, &id)? {
                    continue;
                }
                let mut entry = link.missing.get(chat).copied().unwrap_or(Missing { since_ms: now, asked_ms: 0 });
                let waited = store::fell_behind(ctx.conn, &id)? || now - entry.since_ms > PATIENCE_MS;
                // It may never happen: perhaps no device of ours is in it.
                let every = if now - entry.since_ms > DAY_MS { DAY_MS } else { HOUR_MS };
                if waited && now - entry.asked_ms > every {
                    entry.asked_ms = now;
                    behind.push(chat.clone());
                }
                missing.insert(chat.clone(), entry);
            }
            link.missing = missing;
            let wants_note = link.lost_notes && now - link.asked_for_note_ms > HOUR_MS;
            let renew = link.used
                || link
                    .invitations
                    .last()
                    .is_none_or(|i| now - i.made_at_ms > RENEW_MS || (ctx.provider.knows_rules() && !i.says_rules));
            let due = renew || wants_note || !behind.is_empty() || link.hello_at_ms == 0;
            if !due {
                save_link(ctx.conn, &link)?;
                return Ok(None);
            }
            if renew {
                new_invitation(ctx, &mut link)?;
            }
            if wants_note {
                link.asked_for_note_ms = now;
            }
            let hello = Hello {
                v: VERSION,
                at_ms: now.max(link.hello_at_ms + 1),
                key_package: link.invitations.last().map(|i| i.key_package.clone()).unwrap_or_default(),
                behind,
                wants_note: link.lost_notes,
                gone: false,
            };
            // Not saved until it's said.
            Ok(Some((link, hello)))
        })?;
        let Some((mut link, hello)) = say else { return Ok(()) };
        let channel = hellos(&link.secret);
        // The new invitation's keys are kept already; if this fails it's
        // simply made anew.
        self.leave_in(&channel.mailbox, channel.seal(&self.crypto, &serde_json::to_vec(&hello)?)?)?;
        self.with_tx(|ctx| {
            link.hello_at_ms = hello.at_ms;
            save_link(ctx.conn, &link)
        })
    }

    /// Ends the connection from the connector's side: it leaves its chats,
    /// tells our devices, and forgets everything. With no network it just
    /// forgets; then it's still on the list on our devices, until it's
    /// removed there.
    pub fn disconnect(&self) -> Result<()> {
        if self.is_connector()? {
            let secret = link(&self.lock()?.conn)?.secret;
            let channel = hellos(&secret);
            let hello = Hello { v: VERSION, at_ms: self.now(), gone: true, ..Default::default() };
            let leave = || -> Result<()> {
                self.leave_in(&channel.mailbox, channel.seal(&self.crypto, &serde_json::to_vec(&hello)?)?)?;
                self.with_tx(|ctx| {
                    for conv in store::conversations(ctx.conn)?.into_iter().filter(|c| c.active) {
                        queue_leave(ctx, &conv)?;
                    }
                    Ok(())
                })?;
                self.sync_connector(0).map(|_| ())
            };
            if let Err(e) = leave() {
                log::info!("couldn't say goodbye: {e}");
            }
        }
        self.erase_local_data()
    }
}

/// Makes a new invitation, and forgets the keys of old ones once none of our
/// devices can still be using them.
fn new_invitation(ctx: &Ctx<'_>, link: &mut Link) -> Result<()> {
    let account = ctx.account;
    let credential = keys::credential(&account.account_id, &account.username, ctx.signer, account.device.as_ref());
    let made = keys::key_package(ctx.provider, ctx.signer, &credential, true, &[])?;
    let hash_ref = made.hash_ref(ctx.provider.crypto_ref()).map_err(mls)?;
    let key_package = made.tls_serialize_detached().map_err(mls)?;
    for old in link.invitations.iter_mut() {
        old.replaced_at_ms.get_or_insert(ctx.now);
    }
    let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut link.invitations)
        .into_iter()
        .partition(|i| i.replaced_at_ms.is_some_and(|at| ctx.now - at > RENEW_MS));
    for old in gone {
        ctx.provider.storage().delete_key_package(&old.hash_ref).map_err(mls)?;
    }
    link.invitations = kept;
    let says_rules = ctx.provider.knows_rules();
    link.invitations.push(Invitation { key_package, hash_ref, made_at_ms: ctx.now, replaced_at_ms: None, says_rules });
    link.used = false;
    Ok(())
}

/// Connects this database's owner, for the engine's tests, with only `chat`
/// on its list.
#[cfg(test)]
pub(crate) fn connect_for_test(conn: &Db, chat: &[u8]) -> Result<()> {
    let link = Link {
        secret: vec![1; 32],
        connected_at_ms: 1,
        synced_at_ms: 1,
        note: Note { v: VERSION, version: 1, chats: vec![hex::encode(chat)], may_send: true, ..Default::default() },
        notes_to: 0,
        lost_notes: false,
        asked_for_note_ms: 0,
        history: Vec::new(),
        invitations: Vec::new(),
        used: false,
        hello_at_ms: 1,
        missing: Default::default(),
    };
    save_link(conn, &link)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Someone who saw the code before we scanned it leaves a request of
    /// their own under it, to be let in instead.
    #[test]
    fn nobody_can_put_another_request_under_a_code() {
        let crypto = CryptoProvider::new().unwrap();
        let ours = br#"{"name":"Claude on a Mac"}"#;
        let hash = Sha256::digest(ours).to_vec();
        let leave = |request: &[u8]| requests(&hash).seal(&crypto, request).unwrap();
        let (theirs, ours_left) = (leave(br#"{"name":"Claude on a PC"}"#), leave(ours));
        let found = |left: &[&[u8]]| request_among(&crypto, &hash, left.iter().copied());
        assert_eq!(found(&[&[7; 300], &theirs, &ours_left]).unwrap(), ours);
        assert!(found(&[&[7; 300], &theirs]).is_none());
    }

    #[test]
    fn a_name_to_show() {
        assert_eq!(clean_name(" Claude on\n\u{202E}Maya's\u{200B} Mac "), "Claude on Maya's Mac");
        assert_eq!(clean_name("\u{2066}\n"), "Claude");
        assert_eq!(clean_name(&"é".repeat(100)).chars().count(), MAX_NAME_CHARS);
    }
}
