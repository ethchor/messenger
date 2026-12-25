//! Messages pinned to the top of a chat, for everyone in it (docs/TEAMS.md).
//!
//! What's pinned is among the chat's rules (see rules.rs), so people who come
//! later see it too. They don't have the message, so a pin brings a copy of
//! what it says. A device that has the message shows that, as it reads now.
//!
//! A pin goes with its message. Once that was deleted or has disappeared, it
//! isn't shown any more, and a device that may change the chat takes it out.
//! After an edit, one brings the copy up to date. Every device that may sees
//! to it, each at a moment of its own, so most of them find it done.

use std::collections::{HashMap, HashSet};

use messenger_protocol::{
    normalize_username,
    v1::{ChatRules, Pin},
    CONTENT_ID_LEN,
};
use prost::Message as _;
use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    client::{parse_id, Client, Ctx, Op},
    disappearing, formatting, judge, media, mls as group_ops,
    names::visible,
    rules::{self, RuleChange},
    store::{self, message_status, ConversationRow},
    views::{quoted, MessageView},
    Error, Result,
};

/// Most messages pinned in a chat.
pub const MAX_PINNED_MESSAGES: usize = 10;
/// The most a pin says of its message, in bytes.
const MAX_COPY: usize = 500;

/// A message pinned to the top of its chat.
#[derive(Debug, Clone)]
pub struct PinnedMessage {
    pub message_id: String,
    /// Who wrote it, by username.
    pub sender: String,
    pub sent_at_ms: i64,
    /// What it says, in short: without marks, and "Photo" for only a photo.
    pub text: String,
    /// When it disappears, if it does.
    pub disappears_at_ms: Option<i64>,
    /// Someone we blocked wrote it, so nothing else is said about it here.
    pub blocked: bool,
    /// The message itself. One from before we came isn't on this device, nor
    /// is any once the chat was cleared here. Then `text` is how it begins.
    pub message: Option<MessageView>,
}

// ---- what the rules say ----

/// A pin as it's in a chat's rules, if this app can read it.
fn read(pin: &[u8]) -> Option<Pin> {
    Pin::decode(pin).ok().filter(|pin| pin.target.len() == CONTENT_ID_LEN)
}

/// A chat's pins, the last one first. Whatever a changed app put there, it's
/// one for a message, and no more than ours would.
fn of(rules: &ChatRules) -> Vec<Pin> {
    let mut seen = HashSet::new();
    let pins = rules.pins.iter().rev().filter_map(|pin| read(pin));
    pins.filter(|pin| seen.insert(pin.target.clone())).take(MAX_PINNED_MESSAGES).collect()
}

/// The ids of the messages pinned in a chat.
pub(crate) fn ids(conn: &Connection, chat: &[u8]) -> Result<HashSet<Vec<u8>>> {
    Ok(of(&rules::of(conn, chat)?.known).into_iter().map(|pin| pin.target).collect())
}

/// How many messages `after` has pinned that `before` hadn't.
pub(crate) fn new_ones(before: &ChatRules, after: &ChatRules) -> usize {
    let before: HashSet<_> = of(before).into_iter().map(|pin| pin.target).collect();
    of(after).into_iter().filter(|pin| !before.contains(&pin.target)).count()
}

/// When a pin says its message goes, if it does.
fn until(pin: &Pin) -> Option<i64> {
    (pin.until_ms != 0).then(|| i64::try_from(pin.until_ms).unwrap_or(i64::MAX))
}

/// Whether a pin's message was deleted, or has gone. For one that was never
/// here, that's what the pin says.
fn is_over(conn: &Connection, now: i64, chat: &[u8], pin: &Pin) -> Result<bool> {
    Ok(until(pin).is_some_and(|at| at <= now)
        || store::deleted_by(conn, chat, &pin.target)? != 0
        || disappearing::has_gone(conn, chat, &pin.target)?)
}

