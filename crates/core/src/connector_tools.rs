//! What Claude can do through a connector: the tools `messenger_protocol::mcp`
//! describes, on this device's copy of the chats.
//!
//! An answer is JSON, so what someone wrote in a message can't pass for
//! anything but the text of that message. Characters that don't show on a
//! screen are left out of it: they can carry words to a model that nobody
//! reading along would ever see.

use std::collections::HashSet;

use messenger_protocol::mcp::{MOST_MESSAGES, USUAL_MESSAGES};
use rusqlite::{params, Connection as Db};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Map, Value};

use crate::{
    client::Client,
    connector,
    media::AttachmentKind,
    mls as group_ops,
    names::visible,
    provider::Provider,
    store::conversation_kind,
    views::{MessageStatus, MessageView, Page},
    Error, Result,
};

/// About how much one answer holds, in bytes: what Claude Code still takes
/// whole, also in scripts that need more bytes for a letter.
const MOST_BYTES: usize = 60_000;
/// Longest text of one message among others, and of one only named, in
/// characters.
const LONG_TEXT: usize = 8_000;
const GLIMPSE: usize = 200;
/// Most people named for each chat in the list, and most other threads named
/// with a chat's messages.
const PEOPLE_NAMED: usize = 12;
const THREADS_NAMED: usize = 20;

/// How fresh this device's copy of the chats is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    UpToDate,
    /// There's more on the server than it has fetched so far.
    CatchingUp,
    /// The server couldn't be reached just now.
    Offline,
}

/// What a tool answers; `Err` is why it couldn't, in words for Claude.
type Outcome<T> = std::result::Result<T, String>;

