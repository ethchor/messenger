//! Calls (docs/CALLS.md): who's in them, and the keys for their media.
//!
//! A call is a short-lived MLS group of the devices in it, stored like any
//! group (`conversation_kind::CALL`) but never shown as a chat. People start,
//! answer, join and end it with messages in their chat; inside its own group
//! the devices say what the media server calls them. Each epoch gives every
//! device in the call a media key of its own, so a key changes whenever
//! someone joins or leaves, and at least every [`REKEY_AFTER`].
//!
//! This module decides everything from messages and the clock, inside the
//! transactions `engine` runs. What needs the media server is done between
//! them, by [`Client::tend_calls`], on every sync.
//!
//! When something is for any one of the people in a call to do (bringing
//! someone in, say), the device with the lowest leaf does it, and each of the
//! others only if it's still not done [`TURN`] later. The server lets one
//! commit through anyway.

use hkdf::Hkdf;
use messenger_protocol::{
    api::CallJoined,
    padding,
    v1::{
        call_end::Reason, content::Body, group_meta::Kind, Abilities, CallAnswer, CallDevice, CallEnd, CallJoin,
        CallMoved, CallOffer, CallWelcome, Content, GroupMeta, MemberIdentity,
    },
    CALL_ROOM_ID_LEN, CALL_TICKET_LEN, CONTENT_ID_LEN, MAX_CALL_DEVICES, MAX_CLOCK_SKEW_MS,
};
use openmls::prelude::{MlsGroup, Proposal};
use openmls_traits::OpenMlsProvider;
use prost::Message;
use rusqlite::{params, Connection, OptionalExtension, Row};
use sha2::{Digest, Sha256};
use tls_codec::Serialize as _;

use crate::{
    api::RequestSigner,
    client::{
        active_conversation, leaving, meta_key, parse_id, queue_content, queue_leave, twice, Client, Ctx, Invitee, Op,
    },
    engine::{savepoint, system_note},
    error::mls,
    info, keys,
    mls::{self as group_ops, MemberInfo},
    outgoing::What,
    provider::Provider,
    store::{self, conversation_kind, latest_only, outbox_state, ConversationRow, OutboxRow},
    views::ChatCheck,
    Error, Result,
};

/// How long a call rings.
const RING_FOR: i64 = 45_000;
/// How much longer the devices rung wait for word that it's over.
const RING_GRACE: i64 = 5_000;
/// Two calls started in one chat within this long of each other crossed:
/// neither caller knew of the other's.
const CROSSED_WITHIN: i64 = RING_FOR;
/// A call this old when it arrives is long over, whatever the clocks say.
const STALE_AFTER: i64 = MAX_CLOCK_SKEW_MS as i64;
/// How long each device gives the one before it to do what either could.
const TURN: i64 = 3_000;
/// A device out of the room this long has left the call.
const GONE_AFTER: i64 = 30_000;
/// A device in the call's group that never said it's in the room goes too.
const SILENT_AFTER: i64 = 60_000;
/// Keys change at least this often, which bounds what the media server could
/// play back.
const REKEY_AFTER: i64 = 10 * 60_000;
/// Asking to join is repeated after this long without an answer.
const ASK_AGAIN_AFTER: i64 = 15_000;
/// A device brought in this recently isn't brought in again.
const JUST_JOINED: i64 = 20_000;
/// How long to leave the media server alone after it didn't answer.
const RETRY_AFTER: i64 = 3_000;
/// How often to check that a call we aren't in is still going: whoever was
/// in it may not have been able to say it ended.
const STATUS_EVERY: i64 = 60_000;
/// How long a finished call is remembered, so late messages find it over.
const REMEMBER_FOR: i64 = 7 * 24 * 3600 * 1000;
/// LiveKit's ring of keys; every device uses the same size.
const KEY_RING: u64 = 16;
/// Longest name a device may say it has in the room.
const MAX_IDENTITY: usize = 128;

// ---- what the apps see ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallState {
    /// We're calling; it's ringing at the other end.
    Calling,
    /// Someone's calling us: ring, unless `silent`.
    Ringing,
    /// We asked to join a group's call.
    Joining,
    /// We're in the call.
    Active,
    /// Another of our devices is in it, or is calling.
    Elsewhere,
    /// A group's call that we could join.
    Open,
    Ended,
}

impl CallState {
    const ALL: [(Self, i64); 7] = [
        (Self::Calling, 1),
        (Self::Ringing, 2),
        (Self::Joining, 3),
        (Self::Active, 4),
        (Self::Elsewhere, 5),
        (Self::Open, 6),
        (Self::Ended, 7),
    ];

    fn code(self) -> i64 {
        Self::ALL.iter().find(|(state, _)| *state == self).map_or(7, |(_, code)| *code)
    }

    fn from_code(code: i64) -> Self {
        Self::ALL.iter().find(|(_, c)| *c == code).map_or(Self::Ended, |(state, _)| *state)
    }

    /// This device is taken up with it: another call finds us busy.
    fn busy(self) -> bool {
        matches!(self, Self::Calling | Self::Ringing | Self::Joining | Self::Active)
    }
}

/// Why a call ended, as this person saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    HungUp,
    Declined,
    /// They were on another call.
    Busy,
    /// Nobody answered our call.
    NoAnswer,
    /// We didn't answer theirs.
    Missed,
    /// Another call in the same chat goes on instead.
    Replaced,
    /// The call broke off: the chat ended, or the call server went away.
    Failed,
}

impl EndReason {
    const ALL: [(Self, i64); 7] = [
        (Self::HungUp, 1),
        (Self::Declined, 2),
        (Self::Busy, 3),
        (Self::NoAnswer, 4),
        (Self::Missed, 5),
        (Self::Replaced, 6),
        (Self::Failed, 7),
    ];

    pub(crate) fn code(self) -> i64 {
        Self::ALL.iter().find(|(reason, _)| *reason == self).map_or(7, |(_, code)| *code)
    }

    pub(crate) fn from_code(code: i64) -> Self {
        Self::ALL.iter().find(|(_, c)| *c == code).map_or(Self::Failed, |(reason, _)| *reason)
    }
}

#[derive(Debug, Clone)]
pub struct CallView {
    pub id: String,
    pub conversation_id: String,
    pub is_group: bool,
    /// It began with video, or someone's camera has been on since.
    pub video: bool,
    pub state: CallState,
    /// In a muted chat: show it, but don't ring.
    pub silent: bool,
    /// Who started it.
    pub started_by: String,
    /// One of our devices started it.
    pub outgoing: bool,
    pub started_at_ms: i64,
    pub answered_at_ms: Option<i64>,
    pub end_reason: Option<EndReason>,
    /// What to connect with, once the media server has let us in.
    pub media: Option<CallMedia>,
}

/// What a call's media session needs. When `room` changes, connect to the new
/// one; when `key_index` does, install everyone's new keys at that index, and
/// switch our own sending to it a second later.
#[derive(Clone)]
pub struct CallMedia {
    /// Hex id of the room.
    pub room: String,
    pub url: String,
    /// Lets this device into the room. Works for 10 minutes; LiveKit renews
    /// it while we're connected.
    pub token: String,
    pub key_index: u32,
    /// Our own name in the room, and the key we send with.
    pub me: CallPerson,
    /// Everyone else's devices. Show nobody the room has that isn't here.
    pub others: Vec<CallPerson>,
}

impl std::fmt::Debug for CallMedia {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallMedia")
            .field("room", &self.room)
            .field("key_index", &self.key_index)
            .field("me", &self.me)
            .field("others", &self.others)
            .finish_non_exhaustive()
    }
}

/// One device in a call.
#[derive(Clone, PartialEq, Eq)]
pub struct CallPerson {
    /// Its name on the media server.
    pub identity: String,
    pub username: String,
    /// The 32-byte key its media is encrypted with. Empty for someone we
    /// blocked: don't subscribe to them.
    pub key: Vec<u8>,
    pub blocked: bool,
    /// Its microphone is off, and its camera on: by its own word, which the
    /// media server can't change.
    pub muted: bool,
    pub camera: bool,
}

impl std::fmt::Debug for CallPerson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallPerson").field("identity", &self.identity).field("username", &self.username).finish()
    }
}

// ---- storage ----

#[derive(Debug, Clone)]
struct CallRow {
    id: Vec<u8>,
    conversation_id: Vec<u8>,
    is_group: bool,
    video: bool,
    started_by: String,
    ours: bool,
    state: CallState,
    silent: bool,
    answered: bool,
    end_reason: Option<EndReason>,
    room: Vec<u8>,
    ticket: Vec<u8>,
    url: Option<String>,
    token: Option<String>,
    identity: Option<String>,
    /// By the clock of whoever started it.
    created_at: i64,
    since: i64,
    answered_at: Option<i64>,
    epoch_at: i64,
    asked_at: Option<i64>,
    room_lost_at: Option<i64>,
    retry_at: i64,
    /// This device's microphone is off, and its camera on.
    muted: bool,
    camera: bool,
}

impl CallRow {
    /// It has a room, so others may know of it. One that was only begun (see
    /// [`Client::begin_call`]) is still ours alone.
    fn placed(&self) -> bool {
        !self.room.is_empty()
    }

    /// What's kept of it once it's over.
    fn kept(&self) -> info::Kept<'_> {
        info::Kept {
            id: &self.id,
            is_group: self.is_group,
            video: self.video,
            started_by: &self.started_by,
            ours: self.ours,
            started_at: self.created_at,
            answered_at: self.answered_at,
            ended_at: (self.state == CallState::Ended).then_some(self.since),
            end_reason: self.end_reason.map(EndReason::code),
        }
    }
}

const COLUMNS: &str = "id, conversation_id, is_group, video, started_by, ours, state, silent, answered, end_reason, \
     room, ticket, url, token, identity, created_at, since, answered_at, epoch_at, asked_at, room_lost_at, retry_at, \
     muted, camera";

fn call_from_row(r: &Row<'_>) -> rusqlite::Result<CallRow> {
    Ok(CallRow {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        is_group: r.get(2)?,
        video: r.get(3)?,
        started_by: r.get(4)?,
        ours: r.get(5)?,
        state: CallState::from_code(r.get(6)?),
        silent: r.get(7)?,
        answered: r.get(8)?,
        end_reason: r.get::<_, Option<i64>>(9)?.map(EndReason::from_code),
        room: r.get(10)?,
        ticket: r.get(11)?,
        url: r.get(12)?,
        token: r.get(13)?,
        identity: r.get(14)?,
        created_at: r.get(15)?,
        since: r.get(16)?,
        answered_at: r.get(17)?,
        epoch_at: r.get(18)?,
        asked_at: r.get(19)?,
        room_lost_at: r.get(20)?,
        retry_at: r.get(21)?,
        muted: r.get(22)?,
        camera: r.get(23)?,
    })
}

