//! Messages that go out later.
//!
//! The server can't hold one for us: a message is sealed for the chat as it is
//! at that moment, and by its time the chat may have changed. So our own
//! devices hold it, as one of the settings they share (see settings.rs), with
//! the id it'll have already chosen. At its time each of them that's running
//! sends it, unless it has come in from another by then. The one it was
//! written on goes first, and the others give it a little time. If two send it
//! all the same, it has the same id, so everyone in the chat keeps the one that
//! got there first.
//!
//! One that's more than an hour late waits for us to say so: none of our
//! devices was there to send it, and what it says may not hold any more. So
//! does one that was written before the other person's safety number changed.

use std::collections::HashMap;

use messenger_protocol::{
    v1::{setting::Kind, Later, Text},
    CONTENT_ID_LEN,
};
use prost::Message as _;
use rusqlite::Connection;

use crate::{
    chats::check_can_send,
    client::{active_conversation, check_text, leaving, parse_id, send_in, Client, Ctx},
    formatting::{self, TextBlock},
    links, mentions,
    mls::{self as group_ops},
    polls::{self, PollView},
    previews,
    reminders::{self, Due, ReminderKind},
    rules::{self, Act},
    settings,
    store::{self, ConversationRow},
    sync,
    views::{quoted, ReplyPreview},
    Error, Result,
};

/// Most messages waiting at a time, in all chats.
pub const MAX_LATER: usize = 100;
/// The furthest ahead one can go: a year.
pub const MAX_LATER_MS: i64 = 366 * 24 * 60 * 60 * 1000;
/// Later than this after its time, it doesn't go by itself any more.
const TOO_LATE_MS: i64 = 60 * 60 * 1000;
/// How long each of our devices gives the one before it.
const TURN_MS: i64 = 20 * 1000;
/// How long a fetch waits when one is due already. Not nothing, so that one
/// that couldn't go wouldn't have us ask the server over and over.
const SOON_MS: i64 = 500;

/// A message that waits for its time.
#[derive(Debug, Clone)]
pub struct LaterMessage {
    /// The id it'll have once it's sent.
    pub id: String,
    pub conversation_id: String,
    pub send_at_ms: i64,
    /// As it was typed, and how to draw it (see `MessageView`).
    pub text: String,
    pub blocks: Vec<TextBlock>,
    /// Set for a poll, to show instead of its text.
    pub poll: Option<PollView>,
    pub reply_to: Option<ReplyPreview>,
    /// It goes in the thread under this message.
    pub thread_root: Option<String>,
    pub also_in_chat: bool,
    pub silent: bool,
    /// Why it doesn't go by itself, when something's in the way.
    pub problem: Option<LaterProblem>,
    /// Whether it goes if we say so now (`send_later_now`).
    pub can_send: bool,
}

/// What keeps a message from going out at its time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaterProblem {
    /// None of our devices was on at its time, or for an hour after it.
    Late,
    /// The other person's safety number has changed since it was written.
    NewSafetyNumber,
    /// We blocked the other person.
    Blocked,
    /// Only admins may send messages in the chat now.
    OnlyAdmins,
    /// This device was away too long to follow the chat any more.
    FellBehind,
    /// The chat has ended, or we're not in it any more.
    Ended,
}

impl LaterProblem {
    /// Whether it's only for us to say that it goes.
    fn ours_to_say(self) -> bool {
        matches!(self, Self::Late | Self::NewSafetyNumber)
    }
}

/// One that waits, as this device has it.
struct Waiting {
    id: Vec<u8>,
    /// Its chat as it is now: a 1:1 chat may have gone on as another.
    chat: Vec<u8>,
    at: i64,
    text: Text,
    /// The device that goes first.
    device: Vec<u8>,
    /// In a 1:1 chat, whom it was written for.
    peer_key: Vec<u8>,
}

