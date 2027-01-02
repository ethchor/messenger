//! Finding messages: by the words in them, who wrote them, their chat, the
//! day, and what else is in them.
//!
//! The words are kept in an index in the database, encrypted like the rest of
//! it. Triggers there see to it that nothing is missed, whatever changes a
//! message (see the migration in store.rs): what's deleted leaves the index
//! in the same step, and what's new waits in a list until someone looks for
//! something, or until there's a whole batch of it.
//!
//! What counts as a word is decided here, for the index and for what's typed
//! alike: small letters, no accents, and in scripts without spaces each
//! character by itself. The index only cuts at the spaces between them. So
//! what's marked in a result is what was found.

use std::{collections::HashSet, ops::Range, time::Duration, time::Instant};

use icu_normalizer::DecomposingNormalizerBorrowed;
use rusqlite::{params, Connection, OptionalExtension, ToSql};

use crate::{
    client::Client,
    formatting, links, media,
    mentions::unspaced,
    names::Names,
    store::{self, conversation_kind},
    AttachmentKind, AttachmentView, Error, Result,
};

/// A piece of the text in a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRun {
    pub text: String,
    /// It's what was looked for.
    pub found: bool,
}

/// What a message has, for a search that's only for those that have it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchKind {
    /// Or videos.
    Photos,
    Links,
    Files,
    Polls,
}

impl SearchKind {
    /// In the index's own language.
    fn for_index(self) -> &'static str {
        match self {
            Self::Photos => "kind : (photo OR video)",
            Self::Links => "kind : link",
            Self::Files => "kind : file",
            Self::Polls => "kind : poll",
        }
    }
}

/// What a message that was found is, for the sign before its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitKind {
    Message,
    /// It has a file, with or without words.
    File,
    Poll,
}

/// A message that was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub conversation_id: String,
    pub message_id: String,
    /// It shows only in a thread: the thread's first message, to open it at.
    pub thread_root: Option<String>,
    /// Their username.
    pub sender: String,
    pub outgoing: bool,
    pub sent_at_ms: i64,
    /// What it says around the words looked for, or the name of its file.
    pub text: Vec<SearchRun>,
    pub kind: HitKind,
    /// Its first photo or video.
    pub picture: Option<AttachmentView>,
    /// Where a search goes on after it.
    pub(crate) place: String,
}

/// What a search found, the latest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    /// There's more: search again after this.
    pub next: Option<String>,
    /// Why nothing was found, when it's the way it was asked: a date that
    /// can't be read, a name nobody has.
    pub note: Option<String>,
}

/// Where a search may look.
pub(crate) enum Scope {
    /// Every chat in the list but locked ones: those are only open while
    /// they're on screen.
    Everywhere,
    /// These, locked or not.
    Only(Vec<Vec<u8>>),
}

/// Messages put in the index at a time, so nobody waits long for the
/// database meanwhile.
const BATCH: usize = 500;
/// Longest a sync spends on the index, after an update brought it or a new
/// device got its history.
const SYNC_TIME: Duration = Duration::from_secs(2);
/// A longer word is looked for by its start. It's a key, or a file in letters.
const MAX_WORD: usize = 64;
/// Most words that count in what's typed. Someone may paste a whole message.
const MAX_PHRASES: usize = 32;
/// Most of a text in a result, and how much of that comes before what was
/// found, in characters.
const SNIPPET: usize = 160;
const LEAD: usize = 40;

/// What can be looked for with "has:", as the index has it.
pub(crate) const KINDS: [&str; 6] = ["photo", "video", "voice", "file", "link", "poll"];
pub(crate) const LINK: &str = "link";

// ---- words ----

/// A word in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    /// The way it's looked for.
    text: String,
    at: Range<usize>,
}

/// What goes with the letter before it, and says nothing by itself: accents,
/// vowel points, joiners, the colour of a hand.
fn goes_along(c: char) -> bool {
    matches!(c,
        '\u{0300}'..='\u{036F}' | '\u{0483}'..='\u{0489}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}'
        | '\u{20D0}'..='\u{20FF}' | '\u{3099}' | '\u{309A}' | '\u{FE20}'..='\u{FE2F}'
        // Hebrew and Arabic
        | '\u{0591}'..='\u{05BD}' | '\u{05BF}' | '\u{05C1}' | '\u{05C2}' | '\u{05C4}' | '\u{05C5}' | '\u{05C7}'
        | '\u{0610}'..='\u{061A}' | '\u{0640}' | '\u{064B}'..='\u{065F}' | '\u{0670}'
        | '\u{06D6}'..='\u{06DC}' | '\u{06DF}'..='\u{06E8}' | '\u{06EA}'..='\u{06ED}'
        | '\u{00AD}' | '\u{200C}' | '\u{200D}' | '\u{2060}' | '\u{FEFF}' | '\u{FE00}'..='\u{FE0F}'
        | '\u{1F3FB}'..='\u{1F3FF}')
}

/// A word by itself: a character of a script without spaces, or a picture.
fn alone(c: char) -> bool {
    (unspaced(c) && !matches!(c, '\u{30A0}' | '\u{30FB}'))
        || matches!(c, '\u{2300}'..='\u{23FF}' | '\u{2600}'..='\u{27BF}' | '\u{2B00}'..='\u{2BFF}'
            | '\u{1F000}'..='\u{1F3FA}' | '\u{1F400}'..='\u{1FAFF}')
}

/// The first part of a Korean syllable, which is a word by itself.
fn begins_syllable(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{115F}' | '\u{A960}'..='\u{A97C}')
}

/// Its other parts.
fn in_syllable(c: char) -> bool {
    matches!(c, '\u{1160}'..='\u{11FF}' | '\u{D7B0}'..='\u{D7FB}')
}

fn in_a_word(c: char) -> bool {
    // The signs for vowels in the scripts of India aren't all letters to
    // Unicode, but a word doesn't end at one.
    c.is_alphanumeric() || (matches!(c, '\u{0900}'..='\u{0DFF}') && !matches!(c, '\u{0964}' | '\u{0965}' | '\u{0970}'))
}

