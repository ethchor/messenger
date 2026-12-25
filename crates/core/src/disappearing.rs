//! Messages that disappear (docs/TEAMS.md): a chat can have a timer, and what's
//! written while it has one goes that long after it arrived.
//!
//! The timer is one of the chat's rules (see rules.rs), so it's the same for
//! everyone in it. A message goes by the one it was sealed with: changing the
//! timer changes nothing about what's there already. Each device counts for
//! itself, from when it got a message, or for one written on it from when that
//! went out. So a device that was off keeps a message as long as the others
//! did, and nobody misses one for being late.
//!
//! What's due goes when the app opens and at every sync, with everything kept
//! about it. Only its id stays for a while, so that what others still say
//! about it, whose copy came later, is passed over. Where a thread hangs off
//! it, an empty place stays until that has gone too.

use std::collections::BTreeSet;

use messenger_protocol::v1::ChatRules;
use rusqlite::{params, types::FromSql, Connection, OptionalExtension, Params};

use crate::{
    client::{meta_key, Client, Ctx, Op},
    judge::Rules,
    media, mls as group_ops, pins,
    rules::{self, RuleChange},
    saved,
    store::{self, deleted_by, message_status, NewMessage, Place, ABOUT_MESSAGES},
    Error, Result,
};

const HOUR_S: u32 = 60 * 60;
const DAY_S: u32 = 24 * HOUR_S;
const WEEK_S: u32 = 7 * DAY_S;
/// The timers apps offer, in seconds, next to none.
pub const MESSAGE_TIMERS: [u32; 4] = [DAY_S, WEEK_S, 4 * WEEK_S, 90 * DAY_S];
/// With a shorter one messages would go before anyone had seen them, so what
/// a changed app sets below it counts as this.
const SHORTEST_S: u32 = HOUR_S;
const LONGEST_S: u32 = 366 * DAY_S;
/// How long the id of a message that went is kept. The server has what's sent
/// for 30 days, so someone's copy can come 30 days after ours, and what they
/// say about it another 30 days after that.
const REMEMBERED_MS: i64 = 60 * 24 * 60 * 60 * 1000;

/// What `disappearing.state` says about a message.
mod state {
    /// It's here, or it's ours and still has to go out.
    pub const HERE: i64 = 0;
    /// It went.
    pub const GONE: i64 = 1;
    /// It went, and left its place to the thread under it.
    pub const PLACE: i64 = 2;
    /// It's just going: never more than a transaction long.
    pub const GOING: i64 = 3;
}

/// SQL: when a message `m` goes, if it does.
pub(crate) const GOES_AT: &str = "(SELECT g.at_ms FROM disappearing g \
     WHERE g.conversation_id = m.conversation_id AND g.content_id = m.content_id AND g.state = 0)";

/// SQL condition: the message that `m` answers was here, and went.
pub(crate) const ANSWERS_ONE_GONE: &str = "EXISTS (SELECT 1 FROM disappearing g \
     WHERE g.conversation_id = m.conversation_id AND g.content_id = m.reply_to AND g.state != 0)";

/// How long a timer is, as people say it: "1 week".
pub fn timer_words(after_s: u32) -> String {
    let after_s = after_s.max(SHORTEST_S);
    let units = [(WEEK_S, "week"), (DAY_S, "day"), (HOUR_S, "hour")];
    let (unit, name) = units.into_iter().find(|(unit, _)| after_s % unit == 0).unwrap_or((HOUR_S, "hour"));
    match after_s.div_ceil(unit) {
        1 => format!("1 {name}"),
        n => format!("{n} {name}s"),
    }
}

/// How long messages stay by a chat's rules, in seconds; 0 for as long as
/// people keep them.
pub(crate) fn timer_of(rules: &ChatRules) -> u32 {
    match rules.disappear_after_s {
        0 => 0,
        after_s => after_s.max(SHORTEST_S),
    }
}

// ---- when a message goes ----

