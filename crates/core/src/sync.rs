//! Keeping one person's devices in step (docs/LINKED-DEVICES.md).
//!
//! - **The device group:** a private MLS group of the account's own devices,
//!   never listed as a chat. What each device does with its chats (pin,
//!   archive, mute, lock, mark unread), who it blocks, and which chats it
//!   read go there as [`DeviceSync`] messages, and the others do the same.
//!   Newer settings go there too (see settings.rs).
//! - **History:** the device that approves a link uploads an encrypted
//!   archive of its chats; the new device imports it, so its chat list and
//!   messages are there before the chats themselves bring it in. Files come
//!   across as keys and server ids, and are fetched when opened.

use std::collections::BTreeSet;

use messenger_protocol::{
    api::NewBlobRequest,
    b64, normalize_username, padding,
    v1::{content::Body, group_meta::Kind, ChatPrefs, Content, DeviceSync, GroupMeta, ReadTo},
    BLOB_ID_LEN,
};
use prost::Message;
use rusqlite::{types::Value, Connection};
use serde::{Deserialize, Serialize};

use crate::{
    api::RequestSigner,
    client::{meta_key, queue_content, Client, Ctx},
    disappearing, keys,
    media::{decrypt_to_vec, encrypt_bytes, encrypted_len},
    mls::{self as group_ops},
    profile,
    provider::Provider,
    settings,
    store::{self, attachment_state, conversation_kind, outbox_state, ConversationRow},
    Error, Result,
};

/// How long a device waits for the others to say what it missed, before it
/// goes by what it has.
const ANSWER_WITHIN_MS: i64 = 7 * 24 * 60 * 60 * 1000;

// ---- the device group ----

/// Our devices' group, once there is one, if this device can follow it: the
/// one where our account key vouches for every device. Someone else can make
/// a group that only says it's ours.
pub(crate) fn device_group(ctx: &Ctx<'_>) -> Result<Option<ConversationRow>> {
    for conv in store::conversations(ctx.conn)? {
        if conv.kind == conversation_kind::DEVICES && conv.active && !store::fell_behind(ctx.conn, &conv.id)? {
            let group = group_ops::load_group(ctx.provider, &conv.id)?;
            if group_ops::members(&group).iter().all(|m| ctx.is_our_device(&m.identity, &m.signature_key)) {
                return Ok(Some(conv));
            }
        }
    }
    Ok(None)
}

/// All our chats, our devices' own group before the others: what's told
/// there goes by who's in it.
pub(crate) fn own_group_first(ctx: &Ctx<'_>) -> Result<Vec<ConversationRow>> {
    let mut chats = store::conversations(ctx.conn)?;
    chats.sort_by_key(|c| c.kind != conversation_kind::DEVICES);
    Ok(chats)
}

/// Whether we have other devices, as far as this one knows: it may have
/// fallen behind in their group.
pub(crate) fn has_other_devices(conn: &Connection, provider: &Provider<'_>) -> Result<bool> {
    for conv in store::conversations(conn)?.into_iter().filter(|c| c.active && c.kind == conversation_kind::DEVICES) {
        if group_ops::members(&group_ops::load_group(provider, &conv.id)?).len() > 1 {
            return Ok(true);
        }
    }
    Ok(false)
}

fn prefs_message(conn: &Connection, conversation_id: &[u8]) -> Result<ChatPrefs> {
    let p = store::conversation_prefs(conn, conversation_id)?;
    Ok(ChatPrefs {
        conversation_id: conversation_id.to_vec(),
        pinned_at: p.pinned_at.unwrap_or(0),
        archived: p.archived,
        muted_until: p.muted_until.unwrap_or(0),
        locked: p.locked,
        marked_unread: p.marked_unread,
    })
}

/// Tells our other devices, if we have any. Queued in the same transaction
/// as the change itself.
pub(crate) fn queue_sync(ctx: &Ctx<'_>, sync: DeviceSync) -> Result<bool> {
    let Some(group) = device_group(ctx)? else {
        return Ok(false);
    };
    let content = Content {
        id: keys::random_bytes::<16>()?.to_vec(),
        sent_at_ms: store::now_ms().max(0) as u64,
        body: Some(Body::DeviceSync(sync)),
    };
    queue_content(ctx, &group, &content, false)?;
    Ok(true)
}

