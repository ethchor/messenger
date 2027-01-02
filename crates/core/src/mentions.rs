//! Mentions in groups ("@maya", "@everyone"), what each group notifies for,
//! and the words a person wants to hear about (docs/TEAMS.md).
//!
//! The sender's core finds the mentions in the text, so the apps, the CLI
//! and captions need nothing of their own. Each receiver checks where they
//! sit, and works out whether the message is for us: it mentions us, uses one
//! of our keywords, answers one of our messages, or is in a thread we follow.
//! That's what a group set to "Mentions and replies" notifies for.
//!
//! 1:1 chats have no mentions: everything in them is for us.

use std::{collections::HashMap, ops::Range};

use messenger_protocol::v1::{setting::Kind, Mention};
use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    client::{Client, Ctx},
    formatting,
    links::Link,
    mls::{self as group_ops},
    rules, settings,
    store::{self, conversation_kind, ConversationRow},
    Error, Result,
};

/// "@everyone": nobody can sign up with this name.
pub(crate) const EVERYONE: &str = messenger_protocol::RESERVED_USERNAMES[0];

/// Most mentions kept of one message.
const MAX_MENTIONS: usize = 100;
/// Most keywords, and the longest one, in characters.
pub const MAX_KEYWORDS: usize = 20;
const MAX_KEYWORD_CHARS: usize = 40;
/// Groups with more people than this ask before `@everyone` goes out.
const EVERYONE_ASKS_ABOVE: usize = 6;

/// What a row in `mentions` is.
pub(crate) mod kind {
    pub const PERSON: i64 = 0;
    pub const EVERYONE: i64 = 1;
    /// One of our keywords. Only this device knows.
    pub const KEYWORD: i64 = 2;
}

/// Why a message is for us (`why` in `for_us`).
mod why {
    pub const MENTION: i64 = 1;
    pub const EVERYONE: i64 = 2;
    pub const KEYWORD: i64 = 3;
    /// It answers one of our messages.
    pub const REPLY: i64 = 4;
    /// It's in a thread we follow.
    pub const THREAD: i64 = 5;
}

/// What a group notifies for. A mute silences it whatever this says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NotificationLevel {
    #[default]
    All,
    /// Only what's for us: mentions, keywords, replies.
    ForUs,
}

/// A piece of a message's text. The apps draw them one after the other.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextRun {
    pub text: String,
    /// "@maya": the username it mentions; "everyone" for `@everyone`.
    pub mention: Option<String>,
    /// It's what makes the message for us: our name, `@everyone`, or one of
    /// our keywords.
    pub for_us: bool,
    /// A web address: where it goes, always http or https (see links.rs).
    pub link: Option<String>,
    /// How it looks (see formatting.rs).
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
}

/// Someone in a group, as mentions need them.
struct Person {
    account_id: Vec<u8>,
    username: String,
}

/// A mention, or one of our keywords, at its place in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    start: usize,
    length: usize,
    kind: i64,
    account_id: Vec<u8>,
    username: String,
}

impl Found {
    fn end(&self) -> usize {
        self.start + self.length
    }

    fn to_proto(&self) -> Mention {
        Mention {
            account_id: self.account_id.clone(),
            everyone: self.kind == kind::EVERYONE,
            user_group: String::new(),
            start: self.start as u32,
            length: self.length as u32,
        }
    }
}

// ---- finding them ----

/// Whether `@` after this character belongs to something else: an email
/// address or a link.
fn joins(before: char) -> bool {
    (before.is_alphanumeric() && !unspaced(before)) || matches!(before, '@' | '/' | '=')
}

/// Whether a name can stop here. A full stop or an underscore ends one, as
/// in "ask @maya.", unless more letters come after it: "@maya.k" is someone
/// else.
fn name_ends(rest: &str) -> bool {
    !rest.trim_start_matches(['.', '_']).starts_with(|c: char| c.is_ascii_alphanumeric())
}

