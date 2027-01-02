//! Messages we saved for ourselves, maybe with a time to be reminded of them.
//!
//! Saving one is a setting our own devices share (see settings.rs): which
//! message, in which chat, and when to remind us. What it says isn't in it. So
//! each device lists the ones whose message it has, as it reads now, and one
//! that's deleted leaves the list by itself.

use std::{cmp::Reverse, collections::HashMap};

use messenger_protocol::v1::{setting::Kind, Saved};
use prost::Message as _;
use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    client::{parse_id, Client, Ctx},
    disappearing,
    reminders::{self, Due, ReminderKind},
    settings, store,
    views::MessageView,
    Error, Result,
};

/// Most messages saved at a time.
pub const MAX_SAVED: usize = 1000;
/// The furthest ahead a reminder can be: a year.
pub const MAX_REMINDER_MS: i64 = 366 * 24 * 60 * 60 * 1000;

/// A message we saved.
#[derive(Debug, Clone)]
pub struct SavedMessage {
    pub conversation_id: String,
    /// Also says when to remind us of it, if at all.
    pub message: MessageView,
    pub saved_at_ms: i64,
}

/// What's noted about one whose message this device has.
pub(crate) struct Note {
    pub id: Vec<u8>,
    /// Its chat as it is now: a 1:1 chat may have gone on as another.
    pub chat: Vec<u8>,
    pub saved_at: i64,
    pub remind_at: Option<i64>,
}

impl Note {
    fn read(conn: &Connection, id: Vec<u8>, saved: Saved) -> Result<Option<Self>> {
        let chat = store::gone_on_as(conn, &saved.conversation_id)?;
        if refusal(conn, &chat, &id)?.is_some() {
            return Ok(None);
        }
        let remind_at = (saved.remind_at_ms != 0).then_some(saved.remind_at_ms);
        Ok(Some(Self { id, chat, saved_at: saved.saved_at_ms, remind_at }))
    }
}