/// Adds a letter in its plainest form: "E" as "e", "ß" as "ss".
fn plainest(c: char, to: &mut String) {
    for c in c.to_lowercase() {
        match c {
            'ø' => to.push('o'),
            'ł' => to.push('l'),
            'đ' | 'ð' => to.push('d'),
            'ı' => to.push('i'),
            'ς' => to.push('σ'),
            'ß' => to.push_str("ss"),
            'æ' => to.push_str("ae"),
            'œ' => to.push_str("oe"),
            'þ' => to.push_str("th"),
            // Katakana as hiragana.
            'ァ'..='ヶ' => to.extend(char::from_u32(c as u32 - 0x60)),
            c if goes_along(c) => {}
            c => to.push(c),
        }
    }
}

/// Cuts a text into words.
#[derive(Default)]
struct Cutter {
    out: Vec<Word>,
    /// How many letters the last word has so far, while it goes on.
    letters: Option<usize>,
}

impl Cutter {
    /// The next character, or one that it's made of: "é" is an "e" and an
    /// accent, whichever way it was written.
    fn take(&mut self, c: char, at: Range<usize>) {
        // Whether the last word goes up to here.
        let last = self.out.last_mut().filter(|w| w.at.end == at.start || w.at.end == at.end);
        if goes_along(c) {
            if let Some(word) = last {
                word.at.end = at.end;
            }
        } else if in_syllable(c) {
            match last.filter(|w| w.text.chars().all(|c| begins_syllable(c) || in_syllable(c))) {
                Some(word) => {
                    word.text.push(c);
                    word.at.end = at.end;
                }
                None => self.out.push(Word { text: c.into(), at }),
            }
            self.letters = None;
        } else if alone(c) || begins_syllable(c) {
            let mut text = String::new();
            plainest(c, &mut text);
            self.out.push(Word { text, at });
            self.letters = None;
        } else if in_a_word(c) {
            let so_far = self.letters.unwrap_or(0);
            if so_far == 0 {
                self.out.push(Word { text: String::new(), at: at.clone() });
            }
            if let Some(word) = self.out.last_mut() {
                word.at.end = at.end;
                if so_far < MAX_WORD {
                    plainest(c, &mut word.text);
                }
            }
            self.letters = Some(so_far + 1);
        } else {
            self.letters = None;
        }
    }
}

fn words(text: &str) -> Vec<Word> {
    let apart = DecomposingNormalizerBorrowed::new_nfkd();
    let mut cutter = Cutter::default();
    for (start, c) in text.char_indices() {
        let at = start..start + c.len_utf8();
        if c.is_ascii() {
            cutter.take(c, at);
        } else {
            apart.normalize_iter(std::iter::once(c)).for_each(|part| cutter.take(part, at.clone()));
        }
    }
    cutter.out
}

/// A text as the index takes it.
fn spelled_out(text: &str) -> String {
    words(text).into_iter().map(|w| w.text).collect::<Vec<_>>().join(" ")
}

// ---- what's asked ----

/// Words that come one after the other.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Phrase {
    words: Vec<String>,
    /// The last one may be the start of a longer word.
    open: bool,
}

impl Phrase {
    fn of(text: &str, open: bool) -> Option<Self> {
        let words: Vec<String> = words(text).into_iter().map(|w| w.text).collect();
        (!words.is_empty()).then_some(Self { words, open })
    }

