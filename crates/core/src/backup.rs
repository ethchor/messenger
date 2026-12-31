//! The chat backup: what brings the chats back when someone has only their
//! recovery key left (docs/ARCHITECTURE.md, "Chat backup").
//!
//! - **What's in it:** the archive a newly linked device gets (sync.rs), but
//!   for messages that disappear. Files are in it as their keys and server
//!   ids, so those the server has let go of don't come back.
//! - **Who can open it:** whoever has the recovery key. Each backup is
//!   encrypted with a key of its own, and that one with a key derived from the
//!   recovery key. The device keeps the derived one, so it can make backups
//!   without asking. The server has only ciphertext.
//! - **When:** once a day if anything changed, from `send_pending`, which the
//!   apps run in the background. One device of an account makes them.
//! - **Coming back:** `recover` fetches it. Until that has worked, or it's
//!   clear that it can't, no new backup is made: an empty one would take the
//!   place of the one that's needed.

use std::{
    collections::BTreeSet,
    io::{Read, Write},
};

use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use messenger_protocol::{
    api::{error_code, PutBackupRequest, StoredBackup},
    b64,
};
use openmls_traits::{crypto::OpenMlsCrypto, types::AeadType};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    api::RequestSigner,
    client::{meta_key, Client},
    keys::{self, RecoveryKey},
    store::{self, conversation_kind, ConversationRow},
    sync::{for_backup, Archive, HistoryRef},
    Error, Result,
};

const VERSION: u32 = 1;
const HOUR_MS: i64 = 60 * 60 * 1000;
const EVERY_MS: i64 = 24 * HOUR_MS;
/// Someone is waiting for their chats: those are tried for again sooner.
const RESTORE_AGAIN_MS: i64 = 60 * 1000;
const NONCE_LEN: usize = 12;

/// Why there's no backup, although it's on or was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackupTrouble {
    /// The recovery key was replaced on another device: this one needs the
    /// new one.
    NeedsKey,
    /// Another device of ours makes the backups now.
    Elsewhere,
    /// The chats are more than the server takes.
    TooBig,
    /// There was one, but it couldn't be opened. It's left where it is.
    NotOpened,
}

/// The chat backup, as far as this device knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackupStatus {
    pub on: bool,
    /// It can be turned on without typing the recovery key.
    pub has_key: bool,
    /// When this device last made sure there's one of all that's here.
    pub last_at_ms: Option<i64>,
    /// How big it is on the server.
    pub size: u64,
    /// The chats are still to come back from it.
    pub restoring: bool,
    pub trouble: Option<BackupTrouble>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    on: bool,
    /// Both derived from the recovery key: what seals the backups, and the
    /// public key by which the server knows it. Empty if not known.
    #[serde(with = "b64")]
    key: Vec<u8>,
    #[serde(with = "b64")]
    recovery_key: Vec<u8>,
    /// Still to be fetched after recovering.
    restoring: bool,
    last_at_ms: Option<i64>,
    size: u64,
    /// SHA-256 of what was in the last one.
    #[serde(with = "b64")]
    digest: Vec<u8>,
    /// The last try that didn't work.
    failed_at_ms: Option<i64>,
    trouble: Option<BackupTrouble>,
    /// The chats we were in when the backup was made (hex). Those that this
    /// device isn't in again yet can be gone on with.
    restored: BTreeSet<String>,
}

/// What it takes to open a backup, sealed with the key from the recovery key.
#[derive(Serialize, Deserialize)]
struct Header {
    v: u32,
    file: HistoryRef,
}

/// What's in the file, compressed.
#[derive(Serialize, Deserialize)]
struct Contents {
    archive: Archive,
    /// The chats we were in (hex); the others had ended.
    going_on: BTreeSet<String>,
}

fn load(conn: &Connection) -> Result<State> {
    Ok(match store::meta_get(conn, meta_key::BACKUP)? {
        Some(json) => serde_json::from_slice(&json)?,
        None => State::default(),
    })
}

fn save(conn: &Connection, state: &State) -> Result<()> {
    store::meta_set(conn, meta_key::BACKUP, &serde_json::to_vec(state)?)
}

/// This account's recovery key is this one now. Only what seals backups is
/// kept of it.
pub(crate) fn keep_key(conn: &Connection, recovery: &RecoveryKey) -> Result<()> {
    let mut state = load(conn)?;
    if state.recovery_key != recovery.public_key() {
        (state.key, state.recovery_key) = (recovery.backup_key().to_vec(), recovery.public_key());
        // What's on the server, if anything, was for another key.
        (state.last_at_ms, state.failed_at_ms, state.size) = (None, None, 0);
        state.digest.clear();
        state.trouble = state.trouble.filter(|t| *t != BackupTrouble::NeedsKey);
    }
    save(conn, &state)
}