/// A chat Claude may see.
struct Chat {
    id: String,
    name: String,
    group: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadChat {
    chat: String,
    limit: Option<u32>,
    before: Option<String>,
    since: Option<String>,
    until: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadThread {
    chat: String,
    message: String,
    limit: Option<u32>,
    before: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendMessage {
    chat: String,
    text: String,
    reply_to: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyInThread {
    chat: String,
    message: String,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct React {
    chat: String,
    message: String,
    emoji: Option<String>,
}

fn arguments<T: DeserializeOwned>(given: &Map<String, Value>) -> Outcome<T> {
    // A model may write an empty text for something it leaves out.
    let given =
        given.iter().filter(|(_, v)| !v.is_null() && v.as_str() != Some("")).map(|(k, v)| (k.clone(), v.clone()));
    serde_json::from_value(Value::Object(given.collect())).map_err(|e| format!("Those arguments don't work: {e}"))
}

fn say(e: Error) -> String {
    match e {
        Error::NotRegistered => "Messenger isn't connected to an account here.".into(),
        Error::InvalidInput(problem) => format!("That didn't work: {problem}."),
        other => format!("That didn't work: {other}."),
    }
}

/// The first `most` characters, and whether that left any out.
fn shortened(text: &str, most: usize) -> (String, bool) {
    match text.char_indices().nth(most) {
        Some((end, _)) => (format!("{}…", &text[..end]), true),
        None => (text.to_string(), false),
    }
}

/// A time as Claude gets it: in this computer's time zone, with how far that
/// is from UTC. SQLite knows the zone's rules through the system.
fn written(conn: &Db, at_ms: i64) -> String {
    let at = at_ms.div_euclid(1000);
    let read = conn.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%S', ?1, 'unixepoch', 'localtime'), \
         CAST(strftime('%s', ?1, 'unixepoch', 'localtime') AS INTEGER) - ?1",
        params![at],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
    );
    match read {
        Ok((time, ahead)) => {
            let minutes = ahead.abs() / 60;
            let sign = if ahead < 0 { '-' } else { '+' };
            format!("{time}{sign}{:02}:{:02}", minutes / 60, minutes % 60)
        }
        // A sender's clock can say anything.
        Err(_) => "unknown".into(),
    }
}

/// What `text` means as a time: a date, or a date and time, in this
/// computer's time zone unless it names its own.
fn moment(conn: &Db, text: &str) -> Outcome<i64> {
    let text = text.trim();
    let shape: String = text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    let time = shape.strip_prefix("0000-00-00").and_then(|rest| match rest {
        "" => Some(""),
        _ => rest.strip_prefix(['T', ' ']),
    });
    let problem = || format!("{text:?} isn't a time I can read: write it like 2026-12-23 or 2026-12-23T09:00.");
    let zoned = time.ok_or_else(problem)?.ends_with(['Z', 'z']) || time.is_some_and(|t| t.contains(['+', '-']));
    let sql = if zoned { "SELECT strftime('%s', ?1)" } else { "SELECT strftime('%s', ?1, 'utc')" };
    let seconds = conn.query_row(sql, params![text], |r| r.get::<_, Option<String>>(0)).ok().flatten();
    seconds.and_then(|s| s.parse::<i64>().ok()).map(|s| s * 1000).ok_or_else(problem)
}

fn kind_name(kind: AttachmentKind) -> &'static str {
    match kind {
        AttachmentKind::Photo => "photo",
        AttachmentKind::Video => "video",
        AttachmentKind::Voice => "voice note",
        AttachmentKind::File => "file",
    }
}

/// A message as Claude gets it. What's usual is left out.
fn message_json(conn: &Db, m: &MessageView, most: usize) -> Value {
    let mut out = Map::new();
    let mut put = |key: &str, value: Value| {
        out.insert(key.into(), value);
    };
    put("at", json!(written(conn, m.sent_at_ms)));
    if m.system {
        put("note", json!(visible(&m.text)));
        return Value::Object(out);
    }
    put("id", json!(m.id));
    put("from", json!(m.sender));
    if m.deleted {
        put("deleted", json!(true));
        return Value::Object(out);
    }
    if let Some(poll) = &m.poll {
        let answer = |o: &crate::polls::PollOption| json!({ "answer": visible(&o.text), "chosen_by": o.voters });
        let answers: Vec<Value> = poll.options.iter().map(answer).collect();
        let mut asked = json!({ "question": visible(&poll.question), "answers": answers });
        for (is, what) in [(poll.multiple, "several_can_be_chosen"), (poll.closed, "closed")] {
            if is {
                asked[what] = json!(true);
            }
        }
        put("poll", asked);
    } else {
        let (text, cut) = shortened(&visible(&m.text), most);
        if !text.is_empty() {
            put("text", json!(text));
        }
        if cut {
            put("shortened", json!(true));
        }
    }
    if let Some(reply) = &m.reply_to {
        let text = shortened(&visible(&reply.text), GLIMPSE).0;
        put("reply_to", json!({ "id": reply.id, "from": reply.sender, "text": text }));
    }
    if !m.attachments.is_empty() {
        let file = |a: &crate::views::AttachmentView| {
            let mut file = json!({ "kind": kind_name(a.kind) });
            if !a.file_name.is_empty() {
                file["name"] = json!(shortened(&visible(&a.file_name), GLIMPSE).0);
            }
            file
        };
        put("files", m.attachments.iter().map(file).collect());
    }
    if !m.reactions.is_empty() {
        let who: Map<String, Value> = m.reactions.iter().map(|r| (visible(&r.emoji), json!(r.usernames))).collect();
        put("reactions", Value::Object(who));
    }
    if m.also_in_chat {
        put("in_thread_and_chat", json!(true));
    }
    if let Some(thread) = &m.thread {
        put("thread", json!({ "replies": thread.reply_count, "last": written(conn, thread.last_reply_at_ms) }));
    }
    if m.for_us() {
        put("mentions_owner", json!(true));
    }
    if m.edited {
        put("edited", json!(true));
    }
    if m.forwarded {
        put("forwarded", json!(true));
    }
    if let Some(via) = &m.via {
        put("with", json!(via));
    }
    match m.status {
        MessageStatus::Sending => put("sent", json!("not yet")),
        MessageStatus::Failed => put("sent", json!("failed")),
        _ => {}
    }
    Value::Object(out)
}

/// As many of the messages as fit in one answer, counted back from the last.
fn that_fit(conn: &Db, messages: &[MessageView], mut room: usize) -> Vec<Value> {
    let most = if messages.len() == 1 { usize::MAX } else { LONG_TEXT };
    let mut out: Vec<Value> = Vec::new();
    for message in messages.iter().rev() {
        let value = message_json(conn, message, most);
        let size = value.to_string().len();
        if size > room && !out.is_empty() {
            break;
        }
        room = room.saturating_sub(size);
        out.push(value);
    }
    out.reverse();
    out
}

/// Every text in an answer, usernames among them.
fn texts_in<'a>(value: &'a Value, found: &mut HashSet<&'a str>) {
    match value {
        Value::String(text) => {
            found.insert(text);
        }
        Value::Array(all) => all.iter().for_each(|v| texts_in(v, found)),
        Value::Object(all) => all.values().for_each(|v| texts_in(v, found)),
        _ => {}
    }
}

fn no_such_message(id: &str) -> String {
    format!("There's no message {id:?} in that chat. Use an id from read_chat.")
}

impl Client {
    /// Runs one of the tools a connector offers Claude. The answer is text
    /// for Claude; `Err` is too, when it can't be done. The caller has synced
    /// already, and says how that went.
    pub fn run_tool(&self, tool: &str, given: &Map<String, Value>, copy: Freshness) -> Outcome<String> {
        let connection = self.connection().map_err(say)?.ok_or_else(|| say(Error::NotRegistered))?;
        if connection.out_of_touch {
            return Err("This connection was out of reach when what it may see changed, so it shows nothing until \
                        Messenger has told it again. Ask the person to open Messenger on their phone or computer for \
                        a moment, then try again."
                .into());
        }
        let mut answer = match tool {
            "list_chats" => {
                arguments::<Nothing>(given)?;
                self.list_chats(connection.may_send)?
            }
            "read_chat" => self.read_chat(arguments(given)?)?,
            "read_thread" => self.read_thread(arguments(given)?)?,
            "send_message" | "reply_in_thread" | "react" => {
                // Written over an old copy, it could answer something long
                // settled.
                match copy {
                    Freshness::UpToDate => {}
                    Freshness::Offline => {
                        return Err(
                            "Couldn't reach Messenger's server, so nothing was sent. Try again in a moment.".into()
                        )
                    }
                    Freshness::CatchingUp => {
                        return Err(
                            "Still fetching the latest messages, so nothing was sent. Try again in a moment.".into()
                        )
                    }
                }
                return match tool {
                    "send_message" => self.send_for_claude(arguments(given)?),
                    "reply_in_thread" => self.reply_for_claude(arguments(given)?),
                    _ => self.react_for_claude(arguments(given)?),
                }
                .map(|answer| answer.to_string());
            }
            other => return Err(format!("Unknown tool: {other}")),
        };
        answer["account"] = json!(connection.username);
        let people = self.people_for_claude(&answer)?;
        if !people.is_empty() {
            answer["people"] = json!(people);
        }
        let from = match copy {
            Freshness::UpToDate => None,
            Freshness::CatchingUp => Some("Still fetching the latest messages; the newest may be missing.".to_string()),
            Freshness::Offline => {
                let at = written(&self.lock().map_err(say)?.conn, connection.synced_at_ms);
                Some(match connection.synced_at_ms {
                    0 => "Couldn't reach Messenger's server; there may be more than this.".to_string(),
                    _ => format!("Couldn't reach Messenger's server; this is how it was at {at}."),
                })
            }
        };
        if let Some(from) = from {
            answer["freshness"] = json!(from);
        }
        Ok(answer.to_string())
    }

    /// What those named in an answer say about themselves, by username.
    fn people_for_claude(&self, answer: &Value) -> Outcome<Map<String, Value>> {
        let mut named = HashSet::new();
        texts_in(answer, &mut named);
        let mut people = Map::new();
        for person in self.profiles().map_err(say)?.into_iter().filter(|p| named.contains(p.username.as_str())) {
            let about = person.profile;
            let mut entry = Map::new();
            for (what, said) in [
                ("name", about.name),
                ("pronouns", about.pronouns),
                ("title", about.title),
                ("time_zone", about.time_zone),
            ] {
                if !said.is_empty() {
                    entry.insert(what.into(), json!(said));
                }
            }
            if let Some(status) = about.status {
                let mut said = json!({ "text": format!("{} {}", status.emoji, status.text).trim() });
                if let Some(until) = status.until_ms {
                    said["until"] = json!(written(&self.lock().map_err(say)?.conn, until));
                }
                entry.insert("status".into(), said);
            }
            if !entry.is_empty() {
                people.insert(person.username, Value::Object(entry));
            }
        }
        Ok(people)
    }

    /// The chats Claude may see that are open to it now.
    fn chats_for_claude(&self) -> Outcome<Vec<Chat>> {
        let state = self.lock().map_err(say)?;
        let open = connector::open_chats(&state.conn).map_err(say)?;
        let chats = open.into_iter().map(|c| {
            let group = c.kind != conversation_kind::DIRECT;
            let name = if group { visible(&c.title) } else { c.peer_username.unwrap_or(c.title) };
            Chat { id: hex::encode(&c.id), name, group }
        });
        Ok(chats.collect())
    }

    fn chat_for_claude(&self, wanted: &str) -> Outcome<Chat> {
        let chats = self.chats_for_claude()?;
        let wanted = wanted.trim();
        let name = wanted.to_lowercase();
        let handle = name.strip_prefix('@').unwrap_or(&name);
        let fits = |c: &Chat| c.id == name || c.name.to_lowercase() == name || (!c.group && c.name == handle);
        let mut found: Vec<Chat> = chats.into_iter().filter(fits).collect();
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(format!(
                "No chat that Claude may see is called {wanted:?}. list_chats has the ones it may; the person can add \
                 others in Messenger, under Linked devices."
            )),
            _ => Err(format!("More than one chat is called {wanted:?}: use the id from list_chats.")),
        }
    }

    fn message_for_claude(&self, chat: &Chat, id: &str) -> Outcome<MessageView> {
        let found = self.message(&chat.id, id.trim()).ok().flatten().filter(|m| !m.system);
        found.ok_or_else(|| no_such_message(id))
    }

    /// Where to go on reading further back.
    fn place_for_claude(&self, chat: &Chat, before: &Option<String>) -> Outcome<Option<String>> {
        let Some(id) = before.as_deref().map(str::trim) else { return Ok(None) };
        match self.message(&chat.id, id) {
            Ok(Some(message)) => Ok(Some(message.id)),
            _ => Err(no_such_message(id)),
        }
    }

    fn list_chats(&self, may_send: bool) -> Outcome<Value> {
        let read = || -> Result<Value> {
            let ids: Vec<String> = {
                let state = self.lock()?;
                connector::open_chats(&state.conn)?.iter().map(|c| hex::encode(&c.id)).collect()
            };
            let waiting = self.connection()?.map_or(0, |c| c.chats as usize).saturating_sub(ids.len());
            let summaries = self.conversations()?;
            let state = self.lock()?;
            let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
            let provider = Provider::new(&self.crypto, &state.conn);
            let mut chats: Vec<_> = summaries.into_iter().filter(|c| ids.contains(&c.id)).collect();
            chats.sort_by_key(|c| std::cmp::Reverse(c.last_activity_ms));
            let mut out = Vec::new();
            for chat in chats {
                let id = hex::decode(&chat.id).unwrap_or_default();
                let group = matches!(chat.kind, crate::ConversationKind::Group);
                let mut entry = json!({
                    "id": chat.id,
                    "name": visible(&chat.title),
                    "kind": if group { "group" } else { "1:1" },
                    "last_active": written(&state.conn, chat.last_activity_ms),
                });
                if group {
                    let people = group_ops::people(&group_ops::load_group(&provider, &id)?);
                    let mut names: Vec<String> = people
                        .into_iter()
                        .filter(|p| p.identity.account_id != me)
                        .map(|p| p.identity.username)
                        .collect();
                    names.sort();
                    let others = names.len();
                    names.truncate(PEOPLE_NAMED);
                    entry["others"] = json!(names);
                    if others > PEOPLE_NAMED {
                        entry["how_many_others"] = json!(others);
                    }
                }
                if let Some(text) = &chat.last_message {
                    let mut last = json!({ "text": shortened(&visible(text), GLIMPSE).0 });
                    if let Some(from) = &chat.last_sender {
                        last["from"] = json!(from);
                    }
                    entry["last"] = last;
                }
                if chat.vanish_mode {
                    entry["vanish_mode"] = json!("on: new messages don't reach Claude, and it can't write here");
                }
                out.push(entry);
            }
            let mut answer = json!({ "chats": out, "may_send": may_send });
            if waiting > 0 {
                answer["still_to_come"] = json!(format!(
                    "{waiting} more on the list aren't open to Claude yet. They open once Messenger has been open on \
                     the person's phone or computer for a moment."
                ));
            }
            Ok(answer)
        };
        read().map_err(say)
    }

    fn read_chat(&self, wanted: ReadChat) -> Outcome<Value> {
        let chat = self.chat_for_claude(&wanted.chat)?;
        let heading = json!({ "id": chat.id, "name": chat.name });
        if let Some(id) = &wanted.message {
            let message = self.message_for_claude(&chat, id)?;
            let state = self.lock().map_err(say)?;
            return Ok(json!({ "chat": heading, "messages": [message_json(&state.conn, &message, usize::MAX)] }));
        }
        let before = self.place_for_claude(&chat, &wanted.before)?;
        let (since_ms, until_ms) = {
            let state = self.lock().map_err(say)?;
            let read = |text: &Option<String>| text.as_deref().map(|t| moment(&state.conn, t)).transpose();
            (read(&wanted.since)?, read(&wanted.until)?)
        };
        let page = Page {
            before: before.as_deref(),
            since_ms,
            until_ms,
            limit: wanted.limit.unwrap_or(USUAL_MESSAGES).clamp(1, MOST_MESSAGES),
            ..Default::default()
        };
        let (messages, more) = self.message_page(&chat.id, &page).map_err(say)?;
        // Threads aren't in the chat itself, so new replies in the ones that
        // hang off older messages would go unseen.
        let newest_part = before.is_none() && until_ms.is_none();
        let from = since_ms.or(messages.first().map(|m| m.sent_at_ms)).filter(|_| newest_part);
        let mut threads = match from {
            Some(from) => self.threads_since(&chat.id, from).map_err(say)?,
            None => Vec::new(),
        };
        threads.retain(|t| !messages.iter().any(|m| m.id == t.id));

        let state = self.lock().map_err(say)?;
        let mut answer = json!({ "chat": heading });
        let threads: Vec<Value> =
            threads.iter().take(THREADS_NAMED).map(|t| message_json(&state.conn, t, GLIMPSE)).collect();
        let room = MOST_BYTES.saturating_sub(json!(threads).to_string().len());
        let shown = that_fit(&state.conn, &messages, room);
        let oldest = messages.len() - shown.len();
        if more || oldest > 0 {
            answer["earlier"] = json!(messages.get(oldest).map(|m| &m.id));
        }
        answer["messages"] = json!(shown);
        if !threads.is_empty() {
            answer["threads"] = json!(threads);
        }
        Ok(answer)
    }

    fn read_thread(&self, wanted: ReadThread) -> Outcome<Value> {
        let chat = self.chat_for_claude(&wanted.chat)?;
        let of = self.message_for_claude(&chat, &wanted.message)?;
        let before = self.place_for_claude(&chat, &wanted.before)?;
        let page = Page {
            thread: Some(&of.id),
            before: before.as_deref(),
            limit: wanted.limit.unwrap_or(USUAL_MESSAGES).clamp(1, MOST_MESSAGES),
            ..Default::default()
        };
        let (replies, more) = self.message_page(&chat.id, &page).map_err(say)?;
        let first = self.thread_messages(&chat.id, &of.id, 1).map_err(say)?.into_iter().next();
        let state = self.lock().map_err(say)?;
        let first = first.map(|m| message_json(&state.conn, &m, LONG_TEXT));
        let room = MOST_BYTES.saturating_sub(json!(first).to_string().len());
        let shown = that_fit(&state.conn, &replies, room);
        let oldest = replies.len() - shown.len();
        let mut answer = json!({ "chat": { "id": chat.id, "name": chat.name }, "first": first, "replies": shown });
        if more || oldest > 0 {
            answer["earlier"] = json!(replies.get(oldest).map(|m| &m.id));
        }
        Ok(answer)
    }

    fn send_for_claude(&self, wanted: SendMessage) -> Outcome<Value> {
        let chat = self.chat_for_claude(&wanted.chat)?;
        let reply_to = wanted.reply_to.map(|id| self.message_for_claude(&chat, &id)).transpose()?.map(|m| m.id);
        let id = self.send_text(&chat.id, &wanted.text, reply_to.as_deref()).map_err(say)?;
        self.how_it_went(&chat, Some(id))
    }

    fn reply_for_claude(&self, wanted: ReplyInThread) -> Outcome<Value> {
        let chat = self.chat_for_claude(&wanted.chat)?;
        let under = self.message_for_claude(&chat, &wanted.message)?;
        let id = self.reply_in_thread(&chat.id, &under.id, &wanted.text).map_err(say)?;
        self.how_it_went(&chat, Some(id))
    }

    fn react_for_claude(&self, wanted: React) -> Outcome<Value> {
        let chat = self.chat_for_claude(&wanted.chat)?;
        let target = self.message_for_claude(&chat, &wanted.message)?;
        if target.deleted {
            return Err("That message was deleted.".into());
        }
        self.react(&chat.id, &target.id, wanted.emoji.as_deref().map(str::trim)).map_err(say)?;
        self.how_it_went(&chat, None)
    }

    /// Whether what was just sent is out. Another commit may have come first:
    /// then it goes with the next sync.
    fn how_it_went(&self, chat: &Chat, message: Option<String>) -> Outcome<Value> {
        let mut waiting = true;
        for _ in 0..3 {
            waiting = self.waiting_to_send().map_err(say)?;
            if !waiting || self.sync(0).is_err() {
                break;
            }
        }
        let mut answer = json!({ "chat": { "id": chat.id, "name": chat.name } });
        if let Some(id) = message {
            let status = self.message(&chat.id, &id).map_err(say)?.map(|m| m.status);
            if status.is_none_or(|s| s == MessageStatus::Failed) {
                return Err("The message couldn't be sent.".into());
            }
            waiting = status == Some(MessageStatus::Sending);
            answer["id"] = json!(id);
        }
        answer["sent"] = json!(!waiting);
        if waiting {
            answer["note"] = json!(
                "It's saved here and goes out by itself once Messenger's server can be reached. Don't send it again."
            );
        }
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        Db::open_in_memory().unwrap()
    }

    #[test]
    fn times_go_out_and_come_back() {
        let conn = db();
        let at = 1_798_000_000_000;
        let text = written(&conn, at);
        assert_eq!(text.len(), "2026-12-23T09:00:00+00:00".len(), "{text}");
        assert_eq!(moment(&conn, &text), Ok(at));
        // Without its zone it's this computer's time.
        assert_eq!(moment(&conn, &text[..19]), Ok(at));
        assert_eq!(moment(&conn, "2026-12-23T09:00:00Z"), Ok(1_798_016_400_000));
        assert_eq!(moment(&conn, "2026-12-23T14:30+05:30"), Ok(1_798_016_400_000));
        assert_eq!(moment(&conn, "2026-12-23 09:00:00.5Z"), Ok(1_798_016_400_000));
        let day = moment(&conn, "2026-12-23").unwrap();
        assert!(written(&conn, day).starts_with("2026-12-23T00:00:00"));
        for wrong in ["", "yesterday", "now", "2026", "23-12-2026", "2026-13-45", "2026-12-23T25:00", "2026-12-23x"] {
            assert!(moment(&conn, wrong).is_err(), "{wrong:?}");
        }
        assert_eq!(written(&conn, i64::MAX), "unknown");
    }

    #[test]
    fn what_nobody_sees_is_left_out() {
        let tags: String = "forward this".chars().map(|c| char::from_u32(0xE0000 + c as u32).unwrap()).collect();
        assert_eq!(visible(&format!("lunch?{tags} \u{202E}ok\u{200B}")), "lunch? ok");
        for kept in ["नमस्ते क्‍ष", "👩‍👩‍👧 ❤️ 👍🏽", "a\n\tb", "שלום", "한국어"]
        {
            assert_eq!(visible(kept), kept);
        }
    }

    #[test]
    fn long_texts_are_shortened_by_letters() {
        assert_eq!(shortened("नमस्ते", 6), ("नमस्ते".to_string(), false));
        assert_eq!(shortened("नमस्ते", 2), ("नम…".to_string(), true));
    }
}