impl Waiting {
    /// `None` if it has gone out: from here, or it came in from another of
    /// our devices.
    fn read(conn: &Connection, id: Vec<u8>, value: &[u8]) -> Result<Option<Self>> {
        let Ok(later) = Later::decode(value) else { return Ok(None) };
        let Some(text) = later.text else { return Ok(None) };
        let chat = store::gone_on_as(conn, &later.conversation_id)?;
        if id.len() != CONTENT_ID_LEN || store::has_message(conn, &chat, &id)? {
            return Ok(None);
        }
        Ok(Some(Self { id, chat, at: later.send_at_ms, text, device: later.device_id, peer_key: later.peer_key }))
    }

    /// What's in its way for us (`me`), as things stood at `now`: the last
    /// time this device had caught up. Until it has, others may have sent what
    /// looks late here.
    fn problem(&self, conn: &Connection, me: &[u8], now: i64) -> Result<Option<LaterProblem>> {
        let Some(conv) = store::conversation(conn, &self.chat)? else { return Ok(Some(LaterProblem::Ended)) };
        let peer_key = store::peer_key(conn, &conv.id)?;
        Ok(Some(if store::fell_behind(conn, &conv.id)? {
            LaterProblem::FellBehind
        } else if !conv.active || leaving(conn, &conv.id)? {
            LaterProblem::Ended
        } else if check_can_send(conn, &conv).is_err() {
            LaterProblem::Blocked
        } else if !self.text.in_thread && !rules::of(conn, &conv.id)?.may_post(me) {
            LaterProblem::OnlyAdmins
        } else if !self.peer_key.is_empty() && peer_key.is_some_and(|now| now != self.peer_key) {
            LaterProblem::NewSafetyNumber
        } else if self.at.saturating_add(TOO_LATE_MS) < now {
            LaterProblem::Late
        } else {
            return Ok(None);
        }))
    }
}

/// Whether anything might be waiting. Quick, for asking at every sync.
fn any(conn: &Connection) -> Result<bool> {
    Ok(!settings::items(conn, Kind::Later)?.is_empty())
}

/// Everything that waits, the next one first.
fn all(conn: &Connection) -> Result<Vec<Waiting>> {
    let mut waiting = Vec::new();
    for (id, value) in settings::all(conn, Kind::Later)? {
        waiting.extend(Waiting::read(conn, id, &value)?);
    }
    waiting.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    Ok(waiting)
}

fn one(conn: &Connection, id: &[u8]) -> Result<Waiting> {
    let value = settings::get(conn, Kind::Later, id)?;
    Waiting::read(conn, id.to_vec(), &value)?
        .ok_or_else(|| Error::InvalidInput("that message isn't waiting any more".into()))
}

/// Puts a message aside until `at_ms`, here and on our other devices.
fn put(ctx: &Ctx<'_>, chat: &[u8], id: &[u8], text: Text, at_ms: i64) -> Result<bool> {
    if at_ms <= ctx.now {
        return Err(Error::InvalidInput("pick a time that's still to come".into()));
    }
    if at_ms - ctx.now > MAX_LATER_MS {
        return Err(Error::InvalidInput("a message can wait for a year at most".into()));
    }
    let later = Later {
        conversation_id: chat.to_vec(),
        send_at_ms: at_ms,
        text: Some(text),
        device_id: ctx.account.device_id().to_vec(),
        // Whoever changes one knows the safety number of now.
        peer_key: store::peer_key(ctx.conn, chat)?.unwrap_or_default(),
    };
    reminders::since(ctx)?;
    settings::set(ctx, Kind::Later, id, &later.encode_to_vec())
}

/// A new message is to go out at `at_ms`.
pub(crate) fn keep(ctx: &Ctx<'_>, conv: &ConversationRow, id: &[u8], text: Text, at_ms: i64) -> Result<()> {
    let refuse = |why: &str| Err(Error::InvalidInput(why.into()));
    if ctx.is_connector() {
        return refuse("a connector can't send messages later");
    }
    if store::is_vanish(ctx.conn, &conv.id)? {
        return refuse("in vanish mode nothing is kept, so a message can't wait here");
    }
    if all(ctx.conn)?.len() >= MAX_LATER {
        return refuse("too many messages are waiting already");
    }
    put(ctx, &conv.id, id, text, at_ms).map(|_| ())
}