/// The account was just recovered onto this device.
pub(crate) fn look_for_one(conn: &Connection, recovery: &RecoveryKey) -> Result<()> {
    store::meta_delete(conn, meta_key::BACKUP)?;
    keep_key(conn, recovery)?;
    save(conn, &State { restoring: true, ..load(conn)? })
}

/// The chats that came back from a backup and that we were in then (hex).
pub(crate) fn restored(conn: &Connection) -> Result<BTreeSet<String>> {
    Ok(load(conn)?.restored)
}

/// Whether this is a 1:1 chat from a backup that can be started again.
pub(crate) fn waits_to_go_on(conn: &Connection, chat: &ConversationRow) -> Result<bool> {
    Ok(chat.kind == conversation_kind::DIRECT
        && chat.not_joined_yet()
        && restored(conn)?.contains(&hex::encode(&chat.id)))
}

impl State {
    fn is_due(&self, now: i64) -> bool {
        // A clock that was set back doesn't put it off.
        let passed = |since: Option<i64>, wait: i64| since.is_none_or(|at| !(0..wait).contains(&(now - at)));
        let wanted = self.restoring || (self.on && passed(self.last_at_ms, EVERY_MS));
        wanted && passed(self.failed_at_ms, if self.restoring { RESTORE_AGAIN_MS } else { HOUR_MS })
    }

    fn status(&self) -> BackupStatus {
        BackupStatus {
            on: self.on,
            has_key: !self.key.is_empty() && self.trouble != Some(BackupTrouble::NeedsKey),
            last_at_ms: self.last_at_ms,
            size: self.size,
            restoring: self.restoring,
            trouble: self.trouble,
        }
    }
}

fn deflate(plain: &[u8]) -> Result<Vec<u8>> {
    let failed = |e: std::io::Error| Error::Internal(format!("compressing the backup: {e}"));
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(plain).map_err(failed)?;
    encoder.finish().map_err(failed)
}

fn inflate(packed: &[u8]) -> Result<Vec<u8>> {
    let mut plain = Vec::new();
    DeflateDecoder::new(packed).read_to_end(&mut plain).map_err(|_| cannot_open())?;
    Ok(plain)
}

fn cannot_open() -> Error {
    Error::Mls("the chat backup can't be opened".into())
}

/// Whether a backup failed for good: it can't be opened, or its file is gone.
fn is_beyond_help(e: &Error) -> bool {
    matches!(e, Error::Mls(_) | Error::Server { status: 404, .. })
}

/// Binds a header to the account, so the server can't pass one off as
/// another's.
fn bound_to(account_id: &[u8]) -> Vec<u8> {
    [b"messenger backup v1".as_slice(), account_id].concat()
}

impl Client {
    /// The chat backup, as far as this device knows. Doesn't ask the server.
    pub fn backup_status(&self) -> Result<BackupStatus> {
        Ok(load(&self.lock()?.conn)?.status())
    }

    /// Backs the chats up from now on, once a day, and right away. This
    /// device needs to have seen the recovery key for that: if it hasn't
    /// (`BackupStatus::has_key`), it has to be typed once.
    pub fn turn_on_backup(&self, recovery_key: Option<&str>) -> Result<()> {
        if let Some(typed) = recovery_key {
            let recovery = RecoveryKey::parse(typed)?;
            keep_key(&self.lock()?.conn, &recovery)?;
        }
        let state = load(&self.lock()?.conn)?;
        if state.restoring {
            return Err(Error::InvalidInput("your chats are still coming back from the last backup".into()));
        }
        if !state.status().has_key {
            return Err(Error::BadRecoveryKey);
        }
        let _one = self.one_backup()?;
        let there = match self.stored_backup() {
            // The key is ours for sure, and nothing is there to be replaced:
            // the first one goes up once there's a connection.
            Err(Error::Network(_)) if recovery_key.is_none() && state.trouble.is_none() => {
                return self.change_backup(|state| state.on = true);
            }
            there => there?,
        };
        // One from before, or from another device of ours, may have what this
        // device doesn't. It's about to be replaced, so that comes over first.
        if let Some(there) = there.filter(|b| !b.ours || state.last_at_ms.is_none()) {
            match self.open_backup(&there, &state) {
                Ok(contents) => self.bring_back(contents)?,
                Err(e) if is_beyond_help(&e) => log::warn!("the backup that's there can't be used: {e}"),
                // It may work later, or in a newer app: it isn't replaced.
                Err(e) => return Err(e),
            }
        }
        match self.make_backup(true) {
            Err(Error::Server { code, .. }) if code == error_code::BACKUP_KEY => {
                // Not this account's key: nothing of it is of use.
                self.change_backup(|state| {
                    *state = State { restored: std::mem::take(&mut state.restored), ..State::default() }
                })?;
                Err(Error::BadRecoveryKey)
            }
            result => result,
        }
    }

