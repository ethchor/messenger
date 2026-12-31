//! SQLite storage. Every function runs synchronously on a connection the caller
//! holds; handlers call them through `AppState::with_db`.

use std::path::Path;

use messenger_protocol::api::{Envelope, MailboxBatch, MessageKind, PushTarget};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS accounts (
    account_id   BLOB PRIMARY KEY,
    username     TEXT NOT NULL UNIQUE,
    identity_key BLOB NOT NULL,
    recovery_key BLOB NOT NULL,
    intro_inbox  BLOB NOT NULL,
    created_at   INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS key_packages (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id  BLOB NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
    data        BLOB NOT NULL,
    last_resort INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS key_packages_by_account ON key_packages(account_id, last_resort, id);

-- One row per mailbox: the next sequence number and the latest commit, which
-- the compare-and-swap ordering rule checks against.
CREATE TABLE IF NOT EXISTS mailboxes (
    mailbox           BLOB PRIMARY KEY,
    next_seq          INTEGER NOT NULL,
    latest_commit_seq INTEGER,
    updated_at        INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE IF NOT EXISTS messages (
    mailbox       BLOB NOT NULL,
    seq           INTEGER NOT NULL,
    client_msg_id BLOB NOT NULL,
    kind          INTEGER NOT NULL,
    payload       BLOB NOT NULL,
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (mailbox, seq)
) WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS messages_dedup ON messages(mailbox, client_msg_id);
CREATE INDEX IF NOT EXISTS messages_by_age ON messages(created_at);

-- Where to push each account's device (see push/mod.rs). One per account.
CREATE TABLE IF NOT EXISTS push_targets (
    account_id BLOB PRIMARY KEY REFERENCES accounts(account_id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    target     TEXT NOT NULL,
    updated_at INTEGER NOT NULL
) WITHOUT ROWID;

-- Each account's wake token. A post naming it wakes the account's device.
CREATE TABLE IF NOT EXISTS wake_tokens (
    token      BLOB PRIMARY KEY,
    account_id BLOB NOT NULL UNIQUE REFERENCES accounts(account_id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL
) WITHOUT ROWID;

-- Keys the server makes for itself, like its VAPID key.
CREATE TABLE IF NOT EXISTS server_keys (
    name  TEXT PRIMARY KEY,
    value BLOB NOT NULL
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS accounts_by_intro_inbox ON accounts(intro_inbox);

-- Encrypted files (see blobs.rs). `completed_at` stays NULL until the file
-- has arrived and matched its digest. Files live on disk, by id.
CREATE TABLE IF NOT EXISTS blobs (
    id           BLOB PRIMARY KEY,
    account_id   BLOB NOT NULL,
    size         INTEGER NOT NULL,
    digest       BLOB NOT NULL,
    created_at   INTEGER NOT NULL,
    completed_at INTEGER
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS blobs_by_account ON blobs(account_id, created_at);
CREATE INDEX IF NOT EXISTS blobs_by_age ON blobs(created_at);
"#;

/// Changes after the first schema, applied once each in order (`PRAGMA
/// user_version` counts them).
const MIGRATIONS: &[&str] = &[
    // 1: several devices per account (docs/LINKED-DEVICES.md). Each existing
    // account's one device becomes its first device, whose key is the
    // account key, with the account's invitation inbox; its key packages
    // and push target move to it.
    r#"
    CREATE TABLE IF NOT EXISTS devices (
        device_id   BLOB PRIMARY KEY,
        account_id  BLOB NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
        device_key  BLOB NOT NULL,
        certificate BLOB NOT NULL DEFAULT x'',
        intro_inbox BLOB NOT NULL UNIQUE,
        name        TEXT NOT NULL DEFAULT '',
        added_at    INTEGER NOT NULL,
        last_seen   INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE INDEX IF NOT EXISTS devices_by_account ON devices(account_id);
    INSERT INTO devices (device_id, account_id, device_key, intro_inbox, added_at, last_seen)
        SELECT randomblob(16), account_id, identity_key, intro_inbox, created_at, created_at FROM accounts;

    ALTER TABLE key_packages ADD COLUMN device_id BLOB;
    UPDATE key_packages SET device_id = (SELECT d.device_id FROM devices d WHERE d.account_id = key_packages.account_id);
    CREATE INDEX IF NOT EXISTS key_packages_by_device ON key_packages(device_id, last_resort, id);

    CREATE TABLE push_targets_by_device (
        device_id  BLOB PRIMARY KEY REFERENCES devices(device_id) ON DELETE CASCADE,
        account_id BLOB NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
        kind       TEXT NOT NULL,
        target     TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    INSERT INTO push_targets_by_device (device_id, account_id, kind, target, updated_at)
        SELECT d.device_id, p.account_id, p.kind, p.target, p.updated_at
        FROM push_targets p JOIN devices d ON d.account_id = p.account_id;
    DROP TABLE push_targets;
    ALTER TABLE push_targets_by_device RENAME TO push_targets;
    CREATE INDEX IF NOT EXISTS push_targets_by_account ON push_targets(account_id);

    -- Sealed bundles from an existing device to a new one, kept briefly.
    CREATE TABLE IF NOT EXISTS links (
        link_id    BLOB PRIMARY KEY,
        account_id BLOB NOT NULL,
        sealed     BLOB NOT NULL,
        created_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    "#,
    // 2: signing up by invitation. A code is kept only as its SHA-256, and
    // goes once it's used or has expired, so who invited whom isn't kept.
    // created_by is NULL for codes the server's operator made.
    r#"
    CREATE TABLE IF NOT EXISTS invites (
        code_hash  BLOB PRIMARY KEY,
        created_by BLOB,
        created_at INTEGER NOT NULL,
        expires_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE INDEX IF NOT EXISTS invites_by_creator ON invites(created_by);
    "#,
    // 3: calls. A device can have a second push target, only for rings: an
    // iPhone's VoIP token.
    r#"
    CREATE TABLE push_targets_by_purpose (
        device_id  BLOB NOT NULL REFERENCES devices(device_id) ON DELETE CASCADE,
        purpose    TEXT NOT NULL,
        account_id BLOB NOT NULL REFERENCES accounts(account_id) ON DELETE CASCADE,
        kind       TEXT NOT NULL,
        target     TEXT NOT NULL,
        updated_at INTEGER NOT NULL,
        PRIMARY KEY (device_id, purpose)
    ) WITHOUT ROWID;
    INSERT INTO push_targets_by_purpose (device_id, purpose, account_id, kind, target, updated_at)
        SELECT device_id, 'wake', account_id, kind, target, updated_at FROM push_targets;
    DROP TABLE push_targets;
    ALTER TABLE push_targets_by_purpose RENAME TO push_targets;
    CREATE INDEX IF NOT EXISTS push_targets_by_account ON push_targets(account_id);
    "#,
    // 4: chat backups (see backups.rs), one per account. The file is one of
    // `blobs`, which stays for as long as it's named here.
    r#"
    CREATE TABLE IF NOT EXISTS backups (
        account_id BLOB PRIMARY KEY REFERENCES accounts(account_id) ON DELETE CASCADE,
        device_id  BLOB NOT NULL,
        blob_id    BLOB NOT NULL,
        sealed     BLOB NOT NULL,
        created_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    "#,
];

/// How long a link bundle waits for the new device.
pub const LINK_TTL_MS: i64 = 10 * 60 * 1000;

/// Messages returned per mailbox per fetch.
pub const PAGE_SIZE: usize = 100;
/// Soft cap on payload bytes in one fetch response.
pub const MAX_FETCH_BYTES: usize = 8 * 1024 * 1024;
/// Most key packages one account may have stored.
pub const MAX_KEY_PACKAGES: i64 = 200;
/// One-time key packages older than this don't count, so their device sends
/// new ones. They stay valid for longer (28 days from older apps): whoever was
/// away still has to be able to check one when they read who it brought in.
pub const KEY_PACKAGE_FRESH_MS: i64 = 14 * 24 * 60 * 60 * 1000;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute_batch(SCHEMA)?;
    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(version.max(0) as usize) {
        conn.execute_batch(&format!("BEGIN; {sql}; PRAGMA user_version = {}; COMMIT;", index + 1))?;
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct Account {
    pub account_id: Vec<u8>,
    pub username: String,
    /// The account key: it vouches for the account's devices, and is the
    /// key of its first device.
    pub identity_key: Vec<u8>,
    pub recovery_key: Vec<u8>,
    /// The first device's invitation inbox.
    pub intro_inbox: Vec<u8>,
    /// The device that signed the request, when this came from
    /// `auth::authenticate`; empty otherwise.
    pub device_id: Vec<u8>,
}

fn account_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        account_id: row.get(0)?,
        username: row.get(1)?,
        identity_key: row.get(2)?,
        recovery_key: row.get(3)?,
        intro_inbox: row.get(4)?,
        device_id: Vec::new(),
    })
}

const ACCOUNT_COLUMNS: &str = "account_id, username, identity_key, recovery_key, intro_inbox";

/// Inserts an account; returns `false` if the username is taken.
pub fn insert_account(conn: &Connection, account: &Account) -> rusqlite::Result<bool> {
    let result = conn.execute(
        "INSERT INTO accounts (account_id, username, identity_key, recovery_key, intro_inbox, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            account.account_id,
            account.username,
            account.identity_key,
            account.recovery_key,
            account.intro_inbox,
            now_ms()
        ],
    );
    match result {
        Ok(_) => {
            insert_first_device(conn, &account.account_id, &account.identity_key, &account.intro_inbox)?;
            Ok(true)
        }
        Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::ConstraintViolation => Ok(false),
        Err(e) => Err(e),
    }
}

/// How a sign-up went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignUp {
    Done,
    UsernameTaken,
    /// No such invite, or it's been used or has expired.
    BadInvite,
}

/// Makes the account, using up the invite with `invite` as its hash if one
/// is needed, together: a sign-up that fails leaves the invite as it was.
/// A taken username is reported first, so an app retrying a sign-up whose
/// answer it lost learns its account exists (and recovers it) rather than
/// that its invite was used.
pub fn sign_up(conn: &mut Connection, account: &Account, invite: Option<&[u8]>) -> rusqlite::Result<SignUp> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let taken: bool =
        tx.query_row("SELECT EXISTS(SELECT 1 FROM accounts WHERE username = ?1)", params![account.username], |row| {
            row.get(0)
        })?;
    if taken {
        return Ok(SignUp::UsernameTaken);
    }
    if let Some(hash) = invite {
        let used =
            tx.execute("DELETE FROM invites WHERE code_hash = ?1 AND expires_at > ?2", params![hash, now_ms()])?;
        if used == 0 {
            return Ok(SignUp::BadInvite);
        }
    }
    if !insert_account(&tx, account)? {
        return Ok(SignUp::UsernameTaken);
    }
    tx.commit()?;
    Ok(SignUp::Done)
}

/// Keeps a new invite (by its hash). For an account's own, false when it
/// already has `max_open` waiting to be used.
pub fn insert_invite(
    conn: &mut Connection,
    code_hash: &[u8],
    created_by: Option<&[u8]>,
    expires_at: i64,
    max_open: usize,
) -> rusqlite::Result<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let now = now_ms();
    if let Some(account_id) = created_by {
        let open: i64 = tx.query_row(
            "SELECT COUNT(*) FROM invites WHERE created_by = ?1 AND expires_at > ?2",
            params![account_id, now],
            |row| row.get(0),
        )?;
        if open as usize >= max_open {
            return Ok(false);
        }
    }
    tx.execute(
        "INSERT INTO invites (code_hash, created_by, created_at, expires_at) VALUES (?1, ?2, ?3, ?4)",
        params![code_hash, created_by, now, expires_at],
    )?;
    tx.commit()?;
    Ok(true)
}

/// Forgets invites that have expired.
pub fn delete_expired_invites(conn: &Connection, now: i64) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM invites WHERE expires_at <= ?1", params![now])
}

/// The device an account starts with: its key is the account key.
fn insert_first_device(conn: &Connection, account_id: &[u8], key: &[u8], intro_inbox: &[u8]) -> rusqlite::Result<()> {
    let now = now_ms();
    conn.execute(
        "INSERT INTO devices (device_id, account_id, device_key, intro_inbox, added_at, last_seen) \
         VALUES (randomblob(16), ?1, ?2, ?3, ?4, ?4)",
        params![account_id, key, intro_inbox, now],
    )?;
    Ok(())
}

pub fn account_by_username(conn: &Connection, username: &str) -> rusqlite::Result<Option<Account>> {
    conn.query_row(
        &format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE username = ?1"),
        params![username],
        account_from_row,
    )
    .optional()
}

/// When an account was made, in ms.
pub fn account_made_at(conn: &Connection, account_id: &[u8]) -> rusqlite::Result<i64> {
    conn.query_row("SELECT created_at FROM accounts WHERE account_id = ?1", params![account_id], |r| r.get(0))
}

pub fn account_by_id(conn: &Connection, account_id: &[u8]) -> rusqlite::Result<Option<Account>> {
    conn.query_row(
        &format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE account_id = ?1"),
        params![account_id],
        account_from_row,
    )
    .optional()
}

/// Points the account at a new device key and invitation inbox, and drops key
/// packages made with the old key.
pub fn replace_device(
    conn: &mut Connection,
    account_id: &[u8],
    identity_key: &[u8],
    intro_inbox: &[u8],
) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE accounts SET identity_key = ?2, intro_inbox = ?3 WHERE account_id = ?1",
        params![account_id, identity_key, intro_inbox],
    )?;
    tx.execute("DELETE FROM key_packages WHERE account_id = ?1", params![account_id])?;
    // Every device goes, with its pushes and the wake token; the device
    // recovering is the first device of a new list.
    tx.execute("DELETE FROM push_targets WHERE account_id = ?1", params![account_id])?;
    tx.execute("DELETE FROM wake_tokens WHERE account_id = ?1", params![account_id])?;
    tx.execute("DELETE FROM devices WHERE account_id = ?1", params![account_id])?;
    insert_first_device(&tx, account_id, identity_key, intro_inbox)?;
    tx.commit()
}

/// Deletes an account, its key packages and its invitation inbox. The
/// username is free again afterwards. Group mailboxes can't be tied to an
/// account and age out with the retention sweep.
pub fn delete_account(conn: &mut Connection, account: &Account) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    // Every device's invitation inbox goes too.
    for inbox in devices(&tx, &account.account_id)?.into_iter().map(|d| d.intro_inbox) {
        tx.execute("DELETE FROM messages WHERE mailbox = ?1", params![inbox])?;
        tx.execute("DELETE FROM mailboxes WHERE mailbox = ?1", params![inbox])?;
    }
    tx.execute("DELETE FROM devices WHERE account_id = ?1", params![account.account_id])?;
    tx.execute("DELETE FROM key_packages WHERE account_id = ?1", params![account.account_id])?;
    tx.execute("DELETE FROM push_targets WHERE account_id = ?1", params![account.account_id])?;
    tx.execute("DELETE FROM wake_tokens WHERE account_id = ?1", params![account.account_id])?;
    tx.execute("DELETE FROM invites WHERE created_by = ?1", params![account.account_id])?;
    tx.execute("DELETE FROM backups WHERE account_id = ?1", params![account.account_id])?;
    tx.execute("DELETE FROM accounts WHERE account_id = ?1", params![account.account_id])?;
    tx.execute("DELETE FROM messages WHERE mailbox = ?1", params![account.intro_inbox])?;
    tx.execute("DELETE FROM mailboxes WHERE mailbox = ?1", params![account.intro_inbox])?;
    tx.commit()
}

/// Removes every key package of an account, so nobody can invite it until a
/// device uploads new ones.
pub fn delete_key_packages(conn: &Connection, account_id: &[u8]) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM key_packages WHERE account_id = ?1", params![account_id])
}

/// The old key may be in someone's hands, so the backup it opens goes with
/// it. Returns the files to delete.
pub fn set_recovery_key(
    conn: &mut Connection,
    account_id: &[u8],
    recovery_key: &[u8],
) -> rusqlite::Result<Vec<Vec<u8>>> {
    let tx = conn.transaction()?;
    tx.execute("UPDATE accounts SET recovery_key = ?2 WHERE account_id = ?1", params![account_id, recovery_key])?;
    let gone = drop_backup(&tx, account_id)?;
    tx.commit()?;
    Ok(gone)
}

/// An account's chat backup.
pub struct Backup {
    pub device_id: Vec<u8>,
    pub blob_id: Vec<u8>,
    pub sealed: Vec<u8>,
    pub size: u64,
    pub created_at: i64,
}

pub fn backup(conn: &Connection, account_id: &[u8]) -> rusqlite::Result<Option<Backup>> {
    conn.query_row(
        "SELECT k.device_id, k.blob_id, k.sealed, b.size, k.created_at FROM backups k JOIN blobs b ON b.id = k.blob_id \
         WHERE k.account_id = ?1",
        params![account_id],
        |r| {
            Ok(Backup {
                device_id: r.get(0)?,
                blob_id: r.get(1)?,
                sealed: r.get(2)?,
                size: r.get::<_, i64>(3)?.max(0) as u64,
                created_at: r.get(4)?,
            })
        },
    )
    .optional()
}

#[derive(Debug, PartialEq, Eq)]
pub enum PutBackup {
    /// In place; these files, of the one before, are to be deleted.
    Done(Vec<Vec<u8>>),
    /// No such finished upload of this account.
    NoFile,
    /// Another device of the account makes the backups.
    Elsewhere,
}

/// Makes an uploaded file the account's backup. Another device's is only
/// replaced if that device is gone, or with `take_over`.
pub fn put_backup(
    conn: &mut Connection,
    account: &Account,
    blob_id: &[u8],
    sealed: &[u8],
    take_over: bool,
) -> rusqlite::Result<PutBackup> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let uploaded: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM blobs WHERE id = ?1 AND account_id = ?2 AND completed_at IS NOT NULL)",
        params![blob_id, account.account_id],
        |r| r.get(0),
    )?;
    if !uploaded {
        return Ok(PutBackup::NoFile);
    }
    let elsewhere: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM backups k JOIN devices d ON d.device_id = k.device_id \
         WHERE k.account_id = ?1 AND k.device_id != ?2)",
        params![account.account_id, account.device_id],
        |r| r.get(0),
    )?;
    if elsewhere && !take_over {
        return Ok(PutBackup::Elsewhere);
    }
    let before: Option<Vec<u8>> = tx
        .query_row("SELECT blob_id FROM backups WHERE account_id = ?1", params![account.account_id], |r| r.get(0))
        .optional()?;
    // Asked for twice, it's the same file.
    let gone = if before.as_deref() == Some(blob_id) { Vec::new() } else { drop_backup(&tx, &account.account_id)? };
    tx.execute(
        "INSERT OR REPLACE INTO backups (account_id, device_id, blob_id, sealed, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![account.account_id, account.device_id, blob_id, sealed, now_ms()],
    )?;
    tx.commit()?;
    Ok(PutBackup::Done(gone))
}