/// The server has a message: if it was one that waited, our other devices
/// needn't send it.
pub(crate) fn sent(ctx: &Ctx<'_>, id: &[u8]) -> Result<()> {
    settings::set(ctx, Kind::Later, id, &[]).map(|_| ())
}

/// A message of ours came in from another of our devices. Each of them sees
/// that for itself.
pub(crate) fn came(ctx: &Ctx<'_>, id: &[u8]) -> Result<()> {
    settings::unset_here(ctx, Kind::Later, id)
}

/// A chat is being deleted, and what waits in it goes too. Returns whether
/// there's something to tell our other devices.
pub(crate) fn drop_with(ctx: &Ctx<'_>, chat: &[u8]) -> Result<bool> {
    let waiting = all(ctx.conn)?.into_iter().filter(|w| w.chat == chat);
    let changes: Vec<_> = waiting.map(|w| (Kind::Later, w.id, Vec::new())).collect();
    settings::set_all(ctx, &changes)
}

/// How many wait in each chat, and whether something's in the way of any.
pub(crate) fn by_chat(conn: &Connection, me: &[u8], now: i64) -> Result<HashMap<Vec<u8>, (u32, bool)>> {
    let mut chats: HashMap<Vec<u8>, (u32, bool)> = HashMap::new();
    for waiting in all(conn)? {
        let stuck = waiting.problem(conn, me, now)?.is_some();
        let chat = chats.entry(waiting.chat).or_default();
        *chat = (chat.0 + 1, chat.1 || stuck);
    }
    Ok(chats)
}

/// What to tell us about those that wait: when one couldn't go, or, on a
/// device that can't wake up to send it, that it's ready once our others have
/// had their turn.
pub(crate) fn to_tell(ctx: &Ctx<'_>, caught_up_at: i64, wakes_up: bool) -> Result<Vec<Due>> {
    if !any(ctx.conn)? {
        return Ok(Vec::new());
    }
    let turns = our_devices(ctx)?.len().max(1) as i64 * TURN_MS;
    let mut out = Vec::new();
    for waiting in all(ctx.conn)? {
        let (kind, at) = match waiting.problem(ctx.conn, &ctx.account.account_id, caught_up_at)? {
            // For an hour it could still have gone.
            Some(LaterProblem::Late) => (ReminderKind::NotSent, waiting.at.saturating_add(TOO_LATE_MS)),
            Some(_) => (ReminderKind::NotSent, waiting.at),
            None if wakes_up => continue,
            None => (ReminderKind::ReadyToSend, waiting.at.saturating_add(turns)),
        };
        out.push(Due { kind, at, chat: waiting.chat, message: waiting.id, waiting: Some(waiting.text) });
    }
    Ok(out)
}

/// When this device's turn to send one comes next.
pub(crate) fn next_turn(ctx: &Ctx<'_>) -> Result<Option<i64>> {
    Ok(if any(ctx.conn)? { due(ctx, i64::MAX)?.1 } else { None })
}

/// Our devices' ids, in an order that's the same on each of them. Empty when
/// this is the only one.
fn our_devices(ctx: &Ctx<'_>) -> Result<Vec<Vec<u8>>> {
    let Some(group) = sync::device_group(ctx)? else { return Ok(Vec::new()) };
    let group = group_ops::load_group(ctx.provider, &group.id)?;
    let mut ids: Vec<Vec<u8>> = group_ops::members(&group).into_iter().map(|m| m.identity.device_id).collect();
    ids.sort();
    Ok(ids)
}