    fn begins(&self, text: &[Word]) -> bool {
        let last = self.words.len() - 1;
        text.len() > last
            && self.words.iter().zip(text).enumerate().all(|(i, (wanted, word))| {
                word.text == *wanted || (i == last && self.open && word.text.starts_with(wanted.as_str()))
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    From,
    In,
    Has,
    Before,
    After,
}

const FILTERS: [(&str, Filter); 5] = [
    ("from:", Filter::From),
    ("in:", Filter::In),
    ("has:", Filter::Has),
    ("before:", Filter::Before),
    ("after:", Filter::After),
];

/// What to look for. Everything in it has to fit, but one name of several is
/// enough: "from:maya from:sam" is what either of them wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Query {
    phrases: Vec<Phrase>,
    pub from: Vec<String>,
    chats: Vec<String>,
    pub has: Vec<String>,
    /// Only messages with this. Nothing that's typed: it has a button.
    only: Option<SearchKind>,
    before: Vec<String>,
    after: Vec<String>,
    /// From this time on, and before this one, by the senders' clocks.
    pub since_ms: Option<i64>,
    pub until_ms: Option<i64>,
}

/// Quotes as phones write them, too.
const QUOTES: [char; 7] = ['"', '“', '”', '„', '‟', '«', '»'];

/// The filter `text` starts with, and what's after it.
fn filter_at(text: &str) -> Option<(Filter, &str)> {
    FILTERS.iter().find_map(|(name, filter)| {
        let (start, rest) = text.split_at_checked(name.len())?;
        start.eq_ignore_ascii_case(name).then_some((*filter, rest))
    })
}

/// The next word of `text`, or the words in its quotes; whether it may go on;
/// and what's after it.
fn piece_at(text: &str) -> (&str, bool, &str) {
    let Some(inside) = text.strip_prefix(QUOTES) else {
        let end = text.find(char::is_whitespace).unwrap_or(text.len());
        return (&text[..end], true, &text[end..]);
    };
    match inside.find(QUOTES) {
        Some(end) => (&inside[..end], false, inside[end..].trim_start_matches(QUOTES)),
        // Still being typed.
        None => (inside, true, ""),
    }
}

impl Query {
    pub fn read(typed: &str) -> Self {
        let mut query = Self::default();
        let mut rest = typed.trim_start();
        while !rest.is_empty() {
            let (filter, after) = match filter_at(rest) {
                // "from: maya" is what a phone's keyboard makes of it.
                Some((filter, after)) if filter_at(after.trim_start()).is_none() => (Some(filter), after.trim_start()),
                Some((filter, after)) => (Some(filter), after),
                None => (None, rest),
            };
            let (piece, open, next) = piece_at(after);
            rest = next.trim_start();
            let Some(filter) = filter else {
                query.phrases.extend(Phrase::of(piece, open));
                continue;
            };
            if piece.trim().is_empty() {
                // Nothing after it yet.
                continue;
            }
            let to = match filter {
                Filter::From => &mut query.from,
                Filter::In => &mut query.chats,
                Filter::Has => &mut query.has,
                Filter::Before => &mut query.before,
                Filter::After => &mut query.after,
            };
            to.push(piece.trim().to_string());
        }
        query.phrases.truncate(MAX_PHRASES);
        query
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// What it asks of the index, in the index's own language.
    fn for_index(&self) -> Option<String> {
        let words = self.phrases.iter().map(|p| {
            let more = if p.open { " *" } else { "" };
            format!("text : \"{}\"{more}", p.words.join(" "))
        });
        // "has:p" may become a photo or a poll.
        let kinds = self.has.iter().filter_map(|h| kind_typed(h)).map(|k| format!("kind : \"{k}\" *"));
        let all: Vec<String> = words.chain(kinds).chain(self.only.map(|k| k.for_index().into())).collect();
        (!all.is_empty()).then(|| all.join(" AND "))
    }
}

/// What's after "has:" as the start of one of the [`KINDS`].
fn kind_typed(text: &str) -> Option<String> {
    let text = text.to_lowercase();
    let one = match text.as_str() {
        "image" | "images" | "picture" | "pictures" => "photo",
        "audio" => "voice",
        "document" | "documents" => "file",
        other => KINDS.into_iter().find(|k| other.strip_suffix('s') == Some(*k)).unwrap_or(other),
    };
    KINDS.iter().any(|k| k.starts_with(one)).then(|| one.to_string())
}

/// When a day begins that's written as 2026-12-23, or a month as 2026-12, or
/// a year, or "today" or "yesterday": in this device's time zone.
fn day(conn: &Connection, text: &str) -> Option<i64> {
    let lower = text.to_lowercase();
    let (from, back) = match lower.as_str() {
        "today" => (None, "-0 days"),
        "yesterday" => (None, "-1 days"),
        _ => {
            let parts: Vec<&str> = lower.split(['-', '/', '.']).filter(|p| !p.is_empty()).collect();
            let digits = |p: &&str| p.bytes().all(|b| b.is_ascii_digit());
            if parts.is_empty() || parts.len() > 3 || !parts.iter().all(digits) || parts[0].len() != 4 {
                return None;
            }
            let part = |i: usize| parts.get(i).map_or(Some(1), |p| p.parse::<u32>().ok()).filter(|n| *n < 100);
            (Some(format!("{}-{:02}-{:02}", parts[0], part(1)?, part(2)?)), "-0 days")
        }
    };
    let seconds: Option<String> = match from {
        Some(date) => conn.query_row("SELECT strftime('%s', ?1, ?2, 'utc')", params![date, back], |r| r.get(0)),
        None => {
            conn.query_row("SELECT strftime('%s', 'now', 'localtime', 'start of day', ?1, 'utc')", params![back], |r| {
                r.get(0)
            })
        }
    }
    .ok()?;
    seconds?.parse::<i64>().ok().map(|s| s * 1000)
}

// ---- the index ----

/// Puts waiting messages in the index, the latest first, at most a batch.
/// Returns how many were waiting.
pub(crate) fn index_batch(conn: &Connection) -> Result<usize> {
    let waiting: Vec<i64> = {
        let mut stmt = conn.prepare_cached("SELECT local_id FROM words_waiting ORDER BY local_id DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![BATCH as i64], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut read = conn.prepare_cached(
        "SELECT m.conversation_id, m.content_id, m.text, EXISTS (SELECT 1 FROM polls p \
             WHERE p.conversation_id = m.conversation_id AND p.content_id = m.content_id) \
         FROM messages m WHERE m.local_id = ?1 AND m.system = 0 AND m.deleted = 0 AND m.vanish = 0",
    )?;
    let mut forget = conn.prepare_cached("DELETE FROM message_words WHERE rowid = ?1")?;
    let mut keep = conn.prepare_cached("INSERT INTO message_words (rowid, text, kind) VALUES (?1, ?2, ?3)")?;
    let mut done = conn.prepare_cached("DELETE FROM words_waiting WHERE local_id = ?1")?;
    for id in &waiting {
        let message = read
            .query_row(params![id], |r| {
                Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, String>(2)?, r.get::<_, bool>(3)?))
            })
            .optional()?;
        forget.execute(params![id])?;
        if let Some((chat, content_id, text, poll)) = message {
            let mut spelled = spelled_out(&text);
            let mut kinds: Vec<&str> = Vec::new();
            for file in store::attachments(conn, &chat, &content_id)? {
                kinds.push(match AttachmentKind::from_code(file.kind) {
                    AttachmentKind::Photo => "photo",
                    AttachmentKind::Video => "video",
                    AttachmentKind::Voice => "voice",
                    AttachmentKind::File => "file",
                });
                spelled = format!("{spelled} {}", spelled_out(&file.file_name));
            }
            if !links::find(&text).is_empty() {
                kinds.push(LINK);
            }
            if poll {
                kinds.push("poll");
            }
            if !(spelled.trim().is_empty() && kinds.is_empty()) {
                keep.execute(params![id, spelled.trim(), kinds.join(" ")])?;
            }
        }
        done.execute(params![id])?;
    }
    Ok(waiting.len())
}

impl Client {
    /// Puts everything that waits for it in the index.
    pub(crate) fn finish_index(&self) -> Result<()> {
        while self.with_tx(|ctx| index_batch(ctx.conn))? == BATCH {}
        Ok(())
    }

    /// Keeps the index from falling far behind. Only whole batches, so that a
    /// message doesn't cost the disk a write of its own.
    pub(crate) fn tend_index(&self) -> Result<()> {
        let began = Instant::now();
        loop {
            let waiting: i64 = self.lock()?.conn.query_row("SELECT COUNT(*) FROM words_waiting", [], |r| r.get(0))?;
            if waiting < BATCH as i64 || began.elapsed() > SYNC_TIME {
                return Ok(());
            }
            self.with_tx(|ctx| index_batch(ctx.conn))?;
        }
    }

    /// The messages that fit what's typed, the latest first: words, or the
    /// starts of them, all in one message; several in quotes for the same
    /// words in a row; and "from:", "in:", "has:", "before:" and "after:".
    ///
    /// `conversation_id` looks in one chat, which may be a locked one: it's
    /// open. Otherwise it looks in every chat but the locked ones. `after` is
    /// the last page's `next`.
    pub fn search(
        &self,
        typed: &str,
        conversation_id: Option<&str>,
        after: Option<&str>,
        limit: u32,
    ) -> Result<SearchPage> {
        self.search_only(None, typed, conversation_id, after, limit)
    }

    /// The same among the messages with photos, links, files or polls: all of
    /// those, if nothing is typed.
    pub fn search_only(
        &self,
        only: Option<SearchKind>,
        typed: &str,
        conversation_id: Option<&str>,
        after: Option<&str>,
        limit: u32,
    ) -> Result<SearchPage> {
        let scope = match conversation_id {
            Some(id) => Scope::Only(vec![self.chat_id(id)?]),
            None => Scope::Everywhere,
        };
        self.find(&Query { only, ..Query::read(typed) }, &scope, after, limit, SNIPPET)
    }

    pub(crate) fn find(
        &self,
        query: &Query,
        scope: &Scope,
        after: Option<&str>,
        limit: u32,
        most: usize,
    ) -> Result<SearchPage> {
        if query.is_empty() {
            return Ok(SearchPage::default());
        }
        self.finish_index()?;
        find(&self.lock()?.conn, query, scope, after, limit, most)
    }
}

// ---- searching ----

/// Something to look in or for, and the names it goes by.
type Called<T> = (T, Vec<String>);

/// The chats a search looks in.
fn chats_in(conn: &Connection, scope: &Scope, names: &Names) -> Result<Vec<Called<Vec<u8>>>> {
    let mut out = Vec::new();
    for chat in store::conversations(conn)? {
        let looks = match scope {
            Scope::Only(these) => these.contains(&chat.id),
            Scope::Everywhere => {
                let prefs = store::conversation_prefs(conn, &chat.id)?;
                !prefs.locked && !prefs.hidden
            }
        };
        if !looks || chat.kind == conversation_kind::DEVICES {
            continue;
        }
        let called = match chat.peer_username {
            Some(peer) if chat.kind == conversation_kind::DIRECT => vec![names.show(&peer).to_string(), peer],
            _ => vec![chat.title],
        };
        out.push((chat.id, called));
    }
    Ok(out)
}

/// Those of `all` that the name typed fits: each of its words starts one of
/// theirs. If some are called just that, only they are meant.
fn called<'a, T>(all: &'a [Called<T>], typed: &str) -> Vec<&'a T> {
    let typed = words(typed);
    let fits = |name: &String, exactly: bool| {
        let name = words(name);
        if exactly {
            name.iter().map(|w| &w.text).eq(typed.iter().map(|w| &w.text))
        } else {
            typed.iter().all(|t| name.iter().any(|n| n.text.starts_with(&t.text)))
        }
    };
    let those = |exactly: bool| -> Vec<&'a T> {
        let one = |(_, names): &&Called<T>| !typed.is_empty() && names.iter().any(|name| fits(name, exactly));
        all.iter().filter(one).map(|(what, _)| what).collect()
    };
    let just_that = those(true);
    if just_that.is_empty() {
        those(false)
    } else {
        just_that
    }
}