/// Why a message can't be saved, or be saved any more.
fn refusal(conn: &Connection, chat: &[u8], id: &[u8]) -> Result<Option<&'static str>> {
    let found: Option<(bool, bool, bool)> = conn
        .prepare_cached("SELECT system, deleted, vanish FROM messages WHERE conversation_id = ?1 AND content_id = ?2")?
        .query_row(params![chat, id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    Ok(match found {
        _ if disappearing::has_gone(conn, chat, id)? => Some(disappearing::GONE),
        None => Some("no such message"),
        Some((true, ..)) => Some("only what someone said can be saved"),
        Some((_, true, _)) => Some("that message was deleted"),
        Some((.., true)) => Some("in vanish mode nothing is kept, so a message can't be saved"),
        Some(_) => None,
    })
}

/// Everything saved that this device has, in no order.
fn all(conn: &Connection, wanted: impl Fn(&Saved) -> bool) -> Result<Vec<Note>> {
    let mut notes = Vec::new();
    for (id, value) in settings::all(conn, Kind::Saved)? {
        if let Some(saved) = Saved::decode(value.as_slice()).ok().filter(&wanted) {
            notes.extend(Note::read(conn, id, saved)?);
        }
    }
    Ok(notes)
}

/// What's noted about a message of a chat, if it's saved.
pub(crate) fn of(conn: &Connection, chat: &[u8], id: &[u8]) -> Result<Option<Note>> {
    let value = settings::get(conn, Kind::Saved, id)?;
    if value.is_empty() {
        return Ok(None);
    }
    let Ok(saved) = Saved::decode(value.as_slice()) else { return Ok(None) };
    Ok(Note::read(conn, id.to_vec(), saved)?.filter(|note| note.chat == chat))
}

/// What's noted about those of a page's messages (see [`store::page_of`]) that
/// are saved.
pub(crate) fn on_page(conn: &Connection, chat: &[u8], page: &str) -> Result<HashMap<Vec<u8>, Note>> {
    let mut notes = HashMap::new();
    for (id, value) in settings::on_page(conn, Kind::Saved, page)? {
        let Ok(saved) = Saved::decode(value.as_slice()) else { continue };
        if let Some(note) = Note::read(conn, id.clone(), saved)?.filter(|note| note.chat == chat) {
            notes.insert(id, note);
        }
    }
    Ok(notes)
}

/// A message was deleted for everyone. Each of our devices sees that for
/// itself.
pub(crate) fn deleted(ctx: &Ctx<'_>, chat: &[u8], id: &[u8]) -> Result<()> {
    let value = settings::get(ctx.conn, Kind::Saved, id)?;
    let saved = Saved::decode(value.as_slice()).unwrap_or_default();
    if !value.is_empty() && store::gone_on_as(ctx.conn, &saved.conversation_id)? == chat {
        settings::unset_here(ctx, Kind::Saved, id)?;
    }
    Ok(())
}

/// Messages disappeared: those we saved leave the list. Each of our devices
/// sees that for itself, as its own copy goes.
pub(crate) fn went(ctx: &Ctx<'_>) -> Result<()> {
    for (id, value) in settings::all(ctx.conn, Kind::Saved)? {
        let Ok(saved) = Saved::decode(value.as_slice()) else { continue };
        if disappearing::has_gone(ctx.conn, &store::gone_on_as(ctx.conn, &saved.conversation_id)?, &id)? {
            settings::unset_here(ctx, Kind::Saved, &id)?;
        }
    }
    Ok(())
}

/// The reminders there are, whether their time has come or not.
pub(crate) fn reminders(conn: &Connection) -> Result<Vec<Due>> {
    let due = |note: Note| {
        let at = note.remind_at?;
        Some(Due { kind: ReminderKind::Saved, at, chat: note.chat, message: note.id, waiting: None })
    };
    Ok(all(conn, |saved| saved.remind_at_ms != 0)?.into_iter().filter_map(due).collect())
}

impl Client {
    /// Saves a message for ourselves, on all our devices, and reminds us of
    /// it at `remind_at_ms`. For one that's saved already it changes, or with
    /// `None` drops, the reminder.
    pub fn save_message(&self, conversation_id: &str, message_id: &str, remind_at_ms: Option<i64>) -> Result<()> {
        let chat = self.chat_id(conversation_id)?;
        let id = parse_id(message_id)?;
        self.change_setting(|ctx| {
            let refuse = |why: &str| Err(Error::InvalidInput(why.into()));
            if let Some(why) = refusal(ctx.conn, &chat, &id)? {
                return refuse(why);
            }
            if let Some(at) = remind_at_ms {
                if at <= ctx.now {
                    return refuse("pick a time that's still to come");
                }
                if at - ctx.now > MAX_REMINDER_MS {
                    return refuse("a reminder can be a year away at most");
                }
                if disappearing::goes_at(ctx.conn, &chat, &id)?.is_some_and(|goes| at >= goes) {
                    return refuse("that message will have disappeared by then");
                }
                reminders::since(ctx)?;
            }
            let was = of(ctx.conn, &chat, &id)?;
            if was.is_none() && all(ctx.conn, |_| true)?.len() >= MAX_SAVED {
                return refuse("too many messages are saved already");
            }
            let saved = Saved {
                conversation_id: chat.clone(),
                saved_at_ms: was.map_or(ctx.now, |note| note.saved_at),
                remind_at_ms: remind_at_ms.unwrap_or(0),
            };
            settings::set(ctx, Kind::Saved, &id, &saved.encode_to_vec())
        })
    }

    /// Takes a message off what we saved, on all our devices. Its reminder is
    /// done with too.
    pub fn unsave_message(&self, message_id: &str) -> Result<()> {
        let id = parse_id(message_id)?;
        self.change_setting(|ctx| settings::set(ctx, Kind::Saved, &id, &[]))
    }

    /// The messages we saved, in one chat, or in all of them but locked ones:
    /// first those whose reminder has come, the latest on top, and then the
    /// rest, the last one saved on top.
    pub fn saved_messages(&self, conversation_id: Option<&str>) -> Result<Vec<SavedMessage>> {
        let only = conversation_id.map(|c| self.chat_id(c)).transpose()?;
        let (now, notes) = self.with_tx(|ctx| Ok((ctx.now, all(ctx.conn, |_| true)?)))?;
        let mut chats: HashMap<Vec<u8>, HashMap<String, i64>> = HashMap::new();
        for note in notes {
            chats.entry(note.chat).or_default().insert(hex::encode(note.id), note.saved_at);
        }
        let mut out = Vec::new();
        for (chat, saved) in chats {
            let prefs = store::conversation_prefs(&self.lock()?.conn, &chat)?;
            if only.as_ref().map_or(prefs.locked || prefs.hidden, |only| *only != chat) {
                continue;
            }
            let conversation_id = hex::encode(chat);
            let ids: Vec<&str> = saved.keys().map(String::as_str).collect();
            for message in self.messages_by_id(&conversation_id, &ids)? {
                let saved_at_ms = saved.get(&message.id).copied().unwrap_or_default();
                out.push(SavedMessage { conversation_id: conversation_id.clone(), message, saved_at_ms });
            }
        }
        out.sort_by_cached_key(|s| {
            let come = s.message.remind_at_ms.filter(|at| *at <= now);
            (Reverse(come), Reverse(s.saved_at_ms), s.message.id.clone())
        });
        Ok(out)
    }
}