/// How long after a message's time it's our turn to send it: at once on the
/// device it was written on, and then one after another.
fn our_turn(devices: &[Vec<u8>], first: &[u8], me: &[u8]) -> i64 {
    if first == me {
        return 0;
    }
    let before = devices.iter().filter(|d| d.as_slice() != first && d.as_slice() < me).count();
    (before as i64 + 1) * TURN_MS
}

impl Client {
    /// The messages that wait for their time, the next one first: in one chat,
    /// or in all of them but locked ones.
    pub fn later_messages(&self, conversation_id: Option<&str>) -> Result<Vec<LaterMessage>> {
        let only = conversation_id.map(|c| self.chat_id(c)).transpose()?;
        if !any(&self.lock()?.conn)? {
            return Ok(Vec::new());
        }
        let caught_up_at = self.caught_up_at();
        self.with_tx(|ctx| {
            let mut out = Vec::new();
            for waiting in all(ctx.conn)? {
                let Some(conv) = store::conversation(ctx.conn, &waiting.chat)? else { continue };
                let prefs = store::conversation_prefs(ctx.conn, &conv.id)?;
                if only.as_ref().map_or(prefs.locked || prefs.hidden, |only| *only != conv.id) {
                    continue;
                }
                let problem = waiting.problem(ctx.conn, &ctx.account.account_id, caught_up_at)?;
                let Waiting { id, at, text, .. } = waiting;
                let found = mentions::in_our_text(ctx, &conv, &text.text)?;
                let parts = |part: &str| {
                    let special = mentions::special(part, &found, &links::find(part), &ctx.account.account_id, true);
                    formatting::blocks(part, &special)
                };
                let quote = |id: &[u8]| quoted(ctx.conn, &conv.id, id);
                out.push(LaterMessage {
                    id: hex::encode(&id),
                    conversation_id: hex::encode(&conv.id),
                    send_at_ms: at,
                    blocks: parts(&text.text),
                    poll: polls::unasked(&text, || parts(polls::asks(&text.text))),
                    // In a thread it's under what it answers.
                    reply_to: if text.reply_to.is_empty() || text.in_thread {
                        None
                    } else {
                        Some(quote(&text.reply_to)?)
                    },
                    thread_root: text.in_thread.then(|| hex::encode(&text.reply_to)),
                    also_in_chat: text.also_in_chat,
                    silent: text.silent,
                    text: text.text,
                    problem,
                    can_send: problem.is_none_or(LaterProblem::ours_to_say),
                });
            }
            Ok(out)
        })
    }

    /// Changes what a waiting message says, or when it goes.
    pub fn change_later(&self, message_id: &str, text: Option<&str>, at_ms: Option<i64>) -> Result<()> {
        let id = parse_id(message_id)?;
        self.change_setting(|ctx| {
            let mut waiting = one(ctx.conn, &id)?;
            if let Some(text) = text {
                if waiting.text.poll.is_some() {
                    return Err(Error::InvalidInput("a poll can't be edited".into()));
                }
                waiting.text.text = check_text(text)?.to_string();
                waiting.text.preview = waiting.text.preview.and_then(|p| previews::fit(&waiting.text.text, &p));
            }
            put(ctx, &waiting.chat, &id, waiting.text, at_ms.unwrap_or(waiting.at))
        })
    }

    /// Sends a waiting message now.
    pub fn send_later_now(&self, message_id: &str) -> Result<()> {
        let id = parse_id(message_id)?;
        self.with_tx(|ctx| go(ctx, one(ctx.conn, &id)?).map(|_| ()))?;
        self.send_unless_left();
        Ok(())
    }

    /// Drops a waiting message.
    pub fn cancel_later(&self, message_id: &str) -> Result<()> {
        let id = parse_id(message_id)?;
        self.change_setting(|ctx| {
            one(ctx.conn, &id)?;
            settings::set(ctx, Kind::Later, &id, &[])
        })
    }

