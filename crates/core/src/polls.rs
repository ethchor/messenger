//! Polls: a question with 2 to 10 answers, in a message whose text is the
//! poll written out, which is what an app without polls shows.
//!
//! A vote is a message of its own. Each person's latest counts, from
//! whichever of their devices, until whoever made the poll closes it. Both
//! "latest" and "until" go by the server's order, which is the same for
//! everyone. So votes are kept with their place in it, and the result is
//! worked out from them each time it's shown. Ours counts from the moment we
//! cast it, before it has a place.
//!
//! Votes say who cast them: every message proves its sender.

use std::collections::HashMap;

use messenger_protocol::v1::{content::Body, Poll, Text, Vote};
use prost::Message as _;
use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    client::{parse_id, Client, NewText, SendOptions},
    formatting::TextBlock,
    store::Place,
    Error, Result,
};

/// Before a poll's question in its message's text.
pub const POLL_SIGN: &str = "📊 ";

/// Fewest and most answers.
pub const MIN_POLL_OPTIONS: usize = 2;
pub const MAX_POLL_OPTIONS: usize = 10;
/// The longest question and answer, in characters.
pub const MAX_POLL_QUESTION: usize = 300;
pub const MAX_POLL_OPTION: usize = 100;

/// A poll, to show instead of its message's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollView {
    /// As it was typed.
    pub question: String,
    /// How to draw it: a name, bold and a link are what they are in any
    /// message.
    pub question_blocks: Vec<TextBlock>,
    pub options: Vec<PollOption>,
    /// Everyone can choose more than one.
    pub multiple: bool,
    /// Whoever made it closed it: nobody can vote any more.
    pub closed: bool,
    /// How many people voted.
    pub voters: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollOption {
    pub text: String,
    /// Who chose it, by username, in the order they voted.
    pub voters: Vec<String>,
    /// We did.
    pub mine: bool,
}

/// A poll as someone typed it, tidied up, if it makes one.
fn made(question: &str, options: &[String], multiple: bool) -> Result<Poll> {
    let line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let question = line(question);
    let options: Vec<String> = options.iter().map(|o| line(o)).filter(|o| !o.is_empty()).collect();
    let refuse = |why: String| Err(Error::InvalidInput(why));
    if question.is_empty() {
        return refuse("a poll needs a question".into());
    }
    if question.chars().count() > MAX_POLL_QUESTION {
        return refuse(format!("a poll's question can be at most {MAX_POLL_QUESTION} characters"));
    }
    if !(MIN_POLL_OPTIONS..=MAX_POLL_OPTIONS).contains(&options.len()) {
        return refuse(format!("a poll has {MIN_POLL_OPTIONS} to {MAX_POLL_OPTIONS} answers"));
    }
    if options.iter().any(|o| o.chars().count() > MAX_POLL_OPTION) {
        return refuse(format!("a poll's answers can be at most {MAX_POLL_OPTION} characters each"));
    }
    let mut seen: Vec<String> = options.iter().map(|o| o.to_lowercase()).collect();
    seen.sort();
    if seen.windows(2).any(|pair| pair[0] == pair[1]) {
        return refuse("two of the poll's answers are the same".into());
    }
    Ok(Poll { question, options, multiple })
}

/// The poll as text. Its message says this, for apps without polls.
fn written_out(poll: &Poll) -> String {
    let mut text = format!("{POLL_SIGN}{}", poll.question);
    for (i, option) in poll.options.iter().enumerate() {
        text += &format!("\n{}. {option}", i + 1);
    }
    text
}

/// What a poll asks, from its message's text: all of it that's shown where
/// a message is shown in short.
pub(crate) fn asks(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}

/// The parts of a poll's question, from those of [`asks`].
fn without_sign(mut parts: Vec<TextBlock>) -> Vec<TextBlock> {
    if let Some(first) = parts.first_mut() {
        if let Some(run) = first.runs.first_mut() {
            run.text = run.text.trim_start_matches(POLL_SIGN).to_string();
        }
        first.runs.retain(|run| !run.text.is_empty());
    }
    parts
}

/// The poll a message carries. One that isn't well made, or that the
/// message's text doesn't say, is no poll: the text shows, as it does in an
/// app without them.
pub(crate) fn of_text(text: &Text) -> Option<Poll> {
    let poll = text.poll.as_ref()?;
    let tidy = made(&poll.question, &poll.options, poll.multiple).is_ok_and(|made| made == *poll);
    (tidy && text.attachments.is_empty() && written_out(poll) == text.text).then(|| poll.clone())
}