/// A chat's settings changed here.
pub(crate) fn queue_prefs_sync(ctx: &Ctx<'_>, conversation_id: &[u8]) -> Result<bool> {
    if let Some(mut lag) = out_of_step(ctx.conn)? {
        lag.chats.insert(hex::encode(conversation_id));
        lag.save(ctx)?;
    }
    tell_prefs(ctx, &[conversation_id.to_vec()])
}

/// Tells our other devices what we do with these chats.
fn tell_prefs(ctx: &Ctx<'_>, chats: &[Vec<u8>]) -> Result<bool> {
    let prefs = chats.iter().map(|id| prefs_message(ctx.conn, id)).collect::<Result<_>>()?;
    queue_sync(ctx, DeviceSync { prefs, ..Default::default() })
}

/// Someone was blocked or unblocked here.
pub(crate) fn queue_block_sync(ctx: &Ctx<'_>, username: &str) -> Result<bool> {
    if let Some(mut lag) = out_of_step(ctx.conn)? {
        lag.people.insert(username.to_string());
        lag.save(ctx)?;
    }
    tell_blocks(ctx, [username.to_string()])
}

fn tell_blocks(ctx: &Ctx<'_>, people: impl IntoIterator<Item = String>) -> Result<bool> {
    let mut sync = DeviceSync::default();
    for name in people {
        let blocked = store::is_blocked(ctx.conn, &name)?;
        if blocked { &mut sync.blocked } else { &mut sync.unblocked }.push(name);
    }
    queue_sync(ctx, sync)
}

// ---- after a gap ----

/// This device may have missed what the others of ours told it: whom we
/// blocked, and what we do with each chat (settings say when they changed, so
/// those sort themselves out). Until one of them has answered with all it
/// has, this device doesn't give its own lists to anyone.
#[derive(Default, Serialize, Deserialize)]
struct OutOfStep {
    /// When it asked them; 0 if it hasn't yet.
    asked_at_ms: i64,
    /// Changed on this device since, so an answer doesn't undo it: what we do
    /// with these chats (hex), and whether these people are blocked.
    chats: BTreeSet<String>,
    people: BTreeSet<String>,
}

impl OutOfStep {
    fn save(&self, ctx: &Ctx<'_>) -> Result<()> {
        store::meta_set(ctx.conn, meta_key::OUT_OF_STEP, &serde_json::to_vec(self)?)
    }
}

fn out_of_step(conn: &Connection) -> Result<Option<OutOfStep>> {
    let kept = store::meta_get(conn, meta_key::OUT_OF_STEP)?;
    kept.map(|json| serde_json::from_slice(&json).map_err(Error::from)).transpose()
}

/// This device was just linked: the others know better, until they've told it.
pub(crate) fn just_linked(conn: &Connection) -> Result<()> {
    store::meta_set(conn, meta_key::OUT_OF_STEP, &serde_json::to_vec(&OutOfStep::default())?)
}

/// Messages in our devices' group were gone before this device read them, or
/// it can't follow the group any more: it asks for all of it, once it can.
/// Told before it falls behind, while what it couldn't tell is still there.
pub(crate) fn fell_out_of_step(ctx: &Ctx<'_>, group: &[u8]) -> Result<()> {
    let mut lag = OutOfStep { asked_at_ms: 0, ..out_of_step(ctx.conn)?.unwrap_or_default() };
    for state in [outbox_state::QUEUED, outbox_state::READY, outbox_state::CONFLICT] {
        for row in store::outbox_in_state(ctx.conn, state)?.into_iter().filter(|row| row.conversation_id == group) {
            let content = row.plaintext.and_then(|plain| Content::decode(padding::unpad(&plain).ok()?).ok());
            let Some(Body::DeviceSync(sync)) = content.and_then(|c| c.body) else { continue };
            lag.chats.extend(sync.prefs.iter().map(|p| hex::encode(&p.conversation_id)));
            lag.people.extend(sync.blocked.into_iter().chain(sync.unblocked));
        }
    }
    lag.save(ctx)?;
    store::meta_set_bool(ctx.conn, meta_key::SETTINGS_ASKED, false)
}