/// The mentions in `text`, in order: the longest name that fits, of someone
/// in the group.
fn find(text: &str, people: &[Person]) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let mut before = None;
    for (at, c) in text.char_indices() {
        let starts = c == '@' && !before.is_some_and(joins);
        before = Some(c);
        if !starts || found.len() == MAX_MENTIONS {
            continue;
        }
        let rest = &text[at + 1..];
        let fits = |name: &str| {
            rest.get(..name.len()).is_some_and(|t| t.eq_ignore_ascii_case(name)) && name_ends(&rest[name.len()..])
        };
        if fits(EVERYONE) {
            found.push(Found {
                start: at,
                length: 1 + EVERYONE.len(),
                kind: kind::EVERYONE,
                account_id: Vec::new(),
                username: EVERYONE.into(),
            });
        } else if let Some(p) = people.iter().filter(|p| fits(&p.username)).max_by_key(|p| p.username.len()) {
            found.push(Found {
                start: at,
                length: 1 + p.username.len(),
                kind: kind::PERSON,
                account_id: p.account_id.clone(),
                username: p.username.clone(),
            });
        }
    }
    found
}

/// Of the mentions a message came with, those that are where they say, name
/// someone in the group, and read as that name: a message can't show "@maya"
/// and mention someone else.
fn check(text: &str, mentions: &[Mention], people: &[Person]) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for m in mentions.iter().take(MAX_MENTIONS) {
        let (kind, account_id, username) = if m.everyone {
            (kind::EVERYONE, Vec::new(), EVERYONE)
        } else {
            match people.iter().find(|p| p.account_id == m.account_id) {
                Some(p) => (kind::PERSON, p.account_id.clone(), p.username.as_str()),
                None => continue,
            }
        };
        let (start, length) = (m.start as usize, m.length as usize);
        let reads_so = text
            .get(start..start.saturating_add(length))
            .and_then(|t| t.strip_prefix('@'))
            .is_some_and(|name| name.eq_ignore_ascii_case(username));
        if reads_so && !found.last().is_some_and(|last| start < last.end()) {
            found.push(Found { start, length, kind, account_id, username: username.into() });
        }
    }
    found
}

/// Letters of scripts written without spaces, or with endings joined on: a
/// keyword in one is looked for anywhere.
pub(crate) fn unspaced(c: char) -> bool {
    matches!(c,
        '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' // Thai, Lao, Burmese, Khmer
        | '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' // Japanese, Chinese
        | '\u{AC00}'..='\u{D7AF}' | '\u{20000}'..='\u{3FFFF}') // Korean, rarer Chinese
}

/// Whether two neighbouring characters are in one word.
fn one_word(a: char, b: char) -> bool {
    a.is_alphanumeric() && b.is_alphanumeric() && !unspaced(a) && !unspaced(b)
}

/// How much of `text` is `word` (in lowercase), if it starts with it.
fn starts_with(text: &str, word: &str) -> Option<usize> {
    let mut rest = word;
    for (at, c) in text.char_indices() {
        if rest.is_empty() {
            return Some(at);
        }
        for lower in c.to_lowercase() {
            rest = rest.strip_prefix(lower)?;
        }
    }
    rest.is_empty().then_some(text.len())
}

/// Where our keywords are in `text`: whole words, in any case, outside the
/// mentions already `found`.
fn find_keywords(text: &str, keywords: &[String], found: &[Found]) -> Vec<Found> {
    let mut hits: Vec<Found> = Vec::new();
    let mut before = None;
    for (at, c) in text.char_indices() {
        let previous = before.replace(c);
        if previous.is_some_and(|p| one_word(p, c)) || hits.last().is_some_and(|h| at < h.end()) {
            continue;
        }
        let longest = keywords
            .iter()
            .filter_map(|word| starts_with(&text[at..], word))
            .filter(|len| {
                let (word, rest) = text[at..].split_at(*len);
                !word.chars().next_back().zip(rest.chars().next()).is_some_and(|(a, b)| one_word(a, b))
            })
            .max();
        if let Some(length) = longest {
            if !found.iter().any(|f| at < f.end() && f.start < at + length) {
                hits.push(Found {
                    start: at,
                    length,
                    kind: kind::KEYWORD,
                    account_id: Vec::new(),
                    username: String::new(),
                });
            }
        }
        if hits.len() == MAX_MENTIONS {
            break;
        }
    }
    hits
}

