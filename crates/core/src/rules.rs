//! A chat's rules: who leads it, and what's left to them (docs/TEAMS.md).
//!
//! They're in the chat itself, so everyone in it has the same ones, and every
//! device holds each change against them (see judge.rs). This is the rest:
//! setting them, what they say to whoever uses this device, and the notices
//! about them.
//!
//! It's also what they say about messages. Those change nothing about the
//! chat, so there each app keeps to the rules by itself: it doesn't send what
//! they don't allow, and passes over what a changed app sends all the same. A
//! message can only be read with the chat as it was when it was sealed, so
//! whoever sends one and everyone who gets it go by the same rules.
//!
//! A chat has none until someone sets the first one. Every device in it has
//! to know rules by then, so each one tells its chats once that it does
//! ([`speak_up`]), and leaves new keys with the server for being added.

use std::{
    borrow::Cow,
    collections::{BTreeSet, HashMap, HashSet},
};

use messenger_protocol::{
    normalize_username, padding,
    v1::{chat_rules::Who, content::Body, ChatRules, Content, MemberIdentity},
};
use openmls::prelude::MlsGroup;
use openmls_libcrux_crypto::CryptoProvider;
use prost::Message as _;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{
    back,
    client::{meta_key, Client, Ctx, Invitee, Op, REFRESH_OP},
    disappearing::{timer_of, timer_words},
    expenses,
    formatting::{self, TextBlock},
    judge::{self, Chat, Leaf, Rules},
    keys, links, mentions,
    mls::{self as group_ops, MemberInfo},
    names::{mark, visible},
    pins,
    provider::Provider,
    store::{self, conversation_kind, deleted_by, op_state, ConversationRow},
    Error, Result,
};

/// Whether this app tells chats that it knows their rules. It's off until the
/// app keeps to every one of them, so no chat can have any before that.
pub(crate) const READY: bool = false;

/// The longest a group's description can be, in characters.
pub const MAX_DESCRIPTION: usize = 2000;
/// Most people a chat remembers as taken out by an admin.
const MAX_REMOVED: usize = 100;
/// In a group of more people than this, one admin is too few: if they lose
/// their phone, nobody can change it any more.
const ENOUGH_FOR_ONE_ADMIN: usize = 5;
/// When every device in a chat has something to change about it, each picks
/// its moment within this long for each of them, to stay out of the others'
/// way.
const SPREAD_MS: i64 = 2_000;

/// Something a chat can leave to its admins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Permission {
    /// Adding people.
    Add,
    /// Changing the chat's name, colour, picture and description, and what's
    /// pinned in it.
    Edit,
    /// Writing in the chat itself. Left to admins, it's an announcement
    /// channel: the others react, vote, and answer in threads.
    Post,
    /// Mentioning `@everyone`.
    MentionEveryone,
    /// Starting calls. Anyone can join one that's going on.
    StartCalls,
}

impl Permission {
    const ALL: [Self; 5] = [Self::Add, Self::Edit, Self::Post, Self::MentionEveryone, Self::StartCalls];

    fn of(self, rules: &mut ChatRules) -> &mut i32 {
        match self {
            Self::Add => &mut rules.add,
            Self::Edit => &mut rules.edit,
            Self::Post => &mut rules.post,
            Self::MentionEveryone => &mut rules.mention_everyone,
            Self::StartCalls => &mut rules.start_calls,
        }
    }

    /// For notices, after "let everyone" or "let only admins".
    fn words(self) -> &'static str {
        match self {
            Self::Add => "add people",
            Self::Edit => "change the group’s name, picture, pins and description",
            Self::Post => "send messages",
            Self::MentionEveryone => "mention everyone",
            Self::StartCalls => "start calls",
        }
    }
}

/// One thing to change about a chat's rules. It's made to the rules as they
/// are when its turn comes, so two people changing different things both get
/// through.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum RuleChange {
    /// Someone is an admin from now on, or isn't any more.
    Admin { account_id: Vec<u8>, on: bool },
    /// Only admins may do something, or everyone.
    Allow { what: Permission, only_admins: bool },
    /// A message wakes only the people it's for.
    Quiet { on: bool },
    /// A call shows in the chat, and rings nobody.
    QuietCalls { on: bool },
    /// What's written from now on disappears this long after it arrived; 0:
    /// it stays. `instead_of` is the timer it's to replace. If someone else has
    /// changed that by the time this gets its turn, the shorter one stays, so
    /// it doesn't matter which of two set at once comes first. It's `None` for
    /// the timer of a 1:1 chat that carries on as another (see
    /// disappearing.rs): there, too, a shorter one stays.
    Timer { after_s: u32, instead_of: Option<u32> },
    /// These messages are pinned to the top of the chat (see pins.rs). They
    /// may come `along` from a 1:1 chat that carries on as this one.
    Pin { targets: Vec<Vec<u8>>, along: bool },
    /// This one isn't any more.
    Unpin { target: Vec<u8> },
    /// Pins go with their messages: those whose message has gone are taken
    /// out, and the one for `edited` says what that says now.
    TidyPins { edited: Option<Vec<u8>> },
    /// What the group is about. Empty for nothing.
    Describe { text: String },
}

impl RuleChange {
    /// What it takes to make it.
    fn act(&self) -> Act {
        match self {
            Self::Pin { .. } | Self::Unpin { .. } | Self::TidyPins { .. } | Self::Describe { .. } => Act::Edit,
            _ => Act::SetRules,
        }
    }

    /// Whether it's something every device sees to by itself, and nobody asked
    /// for.
    pub fn by_itself(&self) -> bool {
        matches!(self, Self::TidyPins { .. } | Self::Pin { along: true, .. })
    }

    /// Whether it needs someone to lead the chat.
    fn needs_admins(&self) -> bool {
        matches!(self, Self::Admin { on: true, .. } | Self::Allow { only_admins: true, .. })
    }

    /// Makes the change for `me`. Where nobody leads the chat yet, whoever
    /// leaves something to admins becomes the first one. What becomes of pins
    /// depends on their messages: [`pins::once`] has that.
    pub fn make(&self, rules: &mut ChatRules, me: &[u8]) {
        if rules.admins.is_empty() && self.needs_admins() {
            rules.admins.push(me.to_vec());
        }
        match self {
            Self::Admin { account_id, on } => {
                let is_one = rules.admins.contains(account_id);
                if *on && !is_one {
                    rules.admins.push(account_id.clone());
                } else if !on && is_one {
                    rules.admins.retain(|a| a != account_id);
                    if rules.admins.is_empty() {
                        judge::open_up(rules);
                    }
                }
            }
            Self::Allow { what, only_admins } => {
                let who = if *only_admins { Who::Admins } else { Who::Everyone } as i32;
                let before = std::mem::replace(what.of(rules), who);
                // Where only admins write, calls are theirs to start as well,
                // unless they say otherwise after.
                if *what == Permission::Post && before != who {
                    rules.start_calls = who;
                }
            }
            Self::Quiet { on } => rules.quiet = *on,
            Self::QuietCalls { on } => rules.quiet_calls = *on,
            Self::Timer { after_s, instead_of } => {
                let now = timer_of(rules);
                let shorter = *after_s != 0 && (now == 0 || *after_s < now);
                if shorter || *instead_of == Some(now) {
                    rules.disappear_after_s = *after_s;
                }
            }
            Self::Pin { .. } | Self::Unpin { .. } | Self::TidyPins { .. } => {}
            Self::Describe { text } => rules.description = text.clone(),
        }
    }
}

/// What the rules say about someone's messages and calls. A connector speaks
/// for its person, so it may do what they may.
impl Rules {
    /// Whether someone may write in the chat itself, and not only in threads.
    pub fn may_post(&self, account_id: &[u8]) -> bool {
        self.allow(self.known.post, account_id)
    }

    /// Whether `@everyone` in what they write is more than plain text.
    pub fn may_mention_everyone(&self, account_id: &[u8]) -> bool {
        self.allow(self.known.mention_everyone, account_id)
    }

    /// Whether they may start a call. Joining one is open to everyone.
    pub fn may_start_call(&self, account_id: &[u8]) -> bool {
        self.allow(self.known.start_calls, account_id)
    }

    /// Whether they may delete what others wrote, for everyone. Nobody may in
    /// a chat without admins.
    pub fn may_delete(&self, account_id: &[u8]) -> bool {
        !self.known.admins.is_empty() && self.led_by(account_id)
    }
}