    /// Stops backing up, and deletes the backup on the server. Needs the
    /// server: if it can't be reached, nothing has changed.
    pub fn turn_off_backup(&self) -> Result<()> {
        let _one = self.one_backup()?;
        self.with_signer(|signer| self.api.delete_backup(signer))?;
        self.change_backup(|state| {
            (state.on, state.restoring, state.size) = (false, false, 0);
            (state.last_at_ms, state.failed_at_ms, state.trouble) = (None, None, None);
            state.digest.clear();
        })
    }

    /// Backs up now, for someone who asks for it. If the chats are still to
    /// come back, tries that again.
    pub fn back_up_now(&self) -> Result<()> {
        let status = self.backup_status()?;
        if status.restoring {
            return self.restore_backup();
        }
        if !status.on {
            return Err(Error::InvalidInput("the chat backup isn't on".into()));
        }
        let _one = self.one_backup()?;
        self.make_backup(false)
    }

    pub(crate) fn backup_is_due(&self) -> Result<bool> {
        let state = self.lock()?;
        Ok(state.account.is_some() && load(&state.conn)?.is_due(self.now()))
    }

    /// Makes the backup, or brings it back, if it's time.
    pub(crate) fn see_to_backup(&self) {
        let result = (|| {
            if !self.backup_is_due()? {
                return Ok(());
            }
            let _one = self.one_backup()?;
            // Another thread may have seen to it meanwhile.
            let state = load(&self.lock()?.conn)?;
            match state.is_due(self.now()) {
                true if state.restoring => self.fetch_backup(),
                true => self.make_backup(false),
                false => Ok(()),
            }
        })();
        if let Err(e) = result {
            log::warn!("the chat backup will be tried again: {e}");
        }
    }

    /// Fetches the backup after recovering and adds it to what's here.
    pub(crate) fn restore_backup(&self) -> Result<()> {
        let _one = self.one_backup()?;
        self.fetch_backup()
    }