/// Forgets an account's backup and its file. Returns the files to delete.
pub fn drop_backup(conn: &Connection, account_id: &[u8]) -> rusqlite::Result<Vec<Vec<u8>>> {
    let file: Option<Vec<u8>> = conn
        .query_row("SELECT blob_id FROM backups WHERE account_id = ?1", params![account_id], |r| r.get(0))
        .optional()?;
    conn.execute("DELETE FROM backups WHERE account_id = ?1", params![account_id])?;
    if let Some(file) = &file {
        conn.execute("DELETE FROM blobs WHERE id = ?1", params![file])?;
    }
    Ok(file.into_iter().collect())
}

pub fn store_key_packages(
    conn: &mut Connection,
    account_id: &[u8],
    device_id: &[u8],
    key_packages: &[Vec<u8>],
    last_resort: Option<&[u8]>,
) -> rusqlite::Result<Result<(), String>> {
    let tx = conn.transaction()?;
    let now = now_ms();
    if !key_packages.is_empty() {
        // New ones take the place of the old.
        tx.execute(
            "DELETE FROM key_packages WHERE device_id = ?1 AND last_resort = 0 AND created_at < ?2",
            params![device_id, now - KEY_PACKAGE_FRESH_MS],
        )?;
    }
    let existing: i64 = tx.query_row(
        "SELECT COUNT(*) FROM key_packages WHERE device_id = ?1 AND last_resort = 0",
        params![device_id],
        |row| row.get(0),
    )?;
    if existing + key_packages.len() as i64 > MAX_KEY_PACKAGES {
        return Ok(Err(format!("at most {MAX_KEY_PACKAGES} key packages may be stored")));
    }
    for data in key_packages {
        tx.execute(
            "INSERT INTO key_packages (account_id, device_id, data, last_resort, created_at) VALUES (?1, ?2, ?3, 0, ?4)",
            params![account_id, device_id, data, now],
        )?;
    }
    if let Some(data) = last_resort {
        tx.execute("DELETE FROM key_packages WHERE device_id = ?1 AND last_resort = 1", params![device_id])?;
        tx.execute(
            "INSERT INTO key_packages (account_id, device_id, data, last_resort, created_at) VALUES (?1, ?2, ?3, 1, ?4)",
            params![account_id, device_id, data, now],
        )?;
    }
    tx.commit()?;
    Ok(Ok(()))
}