/// A message of ours is sealed, by the rules as they are now. Its time starts
/// once it has gone out (see [`sent`]).
pub(crate) fn sealed(ctx: &Ctx<'_>, chat: &[u8], id: &[u8]) -> Result<()> {
    // Votes have an id as well.
    if !store::has_message(ctx.conn, chat, id)? {
        return Ok(());
    }
    note(ctx, &rules::of(ctx.conn, chat)?, chat, id, None)
}

/// A message came in, sealed by these rules: its time starts.
pub(crate) fn arrived(ctx: &Ctx<'_>, rules: &Rules, chat: &[u8], id: &[u8]) -> Result<()> {
    note(ctx, rules, chat, id, Some(ctx.now))
}

/// Notes how long a message stays, `since` when. Once its time is running,
/// nothing changes it any more.
fn note(ctx: &Ctx<'_>, rules: &Rules, chat: &[u8], id: &[u8], since: Option<i64>) -> Result<()> {
    let after_ms = i64::from(timer_of(&rules.known)) * 1000;
    if after_ms == 0 {
        // It may have been sealed with a timer before, and not got through.
        ctx.conn
            .prepare_cached(
                "DELETE FROM disappearing WHERE conversation_id = ?1 AND content_id = ?2 AND at_ms IS NULL",
            )?
            .execute(params![chat, id])?;
        return Ok(());
    }
    ctx.conn
        .prepare_cached(
            "INSERT INTO disappearing (conversation_id, content_id, after_ms, at_ms) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (conversation_id, content_id) \
             DO UPDATE SET after_ms = excluded.after_ms, at_ms = excluded.at_ms WHERE at_ms IS NULL",
        )?
        .execute(params![chat, id, after_ms, since.map(|since| since + after_ms)])?;
    Ok(())
}

/// A message of ours has gone out: its time starts.
pub(crate) fn sent(ctx: &Ctx<'_>, chat: &[u8], id: &[u8]) -> Result<()> {
    ctx.conn
        .prepare_cached(
            "UPDATE disappearing SET at_ms = ?3 + after_ms \
             WHERE conversation_id = ?1 AND content_id = ?2 AND at_ms IS NULL",
        )?
        .execute(params![chat, id, ctx.now])?;
    Ok(())
}

/// Whether a message was here, and went.
pub(crate) fn has_gone(conn: &Connection, chat: &[u8], id: &[u8]) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM disappearing WHERE conversation_id = ?1 AND content_id = ?2 AND state != 0)",
        )?
        .query_row(params![chat, id], |r| r.get(0))?)
}

/// When a message goes, if it does.
pub(crate) fn goes_at(conn: &Connection, chat: &[u8], id: &[u8]) -> Result<Option<i64>> {
    let at = conn
        .prepare_cached("SELECT at_ms FROM disappearing WHERE conversation_id = ?1 AND content_id = ?2 AND state = 0")?
        .query_row(params![chat, id], |r| r.get(0))
        .optional()?;
    Ok(at.flatten())
}

/// What we say about a message that went. The screen may show it for a moment
/// longer, or a link may still lead to it.
pub(crate) const GONE: &str = "that message has disappeared";

/// Refuses to do something about a message that went.
pub(crate) fn check_still_here(conn: &Connection, chat: &[u8], id: &[u8]) -> Result<()> {
    if has_gone(conn, chat, id)? {
        return Err(Error::InvalidInput(GONE.into()));
    }
    Ok(())
}

/// Why a message can't be shown that isn't here.
pub(crate) fn why_missing(conn: &Connection, chat: &[u8], id: &[u8]) -> Error {
    match check_still_here(conn, chat, id) {
        Ok(()) => Error::InvalidInput("no such message".into()),
        Err(why) => why,
    }
}

// ---- letting go ----

/// SQL: the chats and ids of messages in a state.
fn those(state: i64) -> String {
    format!("SELECT conversation_id, content_id FROM disappearing WHERE state = {state}")
}

/// SQL: the places left for threads that have gone by now.
fn over() -> String {
    format!(
        "SELECT g.conversation_id, g.content_id FROM disappearing g WHERE g.state = {} AND NOT EXISTS (\
             SELECT 1 FROM messages r WHERE r.conversation_id = g.conversation_id AND r.thread_root = g.content_id)",
        state::PLACE
    )
}