/// The poll in a message that isn't sent yet. `asked` is as in
/// [`Polls::view`].
pub(crate) fn unasked(text: &Text, asked: impl FnOnce() -> Vec<TextBlock>) -> Option<PollView> {
    let poll = of_text(text)?;
    let option = |text| PollOption { text, voters: Vec::new(), mine: false };
    Some(PollView {
        question: poll.question,
        question_blocks: without_sign(asked()),
        options: poll.options.into_iter().map(option).collect(),
        multiple: poll.multiple,
        closed: false,
        voters: 0,
    })
}

pub(crate) fn keep(conn: &Connection, conversation_id: &[u8], content_id: &[u8], poll: &Poll) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO polls (conversation_id, content_id, poll) VALUES (?1, ?2, ?3)",
        params![conversation_id, content_id, poll.encode_to_vec()],
    )?;
    Ok(())
}

/// Whether a message is a poll.
pub(crate) fn is_poll(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM polls WHERE conversation_id = ?1 AND content_id = ?2)")?
        .query_row(params![conversation_id, content_id], |r| r.get(0))?)
}

/// A vote's choices as they're kept: a byte for each, once, in the poll's
/// order.
fn tidied(choices: &[u32]) -> Vec<u8> {
    let mut choices: Vec<u8> = choices.iter().map(|c| u8::try_from(*c).unwrap_or(u8::MAX)).collect();
    choices.sort_unstable();
    choices.dedup();
    // No vote that fits has more.
    choices.truncate(MAX_POLL_OPTIONS + 1);
    choices
}

/// Whether someone can choose these in a poll.
fn fits(poll: &Poll, choices: &[u8]) -> bool {
    choices.iter().all(|c| usize::from(*c) < poll.options.len()) && (poll.multiple || choices.len() <= 1)
}

/// Someone voted, or closed a poll. `place` is where in the chat; ours has
/// none until it's sent. It's kept whatever it says, since the poll may still
/// be on its way (to a device just linked). Whether it counts shows in
/// [`Polls::view`].
pub(crate) fn cast(
    conn: &Connection,
    conversation_id: &[u8],
    (account_id, username): (&[u8], &str),
    content_id: &[u8],
    vote: &Vote,
    place: Option<Place>,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT OR IGNORE INTO votes (conversation_id, content_id, target, account_id, username, choices, closes, epoch, seq) \
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9 WHERE NOT EXISTS (SELECT 1 FROM messages \
             WHERE conversation_id = ?1 AND content_id = ?3 AND deleted != 0)",
    )?
    .execute(params![
        conversation_id,
        content_id,
        vote.target,
        account_id,
        username,
        if vote.close { Vec::new() } else { tidied(&vote.choices) },
        vote.close,
        place.map(|(epoch, _)| epoch as i64),
        place.map(|(_, seq)| seq as i64)
    ])?;
    Ok(())
}

/// A vote, or the word that a poll is closed.
struct Cast {
    account_id: Vec<u8>,
    username: String,
    choices: Vec<u8>,
    closes: bool,
}

/// The polls of one chat.
pub(crate) struct Polls<'a> {
    conn: &'a Connection,
    conversation_id: &'a [u8],
    polls: HashMap<Vec<u8>, Poll>,
}