/// Asks our other devices for all they have. What was changed here while they
/// couldn't hear it goes first, so that it's in their answer.
pub(crate) fn ask(ctx: &Ctx<'_>) -> Result<()> {
    if let Some(mut lag) = out_of_step(ctx.conn)? {
        if !lag.chats.is_empty() {
            let chats: Vec<Vec<u8>> = lag.chats.iter().filter_map(|chat| hex::decode(chat).ok()).collect();
            tell_prefs(ctx, &chats)?;
        }
        if !lag.people.is_empty() {
            tell_blocks(ctx, lag.people.iter().cloned())?;
        }
        settings::tell_everything(ctx)?;
        lag.asked_at_ms = ctx.now;
        lag.save(ctx)?;
    }
    queue_sync(ctx, DeviceSync { wants_settings: true, ..Default::default() }).map(|_| ())
}

/// Nobody answered for a long time: what this device has is as good as any.
pub(crate) fn stop_waiting(ctx: &Ctx<'_>) -> Result<()> {
    if out_of_step(ctx.conn)?.is_some_and(|lag| lag.asked_at_ms != 0 && ctx.now - lag.asked_at_ms > ANSWER_WITHIN_MS) {
        store::meta_delete(ctx.conn, meta_key::OUT_OF_STEP)?;
    }
    Ok(())
}

/// Answers one of our devices that asked for all we have.
fn answer(ctx: &Ctx<'_>, device_key: &[u8]) -> Result<()> {
    if out_of_step(ctx.conn)?.is_none() {
        let mut sync = DeviceSync { answer_to: device_key.to_vec(), ..Default::default() };
        sync.blocked = store::blocked_users(ctx.conn)?;
        for chat in store::conversations(ctx.conn)?.into_iter().filter(|c| c.kind != conversation_kind::DEVICES) {
            sync.prefs.push(prefs_message(ctx.conn, &chat.id)?);
            if let Some((epoch, seq)) = store::read_so_far(ctx.conn, &chat)? {
                sync.read_to.push(ReadTo { conversation_id: chat.id, thread: Vec::new(), epoch, seq });
            }
        }
        queue_sync(ctx, sync)?;
    }
    settings::tell_everything(ctx)
}

/// Applies what another of our devices did, the one with the key `from`. Only
/// our own devices' group carries these.
pub(crate) fn apply_sync(ctx: &Ctx<'_>, conv: &ConversationRow, sync: &DeviceSync, from: &[u8]) -> Result<()> {
    if conv.kind != conversation_kind::DEVICES {
        return Ok(());
    }
    if sync.answer_to.is_empty() {
        apply_lists(ctx, sync, &OutOfStep::default())?;
    } else if sync.answer_to == ctx.signer.public() {
        // The first answer counts. A later one may be from before something
        // that was changed here since.
        if let Some(lag) = out_of_step(ctx.conn)? {
            for name in store::blocked_users(ctx.conn)? {
                if !sync.blocked.contains(&name) && !lag.people.contains(&name) {
                    store::set_blocked(ctx.conn, &name, false)?;
                }
            }
            apply_lists(ctx, sync, &lag)?;
            store::meta_delete(ctx.conn, meta_key::OUT_OF_STEP)?;
        }
    }
    settings::apply(ctx, sync)?;
    for mark in &sync.read_to {
        let id = &mark.conversation_id;
        // An answer says how far a chat was read, not that someone reads it
        // now: one that's marked unread stays so.
        let left_unread = !sync.answer_to.is_empty() && store::conversation_prefs(ctx.conn, id)?.marked_unread;
        if !left_unread && store::conversation(ctx.conn, id)?.is_some() {
            store::read_ahead(ctx.conn, id, &mark.thread, (mark.epoch, mark.seq))?;
        }
    }
    store::catch_up_read(ctx.conn)?;
    // An older app doesn't say how far.
    for id in &sync.read {
        let says = sync.read_to.iter().any(|m| m.thread.is_empty() && &m.conversation_id == id);
        if !says && store::conversation(ctx.conn, id)?.is_some() {
            store::mark_read(ctx.conn, id, None)?;
        }
    }
    if sync.wants_settings {
        answer(ctx, from)?;
    }
    Ok(())
}

