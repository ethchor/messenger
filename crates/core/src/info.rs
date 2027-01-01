//! What became of a message, and what a call was: the pages behind "Info".
//!
//! **Messages.** As one of ours is encrypted, this device notes who it's going
//! to. A device that gets a message says so to the chat (`Delivered`, encrypted
//! like any other), once it has caught up and with one word for all of a chat's
//! new messages. Reading one says so too (`Receipt`). Both are said only with
//! read receipts on, and with them off we don't note what others say either.
//!
//! `Delivered` isn't a kind of `Receipt`, because apps from before it take
//! every receipt for one of reading.
//!
//! **Calls.** A call itself is forgotten soon after it ends (see calls.rs).
//! What its notes in the chat lead to is kept with them, and goes with the
//! last of them.

use std::collections::HashMap;

use messenger_protocol::{
    v1::{content::Body, Content, Delivered},
    CONTENT_ID_LEN,
};
use openmls::prelude::MlsGroup;
use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    calls::EndReason,
    client::{leaving, parse_id, privacy_settings, queue_content, Client, Ctx},
    keys,
    mls::{self as group_ops, MemberInfo},
    store::{self, ConversationRow},
    Error, Result,
};

/// Most messages one `Delivered` is for.
const MOST_AT_ONCE: usize = 200;
/// In a group of more people than this nobody says what reached them: everyone
/// would hear it from everyone.
const MOST_PEOPLE: u32 = 50;

/// Someone one of our messages went to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessagePerson {
    pub username: String,
    /// When it reached a device of theirs. `None` if they haven't said so:
    /// their app may be from before this, or their read receipts off.
    pub delivered_at_ms: Option<i64>,
    pub read_at_ms: Option<i64>,
}

/// What there is to know about a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageInfo {
    pub sent_at_ms: i64,
    /// When someone else's reached this account.
    pub received_at_ms: Option<i64>,
    pub edited_at_ms: Option<i64>,
    /// Our own: who it went to. First who read it, then who has it, the
    /// latest on top, then the rest by name. For one from before this was
    /// noted, only who read it.
    pub people: Vec<MessagePerson>,
    /// Our read receipts are on. Otherwise nobody's are noted here.
    pub receipts_on: bool,
}

/// Someone who was in a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallGuest {
    pub username: String,
    pub joined_at_ms: i64,
}

/// What a call was, or is so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallInfo {
    pub is_group: bool,
    pub video: bool,
    pub started_by: String,
    /// One of our devices started it.
    pub outgoing: bool,
    pub started_at_ms: i64,
    /// When it was answered; in a group, when we joined it.
    pub answered_at_ms: Option<i64>,
    /// `None` while it goes on.
    pub ended_at_ms: Option<i64>,
    pub end_reason: Option<EndReason>,
    /// In a group: who joined, in that order, whoever started it first.
    pub people: Vec<CallGuest>,
}

// ---- messages ----

/// Notes who a message of ours goes to, as it's encrypted for `group`. Again
/// if it had to be encrypted again.
pub(crate) fn sealed(ctx: &Ctx<'_>, conversation_id: &[u8], content_id: &[u8], group: &MlsGroup) -> Result<()> {
    let message: bool = ctx.conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM messages WHERE conversation_id = ?1 AND content_id = ?2 AND outgoing = 1)",
        params![conversation_id, content_id],
        |r| r.get(0),
    )?;
    if message {
        ctx.conn.execute(
            "DELETE FROM went_to WHERE conversation_id = ?1 AND content_id = ?2",
            params![conversation_id, content_id],
        )?;
        note_people(ctx, conversation_id, content_id, &group_ops::people(group))?;
    }
    Ok(())
}

fn note_people(ctx: &Ctx<'_>, conversation_id: &[u8], content_id: &[u8], people: &[MemberInfo]) -> Result<()> {
    let mut stmt = ctx.conn.prepare_cached(
        "INSERT OR IGNORE INTO went_to (conversation_id, content_id, account_id, username) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for them in people.iter().filter(|m| m.identity.account_id != ctx.account.account_id) {
        stmt.execute(params![conversation_id, content_id, them.identity.account_id, them.identity.username])?;
    }
    Ok(())
}

/// A new message came in: ours, from another of our devices, or someone's,
/// who'll want to know it's here.
pub(crate) fn arrived(ctx: &Ctx<'_>, conv: &ConversationRow, content_id: &[u8], ours: bool) -> Result<()> {
    if ctx.is_connector() {
        return Ok(());
    }
    if ours {
        let group = group_ops::load_group(ctx.provider, &conv.id)?;
        return note_people(ctx, &conv.id, content_id, &group_ops::people(&group));
    }
    if privacy_settings(ctx.conn)?.read_receipts && conv.member_count <= MOST_PEOPLE {
        ctx.conn.execute(
            "INSERT OR IGNORE INTO to_confirm (conversation_id, content_id) VALUES (?1, ?2)",
            params![conv.id, content_id],
        )?;
    }
    Ok(())
}