    /// Sends the messages whose time has come. Only for a device that has
    /// caught up: another may have sent them. Returns the chats they went to.
    pub(crate) fn send_due(&self) -> Result<Vec<Vec<u8>>> {
        let mut sent = Vec::new();
        if !any(&self.lock()?.conn)? {
            return Ok(sent);
        }
        let due = self.with_tx(|ctx| due(ctx, 0))?.0;
        for id in due {
            // Each by itself, so that one can't hold up the rest. In the
            // meantime it may have gone, or been put off.
            let went = self.with_tx(|ctx| match one(ctx.conn, &id) {
                Ok(waiting) if waiting.at <= ctx.now => go(ctx, waiting).map(Some),
                Ok(_) | Err(Error::InvalidInput(_)) => Ok(None),
                Err(e) => Err(e),
            });
            match went {
                Ok(chat) => sent.extend(chat),
                Err(e) => log::warn!("a message that was due didn't go, will retry: {e}"),
            }
        }
        Ok(sent)
    }

    /// How long a fetch may wait before a message is due.
    pub(crate) fn wait_for_later(&self, wait_ms: u32) -> Result<u32> {
        if wait_ms == 0 || !any(&self.lock()?.conn)? {
            return Ok(wait_ms);
        }
        let next = self.with_tx(|ctx| {
            let (now, next) = due(ctx, i64::from(wait_ms))?;
            Ok(if now.is_empty() { next.map(|at| at - ctx.now) } else { Some(SOON_MS) })
        })?;
        Ok(next.map_or(wait_ms, |ms| ms.clamp(1, i64::from(wait_ms)) as u32))
    }
}

/// The messages this device is to send by now, and when the next one after
/// that is due, if that's within `ahead` ms.
fn due(ctx: &Ctx<'_>, ahead: i64) -> Result<(Vec<Vec<u8>>, Option<i64>)> {
    let mut soon = all(ctx.conn)?;
    soon.retain(|w| w.at <= ctx.now.saturating_add(ahead));
    if soon.is_empty() {
        return Ok((Vec::new(), None));
    }
    let devices = our_devices(ctx)?;
    let mut now = Vec::new();
    let mut next: Option<i64> = None;
    for waiting in soon {
        if waiting.problem(ctx.conn, &ctx.account.account_id, ctx.now)?.is_some() {
            continue;
        }
        let at = waiting.at.saturating_add(our_turn(&devices, &waiting.device, ctx.account.device_id()));
        if at <= ctx.now {
            now.push(waiting.id);
        } else {
            next = Some(next.map_or(at, |next| next.min(at)));
        }
    }
    Ok((now, next))
}

/// Sends one: from here on it's like any other message of ours. Our other
/// devices keep theirs until the server has it, or they see it come in, in
/// case this one can't get through. Returns its chat.
fn go(ctx: &Ctx<'_>, waiting: Waiting) -> Result<Vec<u8>> {
    let conv = active_conversation(ctx.conn, &waiting.chat)?;
    check_can_send(ctx.conn, &conv)?;
    if !waiting.text.in_thread {
        rules::check(ctx, &conv.id, Act::Post)?;
    }
    send_in(ctx, &conv, &waiting.id, waiting.text)?;
    Ok(conv.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever wrote it goes first, and no two of the others at once.
    #[test]
    fn each_device_has_its_turn() {
        // Our first device has no id.
        let devices: Vec<Vec<u8>> = vec![vec![], vec![1], vec![2], vec![3]];
        for first in &devices {
            let mut turns: Vec<i64> = devices.iter().map(|me| our_turn(&devices, first, me)).collect();
            assert_eq!(our_turn(&devices, first, first), 0);
            turns.sort();
            assert_eq!(turns, [0, TURN_MS, 2 * TURN_MS, 3 * TURN_MS]);
        }
        // Written on a device that's gone since, or before there were others.
        assert_eq!(our_turn(&devices, &[9], &[]), TURN_MS);
        assert_eq!(our_turn(&[], &[9], &[]), TURN_MS);
        assert_eq!(our_turn(&[], &[], &[]), 0);
    }
}