/// Takes over what another of our devices does with chats, and whom we
/// blocked there, but for what was changed here since. A chat may be one this
/// device has yet to be let into: a locked one has to be locked from the
/// start.
fn apply_lists(ctx: &Ctx<'_>, sync: &DeviceSync, but: &OutOfStep) -> Result<()> {
    for p in sync.prefs.iter().filter(|p| !but.chats.contains(&hex::encode(&p.conversation_id))) {
        let mut prefs = store::conversation_prefs(ctx.conn, &p.conversation_id)?;
        prefs.pinned_at = (p.pinned_at > 0).then_some(p.pinned_at);
        prefs.archived = p.archived;
        prefs.muted_until = (p.muted_until > 0).then_some(p.muted_until);
        prefs.locked = p.locked;
        prefs.marked_unread = p.marked_unread;
        store::set_conversation_prefs(ctx.conn, &p.conversation_id, &prefs)?;
    }
    for (names, blocked) in [(&sync.blocked, true), (&sync.unblocked, false)] {
        for name in names.iter().filter_map(|n| normalize_username(n).ok()).filter(|n| !but.people.contains(n)) {
            store::set_blocked(ctx.conn, &name, blocked)?;
        }
    }
    Ok(())
}

/// Tells our other devices how far a chat has been read here, or a thread in
/// it: all of what this device has.
pub(crate) fn queue_read_sync(ctx: &Ctx<'_>, id: &[u8], thread: Option<&[u8]>) -> Result<bool> {
    let Some(conv) = store::conversation(ctx.conn, id)? else {
        return Ok(false);
    };
    let read_to = ReadTo {
        conversation_id: id.to_vec(),
        thread: thread.unwrap_or_default().to_vec(),
        epoch: conv.epoch,
        seq: conv.cursor,
    };
    // An older app would take all of the chat as read, not the thread.
    let read = thread.map_or_else(|| vec![id.to_vec()], |_| Vec::new());
    queue_sync(ctx, DeviceSync { read, read_to: vec![read_to], ..Default::default() })
}

impl Client {
    /// Makes our devices' group if we have none yet; the devices we link are
    /// then added to it like to any chat. If this device only can't follow
    /// the one the others are in, they wait until it's let back in.
    pub(crate) fn ensure_device_group(&self) -> Result<()> {
        if self.with_tx(|ctx| Ok(device_group(ctx)?.is_some() || has_other_devices(ctx.conn, ctx.provider)?))? {
            return Ok(());
        }
        self.create_conversation(GroupMeta { kind: Kind::Devices as i32, ..GroupMeta::default() }, None, Vec::new())?;
        Ok(())
    }

    // ---- history ----

    /// Writes this device's chats into an encrypted archive and uploads it.
    /// `lets_go`: the app it's for knows that messages can disappear.
    pub(crate) fn upload_history(&self, lets_go: bool) -> Result<HistoryRef> {
        let tables = archived_tables();
        let tables = if lets_go { tables } else { without_disappearing(tables) };
        let archive = export(&self.lock()?.conn, tables)?;
        self.upload_archive(&archive)
    }

    /// The same for a connector, with only the chats it was given.
    pub(crate) fn upload_history_of(&self, chats: &[Vec<u8>], lets_go: bool) -> Result<HistoryRef> {
        let tables = connector_tables(chats);
        let tables = if lets_go { tables } else { without_disappearing(tables) };
        let archive = export(&self.lock()?.conn, tables)?;
        self.upload_archive(&archive)
    }

    fn upload_archive(&self, archive: &Archive) -> Result<HistoryRef> {
        // Sealed straight from memory: every chat's history is never on the
        // disk in the clear, even if the app stops halfway.
        self.upload_sealed(&serde_json::to_vec(archive)?)
    }