/// Someone says what reached them. Returns whether that's news.
pub(crate) fn delivered(
    ctx: &Ctx<'_>,
    conversation_id: &[u8],
    account_id: &[u8],
    targets: &[Vec<u8>],
    sent_at: i64,
) -> Result<bool> {
    if !privacy_settings(ctx.conn)?.read_receipts {
        return Ok(false);
    }
    let mut stmt = ctx.conn.prepare_cached(
        "UPDATE went_to SET delivered_at = ?4 WHERE conversation_id = ?1 AND content_id = ?2 AND account_id = ?3 \
         AND delivered_at IS NULL",
    )?;
    let at = by_our_clock(sent_at);
    let mut news = false;
    for target in targets.iter().take(MOST_AT_ONCE) {
        news |= stmt.execute(params![conversation_id, target, account_id, at])? > 0;
    }
    Ok(news)
}

/// When something happened by someone's clock: never later than it is here.
pub(crate) fn by_our_clock(sent_at: i64) -> i64 {
    match sent_at {
        at if at > 0 => at.min(store::now_ms()),
        _ => store::now_ms(),
    }
}

/// Read receipts were turned off: what others said goes, and we say no more.
pub(crate) fn receipts_off(conn: &Connection) -> Result<()> {
    conn.execute("UPDATE went_to SET delivered_at = NULL WHERE delivered_at IS NOT NULL", [])?;
    conn.execute("DELETE FROM to_confirm", [])?;
    Ok(())
}

/// A chat, and some messages in it.
type InChat = (Vec<u8>, Vec<Vec<u8>>);

/// The messages whose senders haven't heard yet that they're here, by chat.
/// One read already needs no more said: the receipt says it's there.
pub(crate) fn to_confirm(conn: &Connection) -> Result<Vec<InChat>> {
    // CROSS: it goes from the few that wait to their messages, not the other
    // way round.
    let mut stmt = conn.prepare_cached(
        "SELECT c.conversation_id, c.content_id FROM to_confirm c CROSS JOIN messages m \
         ON m.conversation_id = c.conversation_id AND m.content_id = c.content_id \
         WHERE m.deleted = 0 AND m.receipt_sent = 0 ORDER BY c.conversation_id, m.local_id",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
    let mut waiting: Vec<InChat> = Vec::new();
    for row in rows {
        let (chat, message) = row?;
        match waiting.last_mut() {
            Some((last, messages)) if *last == chat => messages.push(message),
            _ => waiting.push((chat, vec![message])),
        }
    }
    Ok(waiting)
}

/// Queues word of what reached us. Returns whether there was any.
fn confirm(ctx: &Ctx<'_>) -> Result<bool> {
    let waiting = to_confirm(ctx.conn)?;
    ctx.conn.execute("DELETE FROM to_confirm", [])?;
    if !privacy_settings(ctx.conn)?.read_receipts {
        return Ok(false);
    }
    let mut queued = false;
    for (chat, messages) in waiting {
        let Some(conv) = store::conversation(ctx.conn, &chat)?.filter(|c| c.active) else { continue };
        if leaving(ctx.conn, &chat)? {
            continue;
        }
        for targets in messages.chunks(MOST_AT_ONCE) {
            let content = Content {
                id: keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec(),
                sent_at_ms: store::now_ms() as u64,
                body: Some(Body::Delivered(Delivered { targets: targets.to_vec() })),
            };
            queue_content(ctx, &conv, &content, false)?;
            queued = true;
        }
    }
    Ok(queued)
}

// ---- calls ----

/// A call as it's kept.
pub(crate) struct Kept<'a> {
    pub id: &'a [u8],
    pub is_group: bool,
    pub video: bool,
    pub started_by: &'a str,
    pub ours: bool,
    pub started_at: i64,
    pub answered_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub end_reason: Option<i64>,
}

/// The note `content_id` is about this call.
pub(crate) fn note_about(conn: &Connection, chat: &[u8], content_id: &[u8], call: &Kept<'_>) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO past_calls (id, is_group, video, started_by, ours, started_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![call.id, call.is_group, call.video, call.started_by, call.ours, call.started_at],
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO call_notes (conversation_id, content_id, call_id) VALUES (?1, ?2, ?3)",
        params![chat, content_id, call.id],
    )?;
    if call.is_group {
        joined(conn, call.id, call.started_by, call.started_at)?;
    }
    update_call(conn, call)
}

/// What has changed about a call that has a note already.
pub(crate) fn update_call(conn: &Connection, call: &Kept<'_>) -> Result<()> {
    conn.execute(
        "UPDATE past_calls SET video = ?2, answered_at = ?3, ended_at = ?4, end_reason = ?5 WHERE id = ?1",
        params![call.id, call.video, call.answered_at, call.ended_at, call.end_reason],
    )?;
    Ok(())
}

/// Someone joined a group's call. Only the first time counts.
pub(crate) fn joined(conn: &Connection, call_id: &[u8], username: &str, at: i64) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO past_call_people (call_id, username, joined_at) \
         SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM past_calls WHERE id = ?1)",
        params![call_id, username, at],
    )?;
    Ok(())
}

