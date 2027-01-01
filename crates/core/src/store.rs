//! App tables next to OpenMLS's own tables in the same SQLite file.

use std::collections::HashMap;

use messenger_protocol::v1::setting::Kind;
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::{Error, Result};

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value BLOB NOT NULL
);

-- One row per MLS group. 1:1 chats are two-member groups.
CREATE TABLE IF NOT EXISTS conversations (
    id              BLOB PRIMARY KEY,      -- MLS group id
    kind            INTEGER NOT NULL,      -- 1 direct, 2 group
    title           TEXT NOT NULL,
    peer_username   TEXT,                  -- direct chats
    mailbox         BLOB NOT NULL,         -- delivery id of the current epoch
    cursor          INTEGER NOT NULL DEFAULT 0,
    prev_commit_seq INTEGER,               -- latest (skipped) commit in this mailbox
    epoch           INTEGER NOT NULL,
    member_count    INTEGER NOT NULL DEFAULT 1,
    active          INTEGER NOT NULL DEFAULT 1,
    unread          INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS messages (
    local_id        INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id BLOB NOT NULL,
    content_id      BLOB NOT NULL,
    sender_account  BLOB NOT NULL,
    sender_username TEXT NOT NULL,
    outgoing        INTEGER NOT NULL,
    system          INTEGER NOT NULL DEFAULT 0,
    sent_at         INTEGER NOT NULL,
    received_at     INTEGER NOT NULL,
    text            TEXT NOT NULL DEFAULT '',
    reply_to        BLOB,
    edited_at       INTEGER,
    deleted         INTEGER NOT NULL DEFAULT 0,
    status          INTEGER NOT NULL,
    -- Position in the server's order: the epoch of the mailbox it was read
    -- from (or accepted into) and its sequence number there. NULL while our
    -- own message is unsent. Every member sees the same order.
    epoch           INTEGER,
    seq             INTEGER,
    UNIQUE (conversation_id, content_id)
);
CREATE INDEX IF NOT EXISTS messages_by_position ON messages(conversation_id, epoch, seq, local_id);

CREATE TABLE IF NOT EXISTS reactions (
    conversation_id BLOB NOT NULL,
    target          BLOB NOT NULL,
    sender_account  BLOB NOT NULL,
    sender_username TEXT NOT NULL,
    emoji           TEXT NOT NULL,
    updated_at      INTEGER NOT NULL,
    PRIMARY KEY (conversation_id, target, sender_account)
);

-- Everything waiting to be posted, or posted and waiting for its echo.
CREATE TABLE IF NOT EXISTS outbox (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id BLOB NOT NULL,
    kind            INTEGER NOT NULL,      -- messenger_protocol::api::MessageKind code
    state           INTEGER NOT NULL,      -- see outbox_state
    mailbox         BLOB,
    client_msg_id   BLOB NOT NULL,
    prev_commit_seq INTEGER,
    payload         BLOB,                  -- MLS message, once encrypted
    plaintext       BLOB,                  -- padded content of application messages
    content_id      BLOB,
    depends_on      INTEGER,               -- Welcome rows: the commit they wait for
    op_id           INTEGER,               -- commit rows: the operation they carry out
    epoch           INTEGER,               -- epoch the payload was encrypted in
    seq             INTEGER,
    created_at      INTEGER NOT NULL
);

-- Group changes (add, remove) that must be retried if another member's
-- commit wins the race for the epoch.
CREATE TABLE IF NOT EXISTS ops (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id BLOB NOT NULL,
    op              TEXT NOT NULL,         -- JSON of crate::client::Op
    state           INTEGER NOT NULL,      -- see op_state
    attempts        INTEGER NOT NULL DEFAULT 0,
    created_at      INTEGER NOT NULL
);
"#;

fn apply_key(conn: &Connection, key: &[u8]) -> Result<()> {
    conn.execute_batch(&format!("PRAGMA key = \"x'{}'\";", hex::encode(key)))?;
    Ok(())
}

/// A database written before encryption, read whole into an encrypted copy
/// that then takes its place in one rename. If the app stops halfway, the
/// old file is still whole and this runs again next time.
fn encrypt_plaintext_database(path: &std::path::Path, key: &[u8]) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let side = |suffix: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        std::path::PathBuf::from(name)
    };
    // A plain database starts with SQLite's header; an encrypted one, with
    // random salt. Anything else (empty, encrypted already) is left alone.
    let mut header = [0u8; 16];
    let plain_header =
        std::fs::File::open(path).and_then(|mut file| std::io::Read::read_exact(&mut file, &mut header)).is_ok()
            && &header == b"SQLite format 3\0";
    if !plain_header {
        return Ok(());
    }
    let encrypting = side(".encrypting");
    let _ = std::fs::remove_file(&encrypting);
    {
        let plain = Connection::open(path)?;
        let version: i64 = plain.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        plain.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        plain.execute(
            "ATTACH DATABASE ?1 AS encrypted KEY ?2",
            params![encrypting.to_string_lossy(), format!("x'{}'", hex::encode(key))],
        )?;
        plain.query_row("SELECT sqlcipher_export('encrypted')", [], |_| Ok(()))?;
        plain.execute_batch(&format!("PRAGMA encrypted.user_version = {version}; DETACH DATABASE encrypted;"))?;
    }
    // The old journal belongs to the plain file; it mustn't meet the new one.
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(side(suffix));
    }
    std::fs::rename(&encrypting, path).map_err(|e| Error::Storage(format!("encrypting the database: {e}")))?;
    Ok(())
}

