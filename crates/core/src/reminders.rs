//! What a device tells us at a time of its own: reminders of messages we
//! saved, and messages of ours that wait and couldn't go out by themselves.
//!
//! Devices differ. An Android phone wakes up when the time has come, and shows
//! a notification then. An iPhone can't: its app gives the system what's to be
//! shown ahead of time. So an app says which ones it has, on the screen or
//! with the system, and hears which to add or replace, and which to take back:
//! done with on another device, say, or their message deleted.
//!
//! Each rings once on each device. The ones that did, or that the system was
//! given, are noted, since we may have swiped one away without being done with
//! it.

use std::collections::{HashMap, HashSet};

use messenger_protocol::v1::Text;
use rusqlite::{params, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::{
    client::{meta_key, Client, Ctx},
    formatting, later,
    location::display_title,
    names::Names,
    polls, saved,
    store::{self, conversation_kind},
    views::quoted,
    Result,
};

/// Something to show at a time.
#[derive(Debug, Clone)]
pub struct Reminder {
    /// Stays the same for as long as it's about this message at this time.
    pub id: String,
    pub kind: ReminderKind,
    /// When to show it: at once if that has passed.
    pub at_ms: i64,
    pub conversation_id: String,
    pub message_id: String,
    /// Its chat is locked: only say that there's something. What follows is
    /// empty then.
    pub locked: bool,
    /// The message is in the thread under this one.
    pub thread_root: Option<String>,
    /// The other person in a 1:1 chat, by the name they go by, or the group's
    /// name.
    pub title: String,
    pub is_group: bool,
    /// Who wrote the message, unless it's one of ours that waits.
    pub sender_name: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReminderKind {
    /// Of a message we saved.
    Saved,
    /// A message of ours goes out once the app is opened: this device can't
    /// wake up to send it, and none of our others has.
    ReadyToSend,
    /// A message of ours didn't go out, and waits for us to see to it.
    NotSent,
}

/// What an app is to do about its reminders.
#[derive(Debug, Clone, Default)]
pub struct ReminderChanges {
    /// To show at their time, in place of the one with the same id if there
    /// is one.
    pub show: Vec<Reminder>,
    /// To take back, shown or not: their ids.
    pub withdraw: Vec<String>,
    /// For a device that wakes up by itself: when to sync and ask again.
    pub next_at_ms: Option<i64>,
}

/// One there is, wherever it has been shown.
pub(crate) struct Due {
    pub kind: ReminderKind,
    pub at: i64,
    pub chat: Vec<u8>,
    pub message: Vec<u8>,
    /// Of a message of ours that waits: what it says.
    pub waiting: Option<Text>,
}

impl Due {
    fn id(&self) -> String {
        let kind = match self.kind {
            ReminderKind::Saved => "saved",
            ReminderKind::ReadyToSend => "ready",
            ReminderKind::NotSent => "unsent",
        };
        format!("reminder-{kind}-{}-{}", hex::encode(&self.message), self.at)
    }
}

/// Since when this device rings. What came before that rang on our others:
/// one that was just linked needn't go through it all again.
pub(crate) fn since(ctx: &Ctx<'_>) -> Result<i64> {
    match store::meta_get_u64(ctx.conn, meta_key::RINGS_SINCE)? {
        0 => {
            store::meta_set_u64(ctx.conn, meta_key::RINGS_SINCE, ctx.now.max(1) as u64)?;
            Ok(ctx.now)
        }
        at => Ok(at as i64),
    }
}

/// `None` if there's nowhere to show it any more.
fn reminder(ctx: &Ctx<'_>, names: &Names, due: Due) -> Result<Option<Reminder>> {
    let Some(conv) = store::conversation(ctx.conn, &due.chat)? else { return Ok(None) };
    let prefs = store::conversation_prefs(ctx.conn, &conv.id)?;
    if prefs.hidden {
        return Ok(None);
    }
    let mut reminder = Reminder {
        id: due.id(),
        kind: due.kind,
        at_ms: due.at,
        conversation_id: hex::encode(&conv.id),
        message_id: hex::encode(&due.message),
        locked: prefs.locked,
        thread_root: None,
        title: String::new(),
        is_group: false,
        sender_name: String::new(),
        text: String::new(),
    };
    if reminder.locked {
        return Ok(Some(reminder));
    }
    reminder.title = display_title(&conv, names);
    reminder.is_group = conv.kind == conversation_kind::GROUP;
    if let Some(text) = due.waiting {
        reminder.text = formatting::plain(if text.poll.is_some() { polls::asks(&text.text) } else { &text.text });
        reminder.thread_root = (text.in_thread && !text.also_in_chat).then(|| hex::encode(&text.reply_to));
        return Ok(Some(reminder));
    }
    let (ours, thread): (bool, Option<Vec<u8>>) = ctx
        .conn
        .query_row(
            &format!(
                "SELECT m.outgoing, CASE WHEN {} THEN m.thread_root END FROM messages m \
                 WHERE m.conversation_id = ?1 AND m.content_id = ?2",
                store::ONLY_IN_THREAD
            ),
            params![conv.id, due.message],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or_default();
    let said = quoted(ctx.conn, &conv.id, &due.message)?;
    reminder.sender_name = if ours { "You".into() } else { names.show(&said.sender).to_string() };
    reminder.text = said.text;
    reminder.thread_root = thread.map(hex::encode);
    Ok(Some(reminder))
}

/// For telling whether one the system was given still says what it should.
fn words(reminder: &Reminder) -> Vec<u8> {
    let mut hash = Sha256::new();
    for part in [&reminder.title, &reminder.sender_name, &reminder.text] {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    hash.finalize()[..16].to_vec()
}

impl Client {
    /// Goes through the reminders of an app, after each sync and each change
    /// to what they're about: `has` are the ids of those it's showing or has
    /// given the system to show later. At most `limit` new ones come back, the
    /// earliest first; asking again brings more.
    ///
    /// `wakes_up` says that this device can wake up at a time by itself. It
    /// gets the ones to show now, and when to ask again. Others get those to
    /// come too, to give to the system.
    pub fn reminders_to_show(&self, has: &[String], wakes_up: bool, limit: u32) -> Result<ReminderChanges> {
        let caught_up_at = self.caught_up_at();
        self.with_tx(|ctx| {
            let mut all = saved::reminders(ctx.conn)?;
            all.extend(later::to_tell(ctx, caught_up_at, wakes_up)?);
            all.sort_by(|a, b| (a.at, &a.message).cmp(&(b.at, &b.message)));
            let since = since(ctx)?;
            let names = Names::of(ctx.conn)?;
            let mut has: HashSet<&str> = has.iter().map(String::as_str).collect();
            // The ones that rang or were given to the system, and what they
            // said.
            let mut noted: HashMap<String, Vec<u8>> = {
                let mut stmt = ctx.conn.prepare_cached("SELECT id, words FROM reminded")?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let mut room = limit;
            let mut changes = ReminderChanges { next_at_ms: later::next_turn(ctx)?, ..Default::default() };
            for due in all {
                let at = due.at;
                let Some(reminder) = reminder(ctx, &names, due)? else { continue };
                let to_come = at > ctx.now;
                if to_come {
                    changes.next_at_ms = Some(changes.next_at_ms.map_or(at, |next| next.min(at)));
                }
                let words = words(&reminder);
                let was = noted.remove(&reminder.id);
                let changed = was.as_ref().is_some_and(|was| *was != words);
                match (has.remove(reminder.id.as_str()), to_come) {
                    (true, _) if !changed => continue,
                    // It rang, and stays as it was then. But what's in a chat
                    // that's locked since doesn't stay on the screen.
                    (true, false) => {
                        if reminder.locked {
                            changes.withdraw.push(reminder.id);
                        }
                        continue;
                    }
                    (true, true) => {}
                    (false, true) if wakes_up => continue,
                    (false, false) if was.is_some() || at < since => continue,
                    (false, _) if room == 0 => continue,
                    (false, _) => room -= 1,
                }
                ctx.conn
                    .prepare_cached("INSERT OR REPLACE INTO reminded (id, words) VALUES (?1, ?2)")?
                    .execute(params![reminder.id, words])?;
                changes.show.push(reminder);
            }
            for id in noted.keys() {
                ctx.conn.prepare_cached("DELETE FROM reminded WHERE id = ?1")?.execute(params![id])?;
            }
            changes.withdraw.extend(has.into_iter().map(str::to_string));
            Ok(changes)
        })
    }
}