/// Keeps the list of those an admin took out: `out` go on it, and whoever is
/// let `back` in comes off it.
pub(crate) fn shut_out<'a>(
    rules: &mut ChatRules,
    out: impl Iterator<Item = &'a [u8]>,
    back: impl Iterator<Item = &'a [u8]>,
) {
    for account_id in out {
        if !rules.removed.iter().any(|r| r == account_id) {
            rules.removed.push(account_id.to_vec());
        }
    }
    let back: BTreeSet<&[u8]> = back.collect();
    rules.removed.retain(|r| !back.contains(r.as_slice()));
    let too_many = rules.removed.len().saturating_sub(MAX_REMOVED);
    rules.removed.drain(..too_many);
}

/// What someone wants to do in a chat.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Act {
    Add,
    Remove,
    Edit,
    SetRules,
    /// Write in the chat itself, or share where they are with it.
    Post,
}

const POST: &str = "only admins can send messages in this chat";

/// The fault that has a device make changes its chat's rules don't allow, as
/// a changed app could (tests only).
pub(crate) const BREAK_THE_RULES: &str = "break-the-rules";

/// Whether we may, as far as this device knows the chat's rules.
pub(crate) fn check(ctx: &Ctx<'_>, conversation_id: &[u8], act: Act) -> Result<()> {
    let rules = of(ctx.conn, conversation_id)?;
    let me = &ctx.account.account_id;
    let (allowed, why) = match act {
        Act::Add => (rules.allow(rules.known.add, me), judge::ADD),
        Act::Remove => (rules.led_by(me), judge::REMOVE),
        Act::Edit => (rules.allow(rules.known.edit, me), judge::EDIT),
        Act::SetRules => (rules.led_by(me), judge::RULES),
        Act::Post => (rules.may_post(me), POST),
    };
    if allowed || ctx.fault == Some(BREAK_THE_RULES) {
        Ok(())
    } else {
        Err(Error::NotAllowed(why.into()))
    }
}

/// What becomes of something of ours as it's about to be sealed.
pub(crate) enum LastWord<'a> {
    /// It goes out, like this.
    Goes(Cow<'a, [u8]>),
    /// It doesn't, and this is what the chat says about that, if anything.
    Stays(Option<&'static str>),
}

/// Holds what waited to go out against the chat's rules once more: they may
/// have changed since it was written.
pub(crate) fn last_word<'a>(ctx: &Ctx<'_>, conversation_id: &[u8], plaintext: &'a [u8]) -> Result<LastWord<'a>> {
    let as_it_is = LastWord::Goes(Cow::Borrowed(plaintext));
    let content = padding::unpad(plaintext).ok().and_then(|bytes| Content::decode(bytes).ok());
    let Some(mut content) = content else { return Ok(as_it_is) };
    let (rules, me) = (of(ctx.conn, conversation_id)?, &ctx.account.account_id);
    if ctx.fault == Some(BREAK_THE_RULES) {
        return Ok(as_it_is);
    }
    Ok(match &mut content.body {
        Some(Body::Text(text)) if !rules.may_post(me) && !expenses::is_open_to_all(text) => {
            if !text.in_thread {
                LastWord::Stays(Some("Not sent: only admins can send messages now"))
            } else if text.also_in_chat {
                text.also_in_chat = false;
                store::show_only_in_thread(ctx.conn, conversation_id, &content.id)?;
                LastWord::Goes(Cow::Owned(padding::pad(&content.encode_to_vec())))
            } else {
                as_it_is
            }
        }
        Some(Body::Location(location)) if location.sharing && !rules.may_post(me) => LastWord::Stays(None),
        Some(Body::Typing(_)) if !rules.may_post(me) => LastWord::Stays(None),
        Some(Body::Delete(delete))
            if !rules.may_delete(me)
                && store::deleted_by(ctx.conn, conversation_id, &delete.target)? == deleted_by::ADMIN =>
        {
            LastWord::Stays(Some("A message you deleted is still there for the others: only admins can delete those"))
        }
        _ => as_it_is,
    })
}

/// What a chat's rules mean for what's kept here: where only admins write,
/// only they share where they are.
pub(crate) fn follow(ctx: &Ctx<'_>, conversation_id: &[u8]) -> Result<()> {
    let rules = of(ctx.conn, conversation_id)?;
    if !rules.may_post(&ctx.account.account_id) {
        store::delete_location_share(ctx.conn, conversation_id)?;
    }
    for account_id in store::who_shares_locations(ctx.conn, conversation_id)? {
        if !rules.may_post(&account_id) {
            store::delete_location(ctx.conn, conversation_id, &account_id)?;
        }
    }
    Ok(())
}

/// Leaves out the devices whose app is from before rules, where another
/// device of theirs is in the chat already or comes with them. They come in
/// once they're updated.
pub(crate) fn leave_out(crypto: &CryptoProvider, members: &[MemberInfo], coming: &mut Vec<Invitee>) {
    let knows: Vec<bool> = coming.iter().map(|w| knows_rules(crypto, w)).collect();
    let there = members.iter().filter(|m| !m.is_connector()).map(|m| m.identity.account_id.clone());
    let with_them = coming.iter().zip(&knows).filter(|(_, knows)| **knows).map(|(w, _)| w.account_id.clone());
    let there: HashSet<Vec<u8>> = there.chain(with_them).collect();
    let mut knows = knows.into_iter();
    coming.retain(|w| knows.next() == Some(true) || !there.contains(&w.account_id));
}

/// Whether everyone who's asked in can come into a chat, as far as its rules
/// go: with one of their devices at least.
pub(crate) fn can_come(ctx: &Ctx<'_>, conversation_id: &[u8], asked: &[Invitee]) -> Result<()> {
    let group = group_ops::load_group(ctx.provider, conversation_id)?;
    if !judge::has_rules(group.extensions()) {
        return Ok(());
    }
    let (old, stay): (Vec<_>, Vec<_>) =
        group_ops::members(&group).into_iter().partition(|m| asked.iter().any(|w| w.has_new_keys_since(m)));
    // They take the place of who they were, and that's for admins to do.
    if let (Some(old), Err(_)) = (old.first(), check(ctx, conversation_id, Act::Remove)) {
        let name = &old.identity.username;
        return Err(Error::NotAllowed(format!("{name} has new keys, so only admins can add them again")));
    }
    let mut coming = asked.to_vec();
    leave_out(ctx.provider.crypto_ref(), &stay, &mut coming);
    match coming.iter().find(|w| !knows_rules(ctx.provider.crypto_ref(), w)) {
        Some(outdated) => Err(Error::NotAllowed(needs_newer_app(&outdated.username))),
        None => Ok(()),
    }
}

/// Whether the app of a device that's asked in knows chat rules.
pub(crate) fn knows_rules(crypto: &CryptoProvider, invitee: &Invitee) -> bool {
    invitee.checked(crypto).is_ok_and(|package| Leaf::of(package.leaf_node()).knows_rules)
}

/// A chat's rules, as this device last read them in it; empty ones for a chat
/// without any.
pub(crate) fn of(conn: &Connection, conversation_id: &[u8]) -> Result<Rules> {
    let kept: Option<Vec<u8>> = conn
        .prepare_cached("SELECT rules FROM chat_rules WHERE conversation_id = ?1")?
        .query_row([conversation_id], |r| r.get(0))
        .optional()?;
    Ok(kept.and_then(|bytes| Rules::read(&bytes)).unwrap_or_default())
}

/// The same of every chat that has any.
pub(crate) fn all(conn: &Connection) -> Result<HashMap<Vec<u8>, Rules>> {
    let mut stmt = conn.prepare_cached("SELECT conversation_id, rules FROM chat_rules")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, Vec<u8>>(1)?)))?;
    let mut all = HashMap::new();
    for row in rows {
        let (chat, kept) = row?;
        all.insert(chat, Rules::read(&kept).unwrap_or_default());
    }
    Ok(all)
}

/// Takes over the rules a chat has now. Returns the ones it had.
pub(crate) fn keep(conn: &Connection, conversation_id: &[u8], group: &MlsGroup) -> Result<Rules> {
    let before = of(conn, conversation_id)?;
    match judge::rules_of(group) {
        Some(rules) => conn.execute(
            "INSERT INTO chat_rules (conversation_id, rules) VALUES (?1, ?2) \
             ON CONFLICT (conversation_id) DO UPDATE SET rules = excluded.rules",
            params![conversation_id, rules],
        )?,
        None => conn.execute("DELETE FROM chat_rules WHERE conversation_id = ?1", [conversation_id])?,
    };
    Ok(before)
}