/// What disappeared is overwritten in the database, but it's in the database's
/// log file too until that's emptied. That can't be done in the middle of
/// something, so it's for the next time we look for what's due.
pub(crate) fn note_gone(conn: &Connection) -> Result<()> {
    store::meta_set_bool(conn, meta_key::LOG_HOLDS_GONE, true)
}

fn anything_to_do(conn: &Connection, now: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT EXISTS (SELECT 1 FROM disappearing WHERE state = {} AND at_ms <= ?1) \
             OR EXISTS (SELECT 1 FROM disappearing WHERE state = {} AND at_ms <= ?2) OR EXISTS ({})",
            state::HERE,
            state::GONE,
            over()
        ))?
        .query_row(params![now, now - REMEMBERED_MS], |r| r.get(0))?)
}

/// Lets go of every message whose time has come, with everything kept about
/// it, and of places that are over. Returns the chats they were in.
fn let_go(ctx: &Ctx<'_>) -> Result<BTreeSet<Vec<u8>>> {
    let (conn, now) = (ctx.conn, ctx.now);
    conn.execute(
        "UPDATE disappearing SET state = ?1, at_ms = ?2 WHERE state = ?3 AND at_ms <= ?2",
        params![state::GOING, now, state::HERE],
    )?;
    let going = those(state::GOING);
    let chats_of =
        |which: &str| first_column::<Vec<u8>>(conn, &format!("SELECT DISTINCT conversation_id FROM ({which})"), []);
    let mut chats: BTreeSet<_> = chats_of(&going)?.into_iter().collect();
    let files: Vec<String> = first_column(
        conn,
        &format!("SELECT path FROM attachments WHERE path IS NOT NULL AND (conversation_id, content_id) IN ({going})"),
        [],
    )?;
    delete_what_is_about(conn, &going)?;
    // The first message of a thread that isn't over leaves its place.
    conn.execute(
        &format!(
            "UPDATE messages SET text = '', deleted = ?1, reply_to = NULL, edited_at = NULL, forwarded = 0, unread = 0 \
             WHERE (conversation_id, content_id) IN ({going}) AND EXISTS (SELECT 1 FROM messages r \
                 WHERE r.conversation_id = messages.conversation_id AND r.thread_root = messages.content_id \
                 AND (r.conversation_id, r.content_id) NOT IN ({going}))"
        ),
        params![deleted_by::TIME],
    )?;
    conn.execute(
        "UPDATE disappearing SET state = ?1 WHERE state = ?2 AND EXISTS (SELECT 1 FROM messages m \
             WHERE m.conversation_id = disappearing.conversation_id AND m.content_id = disappearing.content_id \
             AND m.deleted = ?3)",
        params![state::PLACE, state::GOING, deleted_by::TIME],
    )?;
    conn.execute(&format!("DELETE FROM messages WHERE (conversation_id, content_id) IN ({going})"), [])?;
    conn.execute("UPDATE disappearing SET state = ?1 WHERE state = ?2", params![state::GONE, state::GOING])?;
    // Then the places whose threads have gone with that, or otherwise.
    chats.extend(chats_of(&over())?);
    delete_what_is_about(conn, &over())?;
    conn.execute(&format!("DELETE FROM messages WHERE (conversation_id, content_id) IN ({})", over()), [])?;
    conn.execute(
        &format!("UPDATE disappearing SET state = ?1, at_ms = ?2 WHERE (conversation_id, content_id) IN ({})", over()),
        params![state::GONE, now],
    )?;
    // Nobody can go on with what was being written in one of those.
    conn.execute(&format!("DELETE FROM drafts WHERE (conversation_id, thread) IN ({})", those(state::GONE)), [])?;
    conn.execute(
        "DELETE FROM disappearing WHERE state = ?1 AND at_ms <= ?2",
        params![state::GONE, now - REMEMBERED_MS],
    )?;
    note_gone(conn)?;
    saved::went(ctx)?;
    for chat in &chats {
        store::count_unread(conn, chat)?;
        if let Some(conv) = store::conversation(conn, chat)? {
            pins::look_after(ctx, &conv, None, false)?;
        }
    }
    // Before all this is final: if the app stops in between, it's done again.
    media::remove_files(&files);
    Ok(chats)
}