/// The name being typed when the text before the cursor ends in a mention
/// not finished yet: "ma" for "ask @ma", empty right after "@". Apps show
/// the group's people whose names start with it.
pub fn mention_being_typed(before_cursor: &str) -> Option<String> {
    let at = before_cursor.rfind('@')?;
    let name = &before_cursor[at + 1..];
    let ok = !before_cursor[..at].chars().next_back().is_some_and(joins)
        && name.len() <= 32
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
    ok.then(|| name.to_ascii_lowercase())
}

/// What means something in a text: its mentions, our keywords and its links,
/// in order. Each comes with how it's drawn, but for the text itself (see
/// formatting.rs).
pub(crate) fn special(
    text: &str,
    found: &[Found],
    links: &[Link],
    me: &[u8],
    outgoing: bool,
) -> Vec<(Range<usize>, TextRun)> {
    let for_us = |f: &Found| match f.kind {
        kind::PERSON => f.account_id == me,
        _ => !outgoing,
    };
    // A link stays in one piece, to be tapped anywhere. A keyword in it still
    // shows.
    let within = |f: &Found, l: &Link| f.start < l.end && l.start < f.end();
    let mut special: Vec<(Range<usize>, TextRun)> = links
        .iter()
        .map(|l| {
            let for_us = found.iter().any(|f| within(f, l) && for_us(f));
            (l.start..l.end, TextRun { for_us, link: Some(l.address.clone()), ..Default::default() })
        })
        .collect();
    special.extend(found.iter().filter(|f| !links.iter().any(|l| within(f, l))).map(|f| {
        let mention = (f.kind != kind::KEYWORD).then(|| f.username.clone());
        (f.start..f.end(), TextRun { mention, for_us: for_us(f), ..Default::default() })
    }));
    special.sort_by_key(|(at, _)| at.start);
    let mut ended = 0;
    special.retain(|(at, _)| {
        let fits = at.start >= ended && at.start < at.end && text.get(at.clone()).is_some();
        if fits {
            ended = at.end;
        }
        fits
    });
    special
}

// ---- keeping them ----

fn people(ctx: &Ctx<'_>, conv: &ConversationRow) -> Result<Vec<Person>> {
    let group = group_ops::load_group(ctx.provider, &conv.id)?;
    Ok(group_ops::people(&group)
        .into_iter()
        .map(|m| Person { account_id: m.identity.account_id, username: m.identity.username })
        .collect())
}

/// The mentions in a text we're sending. A name in code is only code.
pub(crate) fn in_our_text(ctx: &Ctx<'_>, conv: &ConversationRow, text: &str) -> Result<Vec<Found>> {
    if conv.kind != conversation_kind::GROUP || !text.contains('@') {
        return Ok(Vec::new());
    }
    let mut found = find(text, &people(ctx, conv)?);
    let code = formatting::code(text);
    found.retain(|f| !code.iter().any(|c| c.contains(&f.start)));
    let everyone = rules::of(ctx.conn, &conv.id)?.may_mention_everyone(&ctx.account.account_id);
    if !everyone && ctx.fault != Some(rules::BREAK_THE_RULES) {
        found.retain(|f| f.kind != kind::EVERYONE);
    }
    Ok(found)
}

/// The mentions in a text we received, and where our keywords are in it.
fn in_their_text(
    ctx: &Ctx<'_>,
    conv: &ConversationRow,
    text: &str,
    mentions: &[Mention],
    ours: bool,
) -> Result<Vec<Found>> {
    let mut found = if mentions.is_empty() { Vec::new() } else { check(text, mentions, &people(ctx, conv)?) };
    if !ours {
        let hits = find_keywords(text, &keywords(ctx.conn)?, &found);
        found.extend(hits);
        found.sort_by_key(|f| f.start);
    }
    Ok(found)
}