/// Saves a call, for the next sync to report.
fn save(conn: &Connection, c: &CallRow) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT OR REPLACE INTO calls ({COLUMNS}, changed) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, \
             ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, 1)"
        ),
        params![
            c.id,
            c.conversation_id,
            c.is_group,
            c.video,
            c.started_by,
            c.ours,
            c.state.code(),
            c.silent,
            c.answered,
            c.end_reason.map(EndReason::code),
            c.room,
            c.ticket,
            c.url,
            c.token,
            c.identity,
            c.created_at,
            c.since,
            c.answered_at,
            c.epoch_at,
            c.asked_at,
            c.room_lost_at,
            c.retry_at,
            c.muted,
            c.camera
        ],
    )?;
    Ok(())
}

/// Notes when to ask the media server again: nothing the app would show.
fn set_retry(conn: &Connection, id: &[u8], at: i64) -> Result<()> {
    conn.execute("UPDATE calls SET retry_at = ?2 WHERE id = ?1", params![id, at])?;
    Ok(())
}

fn call(conn: &Connection, id: &[u8]) -> Result<Option<CallRow>> {
    Ok(conn.query_row(&format!("SELECT {COLUMNS} FROM calls WHERE id = ?1"), params![id], call_from_row).optional()?)
}

/// Calls that aren't over, oldest first.
fn going(conn: &Connection) -> Result<Vec<CallRow>> {
    let mut stmt =
        conn.prepare_cached(&format!("SELECT {COLUMNS} FROM calls WHERE state != 7 ORDER BY created_at, id"))?;
    let rows = stmt.query_map([], call_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A call of ours that nobody else has heard of yet, if it's still wanted.
fn still_begun(conn: &Connection, id: &[u8]) -> Result<Option<CallRow>> {
    Ok(call(conn, id)?.filter(|c| c.state == CallState::Calling && !c.placed()))
}

/// A device that said it's in a call's room.
struct Device {
    key: Vec<u8>,
    /// Its name there.
    identity: String,
    /// Since when it's been out of the room.
    gone_at: Option<i64>,
    muted: bool,
    camera: bool,
}

fn known_devices(conn: &Connection, call_id: &[u8]) -> Result<Vec<Device>> {
    let mut stmt = conn
        .prepare_cached("SELECT device_key, identity, gone_at, muted, camera FROM call_devices WHERE call_id = ?1")?;
    let rows = stmt.query_map(params![call_id], |r| {
        Ok(Device { key: r.get(0)?, identity: r.get(1)?, gone_at: r.get(2)?, muted: r.get(3)?, camera: r.get(4)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Keeps what a device said of itself. Under the same name, whether it's in
/// the room is still for the media session to say.
fn set_device(conn: &Connection, call_id: &[u8], device_key: &[u8], device: &CallDevice) -> Result<()> {
    conn.execute(
        "INSERT INTO call_devices (call_id, device_key, identity, muted, camera) VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (call_id, device_key) DO UPDATE SET \
         gone_at = CASE WHEN identity = excluded.identity THEN gone_at END, \
         identity = excluded.identity, muted = excluded.muted, camera = excluded.camera",
        params![call_id, device_key, device.identity, device.muted, device.camera],
    )?;
    Ok(())
}

fn forget_devices(conn: &Connection, call_id: &[u8]) -> Result<()> {
    conn.execute("DELETE FROM call_devices WHERE call_id = ?1", params![call_id])?;
    Ok(())
}

// ---- who takes calls ----

fn enabled(conn: &Connection) -> Result<bool> {
    store::meta_get_bool(conn, meta_key::CALLS, false)
}

pub(crate) fn set_ready(conn: &Connection, account_id: &[u8], ready: bool) -> Result<()> {
    let sql = if ready {
        "INSERT OR IGNORE INTO call_ready (account_id) VALUES (?1)"
    } else {
        "DELETE FROM call_ready WHERE account_id = ?1"
    };
    conn.execute(sql, params![account_id])?;
    Ok(())
}

fn is_ready(conn: &Connection, account_id: &[u8]) -> Result<bool> {
    Ok(conn.query_row("SELECT EXISTS (SELECT 1 FROM call_ready WHERE account_id = ?1)", params![account_id], |r| {
        r.get(0)
    })?)
}

fn queue_abilities(ctx: &Ctx<'_>, conv: &ConversationRow, calls: bool) -> Result<()> {
    store::delete_unsent_latest_only(ctx.conn, &conv.id, latest_only::ABILITIES)?;
    let row = queue_content(ctx, conv, &content(ctx, Body::Abilities(Abilities { calls }))?, false)?;
    store::set_outbox_latest_only(ctx.conn, row, latest_only::ABILITIES)
}

/// Says in a chat that we take calls, if we do: when we join it, and when
/// someone else does.
pub(crate) fn share_abilities(ctx: &Ctx<'_>, conv: &ConversationRow) -> Result<()> {
    if conv.kind != conversation_kind::DEVICES && enabled(ctx.conn)? {
        queue_abilities(ctx, conv, true)?;
    }
    Ok(())
}

// ---- messages ----

fn content(ctx: &Ctx<'_>, body: Body) -> Result<Content> {
    Ok(Content {
        id: keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec(),
        sent_at_ms: ctx.now.max(0) as u64,
        body: Some(body),
    })
}

/// Queues a message in the chat a call is in. Returns its outbox row.
fn say_in_chat(ctx: &Ctx<'_>, call: &CallRow, body: Body) -> Result<Option<i64>> {
    let id = store::resolve_merged(ctx.conn, &call.conversation_id)?;
    let Some(chat) = store::conversation(ctx.conn, &id)?.filter(|c| c.active) else { return Ok(None) };
    queue_content(ctx, &chat, &content(ctx, body)?, false).map(Some)
}

fn say_ended(ctx: &Ctx<'_>, call: &CallRow, reason: Reason) -> Result<()> {
    let end = CallEnd { call_id: call.id.clone(), reason: reason as i32, video: call.video };
    let row = say_in_chat(ctx, call, Body::CallEnd(end))?;
    // Worth waking them for: their devices still ring, or they missed it.
    if let (Reason::NoAnswer, Some(row)) = (reason, row) {
        store::set_outbox_notify(ctx.conn, row)?;
    }
    Ok(())
}

/// The call messages among everything a chat or a call's group carries.
pub(crate) enum CallMessage {
    Offer(CallOffer),
    Answer(CallAnswer),
    End(CallEnd),
    Join(CallJoin),
    Welcome(CallWelcome),
    Moved(CallMoved),
    Device(CallDevice),
}

impl CallMessage {
    pub(crate) fn from_body(body: &Option<Body>) -> Option<Self> {
        Some(match body.as_ref()? {
            Body::CallOffer(m) => Self::Offer(m.clone()),
            Body::CallAnswer(m) => Self::Answer(m.clone()),
            Body::CallEnd(m) => Self::End(m.clone()),
            Body::CallJoin(m) => Self::Join(m.clone()),
            Body::CallWelcome(m) => Self::Welcome(m.clone()),
            Body::CallMoved(m) => Self::Moved(m.clone()),
            Body::CallDevice(m) => Self::Device(m.clone()),
            _ => return None,
        })
    }

    fn call_id(&self) -> &[u8] {
        match self {
            Self::Offer(m) => &m.call_id,
            Self::Answer(m) => &m.call_id,
            Self::End(m) => &m.call_id,
            Self::Join(m) => &m.call_id,
            Self::Welcome(m) => &m.call_id,
            Self::Moved(m) => &m.call_id,
            Self::Device(_) => &[],
        }
    }
}

/// Who a message came from, and when by their clock.
pub(crate) struct From<'a> {
    pub sender: &'a MemberIdentity,
    /// The signature key of the device that sent it.
    pub device_key: &'a [u8],
    pub sent_at: u64,
}

/// Applies a call message. Returns whether it left a note in the chat.
pub(crate) fn apply(ctx: &Ctx<'_>, conv: &ConversationRow, from: &From<'_>, message: CallMessage) -> Result<bool> {
    if !enabled(ctx.conn)? {
        return Ok(false);
    }
    if conv.kind == conversation_kind::CALL {
        return apply_in_call(ctx, conv, from, message).map(|_| false);
    }
    let blocked = store::is_blocked(ctx.conn, &from.sender.username)?;
    let group = conv.kind == conversation_kind::GROUP;
    if !group && (conv.kind != conversation_kind::DIRECT || blocked) {
        return Ok(false);
    }
    if let CallMessage::Offer(offer) = message {
        return apply_offer(ctx, conv, from, offer, blocked);
    }
    let Some(mut call) = call(ctx.conn, message.call_id())? else { return Ok(false) };
    // Only a call of this chat, and one that's still going.
    let here = store::resolve_merged(ctx.conn, &conv.id)? == store::resolve_merged(ctx.conn, &call.conversation_id)?;
    if !here || call.state == CallState::Ended {
        return Ok(false);
    }
    // From another of our own devices.
    let own = from.sender.account_id == ctx.account.account_id;
    if let CallMessage::End(end) = &message {
        // Those who weren't in it can't have seen a camera go on.
        call.video |= end.video;
    }
    match message {
        CallMessage::Answer(_) if !group && own != call.ours => {
            call.answered = true;
            call.answered_at.get_or_insert(ctx.now);
            match call.state {
                CallState::Calling => enter(ctx, &mut call, CallState::Active)?,
                CallState::Ringing => go_elsewhere(ctx, &mut call)?,
                _ => save(ctx.conn, &call)?,
            }
            Ok(false)
        }
        CallMessage::End(end) if !group => {
            let reason = match Reason::try_from(end.reason).unwrap_or(Reason::HungUp) {
                // Said as another of their devices answered: too late.
                Reason::Declined | Reason::Busy if call.answered || own == call.ours => return Ok(false),
                // One of our devices was busy, so we missed it.
                Reason::Busy if own => EndReason::Missed,
                Reason::Busy => EndReason::Busy,
                Reason::Declined => EndReason::Declined,
                Reason::NoAnswer if own != call.ours => return Ok(false),
                _ if call.answered => EndReason::HungUp,
                _ if call.ours => EndReason::NoAnswer,
                _ => EndReason::Missed,
            };
            finish(ctx, &mut call, reason)
        }
        // Whoever is in it knows better whether it's over.
        CallMessage::End(_) if call.state != CallState::Active => finish(ctx, &mut call, EndReason::HungUp),
        CallMessage::Join(join) if group => {
            info::joined(ctx.conn, &call.id, &from.sender.username, ctx.now)?;
            if own && call.state == CallState::Ringing {
                enter(ctx, &mut call, CallState::Open)?;
            }
            if call.state == CallState::Active {
                bring_in(ctx, conv, &call, from, &join.key_package)?;
            }
            Ok(false)
        }
        CallMessage::Welcome(welcome) if group => {
            if call.state != CallState::Joining || welcome.device_key != ctx.signer.public() {
                return Ok(false);
            }
            match savepoint(ctx.conn, |_| join_group(ctx, conv, &call.id, &welcome.welcome)) {
                Ok(()) => {
                    call.epoch_at = ctx.now;
                    call.answered_at.get_or_insert(ctx.now);
                    info::joined(ctx.conn, &call.id, &ctx.account.username, ctx.now)?;
                    enter(ctx, &mut call, CallState::Active)?;
                    announce(ctx, &call)?;
                }
                Err(Error::Mls(e)) => log::warn!("couldn't join a call: {e}"),
                Err(e) => return Err(e),
            }
            Ok(false)
        }
        // For those who haven't joined: where the call is now.
        CallMessage::Moved(moved) if group && !matches!(call.state, CallState::Active) => {
            if valid_room(&moved.room, &moved.ticket) && moved.from_room == call.room {
                move_room(ctx, &mut call, &moved)?;
            }
            Ok(false)
        }
        _ => Ok(false),
    }
}

fn apply_in_call(ctx: &Ctx<'_>, conv: &ConversationRow, from: &From<'_>, message: CallMessage) -> Result<()> {
    let Some(mut call) = call(ctx.conn, &conv.id)? else { return Ok(()) };
    match message {
        CallMessage::Device(device) => {
            if device.room != call.room || device.identity.is_empty() || device.identity.len() > MAX_IDENTITY {
                return Ok(());
            }
            let known = known_devices(ctx.conn, &call.id)?;
            // Nobody takes over a name another device has.
            let taken = known.iter().any(|d| d.identity == device.identity && d.key != from.device_key);
            let nothing_new = known.iter().any(|d| {
                d.key == from.device_key
                    && (&d.identity, d.muted, d.camera) == (&device.identity, device.muted, device.camera)
            });
            if taken || nothing_new {
                return Ok(());
            }
            set_device(ctx.conn, &call.id, from.device_key, &device)?;
            call.video |= device.camera;
            save(ctx.conn, &call)
        }
        CallMessage::Moved(moved) if valid_room(&moved.room, &moved.ticket) && moved.from_room == call.room => {
            move_room(ctx, &mut call, &moved)
        }
        _ => Ok(()),
    }
}

fn valid_room(room: &[u8], ticket: &[u8]) -> bool {
    room.len() == CALL_ROOM_ID_LEN && ticket.len() == CALL_TICKET_LEN
}

/// One of our own messages came back, so it has its place in the order.
pub(crate) fn own_message_back(ctx: &Ctx<'_>, conv: &ConversationRow, own: &OutboxRow) -> Result<()> {
    let Some(plaintext) = &own.plaintext else { return Ok(()) };
    if going(ctx.conn)?.is_empty() {
        return Ok(());
    }
    let Some(body) = padding::unpad(plaintext).ok().and_then(|b| Content::decode(b).ok()).and_then(|c| c.body) else {
        return Ok(());
    };
    match body {
        Body::CallAnswer(answer) => {
            if let Some(mut call) = call(ctx.conn, &answer.call_id)?.filter(|c| c.state != CallState::Ended) {
                call.answered = true;
                save(ctx.conn, &call)?;
            }
        }
        Body::CallMoved(moved) if conv.kind == conversation_kind::CALL => {
            let Some(mut call) = call(ctx.conn, &conv.id)?.filter(|c| c.room == moved.from_room) else {
                return Ok(());
            };
            move_room(ctx, &mut call, &moved)?;
            // So the rest of the chat can still join.
            if call.is_group {
                say_in_chat(ctx, &call, Body::CallMoved(moved))?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// Someone started a call in the chat `conv`.
fn apply_offer(
    ctx: &Ctx<'_>,
    conv: &ConversationRow,
    from: &From<'_>,
    offer: CallOffer,
    blocked: bool,
) -> Result<bool> {
    let valid = offer.call_id.len() == CONTENT_ID_LEN && valid_room(&offer.room, &offer.ticket);
    if !valid || call(ctx.conn, &offer.call_id)?.is_some() {
        return Ok(false);
    }
    if store::conversation(ctx.conn, &offer.call_id)?.is_some() {
        log::warn!("ignoring a call that goes by a chat's id");
        return Ok(false);
    }
    let group = conv.kind == conversation_kind::GROUP;
    let own = from.sender.account_id == ctx.account.account_id;
    let prefs = store::conversation_prefs(ctx.conn, &conv.id)?;
    let muted = prefs.muted_until.is_some_and(|until| until > ctx.now) || prefs.hidden;
    let mut new = CallRow {
        id: offer.call_id.clone(),
        conversation_id: conv.id.clone(),
        is_group: group,
        video: offer.video,
        started_by: from.sender.username.clone(),
        ours: own,
        state: if group { CallState::Open } else { CallState::Elsewhere },
        silent: muted,
        answered: false,
        end_reason: None,
        room: offer.room,
        ticket: offer.ticket,
        url: None,
        token: None,
        identity: None,
        created_at: from.sent_at.min(i64::MAX as u64) as i64,
        since: ctx.now,
        answered_at: None,
        epoch_at: ctx.now,
        asked_at: None,
        room_lost_at: None,
        retry_at: ctx.now + STATUS_EVERY,
        muted: false,
        camera: false,
    };

    // Another call in this chat: if the two crossed, every device keeps the
    // one with the smaller id. Otherwise whoever started this one found the
    // other over, unless we're in it. One we only began gives way: nobody
    // else has heard of it.
    let (mut calling, mut joined) = (false, false);
    for mut other in going(ctx.conn)?.into_iter().filter(|c| c.conversation_id == conv.id) {
        let crossed = !other.answered && (other.created_at - new.created_at).abs() < CROSSED_WITHIN;
        let in_it = group && other.state == CallState::Active;
        if other.placed() && ((crossed && other.id < new.id) || (in_it && !crossed)) {
            finish(ctx, &mut new, EndReason::Replaced)?;
            return Ok(false);
        }
        calling |= other.state == CallState::Calling;
        joined |= group && matches!(other.state, CallState::Calling | CallState::Active | CallState::Joining);
        let reason = if crossed { EndReason::Replaced } else { EndReason::HungUp };
        finish(ctx, &mut other, reason)?;
    }
    let busy = going(ctx.conn)?.iter().any(|c| c.state.busy());
    let stale = new.created_at < ctx.now - STALE_AFTER;

    if group {
        let who = if own { "You" } else { new.started_by.as_str() };
        let what = if new.video { "a video call" } else { "a call" };
        note(ctx, &new, &format!("{who} started {what}"), 0)?;
        if joined {
            // We were in the call this one replaces: move to it.
            ask_to_join(ctx, &mut new)?;
        } else {
            if !(own || busy || stale || muted || blocked) {
                new.state = CallState::Ringing;
                new.retry_at = 0;
            }
            save(ctx.conn, &new)?;
        }
        return Ok(true);
    }
    if own {
        save(ctx.conn, &new)?;
        return Ok(false);
    }
    if busy || stale {
        if busy {
            say_ended(ctx, &new, Reason::Busy)?;
        }
        return finish(ctx, &mut new, EndReason::Missed);
    }
    match savepoint(ctx.conn, |_| join_group(ctx, conv, &new.id, &offer.welcome)) {
        Ok(()) => {}
        Err(Error::Mls(e)) => {
            log::warn!("ignoring a call that can't be joined: {e}");
            return Ok(false);
        }
        Err(e) => return Err(e),
    }
    new.state = CallState::Ringing;
    new.retry_at = 0;
    if calling {
        // We were calling them as they called us: that's an answer.
        answer(ctx, &mut new)?;
    } else {
        save(ctx.conn, &new)?;
    }
    Ok(false)
}

// ---- the call's group ----

/// The group of the call `id`, if this device has it. Ids come from other
/// people: one that's a chat's finds nothing, so nothing done to a call can
/// touch a chat.
fn call_group(conn: &Connection, id: &[u8]) -> Result<Option<ConversationRow>> {
    Ok(store::conversation(conn, id)?.filter(|c| c.kind == conversation_kind::CALL))
}

/// Their devices have no keys left to be called with, or only expired ones.
fn cant_be_called(who: &str) -> String {
    format!("{who} can't be called until they've opened the app again")
}

/// Joins a call's group from its Welcome, if it's a group of devices that are
/// in the chat `conv` too.
fn join_group(ctx: &Ctx<'_>, conv: &ConversationRow, call_id: &[u8], welcome: &[u8]) -> Result<()> {
    let staged = group_ops::open_invitation(ctx.provider, welcome)?;
    if staged.group_context().group_id().as_slice() != call_id {
        return Err(Error::Mls("a Welcome to another group".into()));
    }
    // What's left of an earlier time in this call goes first.
    delete_group(ctx, call_id)?;
    let group = staged.into_group(ctx.provider).map_err(mls)?;
    if group.ciphersuite() != keys::CIPHERSUITE {
        return Err(Error::Mls("the call uses another ciphersuite".into()));
    }
    let meta = group_ops::group_meta(&group);
    if meta.kind != Kind::Call as i32 || meta.chat != conv.id {
        return Err(Error::Mls("not a call of this chat".into()));
    }
    let chat = chat_members(ctx.provider, &conv.id)?;
    if group_ops::members(&group).iter().any(|m| !in_chat(&chat, m)) {
        return Err(Error::Mls("someone in the call isn't in the chat".into()));
    }
    keep_group(ctx, &group)
}

/// Stores a call's group where the engine finds groups.
fn keep_group(ctx: &Ctx<'_>, group: &MlsGroup) -> Result<()> {
    store::insert_conversation(
        ctx.conn,
        &ConversationRow {
            id: group.group_id().as_slice().to_vec(),
            kind: conversation_kind::CALL,
            title: String::new(),
            peer_username: None,
            mailbox: group_ops::delivery_id(ctx.provider, group)?,
            cursor: 0,
            prev_commit_seq: None,
            epoch: group.epoch().as_u64(),
            member_count: group_ops::people(group).len() as u32,
            active: true,
            unread: 0,
            created_at: ctx.now,
            updated_at: ctx.now,
        },
    )
}

fn chat_members(provider: &Provider<'_>, conversation_id: &[u8]) -> Result<Vec<MemberInfo>> {
    Ok(group_ops::members(&group_ops::load_group(provider, conversation_id)?))
}

/// Whether a device in a call is one of the chat's, with the same owner. The
/// chat's members were checked when they joined it.
fn in_chat(chat: &[MemberInfo], member: &MemberInfo) -> bool {
    chat.iter().any(|m| m.signature_key == member.signature_key && m.identity == member.identity)
}

/// Deletes a call's group with its keys, and whatever was still to go out.
fn delete_group(ctx: &Ctx<'_>, call_id: &[u8]) -> Result<()> {
    if call_group(ctx.conn, call_id)?.is_none() {
        return Ok(());
    }
    if let Ok(mut group) = group_ops::load_group(ctx.provider, call_id) {
        group.delete(OpenMlsProvider::storage(ctx.provider)).map_err(mls)?;
    }
    // Welcomes waiting in the chat for a commit that won't be made now.
    ctx.conn.execute(
        "DELETE FROM outbox WHERE depends_on IN (SELECT id FROM outbox WHERE conversation_id = ?1)",
        params![call_id],
    )?;
    store::purge_conversation(ctx.conn, call_id)?;
    Ok(())
}

/// The call's group as it is now, unless this device isn't in it or is
/// leaving it.
fn group_of(ctx: &Ctx<'_>, call: &CallRow) -> Result<Option<(ConversationRow, MlsGroup)>> {
    let Some(conv) = call_group(ctx.conn, &call.id)?.filter(|c| c.active) else { return Ok(None) };
    if leaving(ctx.conn, &conv.id)? {
        return Ok(None);
    }
    let group = group_ops::load_group(ctx.provider, &conv.id)?;
    Ok(Some((conv, group)))
}

/// How many devices come before ours in doing what any of them could. `skip`
/// is the one it's about, which can't.
fn turns_before_ours(group: &MlsGroup, skip: &[u8]) -> i64 {
    let own = group.own_leaf_index();
    group_ops::members(group).iter().filter(|m| m.index < own && m.signature_key != skip).count() as i64
}

/// When it's our turn to do something about the device `skip`.
pub(crate) fn our_turn(ctx: &Ctx<'_>, group: &MlsGroup, skip: &[u8]) -> i64 {
    ctx.now + turns_before_ours(group, skip) * TURN
}

/// Adds the device that asked to join.
fn bring_in(ctx: &Ctx<'_>, chat: &ConversationRow, call: &CallRow, from: &From<'_>, key_package: &[u8]) -> Result<()> {
    let Some((conv, group)) = group_of(ctx, call)? else { return Ok(()) };
    let members = group_ops::members(&group);
    if members.len() >= MAX_CALL_DEVICES as usize {
        return Ok(());
    }
    let Some(asker) = chat_members(ctx.provider, &chat.id)?.into_iter().find(|m| m.signature_key == from.device_key)
    else {
        return Ok(());
    };
    let account_key = asker.account_key();
    // It has to be a key package of the very device that asked.
    let checked = group_ops::check_key_package(
        ctx.provider.crypto_ref(),
        key_package,
        &asker.identity.account_id,
        &asker.identity.username,
        &account_key,
        from.device_key,
    );
    match checked {
        Ok(package) if package.leaf_node().signature_key().as_slice() == from.device_key => {}
        Ok(_) => return Ok(()),
        Err(e) => {
            log::warn!("not adding a device to a call: {e}");
            return Ok(());
        }
    }
    let turn = our_turn(ctx, &group, from.device_key);
    let queue = |op: &Op| -> Result<()> {
        let id = store::insert_op(ctx.conn, &conv.id, &serde_json::to_string(op)?)?;
        store::delay_op(ctx.conn, id, turn)
    };
    if members.iter().any(|m| m.signature_key == from.device_key) {
        if ctx.now - call.epoch_at < JUST_JOINED {
            return Ok(()); // its Welcome is on the way
        }
        // It left without a word, and is back.
        queue(&Op::RemoveDevices { device_keys: vec![from.device_key.to_vec()] })?;
    }
    queue(&Op::Add {
        members: vec![Invitee {
            username: asker.identity.username,
            account_id: asker.identity.account_id,
            identity_key: account_key,
            intro_inbox: Vec::new(),
            key_package: key_package.to_vec(),
            device_key: from.device_key.to_vec(),
        }],
    })
}

/// Welcomes to a call go in its chat, once the commit they belong to is in:
/// the server isn't told which devices they're for.
pub(crate) fn queue_welcomes(
    ctx: &Ctx<'_>,
    conv: &ConversationRow,
    commit_id: i64,
    welcome: &[u8],
    invitees: &[Invitee],
) -> Result<()> {
    let Some(call) = call(ctx.conn, &conv.id)? else { return Ok(()) };
    for invitee in invitees {
        let body = Body::CallWelcome(CallWelcome {
            call_id: call.id.clone(),
            device_key: invitee.device_key().to_vec(),
            welcome: welcome.to_vec(),
        });
        if let Some(row) = say_in_chat(ctx, &call, body)? {
            ctx.conn.execute(
                "UPDATE outbox SET state = ?2, depends_on = ?3 WHERE id = ?1",
                params![row, outbox_state::BLOCKED, commit_id],
            )?;
        }
    }
    Ok(())
}

/// The call's group has a new epoch, and so new keys.
pub(crate) fn entered_epoch(ctx: &Ctx<'_>, conv: &ConversationRow, group: &MlsGroup) -> Result<()> {
    let Some(mut call) = call(ctx.conn, &conv.id)? else { return Ok(()) };
    let devices: Vec<Vec<u8>> = group_ops::members(group).into_iter().map(|m| m.signature_key).collect();
    let mut known = known_devices(ctx.conn, &call.id)?;
    for gone in known.iter().filter(|d| !devices.contains(&d.key)) {
        ctx.conn
            .execute("DELETE FROM call_devices WHERE call_id = ?1 AND device_key = ?2", params![call.id, gone.key])?;
    }
    known.retain(|d| devices.contains(&d.key));
    // What others did before our turn came needs no doing.
    for op in store::pending_ops(ctx.conn, i64::MAX)?.into_iter().filter(|op| op.conversation_id == conv.id) {
        let done = match serde_json::from_str(&op.op)? {
            Op::Add { members } => members.iter().all(|m| devices.iter().any(|d| d == m.device_key())),
            Op::RemoveDevices { device_keys } => device_keys.iter().all(|key| !devices.contains(key)),
            // Proposals end with their epoch; whoever still wants to leave
            // asks again, and we take our turn afresh.
            Op::CommitProposals | Op::Rekey { .. } => true,
            _ => false,
        };
        if done {
            store::set_op_state(ctx.conn, op.id, store::op_state::DONE)?;
        }
    }
    call.epoch_at = ctx.now;
    save(ctx.conn, &call)?;
    // Someone new can't have seen what we're called.
    if known.len() < devices.len() {
        announce(ctx, &call)?;
    }
    Ok(())
}

/// Tells the call what the media server calls this device, and what it's
/// sending.
fn announce(ctx: &Ctx<'_>, call: &CallRow) -> Result<()> {
    let (Some(identity), Some((conv, _))) = (&call.identity, group_of(ctx, call)?) else { return Ok(()) };
    let device =
        CallDevice { room: call.room.clone(), identity: identity.clone(), muted: call.muted, camera: call.camera };
    set_device(ctx.conn, &call.id, ctx.signer.public(), &device)?;
    store::delete_unsent_latest_only(ctx.conn, &conv.id, latest_only::CALL_DEVICE)?;
    let row = queue_content(ctx, &conv, &content(ctx, Body::CallDevice(device))?, false)?;
    store::set_outbox_latest_only(ctx.conn, row, latest_only::CALL_DEVICE)
}

/// This device was taken out of the call's group: another of ours answered,
/// we left, or the others gave up on us.
pub(crate) fn taken_out(ctx: &Ctx<'_>, call_id: &[u8]) -> Result<()> {
    match call(ctx.conn, call_id)? {
        Some(mut call) if call.state.busy() && call.state != CallState::Joining => {
            if call.is_group {
                leave_here(ctx, &mut call, CallState::Open)
            } else {
                go_elsewhere(ctx, &mut call)
            }
        }
        _ => delete_group(ctx, call_id),
    }
}

/// This device can't follow the call's group any more.
pub(crate) fn lost_track(ctx: &Ctx<'_>, call_id: &[u8]) -> Result<()> {
    match call(ctx.conn, call_id)? {
        Some(mut call) if call.state != CallState::Ended => finish(ctx, &mut call, EndReason::Failed).map(|_| ()),
        _ => delete_group(ctx, call_id),
    }
}

// ---- moving between states ----

fn enter(ctx: &Ctx<'_>, call: &mut CallRow, state: CallState) -> Result<()> {
    call.state = state;
    call.since = ctx.now;
    save(ctx.conn, call)
}

/// Forgets the room we were let into.
fn disconnect(ctx: &Ctx<'_>, call: &mut CallRow) -> Result<()> {
    (call.url, call.token, call.identity) = (None, None, None);
    call.room_lost_at = None;
    call.retry_at = 0;
    forget_devices(ctx.conn, &call.id)
}

/// Out of the call on this device, its keys deleted.
fn leave_here(ctx: &Ctx<'_>, call: &mut CallRow, state: CallState) -> Result<()> {
    delete_group(ctx, &call.id)?;
    disconnect(ctx, call)?;
    call.retry_at = ctx.now + STATUS_EVERY;
    enter(ctx, call, state)
}

fn go_elsewhere(ctx: &Ctx<'_>, call: &mut CallRow) -> Result<()> {
    leave_here(ctx, call, CallState::Elsewhere)
}

fn move_room(ctx: &Ctx<'_>, call: &mut CallRow, moved: &CallMoved) -> Result<()> {
    disconnect(ctx, call)?;
    call.room = moved.room.clone();
    call.ticket = moved.ticket.clone();
    save(ctx.conn, call)
}

/// Answers a 1:1 call on this device, and takes our others out of it.
fn answer(ctx: &Ctx<'_>, call: &mut CallRow) -> Result<()> {
    call.answered_at = Some(ctx.now);
    enter(ctx, call, CallState::Active)?;
    say_in_chat(ctx, call, Body::CallAnswer(CallAnswer { call_id: call.id.clone() }))?;
    let Some((conv, group)) = group_of(ctx, call)? else { return Ok(()) };
    let device_keys: Vec<_> = group_ops::members(&group)
        .into_iter()
        .filter(|m| m.identity.account_id == ctx.account.account_id && m.signature_key != ctx.signer.public())
        .map(|m| m.signature_key)
        .collect();
    if !device_keys.is_empty() {
        store::insert_op(ctx.conn, &conv.id, &serde_json::to_string(&Op::RemoveDevices { device_keys })?)?;
    }
    Ok(())
}

/// Asks in the chat to be brought into a group's call.
fn ask_to_join(ctx: &Ctx<'_>, call: &mut CallRow) -> Result<()> {
    let credential =
        keys::credential(&ctx.account.account_id, &ctx.account.username, ctx.signer, ctx.account.device.as_ref());
    let (mut packages, _) = keys::generate_key_packages(ctx.provider, ctx.signer, &credential, 1, false)?;
    let key_package = packages.pop().unwrap_or_default();
    say_in_chat(ctx, call, Body::CallJoin(CallJoin { call_id: call.id.clone(), key_package }))?;
    call.asked_at = Some(ctx.now);
    if call.state != CallState::Joining {
        call.retry_at = 0;
        call.since = ctx.now;
        call.state = CallState::Joining;
        // As someone new to it.
        (call.muted, call.camera) = (false, false);
    }
    save(ctx.conn, call)
}

/// Ends a call on this device: its group and keys go, and a note stays in
/// the chat. Returns whether there's a note.
fn finish(ctx: &Ctx<'_>, call: &mut CallRow, reason: EndReason) -> Result<bool> {
    if call.state == CallState::Ended {
        return Ok(false);
    }
    delete_group(ctx, &call.id)?;
    disconnect(ctx, call)?;
    call.end_reason = Some(reason);
    call.ticket = Vec::new();
    enter(ctx, call, CallState::Ended)?;
    if !call.placed() {
        return Ok(false);
    }
    info::update_call(ctx.conn, &call.kept())?;
    let kind = if call.video { "Video call" } else { "Call" };
    let lasted = |from: i64| {
        let minutes = (ctx.now - from).max(0) / 60_000;
        match (minutes / 60, minutes % 60) {
            (0, 0) => "under a minute".to_string(),
            (0, m) => format!("{m} min"),
            (h, 0) => format!("{h} h"),
            (h, m) => format!("{h} h {m} min"),
        }
    };
    let (text, unread) = match (reason, call.answered_at) {
        (EndReason::Replaced, _) => return Ok(false),
        _ if call.is_group => (format!("{kind} ended · {}", lasted(call.created_at)), 0),
        (_, Some(at)) => (format!("{kind} · {}", lasted(at)), 0),
        (EndReason::Declined, None) if call.ours => (format!("{kind} declined"), 0),
        (EndReason::Declined, None) => (format!("You declined a {}", kind.to_lowercase()), 0),
        (EndReason::Busy, None) => (format!("{kind} · they were on another call"), 0),
        _ if call.ours => (format!("{kind} · no answer"), 0),
        _ => (format!("Missed {}", kind.to_lowercase()), 1),
    };
    note(ctx, call, &text, unread)?;
    Ok(true)
}

fn note(ctx: &Ctx<'_>, call: &CallRow, text: &str, unread: i64) -> Result<()> {
    let chat = store::resolve_merged(ctx.conn, &call.conversation_id)?;
    if store::conversation(ctx.conn, &chat)?.is_none() {
        return Ok(());
    }
    let id = system_note(ctx, &chat, None, text, None)?;
    info::note_about(ctx.conn, &chat, &id, &call.kept())?;
    store::touch_conversation(ctx.conn, &chat, unread)
}

/// Ends every call on this device, because its chats are ending.
pub(crate) fn leave_all(ctx: &Ctx<'_>) -> Result<()> {
    for mut call in going(ctx.conn)? {
        finish(ctx, &mut call, EndReason::Failed)?;
    }
    Ok(())
}

// ---- by the clock ----

/// Something to ask the media server, through ours.
enum Ask {
    /// To be let into the room.
    Join { call: Vec<u8>, room: Vec<u8>, ticket: Vec<u8> },
    /// Whether a call we aren't in is still going.
    Status { call: Vec<u8>, room: Vec<u8>, ticket: Vec<u8> },
    /// For a new room, since the call's has closed.
    Room { call: Vec<u8>, room: Vec<u8> },
}

/// Does what's due in each call, and returns what to ask the media server.
fn tend(ctx: &Ctx<'_>) -> Result<Vec<Ask>> {
    ctx.conn.execute("DELETE FROM calls WHERE state = 7 AND since < ?1", params![ctx.now - REMEMBER_FOR])?;
    let mut asks = Vec::new();
    for mut call in going(ctx.conn)? {
        // The chat it's in: gone, and the call is over; merged into another,
        // and the call goes with it.
        let chat = store::resolve_merged(ctx.conn, &call.conversation_id)?;
        if active_conversation(ctx.conn, &chat).is_err() {
            finish(ctx, &mut call, EndReason::Failed)?;
            continue;
        }
        if chat != call.conversation_id {
            call.conversation_id = chat;
            save(ctx.conn, &call)?;
        }
        if call.state == CallState::Active && tend_active(ctx, &mut call)? {
            continue;
        }
        let waited = ctx.now - call.since;
        match call.state {
            CallState::Calling if waited >= RING_FOR => {
                give_up(ctx, &mut call)?;
                continue;
            }
            CallState::Ringing if waited >= RING_FOR + RING_GRACE => {
                if !call.is_group {
                    finish(ctx, &mut call, EndReason::Missed)?;
                    continue;
                }
                leave_here(ctx, &mut call, CallState::Open)?;
                call.retry_at = 0; // is it still going?
            }
            CallState::Joining if waited >= RING_FOR => leave_here(ctx, &mut call, CallState::Open)?,
            CallState::Joining if call.asked_at.is_none_or(|at| ctx.now - at >= ASK_AGAIN_AFTER) => {
                ask_to_join(ctx, &mut call)?;
            }
            _ => {}
        }
        if !call.placed() || ctx.now < call.retry_at {
            continue;
        }
        let (id, room, ticket) = (call.id.clone(), call.room.clone(), call.ticket.clone());
        if call.state.busy() && call.token.is_none() {
            // Another thread may come by before the answer does.
            set_retry(ctx.conn, &id, ctx.now + RETRY_AFTER)?;
            asks.push(match call.room_lost_at {
                Some(_) => Ask::Room { call: id, room },
                None => Ask::Join { call: id, room, ticket },
            });
        } else if !call.state.busy() {
            set_retry(ctx.conn, &id, ctx.now + STATUS_EVERY)?;
            asks.push(Ask::Status { call: id, room, ticket });
        }
    }
    Ok(asks)
}

/// Our call rang out, or we gave up on it.
fn give_up(ctx: &Ctx<'_>, call: &mut CallRow) -> Result<()> {
    if !call.placed() {
        return finish(ctx, call, EndReason::HungUp).map(|_| ());
    }
    // An offer that never left would ring later, for nothing.
    let unsent = ctx.conn.execute(
        "DELETE FROM outbox WHERE conversation_id = ?1 AND content_id = ?2 AND state IN (?3, ?4)",
        params![call.conversation_id, call.id, outbox_state::QUEUED, outbox_state::CONFLICT],
    )?;
    if unsent == 0 {
        say_ended(ctx, call, Reason::NoAnswer)?;
    }
    finish(ctx, call, EndReason::NoAnswer)?;
    Ok(())
}

/// Keeps a call we're in right: who's in it, and how old its keys are.
/// Returns whether that ended it.
fn tend_active(ctx: &Ctx<'_>, call: &mut CallRow) -> Result<bool> {
    let Some((conv, group)) = group_of(ctx, call)? else { return Ok(false) };
    let members = group_ops::members(&group);
    let known = known_devices(ctx.conn, &call.id)?;
    let gone =
        |key: &[u8]| known.iter().any(|d| d.key == key && d.gone_at.is_some_and(|at| ctx.now - at >= GONE_AFTER));
    if !call.is_group {
        let theirs = members.iter().filter(|m| m.identity.account_id != ctx.account.account_id);
        if call.answered && theirs.clone().count() > 0 && theirs.clone().all(|m| gone(&m.signature_key)) {
            say_ended(ctx, call, Reason::HungUp)?;
            return finish(ctx, call, EndReason::HungUp).map(|_| true);
        }
    } else {
        let chat = chat_members(ctx.provider, &call.conversation_id)?;
        let age = ctx.now - call.epoch_at;
        for member in members.iter().filter(|m| m.signature_key != ctx.signer.public()) {
            let key = &member.signature_key;
            // A chat's newcomer may be in the call before we hear of them.
            let stranger = !in_chat(&chat, member) && age >= TURN;
            let silent = !known.iter().any(|d| d.key == *key) && age >= SILENT_AFTER;
            if !(stranger || silent || gone(key)) {
                continue;
            }
            let op = serde_json::to_string(&Op::RemoveDevices { device_keys: vec![key.clone()] })?;
            if !store::has_open_op(ctx.conn, &conv.id, &op)? {
                let id = store::insert_op(ctx.conn, &conv.id, &op)?;
                store::delay_op(ctx.conn, id, our_turn(ctx, &group, key))?;
            }
        }
    }
    if ctx.now - call.epoch_at >= REKEY_AFTER + turns_before_ours(&group, &[]) * TURN {
        let op = serde_json::to_string(&Op::Rekey { epoch: group.epoch().as_u64() })?;
        if !store::has_open_op(ctx.conn, &conv.id, &op)? {
            store::insert_op(ctx.conn, &conv.id, &op)?;
        }
    }
    Ok(false)
}

/// The media server's answer to [`Ask::Join`]; `None`: the room has closed.
fn let_in(ctx: &Ctx<'_>, id: &[u8], room: &[u8], answer: Option<CallJoined>) -> Result<()> {
    let Some(mut call) = call(ctx.conn, id)?.filter(|c| c.state.busy() && c.room == room && c.token.is_none()) else {
        return Ok(());
    };
    if let Some(joined) = answer {
        (call.url, call.token, call.identity) = (Some(joined.url), Some(joined.token), Some(joined.identity));
        call.retry_at = 0;
        save(ctx.conn, &call)?;
        return announce(ctx, &call);
    }
    match call.state {
        CallState::Active => {
            // Someone opens a new room: us, if it's our turn.
            let Some((_, group)) = group_of(ctx, &call)? else { return Ok(()) };
            call.room_lost_at = Some(ctx.now);
            call.retry_at = our_turn(ctx, &group, &[]);
            save(ctx.conn, &call)
        }
        CallState::Calling => give_up(ctx, &mut call),
        CallState::Ringing if !call.is_group => finish(ctx, &mut call, EndReason::Missed).map(|_| ()),
        _ => finish(ctx, &mut call, EndReason::HungUp).map(|_| ()),
    }
}

impl Client {
    /// Does what calls need by now: giving up on ones nobody answers, new
    /// keys, and asking the media server to let us in.
    pub(crate) fn tend_calls(&self) -> Result<()> {
        // Once more if an answer leads to another question.
        for _ in 0..3 {
            if going(&self.lock()?.conn)?.is_empty() {
                return Ok(());
            }
            let asks = self.with_tx(tend)?;
            if asks.is_empty() {
                return Ok(());
            }
            for ask in asks {
                self.ask(ask)?;
            }
        }
        Ok(())
    }

    /// Asks the media server something. That it doesn't answer is no reason
    /// to stop syncing: we ask again in a moment.
    fn ask(&self, ask: Ask) -> Result<()> {
        match ask {
            Ask::Join { call, room, ticket } => match self.api.join_call(&room, &ticket) {
                Ok(answer) => self.with_tx(|ctx| let_in(ctx, &call, &room, answer)),
                Err(e) => {
                    log::warn!("joining a call's room failed, will retry: {e}");
                    Ok(())
                }
            },
            Ask::Status { call: id, room, ticket } => match self.api.call_status(&room, &ticket) {
                Ok(status) if !status.open => self.with_tx(|ctx| {
                    match call(ctx.conn, &id)?
                        .filter(|c| !c.state.busy() && c.state != CallState::Ended && c.room == room)
                    {
                        Some(mut call) => finish(ctx, &mut call, EndReason::HungUp).map(|_| ()),
                        None => Ok(()),
                    }
                }),
                Ok(_) => Ok(()),
                Err(e) => {
                    log::info!("couldn't check on a call: {e}");
                    Ok(())
                }
            },
            Ask::Room { call: id, room: lost } => match self.open_room() {
                Ok(new) => self.with_tx(|ctx| {
                    // Someone else may have been quicker.
                    let Some(call) = call(ctx.conn, &id)?.filter(|c| c.room == lost) else { return Ok(()) };
                    let Some((conv, _)) = group_of(ctx, &call)? else { return Ok(()) };
                    set_retry(ctx.conn, &id, ctx.now + ASK_AGAIN_AFTER)?;
                    let moved = CallMoved { call_id: id.clone(), from_room: lost, room: new.room, ticket: new.ticket };
                    queue_content(ctx, &conv, &content(ctx, Body::CallMoved(moved))?, false).map(|_| ())
                }),
                Err(e) => {
                    log::warn!("opening a new room for a call failed, will retry: {e}");
                    Ok(())
                }
            },
        }
    }

    fn open_room(&self) -> Result<messenger_protocol::api::NewCallResponse> {
        let (account, signer) = self.identity()?;
        let sign = |payload: &[u8]| keys::sign(&signer, payload);
        let new = self.api.new_call(&RequestSigner {
            account_id: &account.account_id,
            device_id: account.device_id(),
            sign: &sign,
        })?;
        if !valid_room(&new.room, &new.ticket) {
            return Err(Error::Internal("the server gave a bad room".into()));
        }
        Ok(new)
    }

    /// Whether there's a call that isn't over, and that others know of.
    pub(crate) fn has_calls(&self) -> Result<bool> {
        Ok(going(&self.lock()?.conn)?.iter().any(CallRow::placed))
    }

    /// Whether the app has yet to hear of a call that changed.
    pub(crate) fn calls_changed(&self) -> Result<bool> {
        Ok(self.lock()?.conn.query_row("SELECT EXISTS (SELECT 1 FROM calls WHERE changed = 1)", [], |r| r.get(0))?)
    }

    /// How long a fetch may wait before a call needs something done.
    pub(crate) fn wait_for_calls(&self, wait_ms: u32) -> Result<u32> {
        // One that just rang out would ring on for as long as this waits.
        if self.calls_changed()? {
            return Ok(0);
        }
        let now = self.now();
        let state = self.lock()?;
        let calls = going(&state.conn)?;
        if calls.is_empty() || wait_ms == 0 {
            return Ok(wait_ms);
        }
        let mut due = store::next_op_at(&state.conn, now)?.unwrap_or(i64::MAX);
        for call in &calls {
            due = due.min(match call.state {
                CallState::Calling => call.since + RING_FOR,
                CallState::Ringing => call.since + RING_FOR + RING_GRACE,
                CallState::Joining => call.asked_at.unwrap_or(now) + ASK_AGAIN_AFTER,
                // Past that, others had their turn first.
                CallState::Active if call.epoch_at + REKEY_AFTER > now => call.epoch_at + REKEY_AFTER,
                CallState::Active => now + TURN,
                _ => i64::MAX,
            });
            if call.state.busy() && call.token.is_none() && call.placed() {
                due = due.min(call.retry_at);
            }
            if call.state == CallState::Active {
                for device in known_devices(&state.conn, &call.id)? {
                    due = due.min(device.gone_at.map_or(i64::MAX, |at| (at + GONE_AFTER).max(now + TURN)));
                }
            }
        }
        Ok((due - now).clamp(250, i64::from(wait_ms).max(250)) as u32)
    }

    /// Calls that changed since the last sync that reported any.
    pub(crate) fn take_changed_calls(&self) -> Result<Vec<String>> {
        let state = self.lock()?;
        let ids: Vec<Vec<u8>> = {
            let mut stmt = state.conn.prepare_cached("SELECT id FROM calls WHERE changed = 1 ORDER BY created_at")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for id in &ids {
            state.conn.execute("UPDATE calls SET changed = 0 WHERE id = ?1", params![id])?;
        }
        Ok(ids.iter().map(hex::encode).collect())
    }

    /// Offers a call under an id and a time of the caller's choosing, as a
    /// tampered-with app could (tests only).
    #[cfg(feature = "fault-injection")]
    pub fn forge_call_offer(&self, conversation_id: &str, call_id: &str, sent_at_ms: i64) -> Result<()> {
        let chat = self.chat_id(conversation_id)?;
        let call_id = parse_id(call_id)?;
        self.with_tx(|ctx| {
            let offer = CallOffer {
                call_id,
                video: false,
                room: vec![1; CALL_ROOM_ID_LEN],
                ticket: vec![2; CALL_TICKET_LEN],
                welcome: Vec::new(),
            };
            let forged = Content { sent_at_ms: sent_at_ms.max(0) as u64, ..content(ctx, Body::CallOffer(offer))? };
            queue_content(ctx, &active_conversation(ctx.conn, &chat)?, &forged, false).map(|_| ())
        })?;
        self.settle();
        Ok(())
    }

    // ---- what the apps do ----

    /// Says whether this app takes calls. Apps that do call this with `true`
    /// each time they start: people can then call us, and we them.
    pub fn set_calls_enabled(&self, on: bool) -> Result<()> {
        let told = self.with_tx(|ctx| {
            if enabled(ctx.conn)? == on {
                return Ok(false);
            }
            if !on {
                leave_all(ctx)?;
            }
            store::meta_set_bool(ctx.conn, meta_key::CALLS, on)?;
            for conv in store::conversations(ctx.conn)? {
                if conv.active && conv.kind != conversation_kind::DEVICES && !leaving(ctx.conn, &conv.id)? {
                    queue_abilities(ctx, &conv, on)?;
                }
            }
            Ok(true)
        })?;
        if told {
            self.send_unless_left();
        }
        Ok(())
    }

    /// Whether anyone else in a chat has an app that takes calls.
    pub fn can_call(&self, conversation_id: &str) -> Result<bool> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        let me = &state.account.as_ref().ok_or(Error::NotRegistered)?.account_id;
        let Ok(chat) = active_conversation(&state.conn, &id) else { return Ok(false) };
        if !enabled(&state.conn)? || crate::chats::check_can_send(&state.conn, &chat).is_err() {
            return Ok(false);
        }
        for member in chat_members(&Provider::new(&self.crypto, &state.conn), &id)? {
            if &member.identity.account_id != me && is_ready(&state.conn, &member.identity.account_id)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Calls the other person in a 1:1 chat, or starts a call in a group and
    /// rings everyone in it. If the chat has a call going, answers or joins
    /// that one. Returns the call's id.
    ///
    /// All in one go, which takes a few trips to the server. An app shows
    /// the call before those: [`Self::begin_call`], then [`Self::place_call`].
    pub fn start_call(&self, conversation_id: &str, video: bool) -> Result<String> {
        self.chat_id(conversation_id)?;
        // Something may have come in that we haven't seen.
        self.settle();
        let id = self.begin(conversation_id, video, true)?;
        self.place_call(&id)
    }

    /// The first half of starting a call: what can be done on this device,
    /// so in no time. The call shows as `Calling`, and nobody else knows of
    /// it until [`Self::place_call`]; ended before that, it leaves no trace.
    /// If the chat has a call going, answers or joins that one instead.
    /// Returns the call's id.
    pub fn begin_call(&self, conversation_id: &str, video: bool) -> Result<String> {
        self.begin(conversation_id, video, false)
    }

    /// With `look`, one that others are in is first seen to be still going.
    fn begin(&self, conversation_id: &str, video: bool, look: bool) -> Result<String> {
        let chat_id = self.chat_id(conversation_id)?;
        let (chat, existing, busy) = {
            let state = self.lock()?;
            let chat = active_conversation(&state.conn, &chat_id)?;
            crate::chats::check_can_send(&state.conn, &chat)?;
            let calls = going(&state.conn)?;
            let busy = calls.iter().any(|c| c.state.busy() && c.conversation_id != chat_id);
            (chat, calls.into_iter().find(|c| c.conversation_id == chat_id), busy)
        };
        if busy {
            return Err(Error::InvalidInput("you're already on a call".into()));
        }
        if let Some(call) = existing {
            let id = hex::encode(&call.id);
            match call.state {
                CallState::Ringing if !call.is_group => self.answer_call(&id)?,
                CallState::Ringing => self.join_call(&id)?,
                CallState::Open if !look => self.join_call(&id)?,
                CallState::Open | CallState::Elsewhere => {
                    // Unless it's over and nobody was left to say so.
                    self.with_tx(|ctx| set_retry(ctx.conn, &call.id, 0))?;
                    self.settle();
                    match self.call(&id)?.state {
                        CallState::Ended => return self.begin_new(&chat, video),
                        CallState::Elsewhere => {
                            return Err(Error::InvalidInput("you're on this call on another device".into()));
                        }
                        _ => self.join_call(&id)?,
                    }
                }
                _ => {}
            }
            return Ok(id);
        }
        self.begin_new(&chat, video)
    }

    fn begin_new(&self, chat: &ConversationRow, video: bool) -> Result<String> {
        if !self.can_call(&hex::encode(&chat.id))? {
            let who = chat.peer_username.as_deref().unwrap_or("Nobody here");
            return Err(Error::InvalidInput(format!("{who} can't take calls until their app is updated")));
        }
        self.with_tx(|ctx| {
            // Two taps at once, or one of theirs came in this very moment.
            if let Some(other) = going(ctx.conn)?.into_iter().find(|c| c.state.busy()) {
                if other.conversation_id == chat.id {
                    return Ok(hex::encode(other.id));
                }
                return Err(Error::InvalidInput("you're already on a call".into()));
            }
            let call = CallRow {
                // Its group will go by this too.
                id: keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec(),
                conversation_id: chat.id.clone(),
                is_group: chat.kind == conversation_kind::GROUP,
                video,
                started_by: ctx.account.username.clone(),
                ours: true,
                state: CallState::Calling,
                silent: false,
                answered: false,
                end_reason: None,
                room: Vec::new(),
                ticket: Vec::new(),
                url: None,
                token: None,
                identity: None,
                created_at: ctx.now,
                since: ctx.now,
                answered_at: None,
                epoch_at: ctx.now,
                asked_at: None,
                room_lost_at: None,
                retry_at: 0,
                muted: false,
                camera: false,
            };
            save(ctx.conn, &call)?;
            Ok(hex::encode(call.id))
        })
    }

    /// The second half: puts a call through that [`Self::begin_call`] began.
    /// Returns the id of the call we're on, which is another one if the chat
    /// turned out to have one going. One that can't be put through is gone.
    /// If there was nothing left to put through, this only sends and fetches
    /// what's waiting. An app that sends by itself has it back once it rings
    /// there and we can connect.
    pub fn place_call(&self, call_id: &str) -> Result<String> {
        let id = parse_id(call_id)?;
        let begun = still_begun(&self.lock()?.conn, &id)?;
        if let Some(begun) = begun {
            if let Err(e) = self.put_through(&begun) {
                let wanted = self.with_tx(|ctx| match still_begun(ctx.conn, &id)? {
                    Some(mut call) => finish(ctx, &mut call, EndReason::Failed).map(|_| true),
                    None => Ok(false),
                })?;
                // Nobody waits for one we hung up on.
                if wanted {
                    return Err(e);
                }
            }
            // The media server lets us in while it goes out to them.
            std::thread::scope(|s| {
                s.spawn(|| self.send_quietly(What::CallsOnly));
                if let Err(e) = self.tend_calls() {
                    log::warn!("getting into a call's room failed, will retry: {e}");
                }
            });
        }
        self.settle_unless_left();
        let state = self.lock()?;
        let ours = call(&state.conn, &id)?;
        // Theirs crossed ours, or was there before it.
        let replaced = ours.filter(|c| c.end_reason == Some(EndReason::Replaced));
        let kept = match replaced {
            Some(ours) => going(&state.conn)?
                .into_iter()
                .find(|c| c.conversation_id == ours.conversation_id && c.state.busy())
                .map(|c| hex::encode(&c.id)),
            None => None,
        };
        Ok(kept.unwrap_or_else(|| call_id.to_string()))
    }

    fn put_through(&self, begun: &CallRow) -> Result<()> {
        let peer = {
            let state = self.lock()?;
            let chat = store::resolve_merged(&state.conn, &begun.conversation_id)?;
            active_conversation(&state.conn, &chat)?.peer_username.filter(|_| !begun.is_group)
        };
        // Each of these is a trip to the server, and none needs another's
        // answer. The last is for a call in this chat we haven't heard of.
        let (invitees, room) = std::thread::scope(|s| {
            let invitees = s.spawn(|| match &peer {
                Some(peer) => twice(|| self.invitees(peer)).map_err(|e| match e {
                    Error::NoKeyPackages(who) => Error::InvalidInput(cant_be_called(&who)),
                    e => e,
                }),
                None => Ok(Vec::new()),
            });
            let news = s.spawn(|| self.sync_once(0, !self.leaves_sending()));
            let room = twice(|| self.open_room());
            // Whatever it was, it's no reason not to call.
            let _ = news.join();
            (invitees.join(), room)
        });
        let invitees = invitees.map_err(|_| Error::Internal("looking someone up stopped".into()))??;
        let room = room.map_err(|e| match e {
            Error::Server { code, message, .. }
                if [
                    messenger_protocol::api::error_code::CALLS_OFF,
                    messenger_protocol::api::error_code::CALLS_UNAVAILABLE,
                    messenger_protocol::api::error_code::QUOTA,
                ]
                .contains(&code.as_str()) =>
            {
                Error::InvalidInput(message)
            }
            e => e,
        })?;
        self.with_tx(|ctx| {
            // We hung up meanwhile, or theirs came in.
            let Some(mut call) = still_begun(ctx.conn, &begun.id)? else { return Ok(()) };
            let chat = active_conversation(ctx.conn, &store::resolve_merged(ctx.conn, &call.conversation_id)?)?;
            let mut group_state = group_ops::create_group_as(
                &call.id,
                ctx.provider,
                ctx.signer,
                &ctx.account.account_id,
                &ctx.account.username,
                ctx.account.device.as_ref(),
                &GroupMeta { kind: Kind::Call as i32, chat: chat.id.clone(), ..GroupMeta::default() },
            )?;
            let mut welcome = Vec::new();
            if !call.is_group {
                // Only devices that are in the chat, with the account key we
                // know: the server can't slip one of its own in.
                let members = chat_members(ctx.provider, &chat.id)?;
                let packages = invitees
                    .iter()
                    .filter(|i| {
                        members.iter().any(|m| m.signature_key == i.device_key() && m.account_key() == i.identity_key)
                    })
                    .map(|i| {
                        let package = group_ops::check_key_package(
                            ctx.provider.crypto_ref(),
                            &i.key_package,
                            &i.account_id,
                            &i.username,
                            &i.identity_key,
                            i.device_key(),
                        )?;
                        if package.leaf_node().signature_key().as_slice() != i.device_key() {
                            return Err(Error::Mls("a key package of another device".into()));
                        }
                        Ok(package)
                    })
                    .collect::<Result<Vec<_>>>()?;
                if packages.is_empty() {
                    return Err(Error::InvalidInput(cant_be_called(chat.peer_username.as_deref().unwrap_or("They"))));
                }
                // Nobody else is in the group yet, so this needs no ordering
                // by the server: only the Welcome goes out, in the offer.
                let (_, message, _) = group_state.add_members(ctx.provider, ctx.signer, &packages).map_err(mls)?;
                group_state.merge_pending_commit(ctx.provider).map_err(mls)?;
                welcome = message.tls_serialize_detached().map_err(mls)?;
            }
            keep_group(ctx, &group_state)?;
            // It rings from now on.
            call.conversation_id = chat.id.clone();
            (call.room, call.ticket) = (room.room.clone(), room.ticket.clone());
            (call.created_at, call.epoch_at) = (ctx.now, ctx.now);
            if call.is_group {
                call.answered_at = Some(ctx.now);
            }
            let state = if call.is_group { CallState::Active } else { CallState::Calling };
            enter(ctx, &mut call, state)?;
            if call.is_group {
                note(ctx, &call, if call.video { "You started a video call" } else { "You started a call" }, 0)?;
            }
            let offer = CallOffer {
                call_id: call.id.clone(),
                video: call.video,
                room: room.room,
                ticket: room.ticket,
                welcome,
            };
            let offer = Content { id: call.id.clone(), ..content(ctx, Body::CallOffer(offer))? };
            let row = queue_content(ctx, &chat, &offer, false)?;
            store::set_outbox_ring(ctx.conn, row)
        })
    }

    /// Runs `act` on a call that isn't over, then sends what that queued.
    fn on_call(&self, call_id: &str, act: impl FnOnce(&Ctx<'_>, &mut CallRow) -> Result<()>) -> Result<()> {
        let id = parse_id(call_id)?;
        self.with_tx(|ctx| {
            let mut call = call(ctx.conn, &id)?
                .filter(|c| c.state != CallState::Ended)
                .ok_or_else(|| Error::InvalidInput("that call is over".into()))?;
            act(ctx, &mut call)
        })?;
        self.settle_unless_left();
        Ok(())
    }

    /// Answers a 1:1 call that's ringing here. Our other devices stop.
    pub fn answer_call(&self, call_id: &str) -> Result<()> {
        self.on_call(call_id, |ctx, call| match call.state {
            CallState::Ringing if !call.is_group => answer(ctx, call),
            CallState::Ringing => ask_to_join(ctx, call),
            CallState::Active | CallState::Joining => Ok(()),
            _ => Err(Error::InvalidInput("that call isn't ringing here".into())),
        })
    }

    /// Joins a group's call. We're in it once its state is `Active`.
    pub fn join_call(&self, call_id: &str) -> Result<()> {
        self.on_call(call_id, |ctx, call| {
            if going(ctx.conn)?.iter().any(|c| c.state.busy() && c.id != call.id) {
                return Err(Error::InvalidInput("you're already on a call".into()));
            }
            match call.state {
                CallState::Ringing | CallState::Open if call.is_group => {
                    // Still being taken out from last time: start clean.
                    delete_group(ctx, &call.id)?;
                    ask_to_join(ctx, call)
                }
                CallState::Active | CallState::Joining => Ok(()),
                _ => Err(Error::InvalidInput("that call can't be joined".into())),
            }
        })
    }

    /// Says no to a call that's ringing: everywhere, for a 1:1 call; in a
    /// group it just stops ringing here.
    pub fn decline_call(&self, call_id: &str) -> Result<()> {
        self.on_call(call_id, |ctx, call| match call.state {
            CallState::Ringing if call.is_group => leave_here(ctx, call, CallState::Open),
            CallState::Ringing => {
                say_ended(ctx, call, Reason::Declined)?;
                finish(ctx, call, EndReason::Declined).map(|_| ())
            }
            _ => Err(Error::InvalidInput("that call isn't ringing here".into())),
        })
    }

    /// Hangs up: ends a 1:1 call, or leaves a group's. Also gives up on a
    /// call nobody has answered yet, and declines one that's ringing.
    pub fn end_call(&self, call_id: &str) -> Result<()> {
        self.on_call(call_id, |ctx, call| match call.state {
            CallState::Calling => give_up(ctx, call),
            CallState::Ringing if !call.is_group => {
                say_ended(ctx, call, Reason::Declined)?;
                finish(ctx, call, EndReason::Declined).map(|_| ())
            }
            CallState::Ringing | CallState::Joining => leave_here(ctx, call, CallState::Open),
            CallState::Active if !call.is_group => {
                say_ended(ctx, call, Reason::HungUp)?;
                finish(ctx, call, EndReason::HungUp).map(|_| ())
            }
            CallState::Active => {
                let Some((conv, group)) = group_of(ctx, call)? else {
                    return leave_here(ctx, call, CallState::Open);
                };
                // Anyone on their way out won't be there to take us out.
                let going: Vec<_> = group
                    .pending_proposals()
                    .filter_map(|p| match p.proposal() {
                        Proposal::Remove(remove) => Some(remove.removed()),
                        _ => None,
                    })
                    .collect();
                let own = group.own_leaf_index();
                if !group_ops::members(&group).iter().any(|m| m.index != own && !going.contains(&m.index)) {
                    say_ended(ctx, call, Reason::HungUp)?;
                    return finish(ctx, call, EndReason::HungUp).map(|_| ());
                }
                // Someone still in it takes us out; until then its group
                // stays, but the app gets no more keys.
                disconnect(ctx, call)?;
                call.retry_at = ctx.now + STATUS_EVERY;
                enter(ctx, call, CallState::Open)?;
                queue_leave(ctx, &conv)
            }
            _ => Err(Error::InvalidInput("you're not on that call".into())),
        })
    }

    /// Says whether this device's microphone is off and its camera on, for
    /// the others to see: the app says so each time either changes. A camera
    /// going on makes it a video call from then on.
    pub fn set_call_sending(&self, call_id: &str, muted: bool, camera: bool) -> Result<()> {
        self.on_call(call_id, |ctx, call| {
            if (call.muted, call.camera) == (muted, camera) {
                return Ok(());
            }
            (call.muted, call.camera) = (muted, camera);
            call.video |= camera;
            save(ctx.conn, call)?;
            announce(ctx, call)
        })
    }

    /// The media session saw one of the others' devices leave the room, or
    /// come back. One that stays away for 30 seconds is taken out of the call.
    pub fn set_call_person_present(&self, call_id: &str, identity: &str, present: bool) -> Result<()> {
        let id = parse_id(call_id)?;
        self.with_tx(|ctx| {
            let at = (!present).then_some(ctx.now);
            ctx.conn.execute(
                "UPDATE call_devices SET gone_at = CASE WHEN ?3 IS NULL THEN NULL ELSE COALESCE(gone_at, ?3) END \
                 WHERE call_id = ?1 AND identity = ?2",
                params![id, identity, at],
            )?;
            Ok(())
        })
    }

    /// The media session lost the room for good (LiveKit gave up
    /// reconnecting, or closed it). The call gets a way back in: to the same
    /// room if it's still open, otherwise to a new one for everyone.
    pub fn call_room_lost(&self, call_id: &str) -> Result<()> {
        self.on_call(call_id, |ctx, call| {
            if call.token.is_none() {
                return Ok(()); // on it already
            }
            (call.url, call.token, call.identity) = (None, None, None);
            call.retry_at = 0;
            save(ctx.conn, call)
        })
    }

    /// Ends calls the app was in when it stopped (it crashed, or was closed).
    /// Call it when the app starts, before syncing.
    pub fn end_interrupted_calls(&self) -> Result<()> {
        let calls: Vec<_> = going(&self.lock()?.conn)?.into_iter().filter(|c| c.state.busy()).collect();
        for call in calls {
            // One that's ringing may still be answered.
            if call.state != CallState::Ringing {
                self.end_call(&hex::encode(&call.id))?;
            }
        }
        Ok(())
    }

    /// Every call that isn't over, oldest first.
    pub fn calls(&self) -> Result<Vec<CallView>> {
        let state = self.lock()?;
        going(&state.conn)?.into_iter().map(|call| self.view(&state, call)).collect()
    }

    /// One call, also for a while after it ended.
    pub fn call(&self, call_id: &str) -> Result<CallView> {
        let id = parse_id(call_id)?;
        let state = self.lock()?;
        let call = call(&state.conn, &id)?.ok_or_else(|| Error::InvalidInput("no such call".into()))?;
        self.view(&state, call)
    }

    fn view(&self, state: &crate::client::State, call: CallRow) -> Result<CallView> {
        Ok(CallView {
            media: self.media(state, &call)?,
            id: hex::encode(&call.id),
            conversation_id: hex::encode(store::resolve_merged(&state.conn, &call.conversation_id)?),
            is_group: call.is_group,
            video: call.video,
            state: call.state,
            silent: call.silent,
            started_by: call.started_by,
            outgoing: call.ours,
            started_at_ms: call.created_at,
            answered_at_ms: call.answered_at,
            end_reason: call.end_reason,
        })
    }

    fn media(&self, state: &crate::client::State, call: &CallRow) -> Result<Option<CallMedia>> {
        let (Some(url), Some(token), Some(_)) = (&call.url, &call.token, &call.identity) else { return Ok(None) };
        let conn = &state.conn;
        // Asked to join: in the room, but without keys until we're brought in.
        if call_group(conn, &call.id)?.is_none() {
            return Ok(None);
        }
        let provider = Provider::new(&self.crypto, conn);
        let group = group_ops::load_group(&provider, &call.id)?;
        let secret = call_secret(&provider, &group, &call.room)?;
        let chat = chat_members(&provider, &call.conversation_id)?;
        let known = known_devices(conn, &call.id)?;
        let own = group.own_leaf_index();
        let (mut me, mut others) = (None, Vec::new());
        for member in group_ops::members(&group) {
            let Some(device) = known.iter().find(|d| d.key == member.signature_key) else { continue };
            let mine = member.index == own;
            // In the call but not in the chat: never shown, nor heard.
            if !mine && !in_chat(&chat, &member) {
                continue;
            }
            let blocked = !mine && store::is_blocked(conn, &member.identity.username)?;
            let person = CallPerson {
                identity: device.identity.clone(),
                username: member.identity.username,
                key: if blocked { Vec::new() } else { sender_key(&secret, member.index.u32())? },
                blocked,
                muted: device.muted,
                camera: device.camera,
            };
            if mine {
                me = Some(person);
            } else {
                others.push(person);
            }
        }
        let Some(me) = me else { return Ok(None) };
        Ok(Some(CallMedia {
            room: hex::encode(&call.room),
            url: url.clone(),
            token: token.clone(),
            key_index: (group.epoch().as_u64() % KEY_RING) as u32,
            me,
            others,
        }))
    }

    /// A code everyone in a call can read out: the same for everyone means
    /// everyone is in the same call, with the same keys. It changes with each
    /// change of keys (`epoch`).
    pub fn call_check(&self, call_id: &str) -> Result<ChatCheck> {
        let id = parse_id(call_id)?;
        let state = self.lock()?;
        let active = call(&state.conn, &id)?.is_some_and(|c| c.state == CallState::Active);
        if !active || call_group(&state.conn, &id)?.is_none() {
            return Err(Error::InvalidInput("you're not on that call".into()));
        }
        let provider = Provider::new(&self.crypto, &state.conn);
        Ok(ChatCheck::of(b"messenger call check v1", &group_ops::load_group(&provider, &id)?))
    }
}

// ---- media keys ----

/// The secret everyone in the call shares this epoch, for this room. As RFC
/// 9605 (SFrame, section 5.2) does for MLS, with labels of our own.
fn call_secret(provider: &Provider<'_>, group: &MlsGroup, room: &[u8]) -> Result<Vec<u8>> {
    group.export_secret(provider.crypto(), "messenger call v1", room, 32).map_err(mls)
}

/// The key one device's media is encrypted with, by its leaf.
fn sender_key(call_secret: &[u8], leaf: u32) -> Result<Vec<u8>> {
    let mut key = [0u8; 32];
    Hkdf::<Sha256>::from_prk(call_secret)
        .map_err(|_| Error::Internal("the call's secret is too short".into()))?
        .expand_multi_info(&[b"messenger call v1 sender", &leaf.to_be_bytes()], &mut key)
        .map_err(|_| Error::Internal("HKDF length".into()))?;
    Ok(key.to_vec())
}

impl ChatCheck {
    /// The code for a group's epoch, under a label for what it's a check of.
    pub(crate) fn of(label: &[u8], group: &MlsGroup) -> Self {
        let epoch = group.epoch().as_u64();
        let digest = Sha256::new()
            .chain_update(label)
            .chain_update(epoch.to_be_bytes())
            .chain_update(group.epoch_authenticator().as_slice())
            .finalize();
        let n = u64::from_be_bytes(digest[..8].try_into().expect("8 bytes")) % 10_000_000_000;
        Self { epoch, code: format!("{:05} {:05}", n / 100_000, n % 100_000) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Worked out apart from this code, as HMAC-SHA256(secret, label ‖ leaf ‖ 1).
    #[test]
    fn sender_keys_match_the_vectors() {
        let secret: Vec<u8> = (0..32).collect();
        for (leaf, key) in [
            (0, "166ea70fc100e5bb224e15e20d158726fad62da67cf47553c62862ce7ecade19"),
            (1, "498268381ccb7680ff78d9bbef82efce3f5a31a457003e6304822d2f540041f8"),
            (258, "581ed5e46ad7ee08a56a7bce7571fc82bd667fea7475eada5eb83b66fb2b24e3"),
        ] {
            assert_eq!(hex::encode(sender_key(&secret, leaf).unwrap()), key);
        }
    }

    /// Keys and tokens don't end up in logs.
    #[test]
    fn debug_output_has_no_secrets() {
        let me = CallPerson {
            identity: "x".into(),
            username: "alice".into(),
            key: vec![171; 32],
            blocked: false,
            muted: false,
            camera: false,
        };
        let media = CallMedia {
            room: "r".into(),
            url: "wss://x".into(),
            token: "hush".into(),
            key_index: 1,
            me: me.clone(),
            others: vec![me],
        };
        let text = format!("{media:?}");
        assert!(!text.contains("hush") && !text.contains("171"), "{text}");
    }

    #[test]
    fn states_and_reasons_keep_their_codes() {
        for (state, code) in CallState::ALL {
            assert_eq!((state.code(), CallState::from_code(code)), (code, state));
        }
        for (reason, code) in EndReason::ALL {
            assert_eq!((reason.code(), EndReason::from_code(code)), (code, reason));
        }
    }
}