/// What's new about a chat's rules, for notices. `who` made the change, as
/// notices name them.
pub(crate) fn news(
    ctx: &Ctx<'_>,
    before: &ChatRules,
    group: &MlsGroup,
    (who, by): (&str, Option<&MemberIdentity>),
) -> Vec<String> {
    let after = judge::rules_of(group).and_then(Rules::read).unwrap_or_default().known;
    if after == *before {
        return Vec::new();
    }
    let names: HashMap<Vec<u8>, String> =
        group_ops::people(group).into_iter().map(|m| (m.identity.account_id, m.identity.username)).collect();
    let themselves = |account_id: &[u8]| by.is_some_and(|by| by.account_id == account_id);
    let name = |account_id: &[u8]| match names.get(account_id) {
        Some(_) if account_id == ctx.account.account_id => Some("you".to_string()),
        Some(username) => Some(mark(username)),
        None => None,
    };
    let mut news = Vec::new();
    if timer_of(&after) != timer_of(before) {
        news.push(match timer_of(&after) {
            0 => format!("{who} turned off disappearing messages"),
            after_s => format!("{who} set messages to disappear after {}", timer_words(after_s)),
        });
    }
    match pins::new_ones(before, &after) {
        0 => {}
        1 => news.push(format!("{who} pinned a message")),
        n => news.push(format!("{who} pinned {n} messages")),
    }
    if after.description != before.description {
        news.push(match about(&after).as_str() {
            "" => format!("{who} removed the description"),
            _ => format!("{who} changed the description"),
        });
    }
    for new in after.admins.iter().filter(|a| !before.admins.contains(a)) {
        match name(new) {
            _ if themselves(new) => news.push(format!("{who} became an admin")),
            Some(name) => news.push(format!("{who} made {name} an admin")),
            None => {}
        }
    }
    // Someone who left is no admin any more either, which goes without saying.
    for old in before.admins.iter().filter(|a| !after.admins.contains(a)) {
        match name(old) {
            Some(_) if themselves(old) => news.push(format!("{who} stopped being an admin")),
            Some(name) => news.push(format!("{who} removed {name} as an admin")),
            None => {}
        }
    }
    if after.admins.is_empty() && !before.admins.is_empty() {
        news.push("There are no admins any more, so everyone may change this group".into());
        return news;
    }
    let (mut before, mut after) = (before.clone(), after);
    let mut only_admins = |what: Permission| {
        let left_to_them = |rules: &mut ChatRules| *what.of(rules) != Who::Everyone as i32;
        (left_to_them(&mut before), left_to_them(&mut after))
    };
    for (whom, change) in [("only admins", (false, true)), ("everyone", (true, false))] {
        let what: Vec<_> =
            Permission::ALL.into_iter().filter(|w| only_admins(*w) == change).map(|w| w.words()).collect();
        if !what.is_empty() {
            news.push(format!("{who} let {whom} {}", what.join(" and ")));
        }
    }
    if after.quiet != before.quiet {
        news.push(match after.quiet {
            true => format!("{who} made this group quiet: a message notifies only the people it’s for"),
            false => format!("{who} let messages notify everyone again"),
        });
    }
    if after.quiet_calls != before.quiet_calls {
        news.push(match after.quiet_calls {
            true => format!("{who} turned off ringing for calls"),
            false => format!("{who} turned ringing for calls back on"),
        });
    }
    news
}

/// What a group says it's about, whatever a changed app put there.
pub(crate) fn about(rules: &ChatRules) -> String {
    visible(&rules.description).trim().chars().take(MAX_DESCRIPTION).collect()
}

/// Queues telling a chat that this device knows rules, unless it says so
/// there already.
pub(crate) fn speak_up(ctx: &Ctx<'_>, conv: &ConversationRow) -> Result<()> {
    let chat = [conversation_kind::GROUP, conversation_kind::DIRECT].contains(&conv.kind);
    if !ctx.provider.knows_rules() || !chat || store::has_open_op(ctx.conn, &conv.id, REFRESH_OP)? {
        return Ok(());
    }
    let group = group_ops::load_group(ctx.provider, &conv.id)?;
    if !group_ops::is_outdated(ctx.provider, &group) {
        return Ok(());
    }
    let op = store::insert_op(ctx.conn, &conv.id, REFRESH_OP)?;
    store::delay_op(ctx.conn, op, some_time_soon(ctx, &group)?)
}

/// The same, without waiting for the others: we have something to say that
/// needs it.
pub(crate) fn speak_up_now(ctx: &Ctx<'_>, conv: &ConversationRow) -> Result<()> {
    speak_up(ctx, conv)?;
    ctx.conn.execute(
        "UPDATE ops SET not_before = 0 WHERE conversation_id = ?1 AND op = ?2 AND state = ?3",
        params![conv.id, REFRESH_OP, op_state::PENDING],
    )?;
    Ok(())
}

/// A moment of our own, when every device in the chat may be about to change
/// something.
pub(crate) fn some_time_soon(ctx: &Ctx<'_>, group: &MlsGroup) -> Result<i64> {
    let within = SPREAD_MS * group.members().count() as i64;
    Ok(ctx.now + (u64::from_le_bytes(keys::random_bytes()?) % within.max(1) as u64) as i64)
}

/// Someone whose app has to be updated before a chat can have rules.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MustUpdate {
    pub username: String,
    /// It's another device of ours.
    pub is_me: bool,
    /// It's not one of their devices but the Claude they connected.
    pub connector: bool,
}

impl MustUpdate {
    fn words(&self) -> String {
        match (self.connector, self.is_me) {
            (true, true) => "the program your Claude is connected with needs its newest version first".into(),
            (true, false) => {
                format!("the program {}’s Claude is connected with needs its newest version first", self.username)
            }
            (false, true) => OURS_NEED_NEWER_APP.into(),
            (false, false) => format!("{}, on every device", needs_newer_app(&self.username)),
        }
    }
}

/// A chat's rules, and what they mean for us.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RulesView {
    /// Who leads the chat, by username. With nobody, everyone may do
    /// everything.
    pub admins: Vec<String>,
    /// We may change its rules and take people out.
    pub may_lead: bool,
    pub only_admins_add: bool,
    pub may_add: bool,
    pub only_admins_edit: bool,
    pub may_edit: bool,
    /// Only admins write in the chat itself: it's an announcement channel.
    pub only_admins_post: bool,
    pub may_post: bool,
    /// Only admins write in it and we blocked every one of them, so nothing
    /// new shows here.
    pub hears_nobody: bool,
    pub only_admins_mention_everyone: bool,
    pub may_mention_everyone: bool,
    pub only_admins_start_calls: bool,
    pub may_start_calls: bool,
    /// We may delete what others wrote, for everyone.
    pub may_delete: bool,
    /// A message wakes only the people it's for.
    pub quiet: bool,
    /// A call shows in the chat, and rings nobody.
    pub quiet_calls: bool,
    /// What's written disappears this many seconds after it arrived; 0: it
    /// stays (see disappearing.rs).
    pub disappear_after_s: u32,
    /// What the group is about, as it was typed. Empty for nothing.
    pub description: String,
    /// The same in parts, when there's more to draw than that, as with a
    /// message's text: something bold, a list, a link. Otherwise empty.
    pub description_blocks: Vec<TextBlock>,
    /// A chat without rules: these have to update before it can have any.
    pub must_update: Vec<MustUpdate>,
    /// And these have to be taken out first, and can then be added again: it
    /// isn't clear who they are, as when someone lost their phone and is in
    /// it twice, once with their old keys.
    pub must_rejoin: Vec<String>,
    /// We're its only admin, and it's big enough to need another.
    pub needs_another_admin: bool,
}