/// Schema changes after the first release, applied in order on open. `PRAGMA
/// user_version` records how many have run. Append only.
const MIGRATIONS: &[&str] = &[
    // 1: read receipts, typing indicators.
    r#"
    ALTER TABLE messages ADD COLUMN receipt_sent INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE outbox ADD COLUMN ephemeral INTEGER NOT NULL DEFAULT 0;
    -- Who has read our messages.
    CREATE TABLE IF NOT EXISTS read_receipts (
        conversation_id BLOB NOT NULL,
        target          BLOB NOT NULL,
        reader_account  BLOB NOT NULL,
        reader_username TEXT NOT NULL,
        read_at         INTEGER NOT NULL,
        PRIMARY KEY (conversation_id, target, reader_account)
    );
    "#,
    // 2: how many people each of our messages went to, so "read by everyone"
    // doesn't change when people join or leave later.
    r#"
    ALTER TABLE messages ADD COLUMN recipients INTEGER;
    "#,
    // 3: live location sharing.
    r#"
    -- Location updates: only the newest unsent one per conversation matters.
    ALTER TABLE outbox ADD COLUMN latest_only INTEGER NOT NULL DEFAULT 0;
    -- The latest location of each person sharing with us, per conversation.
    -- No history is kept.
    CREATE TABLE IF NOT EXISTS locations (
        conversation_id BLOB NOT NULL,
        sender_account  BLOB NOT NULL,
        sender_username TEXT NOT NULL,
        latitude        REAL NOT NULL,
        longitude       REAL NOT NULL,
        accuracy_m      REAL NOT NULL,
        speed_mps       REAL,
        course_deg      REAL,
        battery_percent INTEGER,
        measured_at     INTEGER NOT NULL,
        received_at     INTEGER NOT NULL,
        until_ms        INTEGER,               -- NULL: until they stop
        PRIMARY KEY (conversation_id, sender_account)
    );
    -- Where we share our own location, and until when.
    CREATE TABLE IF NOT EXISTS location_shares (
        conversation_id BLOB PRIMARY KEY,
        started_at      INTEGER NOT NULL,
        until_ms        INTEGER,               -- NULL: until we stop
        last_sent_at    INTEGER
    );
    "#,
    // 4: push notifications.
    r#"
    -- The other members' wake tokens: naming one in a post makes the server
    -- push that member's device (see crate::push).
    CREATE TABLE IF NOT EXISTS wake_tokens (
        conversation_id BLOB NOT NULL,
        account_id      BLOB NOT NULL,
        username        TEXT NOT NULL,
        token           BLOB NOT NULL,
        updated_at      INTEGER NOT NULL,
        PRIMARY KEY (conversation_id, account_id)
    );
    -- Outgoing messages that wake the people they go to.
    ALTER TABLE outbox ADD COLUMN notify INTEGER NOT NULL DEFAULT 0;
    -- Incoming messages the app has been given to notify about (or that were
    -- read first). Everything from before this version counts as done.
    ALTER TABLE messages ADD COLUMN notified INTEGER NOT NULL DEFAULT 0;
    UPDATE messages SET notified = 1;
    CREATE INDEX IF NOT EXISTS messages_to_notify ON messages(local_id) WHERE notified = 0;
    "#,
    // 5: profiles (avatar and ink), ours included.
    r#"
    CREATE TABLE IF NOT EXISTS profiles (
        account_id BLOB PRIMARY KEY,
        username   TEXT NOT NULL,
        avatar     TEXT NOT NULL,
        ink        TEXT NOT NULL,
        sent_at    INTEGER NOT NULL      -- the sender's clock, so older ones lose
    );
    "#,
    // 6: threads.
    r#"
    -- Replies in a thread: the content id of the thread's first message.
    ALTER TABLE messages ADD COLUMN thread_root BLOB;
    -- Replies in a thread not yet seen there.
    ALTER TABLE messages ADD COLUMN thread_unread INTEGER NOT NULL DEFAULT 0;
    CREATE INDEX IF NOT EXISTS messages_by_thread ON messages(conversation_id, thread_root) WHERE thread_root IS NOT NULL;
    "#,
    // 7: photos, videos, voice notes and files (see media.rs).
    r#"
    CREATE TABLE IF NOT EXISTS attachments (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,         -- the message it came with
        position        INTEGER NOT NULL,      -- its place in the message
        kind            INTEGER NOT NULL,      -- messenger_protocol::v1::attachment::Kind
        blob_id         BLOB,                  -- NULL until ours is uploaded
        key             BLOB NOT NULL,
        digest          BLOB,                  -- NULL until ours is encrypted
        size            INTEGER NOT NULL,
        content_type    TEXT NOT NULL,
        file_name       TEXT NOT NULL,
        width           INTEGER NOT NULL DEFAULT 0,
        height          INTEGER NOT NULL DEFAULT 0,
        duration_ms     INTEGER NOT NULL DEFAULT 0,
        thumbnail       BLOB,
        waveform        BLOB,
        state           INTEGER NOT NULL,      -- see attachment_state
        path            TEXT,                  -- the plain file on this device, once here
        error           TEXT,                  -- why it can't be fetched
        PRIMARY KEY (conversation_id, content_id, position)
    );
    "#,
    // 8: what this device does with each chat, and who it blocks. Nothing
    // here is sent anywhere.
    r#"
    CREATE TABLE IF NOT EXISTS conversation_prefs (
        conversation_id BLOB PRIMARY KEY,
        pinned_at       INTEGER,               -- when it was pinned; NULL if not
        archived        INTEGER NOT NULL DEFAULT 0,
        muted_until     INTEGER,               -- ms; i64::MAX for always
        locked          INTEGER NOT NULL DEFAULT 0,
        marked_unread   INTEGER NOT NULL DEFAULT 0,
        hidden          INTEGER NOT NULL DEFAULT 0  -- deleted, waiting to finish leaving
    );
    CREATE TABLE IF NOT EXISTS blocked (
        username   TEXT PRIMARY KEY,
        blocked_at INTEGER NOT NULL
    );
    "#,
    // 9: vanish mode, as on Instagram: messages that go once seen.
    r#"
    ALTER TABLE messages ADD COLUMN vanish INTEGER NOT NULL DEFAULT 0;
    CREATE TABLE IF NOT EXISTS vanish_mode (
        conversation_id BLOB PRIMARY KEY,
        since           INTEGER NOT NULL
    );
    "#,
    // 10: linked devices: a wake token for each device of each member.
    r#"
    CREATE TABLE wake_tokens_by_device (
        conversation_id BLOB NOT NULL,
        account_id      BLOB NOT NULL,
        device_id       BLOB NOT NULL DEFAULT x'',
        username        TEXT NOT NULL,
        token           BLOB NOT NULL,
        updated_at      INTEGER NOT NULL,
        PRIMARY KEY (conversation_id, account_id, device_id)
    );
    INSERT INTO wake_tokens_by_device (conversation_id, account_id, username, token, updated_at)
        SELECT conversation_id, account_id, username, token, updated_at FROM wake_tokens;
    DROP TABLE wake_tokens;
    ALTER TABLE wake_tokens_by_device RENAME TO wake_tokens;
    "#,
    // 11: profile photos: the sealed photo as shared (an encoded Attachment),
    // and where its plain copy is once fetched.
    r#"
    ALTER TABLE profiles ADD COLUMN photo BLOB;
    ALTER TABLE profiles ADD COLUMN photo_path TEXT;
    "#,
    // 12: a group's colour, and for 1:1 chats the other person's account key
    // as last seen, to tell when their safety number changes.
    r#"
    ALTER TABLE conversations ADD COLUMN colour TEXT NOT NULL DEFAULT '';
    ALTER TABLE conversations ADD COLUMN peer_key BLOB;
    ALTER TABLE conversations ADD COLUMN safety_changed_at INTEGER;
    ALTER TABLE messages ADD COLUMN forwarded INTEGER NOT NULL DEFAULT 0;
    "#,
    // 13: notes made on this device ("You turned on vanish mode") had no
    // place in the chat, so they sorted after everything sent later. Each
    // takes the place of the newest message before it.
    r#"
    UPDATE messages SET
        epoch = COALESCE((SELECT m2.epoch FROM messages m2 WHERE m2.conversation_id = messages.conversation_id
            AND m2.seq IS NOT NULL AND m2.local_id < messages.local_id ORDER BY m2.local_id DESC LIMIT 1), 0),
        seq = COALESCE((SELECT m2.seq FROM messages m2 WHERE m2.conversation_id = messages.conversation_id
            AND m2.seq IS NOT NULL AND m2.local_id < messages.local_id ORDER BY m2.local_id DESC LIMIT 1), 0)
    WHERE system = 1 AND seq IS NULL;
    "#,
    // 14: two 1:1 chats with one person, started at the same moment. Every
    // device keeps the same one; the other is merged into it (see
    // fold_merged), its messages placed `merge_offset` epochs lower.
    r#"
    ALTER TABLE conversations ADD COLUMN merged_into BLOB;
    ALTER TABLE conversations ADD COLUMN merge_offset INTEGER NOT NULL DEFAULT 0;
    "#,
    // 15: chats this device fell behind in: it was away longer than the
    // server keeps messages and missed a change to the chat, so it can't
    // follow it any more (see Client::start_over).
    r#"
    ALTER TABLE conversations ADD COLUMN fell_behind INTEGER NOT NULL DEFAULT 0;
    "#,
    // 16: calls (see calls.rs). A call's MLS group is a conversation of kind
    // 4, there while this device is in the call.
    r#"
    CREATE TABLE calls (
        id              BLOB PRIMARY KEY,      -- the call group's id
        conversation_id BLOB NOT NULL,         -- the chat it's in
        is_group        INTEGER NOT NULL,
        video           INTEGER NOT NULL,
        started_by      TEXT NOT NULL,         -- username
        ours            INTEGER NOT NULL,      -- started by one of our devices
        state           INTEGER NOT NULL,      -- see calls::state
        silent          INTEGER NOT NULL DEFAULT 0, -- in a muted chat: doesn't ring
        answered        INTEGER NOT NULL DEFAULT 0, -- in the chat's order, not just here
        end_reason      INTEGER,               -- see calls::EndReason
        room            BLOB NOT NULL,
        ticket          BLOB NOT NULL,
        url             TEXT,                  -- with token and identity: set once
        token           TEXT,                  -- the media server has let us in
        identity        TEXT,
        created_at      INTEGER NOT NULL,
        since           INTEGER NOT NULL,      -- when this state began
        answered_at     INTEGER,
        epoch_at        INTEGER NOT NULL,      -- when the call's keys last changed
        asked_at        INTEGER,               -- when we last asked to join
        room_lost_at    INTEGER,
        retry_at        INTEGER NOT NULL DEFAULT 0, -- ask the media server again then
        changed         INTEGER NOT NULL DEFAULT 1  -- not yet in a sync's report
    );
    CREATE INDEX calls_by_chat ON calls(conversation_id);
    -- The name the media server knows each device in a call by.
    CREATE TABLE call_devices (
        call_id    BLOB NOT NULL,
        device_key BLOB NOT NULL,
        identity   TEXT NOT NULL,
        gone_at    INTEGER,                    -- since when it's been out of the room
        PRIMARY KEY (call_id, device_key)
    );
    -- People whose app takes calls.
    CREATE TABLE call_ready (account_id BLOB PRIMARY KEY);
    ALTER TABLE outbox ADD COLUMN ring INTEGER NOT NULL DEFAULT 0;
    -- A change someone else should make first: ours waits its turn.
    ALTER TABLE ops ADD COLUMN not_before INTEGER NOT NULL DEFAULT 0;
    "#,
    // 17: whose microphone is off and whose camera is on in a call: this
    // device's in `calls`, everyone's in `call_devices`.
    r#"
    ALTER TABLE calls ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE calls ADD COLUMN camera INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE call_devices ADD COLUMN muted INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE call_devices ADD COLUMN camera INTEGER NOT NULL DEFAULT 0;
    "#,
    // 18: mentions (see mentions.rs), and settings all our devices share
    // (see settings.rs).
    r#"
    -- Who a message's text mentions, and where our keywords are in it.
    CREATE TABLE mentions (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        start           INTEGER NOT NULL,      -- in the text's UTF-8 bytes
        length          INTEGER NOT NULL,
        kind            INTEGER NOT NULL,      -- see mentions::kind
        account_id      BLOB NOT NULL,         -- empty unless it's a person
        username        TEXT NOT NULL,
        PRIMARY KEY (conversation_id, content_id, start)
    );
    -- Messages in groups that are for us, and why.
    CREATE TABLE for_us (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        why             INTEGER NOT NULL,      -- see mentions::why
        PRIMARY KEY (conversation_id, content_id)
    );
    CREATE TABLE settings (
        kind       INTEGER NOT NULL,           -- the protocol's Setting.Kind
        item       BLOB NOT NULL,              -- the chat or word it's about
        value      BLOB NOT NULL,              -- empty: not set (any more)
        changed_at INTEGER NOT NULL,
        PRIMARY KEY (kind, item)
    ) WITHOUT ROWID;
    -- What came before: replies to our messages, and in threads we're in.
    INSERT INTO for_us (conversation_id, content_id, why)
        SELECT m.conversation_id, m.content_id, CASE WHEN r.outgoing = 1 THEN 4 ELSE 5 END
        FROM messages m JOIN conversations c ON c.id = m.conversation_id AND c.kind = 2
        LEFT JOIN messages r ON r.conversation_id = m.conversation_id AND r.content_id = m.reply_to
        WHERE m.outgoing = 0 AND m.system = 0 AND m.deleted = 0 AND (r.outgoing = 1 OR EXISTS (
            SELECT 1 FROM messages t WHERE t.conversation_id = m.conversation_id AND t.outgoing = 1
            AND (t.thread_root = m.thread_root OR t.content_id = m.thread_root)));
    -- Which messages are unread. Only how many was known: they're the latest
    -- that count.
    ALTER TABLE messages ADD COLUMN unread INTEGER NOT NULL DEFAULT 0;
    UPDATE messages SET unread = 1 WHERE deleted = 0 AND local_id IN (
        SELECT n.local_id FROM (
            SELECT m.local_id, c.unread, ROW_NUMBER() OVER (
                PARTITION BY m.conversation_id ORDER BY m.system, m.local_id DESC) AS nth
            FROM messages m JOIN conversations c ON c.id = m.conversation_id AND c.unread > 0
            WHERE m.outgoing = 0 AND (c.kind != 2 OR m.thread_root IS NULL OR EXISTS (
                SELECT 1 FROM for_us f WHERE f.conversation_id = m.conversation_id AND f.content_id = m.content_id))
        ) n WHERE n.nth <= n.unread);
    CREATE INDEX messages_unread ON messages(conversation_id) WHERE unread = 1;
    UPDATE conversations SET unread = (
        SELECT COUNT(*) FROM messages m WHERE m.conversation_id = conversations.id AND m.unread = 1);
    -- Chats and threads another of our devices has read further than this one
    -- has got yet.
    CREATE TABLE read_ahead (
        conversation_id BLOB NOT NULL,
        thread          BLOB NOT NULL,         -- its first message; empty: the chat
        epoch           INTEGER NOT NULL,
        seq             INTEGER NOT NULL,
        PRIMARY KEY (conversation_id, thread)
    ) WITHOUT ROWID;
    "#,
    // 19: connectors, and what they write (see connector.rs).
    r#"
    -- What this device knows of each of our connectors, besides the settings
    -- all our devices share.
    CREATE TABLE connector_state (
        device_id BLOB PRIMARY KEY,
        state     BLOB NOT NULL                -- JSON of connector::State
    ) WITHOUT ROWID;
    -- Which of our connectors are in which chats, and since when we know.
    CREATE TABLE connector_leaves (
        conversation_id BLOB NOT NULL,
        device_key      BLOB NOT NULL,
        since           INTEGER NOT NULL,
        PRIMARY KEY (conversation_id, device_key)
    ) WITHOUT ROWID;
    -- Messages Claude wrote for whoever sent them.
    CREATE TABLE via (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        what            INTEGER NOT NULL,      -- the protocol's Text.Via; 0: a connector that didn't say
        PRIMARY KEY (conversation_id, content_id)
    ) WITHOUT ROWID;
    "#,
    // 20: what people go by and what they're up to (see profile.rs).
    r#"
    -- Everyone's newest profile but our own, which is among the settings.
    -- What versions before this one kept in `profiles` moves here.
    CREATE TABLE people (
        space       BLOB NOT NULL,             -- the space it's for; empty: everywhere else
        username    TEXT NOT NULL,
        account_id  BLOB NOT NULL,
        account_key BLOB NOT NULL,             -- the one that vouched for it; empty: from before
        profile     BLOB NOT NULL,             -- the protocol's Profile, checked
        sent_at     INTEGER NOT NULL,          -- the sender's clock
        PRIMARY KEY (space, username)
    ) WITHOUT ROWID;
    "#,
    // 21: what the links in messages lead to (see previews.rs).
    r#"
    CREATE TABLE link_previews (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        url             TEXT NOT NULL,         -- one of the links in the text
        title           TEXT NOT NULL,
        description     TEXT NOT NULL,
        width           INTEGER NOT NULL,
        height          INTEGER NOT NULL,
        picture         BLOB,                  -- a small JPEG
        PRIMARY KEY (conversation_id, content_id)
    );
    "#,
    // 22: what groups show for a face (see group_pictures.rs).
    r#"
    CREATE TABLE group_pictures (
        conversation_id BLOB PRIMARY KEY,
        picture         BLOB NOT NULL,         -- the protocol's GroupPicture
        since           INTEGER NOT NULL       -- when we got it
    );
    "#,
    // 23: polls (see polls.rs), and replies in threads that show in the chat too.
    r#"
    CREATE TABLE polls (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,         -- the message it's in
        poll            BLOB NOT NULL,         -- the protocol's Poll, checked
        PRIMARY KEY (conversation_id, content_id)
    ) WITHOUT ROWID;
    -- Every vote, and the word that a poll is closed. Which ones count goes
    -- by their places in the chat.
    CREATE TABLE votes (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,         -- the vote's own
        target          BLOB NOT NULL,         -- the poll's message
        account_id      BLOB NOT NULL,
        username        TEXT NOT NULL,
        choices         BLOB NOT NULL,         -- a byte for each answer: its place in the list
        closes          INTEGER NOT NULL,      -- 1: no vote, the poll is closed
        epoch           INTEGER,               -- NULL until the server has ours
        seq             INTEGER,
        PRIMARY KEY (conversation_id, content_id)
    );
    CREATE INDEX votes_by_poll ON votes(conversation_id, target);
    CREATE TABLE in_chat (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        PRIMARY KEY (conversation_id, content_id)
    ) WITHOUT ROWID;
    "#,
    // 24: finding messages (see search.rs). The index goes by the messages'
    // local ids, which never change.
    r#"
    CREATE VIRTUAL TABLE message_words USING fts5(text, kind, tokenize = 'ascii');
    -- What's deleted goes from the index itself, not only from its answers.
    INSERT INTO message_words (message_words, rank) VALUES ('secure-delete', 1);
    -- Messages still to be put in it.
    CREATE TABLE words_waiting (local_id INTEGER PRIMARY KEY);
    CREATE TRIGGER message_came AFTER INSERT ON messages WHEN NEW.system = 0 BEGIN
        INSERT OR IGNORE INTO words_waiting (local_id) VALUES (NEW.local_id);
    END;
    CREATE TRIGGER message_changed AFTER UPDATE OF text, deleted, vanish ON messages BEGIN
        DELETE FROM message_words WHERE rowid = OLD.local_id;
        INSERT OR IGNORE INTO words_waiting (local_id) VALUES (NEW.local_id);
    END;
    CREATE TRIGGER message_went AFTER DELETE ON messages BEGIN
        DELETE FROM message_words WHERE rowid = OLD.local_id;
        DELETE FROM words_waiting WHERE local_id = OLD.local_id;
    END;
    INSERT INTO words_waiting (local_id)
        SELECT local_id FROM messages WHERE system = 0 AND deleted = 0 AND vanish = 0;
    "#,
    // 25: drafts (see drafts.rs), messages sent without a sound, and where a
    // chat that's gone carries on.
    r#"
    CREATE TABLE drafts (
        conversation_id BLOB NOT NULL,
        thread          BLOB NOT NULL,         -- its first message; empty: the chat
        text            TEXT NOT NULL,
        reply_to        BLOB,
        PRIMARY KEY (conversation_id, thread)
    ) WITHOUT ROWID;
    CREATE TABLE silent (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        PRIMARY KEY (conversation_id, content_id)
    ) WITHOUT ROWID;
    -- 1:1 chats that went on as another: what names the old one leads there.
    CREATE TABLE carried_on (
        conversation_id BLOB PRIMARY KEY,      -- the one that's gone
        into_id         BLOB NOT NULL
    ) WITHOUT ROWID;
    "#,
    // 26: reminders that rang on this device, or that its system was given
    // (see reminders.rs).
    r#"
    CREATE TABLE reminded (
        id              TEXT PRIMARY KEY,
        words           BLOB NOT NULL          -- a hash of what it said
    ) WITHOUT ROWID;
    "#,
    // 27: chats' rules, as they are in their groups (see rules.rs).
    r#"
    CREATE TABLE chat_rules (
        conversation_id BLOB PRIMARY KEY,
        rules           BLOB NOT NULL          -- the protocol's ChatRules
    ) WITHOUT ROWID;
    "#,
    // 28: messages that disappear, and when (see disappearing.rs).
    r#"
    CREATE TABLE disappearing (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        state           INTEGER NOT NULL DEFAULT 0, -- 1: it went; 2: it went, and its place is still here
        after_ms        INTEGER NOT NULL,      -- how long it stays
        at_ms           INTEGER,               -- when it goes, or went; NULL until ours has gone out
        PRIMARY KEY (conversation_id, content_id)
    ) WITHOUT ROWID;
    CREATE INDEX disappearing_next ON disappearing (state, at_ms);
    "#,
    // 29: shared expenses (see expenses.rs). What happens to messages changes
    // nothing here, so it isn't one of `ABOUT_MESSAGES`.
    r#"
    CREATE TABLE expense_events (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        kind            INTEGER NOT NULL,      -- 1: expense; 2: change; 3: payment; 4: answer; 5: balances
        account_id      BLOB NOT NULL,         -- who said it
        username        TEXT NOT NULL,
        body            BLOB NOT NULL,         -- the protocol's message, checked
        absent          TEXT NOT NULL,         -- who in it wasn't in the chat, in hex
        sent_at         INTEGER NOT NULL,
        epoch           INTEGER,               -- NULL until the server has ours
        seq             INTEGER,
        PRIMARY KEY (conversation_id, content_id)
    ) WITHOUT ROWID;
    -- What this device knows of its own list. No row: it may lack some.
    CREATE TABLE expense_lists (
        conversation_id BLOB PRIMARY KEY,
        may_lack        INTEGER NOT NULL DEFAULT 1,
        asked_at        INTEGER,               -- when we last asked for the balances
        doubts          TEXT NOT NULL DEFAULT '[]', -- whose balances differ from ours
        asked_by        TEXT                   -- who wants ours, and has a new key
    ) WITHOUT ROWID;
    CREATE TABLE pay_to (
        conversation_id BLOB NOT NULL,
        username        TEXT NOT NULL,
        upi             TEXT NOT NULL,
        epoch           INTEGER NOT NULL,      -- when it was said
        PRIMARY KEY (conversation_id, username)
    ) WITHOUT ROWID;
    "#,
    // 30: who our messages went to and reached, and what calls were (see
    // info.rs).
    r#"
    CREATE TABLE went_to (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        account_id      BLOB NOT NULL,
        username        TEXT NOT NULL,
        delivered_at    INTEGER,               -- NULL: they haven't said
        PRIMARY KEY (conversation_id, content_id, account_id)
    ) WITHOUT ROWID;
    -- Messages that reached us, until we've told their senders.
    CREATE TABLE to_confirm (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        PRIMARY KEY (conversation_id, content_id)
    ) WITHOUT ROWID;
    -- The notes in chats that are about a call.
    CREATE TABLE call_notes (
        conversation_id BLOB NOT NULL,
        content_id      BLOB NOT NULL,
        call_id         BLOB NOT NULL,
        PRIMARY KEY (conversation_id, content_id)
    ) WITHOUT ROWID;
    CREATE INDEX call_notes_by_call ON call_notes (call_id);
    CREATE TABLE past_calls (
        id          BLOB PRIMARY KEY,
        is_group    INTEGER NOT NULL,
        video       INTEGER NOT NULL,
        started_by  TEXT NOT NULL,
        ours        INTEGER NOT NULL,
        started_at  INTEGER NOT NULL,
        answered_at INTEGER,
        ended_at    INTEGER,
        end_reason  INTEGER                    -- see calls::EndReason
    ) WITHOUT ROWID;
    CREATE TABLE past_call_people (
        call_id   BLOB NOT NULL,
        username  TEXT NOT NULL,
        joined_at INTEGER NOT NULL,
        PRIMARY KEY (call_id, username)
    ) WITHOUT ROWID;
    -- Nothing stays of a call once its last note is gone.
    CREATE TRIGGER call_forgotten AFTER DELETE ON call_notes
    WHEN NOT EXISTS (SELECT 1 FROM call_notes WHERE call_id = OLD.call_id)
    BEGIN
        DELETE FROM past_calls WHERE id = OLD.call_id;
        DELETE FROM past_call_people WHERE call_id = OLD.call_id;
    END;
    "#,
    // 31: what goes out first (see outgoing.rs).
    r#"
    ALTER TABLE outbox ADD COLUMN rank INTEGER NOT NULL DEFAULT 0;
    "#,
    // 32: nobody goes through a whole chat for a page of it, or for what's
    // unread or unsent.
    r#"
    -- In the order it's read in (see MESSAGE_ORDER_DESC).
    DROP INDEX IF EXISTS messages_by_position;
    CREATE INDEX messages_by_position
        ON messages(conversation_id, (seq IS NULL) DESC, epoch DESC, seq DESC, local_id DESC);
    CREATE INDEX messages_to_receipt ON messages(conversation_id)
        WHERE receipt_sent = 0 AND outgoing = 0 AND system = 0 AND deleted = 0;
    CREATE INDEX messages_unread_in_threads ON messages(conversation_id) WHERE thread_unread = 1;
    CREATE INDEX messages_sending ON messages(local_id) WHERE outgoing = 1 AND status = 0;
    CREATE INDEX ops_by_state ON ops(state, conversation_id);
    "#,
];

/// What's kept about messages in tables of their own, and the column that
/// says which message. It goes where the message goes, and with it.
///
/// Something new about messages gets a table here rather than a column (see
/// `archived_tables` in sync.rs, where it may need a line too).
pub(crate) const ABOUT_MESSAGES: [(&str, &str); 15] = [
    ("reactions", "target"),
    ("read_receipts", "target"),
    ("attachments", "content_id"),
    ("mentions", "content_id"),
    ("for_us", "content_id"),
    ("via", "content_id"),
    ("link_previews", "content_id"),
    ("in_chat", "content_id"),
    ("silent", "content_id"),
    ("polls", "content_id"),
    ("votes", "target"),
    ("disappearing", "content_id"),
    ("went_to", "content_id"),
    ("to_confirm", "content_id"),
    ("call_notes", "content_id"),
];

/// Messages moved from chat `from` to chat `into`, `epochs` further on: what's
/// kept about them follows.
fn follow_messages(conn: &Connection, from: &[u8], into: &[u8], epochs: i64) -> Result<()> {
    // Votes have a place in the chat themselves.
    conn.execute(
        "UPDATE votes SET epoch = epoch + ?3 WHERE conversation_id = ?1 \
         AND target IN (SELECT content_id FROM messages WHERE conversation_id = ?2)",
        params![from, into, epochs],
    )?;
    for (table, message) in ABOUT_MESSAGES {
        conn.execute(
            &format!(
                "UPDATE OR IGNORE {table} SET conversation_id = ?2 WHERE conversation_id = ?1 \
                 AND {message} IN (SELECT content_id FROM messages WHERE conversation_id = ?2)"
            ),
            params![from, into],
        )?;
    }
    // Expenses outlive their messages, so they go by themselves.
    conn.execute(
        "UPDATE OR IGNORE expense_events SET conversation_id = ?2, epoch = epoch + ?3 WHERE conversation_id = ?1 \
         AND (seq IS NOT NULL OR content_id IN (SELECT content_id FROM outbox WHERE conversation_id = ?2))",
        params![from, into, epochs],
    )?;
    conn.execute("UPDATE OR IGNORE pay_to SET conversation_id = ?2 WHERE conversation_id = ?1", params![from, into])?;
    // So do the ids of those that disappeared, which are here no more.
    conn.execute(
        "UPDATE OR IGNORE disappearing SET conversation_id = ?2 WHERE conversation_id = ?1 AND state = 1",
        params![from, into],
    )?;
    Ok(())
}