/// (regular key packages that aren't old, whether a last-resort one exists)
pub fn key_package_count(conn: &Connection, device_id: &[u8]) -> rusqlite::Result<(u32, bool)> {
    conn.query_row(
        "SELECT COALESCE(SUM(last_resort = 0 AND created_at >= ?2), 0), COALESCE(MAX(last_resort), 0)
         FROM key_packages WHERE device_id = ?1",
        params![device_id, now_ms() - KEY_PACKAGE_FRESH_MS],
        |row| Ok((row.get::<_, i64>(0)? as u32, row.get::<_, i64>(1)? == 1)),
    )
}

/// Hands out the newest regular key package and deletes it, or the last-resort
/// one (kept) when none are left, or when `one_time` is false because this
/// device's regular ones are going out too fast. Key packages expire, and an
/// expired one can't add anyone: only one that's still `valid` goes out. When
/// the newest isn't, the older ones aren't either.
pub fn claim_key_package(
    conn: &mut Connection,
    device_id: &[u8],
    one_time: bool,
    valid: impl Fn(&[u8]) -> bool,
) -> rusqlite::Result<Option<Vec<u8>>> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let newest = |last_resort: bool| -> rusqlite::Result<Option<(i64, Vec<u8>)>> {
        let found = tx
            .query_row(
                "SELECT id, data FROM key_packages WHERE device_id = ?1 AND last_resort = ?2 ORDER BY id DESC LIMIT 1",
                params![device_id, last_resort],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(found.filter(|(_, data): &(i64, Vec<u8>)| valid(data)))
    };
    let regular = if one_time { newest(false)? } else { None };
    let data = match regular {
        Some((id, data)) => {
            tx.execute("DELETE FROM key_packages WHERE id = ?1", params![id])?;
            Some(data)
        }
        None => newest(true)?.map(|(_, data)| data),
    };
    tx.commit()?;
    Ok(data)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostOutcome {
    Accepted {
        seq: u64,
    },
    /// A retry of a post already accepted, at this sequence number.
    Duplicate {
        seq: u64,
    },
    /// `prev_commit_seq` did not match; carries the mailbox's latest commit.
    Conflict {
        latest_commit_seq: Option<u64>,
    },
}

/// Appends a message under the compare-and-swap ordering rule. Idempotent per
/// `client_msg_id`.
pub fn post_message(
    conn: &mut Connection,
    mailbox: &[u8],
    client_msg_id: &[u8],
    kind: MessageKind,
    prev_commit_seq: Option<u64>,
    payload: &[u8],
) -> rusqlite::Result<PostOutcome> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing: Option<i64> = tx
        .query_row(
            "SELECT seq FROM messages WHERE mailbox = ?1 AND client_msg_id = ?2",
            params![mailbox, client_msg_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(seq) = existing {
        return Ok(PostOutcome::Duplicate { seq: seq as u64 });
    }
    let (next_seq, latest_commit): (i64, Option<i64>) = tx
        .query_row("SELECT next_seq, latest_commit_seq FROM mailboxes WHERE mailbox = ?1", params![mailbox], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?
        .unwrap_or((1, None));
    let latest_commit = latest_commit.map(|s| s as u64);
    // Invitations are in no order with commits. Held to it, anyone could keep
    // someone from getting any by leaving a commit where they go.
    if kind != MessageKind::Welcome && prev_commit_seq != latest_commit {
        return Ok(PostOutcome::Conflict { latest_commit_seq: latest_commit });
    }
    let now = now_ms();
    tx.execute(
        "INSERT INTO messages (mailbox, seq, client_msg_id, kind, payload, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![mailbox, next_seq, client_msg_id, kind.as_i64(), payload, now],
    )?;
    let new_latest = if kind == MessageKind::Commit { Some(next_seq) } else { latest_commit.map(|s| s as i64) };
    tx.execute(
        "INSERT INTO mailboxes (mailbox, next_seq, latest_commit_seq, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(mailbox) DO UPDATE SET next_seq = excluded.next_seq,
             latest_commit_seq = excluded.latest_commit_seq, updated_at = excluded.updated_at",
        params![mailbox, next_seq + 1, new_latest, now],
    )?;
    tx.commit()?;
    Ok(PostOutcome::Accepted { seq: next_seq as u64 })
}

// ---- push ----

pub fn server_key(conn: &Connection, name: &str) -> rusqlite::Result<Option<Vec<u8>>> {
    conn.query_row("SELECT value FROM server_keys WHERE name = ?1", params![name], |row| row.get(0)).optional()
}

pub fn set_server_key(conn: &Connection, name: &str, value: &[u8]) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO server_keys (name, value) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET value = excluded.value",
        params![name, value],
    )?;
    Ok(())
}

/// What a push target is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// Everything, rings too unless the device has a target for those.
    Wake,
    /// Rings only.
    Ring,
}