pub(crate) fn to_proto(found: &[Found]) -> Vec<Mention> {
    found.iter().filter(|f| f.kind != kind::KEYWORD).map(Found::to_proto).collect()
}

/// Puts a message's mentions in place of any it had.
pub(crate) fn keep(conn: &Connection, conversation_id: &[u8], content_id: &[u8], found: &[Found]) -> Result<()> {
    forget(conn, conversation_id, content_id)?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO mentions (conversation_id, content_id, start, length, kind, account_id, username) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for f in found {
        insert.execute(params![
            conversation_id,
            content_id,
            f.start as i64,
            f.length as i64,
            f.kind,
            f.account_id,
            f.username
        ])?;
    }
    Ok(())
}

pub(crate) fn forget(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<()> {
    conn.execute(
        "DELETE FROM mentions WHERE conversation_id = ?1 AND content_id = ?2",
        params![conversation_id, content_id],
    )?;
    Ok(())
}

fn found_in_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Found> {
    Ok(Found {
        start: r.get::<_, i64>(1)?.max(0) as usize,
        length: r.get::<_, i64>(2)?.max(0) as usize,
        kind: r.get(3)?,
        account_id: r.get(4)?,
        username: r.get(5)?,
    })
}

/// A message's mentions, in order.
pub(crate) fn of_message(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<Vec<Found>> {
    let mut stmt = conn.prepare_cached(
        "SELECT content_id, start, length, kind, account_id, username FROM mentions \
         WHERE conversation_id = ?1 AND content_id = ?2 ORDER BY start",
    )?;
    let rows = stmt.query_map(params![conversation_id, content_id], found_in_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The mentions in a page's messages (see [`store::page_of`]), by message.
pub(crate) fn on_page(conn: &Connection, conversation_id: &[u8], page: &str) -> Result<HashMap<Vec<u8>, Vec<Found>>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT content_id, start, length, kind, account_id, username FROM mentions \
         WHERE conversation_id = ?1 AND content_id IN {} ORDER BY content_id, start",
        store::ON_PAGE
    ))?;
    let mut found: HashMap<Vec<u8>, Vec<Found>> = HashMap::new();
    for row in stmt.query_map(params![conversation_id, page], |r| Ok((r.get(0)?, found_in_row(r)?)))? {
        let (message, one) = row?;
        found.entry(message).or_default().push(one);
    }
    Ok(found)
}

/// A message came into a group: keeps its mentions, and notes if it's for
/// us. Returns whether it counts as unread and can notify: a reply that shows
/// only in its thread when it's for us, anything else always.
pub(crate) fn received(
    ctx: &Ctx<'_>,
    conv: &ConversationRow,
    content_id: &[u8],
    (text, mentions): (&str, &[Mention]),
    only_in_thread: bool,
    ours: bool,
) -> Result<bool> {
    let found = in_their_text(ctx, conv, text, mentions, ours)?;
    keep(ctx.conn, &conv.id, content_id, &found)?;
    let reason = if ours { None } else { why_for_us(ctx, &conv.id, content_id, &found)? };
    if let Some(reason) = reason {
        ctx.conn.execute(
            "INSERT OR REPLACE INTO for_us (conversation_id, content_id, why) VALUES (?1, ?2, ?3)",
            params![conv.id, content_id, reason],
        )?;
    }
    Ok(!only_in_thread || reason.is_some())
}

/// A message in a group was edited: the new text's mentions take the place
/// of the old. If nothing in it is for us any more, it stops counting as
/// such; a mention added this way tells nobody.
pub(crate) fn edited(
    ctx: &Ctx<'_>,
    conv: &ConversationRow,
    content_id: &[u8],
    (text, mentions): (&str, &[Mention]),
    ours: bool,
) -> Result<()> {
    if conv.kind != conversation_kind::GROUP {
        return Ok(());
    }
    let found = in_their_text(ctx, conv, text, mentions, ours)?;
    keep(ctx.conn, &conv.id, content_id, &found)?;
    match why_for_us(ctx, &conv.id, content_id, &found)? {
        Some(reason) => ctx.conn.execute(
            "UPDATE for_us SET why = ?3 WHERE conversation_id = ?1 AND content_id = ?2",
            params![conv.id, content_id, reason],
        )?,
        None => ctx.conn.execute(
            "DELETE FROM for_us WHERE conversation_id = ?1 AND content_id = ?2",
            params![conv.id, content_id],
        )?,
    };
    Ok(())
}

/// Why someone else's message in a group is for us, if it is.
fn why_for_us(ctx: &Ctx<'_>, conversation_id: &[u8], content_id: &[u8], found: &[Found]) -> Result<Option<i64>> {
    let me = &ctx.account.account_id;
    if found.iter().any(|f| f.kind == kind::PERSON && f.account_id == *me) {
        return Ok(Some(why::MENTION));
    }
    // What it answers is ours; its thread, if we have that; and whether it
    // shows nowhere else.
    let (answers_us, thread, only_there): (bool, Option<Vec<u8>>, bool) = ctx
        .conn
        .query_row(
            &format!(
                "SELECT EXISTS (SELECT 1 FROM messages r WHERE r.conversation_id = m.conversation_id \
                 AND r.content_id = m.reply_to AND r.outgoing = 1), CASE WHEN {} THEN m.thread_root END, ({}) \
                 FROM messages m WHERE m.conversation_id = ?1 AND m.content_id = ?2",
                store::IN_KNOWN_THREAD,
                store::ONLY_IN_THREAD
            ),
            params![conversation_id, content_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .unwrap_or_default();
    let follows = match &thread {
        Some(root) => store::follows_thread(ctx.conn, conversation_id, root, me)?,
        None => false,
    };
    // In a thread, @everyone means everyone in the thread.
    if found.iter().any(|f| f.kind == kind::EVERYONE) && (!only_there || follows) {
        return Ok(Some(why::EVERYONE));
    }
    if found.iter().any(|f| f.kind == kind::KEYWORD) {
        return Ok(Some(why::KEYWORD));
    }
    Ok(if answers_us {
        Some(why::REPLY)
    } else if follows {
        Some(why::THREAD)
    } else {
        None
    })
}

/// How many unread messages in a chat are for us.
pub(crate) fn unread_for_us(conn: &Connection, conversation_id: &[u8]) -> Result<u32> {
    Ok(conn
        .prepare_cached(
            "SELECT COUNT(*) FROM messages m JOIN for_us f ON f.conversation_id = m.conversation_id \
             AND f.content_id = m.content_id WHERE m.conversation_id = ?1 AND m.unread = 1",
        )?
        .query_row(params![conversation_id], |r| r.get(0))?)
}

// ---- what each group notifies for ----

/// The setting's value for a group that notifies only for what's for us.
const FOR_US_ONLY: &[u8] = &[1];
/// And for a quiet one that notifies for everything all the same.
const EVERYTHING: &[u8] = &[2];

/// What a group notifies for: what we picked, or else everything. In a quiet
/// one (see rules.rs) that's only what's for us.
pub(crate) fn level(conn: &Connection, conversation_id: &[u8]) -> Result<NotificationLevel> {
    let picked = settings::get(conn, Kind::Level, conversation_id)?;
    Ok(level_of(&picked, rules::of(conn, conversation_id)?.known.quiet))
}

/// The same, for what was picked ([`Kind::Level`]), if anything, in a quiet
/// group or another.
pub(crate) fn level_of(picked: &[u8], quiet: bool) -> NotificationLevel {
    match picked {
        FOR_US_ONLY => NotificationLevel::ForUs,
        EVERYTHING => NotificationLevel::All,
        _ if quiet => NotificationLevel::ForUs,
        _ => NotificationLevel::All,
    }
}

// ---- keywords ----

/// As kept: lowercase, with single spaces.
fn clean_keyword(word: &str) -> Option<String> {
    let word = word.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let chars = word.chars().count();
    let ok = chars > 0 && chars <= MAX_KEYWORD_CHARS && word.chars().any(char::is_alphanumeric);
    ok.then_some(word)
}

pub(crate) fn keywords(conn: &Connection) -> Result<Vec<String>> {
    let words = settings::items(conn, Kind::Keyword)?;
    Ok(words.into_iter().filter_map(|w| String::from_utf8(w).ok()).filter(|w| !w.is_empty()).collect())
}

impl Client {
    /// Sets what a group notifies for, here and on our other devices.
    pub fn set_notification_level(&self, conversation_id: &str, level: NotificationLevel) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        self.change_setting(|ctx| {
            let conv = store::conversation(ctx.conn, &id)?.ok_or(Error::ConversationNotFound)?;
            if conv.kind != conversation_kind::GROUP {
                return Err(Error::InvalidInput("a 1:1 chat notifies for everything, unless it's muted".into()));
            }
            let value = match level {
                NotificationLevel::All if rules::of(ctx.conn, &id)?.known.quiet => EVERYTHING,
                NotificationLevel::All => &[],
                NotificationLevel::ForUs => FOR_US_ONLY,
            };
            settings::set(ctx, Kind::Level, &id, value)
        })
    }

    /// Words that count as a mention of us when someone uses them in a
    /// group. Only our own devices know them.
    pub fn keywords(&self) -> Result<Vec<String>> {
        keywords(&self.lock()?.conn)
    }

    /// Adds a keyword: a word or a few, matched whole and in any case. It
    /// counts for messages from now on. At most [`MAX_KEYWORDS`].
    pub fn add_keyword(&self, word: &str) -> Result<()> {
        let word = clean_keyword(word)
            .ok_or_else(|| Error::InvalidInput(format!("a keyword is a word of up to {MAX_KEYWORD_CHARS} letters")))?;
        self.change_setting(|ctx| {
            let known = keywords(ctx.conn)?;
            if known.len() >= MAX_KEYWORDS && !known.contains(&word) {
                return Err(Error::InvalidInput(format!("you can have up to {MAX_KEYWORDS} keywords")));
            }
            settings::set(ctx, Kind::Keyword, word.as_bytes(), &[1])
        })
    }

    pub fn remove_keyword(&self, word: &str) -> Result<()> {
        let Some(word) = clean_keyword(word) else { return Ok(()) };
        self.change_setting(|ctx| settings::set(ctx, Kind::Keyword, word.as_bytes(), &[]))
    }

    pub(crate) fn change_setting(&self, change: impl FnOnce(&Ctx<'_>) -> Result<bool>) -> Result<()> {
        if self.with_tx(change)? {
            self.send_unless_left();
        }
        Ok(())
    }

    /// How many people `@everyone` in `text` would notify, when that's
    /// enough to ask first ("Notify all 24?"). `None`: just send it.
    pub fn everyone_to_ask_about(&self, conversation_id: &str, text: &str) -> Result<Option<u32>> {
        let id = self.chat_id(conversation_id)?;
        self.with_tx(|ctx| {
            let conv = store::conversation(ctx.conn, &id)?.ok_or(Error::ConversationNotFound)?;
            let everyone = in_our_text(ctx, &conv, text)?.iter().any(|f| f.kind == kind::EVERYONE);
            let people = conv.member_count as usize;
            Ok((everyone && people > EVERYONE_ASKS_ABOVE).then_some(people as u32 - 1))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people(names: &[&str]) -> Vec<Person> {
        names.iter().map(|n| Person { account_id: n.as_bytes().to_vec(), username: (*n).into() }).collect()
    }

    /// What's found, as "username@start+length".
    fn found(text: &str, names: &[&str]) -> Vec<String> {
        find(text, &people(names)).iter().map(|f| format!("{}@{}+{}", f.username, f.start, f.length)).collect()
    }

    #[test]
    fn names_are_found_where_a_person_would_see_one() {
        let team = ["maya", "maya.k", "sam", "sam_2"];
        assert_eq!(found("@maya can you look?", &team), ["maya@0+5"]);
        assert_eq!(found("Hi @Maya, and @sam!", &team), ["maya@3+5", "sam@14+4"]);
        // The longest name that fits, and a full stop after one.
        assert_eq!(found("ask @maya.k or @maya.", &team), ["maya.k@4+7", "maya@15+5"]);
        assert_eq!(found("@sam_2 not @sam", &team), ["sam_2@0+6", "sam@11+4"]);
        // Someone else's name, an email address, a link.
        let none =
            ["@mayara", "@maya.b", "@sam_3", "me@maya", "josé@maya.com", "https://x.example/@maya", "@", "@ maya"];
        for text in none {
            assert_eq!(found(text, &team), Vec::<String>::new(), "{text}");
        }
        // Between other marks, and in text without spaces.
        assert_eq!(found("(@maya) _@sam_ 你好@maya你好", &team), ["maya@1+5", "sam@9+4", "maya@21+5"]);
        assert_eq!(found("@everyone lunch? @Everyone.", &[]), ["everyone@0+9", "everyone@17+9"]);
        assert_eq!(found(&"@sam ".repeat(150), &team).len(), MAX_MENTIONS);
    }

    #[test]
    fn mentions_that_dont_fit_are_left_out() {
        let team = people(&["maya", "sam"]);
        let text = "é @maya and @sam";
        let at = |who: &str, start: u32, length: u32| Mention {
            account_id: who.as_bytes().to_vec(),
            start,
            length,
            ..Default::default()
        };
        let good = [at("maya", 3, 5), at("sam", 13, 4)];
        assert_eq!(check(text, &good, &team).len(), 2);
        assert_eq!(check(text, &to_proto(&check(text, &good, &team)), &team), check(text, &good, &team));
        let everyone = Mention { everyone: true, start: 3, length: 5, ..Default::default() };
        for (bad, why) in [
            (at("sam", 3, 5), "someone else's name"),
            (everyone, "@everyone behind a name"),
            (at("zoe", 3, 5), "not in the group"),
            (at("maya", 3, 50), "past the end"),
            (at("maya", u32::MAX, u32::MAX), "far past the end"),
            (at("maya", 1, 5), "inside a letter"),
            (at("maya", 4, 4), "not at an @"),
            (at("maya", 3, 0), "empty"),
        ] {
            assert_eq!(check(text, &[bad], &team), [], "{why}");
        }
        // Overlapping: the first stays.
        assert_eq!(check(text, &[at("maya", 3, 5), at("sam", 3, 5)], &team).len(), 1);
    }

    #[test]
    fn keywords_are_whole_words_in_any_case() {
        let hits = |text: &str, words: &[&str]| -> Vec<String> {
            let words: Vec<String> = words.iter().map(|w| clean_keyword(w).unwrap()).collect();
            find_keywords(text, &words, &[]).iter().map(|f| text[f.start..f.end()].to_string()).collect()
        };
        assert_eq!(
            hits("Vimu, is the DESIGN review today? design reviews", &["vimu", "Design  review"]),
            ["Vimu", "DESIGN review"]
        );
        assert_eq!(hits("redesign designs design-led", &["design"]), ["design"]);
        assert_eq!(hits("Émile and émile's", &["émile"]), ["Émile", "émile"]);
        // One letter that gets longer in lowercase.
        assert_eq!(hits("İstanbul x", &["i\u{307}stanbul"]), ["İstanbul"]);
        assert_eq!(hits("我们的设计很好", &["设计"]), ["设计"]);
        assert_eq!(hits("디자인이 좋아요", &["디자인"]), ["디자인"]);
        assert_eq!(clean_keyword("  "), None);
        assert_eq!(clean_keyword("—"), None);
        // A keyword inside a mention is the mention.
        let team = people(&["maya"]);
        let mention = find("@maya hi maya", &team);
        assert_eq!(find_keywords("@maya hi maya", &["maya".into()], &mention).len(), 1);
    }

    /// How a text of one part is drawn. Empty: just as it is.
    fn drawn(text: &str, found: &[Found], me: &[u8], outgoing: bool) -> Vec<TextRun> {
        let special = special(text, found, &crate::links::find(text), me, outgoing);
        let mut blocks = formatting::blocks(text, &special);
        assert!(blocks.len() <= 1, "{blocks:?}");
        blocks.pop().map(|b| b.runs).unwrap_or_default()
    }

    #[test]
    fn text_comes_back_in_pieces() {
        let team = people(&["maya", "sam"]);
        let text = "Hi @maya, ask @sam";
        let pieces = drawn(text, &find(text, &team), b"maya", false);
        let run = |text: &str, mention: Option<&str>, for_us| TextRun {
            text: text.into(),
            mention: mention.map(Into::into),
            for_us,
            ..Default::default()
        };
        assert_eq!(
            pieces,
            [
                run("Hi ", None, false),
                run("@maya", Some("maya"), true),
                run(", ask ", None, false),
                run("@sam", Some("sam"), false)
            ]
        );
        assert_eq!(pieces.iter().map(|p| p.text.as_str()).collect::<String>(), text);
        assert_eq!(drawn("nothing here", &[], b"maya", false), []);
        // Our own @everyone isn't for us.
        let all = find("@everyone", &team);
        assert!(drawn("@everyone", &all, b"maya", false)[0].for_us);
        assert!(!drawn("@everyone", &all, b"maya", true)[0].for_us);
        // What's kept of a text that has changed since doesn't fit any more.
        assert_eq!(drawn("Hi", &find(text, &team), b"maya", false), []);
        assert_eq!(drawn("Hi éééééé", &find(text, &team), b"maya", false), []);
    }

    #[test]
    fn a_link_is_one_piece_whatever_is_in_it() {
        // Each piece as [text], with @ for a mention, ! for us, > for a link.
        let pieces = |text: &str, keywords: &[&str]| {
            let mut found = find(text, &people(&["maya", "sam"]));
            let words: Vec<String> = keywords.iter().map(|k| k.to_string()).collect();
            found.extend(find_keywords(text, &words, &found));
            found.sort_by_key(|f| f.start);
            let pieces = drawn(text, &found, b"maya", false);
            assert!(pieces.is_empty() || pieces.iter().map(|p| p.text.as_str()).collect::<String>() == text);
            let mark = |on: bool, mark: &'static str| if on { mark } else { "" };
            pieces
                .iter()
                .map(|p| {
                    let marks = [mark(p.mention.is_some(), "@"), mark(p.for_us, "!"), mark(p.link.is_some(), ">")];
                    format!("[{}{}]", marks.concat(), p.text)
                })
                .collect::<String>()
        };
        assert_eq!(pieces("see example.com/a.", &[]), "[see ][>example.com/a][.]");
        assert_eq!(pieces("https://example.com", &[]), "[>https://example.com]");
        assert_eq!(pieces("@maya https://example.com @sam", &[]), "[@!@maya][ ][>https://example.com][ ][@@sam]");
        // Our keyword in a link: all of it still opens, and it still shows.
        assert_eq!(pieces("Github: github.com/x", &["github"]), "[!Github][: ][!>github.com/x]");
        assert_eq!(pieces("https://example.com/?a=1&@maya", &[]), "[!>https://example.com/?a=1&@maya]");
        assert_eq!(pieces("nothing here", &[]), "");
    }

    #[test]
    fn a_name_being_typed() {
        assert_eq!(mention_being_typed("ask @ma").as_deref(), Some("ma"));
        assert_eq!(mention_being_typed("ask @MA").as_deref(), Some("ma"));
        assert_eq!(mention_being_typed("@").as_deref(), Some(""));
        for text in ["", "ask maya", "me@ma", "ask @maya now", "@é"] {
            assert_eq!(mention_being_typed(text), None, "{text}");
        }
    }
}