/// Where a note made on this device goes: after everything that has come in,
/// so things sent later still come after it.
pub fn latest_position(conn: &Connection, conversation_id: &[u8]) -> Result<(u64, u64)> {
    let mut latest = (0i64, 0i64);
    for place in [
        "SELECT epoch, seq FROM messages WHERE conversation_id = ?1 AND (seq IS NULL) = 0 \
         ORDER BY epoch DESC, seq DESC, local_id DESC LIMIT 1",
        "SELECT epoch, cursor FROM conversations WHERE id = ?1",
    ] {
        let found = conn.query_row(place, params![conversation_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        latest = latest.max(found.unwrap_or_default());
    }
    Ok((latest.0 as u64, latest.1 as u64))
}

fn migrate(conn: &mut Connection) -> Result<()> {
    migrate_to(conn, MIGRATIONS.len())
}

fn migrate_to(conn: &mut Connection, target: usize) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (index, sql) in MIGRATIONS.iter().enumerate().take(target).skip(version.max(0) as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (index + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub mod outbox_state {
    /// Application message not yet encrypted (waiting for a pending commit to
    /// settle, or re-queued after a conflict).
    pub const QUEUED: i64 = 0;
    /// Encrypted and addressed; to be posted.
    pub const READY: i64 = 1;
    /// Welcome waiting for its commit to be accepted.
    pub const BLOCKED: i64 = 2;
    /// Accepted by the server; waiting for the echo in the mailbox.
    pub const ACCEPTED: i64 = 3;
    /// Rejected as stale; re-queued after the next fetch is processed.
    pub const CONFLICT: i64 = 4;
}

pub mod op_state {
    /// A commit for this op is in the outbox.
    pub const COMMITTED: i64 = 0;
    /// Needs a (new) commit.
    pub const PENDING: i64 = 1;
    pub const DONE: i64 = 2;
    pub const FAILED: i64 = 3;
}

pub mod message_status {
    pub const SENDING: i64 = 0;
    pub const SENT: i64 = 1;
    pub const FAILED: i64 = 2;
    pub const RECEIVED: i64 = 3;
}

pub mod attachment_state {
    /// Ours, waiting to be encrypted and uploaded.
    pub const UPLOADING: i64 = 0;
    /// Ours, uploaded.
    pub const SENT: i64 = 1;
    /// Someone else's, not fetched yet.
    pub const REMOTE: i64 = 2;
    /// Someone else's, fetched and decrypted.
    pub const DOWNLOADED: i64 = 3;
    /// Someone else's, and it can't be fetched: gone from the server, or damaged.
    pub const FAILED: i64 = 4;
}

pub mod conversation_kind {
    pub const DIRECT: i64 = 1;
    pub const GROUP: i64 = 2;
    /// Our own devices' private group, never listed as a chat.
    pub const DEVICES: i64 = 3;
    /// The group of devices in a call, never listed as a chat.
    pub const CALL: i64 = 4;
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// SQLCipher's raw keys are this long: no password stretching, so opening
/// is quick; the apps keep the key in the Keychain or the Android Keystore.
pub const DB_KEY_LEN: usize = 32;

/// Opens (or creates) the database at `path`, encrypted with `key` if one is
/// given. A database written before it was encrypted is encrypted in place
/// first. Without a key it's plain SQLite, as for the CLI and tests.
pub fn open_with_key(path: &std::path::Path, key: Option<&[u8]>) -> Result<Connection> {
    if let Some(key) = key {
        if key.len() != DB_KEY_LEN {
            return Err(Error::InvalidInput(format!("the database key must be {DB_KEY_LEN} bytes")));
        }
        encrypt_plaintext_database(path, key)?;
    }
    let mut conn = Connection::open(path)?;
    if let Some(key) = key {
        apply_key(&conn, key)?;
    }
    // A wrong key, or none for an encrypted database, shows here: the first
    // page can't be read.
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))
        .map_err(|_| Error::Storage("the database can't be opened with this key".into()))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    // FULL: a commit acknowledged to the server must survive power loss.
    conn.pragma_update(None, "synchronous", "FULL")?;
    // What's deleted, messages and old keys alike, is overwritten too.
    conn.pragma_update(None, "secure_delete", "ON")?;
    // 8 MB: a page that isn't at hand has to be read and decrypted again, and
    // two chats and the list don't fit in the 2 MB there are without this.
    conn.pragma_update(None, "cache_size", -8_000)?;
    // Enough for what's asked all the time; 16 without this.
    conn.set_prepared_statement_cache_capacity(128);
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    crate::provider::migrate(&mut conn)?;
    conn.execute_batch(SCHEMA)?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// A boolean setting; `default` when never set.
pub fn meta_get_bool(conn: &Connection, key: &str, default: bool) -> Result<bool> {
    Ok(meta_get(conn, key)?.map(|v| v.first() == Some(&1)).unwrap_or(default))
}

pub fn meta_set_bool(conn: &Connection, key: &str, value: bool) -> Result<()> {
    meta_set(conn, key, &[u8::from(value)])
}

// ---- meta ----

pub fn meta_get(conn: &Connection, key: &str) -> Result<Option<Vec<u8>>> {
    Ok(conn.query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| r.get(0)).optional()?)
}

pub fn meta_get_string(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(meta_get(conn, key)?.and_then(|v| String::from_utf8(v).ok()))
}

pub fn meta_set(conn: &Connection, key: &str, value: &[u8]) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn meta_delete(conn: &Connection, key: &str) -> Result<()> {
    conn.execute("DELETE FROM meta WHERE key = ?1", params![key])?;
    Ok(())
}

pub fn meta_get_u64(conn: &Connection, key: &str) -> Result<u64> {
    Ok(meta_get(conn, key)?.and_then(|v| <[u8; 8]>::try_from(v.as_slice()).ok()).map(u64::from_be_bytes).unwrap_or(0))
}

pub fn meta_set_u64(conn: &Connection, key: &str, value: u64) -> Result<()> {
    meta_set(conn, key, &value.to_be_bytes())
}

// ---- conversations ----

#[derive(Debug, Clone)]
pub struct ConversationRow {
    pub id: Vec<u8>,
    pub kind: i64,
    pub title: String,
    pub peer_username: Option<String>,
    pub mailbox: Vec<u8>,
    pub cursor: u64,
    pub prev_commit_seq: Option<u64>,
    pub epoch: u64,
    pub member_count: u32,
    pub active: bool,
    pub unread: u32,
    pub created_at: i64,
    pub updated_at: i64,
}

impl ConversationRow {
    /// A chat that came with a linked device's history: it's listed, but the
    /// device isn't in it until it's let in. One that had ended looks the same.
    pub fn not_joined_yet(&self) -> bool {
        !self.active && self.epoch == 0 && self.mailbox.is_empty()
    }
}

const CONVERSATION_COLUMNS: &str = "id, kind, title, peer_username, mailbox, cursor, prev_commit_seq, epoch, \
     member_count, active, unread, created_at, updated_at";

fn conversation_from_row(r: &Row<'_>) -> rusqlite::Result<ConversationRow> {
    Ok(ConversationRow {
        id: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        peer_username: r.get(3)?,
        mailbox: r.get(4)?,
        cursor: r.get::<_, i64>(5)? as u64,
        prev_commit_seq: r.get::<_, Option<i64>>(6)?.map(|v| v as u64),
        epoch: r.get::<_, i64>(7)? as u64,
        member_count: r.get::<_, i64>(8)? as u32,
        active: r.get::<_, i64>(9)? != 0,
        unread: r.get::<_, i64>(10)? as u32,
        created_at: r.get(11)?,
        updated_at: r.get(12)?,
    })
}

pub fn insert_conversation(conn: &Connection, c: &ConversationRow) -> Result<()> {
    conn.execute(
        &format!("INSERT INTO conversations ({CONVERSATION_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"),
        params![
            c.id,
            c.kind,
            c.title,
            c.peer_username,
            c.mailbox,
            c.cursor as i64,
            c.prev_commit_seq.map(|v| v as i64),
            c.epoch as i64,
            c.member_count as i64,
            c.active as i64,
            c.unread as i64,
            c.created_at,
            c.updated_at
        ],
    )?;
    Ok(())
}

pub fn conversation(conn: &Connection, id: &[u8]) -> Result<Option<ConversationRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {CONVERSATION_COLUMNS} FROM conversations WHERE id = ?1"),
            params![id],
            conversation_from_row,
        )
        .optional()?)
}

pub fn conversation_by_mailbox(conn: &Connection, mailbox: &[u8]) -> Result<Option<ConversationRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {CONVERSATION_COLUMNS} FROM conversations WHERE mailbox = ?1 AND active = 1"),
            params![mailbox],
            conversation_from_row,
        )
        .optional()?)
}

/// A chat this device had already, as it is now that it has joined it (again).
/// The rest of what's known about it stays: whose key the other person has,
/// say, so that another one is noticed.
pub fn rejoin_conversation(conn: &Connection, c: &ConversationRow) -> Result<()> {
    conn.execute(
        "UPDATE conversations SET kind = ?2, title = ?3, peer_username = ?4, mailbox = ?5, cursor = ?6, \
         prev_commit_seq = ?7, epoch = ?8, member_count = ?9, active = ?10, unread = ?11, updated_at = ?12, \
         fell_behind = 0 WHERE id = ?1",
        params![
            c.id,
            c.kind,
            c.title,
            c.peer_username,
            c.mailbox,
            c.cursor as i64,
            c.prev_commit_seq.map(|v| v as i64),
            c.epoch as i64,
            c.member_count as i64,
            c.active as i64,
            c.unread as i64,
            c.updated_at
        ],
    )?;
    Ok(())
}

/// Every chat, and our devices' own group; not the groups of calls.
pub fn conversations(conn: &Connection) -> Result<Vec<ConversationRow>> {
    conversations_where(conn, "kind != 4")
}

/// The groups of the calls this device is in.
pub fn call_groups(conn: &Connection) -> Result<Vec<ConversationRow>> {
    conversations_where(conn, "kind = 4")
}