impl Purpose {
    fn as_str(self) -> &'static str {
        match self {
            Purpose::Wake => "wake",
            Purpose::Ring => "ring",
        }
    }
}

/// Sets where to push an account's device, replacing what was there for the
/// same purpose.
pub fn set_push_target(
    conn: &Connection,
    account_id: &[u8],
    device_id: &[u8],
    purpose: Purpose,
    kind: &str,
    target: &PushTarget,
) -> rusqlite::Result<()> {
    let json = serde_json::to_string(target).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    conn.execute(
        "INSERT INTO push_targets (device_id, account_id, kind, target, updated_at, purpose)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(device_id, purpose) DO UPDATE SET kind = excluded.kind, target = excluded.target,
             updated_at = excluded.updated_at",
        params![device_id, account_id, kind, json, now_ms(), purpose.as_str()],
    )?;
    Ok(())
}

/// Where to push an account's devices: one target for each device that has
/// any for `purpose`.
pub fn push_targets(conn: &Connection, account_id: &[u8], purpose: Purpose) -> rusqlite::Result<Vec<PushTarget>> {
    let mut stmt = conn.prepare_cached(match purpose {
        Purpose::Wake => "SELECT target FROM push_targets WHERE account_id = ?1 AND purpose = 'wake'",
        Purpose::Ring => {
            "SELECT target FROM push_targets p WHERE account_id = ?1 AND (purpose = 'ring' OR NOT EXISTS
                 (SELECT 1 FROM push_targets r WHERE r.device_id = p.device_id AND r.purpose = 'ring'))"
        }
    })?;
    let rows = stmt.query_map(params![account_id], |row| row.get::<_, String>(0))?;
    let mut targets = Vec::new();
    for json in rows {
        if let Ok(target) = serde_json::from_str(&json?) {
            targets.push(target);
        }
    }
    Ok(targets)
}

/// Removes the one target a push service reported gone; the account's other
/// devices keep theirs.
pub fn delete_push_target(conn: &Connection, account_id: &[u8], target: &PushTarget) -> rusqlite::Result<()> {
    let json = serde_json::to_string(target).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    conn.execute("DELETE FROM push_targets WHERE account_id = ?1 AND target = ?2", params![account_id, json])?;
    Ok(())
}

/// Stops pushes to one device. When no device of the account is pushed any
/// more, its wake token goes too.
pub fn delete_push(conn: &Connection, account_id: &[u8], device_id: &[u8]) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM push_targets WHERE device_id = ?1", params![device_id])?;
    let left: i64 =
        conn.query_row("SELECT COUNT(*) FROM push_targets WHERE account_id = ?1", params![account_id], |r| r.get(0))?;
    if left == 0 {
        conn.execute("DELETE FROM wake_tokens WHERE account_id = ?1", params![account_id])?;
    }
    Ok(())
}

pub fn wake_token(conn: &Connection, account_id: &[u8]) -> rusqlite::Result<Option<Vec<u8>>> {
    conn.query_row("SELECT token FROM wake_tokens WHERE account_id = ?1", params![account_id], |row| row.get(0))
        .optional()
}

/// Gives an account a new wake token; the old one stops working.
pub fn set_wake_token(conn: &Connection, account_id: &[u8], token: &[u8]) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM wake_tokens WHERE account_id = ?1", params![account_id])?;
    conn.execute(
        "INSERT INTO wake_tokens (token, account_id, created_at) VALUES (?1, ?2, ?3)",
        params![token, account_id, now_ms()],
    )?;
    Ok(())
}

/// The accounts behind these wake tokens (unknown tokens are skipped).
pub fn accounts_by_wake_tokens(conn: &Connection, tokens: &[Vec<u8>]) -> rusqlite::Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare_cached("SELECT account_id FROM wake_tokens WHERE token = ?1")?;
    let mut accounts = Vec::new();
    for token in tokens {
        if let Some(account) = stmt.query_row(params![token], |row| row.get::<_, Vec<u8>>(0)).optional()? {
            if !accounts.contains(&account) {
                accounts.push(account);
            }
        }
    }
    Ok(accounts)
}

/// The account whose device (any of them) receives invitations here.
pub fn account_by_intro_inbox(conn: &Connection, mailbox: &[u8]) -> rusqlite::Result<Option<Vec<u8>>> {
    conn.query_row("SELECT account_id FROM devices WHERE intro_inbox = ?1", params![mailbox], |row| row.get(0))
        .optional()
}

// ---- devices ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub device_id: Vec<u8>,
    pub account_id: Vec<u8>,
    pub device_key: Vec<u8>,
    pub certificate: Vec<u8>,
    pub intro_inbox: Vec<u8>,
    pub name: String,
    pub added_at: i64,
    pub last_seen: i64,
}

const DEVICE_COLUMNS: &str = "device_id, account_id, device_key, certificate, intro_inbox, name, added_at, last_seen";

fn device_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Device> {
    Ok(Device {
        device_id: row.get(0)?,
        account_id: row.get(1)?,
        device_key: row.get(2)?,
        certificate: row.get(3)?,
        intro_inbox: row.get(4)?,
        name: row.get(5)?,
        added_at: row.get(6)?,
        last_seen: row.get(7)?,
    })
}

/// An account's devices, oldest first.
pub fn devices(conn: &Connection, account_id: &[u8]) -> rusqlite::Result<Vec<Device>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {DEVICE_COLUMNS} FROM devices WHERE account_id = ?1 ORDER BY added_at, device_id"
    ))?;
    let rows = stmt.query_map(params![account_id], device_from_row)?;
    rows.collect()
}

pub fn device(conn: &Connection, account_id: &[u8], device_id: &[u8]) -> rusqlite::Result<Option<Device>> {
    conn.query_row(
        &format!("SELECT {DEVICE_COLUMNS} FROM devices WHERE account_id = ?1 AND device_id = ?2"),
        params![account_id, device_id],
        device_from_row,
    )
    .optional()
}

/// The device whose key is the account key: the one requests without a
/// device header come from.
pub fn first_device(conn: &Connection, account: &Account) -> rusqlite::Result<Option<Device>> {
    conn.query_row(
        &format!("SELECT {DEVICE_COLUMNS} FROM devices WHERE account_id = ?1 AND device_key = ?2"),
        params![account.account_id, account.identity_key],
        device_from_row,
    )
    .optional()
}

/// Adds a device. `false` if the account already has [`messenger_protocol::MAX_DEVICES`].
pub fn insert_device(conn: &mut Connection, device: &Device) -> rusqlite::Result<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let count: i64 =
        tx.query_row("SELECT COUNT(*) FROM devices WHERE account_id = ?1", params![device.account_id], |r| r.get(0))?;
    if count as usize >= messenger_protocol::MAX_DEVICES {
        return Ok(false);
    }
    let now = now_ms();
    tx.execute(
        &format!("INSERT INTO devices ({DEVICE_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)"),
        params![
            device.device_id,
            device.account_id,
            device.device_key,
            device.certificate,
            device.intro_inbox,
            device.name,
            now
        ],
    )?;
    tx.commit()?;
    Ok(true)
}

/// Removes a device with its key packages, push target and invitation inbox.
pub fn delete_device(conn: &mut Connection, account_id: &[u8], device_id: &[u8]) -> rusqlite::Result<bool> {
    let tx = conn.transaction()?;
    let Some(gone) = device(&tx, account_id, device_id)? else { return Ok(false) };
    tx.execute("DELETE FROM key_packages WHERE device_id = ?1", params![device_id])?;
    tx.execute("DELETE FROM push_targets WHERE device_id = ?1", params![device_id])?;
    tx.execute("DELETE FROM messages WHERE mailbox = ?1", params![gone.intro_inbox])?;
    tx.execute("DELETE FROM mailboxes WHERE mailbox = ?1", params![gone.intro_inbox])?;
    tx.execute("DELETE FROM devices WHERE device_id = ?1", params![device_id])?;
    tx.commit()?;
    Ok(true)
}