/// What goes into the rules for a message that's here, or why it can't be
/// pinned.
fn copy(conn: &Connection, chat: &[u8], id: &[u8]) -> Result<std::result::Result<Pin, &'static str>> {
    if disappearing::has_gone(conn, chat, id)? {
        return Ok(Err(disappearing::GONE));
    }
    let found = conn
        .prepare_cached(
            "SELECT sender_username, sent_at, text, system, deleted, vanish, status FROM messages \
             WHERE conversation_id = ?1 AND content_id = ?2",
        )?
        .query_row(params![chat, id], |r| {
            let sent = [message_status::SENT, message_status::RECEIVED].contains(&r.get(6)?);
            let why = match (r.get(3)?, r.get(4)?, r.get(5)?) {
                (true, ..) => Some("only what someone said can be pinned"),
                (_, true, _) => Some("that message was deleted"),
                (.., true) => Some("in vanish mode nothing is kept, so a message can't be pinned"),
                _ if !sent => Some("that message hasn't been sent yet"),
                _ => None,
            };
            let sent_at_ms = r.get::<_, i64>(1)?.max(0) as u64;
            Ok((Pin { target: id.to_vec(), sender: r.get(0)?, sent_at_ms, text: r.get(2)?, until_ms: 0 }, why))
        })
        .optional()?;
    let mut pin = match found {
        Some((pin, None)) => pin,
        Some((_, Some(why))) => return Ok(Err(why)),
        None => return Ok(Err("no such message")),
    };
    if pin.text.is_empty() {
        pin.text = media::summary(&store::attachments(conn, chat, id)?).unwrap_or_default();
    }
    pin.text = beginning(&pin.text);
    pin.until_ms = disappearing::goes_at(conn, chat, id)?.map_or(0, |at| at.max(0) as u64);
    Ok(Ok(pin))
}

/// As much of a text as a pin holds.
fn beginning(text: &str) -> String {
    if text.len() <= MAX_COPY {
        return text.to_string();
    }
    let mut end = MAX_COPY - '…'.len_utf8();
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", text[..end].trim_end())
}

// ---- changing them ----

/// A chat's `pins` once a change is made to them, by what its messages say
/// now that its turn has come. `None` for a change of something else.
pub(crate) fn once(ctx: &Ctx<'_>, chat: &[u8], pins: &[Vec<u8>], change: &RuleChange) -> Result<Option<Vec<Vec<u8>>>> {
    // Those that are over go with whatever changes. What this app can't read
    // is for one that can.
    let mut kept = Vec::new();
    for pin in pins {
        let over = read(pin).map_or(Ok(false), |pin| is_over(ctx.conn, ctx.now, chat, &pin))?;
        if !over {
            kept.push(pin.clone());
        }
    }
    match change {
        RuleChange::Pin { targets, along } => {
            for target in targets {
                let there: HashSet<_> = kept.iter().filter_map(|pin| read(pin)).map(|pin| pin.target).collect();
                // It may have been deleted since.
                let Ok(pin) = copy(ctx.conn, chat, target)? else { continue };
                if there.contains(target) {
                    continue;
                }
                if there.len() >= MAX_PINNED_MESSAGES {
                    if *along {
                        break;
                    }
                    let why = format!("{MAX_PINNED_MESSAGES} messages are pinned already, the most a chat can have");
                    return Err(Error::NotAllowed(why));
                }
                kept.push(pin.encode_to_vec());
            }
        }
        RuleChange::Unpin { target } => kept.retain(|pin| read(pin).is_none_or(|pin| pin.target != *target)),
        RuleChange::TidyPins { edited } => {
            for bytes in &mut kept {
                let Some(pin) = read(bytes).filter(|pin| edited.as_ref() == Some(&pin.target)) else { continue };
                let Ok(now) = copy(ctx.conn, chat, &pin.target)? else { continue };
                if now.text != pin.text {
                    *bytes = saying(bytes, &pin, now.text);
                }
            }
        }
        _ => return Ok(None),
    }
    Ok(Some(kept))
}

/// A pin that says something else. What a newer app put in it stays.
fn saying(bytes: &[u8], pin: &Pin, text: String) -> Vec<u8> {
    let new = Pin { text, ..pin.clone() };
    judge::rewritten(bytes, pin, &new).unwrap_or_else(|| new.encode_to_vec())
}