impl Client {
    /// A chat's rules. Nothing is allowed in one we're no longer in.
    pub fn chat_rules(&self, conversation_id: &str) -> Result<RulesView> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        let me = state.account.as_ref().ok_or(Error::NotRegistered)?.account_id.clone();
        let conv = store::conversation(&state.conn, &id)?.ok_or(Error::ConversationNotFound)?;
        if !conv.active {
            return Ok(RulesView::default());
        }
        let group = group_ops::load_group(&Provider::new(&self.crypto, &state.conn), &id)?;
        let chat = Chat::of(&group).map_err(|why| Error::Mls(why.into()))?;
        let mut view = view(chat.rules.as_ref().unwrap_or(&Rules::default()), &me);
        let people = group_ops::people(&group);
        view.admins = chat
            .rules
            .iter()
            .flat_map(|rules| &rules.known.admins)
            .filter_map(|a| people.iter().find(|p| p.identity.account_id == *a))
            .map(|p| p.identity.username.clone())
            .collect();
        view.admins.sort();
        view.hears_nobody = view.only_admins_post && !view.may_post;
        for admin in &view.admins {
            view.hears_nobody &= store::is_blocked(&state.conn, admin)?;
        }
        view.needs_another_admin = view.may_lead && view.admins.len() == 1 && people.len() > ENOUGH_FOR_ONE_ADMIN;
        if chat.rules.is_none() {
            (view.must_update, view.must_rejoin) = in_the_way(&chat, group.own_leaf_index().u32());
        }
        Ok(view)
    }

    /// Makes someone in a group an admin, or takes that away again. In a
    /// group without admins, whoever makes the first one becomes one too.
    pub fn set_admin(&self, conversation_id: &str, username: &str, on: bool) -> Result<()> {
        let username = normalize_username(username).map_err(|e| Error::InvalidInput(e.to_string()))?;
        self.change_rules(conversation_id, |_, group| {
            let member = group_ops::people(group)
                .into_iter()
                .find(|m| m.identity.username == username)
                .ok_or_else(|| Error::InvalidInput(format!("{username} is not in this group")))?;
            Ok(RuleChange::Admin { account_id: member.identity.account_id, on })
        })
    }

    /// Leaves something in a group to its admins, or to everyone. In a group
    /// without admins, whoever leaves the first thing to them becomes one.
    pub fn set_permission(&self, conversation_id: &str, what: Permission, only_admins: bool) -> Result<()> {
        self.change_rules(conversation_id, |_, _| Ok(RuleChange::Allow { what, only_admins }))
    }

    /// Makes a group quiet, so that a message wakes only the people it's for:
    /// those it mentions or answers, and those who follow its thread. The
    /// others get it when they next look.
    pub fn set_quiet(&self, conversation_id: &str, on: bool) -> Result<()> {
        self.change_rules(conversation_id, |_, _| Ok(RuleChange::Quiet { on }))
    }

    /// Has a group's calls show in it without ringing anyone.
    pub fn set_quiet_calls(&self, conversation_id: &str, on: bool) -> Result<()> {
        self.change_rules(conversation_id, |_, _| Ok(RuleChange::QuietCalls { on }))
    }

    /// Says what a group is about, for everyone in it and those who come
    /// later. Empty takes that away again.
    pub fn set_description(&self, conversation_id: &str, description: &str) -> Result<()> {
        let text = visible(description).trim().to_string();
        if text.chars().count() > MAX_DESCRIPTION {
            return Err(Error::InvalidInput(format!("a description can have {MAX_DESCRIPTION} characters at most")));
        }
        self.change_rules(conversation_id, |_, _| Ok(RuleChange::Describe { text }))
    }

    /// The groups we're the only admin of, with others in them. Before we
    /// leave one, or our account goes, someone else should become one.
    pub fn only_admin_in(&self) -> Result<Vec<String>> {
        let state = self.lock()?;
        let me = &state.account.as_ref().ok_or(Error::NotRegistered)?.account_id;
        let mut ids = Vec::new();
        for conv in store::conversations(&state.conn)?.into_iter().filter(|c| c.active && c.member_count > 1) {
            if of(&state.conn, &conv.id)?.known.admins == [me.clone()] {
                ids.push(hex::encode(&conv.id));
            }
        }
        Ok(ids)
    }

    /// Queues a change to a chat's rules.
    pub(crate) fn change_rules(
        &self,
        conversation_id: &str,
        change: impl FnOnce(&Ctx<'_>, &MlsGroup) -> Result<RuleChange>,
    ) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        self.with_tx(|ctx| {
            let conv = store::conversation(ctx.conn, &id)?.ok_or(Error::ConversationNotFound)?;
            if !conv.active {
                return Err(Error::NotAMember);
            }
            let group = group_ops::load_group(ctx.provider, &id)?;
            let change = change(ctx, &group)?;
            // Nobody leads a 1:1 chat, so there's nothing in it to leave to
            // anyone.
            let fits = match conv.kind {
                conversation_kind::GROUP => true,
                conversation_kind::DIRECT => {
                    matches!(change, RuleChange::Timer { .. } | RuleChange::Pin { .. } | RuleChange::Unpin { .. })
                }
                _ => false,
            };
            if !fits {
                return Err(Error::InvalidInput("that’s only for groups".into()));
            }
            check(ctx, &id, change.act())?;
            let chat = Chat::of(&group).map_err(|why| Error::Mls(why.into()))?;
            if chat.rules.is_none() {
                let (must_update, must_rejoin) = in_the_way(&chat, group.own_leaf_index().u32());
                if let Some(first) = must_update.first() {
                    return Err(Error::NotAllowed(first.words()));
                }
                if let Some(first) = must_rejoin.first() {
                    return Err(Error::NotAllowed(format!("{first} has to be taken out first, and added again")));
                }
            }
            store::insert_op(ctx.conn, &id, &serde_json::to_string(&Op::Rules { change })?)
        })?;
        self.settle();
        Ok(())
    }

    /// Tells every chat that this device knows rules, once it does.
    pub(crate) fn speak_up_everywhere(&self) -> Result<()> {
        let state = self.lock()?;
        let said = store::meta_get_bool(&state.conn, meta_key::SAID_IT_KNOWS_RULES, false)?;
        drop(state);
        if said || !self.knows_rules() {
            return Ok(());
        }
        self.with_tx(|ctx| {
            for conv in store::conversations(ctx.conn)?.into_iter().filter(|c| c.active) {
                speak_up(ctx, &conv)?;
            }
            // An app that was just updated may have been left out of chats
            // with rules until now.
            if !store::meta_get_bool(ctx.conn, meta_key::KP_SAY_RULES, false)? {
                back::may_have_missed_chats(ctx)?;
            }
            store::meta_set_bool(ctx.conn, meta_key::SAID_IT_KNOWS_RULES, true)
        })
    }
}

pub(crate) const OURS_NEED_NEWER_APP: &str = "your other devices need the newest version of the app first";

/// What someone has to do before they can come into a chat with rules.
pub(crate) fn needs_newer_app(name: &str) -> String {
    format!("{name} needs the newest version of the app first")
}

fn view(rules: &Rules, me: &[u8]) -> RulesView {
    let only_admins = |who: i32| who != Who::Everyone as i32;
    let description = about(&rules.known);
    RulesView {
        may_lead: rules.led_by(me),
        only_admins_add: only_admins(rules.known.add),
        may_add: rules.allow(rules.known.add, me),
        only_admins_edit: only_admins(rules.known.edit),
        may_edit: rules.allow(rules.known.edit, me),
        only_admins_post: only_admins(rules.known.post),
        may_post: rules.may_post(me),
        only_admins_mention_everyone: only_admins(rules.known.mention_everyone),
        may_mention_everyone: rules.may_mention_everyone(me),
        only_admins_start_calls: only_admins(rules.known.start_calls),
        may_start_calls: rules.may_start_call(me),
        may_delete: rules.may_delete(me),
        quiet: rules.known.quiet,
        quiet_calls: rules.known.quiet_calls,
        disappear_after_s: timer_of(&rules.known),
        description_blocks: formatting::blocks(
            &description,
            &mentions::special(&description, &[], &links::find(&description), me, false),
        ),
        description,
        ..RulesView::default()
    }
}