    /// Encrypts `plain` with a key of its own and uploads it.
    pub(crate) fn upload_sealed(&self, plain: &[u8]) -> Result<HistoryRef> {
        let transit = self.transit_dir()?;
        let id = hex::encode(keys::random_bytes::<8>()?);
        let sealed = transit.join(format!("history-{id}.sealed"));
        let result = (|| {
            let size = plain.len() as u64;
            let key = keys::random_bytes::<32>()?.to_vec();
            let digest = encrypt_bytes(&self.crypto, &key, plain, &sealed)?;
            let length = encrypted_len(size);
            let (account, signer) = self.identity()?;
            let sign = |payload: &[u8]| keys::sign(&signer, payload);
            let request_signer =
                RequestSigner { account_id: &account.account_id, device_id: account.device_id(), sign: &sign };
            let blob = self.api.new_blob(&NewBlobRequest { size: length, digest: digest.to_vec() }, &request_signer)?;
            if blob.id.len() != BLOB_ID_LEN {
                return Err(Error::Internal("the server gave a bad file id".into()));
            }
            self.api.put_blob(&blob, &sealed, length)?;
            Ok(HistoryRef { blob_id: blob.id, key, digest: digest.to_vec(), size })
        })();
        let _ = std::fs::remove_file(&sealed);
        result
    }

    /// Fetches the archive another device left us and adds it to what's
    /// here. Running it twice changes nothing.
    pub(crate) fn import_history(&self, history: &HistoryRef) -> Result<()> {
        let archive: Archive = serde_json::from_slice(&self.fetch_sealed(history)?)?;
        self.take_in(&archive, |_| Ok(()))
    }

    /// Adds an archive to what's here, and does `also` with it.
    pub(crate) fn take_in(&self, archive: &Archive, also: impl FnOnce(&Ctx<'_>) -> Result<()>) -> Result<()> {
        self.with_tx(|ctx| {
            import(ctx.conn, archive)?;
            disappearing::taken_over(ctx)?;
            profile::adopt_old(ctx.conn, &self.data_dir)?;
            also(ctx)
        })
    }

    /// Fetches what [`Self::upload_sealed`] uploaded, and opens it into
    /// memory, never onto the disk.
    pub(crate) fn fetch_sealed(&self, history: &HistoryRef) -> Result<Vec<u8>> {
        let transit = self.transit_dir()?;
        let sealed = transit.join(format!("history-{}.sealed", hex::encode(&history.blob_id)));
        let result = (|| {
            self.api.get_blob(&history.blob_id, &sealed, encrypted_len(history.size))?;
            decrypt_to_vec(&self.crypto, &history.key, &sealed, &history.digest, history.size)
        })();
        let _ = std::fs::remove_file(&sealed);
        result
    }
}

/// Where the history archive is, and how to open it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct HistoryRef {
    #[serde(with = "b64")]
    pub blob_id: Vec<u8>,
    #[serde(with = "b64")]
    key: Vec<u8>,
    #[serde(with = "b64")]
    digest: Vec<u8>,
    size: u64,
}

/// One table's rows, column by column.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Rows {
    columns: Vec<String>,
    rows: Vec<Vec<Cell>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", content = "v")]
enum Cell {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(#[serde(with = "b64")] Vec<u8>),
}

impl From<Value> for Cell {
    fn from(v: Value) -> Self {
        match v {
            Value::Null => Cell::Null,
            Value::Integer(i) => Cell::Int(i),
            Value::Real(r) => Cell::Real(r),
            Value::Text(t) => Cell::Text(t),
            Value::Blob(b) => Cell::Blob(b),
        }
    }
}

impl rusqlite::ToSql for Cell {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        use rusqlite::types::{ToSqlOutput, ValueRef};
        Ok(ToSqlOutput::Borrowed(match self {
            Cell::Null => ValueRef::Null,
            Cell::Int(i) => ValueRef::Integer(*i),
            Cell::Real(r) => ValueRef::Real(*r),
            Cell::Text(t) => ValueRef::Text(t.as_bytes()),
            Cell::Blob(b) => ValueRef::Blob(b),
        }))
    }
}

/// The archive: the tables that make up the chats, as they are on the
/// device that wrote it.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Archive {
    version: u32,
    tables: Vec<(String, Rows)>,
}

const ARCHIVE_VERSION: u32 = 1;

/// A table for the archive: its name, its columns, and which rows.
type Table = (&'static str, &'static str, String);

/// Chats, not our devices' own group or a call's.
const IN_CHATS: &str = "conversation_id IN (SELECT id FROM conversations WHERE kind NOT IN (3, 4))";