/// Deletes what's kept about the messages that `which` selects, but for when
/// they go.
fn delete_what_is_about(conn: &Connection, which: &str) -> Result<()> {
    for (table, message) in ABOUT_MESSAGES.into_iter().filter(|(table, _)| *table != "disappearing") {
        conn.execute(&format!("DELETE FROM {table} WHERE (conversation_id, {message}) IN ({which})"), [])?;
    }
    Ok(())
}

fn first_column<T: FromSql>(conn: &Connection, sql: &str, params: impl Params) -> Result<Vec<T>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params, |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Before a reply goes into the thread under `root`, at `place` if it has one
/// yet: if that message went and left no place, it gets one now. Who wrote it
/// isn't known here any more. Returns whether that was so.
pub(crate) fn make_place(ctx: &Ctx<'_>, chat: &[u8], root: &[u8], sent_at: i64, place: Option<Place>) -> Result<bool> {
    if !has_gone(ctx.conn, chat, root)? || store::has_message(ctx.conn, chat, root)? {
        return Ok(false);
    }
    let place = place.map_or_else(|| store::latest_position(ctx.conn, chat), Ok)?;
    store::insert_message(
        ctx.conn,
        &NewMessage {
            conversation_id: chat,
            content_id: root,
            sender_account: &[],
            sender_username: "",
            outgoing: false,
            system: false,
            sent_at,
            text: "",
            reply_to: None,
            thread_root: None,
            status: message_status::RECEIVED,
            position: Some(place),
        },
    )?;
    ctx.conn.execute(
        "UPDATE messages SET deleted = ?3 WHERE conversation_id = ?1 AND content_id = ?2",
        params![chat, root, deleted_by::TIME],
    )?;
    ctx.conn.execute(
        "UPDATE disappearing SET state = ?3 WHERE conversation_id = ?1 AND content_id = ?2",
        params![chat, root, state::PLACE],
    )?;
    Ok(true)
}

/// Another of our devices left us its history. We may never hear that what it
/// hadn't sent by then went out, so that goes from now on.
pub(crate) fn taken_over(ctx: &Ctx<'_>) -> Result<()> {
    ctx.conn.execute(
        "UPDATE disappearing SET at_ms = ?1 + after_ms WHERE at_ms IS NULL \
         AND content_id NOT IN (SELECT content_id FROM outbox WHERE content_id IS NOT NULL)",
        [ctx.now],
    )?;
    Ok(())
}

// ---- a 1:1 chat that carries on as another ----

/// A chat's timer, with what we're about to change about it.
fn timer_to_be(conn: &Connection, chat: &[u8]) -> Result<u32> {
    let mut rules = rules::of(conn, chat)?.known;
    for op in store::open_ops(conn, chat)? {
        if let Ok(Op::Rules { change: change @ RuleChange::Timer { .. } }) = serde_json::from_str(&op) {
            change.make(&mut rules, &[]);
        }
    }
    Ok(timer_of(&rules))
}

/// The 1:1 chat `from` carries on as `into`, and its timer goes along, unless
/// that one's is shorter. Every device in both sees to it: the one that starts
/// `into` right away, the others each at a moment of its own, when they mostly
/// find it done.
pub(crate) fn go_along(ctx: &Ctx<'_>, from: &[u8], into: &[u8], right_away: bool) -> Result<()> {
    let (after_s, has) = (timer_to_be(ctx.conn, from)?, timer_to_be(ctx.conn, into)?);
    if after_s == 0 || (has != 0 && has <= after_s) {
        return Ok(());
    }
    let change = RuleChange::Timer { after_s, instead_of: None };
    let op = store::insert_op(ctx.conn, into, &serde_json::to_string(&Op::Rules { change })?)?;
    if !right_away {
        let group = group_ops::load_group(ctx.provider, into)?;
        store::delay_op(ctx.conn, op, rules::some_time_soon(ctx, &group)?)?;
    }
    Ok(())
}