/// Notes that a device was just active, at most once a minute.
pub fn touch_device(conn: &Connection, device_id: &[u8]) -> rusqlite::Result<()> {
    let now = now_ms();
    conn.execute(
        "UPDATE devices SET last_seen = ?2 WHERE device_id = ?1 AND last_seen < ?2 - 60000",
        params![device_id, now],
    )?;
    Ok(())
}

// ---- link bundles ----

/// Leaves a sealed bundle for a new device. `false` if the id is taken.
pub fn put_link(conn: &Connection, link_id: &[u8], account_id: &[u8], sealed: &[u8]) -> rusqlite::Result<bool> {
    conn.execute("DELETE FROM links WHERE created_at < ?1", params![now_ms() - LINK_TTL_MS])?;
    let changed = conn.execute(
        "INSERT OR IGNORE INTO links (link_id, account_id, sealed, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![link_id, account_id, sealed, now_ms()],
    )?;
    Ok(changed == 1)
}

/// Hands out a bundle, once: it's deleted as it's read.
pub fn take_link(conn: &Connection, link_id: &[u8]) -> rusqlite::Result<Option<Vec<u8>>> {
    let sealed = conn
        .query_row(
            "SELECT sealed FROM links WHERE link_id = ?1 AND created_at >= ?2",
            params![link_id, now_ms() - LINK_TTL_MS],
            |r| r.get(0),
        )
        .optional()?;
    conn.execute("DELETE FROM links WHERE link_id = ?1", params![link_id])?;
    Ok(sealed)
}

/// Reads new messages for each cursor. Mailboxes with nothing new are left out.
pub fn fetch(conn: &Connection, cursors: &[(Vec<u8>, u64)]) -> rusqlite::Result<Vec<MailboxBatch>> {
    let mut batches = Vec::new();
    let mut total_bytes = 0usize;
    let mut select = conn.prepare_cached(
        "SELECT seq, client_msg_id, kind, payload FROM messages WHERE mailbox = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
    )?;
    let mut latest = conn.prepare_cached("SELECT latest_commit_seq, next_seq FROM mailboxes WHERE mailbox = ?1")?;
    for (mailbox, after) in cursors {
        if total_bytes >= MAX_FETCH_BYTES {
            break;
        }
        let mut messages = Vec::new();
        let mut more = false;
        let rows = select.query_map(params![mailbox, *after as i64, PAGE_SIZE as i64 + 1], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?, row.get::<_, i64>(2)?, row.get::<_, Vec<u8>>(3)?))
        })?;
        for row in rows {
            let (seq, client_msg_id, kind, payload) = row?;
            if messages.len() == PAGE_SIZE || total_bytes >= MAX_FETCH_BYTES {
                more = true;
                break;
            }
            let Some(kind) = MessageKind::from_i64(kind) else { continue };
            total_bytes += payload.len();
            messages.push(Envelope { seq: seq as u64, client_msg_id, kind, payload });
        }
        let Some((latest_commit_seq, next_seq)) = latest
            .query_row(params![mailbox], |row| Ok((row.get::<_, Option<i64>>(0)?, row.get::<_, i64>(1)?)))
            .optional()?
        else {
            continue;
        };
        // Messages go oldest first, so what's left of a mailbox is always
        // its newest: a first message past the cursor's next, or none left
        // though some came after the cursor, means some were never read.
        let last_seq = (next_seq - 1).max(0) as u64;
        let missed = match messages.first() {
            Some(first) => first.seq > after + 1,
            None => last_seq > *after,
        };
        if messages.is_empty() && !missed {
            continue;
        }
        batches.push(MailboxBatch {
            mailbox: mailbox.clone(),
            messages,
            latest_commit_seq: latest_commit_seq.map(|s| s as u64),
            more,
            missed,
            last_seq: missed.then_some(last_seq),
        });
    }
    Ok(batches)
}

#[derive(Debug, Clone)]
pub struct Blob {
    pub size: u64,
    pub digest: Vec<u8>,
    pub created_at: i64,
    pub completed: bool,
}

/// Records a coming upload, unless it would take the account past
/// `quota` bytes since `since_ms`. Returns whether it was recorded.
pub fn reserve_blob(
    conn: &mut Connection,
    id: &[u8],
    account_id: &[u8],
    size: u64,
    digest: &[u8],
    since_ms: i64,
    quota: u64,
) -> rusqlite::Result<bool> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let used: i64 = tx.query_row(
        "SELECT COALESCE(SUM(size), 0) FROM blobs WHERE account_id = ?1 AND created_at >= ?2",
        params![account_id, since_ms],
        |r| r.get(0),
    )?;
    if (used.max(0) as u64).saturating_add(size) > quota {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO blobs (id, account_id, size, digest, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, account_id, size as i64, digest, now_ms()],
    )?;
    tx.commit()?;
    Ok(true)
}

pub fn blob(conn: &Connection, id: &[u8]) -> rusqlite::Result<Option<Blob>> {
    conn.query_row(
        "SELECT size, digest, created_at, completed_at IS NOT NULL FROM blobs WHERE id = ?1",
        params![id],
        |r| {
            Ok(Blob {
                size: r.get::<_, i64>(0)?.max(0) as u64,
                digest: r.get(1)?,
                created_at: r.get(2)?,
                completed: r.get(3)?,
            })
        },
    )
    .optional()
}

pub fn complete_blob(conn: &Connection, id: &[u8]) -> rusqlite::Result<()> {
    conn.execute("UPDATE blobs SET completed_at = ?2 WHERE id = ?1", params![id, now_ms()])?;
    Ok(())
}

const OLD_BLOBS: &str = "(created_at < ?1 OR (completed_at IS NULL AND created_at < ?2)) \
                         AND id NOT IN (SELECT blob_id FROM backups)";