/// Votes the server has. The others arrive once it does.
const CAST: &str = "seq IS NOT NULL";

/// What goes into a chat backup. It stays on the server for as long as it
/// takes, so messages that disappear aren't in it, whatever the app that opens
/// it knows, nor anything about them. Nor are chats that were deleted, or that
/// go on as another.
pub(crate) fn for_backup(conn: &Connection) -> Result<Archive> {
    let kept = "SELECT id FROM conversations WHERE merged_into IS NULL \
                AND id NOT IN (SELECT conversation_id FROM conversation_prefs WHERE hidden = 1)";
    let vanishing = "SELECT conversation_id, content_id FROM messages WHERE vanish = 1";
    let stays = |(table, columns, filter): Table| {
        let mut filter = format!("({filter})");
        match table {
            "conversations" => filter += &format!(" AND id IN ({kept})"),
            // Leads from chats that are gone to those they go on as.
            "carried_on" => filter += &format!(" AND into_id IN ({kept})"),
            _ if columns.starts_with("conversation_id,") => filter += &format!(" AND conversation_id IN ({kept})"),
            _ => {}
        }
        if let Some(id) = message_of(table) {
            filter += &format!(" AND (conversation_id, {id}) NOT IN ({vanishing})");
        }
        (table, columns, filter)
    };
    export(conn, without_disappearing(archived_tables()).into_iter().map(stays).collect())
}

/// The column that says which message a row is about, if it's about one.
fn message_of(table: &str) -> Option<&'static str> {
    match table {
        "messages" => Some("content_id"),
        _ => store::ABOUT_MESSAGES.into_iter().find(|(about, _)| *about == table).map(|(_, message)| message),
    }
}

/// What goes into the archive: (table, columns, which rows). Messages that
/// vanish once seen stay behind, and so do files that never got uploaded.
///
/// An older app refuses the archive if a table it knows has a column it
/// doesn't, but skips tables it doesn't know. So nothing is ever added to a
/// table here: something new gets a table of its own.
fn archived_tables() -> Vec<Table> {
    let stays = |message: &str| format!("{message} NOT IN (SELECT content_id FROM messages WHERE vanish = 1)");
    vec![
        (
            "conversations",
            "id, kind, title, peer_username, member_count, unread, created_at, updated_at",
            "kind NOT IN (3, 4)".into(),
        ),
        (
            "messages",
            "conversation_id, content_id, sender_account, sender_username, outgoing, system, sent_at, \
             received_at, text, reply_to, edited_at, deleted, status, epoch, seq, recipients, thread_root",
            format!("vanish = 0 AND {IN_CHATS}"),
        ),
        ("reactions", "conversation_id, target, sender_account, sender_username, emoji, updated_at", IN_CHATS.into()),
        ("read_receipts", "conversation_id, target, reader_account, reader_username, read_at", IN_CHATS.into()),
        (
            "attachments",
            "conversation_id, content_id, position, kind, blob_id, key, digest, size, content_type, file_name, \
             width, height, duration_ms, thumbnail, waveform",
            format!("blob_id IS NOT NULL AND digest IS NOT NULL AND {IN_CHATS}"),
        ),
        // From an app before `people`. Nothing's left in it here.
        ("profiles", "account_id, username, avatar, ink, sent_at", "1".into()),
        (
            "conversation_prefs",
            "conversation_id, pinned_at, archived, muted_until, locked, marked_unread",
            format!("hidden = 0 AND {IN_CHATS}"),
        ),
        ("blocked", "username, blocked_at", "1".into()),
        ("vanish_mode", "conversation_id, since", IN_CHATS.into()),
        ("mentions", "conversation_id, content_id, start, length, kind, account_id, username", IN_CHATS.into()),
        ("for_us", "conversation_id, content_id, why", IN_CHATS.into()),
        ("via", "conversation_id, content_id, what", IN_CHATS.into()),
        ("in_chat", "conversation_id, content_id", IN_CHATS.into()),
        ("silent", "conversation_id, content_id", IN_CHATS.into()),
        (
            "carried_on",
            "conversation_id, into_id",
            "into_id IN (SELECT id FROM conversations WHERE kind NOT IN (3, 4))".into(),
        ),
        ("polls", "conversation_id, content_id, poll", format!("{IN_CHATS} AND {}", stays("content_id"))),
        ("votes", VOTE, format!("{IN_CHATS} AND {CAST} AND {}", stays("target"))),
        (
            "link_previews",
            "conversation_id, content_id, url, title, description, width, height, picture",
            // As with the messages they're of.
            format!(
                "{IN_CHATS} AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.vanish = 1 \
                 AND m.conversation_id = link_previews.conversation_id AND m.content_id = link_previews.content_id)"
            ),
        ),
        ("settings", "kind, item, value, changed_at", "1".into()),
        ("people", "space, username, account_id, account_key, profile, sent_at", "1".into()),
        // They go there when they'd go here.
        ("disappearing", GOING, IN_CHATS.into()),
        // What each device knows of its own list stays here: the new one may
        // miss some in between.
        (
            "expense_events",
            "conversation_id, content_id, kind, account_id, username, body, absent, sent_at, epoch, seq",
            format!("{IN_CHATS} AND {CAST}"),
        ),
        ("pay_to", "conversation_id, username, upi, epoch", IN_CHATS.into()),
        (
            "went_to",
            "conversation_id, content_id, account_id, username, delivered_at",
            format!("{IN_CHATS} AND {}", stays("content_id")),
        ),
        ("call_notes", "conversation_id, content_id, call_id", IN_CHATS.into()),
        (
            "past_calls",
            "id, is_group, video, started_by, ours, started_at, answered_at, ended_at, end_reason",
            "ended_at IS NOT NULL".into(),
        ),
        (
            "past_call_people",
            "call_id, username, joined_at",
            "call_id IN (SELECT id FROM past_calls WHERE ended_at IS NOT NULL)".into(),
        ),
    ]
}