    fn one_backup(&self) -> Result<std::sync::MutexGuard<'_, ()>> {
        self.backing_up.lock().map_err(|_| Error::Internal("a backup stopped halfway".into()))
    }

    fn change_backup(&self, change: impl FnOnce(&mut State)) -> Result<()> {
        self.with_tx(|ctx| {
            let mut state = load(ctx.conn)?;
            change(&mut state);
            save(ctx.conn, &state)
        })
    }

    fn with_signer<T>(&self, ask: impl FnOnce(&RequestSigner<'_>) -> Result<T>) -> Result<T> {
        let (account, signer) = self.identity()?;
        let sign = |payload: &[u8]| keys::sign(&signer, payload);
        ask(&RequestSigner { account_id: &account.account_id, device_id: account.device_id(), sign: &sign })
    }

    fn stored_backup(&self) -> Result<Option<StoredBackup>> {
        self.with_signer(|signer| self.api.backup(signer))
    }

    fn make_backup(&self, take_over: bool) -> Result<()> {
        let result = self.upload_backup(take_over);
        let now = self.now();
        self.change_backup(|state| match &result {
            Ok((digest, size)) => {
                (state.on, state.trouble, state.failed_at_ms) = (true, None, None);
                (state.last_at_ms, state.digest) = (Some(now), digest.clone());
                state.size = size.unwrap_or(state.size);
            }
            Err(e) => {
                state.failed_at_ms = Some(now);
                if let Error::Server { status, code, .. } = e {
                    match code.as_str() {
                        error_code::BACKUP_KEY => (state.on, state.trouble) = (false, Some(BackupTrouble::NeedsKey)),
                        error_code::BACKUP_ELSEWHERE => {
                            (state.on, state.trouble) = (false, Some(BackupTrouble::Elsewhere))
                        }
                        _ if *status == 413 => state.trouble = Some(BackupTrouble::TooBig),
                        _ => {}
                    }
                }
            }
        })?;
        result.map(|_| ())
    }

    /// Uploads what's here, unless the server has just that already. Returns
    /// the digest of it, and its size on the server if it went up.
    fn upload_backup(&self, take_over: bool) -> Result<(Vec<u8>, Option<u64>)> {
        let (state, plain) = {
            let db = self.lock()?;
            let chats = store::conversations(&db.conn)?;
            let going_on = chats.iter().filter(|c| c.active).map(|c| hex::encode(&c.id));
            // Those that came back and aren't gone on with yet stay so if
            // this one is ever needed.
            let state = load(&db.conn)?;
            let waiting = chats.iter().filter(|c| c.not_joined_yet()).map(|c| hex::encode(&c.id));
            let going_on = going_on.chain(waiting.filter(|id| state.restored.contains(id))).collect();
            let contents = Contents { archive: for_backup(&db.conn)?, going_on };
            (state, serde_json::to_vec(&contents)?)
        };
        let digest = Sha256::digest(&plain).to_vec();
        if digest == state.digest && self.stored_backup()?.is_some_and(|b| b.ours) {
            return Ok((digest, None));
        }
        let packed = deflate(&plain)?;
        drop(plain);
        let file = self.upload_sealed(&packed)?;
        let size = packed.len() as u64;
        let request = PutBackupRequest {
            blob_id: file.blob_id.clone(),
            sealed: self.seal_header(&Header { v: VERSION, file }, &state.key)?,
            recovery_key: state.recovery_key,
            take_over,
        };
        self.with_signer(|signer| self.api.put_backup(&request, signer))?;
        Ok((digest, Some(size)))
    }

    fn seal_header(&self, header: &Header, key: &[u8]) -> Result<Vec<u8>> {
        let (account, _) = self.identity()?;
        let nonce = keys::random_bytes::<NONCE_LEN>()?;
        let sealed = self
            .crypto
            .aead_encrypt(
                AeadType::Aes256Gcm,
                key,
                &serde_json::to_vec(header)?,
                &nonce,
                &bound_to(&account.account_id),
            )
            .map_err(|_| Error::Internal("sealing the backup failed".into()))?;
        Ok([nonce.as_slice(), &sealed].concat())
    }

    fn open_header(&self, sealed: &[u8], key: &[u8]) -> Result<Header> {
        let (account, _) = self.identity()?;
        let (nonce, sealed) = sealed.split_at_checked(NONCE_LEN).ok_or_else(cannot_open)?;
        let plain = self
            .crypto
            .aead_decrypt(AeadType::Aes256Gcm, key, sealed, nonce, &bound_to(&account.account_id))
            .map_err(|_| cannot_open())?;
        let header: Header = serde_json::from_slice(&plain).map_err(|_| cannot_open())?;
        if header.v != VERSION {
            return Err(Error::InvalidInput("this backup comes from a newer app; update the app".into()));
        }
        Ok(header)
    }

    fn open_backup(&self, there: &StoredBackup, state: &State) -> Result<Contents> {
        let header = self.open_header(&there.sealed, &state.key)?;
        let packed = self.fetch_sealed(&header.file)?;
        serde_json::from_slice(&inflate(&packed)?).map_err(|_| cannot_open())
    }

    fn bring_back(&self, contents: Contents) -> Result<()> {
        self.take_in(&contents.archive, |ctx| {
            let mut state = load(ctx.conn)?;
            state.restored.extend(contents.going_on);
            state.restoring = false;
            save(ctx.conn, &state)
        })
    }

    fn fetch_backup(&self) -> Result<()> {
        let state = load(&self.lock()?.conn)?;
        if !state.restoring {
            return Ok(());
        }
        let result = (|| {
            let Some(there) = self.stored_backup()? else {
                return self.change_backup(|state| state.restoring = false);
            };
            self.bring_back(self.open_backup(&there, &state)?)?;
            // It was on before, so it stays on: the next one is from here.
            self.change_backup(|state| (state.on, state.size, state.failed_at_ms) = (true, there.size, None))
        })();
        if let Err(e) = &result {
            // What may pass is tried again. Otherwise it stays off, so that
            // what's there isn't replaced unasked.
            let newer = matches!(e, Error::InvalidInput(_));
            let now = self.now();
            self.change_backup(|state| {
                state.failed_at_ms = Some(now);
                if newer || is_beyond_help(e) {
                    (state.restoring, state.trouble) = (false, Some(BackupTrouble::NotOpened));
                }
            })?;
        }
        result
    }
}