/// Folds the ended 1:1 chats with `peer` into `into`, a new one that carries
/// on from them (see `store::absorb_ended_direct`).
pub(crate) fn carry_on(ctx: &Ctx<'_>, peer: &str, into: &[u8], right_away: bool) -> Result<()> {
    for ended in store::ended_directs(ctx.conn, peer, into)? {
        go_along(ctx, &ended, into, right_away)?;
    }
    store::absorb_ended_direct(ctx.conn, peer, into)?;
    Ok(())
}

impl Client {
    /// Has what's written in a chat from now on disappear, `after_s` seconds
    /// after it arrives, on everyone's devices; 0 keeps it. In a group with
    /// admins that's up to them, in a 1:1 chat to either person. When two
    /// people set it at once, the shorter one stays.
    pub fn set_message_timer(&self, conversation_id: &str, after_s: u32) -> Result<()> {
        if after_s != 0 && !(SHORTEST_S..=LONGEST_S).contains(&after_s) {
            return Err(Error::InvalidInput("messages can stay from an hour to a year".into()));
        }
        self.change_rules(conversation_id, |ctx, group| {
            Ok(RuleChange::Timer { after_s, instead_of: Some(timer_to_be(ctx.conn, group.group_id().as_slice())?) })
        })
    }

    /// Lets go of the messages whose time has come. Opening the app does that,
    /// and every sync. This is for the moment one on the screen goes (see
    /// `disappears_at_ms`), and for an app that can't reach the server.
    /// Returns the chats that lost any since the app last heard, from this or
    /// from a sync.
    pub fn let_messages_go(&self) -> Result<Vec<String>> {
        self.let_due_go()?;
        Ok(self.take_lost_messages())
    }

    /// The same along the way: the app hears of it from its next sync.
    pub(crate) fn let_due_messages_go(&self) {
        if let Err(e) = self.let_due_go() {
            log::warn!("messages whose time has come are still here, will retry: {e}");
        }
    }

    fn let_due_go(&self) -> Result<()> {
        let due = {
            let state = self.lock()?;
            if state.account.is_none() {
                return Ok(());
            }
            anything_to_do(&state.conn, self.now())?
        };
        if due {
            let chats = self.with_tx(let_go)?;
            self.lost_messages.lock().map_err(|_| Error::Internal("lost messages lock".into()))?.extend(chats);
        }
        let conn = &self.lock()?.conn;
        if store::meta_get_bool(conn, meta_key::LOG_HOLDS_GONE, false)? {
            // Says whether someone else is reading it. Then it's for next time.
            match conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0)) {
                Ok(false) => store::meta_delete(conn, meta_key::LOG_HOLDS_GONE)?,
                Ok(true) => log::info!("the database's log file is being read, and stays as it is for now"),
                Err(e) => log::info!("the database's log file stays as it is for now: {e}"),
            }
        }
        Ok(())
    }

    /// Whether the app has yet to hear of chats that lost messages.
    pub(crate) fn has_lost_messages(&self) -> bool {
        self.lost_messages.lock().is_ok_and(|chats| !chats.is_empty())
    }

    /// The chats that lost messages since the app last heard.
    pub(crate) fn take_lost_messages(&self) -> Vec<String> {
        let chats = self.lost_messages.lock().map(|mut chats| std::mem::take(&mut *chats)).unwrap_or_default();
        chats.into_iter().map(hex::encode).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timer_is_said_as_people_say_it() {
        let words = [
            (DAY_S, "1 day"),
            (WEEK_S, "1 week"),
            (4 * WEEK_S, "4 weeks"),
            (90 * DAY_S, "90 days"),
            (30 * DAY_S, "30 days"),
            (HOUR_S, "1 hour"),
            (8 * HOUR_S, "8 hours"),
            (DAY_S + 1, "25 hours"),
            // What counts, not what was set.
            (60, "1 hour"),
        ];
        for (after_s, said) in words {
            assert_eq!(timer_words(after_s), said);
        }
    }
}