fn conversations_where(conn: &Connection, filter: &str) -> Result<Vec<ConversationRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {CONVERSATION_COLUMNS} FROM conversations WHERE {filter} ORDER BY updated_at DESC"
    ))?;
    let rows = stmt.query_map([], conversation_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// What the list says of a chat besides what's in its row.
pub struct ListedRow {
    pub colour: String,
    pub safety_changed_at: Option<i64>,
    pub fell_behind: bool,
    /// It goes on as another chat.
    pub merged: bool,
    pub vanish: bool,
}

pub fn listed(conn: &Connection) -> Result<HashMap<Vec<u8>, ListedRow>> {
    let mut stmt = conn.prepare_cached(
        "SELECT c.id, c.colour, c.safety_changed_at, c.fell_behind != 0, c.merged_into IS NOT NULL, \
         EXISTS (SELECT 1 FROM vanish_mode v WHERE v.conversation_id = c.id) FROM conversations c",
    )?;
    let rows = stmt.query_map([], |r| {
        let row = ListedRow {
            colour: r.get(1)?,
            safety_changed_at: r.get(2)?,
            fell_behind: r.get(3)?,
            merged: r.get(4)?,
            vanish: r.get(5)?,
        };
        Ok((r.get(0)?, row))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether a chat is in vanish mode.
pub fn is_vanish(conn: &Connection, id: &[u8]) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM vanish_mode WHERE conversation_id = ?1)")?
        .query_row(params![id], |r| r.get(0))?)
}

pub fn set_vanish(conn: &Connection, id: &[u8], on: bool) -> Result<()> {
    if on {
        conn.execute(
            "INSERT OR IGNORE INTO vanish_mode (conversation_id, since) VALUES (?1, ?2)",
            params![id, now_ms()],
        )?;
    } else {
        conn.execute("DELETE FROM vanish_mode WHERE conversation_id = ?1", params![id])?;
    }
    Ok(())
}

pub fn mark_vanish_message(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<()> {
    conn.execute(
        "UPDATE messages SET vanish = 1 WHERE conversation_id = ?1 AND content_id = ?2",
        params![conversation_id, content_id],
    )?;
    Ok(())
}

pub fn is_vanish_message(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT vanish FROM messages WHERE conversation_id = ?1 AND content_id = ?2",
            params![conversation_id, content_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// Deletes a chat's vanish-mode messages: only those seen (everything that
/// came in, and ours once sent) when `seen_only`, otherwise all of them.
/// Returns the paths of their files.
/// Of `targets`, the ones sent in vanish mode.
pub fn vanish_only(conn: &Connection, conversation_id: &[u8], targets: &[Vec<u8>]) -> Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare_cached("SELECT vanish FROM messages WHERE conversation_id = ?1 AND content_id = ?2")?;
    let mut out = Vec::new();
    for t in targets {
        let vanish: Option<i64> = stmt.query_row(params![conversation_id, t], |r| r.get(0)).optional()?;
        if vanish == Some(1) {
            out.push(t.clone());
        }
    }
    Ok(out)
}

pub fn delete_vanished(conn: &Connection, conversation_id: &[u8], seen_only: bool) -> Result<Vec<String>> {
    // Seen: everything that came in (the chat was open), and ours once the
    // other person's read receipt is back. Ours stay until then, so leaving
    // the chat doesn't take away what they haven't read yet.
    let which = if seen_only {
        "AND (outgoing = 0 OR EXISTS (SELECT 1 FROM read_receipts r \
         WHERE r.conversation_id = messages.conversation_id AND r.target = messages.content_id))"
    } else {
        ""
    };
    let ids: Vec<Vec<u8>> = {
        let mut stmt = conn
            .prepare(&format!("SELECT content_id FROM messages WHERE conversation_id = ?1 AND vanish = 1 {which}"))?;
        let rows = stmt.query_map(params![conversation_id], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut paths = Vec::new();
    for content_id in &ids {
        let mut stmt = conn.prepare_cached(
            "SELECT path FROM attachments WHERE conversation_id = ?1 AND content_id = ?2 AND path IS NOT NULL",
        )?;
        let found = stmt.query_map(params![conversation_id, content_id], |r| r.get::<_, String>(0))?;
        paths.extend(found.collect::<rusqlite::Result<Vec<_>>>()?);
        for (table, message) in ABOUT_MESSAGES.into_iter().chain([("messages", "content_id")]) {
            conn.execute(
                &format!("DELETE FROM {table} WHERE conversation_id = ?1 AND {message} = ?2"),
                params![conversation_id, content_id],
            )?;
        }
    }
    count_unread(conn, conversation_id)?;
    Ok(paths)
}

/// What this device does with one chat.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversationPrefs {
    pub pinned_at: Option<i64>,
    pub archived: bool,
    pub muted_until: Option<i64>,
    pub locked: bool,
    pub marked_unread: bool,
    pub hidden: bool,
}

const PREFS_COLUMNS: &str = "pinned_at, archived, muted_until, locked, marked_unread, hidden";

fn prefs_from_row(r: &Row<'_>) -> rusqlite::Result<ConversationPrefs> {
    Ok(ConversationPrefs {
        pinned_at: r.get(0)?,
        archived: r.get(1)?,
        muted_until: r.get(2)?,
        locked: r.get(3)?,
        marked_unread: r.get(4)?,
        hidden: r.get(5)?,
    })
}

pub fn conversation_prefs(conn: &Connection, id: &[u8]) -> Result<ConversationPrefs> {
    Ok(conn
        .prepare_cached(&format!("SELECT {PREFS_COLUMNS} FROM conversation_prefs WHERE conversation_id = ?1"))?
        .query_row(params![id], prefs_from_row)
        .optional()?
        .unwrap_or_default())
}

/// The same for all chats that have any.
pub fn all_prefs(conn: &Connection) -> Result<HashMap<Vec<u8>, ConversationPrefs>> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {PREFS_COLUMNS}, conversation_id FROM conversation_prefs"))?;
    let rows = stmt.query_map([], |r| Ok((r.get(6)?, prefs_from_row(r)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn set_conversation_prefs(conn: &Connection, id: &[u8], p: &ConversationPrefs) -> Result<()> {
    conn.execute(
        "INSERT INTO conversation_prefs (conversation_id, pinned_at, archived, muted_until, locked, marked_unread, hidden) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(conversation_id) DO UPDATE SET pinned_at = ?2, archived = ?3, \
         muted_until = ?4, locked = ?5, marked_unread = ?6, hidden = ?7",
        params![id, p.pinned_at, p.archived, p.muted_until, p.locked, p.marked_unread, p.hidden],
    )?;
    Ok(())
}

pub fn pinned_count(conn: &Connection) -> Result<u32> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM conversation_prefs p JOIN conversations c ON c.id = p.conversation_id \
         WHERE p.pinned_at IS NOT NULL AND p.hidden = 0",
        [],
        |r| r.get(0),
    )?)
}

pub fn is_blocked(conn: &Connection, username: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM blocked WHERE username = ?1)")?
        .query_row(params![username], |r| r.get(0))?)
}

pub fn set_blocked(conn: &Connection, username: &str, blocked: bool) -> Result<()> {
    if blocked {
        conn.execute(
            "INSERT OR IGNORE INTO blocked (username, blocked_at) VALUES (?1, ?2)",
            params![username, now_ms()],
        )?;
    } else {
        conn.execute("DELETE FROM blocked WHERE username = ?1", params![username])?;
    }
    Ok(())
}

pub fn blocked_users(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT username FROM blocked ORDER BY username")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Deletes a chat's messages on this device and keeps the chat. Returns the
/// paths of its files, for deleting them too.
pub fn clear_conversation(conn: &Connection, id: &[u8]) -> Result<Vec<String>> {
    let paths: Vec<String> = {
        let mut stmt = conn.prepare("SELECT path FROM attachments WHERE conversation_id = ?1 AND path IS NOT NULL")?;
        let rows = stmt.query_map(params![id], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for table in ABOUT_MESSAGES.into_iter().map(|(table, _)| table).chain(["messages", "drafts"]) {
        conn.execute(&format!("DELETE FROM {table} WHERE conversation_id = ?1"), params![id])?;
    }
    conn.execute("UPDATE conversations SET unread = 0 WHERE id = ?1", params![id])?;
    Ok(paths)
}

/// Removes an ended chat from this device altogether. Returns its files' paths.
pub fn purge_conversation(conn: &Connection, id: &[u8]) -> Result<Vec<String>> {
    let paths = clear_conversation(conn, id)?;
    for table in [
        "outbox",
        "ops",
        "locations",
        "location_shares",
        "wake_tokens",
        "conversation_prefs",
        "vanish_mode",
        "read_ahead",
        "connector_leaves",
        "chat_rules",
        "expense_events",
        "expense_lists",
        "pay_to",
    ] {
        conn.execute(&format!("DELETE FROM {table} WHERE conversation_id = ?1"), params![id])?;
    }
    conn.execute("DELETE FROM settings WHERE kind = ?1 AND item = ?2", params![Kind::Level as i32, id])?;
    conn.execute("DELETE FROM carried_on WHERE into_id = ?1", params![id])?;
    conn.execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
    Ok(paths)
}

/// Chats deleted while still leaving, now that they've ended.
pub fn hidden_ended(conn: &Connection) -> Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare(
        "SELECT c.id FROM conversations c JOIN conversation_prefs p ON p.conversation_id = c.id \
         WHERE p.hidden = 1 AND c.active = 0",
    )?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The ended 1:1 chats with `peer` that `into`, a new one, carries on from,
/// the latest first.
pub fn ended_directs(conn: &Connection, peer: &str, into: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare(
        "SELECT id FROM conversations WHERE kind = 1 AND active = 0 AND peer_username = ?1 AND id != ?2 \
         AND merged_into IS NULL \
         AND id NOT IN (SELECT conversation_id FROM conversation_prefs WHERE hidden = 1) ORDER BY created_at DESC",
    )?;
    let rows = stmt.query_map(params![peer, into], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Folds every ended 1:1 chat with `peer` into `into`, its new chat, so a
/// person has one chat that carries on where it stopped: the old messages,
/// reactions, receipts and files move over, then the old chat goes.
///
/// Messages are ordered by epoch, and the new chat's epochs start again from
/// zero, so the old ones are shifted below zero to stay first. Returns how
/// many chats were folded in.
pub fn absorb_ended_direct(conn: &Connection, peer: &str, into: &[u8]) -> Result<usize> {
    let old = ended_directs(conn, peer, into)?;
    for id in &old {
        // Their account key as last seen, so a changed one is noticed.
        conn.execute(
            "UPDATE conversations SET peer_key = (SELECT peer_key FROM conversations WHERE id = ?1) \
             WHERE id = ?2 AND peer_key IS NULL",
            params![id, into],
        )?;
        // Below everything already in `into`, including chats folded earlier.
        let floor: i64 = conn.query_row(
            "SELECT COALESCE(MIN(epoch), 0) FROM messages WHERE conversation_id = ?1",
            params![into],
            |r| r.get(0),
        )?;
        let top: i64 = conn.query_row(
            "SELECT COALESCE(MAX(epoch), 0) FROM messages WHERE conversation_id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        let shift = top - floor.min(0) + 1;
        conn.execute(
            "UPDATE messages SET conversation_id = ?2, epoch = epoch - ?3 WHERE conversation_id = ?1",
            params![id, into, shift],
        )?;
        follow_messages(conn, id, into, -shift)?;
        carry_on(conn, id, into)?;
        for table in ABOUT_MESSAGES.into_iter().map(|(table, _)| table).chain([
            "drafts",
            "connector_leaves",
            "outbox",
            "ops",
            "locations",
            "location_shares",
            "wake_tokens",
            "conversation_prefs",
            "vanish_mode",
            "chat_rules",
            "expense_events",
            "expense_lists",
            "pay_to",
        ]) {
            conn.execute(&format!("DELETE FROM {table} WHERE conversation_id = ?1"), params![id])?;
        }
        conn.execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
    }
    if !old.is_empty() {
        count_unread(conn, into)?;
    }
    Ok(old.len())
}

/// How far below a chat's oldest message one merged into it goes: well under
/// anything it has, its own epochs kept in order.
const MERGE_GAP: i64 = 1_000_000;

/// Active 1:1 chats with `username` not merged into another, by group id.
pub fn unmerged_directs_with(conn: &Connection, username: &str) -> Result<Vec<ConversationRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {CONVERSATION_COLUMNS} FROM conversations WHERE kind = 1 AND active = 1 AND peer_username = ?1 \
         AND merged_into IS NULL ORDER BY id"
    ))?;
    let rows = stmt.query_map(params![username], conversation_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Merges the 1:1 chat `from` into `into`, with the same person: what's in
/// it, and what arrives in it from now on, moves over (see [`fold_merged`]),
/// below everything `into` has.
pub fn set_merged_into(conn: &Connection, from: &[u8], into: &[u8]) -> Result<()> {
    let floor: i64 = conn.query_row(
        "SELECT MIN(COALESCE(MIN(epoch), 0), 0) FROM messages WHERE conversation_id = ?1",
        params![into],
        |r| r.get(0),
    )?;
    conn.execute(
        "UPDATE conversations SET merged_into = ?2, merge_offset = ?3 WHERE id = ?1",
        params![from, into, floor - MERGE_GAP],
    )?;
    carry_on(conn, from, into)
}

/// The 1:1 chat `from` goes on as `into`: its drafts go there, and so does
/// what's to be sent in it later (see [`gone_on_as`]). If it was locked or
/// muted, so is the other from the start, and its card looks the same, unless
/// that was changed there already.
fn carry_on(conn: &Connection, from: &[u8], into: &[u8]) -> Result<()> {
    for table in ["drafts", "conversation_prefs"] {
        conn.execute(
            &format!("UPDATE OR IGNORE {table} SET conversation_id = ?2 WHERE conversation_id = ?1"),
            params![from, into],
        )?;
    }
    conn.execute(
        "INSERT OR IGNORE INTO settings (kind, item, value, changed_at) \
         SELECT kind, ?2, value, changed_at FROM settings WHERE item = ?1 AND kind IN (?3, ?4)",
        params![from, into, Kind::Icon as i32, Kind::CardColour as i32],
    )?;
    conn.execute("UPDATE carried_on SET into_id = ?2 WHERE into_id = ?1", params![from, into])?;
    conn.execute("INSERT OR REPLACE INTO carried_on (conversation_id, into_id) VALUES (?1, ?2)", params![from, into])?;
    Ok(())
}

/// Our messages still to go out in `from`, moved to `into` to go out there
/// instead, encrypted for its group when they're sent; files still uploading
/// go with them. Ones the server has already taken stay, to be folded once
/// they're back. Commits, Welcomes and the like belong to `from`'s group and
/// stay too.
pub fn move_unsent(conn: &Connection, from: &[u8], into: &[u8]) -> Result<()> {
    conn.execute(
        "UPDATE outbox SET conversation_id = ?2, state = ?3, mailbox = NULL, epoch = NULL, prev_commit_seq = NULL, \
         payload = NULL, seq = NULL \
         WHERE conversation_id = ?1 AND kind = ?4 AND plaintext IS NOT NULL AND latest_only = 0 AND ephemeral = 0 \
         AND state IN (?3, ?5, ?6)",
        params![
            from,
            into,
            outbox_state::QUEUED,
            messenger_protocol::api::MessageKind::Application.as_i64(),
            outbox_state::READY,
            outbox_state::CONFLICT
        ],
    )?;
    conn.execute(
        "UPDATE OR IGNORE messages SET conversation_id = ?2 \
         WHERE conversation_id = ?1 AND system = 0 AND seq IS NULL \
         AND content_id NOT IN (SELECT content_id FROM outbox WHERE conversation_id = ?1 AND content_id IS NOT NULL)",
        params![from, into],
    )?;
    conn.execute(
        "UPDATE OR IGNORE attachments SET conversation_id = ?2 \
         WHERE conversation_id = ?1 AND content_id IN (SELECT content_id FROM messages WHERE conversation_id = ?2)",
        params![from, into],
    )?;
    Ok(())
}

/// How a device got behind in a chat.
pub mod behind {
    /// It was away too long, and missed changes to it.
    pub const AWAY: i64 = 1;
    /// Its place was given to a new self of its own, which it hasn't been
    /// invited as yet: that's on its way (see back.rs).
    pub const REPLACED: i64 = 2;
}

/// Changes to a chat that are still to be made once this device is back in
/// it: leaving it, and taking out a device of ours that was removed.
const STILL_TO_DO: &str = "state IN (0, 1) AND (op = '\"Leave\"' OR op LIKE '{\"RemoveDevices\":%')";

/// Marks a chat this device fell behind in: it can't read or send there any
/// more, so what was waiting to go out has failed, and nothing more is
/// fetched for it.
pub fn set_fell_behind(conn: &Connection, id: &[u8], how: i64) -> Result<()> {
    conn.execute("UPDATE conversations SET fell_behind = ?2 WHERE id = ?1", params![id, how])?;
    conn.execute(
        "UPDATE messages SET status = ?2 WHERE conversation_id = ?1 AND status = ?3",
        params![id, message_status::FAILED, message_status::SENDING],
    )?;
    clear_unfinished(conn, id)?;
    conn.execute("DELETE FROM location_shares WHERE conversation_id = ?1", params![id])?;
    Ok(())
}

/// Drops what was to go out in a chat, and changes to it, but for those still
/// to be made once this device is back in it.
fn clear_unfinished(conn: &Connection, id: &[u8]) -> Result<()> {
    conn.execute("DELETE FROM outbox WHERE conversation_id = ?1", params![id])?;
    conn.execute(&format!("DELETE FROM ops WHERE conversation_id = ?1 AND NOT ({STILL_TO_DO})"), params![id])?;
    conn.execute("UPDATE ops SET state = ?2, attempts = 0 WHERE conversation_id = ?1", params![id, op_state::PENDING])?;
    Ok(())
}

/// Ends a chat on this device alone: for one that can't go on (this device
/// fell behind in it, or the other side started it again).
pub fn end_conversation_locally(conn: &Connection, id: &[u8]) -> Result<()> {
    conn.execute("UPDATE conversations SET active = 0 WHERE id = ?1", params![id])?;
    for table in ["outbox", "ops", "location_shares", "locations", "wake_tokens"] {
        conn.execute(&format!("DELETE FROM {table} WHERE conversation_id = ?1"), params![id])?;
    }
    Ok(())
}

/// What a group's old membership left behind, before joining it again. The
/// others' wake tokens stay: an app from before devices came back like this
/// doesn't share its own again (see [`keep_wake_tokens_of`]).
pub fn clear_group_state(conn: &Connection, id: &[u8]) -> Result<()> {
    clear_unfinished(conn, id)?;
    for table in ["location_shares", "locations"] {
        conn.execute(&format!("DELETE FROM {table} WHERE conversation_id = ?1"), params![id])?;
    }
    Ok(())
}

/// Drops the wake tokens of those who are no longer in a chat; `here` are the
/// accounts that are.
pub fn keep_wake_tokens_of(conn: &Connection, id: &[u8], here: &[Vec<u8>]) -> Result<()> {
    let known: Vec<Vec<u8>> = {
        let mut stmt = conn.prepare_cached("SELECT DISTINCT account_id FROM wake_tokens WHERE conversation_id = ?1")?;
        let rows = stmt.query_map(params![id], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for gone in known.iter().filter(|account| !here.contains(account)) {
        conn.execute("DELETE FROM wake_tokens WHERE conversation_id = ?1 AND account_id = ?2", params![id, gone])?;
    }
    Ok(())
}

pub fn fell_behind(conn: &Connection, id: &[u8]) -> Result<bool> {
    Ok(how_behind(conn, id)?.is_some())
}

/// How this device fell behind in a chat (see [`behind`]), if it did.
pub fn how_behind(conn: &Connection, id: &[u8]) -> Result<Option<i64>> {
    Ok(conn
        .query_row("SELECT fell_behind FROM conversations WHERE id = ?1", params![id], |r| r.get::<_, i64>(0))
        .optional()?
        .filter(|how| *how != 0))
}

/// Chats this device fell behind in.
pub fn fell_behind_ids(conn: &Connection) -> Result<std::collections::HashSet<Vec<u8>>> {
    let mut stmt = conn.prepare("SELECT id FROM conversations WHERE fell_behind != 0")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The chat that something kept for `id` belongs in now: `id` itself, or what
/// that 1:1 chat has gone on as, even when it's long gone. Not for what the
/// person does in a chat: [`resolve_merged`] is.
pub fn gone_on_as(conn: &Connection, id: &[u8]) -> Result<Vec<u8>> {
    let next: Option<Vec<u8>> = conn
        .prepare_cached("SELECT into_id FROM carried_on WHERE conversation_id = ?1")?
        .query_row(params![id], |r| r.get(0))
        .optional()?;
    resolve_merged(conn, next.as_deref().unwrap_or(id))
}

/// The chat `id` was merged into, if it was (and so on, if that one was
/// too); otherwise `id` itself.
pub fn resolve_merged(conn: &Connection, id: &[u8]) -> Result<Vec<u8>> {
    let mut id = id.to_vec();
    for _ in 0..8 {
        let next: Option<Vec<u8>> = conn
            .prepare_cached("SELECT merged_into FROM conversations WHERE id = ?1")?
            .query_row(params![id], |r| r.get(0))
            .optional()?
            .flatten();
        match next {
            Some(next) => id = next,
            None => break,
        }
    }
    Ok(id)
}

/// Chats merged into another.
pub fn merged_ids(conn: &Connection) -> Result<std::collections::HashSet<Vec<u8>>> {
    let mut stmt = conn.prepare("SELECT id FROM conversations WHERE merged_into IS NOT NULL")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Moves what's arrived in each merged chat into the chat it was merged
/// into: messages the server has placed, with their reactions, receipts and
/// files, and how many are unread. A merged chat's own notes ("Bob started
/// this chat") aren't kept. Messages still on their way stay until they're
/// sent, since sending finds them where they are; once the merged chat has
/// ended, what's left moves too (unsent, as failed) and it goes. Returns the
/// chats something moved into, and files left over, to delete once committed.
pub fn fold_merged(conn: &Connection) -> Result<(Vec<Vec<u8>>, Vec<String>)> {
    let merged: Vec<(Vec<u8>, Vec<u8>, i64, bool)> = {
        let mut stmt = conn
            .prepare("SELECT id, merged_into, merge_offset, active FROM conversations WHERE merged_into IS NOT NULL")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut changed = Vec::new();
    let mut files = Vec::new();
    for (from, into, offset, active) in merged {
        if conversation(conn, &into)?.is_none() {
            // What it was merged into is gone (deleted from this device): so is it.
            files.extend(purge_conversation(conn, &from)?);
            continue;
        }
        conn.execute("DELETE FROM messages WHERE conversation_id = ?1 AND system = 1", params![from])?;
        if !active {
            conn.execute(
                "UPDATE messages SET status = ?2 WHERE conversation_id = ?1 AND status = ?3",
                params![from, message_status::FAILED, message_status::SENDING],
            )?;
        }
        let placed = if active { " AND seq IS NOT NULL" } else { "" };
        let moved = conn.execute(
            &format!(
                "UPDATE OR IGNORE messages SET conversation_id = ?2, epoch = epoch + ?3 WHERE conversation_id = ?1{placed}"
            ),
            params![from, into, offset],
        )?;
        follow_messages(conn, &from, &into, offset)?;
        if moved > 0 {
            conn.execute(
                "UPDATE conversations SET \
                 updated_at = MAX(updated_at, (SELECT updated_at FROM conversations WHERE id = ?1)) WHERE id = ?2",
                params![from, into],
            )?;
            count_unread(conn, &from)?;
            count_unread(conn, &into)?;
            changed.push(into.clone());
        }
        if !active {
            files.extend(purge_conversation(conn, &from)?);
        }
    }
    Ok((changed, files))
}

/// Saves the sync position fields of a conversation.
pub fn update_position(conn: &Connection, c: &ConversationRow) -> Result<()> {
    conn.execute(
        "UPDATE conversations SET mailbox = ?2, cursor = ?3, prev_commit_seq = ?4, epoch = ?5, member_count = ?6, \
         active = ?7 WHERE id = ?1",
        params![
            c.id,
            c.mailbox,
            c.cursor as i64,
            c.prev_commit_seq.map(|v| v as i64),
            c.epoch as i64,
            c.member_count as i64,
            c.active as i64
        ],
    )?;
    Ok(())
}

/// Something happened in a chat: it moves up in the list. With `unread` 1,
/// the message just added is unread.
pub fn touch_conversation(conn: &Connection, id: &[u8], unread: i64) -> Result<()> {
    conn.execute("UPDATE conversations SET updated_at = ?2 WHERE id = ?1", params![id, now_ms()])?;
    if unread > 0 {
        conn.execute(
            "UPDATE messages SET unread = 1 \
             WHERE local_id = (SELECT MAX(local_id) FROM messages) AND conversation_id = ?1",
            params![id],
        )?;
        count_unread(conn, id)?;
    }
    Ok(())
}

/// Counts a chat's unread messages, after that changed for any of them.
pub(crate) fn count_unread(conn: &Connection, id: &[u8]) -> Result<()> {
    conn.prepare_cached(
        "UPDATE conversations SET unread = \
             (SELECT COUNT(*) FROM messages WHERE conversation_id = ?1 AND unread = 1) WHERE id = ?1",
    )?
    .execute(params![id])?;
    Ok(())
}

/// A place in a chat, in the server's order: an epoch, and a number in that
/// epoch's mailbox.
pub type Place = (u64, u64);

/// SQL condition: a message is at the place (`?2`, `?3`) or before it. Any
/// message, without a place.
const UP_TO: &str = "(?2 IS NULL OR (epoch, seq) <= (?2, ?3))";

/// Marks what's in a chat read, up to a place in it if one is given.
pub fn mark_read(conn: &Connection, id: &[u8], up_to: Option<Place>) -> Result<()> {
    let (epoch, seq) = (up_to.map(|p| p.0 as i64), up_to.map(|p| p.1 as i64));
    // Read messages need no notification any more. A reply that shows here too
    // was read in its thread as well.
    for change in [
        "unread = 0 WHERE unread = 1 AND conversation_id = ?1",
        // The plus has it look at the few that wait, not at the chat's.
        "notified = 1 WHERE notified = 0 AND +conversation_id = ?1",
        "thread_unread = 0 WHERE thread_unread = 1 AND conversation_id = ?1 AND EXISTS (SELECT 1 FROM in_chat i \
         WHERE i.conversation_id = messages.conversation_id AND i.content_id = messages.content_id)",
    ] {
        conn.prepare_cached(&format!("UPDATE messages SET {change} AND {UP_TO}"))?.execute(params![id, epoch, seq])?;
    }
    conn.prepare_cached(
        "UPDATE conversation_prefs SET marked_unread = 0 WHERE conversation_id = ?1 AND marked_unread != 0",
    )?
    .execute(params![id])?;
    count_unread(conn, id)
}

/// Marks what's in a thread read, up to a place if one is given. Returns
/// whether anything was unread.
pub fn mark_thread_read(conn: &Connection, id: &[u8], root: &[u8], up_to: Option<Place>) -> Result<bool> {
    let changed = conn.execute(
        &format!(
            "UPDATE messages SET thread_unread = 0, unread = 0, notified = 1 WHERE conversation_id = ?1 \
             AND thread_root = ?4 AND (thread_unread = 1 OR unread = 1 OR notified = 0) AND {UP_TO}"
        ),
        params![id, up_to.map(|p| p.0 as i64), up_to.map(|p| p.1 as i64), root],
    )?;
    if changed > 0 {
        count_unread(conn, id)?;
    }
    Ok(changed > 0)
}

/// How far a chat has been read on this device: up to the first message that's
/// unread. `None` if that came from an older chat with the same person, whose
/// places are only this device's own.
pub fn read_so_far(conn: &Connection, chat: &ConversationRow) -> Result<Option<Place>> {
    let unread: Option<(i64, i64)> = conn
        .query_row(
            "SELECT epoch, seq FROM messages INDEXED BY messages_unread \
             WHERE conversation_id = ?1 AND unread = 1 AND seq IS NOT NULL ORDER BY epoch, seq LIMIT 1",
            params![chat.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match unread {
        Some((epoch, _)) if epoch < 0 => None,
        Some((epoch, seq)) => Some((epoch as u64, seq.saturating_sub(1).max(0) as u64)),
        None => Some((chat.epoch, chat.cursor)),
    })
}

/// Another of our devices read a chat, or a thread in it, up to a place this
/// device hasn't got to yet: what's on its way is read too.
pub fn read_ahead(conn: &Connection, id: &[u8], thread: &[u8], place: Place) -> Result<()> {
    conn.execute(
        "INSERT INTO read_ahead (conversation_id, thread, epoch, seq) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT DO UPDATE SET epoch = excluded.epoch, seq = excluded.seq \
         WHERE (excluded.epoch, excluded.seq) > (epoch, seq)",
        params![id, thread, place.0 as i64, place.1 as i64],
    )?;
    Ok(())
}

/// Marks read what has come in since, of what our other devices had read.
pub fn catch_up_read(conn: &Connection) -> Result<()> {
    let ahead: Vec<(Vec<u8>, Vec<u8>, i64, i64)> = {
        let mut stmt = conn.prepare_cached("SELECT conversation_id, thread, epoch, seq FROM read_ahead")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (id, thread, epoch, seq) in ahead {
        let place = Some((epoch as u64, seq as u64));
        if thread.is_empty() {
            mark_read(conn, &id, place)?;
        } else {
            mark_thread_read(conn, &id, &thread, place)?;
        }
    }
    // Done with those this device has got to, or never will.
    conn.execute(
        "DELETE FROM read_ahead WHERE NOT EXISTS (SELECT 1 FROM conversations c WHERE c.id = conversation_id \
         AND c.active = 1 AND c.fell_behind = 0 AND (c.epoch, c.cursor) < (read_ahead.epoch, read_ahead.seq))",
        [],
    )?;
    Ok(())
}

/// Chats that came with a history archive say how many messages are unread,
/// not which: they're the latest that count.
pub fn find_unread(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE messages SET unread = 1 WHERE deleted = 0 AND local_id IN ( \
             SELECT n.local_id FROM ( \
                 SELECT m.local_id, c.unread, ROW_NUMBER() OVER ( \
                     PARTITION BY m.conversation_id ORDER BY m.system, m.local_id DESC) AS nth \
                 FROM messages m JOIN conversations c ON c.id = m.conversation_id AND c.unread > ( \
                     SELECT COUNT(*) FROM messages u WHERE u.conversation_id = c.id AND u.unread = 1) \
                 WHERE m.outgoing = 0 AND (c.kind != ?1 OR m.thread_root IS NULL OR EXISTS ( \
                     SELECT 1 FROM for_us f WHERE f.conversation_id = m.conversation_id AND f.content_id = m.content_id) \
                     OR EXISTS (SELECT 1 FROM in_chat i \
                         WHERE i.conversation_id = m.conversation_id AND i.content_id = m.content_id)) \
             ) n WHERE n.nth <= n.unread)",
        params![conversation_kind::GROUP],
    )?;
    conn.execute(
        "UPDATE conversations SET unread = \
             (SELECT COUNT(*) FROM messages m WHERE m.conversation_id = conversations.id AND m.unread = 1) \
         WHERE unread > 0",
        [],
    )?;
    Ok(())
}

pub fn set_conversation_active(conn: &Connection, id: &[u8], active: bool) -> Result<()> {
    conn.execute("UPDATE conversations SET active = ?2 WHERE id = ?1", params![id, active as i64])?;
    Ok(())
}

// ---- read receipts ----

/// Incoming messages we haven't sent (or decided not to send) a read receipt
/// for, oldest first.
pub fn unreceipted_incoming(conn: &Connection, conversation_id: &[u8], limit: u32) -> Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT m.content_id FROM messages m WHERE m.conversation_id = ?1 AND m.outgoing = 0 AND m.system = 0 \
             AND m.deleted = 0 AND m.receipt_sent = 0 AND NOT ({ONLY_IN_THREAD}) ORDER BY m.local_id LIMIT ?2"
    ))?;
    let rows = stmt.query_map(params![conversation_id, limit], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Incoming replies in one thread we haven't sent a read receipt for.
pub fn unreceipted_in_thread(
    conn: &Connection,
    conversation_id: &[u8],
    root: &[u8],
    limit: u32,
) -> Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare_cached(
        "SELECT content_id FROM messages WHERE conversation_id = ?1 AND thread_root = ?2 AND outgoing = 0 \
         AND deleted = 0 AND receipt_sent = 0 ORDER BY local_id LIMIT ?3",
    )?;
    let rows =
        stmt.query_map(params![conversation_id, root, limit], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn set_receipt_sent(conn: &Connection, conversation_id: &[u8], content_ids: &[Vec<u8>]) -> Result<()> {
    let mut stmt =
        conn.prepare_cached("UPDATE messages SET receipt_sent = 1 WHERE conversation_id = ?1 AND content_id = ?2")?;
    for id in content_ids {
        stmt.execute(params![conversation_id, id])?;
    }
    Ok(())
}

/// Records that `reader` read one of our own messages. Returns whether it
/// was new.
pub fn add_read_receipt(
    conn: &Connection,
    conversation_id: &[u8],
    target: &[u8],
    reader: &[u8],
    reader_username: &str,
    read_at: i64,
) -> Result<bool> {
    let changed = conn.execute(
        "INSERT OR IGNORE INTO read_receipts (conversation_id, target, reader_account, reader_username, read_at) \
         SELECT ?1, ?2, ?3, ?4, ?5 WHERE EXISTS \
             (SELECT 1 FROM messages WHERE conversation_id = ?1 AND content_id = ?2 AND outgoing = 1)",
        params![conversation_id, target, reader, reader_username, read_at],
    )?;
    Ok(changed > 0)
}

// ---- messages ----

/// Records how many people one of our messages went to.
pub fn set_message_recipients(conn: &Connection, conversation_id: &[u8], content_id: &[u8], n: u32) -> Result<()> {
    conn.execute(
        "UPDATE messages SET recipients = ?3 WHERE conversation_id = ?1 AND content_id = ?2",
        params![conversation_id, content_id, n],
    )?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct NewMessage<'a> {
    pub conversation_id: &'a [u8],
    pub content_id: &'a [u8],
    pub sender_account: &'a [u8],
    pub sender_username: &'a str,
    pub outgoing: bool,
    pub system: bool,
    pub sent_at: i64,
    pub text: &'a str,
    pub reply_to: Option<&'a [u8]>,
    /// Replies in a thread: the thread's first message.
    pub thread_root: Option<&'a [u8]>,
    pub status: i64,
    /// (epoch, seq) in the server's order; `None` for unsent messages.
    pub position: Option<(u64, u64)>,
}

/// Newest first in the server's order; unsent messages count as newest. The
/// index `messages_by_position` is in this order.
pub const MESSAGE_ORDER_DESC: &str = "(m.seq IS NULL) DESC, m.epoch DESC, m.seq DESC, m.local_id DESC";

/// The same order, for the few messages that something else finds: the plus
/// keeps SQLite from going through the whole chat in this order instead.
pub const FEW_IN_ORDER_DESC: &str = "+(m.seq IS NULL) DESC, m.epoch DESC, m.seq DESC, m.local_id DESC";

/// And for messages that all have a place in the server's order.
pub const PLACED_ORDER_DESC: &str = "m.epoch DESC, m.seq DESC, m.local_id DESC";

/// The same order as something to compare: what's in an SQL row value for the
/// message called `name` in a query.
pub fn place_of(name: &str) -> String {
    format!("({name}.seq IS NULL), COALESCE({name}.epoch, 0), COALESCE({name}.seq, 0), {name}.local_id")
}

/// SQL for the messages of a page, given as `?2` (see [`page_of`]).
pub const ON_PAGE: &str = "(SELECT unhex(value) FROM json_each(?2))";

/// These messages, for [`ON_PAGE`].
pub fn page_of<'a>(content_ids: impl Iterator<Item = &'a Vec<u8>>) -> String {
    let ids: Vec<String> = content_ids.map(|id| format!("\"{}\"", hex::encode(id))).collect();
    format!("[{}]", ids.join(","))
}

/// Inserts a message; returns `false` if one with the same content id exists.
pub fn insert_message(conn: &Connection, m: &NewMessage<'_>) -> Result<bool> {
    let changed = conn.execute(
        "INSERT OR IGNORE INTO messages (conversation_id, content_id, sender_account, sender_username, outgoing, \
         system, sent_at, received_at, text, reply_to, status, epoch, seq, thread_root, thread_unread) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            m.conversation_id,
            m.content_id,
            m.sender_account,
            m.sender_username,
            m.outgoing as i64,
            m.system as i64,
            m.sent_at,
            now_ms(),
            m.text,
            m.reply_to,
            m.status,
            m.position.map(|(e, _)| e as i64),
            m.position.map(|(_, s)| s as i64),
            m.thread_root,
            (m.thread_root.is_some() && !m.outgoing) as i64
        ],
    )?;
    Ok(changed > 0)
}

/// Records where the server put one of our messages, or votes. Of a message
/// that two of our devices sent (see later.rs), the first counts: it's the one
/// everybody else has.
pub fn set_message_position(
    conn: &Connection,
    conversation_id: &[u8],
    content_id: &[u8],
    epoch: u64,
    seq: u64,
) -> Result<()> {
    for table in ["messages", "votes", "expense_events"] {
        conn.execute(
            &format!(
                "UPDATE {table} SET epoch = ?3, seq = ?4 WHERE conversation_id = ?1 AND content_id = ?2 \
                 AND (seq IS NULL OR (epoch, seq) > (?3, ?4))"
            ),
            params![conversation_id, content_id, epoch as i64, seq as i64],
        )?;
    }
    Ok(())
}

/// Another of our devices sent a message that this one has too, at `place`:
/// there's nothing left to send here.
pub fn sent_elsewhere(conn: &Connection, conversation_id: &[u8], content_id: &[u8], place: Place) -> Result<()> {
    conn.execute(
        "DELETE FROM outbox WHERE conversation_id = ?1 AND content_id = ?2 AND state IN (?3, ?4, ?5)",
        params![conversation_id, content_id, outbox_state::QUEUED, outbox_state::READY, outbox_state::CONFLICT],
    )?;
    set_message_status(conn, conversation_id, content_id, message_status::SENT)?;
    set_message_position(conn, conversation_id, content_id, place.0, place.1)
}

pub fn has_message(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM messages WHERE conversation_id = ?1 AND content_id = ?2)")?
        .query_row(params![conversation_id, content_id], |r| r.get(0))?)
}

/// Returns whether that's news about a message that's there.
pub fn set_message_status(conn: &Connection, conversation_id: &[u8], content_id: &[u8], status: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE messages SET status = ?3 WHERE conversation_id = ?1 AND content_id = ?2 AND status != ?3",
        params![conversation_id, content_id, status],
    )? > 0)
}

/// Applies an edit if `sender` wrote the target message. Returns whether it applied.
pub fn edit_message(
    conn: &Connection,
    conversation_id: &[u8],
    target: &[u8],
    sender: &[u8],
    text: &str,
) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE messages SET text = ?4, edited_at = ?5 WHERE conversation_id = ?1 AND content_id = ?2 \
         AND sender_account = ?3 AND deleted = 0 AND system = 0",
        params![conversation_id, target, sender, text, now_ms()],
    )? > 0)
}

/// Who deleted a message, in `messages.deleted`. 0: nobody.
pub mod deleted_by {
    pub const AUTHOR: i64 = 1;
    pub const ADMIN: i64 = 2;
    /// Nobody: its time was up, and only its place is left, for the thread
    /// under it (see disappearing.rs).
    pub const TIME: i64 = 3;
}

/// Who deleted a message (see [`deleted_by`]). 0 for one we don't have, too.
pub fn deleted_by(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<i64> {
    let by = conn
        .query_row(
            "SELECT deleted FROM messages WHERE conversation_id = ?1 AND content_id = ?2",
            params![conversation_id, content_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(by.unwrap_or_default())
}

/// Deletes a message for `sender`, if they wrote it or may delete `anyones`.
/// Returns whether that changed something.
pub fn delete_message(
    conn: &Connection,
    conversation_id: &[u8],
    target: &[u8],
    sender: &[u8],
    anyones: bool,
) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE messages SET text = '', deleted = CASE WHEN sender_account = ?3 THEN ?5 ELSE ?6 END, unread = 0 \
         WHERE conversation_id = ?1 AND content_id = ?2 AND (sender_account = ?3 OR ?4) AND deleted = 0 AND system = 0",
        params![conversation_id, target, sender, anyones, deleted_by::AUTHOR, deleted_by::ADMIN],
    )?;
    if changed == 0 {
        return Ok(false);
    }
    for (table, message) in [
        ("reactions", "target"),
        ("mentions", "content_id"),
        ("for_us", "content_id"),
        ("link_previews", "content_id"),
        ("polls", "content_id"),
        ("votes", "target"),
    ] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE conversation_id = ?1 AND {message} = ?2"),
            params![conversation_id, target],
        )?;
    }
    count_unread(conn, conversation_id)?;
    Ok(true)
}

pub fn set_reaction(
    conn: &Connection,
    conversation_id: &[u8],
    target: &[u8],
    sender: &[u8],
    username: &str,
    emoji: Option<&str>,
) -> Result<()> {
    match emoji {
        Some(emoji) => conn.execute(
            "INSERT INTO reactions (conversation_id, target, sender_account, sender_username, emoji, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(conversation_id, target, sender_account) \
             DO UPDATE SET emoji = excluded.emoji, updated_at = excluded.updated_at",
            params![conversation_id, target, sender, username, emoji, now_ms()],
        )?,
        None => conn.execute(
            "DELETE FROM reactions WHERE conversation_id = ?1 AND target = ?2 AND sender_account = ?3",
            params![conversation_id, target, sender],
        )?,
    };
    Ok(())
}

// ---- attachments ----

#[derive(Debug, Clone, Default)]
pub struct AttachmentRow {
    pub conversation_id: Vec<u8>,
    pub content_id: Vec<u8>,
    pub position: i64,
    pub kind: i64,
    pub blob_id: Option<Vec<u8>>,
    pub key: Vec<u8>,
    pub digest: Option<Vec<u8>>,
    pub size: i64,
    pub content_type: String,
    pub file_name: String,
    pub width: i64,
    pub height: i64,
    pub duration_ms: i64,
    pub thumbnail: Option<Vec<u8>>,
    pub waveform: Option<Vec<u8>>,
    pub state: i64,
    pub path: Option<String>,
    pub error: Option<String>,
}

const ATTACHMENT_COLUMNS: &str = "conversation_id, content_id, position, kind, blob_id, key, digest, size, \
     content_type, file_name, width, height, duration_ms, thumbnail, waveform, state, path, error";

fn attachment_from_row(r: &Row<'_>) -> rusqlite::Result<AttachmentRow> {
    Ok(AttachmentRow {
        conversation_id: r.get(0)?,
        content_id: r.get(1)?,
        position: r.get(2)?,
        kind: r.get(3)?,
        blob_id: r.get(4)?,
        key: r.get(5)?,
        digest: r.get(6)?,
        size: r.get(7)?,
        content_type: r.get(8)?,
        file_name: r.get(9)?,
        width: r.get(10)?,
        height: r.get(11)?,
        duration_ms: r.get(12)?,
        thumbnail: r.get(13)?,
        waveform: r.get(14)?,
        state: r.get(15)?,
        path: r.get(16)?,
        error: r.get(17)?,
    })
}

pub fn insert_attachment(conn: &Connection, a: &AttachmentRow) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT OR IGNORE INTO attachments ({ATTACHMENT_COLUMNS}) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)"
        ),
        params![
            a.conversation_id,
            a.content_id,
            a.position,
            a.kind,
            a.blob_id,
            a.key,
            a.digest,
            a.size,
            a.content_type,
            a.file_name,
            a.width,
            a.height,
            a.duration_ms,
            a.thumbnail,
            a.waveform,
            a.state,
            a.path,
            a.error
        ],
    )?;
    Ok(())
}