/// Who keeps a chat from having its first rules: those who have to update,
/// and those who have to be taken out first. This device, at `own`, never is:
/// it tells the chat that it knows rules before it sets any. What every chat
/// with rules keeps to is in judge.rs (`sound`).
fn in_the_way(chat: &Chat, own: u32) -> (Vec<MustUpdate>, Vec<String>) {
    let leaves: Vec<&Leaf> = chat.leaves.values().collect();
    let me = chat.leaves.get(&own).map(Leaf::account_id);
    let (mut update, mut rejoin) = (BTreeSet::new(), BTreeSet::new());
    let mut people: HashMap<&[u8], &Leaf> = HashMap::new();
    let mut names: HashMap<&str, &[u8]> = HashMap::new();
    for (place, leaf) in &chat.leaves {
        let username = &leaf.identity.username;
        let first = people.entry(leaf.account_id()).or_insert(leaf);
        let twice = !leaf.same_person(first) || first.identity.username != *username;
        let namesakes = *names.entry(username).or_insert(leaf.account_id()) != leaf.account_id();
        // A connector whose person has gone leaves with the first rules, but
        // has to know them until then.
        let left_behind = leaf.is_connector() && !judge::has_device(&leaves, leaf) && !leaf.knows_rules;
        if !leaf.is_valid() || twice || namesakes || left_behind {
            rejoin.insert(username.clone());
        } else if !leaf.knows_rules && *place != own {
            let is_me = me == Some(leaf.account_id());
            update.insert(MustUpdate { username: username.clone(), is_me, connector: leaf.is_connector() });
        }
    }
    (update.into_iter().filter(|u| !rejoin.contains(&u.username)).collect(), rejoin.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use messenger_protocol::{
        api::MessageKind,
        v1::{content::Body, group_meta::Kind, GroupMeta, Text},
        CHAT_RULES_EXTENSION_TYPE, GROUP_META_EXTENSION_TYPE,
    };
    use openmls::prelude::{
        BasicCredential, CommitBuilder, CredentialType, CredentialWithKey, Extension, ExtensionType, Extensions,
        GroupContext, Initial, KeyPackage, LeafNodeIndex, LeafNodeParameters, RequiredCapabilitiesExtension,
        UnknownExtension,
    };
    use openmls_traits::OpenMlsProvider;
    use prost::Message;
    use tls_codec::Serialize as _;

    use super::*;
    use crate::{
        client::Account,
        engine::tests::Device,
        error::mls,
        mls::{required_capabilities, Change},
    };

    const ALICE: usize = 0;
    const LAPTOP: usize = 1;
    const BOB: usize = 2;
    const CAROL: usize = 3;
    const CLAUDE: usize = 4;

    /// A group, and the devices of those in it.
    struct Group {
        chat: Vec<u8>,
        /// Those who've come in, in this order.
        devices: Vec<Device>,
        seq: Cell<u64>,
    }

    impl Group {
        /// Alice's, with her laptop, Bob, Carol, and Carol's Claude in it.
        /// She leads it, if there's a rule for that.
        fn new(rules: &[RuleChange]) -> Self {
            let alice = Device::first(1, "alice").knowing_rules();
            let laptop = alice.linked_by(&alice.signer).knowing_rules();
            let [bob, carol] = [(2, "bob"), (3, "carol")].map(|(id, name)| Device::first(id, name).knowing_rules());
            let claude = carol.connector_by(&carol.signer).knowing_rules();
            let chat = alice.make(Kind::Group);
            crate::connector::connect_for_test(&claude.conn, &chat).unwrap();
            let mut group = Self { chat, devices: vec![alice], seq: Cell::new(0) };
            group.let_in(ALICE, vec![laptop, bob, carol]).unwrap();
            group.let_in(CAROL, vec![claude]).unwrap();
            for rule in rules {
                group.set(ALICE, rule).unwrap();
            }
            group
        }

        fn next(&self) -> u64 {
            self.seq.set(self.seq.get() + 1);
            self.seq.get()
        }

        /// Someone changes something with their app, and everyone reads it.
        /// Nothing is posted if it's as they want it already.
        fn change(&self, by: usize, change: Change<'_>) -> Result<Vec<u8>> {
            let seq = self.next();
            let Some((commit, welcome)) = self.devices[by].change(&self.chat, seq, change)? else {
                return Ok(Vec::new());
            };
            self.all_read(seq, MessageKind::Commit, &commit);
            Ok(welcome)
        }

        fn all_read(&self, seq: u64, kind: MessageKind, message: &[u8]) {
            for device in &self.devices {
                device.read(&self.chat, seq, kind, message.to_vec());
            }
        }

        fn let_in(&mut self, by: usize, new: Vec<Device>) -> Result<()> {
            let adds = new.iter().map(Device::key_package).collect();
            let welcome = self.change(by, Change { adds, ..Change::default() })?;
            for device in new {
                device.join(&welcome).unwrap();
                self.devices.push(device);
            }
            Ok(())
        }

        fn set(&self, by: usize, rule: &RuleChange) -> Result<()> {
            let me = self.devices[by].account.account_id.clone();
            let make = |rules: &mut ChatRules| rule.make(rules, &me);
            self.change(by, Change { rules: Some(&make), ..Change::default() }).map(|_| ())
        }

        fn rename(&self, by: usize, title: &str) -> Result<()> {
            let meta = GroupMeta { title: title.into(), ..self.load(by, group_ops::group_meta) };
            self.change(by, Change { details: Some(meta), ..Change::default() }).map(|_| ())
        }

        fn take_out(&self, by: usize, who: &[usize]) -> Result<()> {
            let removes = who.iter().map(|who| self.place(*who)).collect();
            self.change(by, Change { removes, ..Change::default() }).map(|_| ())
        }

        /// What a device's own copy of the group says.
        fn load<T>(&self, device: usize, read: impl FnOnce(&MlsGroup) -> T) -> T {
            self.devices[device].with(|ctx| Ok(read(&group_ops::load_group(ctx.provider, &self.chat)?))).unwrap()
        }

        fn place(&self, device: usize) -> LeafNodeIndex {
            self.load(device, |group| group.own_leaf_index())
        }

        fn rules(&self, device: usize) -> ChatRules {
            of(&self.devices[device].conn, &self.chat).unwrap().known
        }

        /// What a changed app could post: a commit made by `by`, whatever its
        /// chat's rules say.
        fn forge(
            &self,
            by: usize,
            make: impl FnOnce(CommitBuilder<'_, Initial>) -> CommitBuilder<'_, Initial>,
        ) -> Vec<u8> {
            self.devices[by]
                .with(|ctx| {
                    let mut group = group_ops::load_group(ctx.provider, &self.chat)?;
                    let made = make(group.commit_builder())
                        .load_psks(ctx.provider.storage())
                        .map_err(mls)?
                        .build(ctx.provider.rand(), ctx.provider.crypto(), ctx.signer, |_| true)
                        .map_err(mls)?
                        .stage_commit(ctx.provider)
                        .map_err(mls)?
                        .into_commit();
                    // Nobody goes along, so it's as if it never was.
                    group.clear_pending_commit(ctx.provider.storage())?;
                    made.tls_serialize_detached().map_err(mls)
                })
                .unwrap()
        }

        /// Everyone but `out` is in the same place, with the same keys.
        fn all_agree(&self, out: &[usize]) {
            let place = |device: usize| {
                let keys = self.load(device, |group| group.epoch_authenticator().as_slice().to_vec());
                (keys, self.rules(device), self.load(device, group_ops::member_names))
            };
            for device in (0..self.devices.len()).filter(|d| !out.contains(d)) {
                assert_eq!(place(device), place(ALICE), "{device}");
            }
        }

        fn notices(&self, device: usize) -> Vec<String> {
            let conn = &self.devices[device].conn;
            let mut stmt = conn.prepare("SELECT text FROM messages WHERE system = 1 ORDER BY local_id").unwrap();
            let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
            rows.map(|text| text.unwrap().replace('\u{2063}', "")).collect()
        }
    }

    fn only_admins(what: Permission) -> RuleChange {
        RuleChange::Allow { what, only_admins: true }
    }

    fn admin(device: &Device, on: bool) -> RuleChange {
        RuleChange::Admin { account_id: device.account.account_id.clone(), on }
    }

    fn refused<T: std::fmt::Debug>(result: Result<T>, why: &str) {
        match result.unwrap_err() {
            Error::NotAllowed(text) => assert_eq!(text, why),
            other => panic!("{other:?}"),
        }
    }

    /// A group's extensions with other details, rules, or needs.
    fn extensions(
        details: &[u8],
        rules: Option<&[u8]>,
        needs: RequiredCapabilitiesExtension,
    ) -> Extensions<GroupContext> {
        let unknown = |kind, bytes: &[u8]| Extension::Unknown(kind, UnknownExtension(bytes.to_vec()));
        let mut all = vec![unknown(GROUP_META_EXTENSION_TYPE, details), Extension::RequiredCapabilities(needs)];
        all.extend(rules.map(|rules| unknown(CHAT_RULES_EXTENSION_TYPE, rules)));
        Extensions::from_vec(all).unwrap()
    }

    /// A device that can't follow the chat any more is let back in by anyone,
    /// also where only admins add people. But only at the place it had, and
    /// if it asked for that: its old self is taken out for it.
    #[test]
    fn a_device_takes_back_only_the_place_it_asked_for() {
        let group = Group::new(&[only_admins(Permission::Add)]);
        let had = |device: usize| {
            let place = group.place(device);
            group.load(BOB, |group| Leaf::of(group.public_group().leaf(place).unwrap()).place)
        };
        let bob = group.place(BOB);
        let swap = |package: KeyPackage| Change { removes: vec![bob], adds: vec![package], ..Change::default() };
        let asked = keys::place_in(&group.chat, &had(BOB));
        let for_nothing =
            [vec![], vec![keys::place_in(&group.chat, &had(LAPTOP))], vec![keys::place_in(b"another chat", &had(BOB))]];
        for (round, places) in for_nothing.iter().enumerate() {
            let package = group.devices[BOB].key_package_for(places);
            refused(group.change(CAROL, swap(package.clone())), judge::REMOVE);
            // Nor does it help to change the app.
            let commit = group.forge(CAROL, |b| b.propose_removals([bob]).propose_adds([package]));
            let seq = group.next();
            let epoch = |device: usize| group.load(device, |group| group.epoch());
            for device in [ALICE, LAPTOP, BOB, CLAUDE] {
                let before = epoch(device);
                group.devices[device].read(&group.chat, seq, MessageKind::Commit, commit.clone());
                assert_eq!(epoch(device), before, "{round}, as {device} reads it");
            }
        }
        // Someone else doesn't get in with it.
        let dave = Device::first(4, "dave").knowing_rules().key_package_for(&[asked]);
        refused(group.change(CAROL, swap(dave)), judge::REMOVE);
        group.rename(ALICE, "Still here").unwrap();
        group.all_agree(&[]);

        let package = group.devices[BOB].key_package_for(&[[0; 32], asked]);
        let welcome = group.change(CAROL, swap(package.clone())).unwrap();
        group.all_agree(&[BOB]);
        group.devices[BOB].join(&welcome).unwrap();
        group.all_agree(&[]);
        // It said so for that one place, which is gone.
        refused(group.change(CAROL, swap(package)), judge::REMOVE);
    }

    /// Someone with a changed app can post anything. Everyone else skips what
    /// the rules don't allow, whoever they are, and the chat goes on.
    #[test]
    fn everyone_skips_a_change_against_the_rules() {
        let group = Group::new(&[only_admins(Permission::Add), only_admins(Permission::Edit)]);
        group.all_agree(&[]);
        let dave = Device::first(4, "dave").knowing_rules();
        let carol = group.place(CAROL);
        let (details, rules) = group.load(BOB, |group| {
            let written = |kind| group.extensions().unknown(kind).unwrap().0.clone();
            (written(GROUP_META_EXTENSION_TYPE), written(CHAT_RULES_EXTENSION_TYPE))
        });
        let bob = group.devices[BOB].account.account_id.clone();
        let takes_over = ChatRules { admins: vec![bob], ..group.rules(BOB) }.encode_to_vec();
        let renamed =
            GroupMeta { kind: Kind::Group as i32, title: "Bob’s".into(), ..Default::default() }.encode_to_vec();
        let needs_more = RequiredCapabilitiesExtension::new(
            &[GROUP_META_EXTENSION_TYPE, CHAT_RULES_EXTENSION_TYPE]
                .map(ExtensionType::Unknown)
                .into_iter()
                .chain([ExtensionType::LastResort])
                .collect::<Vec<_>>(),
            &[],
            &[CredentialType::Basic],
        );
        let as_alice = CredentialWithKey {
            credential: BasicCredential::new(
                MemberIdentity { account_id: vec![1; 16], username: "alice".into(), ..Default::default() }
                    .encode_to_vec(),
            )
            .into(),
            signature_key: group.devices[BOB].signer.public().into(),
        };
        let context = |details: &[u8], rules: Option<&[u8]>, needs| extensions(details, rules, needs);
        type Make<'a> = Box<dyn FnOnce(CommitBuilder<'_, Initial>) -> CommitBuilder<'_, Initial> + 'a>;
        let set = |to: Extensions<GroupContext>| -> Make<'_> {
            Box::new(move |b| b.propose_group_context_extensions(to).unwrap())
        };
        let forged: Vec<(&str, usize, Make<'_>)> = vec![
            ("adds someone", BOB, Box::new(|b| b.propose_adds([dave.key_package()]))),
            ("takes someone out", BOB, Box::new(move |b| b.propose_removals([carol]))),
            ("renames the group", BOB, set(context(&renamed, Some(&rules), required_capabilities(true)))),
            ("takes over", BOB, set(context(&details, Some(&takes_over), required_capabilities(true)))),
            ("drops the rules", BOB, set(context(&details, None, required_capabilities(false)))),
            ("asks more of apps", BOB, set(context(&details, Some(&rules), needs_more))),
            (
                "calls himself Alice",
                BOB,
                Box::new(|b| {
                    b.leaf_node_parameters(LeafNodeParameters::builder().with_credential_with_key(as_alice).build())
                        .force_self_update(true)
                }),
            ),
            ("a Claude adds someone", CLAUDE, Box::new(|b| b.propose_adds([dave.key_package()]))),
            ("a Claude takes someone out", CLAUDE, Box::new(move |b| b.propose_removals([carol]))),
        ];
        for (round, (what, by, make)) in forged.into_iter().enumerate() {
            let before: Vec<_> = (0..5).map(|d| group.load(d, |g| (g.epoch(), group_ops::member_names(g)))).collect();
            let commit = group.forge(by, make);
            let seq = group.next();
            for device in (0..5).filter(|d| *d != by) {
                group.devices[device].read(&group.chat, seq, MessageKind::Commit, commit.clone());
                let after = group.load(device, |g| (g.epoch(), group_ops::member_names(g)));
                assert_eq!(after, before[device], "{what}, as {device} reads it");
                // What's posted next has to say it comes after this one.
                let last = format!("SELECT prev_commit_seq FROM conversations WHERE prev_commit_seq = {seq}");
                assert_eq!(group.devices[device].number(&last), seq as i64, "{what}");
            }
            group.rename(ALICE, &format!("Round {round}")).unwrap();
            group.all_agree(&[]);
        }
        // They still hear each other.
        let seq = group.next();
        let hello =
            group.devices[BOB].say(&group.chat, 9, Body::Text(Text { text: "hello".into(), ..Default::default() }));
        for device in [ALICE, LAPTOP, CAROL, CLAUDE] {
            group.devices[device].read(&group.chat, seq, MessageKind::Application, hello.clone());
            assert_eq!(group.devices[device].number("SELECT COUNT(*) FROM messages WHERE text = 'hello'"), 1);
        }
    }

    /// What one app wouldn't let through, it doesn't post either.
    #[test]
    fn an_app_makes_no_change_against_the_rules() {
        let mut group = Group::new(&[only_admins(Permission::Add), only_admins(Permission::Edit)]);
        let dave = || vec![Device::first(4, "dave").knowing_rules()];
        refused(group.let_in(BOB, dave()), judge::ADD);
        refused(group.take_out(BOB, &[CAROL]), judge::REMOVE);
        refused(group.rename(BOB, "Bob’s"), judge::EDIT);
        refused(group.set(BOB, &admin(&group.devices[BOB], true)), judge::RULES);
        // Nothing is left behind of what was refused.
        for table in ["outbox", "openmls_proposals"] {
            assert_eq!(group.devices[BOB].number(&format!("SELECT COUNT(*) FROM {table}")), 0, "{table}");
        }
        group.all_agree(&[]);

        group.set(ALICE, &RuleChange::Allow { what: Permission::Add, only_admins: false }).unwrap();
        group.let_in(BOB, dave()).unwrap();
        group.all_agree(&[]);
        assert_eq!(group.rules(5), group.rules(ALICE), "someone new has the rules from the start");
        // Someone whose app is from before rules can't come in.
        let erin = Device::first(5, "erin");
        refused(group.let_in(BOB, vec![erin]), "\u{2063}erin\u{2063} needs the newest version of the app first");
        assert_eq!(group.devices[BOB].number("SELECT COUNT(*) FROM messages WHERE text LIKE '%erin%'"), 0);
    }

    #[test]
    fn admins_come_and_go() {
        let group = Group::new(&[only_admins(Permission::Add)]);
        let (alice, bob, carol) = (vec![1; 16], vec![2; 16], vec![3; 16]);
        assert_eq!(group.rules(CLAUDE).admins, std::slice::from_ref(&alice));
        // Both at once think of making Bob one. The second finds it done.
        let epoch = |device| group.load(device, |g| g.epoch().as_u64());
        let before = epoch(CAROL);
        for by in [ALICE, LAPTOP] {
            group.set(by, &admin(&group.devices[BOB], true)).unwrap();
        }
        assert_eq!(epoch(CAROL), before + 1);
        assert_eq!(group.rules(CAROL).admins, [alice.clone(), bob.clone()]);

        // Bob takes Alice out: she's no admin any more, and can't come back by
        // a link. Her devices go together.
        group.take_out(BOB, &[ALICE, LAPTOP]).unwrap();
        for device in [BOB, CAROL, CLAUDE] {
            let rules = group.rules(device);
            assert_eq!((rules.admins, rules.removed), (vec![bob.clone()], vec![alice.clone()]), "{device}");
        }
        assert!(group.notices(CAROL).ends_with(&["bob removed alice".into()]), "{:?}", group.notices(CAROL));

        // Carol goes, and her Claude with her, though nobody asked for it.
        group.take_out(BOB, &[CAROL]).unwrap();
        assert_eq!(group.load(BOB, |g| g.members().count()), 1);
        assert_eq!(group.rules(BOB).removed, [alice, carol]);

        // The last one steps down, and nothing stays with admins.
        group.set(BOB, &admin(&group.devices[BOB], false)).unwrap();
        let rules = group.rules(BOB);
        assert_eq!((rules.admins.len(), rules.add), (0, Who::Everyone as i32));
        let last = group.notices(BOB);
        let end = ["You stopped being an admin", "There are no admins any more, so everyone may change this group"];
        assert!(last.ends_with(&end.map(String::from)), "{last:?}");
    }

    #[test]
    fn everyone_reads_who_changed_what() {
        let group = Group::new(&[]);
        let said = |device: usize| {
            let (all, before) = (group.notices(device), Cell::new(0));
            before.set(all.len());
            move |group: &Group| group.notices(device).split_off(before.get())
        };
        let (at_bob, at_carol) = (said(BOB), said(CAROL));
        group.set(BOB, &only_admins(Permission::Edit)).unwrap();
        group.set(BOB, &admin(&group.devices[CAROL], true)).unwrap();
        group.set(CAROL, &admin(&group.devices[BOB], false)).unwrap();
        group.set(CAROL, &RuleChange::Allow { what: Permission::Edit, only_admins: false }).unwrap();
        assert_eq!(
            at_bob(&group),
            [
                "You became an admin",
                "You let only admins change the group’s name, picture, pins and description",
                "You made carol an admin",
                "carol removed you as an admin",
                "carol let everyone change the group’s name, picture, pins and description",
            ]
        );
        assert_eq!(
            at_carol(&group),
            [
                "bob became an admin",
                "bob let only admins change the group’s name, picture, pins and description",
                "bob made you an admin",
                "You removed bob as an admin",
                "You let everyone change the group’s name, picture, pins and description",
            ]
        );
    }

    #[test]
    fn a_description_is_what_shows_and_no_more_than_fits() {
        let odd = format!("\n Tides\u{202e} and{}", " boats".repeat(MAX_DESCRIPTION));
        let about = about(&ChatRules { description: odd, ..ChatRules::default() });
        assert!(about.starts_with("Tides and boats boats"), "{about}");
        assert_eq!(about.chars().count(), MAX_DESCRIPTION);
    }

    /// The last admin asks to leave, and someone else sees them out.
    #[test]
    fn a_group_goes_on_without_admins() {
        let group = Group::new(&[only_admins(Permission::Add), only_admins(Permission::Edit)]);
        let ask = |by: usize, goes: usize| {
            let goes = group.place(goes);
            let request = group.devices[by].with(|ctx| {
                let mut group = group_ops::load_group(ctx.provider, &group.chat)?;
                let (request, _) = if goes == group.own_leaf_index() {
                    (group.leave_group(ctx.provider, ctx.signer).map_err(mls)?, ())
                } else {
                    (group.propose_remove_member(ctx.provider, ctx.signer, goes).map_err(mls)?.0, ())
                };
                request.tls_serialize_detached().map_err(mls)
            });
            let seq = group.next();
            for device in (0..5).filter(|d| *d != by) {
                group.devices[device].read(&group.chat, seq, MessageKind::Proposal, request.as_ref().unwrap().clone());
            }
        };
        let waiting = |device| group.load(device, |g| g.pending_proposals().count());
        // Not for someone else, and a Claude not for its person.
        ask(BOB, CAROL);
        ask(CLAUDE, CAROL);
        assert_eq!([ALICE, LAPTOP, CAROL].map(waiting), [0, 0, 0]);
        // Bob and the Claude have their own requests waiting, which the next
        // change does away with.
        group.rename(ALICE, "Goa").unwrap();
        group.all_agree(&[]);

        ask(ALICE, LAPTOP);
        ask(ALICE, ALICE);
        assert_eq!([LAPTOP, BOB, CAROL, CLAUDE].map(waiting), [2, 2, 2, 2]);
        // Anyone in it may see her out, and that's all a Claude does.
        let seq = group.next();
        let (commit, _) = group.devices[CLAUDE].change(&group.chat, seq, Change::default()).unwrap().unwrap();
        for device in [BOB, CAROL, CLAUDE] {
            group.devices[device].read(&group.chat, seq, MessageKind::Commit, commit.clone());
            let rules = group.rules(device);
            assert_eq!((rules.admins.len(), rules.add, rules.edit), (0, 0, 0));
            let names = group.load(device, group_ops::member_names);
            assert_eq!(names, ["bob", "carol"]);
        }
        let end = ["alice left", "There are no admins any more, so everyone may change this group"];
        assert!(group.notices(BOB).ends_with(&end.map(String::from)), "{:?}", group.notices(BOB));
    }

    /// A newer app may keep more in a group than this one knows. A change made
    /// here leaves that as it is.
    #[test]
    fn what_this_app_doesnt_know_stays() {
        let group = Group::new(&[only_admins(Permission::Add)]);
        let written = |device, kind| group.load(device, |g| g.extensions().unknown(kind).unwrap().0.clone());
        let more = |bytes: Vec<u8>| [bytes, vec![0xAA, 0x06, 3, 1, 2, 3]].concat();
        let details = more(written(ALICE, GROUP_META_EXTENSION_TYPE));
        let rules = more(written(ALICE, CHAT_RULES_EXTENSION_TYPE));
        let newer = extensions(&details, Some(&rules), required_capabilities(true));
        let commit = group.forge(ALICE, |b| b.propose_group_context_extensions(newer).unwrap());
        let seq = group.next();
        for device in [LAPTOP, BOB, CAROL, CLAUDE] {
            group.devices[device].read(&group.chat, seq, MessageKind::Commit, commit.clone());
        }
        // Alice's phone made it outside of its app, so it's out from here on.
        let has_more = |bytes: Vec<u8>| bytes.windows(6).any(|six| six == [0xAA, 0x06, 3, 1, 2, 3]);
        let rest = Group { chat: group.chat, seq: group.seq, devices: group.devices.into_iter().skip(1).collect() };
        rest.rename(0, "Goa").unwrap();
        rest.set(0, &only_admins(Permission::Edit)).unwrap();
        for device in 0..rest.devices.len() {
            for kind in [GROUP_META_EXTENSION_TYPE, CHAT_RULES_EXTENSION_TYPE] {
                assert!(has_more(rest.load(device, |g| g.extensions().unknown(kind).unwrap().0.clone())));
            }
            assert_eq!(rest.load(device, group_ops::group_meta).title, "Goa");
            assert_eq!(rest.rules(device).edit, Who::Admins as i32);
        }
    }

    /// A group can have rules once every device in it says that it knows
    /// them. Until then it says who doesn't.
    #[test]
    fn the_first_rules_wait_for_everyone() {
        let (alice, bob) = (Device::first(1, "alice").knowing_rules(), Device::first(2, "bob"));
        let chat = alice.make(Kind::Group);
        let mut group = Group { chat, devices: vec![alice], seq: Cell::new(0) };
        group.let_in(ALICE, vec![bob]).unwrap();
        let too_old = |name: &str| format!("\u{2063}{name}\u{2063} needs the newest version of the app first");
        refused(group.set(ALICE, &only_admins(Permission::Add)), &too_old("bob"));

        // Bob's app is updated, and tells the group.
        group.devices[1].knows_rules = true;
        let outdated = |group: &Group| {
            group.devices[1]
                .with(|ctx| {
                    Ok(group_ops::is_outdated(ctx.provider, &group_ops::load_group(ctx.provider, &group.chat)?))
                })
                .unwrap()
        };
        assert!(outdated(&group));
        // What everyone else will judge it by is what this device does.
        group.devices[1]
            .with(|ctx| {
                let mut own = group_ops::load_group(ctx.provider, &group.chat)?;
                group_ops::commit(ctx.provider, ctx.signer, &mut own, Change { renew: true, ..Change::default() })?;
                assert!(own.pending_commit().unwrap().update_path_leaf_node().is_some());
                own.clear_pending_commit(ctx.provider.storage()).map_err(Into::into)
            })
            .unwrap();
        group.change(1, Change { renew: true, ..Change::default() }).unwrap();
        assert!(!outdated(&group));
        group.set(ALICE, &only_admins(Permission::Add)).unwrap();
        group.all_agree(&[]);
        assert_eq!(group.rules(1).admins, [vec![1; 16]]);
    }

    /// An old device of someone's doesn't keep them out of a group with
    /// rules, or their other devices.
    #[test]
    fn a_device_with_an_older_app_stays_out() {
        let (alice, bob) = (Device::first(1, "alice").knowing_rules(), Device::first(2, "bob").knowing_rules());
        let (old, carol) = (bob.linked_by(&bob.signer), Device::first(3, "carol"));
        let chat = alice.make(Kind::Group);
        let asked = |device: &Device| {
            let Account { account_id, username, device: cert, .. } = &device.account;
            Invitee {
                username: username.clone(),
                account_id: account_id.clone(),
                identity_key: cert.as_ref().map_or(device.signer.public(), |d| &d.account_key).to_vec(),
                intro_inbox: Vec::new(),
                key_package: device.any_key_package().tls_serialize_detached().unwrap(),
                device_key: device.signer.public().to_vec(),
            }
        };
        let coming = |devices: &[&Device]| {
            let mut coming: Vec<_> = devices.iter().map(|d| asked(d)).collect();
            alice
                .with(|ctx| {
                    let members = group_ops::members(&group_ops::load_group(ctx.provider, &chat)?);
                    leave_out(&alice.crypto, &members, &mut coming);
                    Ok(coming.into_iter().map(|w| w.device_key).collect::<Vec<_>>())
                })
                .unwrap()
        };
        let keys = |devices: &[&Device]| devices.iter().map(|d| d.signer.public().to_vec()).collect::<Vec<_>>();
        assert_eq!(coming(&[&old, &bob, &carol]), keys(&[&bob, &carol]));
        // Someone who's in it already, as with a device linked just now.
        assert_eq!(coming(&[&alice.linked_by(&alice.signer), &old]), keys(&[&old]));

        let can_come = |devices: &[&Device]| {
            let asked: Vec<_> = devices.iter().map(|d| asked(d)).collect();
            alice.with(|ctx| can_come(ctx, &chat, &asked))
        };
        can_come(&[&old, &carol]).unwrap();
        let rule = |rules: &mut ChatRules| rules.quiet = true;
        alice.change(&chat, 1, Change { rules: Some(&rule), ..Change::default() }).unwrap();
        alice
            .with(|ctx| group_ops::load_group(ctx.provider, &chat)?.merge_pending_commit(ctx.provider).map_err(mls))
            .unwrap();
        can_come(&[&old, &bob]).unwrap();
        refused(can_come(&[&bob, &carol]), "carol needs the newest version of the app first");
        refused(can_come(&[&old]), "bob needs the newest version of the app first");
    }

    /// Whoever lets us in could make up a group that breaks its own rules.
    #[test]
    fn nobody_joins_a_group_against_its_own_rules() {
        let (alice, bob) = (Device::first(1, "alice").knowing_rules(), Device::first(2, "bob").knowing_rules());
        let chat = alice.make(Kind::Group);
        let details = GroupMeta { kind: Kind::Group as i32, ..Default::default() }.encode_to_vec();
        let invite = |rules: ChatRules, package: KeyPackage| {
            alice
                .with(|ctx| {
                    let mut group = group_ops::load_group(ctx.provider, &chat)?;
                    let with_rules = extensions(&details, Some(&rules.encode_to_vec()), required_capabilities(true));
                    let made = group
                        .commit_builder()
                        .propose_adds([package])
                        .propose_group_context_extensions(with_rules)
                        .map_err(mls)?
                        .load_psks(ctx.provider.storage())
                        .map_err(mls)?
                        .build(ctx.provider.rand(), ctx.provider.crypto(), ctx.signer, |_| true)
                        .map_err(mls)?
                        .stage_commit(ctx.provider)
                        .map_err(mls)?;
                    let welcome = made.into_welcome_msg().unwrap().tls_serialize_detached().map_err(mls)?;
                    group.clear_pending_commit(ctx.provider.storage())?;
                    Ok(welcome)
                })
                .unwrap()
        };
        let broken = invite(ChatRules { admins: vec![vec![9; 16]], ..Default::default() }, bob.key_package());
        let refusal = bob.join(&broken).unwrap_err();
        assert!(matches!(&refusal, Error::Mls(why) if why.contains("an admin or a guest isn’t in it")), "{refusal:?}");
        assert_eq!(bob.number("SELECT COUNT(*) FROM conversations"), 0);
        let fine = invite(ChatRules { admins: vec![vec![1; 16]], ..Default::default() }, bob.key_package());
        bob.join(&fine).unwrap();
        assert_eq!(of(&bob.conn, &chat).unwrap().known.admins, [vec![1; 16]]);
    }

    #[test]
    fn those_in_the_way_of_rules() {
        let (alice, bob) = (Device::first(1, "alice").knowing_rules(), Device::first(2, "bob"));
        let laptop = alice.linked_by(&alice.signer);
        // Someone vouched for by nobody, Bob after he lost his phone, and
        // someone who took the name of an account that's gone.
        let made_up = bob.linked_by(&alice.signer).knowing_rules();
        let (anew, other) = (Device::first(3, "carol").knowing_rules(), Device::first(3, "carol").knowing_rules());
        let (dave, namesake) = (Device::first(4, "dave").knowing_rules(), Device::first(5, "dave").knowing_rules());
        let in_it = |devices: &[&Device]| {
            let chat = alice.make(Kind::Group);
            alice
                .with(|ctx| {
                    let mut group = group_ops::load_group(ctx.provider, &chat)?;
                    let adds = devices.iter().map(|d| d.any_key_package()).collect();
                    group_ops::commit(ctx.provider, ctx.signer, &mut group, Change { adds, ..Change::default() })?;
                    group.merge_pending_commit(ctx.provider)?;
                    Ok(in_the_way(&Chat::of(&group).unwrap(), group.own_leaf_index().u32()))
                })
                .unwrap()
        };
        let update = |username: &str, is_me| MustUpdate { username: username.into(), is_me, connector: false };
        assert_eq!(in_it(&[&laptop, &bob, &dave]), (vec![update("alice", true), update("bob", false)], vec![]));
        let rejoin = |names: &[&str]| (Vec::new(), names.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        assert_eq!(in_it(&[&anew, &other]), rejoin(&["carol"]));
        assert_eq!(in_it(&[&dave, &namesake]), rejoin(&["dave"]));
        assert_eq!(in_it(&[&bob, &made_up]), rejoin(&["bob"]));
    }

    #[test]
    fn those_taken_out_are_remembered() {
        let ids: Vec<Vec<u8>> = (0..=MAX_REMOVED as u8).map(|id| vec![id; 16]).collect();
        let mut rules = ChatRules::default();
        let mut shut = |out: &[Vec<u8>], back: &[Vec<u8>]| {
            shut_out(&mut rules, out.iter().map(Vec::as_slice), back.iter().map(Vec::as_slice));
            rules.removed.clone()
        };
        assert_eq!(shut(&ids[..2], &[]), ids[..2]);
        assert_eq!(shut(&ids[..1], &[]), ids[..2], "only once");
        assert_eq!(shut(&[], &ids[..1]), ids[1..2]);
        // Someone who's swapped for who they are after recovery isn't out.
        assert_eq!(shut(&ids[3..4], &ids[3..4]), ids[1..2]);
        // The longest ago go first.
        assert_eq!(shut(&ids[2..], &[]), ids[1..]);
        assert_eq!(shut(&ids[..1], &[]), [&ids[2..], &ids[..1]].concat());
    }
}