fn blobs<'a>(ids: impl Iterator<Item = &'a Vec<u8>>) -> String {
    ids.map(|id| format!("x'{}'", hex::encode(id))).collect::<Vec<_>>().join(", ")
}

fn find(
    conn: &Connection,
    query: &Query,
    scope: &Scope,
    after: Option<&str>,
    limit: u32,
    most: usize,
) -> Result<SearchPage> {
    let nothing = |why: String| Ok(SearchPage { note: Some(why), ..SearchPage::default() });
    let names = Names::of(conn)?;
    let mut args: Vec<Box<dyn ToSql>> = Vec::new();
    let mut conditions = vec!["m.system = 0 AND m.deleted = 0 AND m.vanish = 0".to_string()];

    let chats = chats_in(conn, scope, &names)?;
    let mut ids: Vec<&Vec<u8>> = chats.iter().map(|(id, _)| id).collect();
    if !query.chats.is_empty() {
        let mut wanted: HashSet<&Vec<u8>> = HashSet::new();
        for typed in &query.chats {
            let fit = called(&chats, typed);
            if fit.is_empty() {
                return nothing(format!("No chat called “{typed}”."));
            }
            wanted.extend(fit);
        }
        ids.retain(|id| wanted.contains(id));
    }
    let here = format!("m.conversation_id IN ({})", blobs(ids.into_iter()));

    if !query.from.is_empty() {
        // Everyone who ever wrote here, whether or not they're still in it.
        let mut stmt =
            conn.prepare(&format!("SELECT DISTINCT m.sender_username FROM messages m WHERE m.system = 0 AND {here}"))?;
        let mut people: Vec<Called<String>> = Vec::new();
        for username in stmt.query_map([], |r| r.get::<_, String>(0))? {
            let username = username?;
            people.push((username.clone(), vec![names.show(&username).to_string(), username]));
        }
        let mut any = Vec::new();
        for typed in &query.from {
            if typed.eq_ignore_ascii_case("me") {
                any.push("m.outgoing = 1".to_string());
                continue;
            }
            let fit = called(&people, typed);
            if fit.is_empty() {
                return nothing(format!("Nobody called “{typed}” wrote here."));
            }
            for username in fit {
                args.push(Box::new(username.clone()));
                any.push(format!("m.sender_username = ?{}", args.len()));
            }
        }
        conditions.push(format!("({})", any.join(" OR ")));
    }
    conditions.push(here);

    if let Some(typed) = query.has.iter().find(|h| kind_typed(h).is_none()) {
        return nothing(format!("“has:{typed}” isn't something to look for. Try {}.", KINDS.join(", ")));
    }

    let mut limits = vec![(">=", query.since_ms), ("<", query.until_ms)];
    for (comparison, typed) in query.after.iter().map(|t| (">=", t)).chain(query.before.iter().map(|t| ("<", t))) {
        match day(conn, typed) {
            Some(at) => limits.push((comparison, Some(at))),
            None => return nothing(format!("“{typed}” isn't a day. Write it like 2026-12-23.")),
        }
    }
    for (comparison, at) in limits {
        if let Some(at) = at {
            args.push(Box::new(at));
            conditions.push(format!("m.sent_at {comparison} ?{}", args.len()));
        }
    }
    if let Some(place) = after {
        let (sent_at, local_id) = place
            .split_once('.')
            .and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?)))
            .ok_or_else(|| Error::InvalidInput("that isn't where a search stopped".into()))?;
        args.push(Box::new(sent_at));
        args.push(Box::new(local_id));
        conditions.push(format!("(m.sent_at, m.local_id) < (?{}, ?{})", args.len() - 1, args.len()));
    }

    // CROSS JOIN: what the index finds, and then the messages, never the
    // other way around.
    let from = match query.for_index() {
        Some(wanted) => {
            args.push(Box::new(wanted));
            conditions.push(format!("message_words MATCH ?{}", args.len()));
            "message_words CROSS JOIN messages m ON m.local_id = message_words.rowid"
        }
        None => "messages m",
    };
    let limit = limit.clamp(1, 200);
    let mut stmt = conn.prepare(&format!(
        "SELECT m.conversation_id, m.content_id, CASE WHEN {} THEN m.thread_root END, m.sender_username, m.outgoing, \
         m.sent_at, m.text, m.local_id, EXISTS (SELECT 1 FROM polls p \
             WHERE p.conversation_id = m.conversation_id AND p.content_id = m.content_id) \
         FROM {from} WHERE {} ORDER BY m.sent_at DESC, m.local_id DESC LIMIT {}",
        store::ONLY_IN_THREAD,
        conditions.join(" AND "),
        limit + 1
    ))?;
    let args: Vec<&dyn ToSql> = args.iter().map(|a| a.as_ref()).collect();
    let mut rows = stmt.query(args.as_slice())?;
    let mut page = SearchPage::default();
    while let Some(row) = rows.next()? {
        if page.hits.len() == limit as usize {
            page.next = page.hits.last().map(|hit| hit.place.clone());
            break;
        }
        let (chat, content_id): (Vec<u8>, Vec<u8>) = (row.get(0)?, row.get(1)?);
        let sent_at_ms = row.get(5)?;
        let attached = store::attachments(conn, &chat, &content_id)?;
        page.hits.push(SearchHit {
            place: format!("{sent_at_ms}.{}", row.get::<_, i64>(7)?),
            text: excerpt(&row.get::<_, String>(6)?, &attached, query, most),
            kind: if row.get(8)? {
                HitKind::Poll
            } else if attached.iter().any(is_file) {
                HitKind::File
            } else {
                HitKind::Message
            },
            picture: attached.into_iter().find(is_picture).map(Into::into),
            conversation_id: hex::encode(&chat),
            message_id: hex::encode(&content_id),
            thread_root: row.get::<_, Option<Vec<u8>>>(2)?.map(hex::encode),
            sender: row.get(3)?,
            outgoing: row.get(4)?,
            sent_at_ms,
        });
    }
    Ok(page)
}