/// A message's attachments, in order.
pub fn attachments(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<Vec<AttachmentRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {ATTACHMENT_COLUMNS} FROM attachments WHERE conversation_id = ?1 AND content_id = ?2 ORDER BY position"
    ))?;
    let rows = stmt.query_map(params![conversation_id, content_id], attachment_from_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The attachments of a page's messages (see [`page_of`]), each message's in
/// order.
pub fn attachments_on(conn: &Connection, conversation_id: &[u8], page: &str) -> Result<Vec<AttachmentRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {ATTACHMENT_COLUMNS} FROM attachments WHERE conversation_id = ?1 AND content_id IN {ON_PAGE} \
         ORDER BY content_id, position"
    ))?;
    let rows = stmt.query_map(params![conversation_id, page], attachment_from_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn attachment(
    conn: &Connection,
    conversation_id: &[u8],
    content_id: &[u8],
    position: i64,
) -> Result<Option<AttachmentRow>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {ATTACHMENT_COLUMNS} FROM attachments \
                 WHERE conversation_id = ?1 AND content_id = ?2 AND position = ?3"
            ),
            params![conversation_id, content_id, position],
            attachment_from_row,
        )
        .optional()?)
}

pub fn set_attachment_uploaded(
    conn: &Connection,
    conversation_id: &[u8],
    content_id: &[u8],
    position: i64,
    blob_id: &[u8],
    digest: &[u8],
) -> Result<()> {
    conn.execute(
        "UPDATE attachments SET blob_id = ?4, digest = ?5, state = ?6 \
         WHERE conversation_id = ?1 AND content_id = ?2 AND position = ?3",
        params![conversation_id, content_id, position, blob_id, digest, attachment_state::SENT],
    )?;
    Ok(())
}