/// An app that doesn't know messages can disappear would skip the table that
/// says when, and keep them for good. So it doesn't get them, nor anything
/// that's about them.
fn without_disappearing(tables: Vec<Table>) -> Vec<Table> {
    let stays = |(table, columns, filter): Table| match message_of(table) {
        Some(id) => {
            let going = "SELECT conversation_id, content_id FROM disappearing";
            (table, columns, format!("({filter}) AND (conversation_id, {id}) NOT IN ({going})"))
        }
        None => (table, columns, filter),
    };
    tables.into_iter().map(stays).collect()
}

const GOING: &str = "conversation_id, content_id, state, after_ms, at_ms";
const VOTE: &str = "conversation_id, content_id, target, account_id, username, choices, closes, epoch, seq";

/// Most earlier messages of a chat a connector gets.
const CONNECTOR_HISTORY: u32 = 2000;

/// What a connector gets of the chats chosen for it: what was said, and
/// nothing of what we do with them. This is a list of what goes in, so what's
/// added to [`archived_tables`] later stays out until it's put here too.
///
/// Files are named, without what it takes to fetch or open them, and our
/// keywords (kind 2 in `mentions`) are left out.
fn connector_tables(chats: &[Vec<u8>]) -> Vec<Table> {
    let ids: Vec<String> = chats.iter().map(|id| format!("x'{}'", hex::encode(id))).collect();
    let these = format!("IN ({})", ids.join(", "));
    let latest = format!(
        "SELECT content_id FROM (SELECT content_id, ROW_NUMBER() OVER (PARTITION BY conversation_id \
         ORDER BY epoch DESC, seq DESC, local_id DESC) AS nth FROM messages \
         WHERE conversation_id {these} AND vanish = 0 AND system = 0 AND seq IS NOT NULL) WHERE nth <= {CONNECTOR_HISTORY}"
    );
    let of = |message: &str| format!("conversation_id {these} AND {message} IN ({latest})");
    vec![
        (
            "conversations",
            "id, kind, title, peer_username, member_count, created_at, updated_at",
            format!("id {these} AND kind IN (1, 2)"),
        ),
        (
            "messages",
            "conversation_id, content_id, sender_account, sender_username, outgoing, system, sent_at, \
             received_at, text, reply_to, edited_at, deleted, status, epoch, seq, thread_root",
            of("content_id"),
        ),
        ("reactions", "conversation_id, target, sender_account, sender_username, emoji, updated_at", of("target")),
        (
            "attachments",
            "conversation_id, content_id, position, kind, x'' AS key, size, content_type, file_name, width, height, \
             duration_ms",
            of("content_id"),
        ),
        (
            "mentions",
            "conversation_id, content_id, start, length, kind, account_id, username",
            format!("kind != 2 AND {}", of("content_id")),
        ),
        ("via", "conversation_id, content_id, what", of("content_id")),
        ("in_chat", "conversation_id, content_id", of("content_id")),
        ("polls", "conversation_id, content_id, poll", of("content_id")),
        ("votes", VOTE, format!("{CAST} AND {}", of("target"))),
        ("disappearing", GOING, of("content_id")),
    ]
}