/// Has a chat's pins put right, where they need it and we may: one whose
/// message has gone is taken out, and what the one for `edited` says is
/// brought up to date. Whoever knows first does it `right_away`.
///
/// Only an edit that just came in makes a pin say something else. If it were
/// enough that ours reads differently, a device that missed an edit would put
/// the old words back, and another one the new.
pub(crate) fn look_after(ctx: &Ctx<'_>, conv: &ConversationRow, edited: Option<&[u8]>, right_away: bool) -> Result<()> {
    let rules = rules::of(ctx.conn, &conv.id)?;
    let ours_to_do = conv.active && !ctx.is_connector() && rules.allow(rules.known.edit, &ctx.account.account_id);
    if rules.known.pins.is_empty() || !ours_to_do {
        return Ok(());
    }
    let change = RuleChange::TidyPins { edited: edited.map(<[u8]>::to_vec) };
    if once(ctx, &conv.id, &rules.known.pins, &change)?.as_ref() == Some(&rules.known.pins) {
        return Ok(());
    }
    let op = serde_json::to_string(&Op::Rules { change })?;
    if store::has_open_op(ctx.conn, &conv.id, &op)? {
        return Ok(());
    }
    let op = store::insert_op(ctx.conn, &conv.id, &op)?;
    if !right_away {
        let group = group_ops::load_group(ctx.provider, &conv.id)?;
        store::delay_op(ctx.conn, op, rules::some_time_soon(ctx, &group)?)?;
    }
    Ok(())
}

/// A chat's rules changed. What one of its new pins says may be out of date
/// already: its message was deleted here, or, if we pinned it, edited while
/// that was on its way.
pub(crate) fn follow(ctx: &Ctx<'_>, conv: &ConversationRow, before: &ChatRules, by_us: bool) -> Result<()> {
    let now = rules::of(ctx.conn, &conv.id)?.known;
    if before.pins.iter().any(|pin| !now.pins.contains(pin) && read(pin).is_some_and(|pin| pin.until_ms != 0)) {
        disappearing::note_gone(ctx.conn)?;
    }
    look_after(ctx, conv, None, by_us)?;
    if by_us {
        let known: HashSet<_> = before.pins.iter().filter_map(|pin| read(pin)).map(|pin| pin.target).collect();
        for pin in of(&now).iter().filter(|pin| !known.contains(&pin.target)) {
            look_after(ctx, conv, Some(&pin.target), true)?;
        }
    }
    Ok(())
}

/// The 1:1 chat `from` carries on as `into`, with the same person: what's
/// pinned in it comes along. Every device in both sees to it at a moment of
/// its own, and most of them find it done.
pub(crate) fn go_along(ctx: &Ctx<'_>, from: &[u8], into: &[u8]) -> Result<()> {
    let mut targets: Vec<_> = of(&rules::of(ctx.conn, from)?.known).into_iter().rev().map(|pin| pin.target).collect();
    // With what we were about to change.
    for op in store::open_ops(ctx.conn, from)? {
        match serde_json::from_str(&op) {
            Ok(Op::Rules { change: RuleChange::Pin { targets: new, .. } }) => targets.extend(new),
            Ok(Op::Rules { change: RuleChange::Unpin { target } }) => targets.retain(|t| *t != target),
            _ => {}
        }
    }
    if targets.is_empty() {
        return Ok(());
    }
    let change = RuleChange::Pin { targets, along: true };
    let op = store::insert_op(ctx.conn, into, &serde_json::to_string(&Op::Rules { change })?)?;
    let group = group_ops::load_group(ctx.provider, into)?;
    store::delay_op(ctx.conn, op, rules::some_time_soon(ctx, &group)?)
}

impl Client {
    /// Pins a message to the top of its chat, for everyone in it and those
    /// who come later, if the chat's rules let us. People who come later see
    /// how it begins, though they can't read what was said before them.
    pub fn pin_message(&self, conversation_id: &str, message_id: &str) -> Result<()> {
        let id = parse_id(message_id)?;
        self.change_rules(conversation_id, |ctx, group| {
            let chat = group.group_id().as_slice();
            if let Err(why) = copy(ctx.conn, chat, &id)? {
                return Err(Error::InvalidInput(why.into()));
            }
            let change = RuleChange::Pin { targets: vec![id], along: false };
            // Refuses it right away when there's no room.
            once(ctx, chat, &rules::of(ctx.conn, chat)?.known.pins, &change)?;
            Ok(change)
        })
    }

    /// Takes a pinned message down again, for everyone.
    pub fn unpin_message(&self, conversation_id: &str, message_id: &str) -> Result<()> {
        let target = parse_id(message_id)?;
        self.change_rules(conversation_id, |_, _| Ok(RuleChange::Unpin { target }))
    }