pub fn set_attachment_state(
    conn: &Connection,
    conversation_id: &[u8],
    content_id: &[u8],
    position: i64,
    state: i64,
    path: Option<&str>,
    error: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE attachments SET state = ?4, path = ?5, error = ?6 \
         WHERE conversation_id = ?1 AND content_id = ?2 AND position = ?3",
        params![conversation_id, content_id, position, state, path, error],
    )?;
    Ok(())
}

/// Where a message's file is on this device, as stored.
pub struct StoredFile {
    pub conversation_id: Vec<u8>,
    pub content_id: Vec<u8>,
    pub position: i64,
    pub content_type: String,
    pub file_name: String,
    pub path: Option<String>,
    /// We sent it.
    pub ours: bool,
}

/// The files on this device, and those that couldn't be fetched.
pub fn stored_files(conn: &Connection) -> Result<Vec<StoredFile>> {
    let mut stmt = conn.prepare(
        "SELECT a.conversation_id, a.content_id, a.position, a.content_type, a.file_name, a.path, \
         EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id = a.conversation_id \
                 AND m.content_id = a.content_id AND m.outgoing = 1) \
         FROM attachments a WHERE a.path IS NOT NULL OR a.state = ?1",
    )?;
    let rows = stmt.query_map(params![attachment_state::FAILED], |r| {
        Ok(StoredFile {
            conversation_id: r.get(0)?,
            content_id: r.get(1)?,
            position: r.get(2)?,
            content_type: r.get(3)?,
            file_name: r.get(4)?,
            path: r.get(5)?,
            ours: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Says where a file on this device has moved to.
pub fn move_attachment(conn: &Connection, file: &StoredFile, path: &str) -> Result<()> {
    conn.execute(
        "UPDATE attachments SET path = ?4 WHERE conversation_id = ?1 AND content_id = ?2 AND position = ?3",
        params![file.conversation_id, file.content_id, file.position, path],
    )?;
    Ok(())
}

/// Our messages with files still to upload, or uploaded but not yet sent.
pub fn unsent_media(conn: &Connection) -> Result<Vec<(Vec<u8>, Vec<u8>)>> {
    // Status 0 is SENDING: as a number, so it's found by its index.
    let mut stmt = conn.prepare_cached(
        "SELECT DISTINCT m.conversation_id, m.content_id FROM messages m \
         JOIN attachments a ON a.conversation_id = m.conversation_id AND a.content_id = m.content_id \
         WHERE m.outgoing = 1 AND m.status = 0 \
         AND NOT EXISTS (SELECT 1 FROM outbox o WHERE o.conversation_id = m.conversation_id AND o.content_id = m.content_id) \
         ORDER BY m.local_id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// One of our messages, as needed to send it.
pub struct OutgoingMessage {
    pub text: String,
    pub reply_to: Option<Vec<u8>>,
    pub thread_root: Option<Vec<u8>>,
    pub also_in_chat: bool,
    pub sent_at: i64,
}

pub fn outgoing_message(
    conn: &Connection,
    conversation_id: &[u8],
    content_id: &[u8],
) -> Result<Option<OutgoingMessage>> {
    Ok(conn
        .query_row(
            "SELECT text, reply_to, thread_root, EXISTS (SELECT 1 FROM in_chat i \
                 WHERE i.conversation_id = m.conversation_id AND i.content_id = m.content_id), sent_at FROM messages m \
             WHERE conversation_id = ?1 AND content_id = ?2 AND outgoing = 1",
            params![conversation_id, content_id],
            |r| {
                Ok(OutgoingMessage {
                    text: r.get(0)?,
                    reply_to: r.get(1)?,
                    thread_root: r.get(2)?,
                    also_in_chat: r.get(3)?,
                    sent_at: r.get(4)?,
                })
            },
        )
        .optional()?)
}

/// Forgets a message's attachments; returns the files to delete.
pub fn take_attachments(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<Vec<String>> {
    let paths = attachments(conn, conversation_id, content_id)?.into_iter().filter_map(|a| a.path).collect();
    conn.execute(
        "DELETE FROM attachments WHERE conversation_id = ?1 AND content_id = ?2",
        params![conversation_id, content_id],
    )?;
    Ok(paths)
}

// ---- threads ----

/// SQL condition, on a message `m`: a reply in a thread whose first message we
/// have. Those show in their thread; replies under a message we never got
/// (sent before we joined) show in the chat like any reply.
pub const IN_KNOWN_THREAD: &str = "m.thread_root IS NOT NULL AND EXISTS (SELECT 1 FROM messages t \
     WHERE t.conversation_id = m.conversation_id AND t.content_id = m.thread_root)";

/// The same, without the replies that show in the chat too.
pub const ONLY_IN_THREAD: &str = "m.thread_root IS NOT NULL AND EXISTS (SELECT 1 FROM messages t \
     WHERE t.conversation_id = m.conversation_id AND t.content_id = m.thread_root) \
     AND NOT EXISTS (SELECT 1 FROM in_chat i \
     WHERE i.conversation_id = m.conversation_id AND i.content_id = m.content_id)";

/// A reply in a thread shows in the chat too.
pub fn show_in_chat(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO in_chat (conversation_id, content_id) VALUES (?1, ?2)",
        params![conversation_id, content_id],
    )?;
    Ok(())
}

/// It shows in its thread only, after all.
pub fn show_only_in_thread(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<()> {
    conn.execute(
        "DELETE FROM in_chat WHERE conversation_id = ?1 AND content_id = ?2",
        params![conversation_id, content_id],
    )?;
    Ok(())
}

/// A message was sent without a sound.
pub fn mark_silent(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO silent (conversation_id, content_id) VALUES (?1, ?2)",
        params![conversation_id, content_id],
    )?;
    Ok(())
}

pub fn is_silent(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM silent WHERE conversation_id = ?1 AND content_id = ?2)",
        params![conversation_id, content_id],
        |r| r.get(0),
    )?)
}

/// The thread a reply to `target` goes in: the thread `target` is in, or the
/// one it starts. `None` if we don't have `target`.
pub fn thread_root_of(conn: &Connection, conversation_id: &[u8], target: &[u8]) -> Result<Option<Vec<u8>>> {
    Ok(conn
        .query_row(
            "SELECT COALESCE(thread_root, content_id) FROM messages WHERE conversation_id = ?1 AND content_id = ?2",
            params![conversation_id, target],
            |r| r.get(0),
        )
        .optional()?)
}

/// The accounts following the thread that starts with message `?2` of chat
/// `?1`: whoever wrote in it, or was mentioned in it.
const THREAD_FOLLOWERS: &str = "SELECT sender_account FROM messages WHERE conversation_id = ?1 AND content_id = ?2 \
     UNION SELECT sender_account FROM messages WHERE conversation_id = ?1 AND thread_root = ?2 \
     UNION SELECT x.account_id FROM messages t \
     JOIN mentions x ON x.conversation_id = t.conversation_id AND x.content_id = t.content_id \
     WHERE t.conversation_id = ?1 AND t.thread_root = ?2 \
     UNION SELECT x.account_id FROM messages t \
     JOIN mentions x ON x.conversation_id = t.conversation_id AND x.content_id = t.content_id \
     WHERE t.conversation_id = ?1 AND t.content_id = ?2";

/// Whether we (`me`) follow a thread.
pub fn follows_thread(conn: &Connection, conversation_id: &[u8], root: &[u8], me: &[u8]) -> Result<bool> {
    Ok(conn
        .prepare_cached(&format!("SELECT ?3 IN ({THREAD_FOLLOWERS})"))?
        .query_row(params![conversation_id, root, me], |r| r.get(0))?)
}

/// Hands a message no notification, as if it had been seen.
pub fn set_notified(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<()> {
    conn.execute(
        "UPDATE messages SET notified = 1 WHERE conversation_id = ?1 AND content_id = ?2",
        params![conversation_id, content_id],
    )?;
    Ok(())
}

// ---- outbox ----

#[derive(Debug, Clone)]
pub struct OutboxRow {
    pub id: i64,
    pub conversation_id: Vec<u8>,
    pub kind: i64,
    pub state: i64,
    pub mailbox: Option<Vec<u8>>,
    pub client_msg_id: Vec<u8>,
    pub prev_commit_seq: Option<u64>,
    pub payload: Option<Vec<u8>>,
    pub plaintext: Option<Vec<u8>>,
    pub content_id: Option<Vec<u8>>,
    pub depends_on: Option<i64>,
    pub op_id: Option<i64>,
    pub epoch: Option<u64>,
    pub seq: Option<u64>,
    /// Typing indicators: dropped instead of re-sent when they go stale.
    pub ephemeral: bool,
    /// Wakes the other members' devices when posted (messages worth a
    /// notification).
    pub notify: bool,
    /// Starts a call: the devices it wakes ring.
    pub ring: bool,
}

const OUTBOX_COLUMNS: &str = "id, conversation_id, kind, state, mailbox, client_msg_id, prev_commit_seq, payload, \
     plaintext, content_id, depends_on, op_id, epoch, seq, ephemeral, notify, ring";

fn outbox_from_row(r: &Row<'_>) -> rusqlite::Result<OutboxRow> {
    Ok(OutboxRow {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        kind: r.get(2)?,
        state: r.get(3)?,
        mailbox: r.get(4)?,
        client_msg_id: r.get(5)?,
        prev_commit_seq: r.get::<_, Option<i64>>(6)?.map(|v| v as u64),
        payload: r.get(7)?,
        plaintext: r.get(8)?,
        content_id: r.get(9)?,
        depends_on: r.get(10)?,
        op_id: r.get(11)?,
        epoch: r.get::<_, Option<i64>>(12)?.map(|v| v as u64),
        seq: r.get::<_, Option<i64>>(13)?.map(|v| v as u64),
        ephemeral: r.get::<_, i64>(14)? != 0,
        notify: r.get::<_, i64>(15)? != 0,
        ring: r.get::<_, i64>(16)? != 0,
    })
}

pub fn insert_outbox(conn: &Connection, row: &OutboxRow) -> Result<i64> {
    conn.execute(
        "INSERT INTO outbox (conversation_id, kind, state, mailbox, client_msg_id, prev_commit_seq, payload, plaintext, \
         content_id, depends_on, op_id, epoch, seq, ephemeral, notify, created_at, ring) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            row.conversation_id,
            row.kind,
            row.state,
            row.mailbox,
            row.client_msg_id,
            row.prev_commit_seq.map(|v| v as i64),
            row.payload,
            row.plaintext,
            row.content_id,
            row.depends_on,
            row.op_id,
            row.epoch.map(|v| v as i64),
            row.seq.map(|v| v as i64),
            row.ephemeral as i64,
            row.notify as i64,
            now_ms(),
            row.ring as i64
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// What goes out first when a lot waits.
pub mod rank {
    /// What starts, answers or ends a call.
    pub const CALL: i64 = -1;
    /// What people did.
    pub const FIRST: i64 = 0;
    /// What's only good for a while: that someone is typing, or where they are.
    pub const SOON: i64 = 1;
    /// What nobody waits for.
    pub const ANY_TIME: i64 = 2;
}

/// Lets others go before an outbox row.
pub fn set_outbox_rank(conn: &Connection, id: i64, rank: i64) -> Result<()> {
    conn.execute("UPDATE outbox SET rank = ?2 WHERE id = ?1", params![id, rank])?;
    Ok(())
}

/// An outbox row that's still to go out, without what's in it.
pub struct Waiting {
    pub id: i64,
    pub conversation_id: Vec<u8>,
    /// Where it goes, or would go now if it still has to be encrypted.
    pub mailbox: Vec<u8>,
    pub ready: bool,
    /// An invitation: where the commit it waits for goes.
    pub behind: Option<Vec<u8>>,
    pub commit: bool,
    pub rank: i64,
}

pub fn waiting_to_go(conn: &Connection) -> Result<Vec<Waiting>> {
    let mut stmt = conn.prepare_cached(
        "SELECT o.id, o.conversation_id, COALESCE(o.mailbox, c.mailbox, x''), o.state = ?2, w.mailbox, o.kind = 1, \
         o.rank \
         FROM outbox o LEFT JOIN conversations c ON c.id = o.conversation_id \
         LEFT JOIN outbox w ON w.id = o.depends_on AND w.state = ?2 \
         WHERE o.state = ?1 OR o.state = ?2 AND o.mailbox IS NOT NULL AND o.payload IS NOT NULL \
         OR o.state = ?3 AND o.mailbox IS NOT NULL AND w.mailbox IS NOT NULL ORDER BY o.id",
    )?;
    let rows = stmt
        .query_map(params![outbox_state::QUEUED, outbox_state::READY, outbox_state::BLOCKED], |r| {
            Ok(Waiting {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                mailbox: r.get(2)?,
                ready: r.get(3)?,
                behind: r.get(4)?,
                commit: r.get(5)?,
                rank: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The next message to post to this mailbox.
pub fn next_ready(conn: &Connection, mailbox: &[u8]) -> Result<Option<OutboxRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {OUTBOX_COLUMNS} FROM outbox WHERE mailbox = ?1 AND state = ?2 AND payload IS NOT NULL ORDER BY id LIMIT 1"
    ))?;
    Ok(stmt.query_row(params![mailbox, outbox_state::READY], outbox_from_row).optional()?)
}

/// What to encrypt next in a chat: up to `most` of what people did, or else
/// one of the others, so that nothing people do next waits for more of them.
pub fn next_queued(conn: &Connection, conversation_id: &[u8], most: usize) -> Result<Vec<OutboxRow>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {OUTBOX_COLUMNS}, rank FROM outbox WHERE conversation_id = ?1 AND state = ?2 ORDER BY rank, id LIMIT ?3"
    ))?;
    let rows = stmt
        .query_map(params![conversation_id, outbox_state::QUEUED, most as i64], |r| {
            Ok((outbox_from_row(r)?, r.get::<_, i64>("rank")?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let first = rows.iter().take_while(|(_, rank)| *rank <= rank::FIRST).count().max(1);
    Ok(rows.into_iter().take(first).map(|(row, _)| row).collect())
}

/// Drops what would say that we're typing, or stopped: what comes next says it.
pub fn delete_unsent_typing(conn: &Connection, conversation_id: &[u8]) -> Result<()> {
    conn.prepare_cached("DELETE FROM outbox WHERE conversation_id = ?1 AND ephemeral = 1 AND state IN (?2, ?3, ?4)")?
        .execute(params![conversation_id, outbox_state::QUEUED, outbox_state::READY, outbox_state::CONFLICT])?;
    Ok(())
}

pub fn outbox_in_state(conn: &Connection, state: i64) -> Result<Vec<OutboxRow>> {
    let mut stmt = conn.prepare(&format!("SELECT {OUTBOX_COLUMNS} FROM outbox WHERE state = ?1 ORDER BY id"))?;
    let rows = stmt.query_map(params![state], outbox_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn outbox_row(conn: &Connection, id: i64) -> Result<Option<OutboxRow>> {
    Ok(conn
        .query_row(&format!("SELECT {OUTBOX_COLUMNS} FROM outbox WHERE id = ?1"), params![id], outbox_from_row)
        .optional()?)
}

/// Our own posted message with this id in this mailbox, if any.
pub fn own_outbox_row(conn: &Connection, mailbox: &[u8], client_msg_id: &[u8]) -> Result<Option<OutboxRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {OUTBOX_COLUMNS} FROM outbox WHERE mailbox = ?1 AND client_msg_id = ?2"),
            params![mailbox, client_msg_id],
            outbox_from_row,
        )
        .optional()?)
}

pub fn pending_commit_row(conn: &Connection, conversation_id: &[u8]) -> Result<Option<OutboxRow>> {
    Ok(conn
        .query_row(
            &format!("SELECT {OUTBOX_COLUMNS} FROM outbox WHERE conversation_id = ?1 AND kind = 1 ORDER BY id LIMIT 1"),
            params![conversation_id],
            outbox_from_row,
        )
        .optional()?)
}

pub fn set_outbox_ready(
    conn: &Connection,
    id: i64,
    mailbox: &[u8],
    epoch: u64,
    prev_commit_seq: Option<u64>,
    payload: &[u8],
) -> Result<()> {
    conn.execute(
        "UPDATE outbox SET state = ?2, mailbox = ?3, epoch = ?4, prev_commit_seq = ?5, payload = ?6 WHERE id = ?1",
        params![id, outbox_state::READY, mailbox, epoch as i64, prev_commit_seq.map(|v| v as i64), payload],
    )?;
    Ok(())
}

pub fn set_outbox_accepted(conn: &Connection, id: i64, seq: u64) -> Result<()> {
    conn.execute(
        "UPDATE outbox SET state = ?2, seq = ?3 WHERE id = ?1",
        params![id, outbox_state::ACCEPTED, seq as i64],
    )?;
    Ok(())
}

/// Makes a queued message wake the other members' devices when it goes out.
pub fn set_outbox_notify(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("UPDATE outbox SET notify = 1 WHERE id = ?1", params![id])?;
    Ok(())
}

/// Makes a queued message ring the devices it wakes: it starts a call.
pub fn set_outbox_ring(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("UPDATE outbox SET notify = 1, ring = 1 WHERE id = ?1", params![id])?;
    Ok(())
}

/// Puts a rejected application message back in the queue to be re-encrypted.
pub fn requeue_outbox(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "UPDATE outbox SET state = ?2, mailbox = NULL, epoch = NULL, prev_commit_seq = NULL, payload = NULL, seq = NULL \
         WHERE id = ?1",
        params![id, outbox_state::CONFLICT],
    )?;
    Ok(())
}

pub fn release_conflicts(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE outbox SET state = ?1 WHERE state = ?2",
        params![outbox_state::QUEUED, outbox_state::CONFLICT],
    )?)
}

/// Lets out what waited for a commit: Welcomes as they are; one sent in a
/// chat still has to be encrypted there.
pub fn release_dependents(conn: &Connection, commit_row_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE outbox SET state = CASE WHEN payload IS NULL THEN ?4 ELSE ?2 END, depends_on = NULL \
         WHERE depends_on = ?1 AND state = ?3",
        params![commit_row_id, outbox_state::READY, outbox_state::BLOCKED, outbox_state::QUEUED],
    )?;
    Ok(())
}

pub fn delete_outbox(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM outbox WHERE id = ?1", params![id])?;
    Ok(())
}

/// Drops a commit that lost its race, together with the Welcomes that were
/// waiting for it.
pub fn discard_commit(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM outbox WHERE id = ?1 OR depends_on = ?1", params![id])?;
    Ok(())
}

/// Drops accepted application rows left in a mailbox the group has moved on from.
pub fn delete_accepted_in_mailbox(conn: &Connection, mailbox: &[u8]) -> Result<()> {
    conn.execute(
        "DELETE FROM outbox WHERE mailbox = ?1 AND state = ?2 AND kind = 2",
        params![mailbox, outbox_state::ACCEPTED],
    )?;
    Ok(())
}

/// Drops our proposals for a conversation; they only count in the epoch
/// they were made in.
pub fn delete_proposals(conn: &Connection, conversation_id: &[u8]) -> Result<()> {
    conn.execute("DELETE FROM outbox WHERE conversation_id = ?1 AND kind = 3", params![conversation_id])?;
    Ok(())
}

/// Goes up with every message and change to a chat that's queued.
pub fn queued_ever(conn: &Connection) -> Result<i64> {
    let mut stmt =
        conn.prepare_cached("SELECT COALESCE(SUM(seq), 0) FROM sqlite_sequence WHERE name IN ('outbox', 'ops')")?;
    Ok(stmt.query_row([], |r| r.get(0))?)
}

pub fn outbox_len(conn: &Connection) -> Result<u32> {
    Ok(conn.query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get::<_, i64>(0))? as u32)
}

// ---- ops ----

#[derive(Debug, Clone)]
pub struct OpRow {
    pub id: i64,
    pub conversation_id: Vec<u8>,
    pub op: String,
    pub attempts: u32,
}

pub fn insert_op(conn: &Connection, conversation_id: &[u8], op: &str) -> Result<i64> {
    conn.execute(
        "INSERT INTO ops (conversation_id, op, state, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![conversation_id, op, op_state::PENDING, now_ms()],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Has an op wait until `not_before`.
pub fn delay_op(conn: &Connection, id: i64, not_before: i64) -> Result<()> {
    conn.execute("UPDATE ops SET not_before = ?2 WHERE id = ?1", params![id, not_before])?;
    Ok(())
}

/// When the next op that's waiting its turn may go, after `now`.
pub fn next_op_at(conn: &Connection, now: i64) -> Result<Option<i64>> {
    Ok(conn.query_row(
        "SELECT MIN(not_before) FROM ops WHERE state = ?1 AND not_before > ?2",
        params![op_state::PENDING, now],
        |r| r.get(0),
    )?)
}

/// Ops to carry out, leaving out those waiting their turn after `now`.
pub fn pending_ops(conn: &Connection, now: i64) -> Result<Vec<OpRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, conversation_id, op, attempts FROM ops WHERE state = ?1 AND not_before <= ?2 ORDER BY id",
    )?;
    let rows = stmt
        .query_map(params![op_state::PENDING, now], |r| {
            Ok(OpRow { id: r.get(0)?, conversation_id: r.get(1)?, op: r.get(2)?, attempts: r.get::<_, i64>(3)? as u32 })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// A conversation's unfinished ops, the oldest first, as JSON.
pub fn open_ops(conn: &Connection, conversation_id: &[u8]) -> Result<Vec<String>> {
    let mut stmt =
        conn.prepare_cached("SELECT op FROM ops WHERE conversation_id = ?1 AND state IN (?2, ?3) ORDER BY id")?;
    let rows = stmt.query_map(params![conversation_id, op_state::PENDING, op_state::COMMITTED], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether a conversation has an unfinished op with exactly this JSON.
pub fn has_open_op(conn: &Connection, conversation_id: &[u8], op_json: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM ops WHERE conversation_id = ?1 AND op = ?2 AND state IN (?3, ?4))",
        )?
        .query_row(params![conversation_id, op_json, op_state::PENDING, op_state::COMMITTED], |r| r.get(0))?)
}

/// The conversations with an unfinished op with exactly this JSON.
pub fn with_open_op(conn: &Connection, op_json: &str) -> Result<std::collections::HashSet<Vec<u8>>> {
    let mut stmt = conn.prepare_cached("SELECT conversation_id FROM ops WHERE op = ?1 AND state IN (?2, ?3)")?;
    let rows = stmt.query_map(params![op_json, op_state::PENDING, op_state::COMMITTED], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Moves a conversation's ops with this JSON from state `from` to `to`.
/// Returns how many moved.
pub fn move_ops(conn: &Connection, conversation_id: &[u8], op_json: &str, from: &[i64], to: i64) -> Result<usize> {
    let mut moved = 0;
    for state in from {
        moved += conn.execute(
            "UPDATE ops SET state = ?4 WHERE conversation_id = ?1 AND op = ?2 AND state = ?3",
            params![conversation_id, op_json, state, to],
        )?;
    }
    Ok(moved)
}

/// Drops unfinished ops of a conversation.
pub fn delete_open_ops(conn: &Connection, ids: &[i64]) -> Result<()> {
    let mut stmt = conn.prepare_cached("DELETE FROM ops WHERE id = ?1")?;
    for id in ids {
        stmt.execute(params![id])?;
    }
    Ok(())
}

pub fn set_op_state(conn: &Connection, id: i64, state: i64) -> Result<()> {
    conn.execute("UPDATE ops SET state = ?2 WHERE id = ?1", params![id, state])?;
    Ok(())
}

pub fn bump_op(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("UPDATE ops SET state = ?2, attempts = attempts + 1 WHERE id = ?1", params![id, op_state::COMMITTED])?;
    Ok(())
}

// ---- location sharing ----

/// Kinds of outbox rows that a newer row of the same kind for the same
/// conversation makes pointless, so an unsent one is replaced.
pub mod latest_only {
    pub const LOCATION: i64 = 1;
    pub const WAKE: i64 = 2;
    pub const PROFILE: i64 = 3;
    pub const ABILITIES: i64 = 4;
    /// Our name in a call's room.
    pub const CALL_DEVICE: i64 = 5;
}

/// Marks an outbox row as replaceable by a newer one of the same kind.
pub fn set_outbox_latest_only(conn: &Connection, id: i64, kind: i64) -> Result<()> {
    conn.execute("UPDATE outbox SET latest_only = ?2 WHERE id = ?1", params![id, kind])?;
    Ok(())
}

/// Drops rows of one replaceable kind for a conversation that haven't gone out yet.
pub fn delete_unsent_latest_only(conn: &Connection, conversation_id: &[u8], kind: i64) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM outbox WHERE conversation_id = ?1 AND latest_only = ?5 AND state IN (?2, ?3, ?4)",
        params![conversation_id, outbox_state::QUEUED, outbox_state::READY, outbox_state::CONFLICT, kind],
    )?)
}

// ---- push notifications ----

/// Stores a member's wake token (replacing the one we had).
pub fn set_wake_token(
    conn: &Connection,
    conversation_id: &[u8],
    account_id: &[u8],
    device_id: &[u8],
    username: &str,
    token: &[u8],
) -> Result<()> {
    conn.execute(
        "INSERT INTO wake_tokens (conversation_id, account_id, device_id, username, token, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (conversation_id, account_id, device_id) DO UPDATE SET \
         username = excluded.username, token = excluded.token, updated_at = excluded.updated_at",
        params![conversation_id, account_id, device_id, username, token, now_ms()],
    )?;
    Ok(())
}

pub fn delete_wake_token(conn: &Connection, conversation_id: &[u8], account_id: &[u8], device_id: &[u8]) -> Result<()> {
    conn.execute(
        "DELETE FROM wake_tokens WHERE conversation_id = ?1 AND account_id = ?2 AND device_id = ?3",
        params![conversation_id, account_id, device_id],
    )?;
    Ok(())
}

/// Forgets the wake token of someone who left or was removed.
pub fn delete_member_wake_token(conn: &Connection, conversation_id: &[u8], username: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM wake_tokens WHERE conversation_id = ?1 AND username = ?2",
        params![conversation_id, username],
    )?;
    Ok(())
}

pub fn delete_conversation_wake_tokens(conn: &Connection, conversation_id: &[u8]) -> Result<()> {
    conn.execute("DELETE FROM wake_tokens WHERE conversation_id = ?1", params![conversation_id])?;
    Ok(())
}

/// The other members' wake tokens in a conversation.
pub fn wake_tokens(conn: &Connection, conversation_id: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare_cached("SELECT DISTINCT token FROM wake_tokens WHERE conversation_id = ?1")?;
    let rows = stmt.query_map(params![conversation_id], |r| r.get(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The wake tokens of the people a call rings: those whose apps take calls,
/// and not our own other devices.
pub fn ring_tokens(conn: &Connection, conversation_id: &[u8], our_account: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare_cached(
        "SELECT DISTINCT token FROM wake_tokens WHERE conversation_id = ?1 AND account_id != ?2 \
         AND account_id IN (SELECT account_id FROM call_ready) ORDER BY account_id",
    )?;
    let rows = stmt.query_map(params![conversation_id, our_account], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The wake tokens to name when posting one of our messages: everyone's,
/// except that a reply in a group thread wakes only the people following it.
/// In a `quiet` group every message wakes only the people it's for: those it
/// mentions, who it answers, and who follows its thread. Each person has one,
/// for all their devices.
///
/// The server takes only so many, so they come in the order to keep them in:
/// the people the message mentions, who it answers, the others, and last our
/// own other devices. That order isn't for the server (see post_and_wake).
/// In a quiet group our own aren't woken: they'd be named with every message
/// of ours, which would tell the server whose it is.
pub fn wake_tokens_for_message(
    conn: &Connection,
    conversation_id: &[u8],
    content_id: &[u8],
    me: &[u8],
    quiet: bool,
) -> Result<Vec<Vec<u8>>> {
    const MENTIONED: &str = "SELECT account_id FROM mentions WHERE conversation_id = ?1 AND content_id = ?3";
    const ANSWERED: &str = "SELECT r.sender_account FROM messages m JOIN messages r \
         ON r.conversation_id = m.conversation_id AND r.content_id = m.reply_to \
         WHERE m.conversation_id = ?1 AND m.content_id = ?3";
    // The thread it's in, and whether it's for everyone in the chat.
    let (thread, for_everyone): (Option<Vec<u8>>, bool) = conn
        .query_row(
            &format!(
                "SELECT m.thread_root, c.kind != {group} OR (NOT ({ONLY_IN_THREAD}) AND (NOT ?3 \
                     OR EXISTS (SELECT 1 FROM mentions x WHERE x.conversation_id = m.conversation_id \
                         AND x.content_id = m.content_id AND x.kind = {everyone}))) \
                 FROM messages m JOIN conversations c ON c.id = m.conversation_id \
                 WHERE m.conversation_id = ?1 AND m.content_id = ?2",
                group = conversation_kind::GROUP,
                everyone = crate::mentions::kind::EVERYONE,
            ),
            params![conversation_id, content_id, quiet],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or((None, true));
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT token FROM wake_tokens WHERE conversation_id = ?1 AND NOT (?6 AND account_id = ?4) \
         AND (?5 OR account_id IN ({THREAD_FOLLOWERS}) OR account_id IN ({MENTIONED}) OR account_id IS ({ANSWERED})) \
         GROUP BY token ORDER BY account_id = ?4, account_id NOT IN ({MENTIONED}), account_id IS NOT ({ANSWERED}), \
         account_id"
    ))?;
    let params = params![conversation_id, thread, content_id, me, for_everyone, quiet];
    let rows = stmt.query_map(params, |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether a chat makes no sound now, whatever comes in: it's muted, or it
/// was deleted and is only still leaving.
pub fn silent_now(conn: &Connection, conversation_id: &[u8], now: i64) -> Result<bool> {
    let prefs = conversation_prefs(conn, conversation_id)?;
    Ok(prefs.hidden || prefs.muted_until.is_some_and(|until| until > now))
}

/// An incoming message to notify about.
#[derive(Debug, Clone)]
pub struct NotificationRow {
    pub content_id: Vec<u8>,
    pub conversation_id: Vec<u8>,
    pub conversation_kind: i64,
    pub title: String,
    pub peer_username: Option<String>,
    pub sender_username: String,
    pub text: String,
    pub sent_at: i64,
    /// Replies that show only in a thread we have: the thread's first message.
    pub thread_root: Option<Vec<u8>>,
    /// The chat is locked: the notification shouldn't say what's in it.
    pub locked: bool,
}

/// Incoming messages not handed out for a notification yet, oldest first,
/// at most `limit`. `wanted` says whether a chat notifies for a message, by
/// whether it's for us. Everything looked at is marked done, including
/// messages that need none (ours, system notes, deleted, already read, or not
/// wanted).
pub fn take_notifications(
    conn: &Connection,
    limit: u32,
    mut wanted: impl FnMut(&[u8], bool) -> Result<bool>,
) -> Result<Vec<NotificationRow>> {
    let mut out = Vec::new();
    let mut select = conn.prepare_cached(&format!(
        "SELECT m.local_id, m.content_id, m.conversation_id, c.kind, c.title, c.peer_username, m.sender_username, \
         m.text, m.sent_at, (m.unread = 1 AND m.system = 0 AND c.active = 1), \
         CASE WHEN {ONLY_IN_THREAD} THEN m.thread_root END, COALESCE(p.locked, 0), \
         EXISTS (SELECT 1 FROM for_us f WHERE f.conversation_id = c.id AND f.content_id = m.content_id) \
         FROM messages m JOIN conversations c ON c.id = m.conversation_id \
         LEFT JOIN conversation_prefs p ON p.conversation_id = c.id \
         WHERE m.notified = 0 ORDER BY m.local_id LIMIT 200"
    ))?;
    let mut done = conn.prepare_cached("UPDATE messages SET notified = 1 WHERE local_id = ?1")?;
    while (out.len() as u32) < limit {
        let rows = select
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    NotificationRow {
                        content_id: r.get(1)?,
                        conversation_id: r.get(2)?,
                        conversation_kind: r.get(3)?,
                        title: r.get(4)?,
                        peer_username: r.get(5)?,
                        sender_username: r.get(6)?,
                        text: r.get(7)?,
                        sent_at: r.get(8)?,
                        thread_root: r.get(10)?,
                        locked: r.get(11)?,
                    },
                    (r.get::<_, bool>(9)?, r.get::<_, bool>(12)?),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if rows.is_empty() {
            break;
        }
        for (local_id, row, (is_new, for_us)) in rows {
            if (out.len() as u32) >= limit {
                break;
            }
            done.execute(params![local_id])?;
            if is_new && wanted(&row.conversation_id, for_us)? {
                out.push(row);
            }
        }
    }
    Ok(out)
}

/// Which of these messages are unread still.
pub fn still_unread(conn: &Connection, content_ids: &std::collections::HashSet<Vec<u8>>) -> Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare_cached("SELECT content_id FROM messages WHERE unread = 1")?;
    let ids = stmt.query_map([], |r| r.get::<_, Vec<u8>>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ids.into_iter().filter(|id| content_ids.contains(id)).collect())
}

/// Someone's position as last received.
#[derive(Debug, Clone, PartialEq)]
pub struct LocationRow {
    pub conversation_id: Vec<u8>,
    pub sender_account: Vec<u8>,
    pub sender_username: String,
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_m: f64,
    pub speed_mps: Option<f64>,
    pub course_deg: Option<f64>,
    pub battery_percent: Option<u8>,
    pub measured_at: i64,
    pub received_at: i64,
    pub until_ms: Option<i64>,
}

/// Records a position unless a newer one from the same person is already
/// known (updates can arrive out of order). Returns whether it was stored.
pub fn upsert_location(conn: &Connection, l: &LocationRow) -> Result<bool> {
    let changed = conn.execute(
        "INSERT INTO locations (conversation_id, sender_account, sender_username, latitude, longitude, accuracy_m, \
         speed_mps, course_deg, battery_percent, measured_at, received_at, until_ms) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
         ON CONFLICT (conversation_id, sender_account) DO UPDATE SET \
           sender_username = excluded.sender_username, latitude = excluded.latitude, \
           longitude = excluded.longitude, accuracy_m = excluded.accuracy_m, speed_mps = excluded.speed_mps, \
           course_deg = excluded.course_deg, battery_percent = excluded.battery_percent, \
           measured_at = excluded.measured_at, received_at = excluded.received_at, until_ms = excluded.until_ms \
         WHERE excluded.measured_at >= locations.measured_at",
        params![
            l.conversation_id,
            l.sender_account,
            l.sender_username,
            l.latitude,
            l.longitude,
            l.accuracy_m,
            l.speed_mps,
            l.course_deg,
            l.battery_percent,
            l.measured_at,
            l.received_at,
            l.until_ms,
        ],
    )?;
    Ok(changed > 0)
}

pub fn delete_location(conn: &Connection, conversation_id: &[u8], sender_account: &[u8]) -> Result<bool> {
    Ok(conn.execute(
        "DELETE FROM locations WHERE conversation_id = ?1 AND sender_account = ?2",
        params![conversation_id, sender_account],
    )? > 0)
}

/// The accounts whose location we have in a conversation.
pub fn who_shares_locations(conn: &Connection, conversation_id: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare_cached("SELECT sender_account FROM locations WHERE conversation_id = ?1")?;
    let rows = stmt.query_map(params![conversation_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Forgets the location of someone who left a conversation.
pub fn delete_member_location(conn: &Connection, conversation_id: &[u8], username: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM locations WHERE conversation_id = ?1 AND sender_username = ?2",
        params![conversation_id, username],
    )?;
    Ok(())
}

/// Forgets every location in a conversation (we left it, or it ended).
pub fn delete_conversation_locations(conn: &Connection, conversation_id: &[u8]) -> Result<()> {
    conn.execute("DELETE FROM locations WHERE conversation_id = ?1", params![conversation_id])?;
    conn.execute("DELETE FROM location_shares WHERE conversation_id = ?1", params![conversation_id])?;
    Ok(())
}

/// Locations shared with us that haven't expired, in active conversations,
/// with each conversation's title and kind.
pub fn shared_locations(conn: &Connection, now: i64) -> Result<Vec<(LocationRow, String, i64)>> {
    conn.execute("DELETE FROM locations WHERE until_ms IS NOT NULL AND until_ms <= ?1", params![now])?;
    let mut stmt = conn.prepare(
        "SELECT l.conversation_id, l.sender_account, l.sender_username, l.latitude, l.longitude, l.accuracy_m, \
           l.speed_mps, l.course_deg, l.battery_percent, l.measured_at, l.received_at, l.until_ms, c.title, c.kind \
         FROM locations l JOIN conversations c ON c.id = l.conversation_id \
         WHERE c.active = 1 \
         ORDER BY l.sender_username, l.measured_at DESC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                LocationRow {
                    conversation_id: r.get(0)?,
                    sender_account: r.get(1)?,
                    sender_username: r.get(2)?,
                    latitude: r.get(3)?,
                    longitude: r.get(4)?,
                    accuracy_m: r.get(5)?,
                    speed_mps: r.get(6)?,
                    course_deg: r.get(7)?,
                    battery_percent: r.get(8)?,
                    measured_at: r.get(9)?,
                    received_at: r.get(10)?,
                    until_ms: r.get(11)?,
                },
                r.get::<_, String>(12)?,
                r.get::<_, i64>(13)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// One conversation we share our location in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationShareRow {
    pub conversation_id: Vec<u8>,
    pub started_at: i64,
    pub until_ms: Option<i64>,
    pub last_sent_at: Option<i64>,
}

pub fn set_location_share(conn: &Connection, conversation_id: &[u8], until_ms: Option<i64>) -> Result<()> {
    conn.execute(
        "INSERT INTO location_shares (conversation_id, started_at, until_ms) VALUES (?1, ?2, ?3) \
         ON CONFLICT (conversation_id) DO UPDATE SET until_ms = excluded.until_ms",
        params![conversation_id, now_ms(), until_ms],
    )?;
    Ok(())
}

pub fn delete_location_share(conn: &Connection, conversation_id: &[u8]) -> Result<bool> {
    Ok(conn.execute("DELETE FROM location_shares WHERE conversation_id = ?1", params![conversation_id])? > 0)
}

/// Where we share our location now. Expired shares are dropped.
pub fn location_shares(conn: &Connection, now: i64) -> Result<Vec<LocationShareRow>> {
    conn.execute("DELETE FROM location_shares WHERE until_ms IS NOT NULL AND until_ms <= ?1", params![now])?;
    let mut stmt = conn.prepare(
        "SELECT s.conversation_id, s.started_at, s.until_ms, s.last_sent_at FROM location_shares s \
         JOIN conversations c ON c.id = s.conversation_id WHERE c.active = 1 ORDER BY s.started_at",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(LocationShareRow {
                conversation_id: r.get(0)?,
                started_at: r.get(1)?,
                until_ms: r.get(2)?,
                last_sent_at: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn set_location_sent(conn: &Connection, conversation_id: &[u8], at: i64) -> Result<()> {
    conn.execute(
        "UPDATE location_shares SET last_sent_at = ?2 WHERE conversation_id = ?1",
        params![conversation_id, at],
    )?;
    Ok(())
}

// ---- names, colours and safety numbers ----

/// A group's title and colour, as its MLS group context says.
pub fn set_conversation_meta(conn: &Connection, id: &[u8], title: &str, colour: &str) -> Result<()> {
    conn.execute("UPDATE conversations SET title = ?2, colour = ?3 WHERE id = ?1", params![id, title, colour])?;
    Ok(())
}

/// A conversation's colour, and when its safety number last changed (if not since checked).
pub fn conversation_extras(conn: &Connection, id: &[u8]) -> Result<(String, Option<i64>)> {
    Ok(conn
        .prepare_cached("SELECT colour, safety_changed_at FROM conversations WHERE id = ?1")?
        .query_row(params![id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)))
        .optional()?
        .unwrap_or_default())
}

/// The other person's account key as last seen in a 1:1 chat.
pub fn peer_key(conn: &Connection, id: &[u8]) -> Result<Option<Vec<u8>>> {
    Ok(conn
        .query_row("SELECT peer_key FROM conversations WHERE id = ?1", params![id], |r| r.get::<_, Option<Vec<u8>>>(0))
        .optional()?
        .flatten())
}

/// Records the other person's account key; `changed_at` marks the safety
/// number as changed, `None` leaves the mark as it is.
pub fn set_peer_key(conn: &Connection, id: &[u8], key: &[u8], changed_at: Option<i64>) -> Result<()> {
    match changed_at {
        Some(at) => conn.execute(
            "UPDATE conversations SET peer_key = ?2, safety_changed_at = ?3 WHERE id = ?1",
            params![id, key, at],
        )?,
        None => conn.execute("UPDATE conversations SET peer_key = ?2 WHERE id = ?1", params![id, key])?,
    };
    Ok(())
}

/// The safety number was compared: it no longer shows as changed.
pub fn clear_safety_changed(conn: &Connection, id: &[u8]) -> Result<()> {
    conn.execute("UPDATE conversations SET safety_changed_at = NULL WHERE id = ?1", params![id])?;
    Ok(())
}

/// The newest account key seen for this person in another 1:1 chat: a chat
/// that ended and started again still knows their old safety number.
pub fn peer_key_elsewhere(conn: &Connection, peer: &str, except: &[u8]) -> Result<Option<Vec<u8>>> {
    Ok(conn
        .query_row(
            "SELECT peer_key FROM conversations WHERE kind = 1 AND peer_username = ?1 AND id != ?2 \
             AND peer_key IS NOT NULL ORDER BY updated_at DESC LIMIT 1",
            params![peer, except],
            |r| r.get::<_, Vec<u8>>(0),
        )
        .optional()?)
}

/// A message's text, if it can be forwarded: not deleted, not a system
/// line, and not one that vanishes once seen.
pub fn forwardable_text(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT text FROM messages WHERE conversation_id = ?1 AND content_id = ?2 \
             AND deleted = 0 AND system = 0 AND vanish = 0",
            params![conversation_id, content_id],
            |r| r.get::<_, String>(0),
        )
        .optional()?)
}

/// What wrote a message for whoever sent it: the protocol's `Text.Via`, or 0
/// for a connector that didn't say.
pub fn set_via(conn: &Connection, conversation_id: &[u8], content_id: &[u8], what: i32) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO via (conversation_id, content_id, what) VALUES (?1, ?2, ?3)",
        params![conversation_id, content_id, what],
    )?;
    Ok(())
}

/// A message is a forwarded copy.
pub fn mark_forwarded_message(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<()> {
    conn.execute(
        "UPDATE messages SET forwarded = 1 WHERE conversation_id = ?1 AND content_id = ?2",
        params![conversation_id, content_id],
    )?;
    Ok(())
}

pub fn is_forwarded_message(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT forwarded FROM messages WHERE conversation_id = ?1 AND content_id = ?2",
            params![conversation_id, content_id],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0)
        != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN_HEADER: &[u8] = b"SQLite format 3\0";

    fn header(path: &std::path::Path) -> Vec<u8> {
        std::fs::read(path).unwrap()[..16].to_vec()
    }

    #[test]
    fn an_encrypted_database_opens_only_with_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let key = [7u8; DB_KEY_LEN];
        {
            let conn = open_with_key(&path, Some(&key)).unwrap();
            meta_set(&conn, "hello", b"world").unwrap();
        }
        assert_ne!(header(&path), PLAIN_HEADER);
        let conn = open_with_key(&path, Some(&key)).unwrap();
        assert_eq!(meta_get(&conn, "hello").unwrap().as_deref(), Some(&b"world"[..]));
        drop(conn);
        assert!(open_with_key(&path, None).is_err());
        assert!(open_with_key(&path, Some(&[8u8; DB_KEY_LEN])).is_err());
        assert!(open_with_key(&path, Some(&[7u8; 16])).is_err());
    }

    #[test]
    fn a_plain_database_is_encrypted_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let version = {
            let conn = open_with_key(&path, None).unwrap();
            meta_set(&conn, "kept", b"through it").unwrap();
            conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap()
        };
        assert_eq!(header(&path), PLAIN_HEADER);
        let key = [3u8; DB_KEY_LEN];
        let conn = open_with_key(&path, Some(&key)).unwrap();
        assert_eq!(meta_get(&conn, "kept").unwrap().as_deref(), Some(&b"through it"[..]));
        assert_eq!(conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), version);
        drop(conn);
        assert_ne!(header(&path), PLAIN_HEADER);
        assert!(!dir.path().join("db.encrypting").exists());
        // Opening again finds it encrypted already.
        let conn = open_with_key(&path, Some(&key)).unwrap();
        assert_eq!(meta_get(&conn, "kept").unwrap().as_deref(), Some(&b"through it"[..]));
    }

    #[test]
    fn migrations_upgrade_a_first_release_database() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        migrate(&mut conn).unwrap();
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, MIGRATIONS.len() as i64);
        // Running again changes nothing.
        migrate(&mut conn).unwrap();
        assert!(add_read_receipt(&conn, b"c", b"t", b"r", "bob", 1).is_ok());
        assert!(unreceipted_incoming(&conn, b"c", 10).unwrap().is_empty());
    }

    /// An app from before the index is updated: what it had is found too.
    #[test]
    fn an_older_database_gets_an_index() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        for step in &MIGRATIONS[..23] {
            conn.execute_batch(step).unwrap();
        }
        conn.pragma_update(None, "user_version", 23).unwrap();
        let columns = "conversation_id, content_id, sender_account, sender_username, outgoing, system, sent_at, \
                       received_at, text, status, deleted, vanish";
        for (id, text, system, deleted, vanish) in
            [(1, "A zebra", 0, 0, 0), (2, "zebra joined", 1, 0, 0), (3, "", 0, 1, 0), (4, "zebra", 0, 0, 1)]
        {
            conn.execute(
                &format!(
                    "INSERT INTO messages ({columns}) VALUES (x'01', ?1, x'02', 'bob', 0, ?3, 0, 0, ?2, 0, ?4, ?5)"
                ),
                params![vec![id as u8; 16], text, system, deleted, vanish],
            )
            .unwrap();
        }
        migrate(&mut conn).unwrap();
        assert_eq!(crate::search::index_batch(&conn).unwrap(), 1);
        let sql =
            "SELECT group_concat(hex(m.content_id)) FROM message_words w JOIN messages m ON m.local_id = w.rowid \
                   WHERE w.message_words MATCH 'zebra'";
        assert_eq!(conn.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap(), "01".repeat(16));
    }

    /// Another of our devices may have read less than this one has, or more.
    #[test]
    fn what_another_device_read_is_read_and_no_more() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        migrate(&mut conn).unwrap();
        conn.execute_batch(
            "INSERT INTO conversations (id, kind, title, mailbox, epoch, created_at, updated_at) \
             VALUES (x'01', 2, '', x'', 3, 0, 0)",
        )
        .unwrap();
        let chat: &[u8] = &[1];
        let next_id = std::cell::Cell::new(0u64);
        // What comes in is unread; a note made here goes after it.
        let arrives = |place: Option<Place>, thread: Option<&[u8]>| {
            if let Some((epoch, seq)) = place {
                let mut row = conversation(&conn, chat).unwrap().unwrap();
                (row.epoch, row.cursor) = (epoch, seq);
                update_position(&conn, &row).unwrap();
            }
            let content_id = next_id.replace(next_id.get() + 1).to_be_bytes();
            let message = NewMessage {
                conversation_id: chat,
                content_id: &content_id,
                sender_account: b"bob",
                sender_username: "bob",
                outgoing: false,
                system: place.is_none(),
                sent_at: 0,
                text: "",
                reply_to: thread,
                thread_root: thread,
                status: message_status::RECEIVED,
                position: Some(place.unwrap_or_else(|| latest_position(&conn, chat).unwrap())),
            };
            assert!(insert_message(&conn, &message).unwrap());
            touch_conversation(&conn, chat, 1).unwrap();
            content_id
        };
        let unread = || conversation(&conn, chat).unwrap().unwrap().unread;
        let read_elsewhere = |thread: &[u8], place: Place| {
            read_ahead(&conn, chat, thread, place).unwrap();
            catch_up_read(&conn).unwrap();
        };
        let waiting = || conn.query_row("SELECT COUNT(*) FROM read_ahead", [], |r| r.get::<_, i64>(0)).unwrap();

        let root = arrives(Some((3, 1)), None);
        arrives(Some((3, 2)), None);
        arrives(Some((3, 3)), None);
        read_elsewhere(&[], (3, 2));
        assert_eq!((unread(), waiting()), (1, 0));
        // Ahead of what's here, so what comes next is read until it's there.
        read_elsewhere(&[], (4, 2));
        assert_eq!((unread(), waiting()), (0, 1));
        arrives(Some((4, 1)), None);
        arrives(Some((4, 2)), None);
        catch_up_read(&conn).unwrap();
        assert_eq!((unread(), waiting()), (0, 0));
        // A missed call has no message of its own. It came after what was read.
        let row = ConversationRow { cursor: 4, ..conversation(&conn, chat).unwrap().unwrap() };
        update_position(&conn, &row).unwrap();
        arrives(None, None);
        read_elsewhere(&[], (4, 3));
        assert_eq!(unread(), 1);
        read_elsewhere(&[], (4, 4));
        assert_eq!(unread(), 0);
        // A thread is read on its own.
        arrives(Some((4, 5)), Some(&root));
        arrives(Some((4, 6)), None);
        arrives(Some((4, 7)), Some(&root));
        read_elsewhere(&root, (4, 6));
        assert_eq!((unread(), waiting()), (2, 0));
        assert!(mark_thread_read(&conn, chat, &root, None).unwrap());
        assert!(!mark_thread_read(&conn, chat, &root, None).unwrap());
        assert_eq!(unread(), 1);
        // A chat that ended waits for nothing.
        read_ahead(&conn, chat, &[], (9, 9)).unwrap();
        set_conversation_active(&conn, chat, false).unwrap();
        catch_up_read(&conn).unwrap();
        assert_eq!((unread(), waiting()), (0, 0));
    }

    /// A database from before mentions: which older messages were for us,
    /// and which of the unread ones are.
    #[test]
    fn older_messages_are_sorted_out_when_mentions_come_in() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        migrate_to(&mut conn, 16).unwrap();
        let chat = |id: &str, kind: i64, unread: i64| {
            conn.execute(
                "INSERT INTO conversations (id, kind, title, mailbox, epoch, unread, created_at, updated_at) \
                 VALUES (?1, ?2, '', x'', 1, ?3, 0, 0)",
                params![id.as_bytes(), kind, unread],
            )
            .unwrap();
        };
        // Two unread in the group: the reply to us, and the last one. The
        // reply in a thread we aren't in didn't count.
        chat("group", conversation_kind::GROUP, 2);
        chat("pair", conversation_kind::DIRECT, 1);
        chat("empty", conversation_kind::GROUP, 0);
        let say = |chat: &str, id: &str, ours: bool, reply_to: Option<&str>, thread: Option<&str>| {
            conn.execute(
                "INSERT INTO messages (conversation_id, content_id, sender_account, sender_username, outgoing, system, \
                 sent_at, received_at, text, reply_to, status, thread_root) \
                 VALUES (?1, ?2, x'', '', ?3, 0, 0, 0, '', ?4, 0, ?5)",
                params![
                    chat.as_bytes(),
                    id.as_bytes(),
                    ours,
                    reply_to.map(str::as_bytes),
                    thread.map(str::as_bytes)
                ],
            )
            .unwrap();
        };
        say("group", "ours", true, None, None);
        say("group", "theirs", false, None, None);
        say("group", "in our thread", false, Some("ours"), Some("ours"));
        say("group", "further in it", false, Some("in our thread"), Some("ours"));
        say("group", "answers us", false, Some("ours"), None);
        say("group", "in another thread", false, Some("theirs"), Some("theirs"));
        say("group", "last", false, None, None);
        say("pair", "read", false, None, None);
        say("pair", "ours too", true, None, None);
        say("pair", "answers us there", false, Some("ours too"), None);
        migrate(&mut conn).unwrap();

        let mut stmt = conn
            .prepare("SELECT CAST(f.content_id AS TEXT), why FROM for_us f JOIN messages m USING (content_id) ORDER BY m.local_id")
            .unwrap();
        let for_us: Vec<(String, i64)> =
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(for_us, [("in our thread".into(), 4), ("further in it".into(), 5), ("answers us".into(), 4)]);
        let unread: String = conn
            .query_row(
                "SELECT GROUP_CONCAT(CAST(content_id AS TEXT), ', ' ORDER BY local_id) FROM messages WHERE unread = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(unread, "answers us, last, answers us there");
        assert_eq!(crate::mentions::unread_for_us(&conn, b"group").unwrap(), 1);
    }
}