/// Which call each note in a chat is about.
pub(crate) fn call_notes(conn: &Connection, conversation_id: &[u8]) -> Result<HashMap<Vec<u8>, Vec<u8>>> {
    let mut stmt = conn.prepare_cached("SELECT content_id, call_id FROM call_notes WHERE conversation_id = ?1")?;
    let notes = stmt
        .query_map(params![conversation_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    Ok(notes)
}

// ---- what the apps ask ----

impl Client {
    /// Tells the others what reached this device. That it couldn't is no
    /// reason for a sync to fail: it's said with the next.
    pub(crate) fn confirm_deliveries(&self) {
        let said = self.queue_confirmations().and_then(|queued| if queued { self.flush().map(|_| ()) } else { Ok(()) });
        if let Err(e) = said {
            log::warn!("saying what reached us failed, will retry: {e}");
        }
    }

    /// Queues word of what reached this device. Returns whether there was any.
    pub(crate) fn queue_confirmations(&self) -> Result<bool> {
        let any = self.lock()?.conn.query_row("SELECT EXISTS (SELECT 1 FROM to_confirm)", [], |r| r.get(0))?;
        Ok(any && self.with_tx(confirm)?)
    }

    /// When a message was sent and came in, and for one of ours, who has it
    /// and who read it.
    pub fn message_info(&self, conversation_id: &str, message_id: &str) -> Result<MessageInfo> {
        let (chat, id) = (self.chat_id(conversation_id)?, parse_id(message_id)?);
        let state = self.lock()?;
        let conn = &state.conn;
        let found: Option<(i64, i64, Option<i64>, bool)> = conn
            .query_row(
                "SELECT sent_at, received_at, edited_at, outgoing FROM messages \
                 WHERE conversation_id = ?1 AND content_id = ?2 AND system = 0 AND deleted = 0",
                params![chat, id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let (sent_at, received_at, edited_at, outgoing) =
            found.ok_or_else(|| Error::InvalidInput("that message isn't here any more".into()))?;
        let people = if outgoing { people_of(conn, &chat, &id)? } else { Vec::new() };
        Ok(MessageInfo {
            sent_at_ms: sent_at,
            received_at_ms: (!outgoing).then_some(received_at),
            edited_at_ms: edited_at,
            people,
            receipts_on: privacy_settings(conn)?.read_receipts,
        })
    }

    /// What a call was: for the id a note in a chat has (`MessageView::call`).
    pub fn call_info(&self, call_id: &str) -> Result<CallInfo> {
        let id = parse_id(call_id)?;
        let state = self.lock()?;
        let mut stmt = state.conn.prepare(
            "SELECT username, joined_at FROM past_call_people WHERE call_id = ?1 ORDER BY joined_at, username",
        )?;
        let people = stmt
            .query_map(params![id], |r| Ok(CallGuest { username: r.get(0)?, joined_at_ms: r.get(1)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        state
            .conn
            .query_row(
                "SELECT is_group, video, started_by, ours, started_at, answered_at, ended_at, end_reason \
                 FROM past_calls WHERE id = ?1",
                params![id],
                |r| {
                    Ok(CallInfo {
                        is_group: r.get(0)?,
                        video: r.get(1)?,
                        started_by: r.get(2)?,
                        outgoing: r.get(3)?,
                        started_at_ms: r.get(4)?,
                        answered_at_ms: r.get(5)?,
                        ended_at_ms: r.get(6)?,
                        end_reason: r.get::<_, Option<i64>>(7)?.map(EndReason::from_code),
                        people,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| Error::InvalidInput("nothing is kept of that call".into()))
    }
}

fn people_of(conn: &Connection, chat: &[u8], id: &[u8]) -> Result<Vec<MessagePerson>> {
    let mut stmt = conn.prepare_cached(
        "SELECT w.username, w.delivered_at, r.read_at FROM went_to w LEFT JOIN read_receipts r \
         ON r.conversation_id = w.conversation_id AND r.target = w.content_id AND r.reader_account = w.account_id \
         WHERE w.conversation_id = ?1 AND w.content_id = ?2 \
         UNION ALL \
         SELECT r.reader_username, NULL, r.read_at FROM read_receipts r \
         WHERE r.conversation_id = ?1 AND r.target = ?2 AND NOT EXISTS (SELECT 1 FROM went_to w \
             WHERE w.conversation_id = ?1 AND w.content_id = ?2 AND w.account_id = r.reader_account)",
    )?;
    let mut people = stmt
        .query_map(params![chat, id], |r| {
            Ok(MessagePerson { username: r.get(0)?, delivered_at_ms: r.get(1)?, read_at_ms: r.get(2)? })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let latest = |at: Option<i64>| std::cmp::Reverse(at.unwrap_or(i64::MIN));
    people.sort_by(|a, b| {
        (latest(a.read_at_ms), latest(a.delivered_at_ms), &a.username).cmp(&(
            latest(b.read_at_ms),
            latest(b.delivered_at_ms),
            &b.username,
        ))
    });
    Ok(people)
}