fn export(conn: &Connection, wanted: Vec<Table>) -> Result<Archive> {
    let mut tables = Vec::new();
    for (table, columns, filter) in wanted {
        // Whoever takes the messages in numbers them as they come. That decides
        // between the lines of one change, and which ones are the latest.
        let order =
            if table == "messages" { "ORDER BY conversation_id, seq IS NULL, epoch, seq, local_id" } else { "" };
        let mut stmt = conn.prepare(&format!("SELECT {columns} FROM {table} WHERE {filter} {order}"))?;
        let names: Vec<String> = stmt.column_names().into_iter().map(str::to_string).collect();
        let count = names.len();
        let rows = stmt
            .query_map([], |row| (0..count).map(|i| row.get::<_, Value>(i).map(Cell::from)).collect())?
            .collect::<rusqlite::Result<Vec<Vec<Cell>>>>()?;
        tables.push((table.to_string(), Rows { columns: names, rows }));
    }
    Ok(Archive { version: ARCHIVE_VERSION, tables })
}

/// Columns each table may be given, and the values filled in for the rest:
/// a chat from the archive is listed but not yet joined (no mailbox, epoch
/// 0, ended) until its group brings this device in; messages from it are
/// read and need no notification or receipt; files are fetched on demand.
fn import_extras(table: &str) -> Option<(&'static str, &'static str)> {
    match table {
        "conversations" => Some(("mailbox, epoch, active, cursor", "x'', 0, 0, 0")),
        "messages" => Some(("receipt_sent, notified", "1, 1")),
        "attachments" => Some(("state", "2")),
        "reactions" | "read_receipts" | "profiles" | "conversation_prefs" | "blocked" | "vanish_mode" | "mentions"
        | "for_us" | "via" | "in_chat" | "silent" | "carried_on" | "polls" | "votes" | "link_previews" | "settings"
        | "people" | "disappearing" | "expense_events" | "pay_to" | "went_to" | "call_notes" | "past_calls"
        | "past_call_people" => Some(("", "")),
        _ => None,
    }
}

fn import(conn: &Connection, archive: &Archive) -> Result<()> {
    if archive.version != ARCHIVE_VERSION {
        return Err(Error::InvalidInput("this history comes from a newer app; update the app".into()));
    }
    debug_assert_eq!(attachment_state::REMOTE, 2);
    for (table, rows) in &archive.tables {
        let Some((extra_columns, extra_values)) = import_extras(table) else {
            continue;
        };
        let allowed: Vec<&str> = archived_tables()
            .into_iter()
            .find(|(t, _, _)| t == table)
            .map(|(_, columns, _)| columns.split(',').map(str::trim).collect())
            .unwrap_or_default();
        if rows.columns.iter().any(|c| !allowed.contains(&c.as_str())) {
            return Err(Error::InvalidInput("the history has columns this app doesn't know".into()));
        }
        let placeholders = (1..=rows.columns.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
        let (columns, values) = if extra_columns.is_empty() {
            (rows.columns.join(", "), placeholders)
        } else {
            (format!("{}, {extra_columns}", rows.columns.join(", ")), format!("{placeholders}, {extra_values}"))
        };
        let mut stmt = conn.prepare(&format!("INSERT OR IGNORE INTO {table} ({columns}) VALUES ({values})"))?;
        for row in &rows.rows {
            if row.len() != rows.columns.len() {
                return Err(Error::InvalidInput("the history is damaged".into()));
            }
            stmt.execute(rusqlite::params_from_iter(row.iter()))?;
        }
    }
    store::find_unread(conn)
}