fn is_file(attached: &store::AttachmentRow) -> bool {
    AttachmentKind::from_code(attached.kind) == AttachmentKind::File
}

fn is_picture(attached: &store::AttachmentRow) -> bool {
    matches!(AttachmentKind::from_code(attached.kind), AttachmentKind::Photo | AttachmentKind::Video)
}

/// What to show of a message that was found: its text, unless what was looked
/// for is in the name of something attached. Among files, it's their names,
/// unless only the text has it.
fn excerpt(text: &str, attached: &[store::AttachmentRow], query: &Query, most: usize) -> Vec<SearchRun> {
    let shown = |text: &str| snippet(text, &query.phrases, most);
    let has_it = |runs: &Vec<SearchRun>| runs.iter().any(|r| r.found);
    let said = shown(&formatting::plain(text));
    if query.only == Some(SearchKind::Files) {
        let names: Vec<&str> =
            attached.iter().filter(|a| is_file(a)).map(|a| &*a.file_name).filter(|name| !name.is_empty()).collect();
        let named = shown(&names.join(", "));
        if has_it(&named) || !(named.is_empty() || has_it(&said)) {
            return named;
        }
    }
    if has_it(&said) {
        return said;
    }
    match attached.iter().map(|a| shown(&a.file_name)).find(has_it) {
        Some(name) => name,
        None if said.is_empty() => media::summary(attached).map(|s| snippet(&s, &[], most)).unwrap_or_default(),
        None => said,
    }
}

/// Where the words looked for are, in order and apart.
fn places(text: &[Word], phrases: &[Phrase]) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    for phrase in phrases {
        for (i, word) in text.iter().enumerate() {
            if phrase.begins(&text[i..]) {
                found.push(word.at.start..text[i + phrase.words.len() - 1].at.end);
            }
        }
    }
    found.sort_by_key(|at| (at.start, at.end));
    let mut apart: Vec<Range<usize>> = Vec::new();
    for at in found {
        match apart.last_mut() {
            Some(last) if at.start <= last.end => last.end = last.end.max(at.end),
            _ => apart.push(at),
        }
    }
    apart
}