    /// What's pinned in a chat, the last one first. Nothing in one we're no
    /// longer in.
    pub fn pinned_messages(&self, conversation_id: &str) -> Result<Vec<PinnedMessage>> {
        let chat = self.chat_id(conversation_id)?;
        let mut pinned = Vec::new();
        {
            let state = self.lock()?;
            let conn = &state.conn;
            let conv = store::conversation(conn, &chat)?.ok_or(Error::ConversationNotFound)?;
            let pins = if conv.active { of(&rules::of(conn, &chat)?.known) } else { Vec::new() };
            for pin in pins {
                if !is_over(conn, self.now(), &chat, &pin)? {
                    pinned.push(shown(conn, &chat, &pin)?);
                }
            }
        }
        let here: Vec<&str> = pinned.iter().filter(|p| !p.blocked).map(|p| p.message_id.as_str()).collect();
        if here.is_empty() {
            return Ok(pinned);
        }
        let messages = self.messages_by_id(conversation_id, &here)?;
        let mut messages: HashMap<String, MessageView> = messages.into_iter().map(|m| (m.id.clone(), m)).collect();
        for pin in &mut pinned {
            pin.message = messages.remove(&pin.message_id);
        }
        Ok(pinned)
    }
}

/// A pin, but for its message.
fn shown(conn: &Connection, chat: &[u8], pin: &Pin) -> Result<PinnedMessage> {
    let is_here = store::has_message(conn, chat, &pin.target)?;
    let (sender, text) = if is_here {
        let message = quoted(conn, chat, &pin.target)?;
        (message.sender, message.text)
    } else {
        // It's what somebody's app wrote.
        let sender = normalize_username(&pin.sender).unwrap_or_default();
        (sender, formatting::plain(&beginning(&visible(&pin.text))))
    };
    let blocked = store::is_blocked(conn, &sender)?;
    let goes_at = disappearing::goes_at(conn, chat, &pin.target)?;
    Ok(PinnedMessage {
        message_id: hex::encode(&pin.target),
        sender: if blocked { String::new() } else { sender },
        sent_at_ms: i64::try_from(pin.sent_at_ms).unwrap_or(i64::MAX),
        text: if blocked { String::new() } else { text },
        disappears_at_ms: goes_at.into_iter().chain(until(pin)).min(),
        blocked,
        message: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(id: u8, text: &str) -> Vec<u8> {
        Pin { target: vec![id; CONTENT_ID_LEN], text: text.into(), ..Pin::default() }.encode_to_vec()
    }

    #[test]
    fn a_pin_holds_the_beginning_of_a_long_text() {
        assert_eq!(beginning("Lunch is at one"), "Lunch is at one");
        let just = "a".repeat(MAX_COPY);
        assert_eq!(beginning(&just), just);
        for long in ["a".repeat(MAX_COPY + 1), "é".repeat(300), "👩‍🚀 up ".repeat(80), "日本".repeat(200)] {
            let short = beginning(&long);
            assert!(short.len() <= MAX_COPY && short.len() > MAX_COPY - 8, "{} bytes", short.len());
            assert!(long.starts_with(short.strip_suffix('…').unwrap()));
        }
    }

    #[test]
    fn what_a_newer_app_adds_to_a_pin_stays() {
        // Something in field 15, which this app doesn't know.
        let newer = [pin(1, "We meet at five"), vec![15 << 3 | 2, 3, b'n', b'e', b'w']].concat();
        let now = saying(&newer, &read(&newer).unwrap(), "We meet at six".into());
        assert_eq!(read(&now).unwrap(), Pin { text: "We meet at six".into(), ..read(&newer).unwrap() });
        assert!(now.ends_with(b"new"));
    }

    #[test]
    fn what_a_changed_app_pins_is_kept_within_bounds() {
        let ids = |pins: Vec<Vec<u8>>| -> Vec<u8> {
            of(&ChatRules { pins, ..ChatRules::default() }).iter().map(|pin| pin.target[0]).collect()
        };
        assert_eq!(ids(vec![pin(1, "one"), pin(2, "two")]), [2, 1]);
        // Of two for one message, the later one counts.
        let twice = ChatRules { pins: vec![pin(1, "one"), pin(2, "two"), pin(1, "won")], ..ChatRules::default() };
        assert_eq!(of(&twice).iter().map(|pin| pin.text.as_str()).collect::<Vec<_>>(), ["won", "two"]);
        assert_eq!(ids((1..=60).map(|n| pin(n, "more")).collect()), (51..=60).rev().collect::<Vec<_>>());
        // Nor does what can't be read take up any room.
        let mut odd = vec![vec![0xff, 1], Vec::new(), Pin { target: vec![1; 3], ..Pin::default() }.encode_to_vec()];
        odd.extend((1..=10).map(|n| pin(n, "one")));
        assert_eq!(ids(odd).len(), 10);
    }
}