/// Forgets files older than `cutoff_ms`, but for chat backups, and uploads
/// never finished since `pending_cutoff_ms`. Returns their ids, for deleting the files.
pub fn delete_blobs_before(
    conn: &mut Connection,
    cutoff_ms: i64,
    pending_cutoff_ms: i64,
) -> rusqlite::Result<Vec<Vec<u8>>> {
    let tx = conn.transaction()?;
    let ids = {
        let mut stmt = tx.prepare(&format!("SELECT id FROM blobs WHERE {OLD_BLOBS}"))?;
        let rows = stmt.query_map(params![cutoff_ms, pending_cutoff_ms], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<Vec<Vec<u8>>>>()?
    };
    tx.execute(&format!("DELETE FROM blobs WHERE {OLD_BLOBS}"), params![cutoff_ms, pending_cutoff_ms])?;
    tx.commit()?;
    Ok(ids)
}

/// Forgets every file an account uploaded. Returns their ids.
pub fn delete_account_blobs(conn: &mut Connection, account_id: &[u8]) -> rusqlite::Result<Vec<Vec<u8>>> {
    let tx = conn.transaction()?;
    let ids = {
        let mut stmt = tx.prepare("SELECT id FROM blobs WHERE account_id = ?1")?;
        let rows = stmt.query_map(params![account_id], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<Vec<Vec<u8>>>>()?
    };
    tx.execute("DELETE FROM blobs WHERE account_id = ?1", params![account_id])?;
    tx.commit()?;
    Ok(ids)
}

/// Deletes message bodies older than `cutoff_ms`. Mailbox rows stay, so the
/// ordering rule keeps working for quiet groups.
pub fn delete_messages_before(conn: &mut Connection, cutoff_ms: i64) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM messages WHERE created_at < ?1", params![cutoff_ms])
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn memory() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        migrate(&conn).unwrap();
        conn
    }

    #[test]
    fn a_backup_outlives_other_files() {
        let mut conn = memory();
        let account = Account {
            account_id: vec![1; 16],
            username: "alice".into(),
            identity_key: vec![2; 32],
            recovery_key: vec![3; 32],
            intro_inbox: vec![4; 32],
            device_id: vec![5; 16],
        };
        sign_up(&mut conn, &account, None).unwrap();
        for id in [[1u8; 16], [2; 16]] {
            assert!(reserve_blob(&mut conn, &id, &account.account_id, 10, &[0; 32], 0, 1000).unwrap());
            complete_blob(&conn, &id).unwrap();
        }
        assert_eq!(put_backup(&mut conn, &account, &[1; 16], b"x", false).unwrap(), PutBackup::Done(Vec::new()));
        let later = now_ms() + 1000;
        assert_eq!(delete_blobs_before(&mut conn, later, later).unwrap(), [vec![2; 16]]);
        assert_eq!(backup(&conn, &account.account_id).unwrap().unwrap().blob_id, [1; 16]);
        // Not once it isn't the backup any more.
        assert_eq!(drop_backup(&conn, &account.account_id).unwrap(), [vec![1; 16]]);
        assert!(blob(&conn, &[1; 16]).unwrap().is_none());
    }

    #[test]
    fn compare_and_swap_ordering() {
        let mut conn = memory();
        let mb = [7u8; 32];
        // Two clients race to commit on top of "no commit yet": one wins.
        assert_eq!(
            post_message(&mut conn, &mb, &[1; 16], MessageKind::Commit, None, b"c1").unwrap(),
            PostOutcome::Accepted { seq: 1 }
        );
        assert_eq!(
            post_message(&mut conn, &mb, &[2; 16], MessageKind::Commit, None, b"c2").unwrap(),
            PostOutcome::Conflict { latest_commit_seq: Some(1) }
        );
        // A stale application message is refused too.
        assert_eq!(
            post_message(&mut conn, &mb, &[3; 16], MessageKind::Application, None, b"a").unwrap(),
            PostOutcome::Conflict { latest_commit_seq: Some(1) }
        );
        // Retrying the winning post returns its original sequence number.
        assert_eq!(
            post_message(&mut conn, &mb, &[1; 16], MessageKind::Commit, None, b"c1").unwrap(),
            PostOutcome::Duplicate { seq: 1 }
        );
        // A client that skipped commit 1 as invalid builds on top of it.
        assert_eq!(
            post_message(&mut conn, &mb, &[4; 16], MessageKind::Commit, Some(1), b"c3").unwrap(),
            PostOutcome::Accepted { seq: 2 }
        );
        let batches = fetch(&conn, &[(mb.to_vec(), 0)]).unwrap();
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].messages.iter().map(|m| m.seq).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(batches[0].latest_commit_seq, Some(2));
    }

    /// Anyone can post where someone's invitations go.
    #[test]
    fn a_commit_among_invitations_keeps_none_away() {
        let mut conn = memory();
        let inbox = [7u8; 32];
        post_message(&mut conn, &inbox, &[1; 16], MessageKind::Commit, None, b"in the way").unwrap();
        for (seq, says) in [(2, None), (3, Some(1)), (4, Some(9))] {
            assert_eq!(
                post_message(&mut conn, &inbox, &[seq as u8; 16], MessageKind::Welcome, says, b"come in").unwrap(),
                PostOutcome::Accepted { seq }
            );
        }
        // Nor do invitations change what else has to be named.
        assert_eq!(
            post_message(&mut conn, &inbox, &[5; 16], MessageKind::Commit, None, b"another").unwrap(),
            PostOutcome::Conflict { latest_commit_seq: Some(1) }
        );
    }

    #[test]
    fn a_fetch_says_when_messages_were_gone_before_they_were_read() {
        let mut conn = memory();
        let mb = [7u8; 32];
        for (i, kind) in
            [MessageKind::Application, MessageKind::Commit, MessageKind::Application].into_iter().enumerate()
        {
            let prev = if i == 2 { Some(2) } else { None };
            post_message(&mut conn, &mb, &[i as u8; 16], kind, prev, b"m").unwrap();
        }
        // Kept too long: all three go.
        assert_eq!(delete_messages_before(&mut conn, now_ms() + 1).unwrap(), 3);
        let batches = fetch(&conn, &[(mb.to_vec(), 0)]).unwrap();
        assert_eq!(batches.len(), 1, "an empty mailbox still says so");
        assert!(batches[0].missed && batches[0].messages.is_empty());
        assert_eq!(batches[0].last_seq, Some(3));
        assert_eq!(batches[0].latest_commit_seq, Some(2));
        // Read up to the end, nothing's missed.
        assert!(fetch(&conn, &[(mb.to_vec(), 3)]).unwrap().is_empty());

        // A new message after the gap comes with the news.
        post_message(&mut conn, &mb, &[9; 16], MessageKind::Application, Some(2), b"new").unwrap();
        let batches = fetch(&conn, &[(mb.to_vec(), 1)]).unwrap();
        assert!(batches[0].missed);
        assert_eq!(batches[0].messages.iter().map(|m| m.seq).collect::<Vec<_>>(), vec![4]);
        let batches = fetch(&conn, &[(mb.to_vec(), 3)]).unwrap();
        assert!(!batches[0].missed && batches[0].last_seq.is_none());
        // A mailbox nobody has posted to yet has nothing to say.
        assert!(fetch(&conn, &[([8u8; 32].to_vec(), 0)]).unwrap().is_empty());
    }

    #[test]
    fn key_package_claims_fall_back_to_last_resort() {
        let mut conn = memory();
        let account = Account {
            account_id: vec![1; 16],
            username: "alice".into(),
            identity_key: vec![2; 32],
            recovery_key: vec![3; 32],
            intro_inbox: vec![4; 32],
            device_id: Vec::new(),
        };
        assert!(insert_account(&conn, &account).unwrap());
        assert!(!insert_account(&conn, &Account { account_id: vec![9; 16], ..account.clone() }).unwrap());
        let device = first_device(&conn, &account).unwrap().unwrap().device_id;
        store_key_packages(&mut conn, &account.account_id, &device, &[b"kp1".to_vec(), b"kp2".to_vec()], Some(b"lr"))
            .unwrap()
            .unwrap();
        assert_eq!(key_package_count(&conn, &device).unwrap(), (2, true));
        // Held back: the last resort goes out, and the regular ones stay.
        assert_eq!(claim_key_package(&mut conn, &device, false, |_| true).unwrap().unwrap(), b"lr");
        assert_eq!(key_package_count(&conn, &device).unwrap(), (2, true));
        // The newest first: it stays valid the longest.
        assert_eq!(claim_key_package(&mut conn, &device, true, |_| true).unwrap().unwrap(), b"kp2");
        assert_eq!(claim_key_package(&mut conn, &device, true, |_| true).unwrap().unwrap(), b"kp1");
        assert_eq!(claim_key_package(&mut conn, &device, true, |_| true).unwrap().unwrap(), b"lr");
        assert_eq!(claim_key_package(&mut conn, &device, true, |_| true).unwrap().unwrap(), b"lr");
        assert_eq!(key_package_count(&conn, &device).unwrap(), (0, true));
    }

    #[test]
    fn expired_key_packages_never_go_out() {
        let mut conn = memory();
        let alice = person("alice", 1);
        assert!(insert_account(&conn, &alice).unwrap());
        let device = first_device(&conn, &alice).unwrap().unwrap().device_id;
        store_key_packages(&mut conn, &alice.account_id, &device, &[b"old".to_vec(), b"new".to_vec()], Some(b"lr"))
            .unwrap()
            .unwrap();
        // The regular ones have expired: the last resort goes out.
        let regular_expired = |data: &[u8]| data == b"lr";
        assert_eq!(claim_key_package(&mut conn, &device, true, regular_expired).unwrap().unwrap(), b"lr");
        // It has too: there's nothing to give.
        assert_eq!(claim_key_package(&mut conn, &device, true, |_| false).unwrap(), None);
        // Neither used any up.
        assert_eq!(key_package_count(&conn, &device).unwrap(), (2, true));
    }

    #[test]
    fn new_key_packages_take_the_place_of_old_ones() {
        let mut conn = memory();
        let alice = person("alice", 1);
        assert!(insert_account(&conn, &alice).unwrap());
        let device = first_device(&conn, &alice).unwrap().unwrap().device_id;
        let kept = |conn: &Connection| -> i64 {
            conn.query_row("SELECT COUNT(*) FROM key_packages", [], |row| row.get(0)).unwrap()
        };
        store_key_packages(&mut conn, &alice.account_id, &device, &[b"a".to_vec(), b"b".to_vec()], Some(b"lr"))
            .unwrap()
            .unwrap();
        conn.execute("UPDATE key_packages SET created_at = created_at - ?1", params![KEY_PACKAGE_FRESH_MS + 1000])
            .unwrap();
        // They don't count any more, so the device sends new ones; until it
        // does they can go out.
        assert_eq!(key_package_count(&conn, &device).unwrap(), (0, true));
        assert_eq!(claim_key_package(&mut conn, &device, true, |_| true).unwrap().unwrap(), b"b");
        // A new last-resort one alone leaves them.
        store_key_packages(&mut conn, &alice.account_id, &device, &[], Some(b"lr2")).unwrap().unwrap();
        assert_eq!(kept(&conn), 2);
        store_key_packages(&mut conn, &alice.account_id, &device, &[b"c".to_vec()], None).unwrap().unwrap();
        assert_eq!(key_package_count(&conn, &device).unwrap(), (1, true));
        assert_eq!(kept(&conn), 2);
        assert_eq!(claim_key_package(&mut conn, &device, true, |_| true).unwrap().unwrap(), b"c");
        assert_eq!(claim_key_package(&mut conn, &device, true, |_| true).unwrap().unwrap(), b"lr2");
    }

    #[test]
    fn deleting_an_account_frees_the_username() {
        let mut conn = memory();
        let account = Account {
            account_id: vec![1; 16],
            username: "alice".into(),
            identity_key: vec![2; 32],
            recovery_key: vec![3; 32],
            intro_inbox: vec![4; 32],
            device_id: Vec::new(),
        };
        assert!(insert_account(&conn, &account).unwrap());
        let device = first_device(&conn, &account).unwrap().unwrap().device_id;
        store_key_packages(&mut conn, &account.account_id, &device, &[b"kp".to_vec()], Some(b"lr")).unwrap().unwrap();
        post_message(&mut conn, &account.intro_inbox, &[5; 16], MessageKind::Welcome, None, b"welcome").unwrap();

        assert_eq!(delete_key_packages(&conn, &account.account_id).unwrap(), 2);
        assert_eq!(key_package_count(&conn, &device).unwrap(), (0, false));

        delete_account(&mut conn, &account).unwrap();
        assert!(account_by_username(&conn, "alice").unwrap().is_none());
        assert!(fetch(&conn, &[(account.intro_inbox.clone(), 0)]).unwrap().is_empty());
        let again = Account { account_id: vec![9; 16], ..account };
        assert!(insert_account(&conn, &again).unwrap());
    }

    #[test]
    fn push_targets_and_wake_tokens() {
        let mut conn = memory();
        let account = Account {
            account_id: vec![1; 16],
            username: "alice".into(),
            identity_key: vec![2; 32],
            recovery_key: vec![3; 32],
            intro_inbox: vec![4; 32],
            device_id: Vec::new(),
        };
        assert!(insert_account(&conn, &account).unwrap());
        let id = &account.account_id;
        let device = first_device(&conn, &account).unwrap().unwrap().device_id;
        let apns = PushTarget::Apns { token: vec![5; 32], sandbox: false };
        set_push_target(&conn, id, &device, Purpose::Wake, "apns", &apns).unwrap();
        let webpush =
            PushTarget::Webpush { endpoint: "https://ntfy.sh/up".into(), p256dh: vec![4; 65], auth: vec![6; 16] };
        set_push_target(&conn, id, &device, Purpose::Wake, "webpush", &webpush).unwrap();
        assert_eq!(push_targets(&conn, id, Purpose::Wake).unwrap(), vec![webpush]);

        set_wake_token(&conn, id, &[7; 16]).unwrap();
        set_wake_token(&conn, id, &[8; 16]).unwrap();
        assert_eq!(wake_token(&conn, id).unwrap(), Some(vec![8; 16]));
        assert_eq!(accounts_by_wake_tokens(&conn, &[vec![7; 16], vec![8; 16], vec![8; 16]]).unwrap(), vec![id.clone()]);
        assert_eq!(account_by_intro_inbox(&conn, &[4; 32]).unwrap(), Some(id.clone()));

        // A new device starts without pushes.
        replace_device(&mut conn, id, &[9; 32], &[10; 32]).unwrap();
        assert!(push_targets(&conn, id, Purpose::Wake).unwrap().is_empty());
        assert!(wake_token(&conn, id).unwrap().is_none());

        let recovered = Account { identity_key: vec![9; 32], intro_inbox: vec![10; 32], ..account.clone() };
        let device = first_device(&conn, &recovered).unwrap().unwrap().device_id;
        set_push_target(&conn, id, &device, Purpose::Wake, "apns", &apns).unwrap();
        set_wake_token(&conn, id, &[11; 16]).unwrap();
        delete_account(&mut conn, &account).unwrap();
        assert!(push_targets(&conn, id, Purpose::Wake).unwrap().is_empty());
        assert!(accounts_by_wake_tokens(&conn, &[vec![11; 16]]).unwrap().is_empty());
    }

    #[test]
    fn rings_go_to_a_devices_ring_target_if_it_has_one() {
        let mut conn = memory();
        let alice = person("alice", 1);
        assert!(insert_account(&conn, &alice).unwrap());
        assert!(insert_device(&mut conn, &device(&alice, 20)).unwrap());
        let id = &alice.account_id;
        let phone = first_device(&conn, &alice).unwrap().unwrap().device_id;
        let alert = PushTarget::Apns { token: vec![5; 32], sandbox: false };
        let voip = PushTarget::ApnsVoip { token: vec![6; 32], sandbox: false };
        let mac = PushTarget::Apns { token: vec![7; 32], sandbox: false };
        set_push_target(&conn, id, &phone, Purpose::Wake, "apns", &alert).unwrap();
        set_push_target(&conn, id, &[20; 16], Purpose::Wake, "apns", &mac).unwrap();
        let targets = |purpose| push_targets(&conn, id, purpose).unwrap();
        assert_eq!(targets(Purpose::Ring).len(), 2);

        set_push_target(&conn, id, &phone, Purpose::Ring, "apns_voip", &voip).unwrap();
        let (wake, ring) = (targets(Purpose::Wake), targets(Purpose::Ring));
        assert!(wake.len() == 2 && wake.contains(&alert) && wake.contains(&mac), "{wake:?}");
        assert!(ring.len() == 2 && ring.contains(&voip) && ring.contains(&mac), "{ring:?}");

        // With the VoIP token gone, rings fall back to the alert.
        delete_push_target(&conn, id, &voip).unwrap();
        assert!(targets(Purpose::Ring).contains(&alert));
        // Turning pushes off takes both away.
        set_push_target(&conn, id, &phone, Purpose::Ring, "apns_voip", &voip).unwrap();
        delete_push(&conn, id, &phone).unwrap();
        assert_eq!(targets(Purpose::Ring), vec![mac]);
    }

    fn device(account: &Account, n: u8) -> Device {
        Device {
            device_id: vec![n; 16],
            account_id: account.account_id.clone(),
            device_key: vec![n; 32],
            certificate: vec![n; 64],
            intro_inbox: vec![n; 32],
            name: format!("device {n}"),
            added_at: 0,
            last_seen: 0,
        }
    }

    #[test]
    fn devices_have_their_own_key_packages_inboxes_and_pushes() {
        let mut conn = memory();
        let account = Account {
            account_id: vec![1; 16],
            username: "alice".into(),
            identity_key: vec![2; 32],
            recovery_key: vec![3; 32],
            intro_inbox: vec![4; 32],
            device_id: Vec::new(),
        };
        assert!(insert_account(&conn, &account).unwrap());
        let first = first_device(&conn, &account).unwrap().unwrap();
        assert_eq!((first.device_key.as_slice(), first.intro_inbox.as_slice()), (&[2u8; 32][..], &[4u8; 32][..]));

        // Up to five in all.
        for n in 20..24 {
            assert!(insert_device(&mut conn, &device(&account, n)).unwrap());
        }
        assert!(!insert_device(&mut conn, &device(&account, 30)).unwrap());
        assert_eq!(devices(&conn, &account.account_id).unwrap().len(), 5);

        // Each device's key packages are its own.
        let second = vec![20u8; 16];
        store_key_packages(&mut conn, &account.account_id, &first.device_id, &[b"first".to_vec()], None)
            .unwrap()
            .unwrap();
        store_key_packages(&mut conn, &account.account_id, &second, &[b"second".to_vec()], None).unwrap().unwrap();
        assert_eq!(claim_key_package(&mut conn, &second, true, |_| true).unwrap().unwrap(), b"second");
        assert_eq!(key_package_count(&conn, &first.device_id).unwrap(), (1, false));

        // Invitations to any device's inbox wake the account; each device has its own push.
        assert_eq!(account_by_intro_inbox(&conn, &[20; 32]).unwrap(), Some(account.account_id.clone()));
        let a = PushTarget::Apns { token: vec![5; 32], sandbox: false };
        let b = PushTarget::Apns { token: vec![6; 32], sandbox: false };
        set_push_target(&conn, &account.account_id, &first.device_id, Purpose::Wake, "apns", &a).unwrap();
        set_push_target(&conn, &account.account_id, &second, Purpose::Wake, "apns", &b).unwrap();
        set_wake_token(&conn, &account.account_id, &[7; 16]).unwrap();
        assert_eq!(push_targets(&conn, &account.account_id, Purpose::Wake).unwrap().len(), 2);
        // A gone target is only that one.
        delete_push_target(&conn, &account.account_id, &a).unwrap();
        assert_eq!(push_targets(&conn, &account.account_id, Purpose::Wake).unwrap(), vec![b.clone()]);
        // Turning pushes off on the last pushed device drops the wake token.
        delete_push(&conn, &account.account_id, &second).unwrap();
        assert!(wake_token(&conn, &account.account_id).unwrap().is_none());

        // Removing a device takes its key packages and inbox with it.
        store_key_packages(&mut conn, &account.account_id, &second, &[b"again".to_vec()], None).unwrap().unwrap();
        assert!(delete_device(&mut conn, &account.account_id, &second).unwrap());
        assert!(!delete_device(&mut conn, &account.account_id, &second).unwrap());
        assert_eq!(key_package_count(&conn, &second).unwrap(), (0, false));
        assert!(account_by_intro_inbox(&conn, &[20; 32]).unwrap().is_none());

        // Recovery starts the list again with just the recovering device.
        replace_device(&mut conn, &account.account_id, &[9; 32], &[10; 32]).unwrap();
        let left = devices(&conn, &account.account_id).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].device_key, vec![9; 32]);
    }

    #[test]
    fn link_bundles_are_handed_out_once() {
        let conn = memory();
        assert!(take_link(&conn, &[1; 16]).unwrap().is_none());
        assert!(put_link(&conn, &[1; 16], &[2; 16], b"sealed").unwrap());
        assert!(!put_link(&conn, &[1; 16], &[2; 16], b"again").unwrap());
        assert_eq!(take_link(&conn, &[1; 16]).unwrap().unwrap(), b"sealed");
        assert!(take_link(&conn, &[1; 16]).unwrap().is_none());
        // An old one is gone.
        conn.execute(
            "INSERT INTO links VALUES (?1, ?2, ?3, ?4)",
            params![vec![3u8; 16], vec![2u8; 16], b"old".to_vec(), now_ms() - LINK_TTL_MS - 1],
        )
        .unwrap();
        assert!(take_link(&conn, &[3; 16]).unwrap().is_none());
    }

    /// The live server's database, from before devices, upgrades in place:
    /// each account's device becomes its first device, with its key
    /// packages and push target.
    #[test]
    fn a_database_from_before_devices_upgrades() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute(
            "INSERT INTO accounts VALUES (?1, 'alice', ?2, ?3, ?4, 1)",
            params![vec![1u8; 16], vec![2u8; 32], vec![3u8; 32], vec![4u8; 32]],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO key_packages (account_id, data, last_resort, created_at) VALUES (?1, x'01', 0, ?2)",
            params![vec![1u8; 16], now_ms()],
        )
        .unwrap();
        conn.execute("INSERT INTO push_targets VALUES (?1, 'apns', '{}', 1)", params![vec![1u8; 16]]).unwrap();
        migrate(&conn).unwrap();
        // Twice is harmless.
        migrate(&conn).unwrap();

        let account = account_by_id(&conn, &[1; 16]).unwrap().unwrap();
        let first = first_device(&conn, &account).unwrap().unwrap();
        assert_eq!(first.intro_inbox, vec![4; 32]);
        assert_eq!(key_package_count(&conn, &first.device_id).unwrap(), (1, false));
        let pushed: i64 = conn
            .query_row("SELECT COUNT(*) FROM push_targets WHERE device_id = ?1", params![first.device_id], |r| r.get(0))
            .unwrap();
        assert_eq!(pushed, 1);
    }

    #[derive(Debug, Clone)]
    struct Op {
        id: u8,
        commit: bool,
        prev: Option<u8>,
    }

    proptest! {
        /// Against a simple model: the server accepts exactly the posts whose
        /// `prev_commit_seq` matches the latest accepted commit, numbers them
        /// densely, and retries never create duplicates.
        #[test]
        fn ordering_matches_model(ops in proptest::collection::vec(
            (0u8..12, any::<bool>(), proptest::option::of(1u8..10)).prop_map(|(id, commit, prev)| Op { id, commit, prev }),
            1..60,
        )) {
            let mut conn = memory();
            let mb = [1u8; 32];
            let mut accepted: Vec<(u8, bool)> = Vec::new(); // (client id, is commit), index = seq - 1
            let mut latest_commit: Option<u64> = None;
            for op in ops {
                let kind = if op.commit { MessageKind::Commit } else { MessageKind::Application };
                let outcome = post_message(&mut conn, &mb, &[op.id; 16], kind, op.prev.map(u64::from), &[op.id]).unwrap();
                if let Some(pos) = accepted.iter().position(|(id, _)| *id == op.id) {
                    prop_assert_eq!(outcome, PostOutcome::Duplicate { seq: pos as u64 + 1 });
                } else if op.prev.map(u64::from) == latest_commit {
                    accepted.push((op.id, op.commit));
                    let seq = accepted.len() as u64;
                    prop_assert_eq!(outcome, PostOutcome::Accepted { seq });
                    if op.commit { latest_commit = Some(seq); }
                } else {
                    prop_assert_eq!(outcome, PostOutcome::Conflict { latest_commit_seq: latest_commit });
                }
            }
            let batches = fetch(&conn, &[(mb.to_vec(), 0)]).unwrap();
            let seqs: Vec<u64> = batches.iter().flat_map(|b| b.messages.iter().map(|m| m.seq)).collect();
            prop_assert_eq!(seqs, (1..=accepted.len() as u64).collect::<Vec<_>>());
        }
    }

    fn person(name: &str, id: u8) -> Account {
        Account {
            account_id: vec![id; 16],
            username: name.into(),
            identity_key: vec![id; 32],
            recovery_key: vec![id; 32],
            intro_inbox: vec![id; 32],
            device_id: Vec::new(),
        }
    }

    #[test]
    fn an_invite_works_once_while_it_lasts() {
        let mut conn = memory();
        let later = now_ms() + 3_600_000;
        assert!(insert_invite(&mut conn, b"code", None, later, 10).unwrap());
        assert_eq!(sign_up(&mut conn, &person("alice", 1), None).unwrap(), SignUp::Done);
        // A taken username leaves the invite as it was.
        assert_eq!(sign_up(&mut conn, &person("alice", 2), Some(b"code")).unwrap(), SignUp::UsernameTaken);
        assert_eq!(sign_up(&mut conn, &person("bob", 3), Some(b"nope")).unwrap(), SignUp::BadInvite);
        assert_eq!(sign_up(&mut conn, &person("bob", 3), Some(b"code")).unwrap(), SignUp::Done);
        assert_eq!(sign_up(&mut conn, &person("carol", 4), Some(b"code")).unwrap(), SignUp::BadInvite);
        // Nothing of a failed sign-up stays behind.
        assert!(account_by_username(&conn, "carol").unwrap().is_none());

        assert!(insert_invite(&mut conn, b"old", None, now_ms() - 1, 10).unwrap());
        assert_eq!(sign_up(&mut conn, &person("carol", 4), Some(b"old")).unwrap(), SignUp::BadInvite);
        assert_eq!(delete_expired_invites(&conn, now_ms()).unwrap(), 1);
    }

    #[test]
    fn an_account_has_only_so_many_invites_waiting() {
        let mut conn = memory();
        let alice = person("alice", 1);
        assert_eq!(sign_up(&mut conn, &alice, None).unwrap(), SignUp::Done);
        let later = now_ms() + 3_600_000;
        for i in 0..3u8 {
            assert!(insert_invite(&mut conn, &[i], Some(&alice.account_id), later, 3).unwrap());
        }
        assert!(!insert_invite(&mut conn, &[9], Some(&alice.account_id), later, 3).unwrap());
        // Using one frees a place.
        assert_eq!(sign_up(&mut conn, &person("bob", 2), Some(&[0])).unwrap(), SignUp::Done);
        assert!(insert_invite(&mut conn, &[9], Some(&alice.account_id), later, 3).unwrap());
        // The operator's own don't count against anyone.
        assert!(insert_invite(&mut conn, &[10], None, later, 3).unwrap());

        // Her waiting invites go with her account.
        delete_account(&mut conn, &alice).unwrap();
        let left: i64 = conn.query_row("SELECT COUNT(*) FROM invites", [], |row| row.get(0)).unwrap();
        assert_eq!(left, 1);
    }
}