/// `text` on one line, with the words looked for marked; of a long one, the
/// part where they first come up.
fn snippet(text: &str, phrases: &[Phrase], most: usize) -> Vec<SearchRun> {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let found = places(&words(&line), phrases);
    let (mut start, mut end) = (0, line.len());
    if line.chars().count() > most {
        let first = found.first().map_or(0, |at| at.start);
        if line[..first].chars().count() > LEAD {
            let before = line[..first].char_indices().rev().nth(LEAD).map_or(0, |(at, _)| at);
            // Not in the middle of a word, if there's another start.
            start = line[before..first].find(' ').map_or(before, |space| before + space + 1);
        }
        end = line[start..].char_indices().nth(most).map_or(line.len(), |(at, _)| start + at);
    }
    let mut runs: Vec<SearchRun> = Vec::new();
    let mut add = |text: &str, found: bool| match runs.last_mut() {
        _ if text.is_empty() => {}
        Some(last) if last.found == found => last.text.push_str(text),
        _ => runs.push(SearchRun { text: text.into(), found }),
    };
    if start > 0 {
        add("…", false);
    }
    let mut at = start;
    for place in found.iter().filter(|p| p.end > start && p.start < end) {
        let (from, to) = (place.start.max(at), place.end.min(end));
        add(&line[at..from], false);
        add(&line[from..to], true);
        at = to;
    }
    add(&line[at..end], false);
    if end < line.len() {
        add("…", false);
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What it's looked for by, and what of the text that is.
    fn cut(text: &str) -> Vec<(String, &str)> {
        words(text).into_iter().map(|w| (w.text, &text[w.at])).collect()
    }

    fn spelled(text: &str) -> String {
        spelled_out(text)
    }

    #[test]
    fn words_are_what_someone_would_type() {
        assert_eq!(spelled("Don't PANIC, it's 7:30!"), "don t panic it s 7 30");
        assert_eq!(
            spelled("*bold* _and_ `code_in_one` https://qwantarc.com/a-b"),
            "bold and code in one https qwantarc com a b"
        );
        // Accents, and letters that are two.
        assert_eq!(spelled("Crème BRÛLÉE à la São Paulo"), "creme brulee a la sao paulo");
        assert_eq!(
            spelled("Straße, Łódź, Ærø, Þór, œuvre, ıssız, ﬁn, İstanbul"),
            "strasse lodz aero thor oeuvre issiz fin istanbul"
        );
        assert_eq!(spelled("ΛΌΓΟΣ λόγος λόγοσ"), "λογοσ λογοσ λογοσ");
        assert_eq!(spelled("Ёлка и йод"), "елка и иод");
        // Points and signs that go with a letter, not between two.
        assert_eq!(spelled("שָׁלוֹם مُحَمَّد"), "שלום محمد");
        assert_eq!(spelled("हिन्दी में लिखा है।"), "हिन्दी में लिखा है");
        // Scripts without spaces, and pictures: each by itself.
        assert_eq!(spelled("明日の会議"), "明 日 の 会 議");
        assert_eq!(spelled("ok👍🏽done❤️"), "ok 👍 done ❤");
        // Kana of both kinds, and the parts of a letter as a Mac's file names
        // have them.
        assert_eq!(spelled("ミーティング・ルーム"), spelled("みーてぃんぐるーむ"));
        assert_eq!(spelled("か\u{3099}っこう"), spelled("ガッコウ"));
        assert_eq!(spelled("ｶﾞｯｺｳ"), spelled("がっこう"));
        let (whole, parts) = (
            "한국어 회의",
            "\u{1112}\u{1161}\u{11AB}\u{1100}\u{116E}\u{11A8}\u{110B}\u{1165} \u{1112}\u{116C}\u{110B}\u{1174}",
        );
        assert_eq!((spelled(whole), words(whole).len()), (spelled(parts), 5));
        assert_eq!(spelled("１２ ＡＢＣ ①"), "12 abc 1");
        assert_eq!(spelled("… --- !?"), "");
        // Whatever it's made of, what's marked is the text itself.
        assert_eq!(cut("Où, 7 é"), [("ou".into(), "Où"), ("7".into(), "7"), ("e".into(), "é")]);
        assert_eq!(cut("cafe\u{301} noir"), [("cafe".into(), "cafe\u{301}"), ("noir".into(), "noir")]);
        assert_eq!(cut("👍🏽!"), [("👍".into(), "👍🏽")]);
        assert_eq!(cut("か\u{3099}き").into_iter().map(|(_, at)| at).collect::<Vec<_>>(), ["か\u{3099}", "き"]);
        assert_eq!(cut("한국").into_iter().map(|(_, at)| at).collect::<Vec<_>>(), ["한", "국"]);
        assert_eq!(cut("ﬁn½"), [("fin1".into(), "ﬁn½"), ("2".into(), "½")]);
        // A key or a file in letters counts by its start.
        let long = "a".repeat(5000);
        assert_eq!(cut(&long), [("a".repeat(MAX_WORD), long.as_str())]);
    }

    fn phrase(words: &str, open: bool) -> Phrase {
        Phrase { words: words.split(' ').map(String::from).collect(), open }
    }

    #[test]
    fn what_is_typed_is_read_as_meant() {
        let read = Query::read;
        assert_eq!(read(" Budget  été ").phrases, [phrase("budget", true), phrase("ete", true)]);
        assert_eq!(read("\"see you\" soon").phrases, [phrase("see you", false), phrase("soon", true)]);
        // As phones write quotes, and one not closed yet.
        assert_eq!(read("“see you” «soon»").phrases, [phrase("see you", false), phrase("soon", false)]);
        assert_eq!(read("“see yo").phrases, [phrase("see yo", true)]);
        // One word to a person, several to the index: they stay together.
        assert_eq!(read("e-mail").phrases, [phrase("e mail", true)]);
        assert_eq!(read("会議").phrases, [phrase("会 議", true)]);
        assert!(read("  ").is_empty() && read("?!").is_empty() && read("\"\"").is_empty() && read("from:").is_empty());

        let asked = read("From:maya from: \"Sam Lee\" in:“design team” has:photo before:2026-12-23 after:2026 sushi");
        assert_eq!(asked.from, ["maya", "Sam Lee"]);
        assert_eq!((asked.chats, asked.has), (vec!["design team".to_string()], vec!["photo".to_string()]));
        assert_eq!((asked.before, asked.after), (vec!["2026-12-23".to_string()], vec!["2026".to_string()]));
        assert_eq!(asked.phrases, [phrase("sushi", true)]);
        // Nothing after a filter yet: the next one isn't its name.
        assert_eq!(read("from: in:design").chats, ["design"]);
        // Only at the start of a word, and a link is no filter.
        assert_eq!(read("isfrom:maya").phrases, [phrase("isfrom maya", true)]);
        assert!(read("https://a.b").from.is_empty());
        // Letters of more than one byte where a filter could be.
        assert_eq!(read("éèà").phrases, [phrase("eea", true)]);
        assert_eq!(read(&"word ".repeat(500)).phrases.len(), MAX_PHRASES);
    }

    #[test]
    fn the_index_is_asked_in_its_own_language() {
        let asks = |typed: &str| Query::read(typed).for_index();
        assert_eq!(asks("sushi \"see you\"").unwrap(), r#"text : "sushi" * AND text : "see you""#);
        assert_eq!(
            asks("has:photos has:pictures has:p").unwrap(),
            r#"kind : "photo" * AND kind : "photo" * AND kind : "p" *"#
        );
        assert_eq!(asks("from:maya"), None);
        // A button narrows it down like a filter, and is enough by itself.
        let among = |only: SearchKind, typed: &str| Query { only: Some(only), ..Query::read(typed) };
        assert_eq!(
            among(SearchKind::Photos, "goa has:link").for_index().unwrap(),
            r#"text : "goa" * AND kind : "link" * AND kind : (photo OR video)"#
        );
        assert_eq!(among(SearchKind::Polls, "").for_index().unwrap(), "kind : poll");
        assert!(!among(SearchKind::Polls, "").is_empty());
        // What means something to the index is only a word here.
        assert_eq!(
            asks("AND NOT text:x* (a").unwrap(),
            r#"text : "and" * AND text : "not" * AND text : "text x" * AND text : "a" *"#
        );
        for (typed, is) in
            [("Photos", "photo"), ("audio", "voice"), ("doc", "nothing"), ("links", "link"), ("vid", "vid")]
        {
            assert_eq!(kind_typed(typed).unwrap_or("nothing".into()), is, "{typed}");
        }
    }

    #[test]
    fn days_are_this_devices() {
        let conn = Connection::open_in_memory().unwrap();
        let at = |text: &str| day(&conn, text);
        let shown = |ms: i64| -> String {
            conn.query_row("SELECT strftime('%Y-%m-%d %H:%M', ?1, 'unixepoch', 'localtime')", [ms / 1000], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(shown(at("2026-12-23").unwrap()), "2026-12-23 00:00");
        assert_eq!(shown(at("2026/7/3").unwrap()), "2026-07-03 00:00");
        assert_eq!(shown(at("2026-07").unwrap()), "2026-07-01 00:00");
        assert_eq!(shown(at("2026").unwrap()), "2026-01-01 00:00");
        let (today, yesterday) = (at("Today").unwrap(), at("yesterday").unwrap());
        assert!(shown(today).ends_with("00:00") && shown(yesterday).ends_with("00:00"));
        // 23 or 25 hours where the clocks change.
        assert!((82_800_000..=90_000_000).contains(&(today - yesterday)));
        assert!(today <= store::now_ms() && store::now_ms() - today <= 90_000_000);
        for wrong in
            ["", "soon", "23-12-2026", "2026-13", "2026-12-32", "2026-1-2-3", "2026-١٢", "20261223", "-", "2026-12-23x"]
        {
            assert_eq!(at(wrong), None, "{wrong}");
        }
    }

    /// A result with what was found in brackets.
    fn shows(text: &str, typed: &str, most: usize) -> String {
        let runs = snippet(text, &Query::read(typed).phrases, most);
        runs.iter().map(|r| if r.found { format!("[{}]", r.text) } else { r.text.clone() }).collect()
    }

    #[test]
    fn a_result_shows_where_the_words_are() {
        assert_eq!(
            shows("Sushi at seven?\n\nOr  SUSHI at eight", "sush", 160),
            "[Sushi] at seven? Or [SUSHI] at eight"
        );
        assert_eq!(shows("Crème brûlée, s'il vous plaît", "brulee plait", 160), "Crème [brûlée], s'il vous [plaît]");
        // In quotes the words are together, and whole.
        assert_eq!(shows("see you soon, you see", "\"you soon\"", 160), "see [you soon], you see");
        assert_eq!(shows("see your soup", "\"you\"", 160), "see your soup");
        // Two that overlap are one.
        assert_eq!(shows("see you soon", "\"see you\" \"you soon\"", 160), "[see you soon]");
        assert_eq!(shows("明日の会議は三時", "会議", 160), "明日の[会議]は三時");
        // While a syllable is being typed.
        for typed in ["하", "한", "한ㄱ", "한구", "한국"] {
            assert!(shows("이 한국어", typed, 160).starts_with("이 [한"), "{typed}");
        }
        assert_eq!(shows("nice 👍🏽 one", "👍", 160), "nice [👍🏽] one");
        assert_eq!(shows("no words", "", 160), "no words");
        assert_eq!(shows("", "x", 160), "");

        // Of a long one, the part around the first.
        let long = format!("{}the needle {}", "hay ".repeat(100), "more hay ".repeat(100));
        let shown = shows(&long, "needle", 60);
        assert!(
            shown.starts_with("…hay ") && shown.contains("the [needle] more hay") && shown.ends_with('…'),
            "{shown}"
        );
        assert!(shown.chars().count() <= 60 + 4, "{shown}");
        // One word that has no end.
        let endless = format!("{}needle{}", "é".repeat(300), "ü".repeat(300));
        assert_eq!(shows(&endless, "é", 10).chars().filter(|c| *c == 'é').count(), 10);
        let shown = shows(&format!("{} needle", "é".repeat(300)), "needle", 60);
        assert!(shown.contains("[needle]"), "{shown}");
    }

    /// A message from bob in chat 1, with `id` for its id, place and time.
    fn says(conn: &Connection, id: u8, text: &str) {
        let message = store::NewMessage {
            conversation_id: &[1],
            content_id: &[id; 16],
            sender_account: b"bob",
            sender_username: "bob",
            outgoing: false,
            system: false,
            sent_at: i64::from(id),
            text,
            reply_to: None,
            thread_root: None,
            status: store::message_status::RECEIVED,
            position: Some((1, u64::from(id))),
        };
        assert!(store::insert_message(conn, &message).unwrap());
    }

    /// The ids of the messages that fit, the latest first.
    fn fits(conn: &Connection, typed: &str) -> Vec<u8> {
        let page = find(conn, &Query::read(typed), &Scope::Everywhere, None, 100, SNIPPET).unwrap();
        page.hits.iter().map(|hit| hex::decode(&hit.message_id).unwrap()[0]).collect()
    }

    fn with_a_chat(path: &std::path::Path) -> Connection {
        let conn = store::open_with_key(path, None).unwrap();
        conn.execute_batch(
            "INSERT INTO conversations (id, kind, title, mailbox, epoch, created_at, updated_at) \
             VALUES (x'01', 2, 'Design', x'', 1, 0, 0)",
        )
        .unwrap();
        conn
    }

    #[test]
    fn the_index_follows_what_happens_to_messages() {
        let dir = tempfile::tempdir().unwrap();
        let conn = with_a_chat(&dir.path().join("db"));
        for (id, text) in [(1, "The zebra crossing"), (2, "A Zebra?"), (3, "No, a horse"), (4, "Zebras!")] {
            says(&conn, id, text);
        }
        // Nothing is in it until someone looks.
        assert_eq!(fits(&conn, "zebra"), [0; 0]);
        assert_eq!((index_batch(&conn).unwrap(), index_batch(&conn).unwrap()), (4, 0));
        assert_eq!(fits(&conn, "zebra"), [4, 2, 1]);
        assert_eq!(fits(&conn, "\"zebra\""), [2, 1]);

        // Changed, deleted, vanishing or gone: at once it isn't found by what
        // it said, and that's nowhere in the index either.
        let on = |id: u8, change: &str| {
            assert_eq!(conn.execute(change, [vec![id; 16]]).unwrap(), 1);
        };
        on(1, "UPDATE messages SET text = 'The crossing' WHERE content_id = ?1");
        on(2, "UPDATE messages SET deleted = 1, text = '' WHERE content_id = ?1");
        on(3, "UPDATE messages SET vanish = 1 WHERE content_id = ?1");
        on(4, "DELETE FROM messages WHERE content_id = ?1");
        assert!(fits(&conn, "zebra").is_empty() && fits(&conn, "horse").is_empty());
        for word in ["zebra", "horse"] {
            for (table, column) in [("message_words_data", "block"), ("message_words_content", "c0")] {
                let sql = format!("SELECT COUNT(*) FROM {table} WHERE instr({column}, CAST(?1 AS BLOB)) > 0 OR instr({column}, ?1) > 0");
                assert_eq!(conn.query_row(&sql, [word], |r| r.get::<_, i64>(0)).unwrap(), 0, "{word} in {table}");
            }
        }
        index_batch(&conn).unwrap();
        assert_eq!((fits(&conn, "crossing"), fits(&conn, "horse")), (vec![1], vec![]));
        let waiting: i64 = conn.query_row("SELECT COUNT(*) FROM words_waiting", [], |r| r.get(0)).unwrap();
        assert_eq!(waiting, 0);
    }

    #[test]
    fn encrypting_a_database_takes_the_index_along() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let conn = with_a_chat(&path);
        says(&conn, 1, "The zebra crossing");
        index_batch(&conn).unwrap();
        // One it still has to do.
        says(&conn, 2, "A Zebra?");
        drop(conn);
        let conn = store::open_with_key(&path, Some(&[7; store::DB_KEY_LEN])).unwrap();
        assert_eq!(fits(&conn, "zebra"), [1]);
        says(&conn, 3, "Zebras!");
        assert_eq!(index_batch(&conn).unwrap(), 2);
        assert_eq!(fits(&conn, "zebra"), [3, 2, 1]);
        drop(conn);
        for file in std::fs::read_dir(dir.path()).unwrap() {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            assert!(!bytes.windows(5).any(|w| w.eq_ignore_ascii_case(b"zebra")));
        }
    }

    #[test]
    fn names_fit_by_the_starts_of_their_words() {
        let all: Vec<Called<u8>> = vec![
            (1, vec!["Maya Rao".into(), "maya".into()]),
            (2, vec!["Mayank".into(), "mk_9".into()]),
            (3, vec!["Zoë Lee".into(), "zoe.lee".into()]),
            (4, vec!["".into(), "🎉".into()]),
        ];
        let fit = |typed: &str| called(&all, typed).into_iter().copied().collect::<Vec<_>>();
        // Just that name, if someone has it, and otherwise all it could be.
        assert_eq!(fit("maya"), [1]);
        assert_eq!(fit("may"), [1, 2]);
        assert_eq!(fit("@maya"), [1]);
        assert_eq!(fit("rao may"), [1]);
        assert_eq!((fit("zoe"), fit("ZOË LEE"), fit("zoe.lee")), (vec![3], vec![3], vec![3]));
        assert_eq!(fit("🎉"), [4]);
        assert!(fit("sam").is_empty() && fit("").is_empty() && fit("?").is_empty());
    }
}