impl<'a> Polls<'a> {
    pub(crate) fn of(conn: &'a Connection, conversation_id: &'a [u8]) -> Result<Self> {
        let mut stmt = conn.prepare_cached("SELECT content_id, poll FROM polls WHERE conversation_id = ?1")?;
        let rows = stmt.query_map(params![conversation_id], |r| Ok((r.get(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        let mut polls = HashMap::new();
        for row in rows {
            let (content_id, poll) = row?;
            if let Ok(poll) = Poll::decode(poll.as_slice()) {
                polls.insert(content_id, poll);
            }
        }
        Ok(Self { conn, conversation_id, polls })
    }

    pub(crate) fn has(&self, content_id: &[u8]) -> bool {
        self.polls.contains_key(content_id)
    }

    /// The votes in a poll, in the order they count. Ours have no place while
    /// they wait to go out, and are last. One that never went out, as the chat
    /// ended or we fell behind in it, counts for nobody.
    fn votes(&self, content_id: &[u8]) -> Result<Vec<Cast>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT account_id, username, choices, closes FROM votes v WHERE conversation_id = ?1 AND target = ?2 \
             AND (seq IS NOT NULL OR EXISTS (SELECT 1 FROM outbox o \
                 WHERE o.conversation_id = v.conversation_id AND o.content_id = v.content_id)) \
             ORDER BY seq IS NULL, epoch, seq, rowid",
        )?;
        let rows = stmt.query_map(params![self.conversation_id, content_id], |r| {
            Ok(Cast { account_id: r.get(0)?, username: r.get(1)?, choices: r.get(2)?, closes: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The poll in a message and how it stands, for `me`. `author` sent the
    /// message; `asked` takes what [`asks`] says of it apart, to draw it.
    pub(crate) fn view(
        &self,
        content_id: &[u8],
        author: &[u8],
        me: &[u8],
        asked: impl FnOnce() -> Vec<TextBlock>,
    ) -> Result<Option<PollView>> {
        let Some(poll) = self.polls.get(content_id) else { return Ok(None) };
        let votes = self.votes(content_id)?;
        let closes = votes.iter().position(|v| v.closes && v.account_id == author);
        // Everyone's latest, in the order they voted.
        let mut latest: Vec<&Cast> = Vec::new();
        for vote in votes[..closes.unwrap_or(votes.len())].iter().filter(|v| !v.closes && fits(poll, &v.choices)) {
            latest.retain(|v| v.account_id != vote.account_id);
            if !vote.choices.is_empty() {
                latest.push(vote);
            }
        }
        let option = |(i, text): (usize, &String)| {
            let chose = || latest.iter().filter(move |v| v.choices.iter().any(|c| usize::from(*c) == i));
            PollOption {
                text: text.clone(),
                voters: chose().map(|v| v.username.clone()).collect(),
                mine: chose().any(|v| v.account_id == me),
            }
        };
        Ok(Some(PollView {
            question: poll.question.clone(),
            question_blocks: without_sign(asked()),
            options: poll.options.iter().enumerate().map(option).collect(),
            multiple: poll.multiple,
            closed: closes.is_some(),
            voters: latest.len() as u32,
        }))
    }
}

impl Client {
    /// Sends a poll to a chat, with 2 to 10 answers. Returns its message's id.
    pub fn send_poll(
        &self,
        conversation_id: &str,
        question: &str,
        options: &[String],
        multiple: bool,
        how: &SendOptions<'_>,
    ) -> Result<String> {
        let poll = made(question, options, multiple)?;
        let text = written_out(&poll);
        self.send_message(conversation_id, NewText { text: &text, poll: Some(poll), ..NewText::default() }, how)
    }

    /// Votes in a poll, in place of any vote of ours before. `choices` are
    /// places in its list of answers, from 0; none takes our vote back.
    pub fn vote(&self, conversation_id: &str, message_id: &str, choices: &[u32]) -> Result<()> {
        self.cast(conversation_id, message_id, choices, false)
    }

    /// Closes a poll of ours: votes after this don't count.
    pub fn close_poll(&self, conversation_id: &str, message_id: &str) -> Result<()> {
        self.cast(conversation_id, message_id, &[], true)
    }

    fn cast(&self, conversation_id: &str, message_id: &str, choices: &[u32], close: bool) -> Result<()> {
        let vote = Vote { target: parse_id(message_id)?, choices: choices.to_vec(), close };
        self.send_changed(conversation_id, Body::Vote(vote.clone()), |ctx, conv, content| {
            let me = &ctx.account.account_id;
            let refuse = |why: &str| Err(Error::InvalidInput(why.into()));
            let author: Option<Vec<u8>> = ctx
                .conn
                .query_row(
                    "SELECT sender_account FROM messages WHERE conversation_id = ?1 AND content_id = ?2",
                    params![conv.id, vote.target],
                    |r| r.get(0),
                )
                .optional()?;
            let polls = Polls::of(ctx.conn, &conv.id)?;
            let (Some(author), Some(poll)) = (author, polls.polls.get(&vote.target)) else {
                return refuse("that message isn't a poll");
            };
            if polls.view(&vote.target, &author, me, Vec::new)?.is_some_and(|poll| poll.closed) {
                return refuse("the poll is closed");
            }
            if close && author != *me {
                return refuse("only whoever made a poll can close it");
            }
            if !fits(poll, &tidied(choices)) {
                return refuse("those aren't answers one can choose in this poll");
            }
            cast(ctx.conn, &conv.id, (me, &ctx.account.username), &content.id, &vote, None)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(all: &[&str]) -> Vec<String> {
        all.iter().map(|o| o.to_string()).collect()
    }

    #[test]
    fn only_a_poll_that_says_what_its_text_says_is_one() {
        let poll = made("  Where do \n we eat? ", &options(&["Pizza ", "", "Sushi"]), false).unwrap();
        let text = written_out(&poll);
        assert_eq!(text, "📊 Where do we eat?\n1. Pizza\n2. Sushi");
        assert_eq!(asks(&text), "📊 Where do we eat?");
        let sent = Text { text, poll: Some(poll.clone()), ..Text::default() };
        assert_eq!(of_text(&sent), Some(poll.clone()));

        let with = |change: &dyn Fn(&mut Text)| {
            let mut sent = sent.clone();
            change(&mut sent);
            of_text(&sent)
        };
        // An older app's readers would see something else than we do.
        assert_eq!(with(&|t| t.text = "Hello".into()), None);
        assert_eq!(with(&|t| t.poll.as_mut().unwrap().options[1] = "Nothing".into()), None);
        assert_eq!(with(&|t| t.attachments = vec![Default::default()]), None);
        // Not as we'd make one, though the text fits.
        for (question, answers) in [
            ("Where?", vec!["Here"]),
            ("Where?", vec!["Here", "HERE"]),
            ("Where?", vec!["Here", " There"]),
            ("", vec!["Here", "There"]),
            ("Where?", vec!["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"]),
        ] {
            let poll = Poll { question: question.into(), options: options(&answers), multiple: false };
            assert_eq!(of_text(&Text { text: written_out(&poll), poll: Some(poll), ..Text::default() }), None);
        }
    }

    #[test]
    fn a_poll_has_its_limits() {
        let refused = |question: &str, answers: &[String]| match made(question, answers, true) {
            Err(Error::InvalidInput(why)) => why,
            other => panic!("{other:?}"),
        };
        assert_eq!(refused(" ", &options(&["a", "b"])), "a poll needs a question");
        assert_eq!(refused("q", &options(&["a", " "])), "a poll has 2 to 10 answers");
        assert_eq!(refused("q", &options(&["Yes", "yes"])), "two of the poll's answers are the same");
        assert!(refused(&"q".repeat(301), &options(&["a", "b"])).contains("300"));
        assert!(refused("q", &["a".repeat(101), "b".into()]).contains("100"));
        assert!(made(&"ü".repeat(300), &["ü".repeat(100), "b".into()], true).is_ok());
    }

    #[test]
    fn the_result_goes_by_the_servers_order() {
        let dir = tempfile::tempdir().unwrap();
        let conn = crate::store::open_with_key(&dir.path().join("polls.db"), None).unwrap();
        let (chat, id) = (vec![1u8; 16], vec![2u8; 16]);
        keep(&conn, &chat, &id, &made("q", &options(&["a", "b", "c"]), false).unwrap()).unwrap();
        let mut next = 10u8;
        let mut say = |who: u8, choices: &[u32], close: bool, place: Option<Place>| {
            next += 1;
            let vote = Vote { target: id.clone(), choices: choices.to_vec(), close };
            cast(&conn, &chat, (&[who], &format!("p{who}")), &[next; 16], &vote, place).unwrap();
        };
        let stands = |me: u8| {
            let view = Polls::of(&conn, &chat).unwrap().view(&id, &[1], &[me], Vec::new).unwrap().unwrap();
            let options: Vec<String> = view.options.iter().map(|o| o.voters.join(" ")).collect();
            (options.join("|"), view.voters, view.closed, view.options.iter().position(|o| o.mine))
        };
        assert_eq!(stands(1), ("||".into(), 0, false, None));
        // Later in the chat counts, whatever came in first.
        say(2, &[1], false, Some((3, 9)));
        say(2, &[0], false, Some((3, 7)));
        say(3, &[1], false, Some((2, 90)));
        assert_eq!(stands(2), ("|p3 p2|".into(), 2, false, Some(1)));
        // What nobody could choose doesn't count, nor take a vote's place.
        say(2, &[7], false, Some((3, 10)));
        say(2, &[0, 1], false, Some((3, 11)));
        say(3, &[], false, Some((3, 12)));
        assert_eq!(stands(3), ("|p2|".into(), 1, false, None));
        // Ours, before the server has it: last, while it waits to go out.
        say(3, &[2], false, None);
        assert_eq!(stands(3), ("|p2|".into(), 1, false, None));
        let waits = "INSERT INTO outbox (conversation_id, kind, state, client_msg_id, content_id, created_at) \
                     SELECT conversation_id, 1, 0, content_id, content_id, 0 FROM votes WHERE seq IS NULL";
        conn.execute(waits, []).unwrap();
        assert_eq!(stands(3), ("|p2|p3".into(), 2, false, Some(2)));
        // Closed: by its author only, and only for what comes after.
        say(2, &[], true, Some((3, 13)));
        assert!(!stands(3).2);
        say(1, &[], true, Some((4, 1)));
        assert_eq!(stands(3), ("|p2|".into(), 1, true, None));
        say(4, &[0], false, Some((4, 2)));
        say(5, &[0], false, Some((3, 14)));
        assert_eq!(stands(3), ("p5|p2|".into(), 2, true, None));
    }
}
