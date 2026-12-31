//! Read models for the apps. The apps render these and keep no state of
//! their own, so iPhone, Mac and Android show the same thing.

use std::collections::HashMap;

use messenger_protocol::v1::{setting::Kind, text::Via};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha512};

use crate::{
    backup, chats,
    client::{leaving, parse_id, Client},
    disappearing, drafts,
    expenses::{Ledger, MoneyView},
    formatting::{self, TextBlock},
    group_pictures::{self, GroupPicture},
    info, later, links,
    media::{self, AttachmentKind},
    mentions::{self, NotificationLevel},
    mls::{self as group_ops},
    names::Names,
    pins,
    polls::{self, PollView, Polls},
    previews::{self, LinkPreview},
    provider::Provider,
    rules, saved, search,
    store::{self, conversation_kind, deleted_by, message_status},
    sync, Error, Result,
};

/// Privacy settings kept by the core, because they decide what it sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivacySettings {
    /// Send read receipts, and show other people's.
    pub read_receipts: bool,
    /// Send typing indicators, and show other people's.
    pub typing_indicators: bool,
}

/// An incoming message to show a notification for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageNotification {
    pub message_id: String,
    pub conversation_id: String,
    /// The other person in a 1:1 chat, by the name they go by, or the
    /// group's name.
    pub title: String,
    pub is_group: bool,
    /// Their username, and the name they go by.
    pub sender: String,
    pub sender_name: String,
    pub text: String,
    pub sent_at_ms: i64,
    /// A reply that shows only in a thread: the thread's first message, to
    /// open it at.
    pub thread_root: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountInfo {
    /// Hex of the random 128-bit account id.
    pub account_id: String,
    pub username: String,
    pub server_url: String,
}

/// A code someone can sign up with: it works once, until `expires_at_ms`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    /// As people type it: "XXXX-XXXX-XXXX-XXXX".
    pub code: String,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone)]
pub struct Registration {
    pub account: AccountInfo,
    /// 64 characters in groups of four. Show once; never stored by the server.
    pub recovery_key: String,
}

#[derive(Debug, Clone, Default)]
pub struct SyncReport {
    pub new_messages: u32,
    /// Conversations with new messages or membership changes (hex ids).
    pub updated_conversations: Vec<String>,
    /// Conversations we were invited to in this sync (hex ids).
    pub joined_conversations: Vec<String>,
    /// Messages and group changes still waiting to be sent.
    pub pending_outbox: u32,
    /// Conversations where someone started or stopped typing (hex ids).
    pub typing_changed: Vec<String>,
    /// Conversations where someone's shared location changed (hex ids).
    pub locations_changed: Vec<String>,
    /// Someone's profile changed (see `Client::profiles`).
    pub profiles_changed: bool,
    /// Our messages whose files haven't gone up yet: call `send_pending`.
    pub unsent_media: u32,
    /// It's time for a chat backup, or to bring one back: call
    /// `send_pending`.
    pub backup_due: bool,
    /// Calls that changed (hex ids): read each with `Client::call`.
    pub calls_changed: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationKind {
    Direct,
    Group,
}

#[derive(Debug, Clone)]
pub struct ConversationSummary {
    pub id: String,
    pub kind: ConversationKind,
    /// Group name, or the other person's username for 1:1 chats.
    pub title: String,
    pub last_message: Option<String>,
    pub last_sender: Option<String>,
    /// The last message is a reply in a thread.
    pub last_in_thread: bool,
    pub last_activity_ms: i64,
    /// What was being written in it when it was left (see drafts.rs).
    pub draft: Option<String>,
    /// How many messages of ours wait for their time (see later.rs), and
    /// whether something is in the way of any.
    pub later: u32,
    pub later_stuck: bool,
    pub unread: u32,
    /// Groups: how many of the unread messages are for us (they mention us,
    /// use one of our keywords, or answer us).
    pub unread_for_us: u32,
    /// Groups: what they notify for, unless muted.
    pub level: NotificationLevel,
    /// How many it adds to the number on the app's icon: the unread messages
    /// it notifies for. None while it's muted or archived.
    pub badge: u32,
    pub member_count: u32,
    /// False once we've left or been removed, or the other person in a 1:1
    /// chat has left.
    pub active: bool,
    /// We asked to leave and are waiting for the others to process it.
    pub leaving: bool,
    /// Pinned to the top; pinned chats come first, most recently pinned first.
    pub pinned: bool,
    /// What we picked for its card while it's pinned: the name of one of the
    /// apps' drawings, or an emoji. `None`: the app picks.
    pub icon: Option<String>,
    /// The colour we picked for that card: the name of one of the apps'
    /// colours. `None`: the app picks.
    pub card_colour: Option<String>,
    /// In Archived rather than the main list.
    pub archived: bool,
    /// Muted until this time (ms since the epoch; `i64::MAX` for always).
    /// `None` when not muted, including a mute that's run out.
    pub muted_until_ms: Option<i64>,
    /// Opening it needs the device's own unlock.
    pub locked: bool,
    /// Marked unread by hand; shows as unread until opened.
    pub marked_unread: bool,
    /// A 1:1 chat with someone we blocked.
    pub blocked: bool,
    /// False in an announcement channel for everyone but its admins: they
    /// answer in threads (see `Client::chat_rules`).
    pub may_post: bool,
    /// What's written disappears this many seconds after it arrived; 0: it
    /// stays.
    pub disappear_after_s: u32,
    /// In vanish mode: messages go once seen and the chat is closed.
    pub vanish_mode: bool,
    /// Groups: the colour picked for it ("rose", "blue"…); empty for none.
    pub colour: String,
    /// Groups: what it shows for a face. `None`: its initials.
    pub picture: Option<GroupPicture>,
    /// 1:1 chats: when the other person's safety number changed, until it's
    /// been compared again.
    pub safety_changed_ms: Option<i64>,
    /// This device was away too long and missed changes to the chat, so it
    /// can't follow it any more: a 1:1 chat can be started again
    /// (`start_over`); in a group, someone has to remove us and add us again.
    pub fell_behind: bool,
    /// If it did: we have another device, which lets this one back in the
    /// next time it's online.
    pub comes_back: bool,
    /// It came back from a chat backup, and this device isn't in it yet: a
    /// 1:1 chat can be started again (`start_over`); in a group, someone has
    /// to add us again.
    pub restored: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStatus {
    Sending,
    Sent,
    /// Read by everyone else in the conversation (needs read receipts on).
    Read,
    Failed,
    Received,
}

#[derive(Debug, Clone)]
pub struct ReplyPreview {
    pub id: String,
    pub sender: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct ReactionSummary {
    pub emoji: String,
    pub count: u32,
    /// Includes our own reaction.
    pub mine: bool,
    pub usernames: Vec<String>,
}

/// Where a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachmentState {
    /// Ours, on its way up. It's on this device already.
    Uploading,
    /// On this device: ours, or theirs once fetched.
    Ready,
    /// Theirs, not fetched yet (`download_attachment`).
    Remote,
    /// Theirs, and it can't be fetched: see `error`.
    Failed,
}

/// A photo, video, voice note or file in a message.
#[derive(Debug, Clone)]
pub struct AttachmentView {
    /// Its place in the message, for `download_attachment`.
    pub position: u32,
    pub kind: AttachmentKind,
    pub content_type: String,
    pub file_name: String,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u32,
    /// A small JPEG, for photos and videos not fetched yet.
    pub thumbnail: Option<Vec<u8>>,
    /// Voice notes: loudness over time, 0 to 255.
    pub waveform: Vec<u8>,
    pub state: AttachmentState,
    /// The file on this device, while it's here.
    pub path: Option<String>,
    /// Why it can't be fetched.
    pub error: Option<String>,
}

impl From<store::AttachmentRow> for AttachmentView {
    fn from(row: store::AttachmentRow) -> Self {
        let path = row.path.filter(|p| std::path::Path::new(p).exists());
        let state = match row.state {
            store::attachment_state::UPLOADING => AttachmentState::Uploading,
            store::attachment_state::FAILED => AttachmentState::Failed,
            store::attachment_state::REMOTE => AttachmentState::Remote,
            _ if path.is_some() => AttachmentState::Ready,
            // Ours or fetched, but the file has gone: fetch it again.
            _ if row.blob_id.is_some() => AttachmentState::Remote,
            _ => AttachmentState::Failed,
        };
        Self {
            position: row.position.max(0) as u32,
            kind: AttachmentKind::from_code(row.kind),
            content_type: row.content_type,
            file_name: row.file_name,
            size: row.size.max(0) as u64,
            width: row.width.clamp(0, u32::MAX.into()) as u32,
            height: row.height.clamp(0, u32::MAX.into()) as u32,
            duration_ms: row.duration_ms.clamp(0, u32::MAX.into()) as u32,
            thumbnail: row.thumbnail,
            waveform: row.waveform.unwrap_or_default(),
            state,
            path,
            error: row.error,
        }
    }
}

/// The replies under a message that starts a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadSummary {
    pub reply_count: u32,
    /// Replies not yet read in the thread.
    pub unread_count: u32,
    pub last_reply_at_ms: i64,
    /// The latest people to reply, newest first, at most three.
    pub participants: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct MessageView {
    pub id: String,
    pub sender: String,
    pub outgoing: bool,
    /// Membership notices ("alice added bob").
    pub system: bool,
    /// As it was typed.
    pub text: String,
    /// The text in parts, when there's more to draw than that: something
    /// bold, a list, a mention, a link. Draw these instead. Otherwise empty.
    pub blocks: Vec<TextBlock>,
    pub sent_at_ms: i64,
    pub status: MessageStatus,
    pub reply_to: Option<ReplyPreview>,
    pub edited: bool,
    pub deleted: bool,
    /// An admin deleted it, not whoever wrote it.
    pub deleted_by_admin: bool,
    /// Nobody deleted it: its time was up, and only its place is left, for
    /// the thread under it. `sender` may be empty then.
    pub disappeared: bool,
    /// When it disappears here, if the chat had a timer as it was sent (see
    /// disappearing.rs). `None` for ours until it's sent, too.
    pub disappears_at_ms: Option<i64>,
    pub reactions: Vec<ReactionSummary>,
    /// Our own messages: who has read them (needs read receipts on).
    pub read_by: Vec<String>,
    /// Messages with replies in a thread under them.
    pub thread: Option<ThreadSummary>,
    /// Photos, videos, voice notes and files, in order. The text is their
    /// caption, and may be empty.
    pub attachments: Vec<AttachmentView>,
    /// Sent in vanish mode: it goes once seen and the chat is closed.
    pub vanish: bool,
    /// A copy of a message from another chat.
    pub forwarded: bool,
    /// Sent without a sound.
    pub silent: bool,
    /// What its sender wrote it with, such as "Claude" (see connector.rs).
    /// The apps show "with Claude" next to the time.
    pub via: Option<String>,
    /// A poll: draw this instead of the text, which is the poll written out.
    pub poll: Option<PollView>,
    /// An expense, a change to one, or a payment: draw this instead of the
    /// text, which says the same (see expenses.rs).
    pub money: Option<MoneyView>,
    /// A reply in a thread: the thread's first message.
    pub thread_root: Option<String>,
    /// Such a reply that shows in the chat too.
    pub also_in_chat: bool,
    /// What a link in the text leads to. Only with previews on, and never
    /// with files (see previews.rs).
    pub preview: Option<LinkPreview>,
    /// We saved it, and when to remind us of it (see saved.rs). Nobody else
    /// knows.
    pub saved: bool,
    pub remind_at_ms: Option<i64>,
    /// It's pinned to the top of the chat (see pins.rs).
    pub pinned: bool,
    /// A note about a call: which, for `Client::call_info`.
    pub call: Option<String>,
}

impl MessageView {
    /// Whether the text mentions us or uses one of our keywords.
    pub fn for_us(&self) -> bool {
        self.blocks.iter().flat_map(|b| &b.runs).any(|r| r.for_us)
    }
}

#[derive(Debug, Clone)]
pub struct MemberView {
    pub username: String,
    pub account_id: String,
    pub is_me: bool,
    /// They lead the group (see rules.rs).
    pub is_admin: bool,
    /// Their devices here have other keys than in our 1:1 chat with them: one
    /// of the two is from before they used their recovery key. Adding them
    /// again brings in the devices they have now, and takes any others out.
    pub other_keys: bool,
}

#[derive(Debug, Clone)]
pub struct SafetyNumber {
    /// 60 digits in 12 groups of five. Both people see the same number.
    pub digits: String,
    /// What to put in the QR code: the digits without spaces.
    pub qr_payload: String,
}

/// A chat's state right now, for everyone in it to compare. The server
/// orders everything, so it could show some members a different history than
/// others; they'd end up in different MLS epochs with different keys, and
/// stop hearing each other without knowing why. The same code at the same
/// epoch means they saw the same history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatCheck {
    /// How many changes the chat has been through (its MLS epoch). Codes
    /// compare only at the same one: a device behind just hasn't synced.
    pub epoch: u64,
    /// 10 digits in two groups of five, from the epoch's authenticator.
    pub code: String,
}

fn status_of(code: i64) -> MessageStatus {
    match code {
        message_status::SENDING => MessageStatus::Sending,
        message_status::SENT => MessageStatus::Sent,
        message_status::FAILED => MessageStatus::Failed,
        _ => MessageStatus::Received,
    }
}

impl Client {
    pub fn conversations(&self) -> Result<Vec<ConversationSummary>> {
        let state = self.lock()?;
        let conn = &state.conn;
        let mut last = conn.prepare_cached(&format!(
            "SELECT m.text, m.sender_username, m.deleted, m.system, ({}), m.content_id FROM messages m \
             WHERE m.conversation_id = ?1 ORDER BY {} LIMIT 1",
            store::ONLY_IN_THREAD,
            store::MESSAGE_ORDER_DESC
        ))?;
        let mut out = Vec::new();
        let now = store::now_ms();
        let mut pinned_at = std::collections::HashMap::new();
        let merged = store::merged_ids(conn)?;
        let behind = store::fell_behind_ids(conn)?;
        let comes_back = !behind.is_empty() && sync::has_other_devices(conn, &Provider::new(&self.crypto, conn))?;
        let restored = backup::restored(conn)?;
        let names = Names::of(conn)?;
        let me = state.account.as_ref().map(|a| a.account_id.as_slice()).unwrap_or_default();
        let waiting = later::by_chat(conn, me, self.caught_up_at())?;
        for c in store::conversations(conn)? {
            let prefs = store::conversation_prefs(conn, &c.id)?;
            // Deleted, and still leaving: gone from the list already. So is a
            // chat merged into another with the same person. Our devices' own
            // group is never a chat.
            if prefs.hidden || merged.contains(&c.id) || c.kind == conversation_kind::DEVICES {
                continue;
            }
            let mut preview: Option<(String, String, i64, bool, bool)> = None;
            if let Some((text, sender, deleted_by, system, in_thread, content_id)) = last
                .query_row(params![c.id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)? != 0,
                        r.get::<_, bool>(4)?,
                        r.get::<_, Vec<u8>>(5)?,
                    ))
                })
                .optional()?
            {
                // A message that is only files is named by them: "Photo". Of a
                // poll, what it asks.
                let text = if text.is_empty() && deleted_by == 0 {
                    media::summary(&store::attachments(conn, &c.id, &content_id)?).unwrap_or(text)
                } else if polls::is_poll(conn, &c.id, &content_id)? {
                    polls::asks(&text).to_string()
                } else {
                    text
                };
                preview = Some((text, sender, deleted_by, system, in_thread));
            }
            let last_in_thread = preview.as_ref().is_some_and(|p| p.4);
            let (last_message, last_sender) = match preview {
                Some((_, sender, by, _, _)) if by != 0 => {
                    (Some(in_its_place(by)), (!sender.is_empty()).then_some(sender))
                }
                Some((text, _, _, true, _)) => (Some(names.fill(&text)), None),
                Some((text, sender, _, _, _)) => (Some(formatting::plain(&text)), Some(sender)),
                None => (None, None),
            };
            let direct = c.kind == conversation_kind::DIRECT;
            let (colour, safety_changed_ms) = store::conversation_extras(conn, &c.id)?;
            let muted_until_ms = prefs.muted_until.filter(|until| *until > now);
            let level = mentions::level(conn, &c.id)?;
            let rules = rules::of(conn, &c.id)?;
            let may_post = rules.may_post(me);
            let unread_for_us = if c.unread > 0 { mentions::unread_for_us(conn, &c.id)? } else { 0 };
            let badge = match level {
                _ if muted_until_ms.is_some() || prefs.archived => 0,
                NotificationLevel::All => c.unread,
                NotificationLevel::ForUs => unread_for_us,
            };
            out.push(ConversationSummary {
                id: hex::encode(&c.id),
                kind: if direct { ConversationKind::Direct } else { ConversationKind::Group },
                title: if direct {
                    c.peer_username.clone().unwrap_or_else(|| c.title.clone())
                } else {
                    c.title.clone()
                },
                last_message,
                last_sender,
                last_in_thread,
                last_activity_ms: c.updated_at,
                draft: if may_post { drafts::in_list(conn, &c.id)? } else { None },
                later: waiting.get(&c.id).map_or(0, |w| w.0),
                later_stuck: waiting.get(&c.id).is_some_and(|w| w.1),
                unread: c.unread,
                unread_for_us,
                level,
                badge,
                member_count: c.member_count,
                active: c.active,
                leaving: c.active && leaving(conn, &c.id)?,
                pinned: prefs.pinned_at.is_some(),
                icon: chats::picked(conn, Kind::Icon, &c.id)?,
                card_colour: chats::picked(conn, Kind::CardColour, &c.id)?,
                archived: prefs.archived,
                muted_until_ms,
                locked: prefs.locked,
                marked_unread: prefs.marked_unread,
                blocked: direct
                    && c.peer_username.as_deref().map(|p| store::is_blocked(conn, p)).transpose()?.unwrap_or(false),
                may_post,
                disappear_after_s: disappearing::timer_of(&rules.known),
                vanish_mode: store::is_vanish(conn, &c.id)?,
                colour,
                picture: group_pictures::picture_of(conn, &c.id)?,
                safety_changed_ms: if direct { safety_changed_ms } else { None },
                fell_behind: behind.contains(&c.id),
                comes_back: comes_back && behind.contains(&c.id),
                restored: c.not_joined_yet() && restored.contains(&hex::encode(&c.id)),
            });
            if let Some(at) = prefs.pinned_at {
                pinned_at.insert(hex::encode(&c.id), at);
            }
        }
        // Pinned first (most recently pinned on top), then by last activity,
        // which is the order they came in.
        out.sort_by_key(|c| std::cmp::Reverse(pinned_at.get(&c.id).copied().unwrap_or(i64::MIN)));
        Ok(out)
    }

    /// The chat's state right now, to compare with everyone in it (see
    /// [`ChatCheck`]).
    pub fn chat_check(&self, conversation_id: &str) -> Result<ChatCheck> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        let conv = store::conversation(&state.conn, &id)?.ok_or(Error::ConversationNotFound)?;
        if !conv.active || conv.kind == conversation_kind::DEVICES || store::fell_behind(&state.conn, &id)? {
            return Err(Error::InvalidInput("only a chat that's still going can be checked".into()));
        }
        let provider = Provider::new(&self.crypto, &state.conn);
        let group = group_ops::load_group(&provider, &id)?;
        Ok(ChatCheck::of(b"messenger chat check v1", &group))
    }

    /// The chat `conversation_id` refers to now: itself, or the one it was
    /// merged into when two 1:1 chats with the same person crossed.
    pub fn current_conversation_id(&self, conversation_id: &str) -> Result<String> {
        Ok(hex::encode(self.chat_id(conversation_id)?))
    }

    pub fn conversation(&self, conversation_id: &str) -> Result<ConversationSummary> {
        let id = hex::encode(self.chat_id(conversation_id)?);
        self.conversations()?.into_iter().find(|c| c.id == id).ok_or(Error::ConversationNotFound)
    }

    /// The latest `limit` messages in the chat, oldest first. Replies that
    /// show only in threads are left out: they're counted in the `thread` of
    /// the message they hang off (see `thread_messages`).
    pub fn messages(&self, conversation_id: &str, limit: u32) -> Result<Vec<MessageView>> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
        let mut views = MessageViews::new(&state.conn, &me, &id)?;
        views.threads = thread_summaries(&state.conn, &id)?;
        let filter = format!("NOT ({})", store::ONLY_IN_THREAD);
        let mut out = views.query(&filter, &[], limit)?;
        out.reverse();
        Ok(out)
    }

    /// Part of a chat or of a thread, oldest first, for looking back through
    /// it: the last `limit` messages that fit `page`. `true` if there are more
    /// before them.
    pub(crate) fn message_page(&self, conversation_id: &str, page: &Page<'_>) -> Result<(Vec<MessageView>, bool)> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
        let mut views = MessageViews::new(&state.conn, &me, &id)?;
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
        let mut filter = match page.thread {
            Some(message) => {
                let message = parse_id(message)?;
                let root = store::thread_root_of(&state.conn, &id, &message)?;
                args.push(Box::new(root.ok_or_else(|| disappearing::why_missing(&state.conn, &id, &message))?));
                "m.thread_root = ?3".to_string()
            }
            None => {
                views.threads = thread_summaries(&state.conn, &id)?;
                format!("NOT ({})", store::ONLY_IN_THREAD)
            }
        };
        if let Some(before) = page.before {
            args.push(Box::new(parse_id(before)?));
            filter += &format!(
                " AND ({}) < (SELECT {} FROM messages b WHERE b.conversation_id = ?1 AND b.content_id = ?{})",
                store::place_of("m"),
                store::place_of("b"),
                args.len() + 2
            );
        }
        for (limit, comparison) in [(page.since_ms, ">="), (page.until_ms, "<")] {
            if let Some(limit) = limit {
                args.push(Box::new(limit));
                filter += &format!(" AND m.sent_at {comparison} ?{}", args.len() + 2);
            }
        }
        let args: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a.as_ref()).collect();
        let mut out = views.query(&filter, &args, page.limit.saturating_add(1))?;
        let more = out.len() > page.limit as usize;
        out.truncate(page.limit as usize);
        out.reverse();
        Ok((out, more))
    }

    /// The chat around one of its messages, oldest first: that message, at
    /// most `earlier` from before it and `later` from after it. For opening a
    /// chat at a message that was found.
    pub fn messages_around(
        &self,
        conversation_id: &str,
        message_id: &str,
        earlier: u32,
        later: u32,
    ) -> Result<MessagesAround> {
        let id = self.chat_id(conversation_id)?;
        let target = parse_id(message_id)?;
        let state = self.lock()?;
        let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
        let shown = format!("NOT ({})", store::ONLY_IN_THREAD);
        let place_of = |param: &str| {
            format!(
                "(SELECT {} FROM messages b WHERE b.conversation_id = ?1 AND b.content_id = {param})",
                store::place_of("b")
            )
        };
        let found: bool = state.conn.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id = ?1 AND m.content_id = ?2 AND {shown})"),
            params![id, target],
            |r| r.get(0),
        )?;
        if !found {
            return Err(disappearing::why_missing(&state.conn, &id, &target));
        }
        let mut after: Vec<Vec<u8>> = {
            let place = store::place_of("m");
            let mut stmt = state.conn.prepare(&format!(
                "SELECT m.content_id FROM messages m WHERE m.conversation_id = ?1 AND {shown} \
                 AND ({place}) > {} ORDER BY {place} LIMIT ?3",
                place_of("?2")
            ))?;
            let rows = stmt.query_map(params![id, target, i64::from(later) + 1], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let more_after = after.len() > later as usize;
        after.truncate(later as usize);
        let last = after.last().unwrap_or(&target);
        let mut views = MessageViews::new(&state.conn, &me, &id)?;
        views.threads = thread_summaries(&state.conn, &id)?;
        let most = earlier.saturating_add(1 + after.len() as u32);
        let filter = format!("{shown} AND ({}) <= {}", store::place_of("m"), place_of("?3"));
        let mut messages = views.query(&filter, &[last], most.saturating_add(1))?;
        let more_before = messages.len() > most as usize;
        messages.truncate(most as usize);
        messages.reverse();
        Ok(MessagesAround { messages, more_before, more_after })
    }

    /// The messages in a chat with photos and videos, or files, or links, the
    /// latest first: for the page that shows only those. `before` is the last
    /// one there already.
    pub fn shared(
        &self,
        conversation_id: &str,
        kind: SharedKind,
        before: Option<&str>,
        limit: u32,
    ) -> Result<SharedPage> {
        let id = self.chat_id(conversation_id)?;
        let has = match kind {
            SharedKind::Media => "photo OR video",
            SharedKind::Files => "file",
            SharedKind::Links => search::LINK,
        };
        self.finish_index()?;
        let state = self.lock()?;
        let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
        let mut views = MessageViews::new(&state.conn, &me, &id)?;
        let has = format!("kind : ({has})");
        let mut args: Vec<&dyn rusqlite::ToSql> = vec![&has];
        let mut filter = "m.local_id IN (SELECT rowid FROM message_words WHERE message_words MATCH ?3)".to_string();
        let before = before.map(parse_id).transpose()?;
        if let Some(before) = &before {
            args.push(before);
            filter += &format!(
                " AND ({}) < (SELECT {} FROM messages b WHERE b.conversation_id = ?1 AND b.content_id = ?4)",
                store::place_of("m"),
                store::place_of("b")
            );
        }
        let mut messages = views.query(&filter, &args, limit.saturating_add(1))?;
        let more = messages.len() > limit as usize;
        messages.truncate(limit as usize);
        Ok(SharedPage { messages, more })
    }

    /// One message, with how many replies hang off it.
    pub(crate) fn message(&self, conversation_id: &str, message_id: &str) -> Result<Option<MessageView>> {
        let id = self.chat_id(conversation_id)?;
        let message = parse_id(message_id)?;
        let state = self.lock()?;
        let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
        let mut views = MessageViews::new(&state.conn, &me, &id)?;
        views.threads = thread_summaries(&state.conn, &id)?;
        Ok(views.query("m.content_id = ?3", &[&message], 1)?.pop())
    }

    /// These messages of a chat, in no order. What's gone is left out.
    pub(crate) fn messages_by_id(&self, conversation_id: &str, ids: &[&str]) -> Result<Vec<MessageView>> {
        let id = self.chat_id(conversation_id)?;
        let wanted = ids.iter().map(|m| Ok(format!("x'{}'", hex::encode(parse_id(m)?)))).collect::<Result<Vec<_>>>()?;
        let state = self.lock()?;
        let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
        let mut views = MessageViews::new(&state.conn, &me, &id)?;
        views.threads = thread_summaries(&state.conn, &id)?;
        views.query(&format!("m.content_id IN ({})", wanted.join(", ")), &[], ids.len() as u32)
    }

    /// The messages whose threads had a reply since `since_ms`, the latest
    /// reply first.
    pub(crate) fn threads_since(&self, conversation_id: &str, since_ms: i64) -> Result<Vec<MessageView>> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
        let mut views = MessageViews::new(&state.conn, &me, &id)?;
        views.threads = thread_summaries(&state.conn, &id)?;
        let mut recent: Vec<(i64, Vec<u8>)> = views
            .threads
            .iter()
            .filter(|(_, thread)| thread.last_reply_at_ms >= since_ms)
            .map(|(root, thread)| (thread.last_reply_at_ms, root.clone()))
            .collect();
        recent.sort_by(|a, b| b.cmp(a));
        let mut out = Vec::new();
        for (_, root) in recent {
            out.extend(views.query("m.content_id = ?3", &[&root], 1)?);
        }
        Ok(out)
    }

    /// A thread: the message it hangs off, then the latest `limit` replies,
    /// oldest first. `message_id` is the first message or any reply in it.
    pub fn thread_messages(&self, conversation_id: &str, message_id: &str, limit: u32) -> Result<Vec<MessageView>> {
        let id = self.chat_id(conversation_id)?;
        let target = parse_id(message_id)?;
        let state = self.lock()?;
        let me = state.account.as_ref().map(|a| a.account_id.clone()).unwrap_or_default();
        let root = store::thread_root_of(&state.conn, &id, &target)?
            .ok_or_else(|| disappearing::why_missing(&state.conn, &id, &target))?;
        let mut views = MessageViews::new(&state.conn, &me, &id)?;
        let mut out = views.query("m.thread_root = ?3", &[&root], limit)?;
        out.reverse();
        // Replies all answer the first message: no need to quote it on each.
        let root_hex = hex::encode(&root);
        for reply in &mut out {
            if reply.reply_to.as_ref().is_some_and(|r| r.id == root_hex) {
                reply.reply_to = None;
            }
        }
        let mut first = views.query("m.content_id = ?3", &[&root], 1)?;
        first.extend(out);
        Ok(first)
    }

    pub fn members(&self, conversation_id: &str) -> Result<Vec<MemberView>> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        let me = state.account.as_ref().ok_or(Error::NotRegistered)?.account_id.clone();
        let conv = store::conversation(&state.conn, &id)?.ok_or(Error::ConversationNotFound)?;
        if !conv.active {
            return Ok(Vec::new());
        }
        let provider = Provider::new(&self.crypto, &state.conn);
        let group = group_ops::load_group(&provider, &id)?;
        let rules = rules::of(&state.conn, &id)?.known;
        // People, not their devices.
        let (devices, mut members) = (group_ops::members(&group), Vec::new());
        for m in group_ops::people(&group) {
            let is_me = m.identity.account_id == me;
            let known = match store::unmerged_directs_with(&state.conn, &m.identity.username)?.first() {
                Some(chat) if !is_me => store::peer_key(&state.conn, &chat.id)?,
                _ => None,
            };
            let mut theirs = devices.iter().filter(|d| d.identity.account_id == m.identity.account_id);
            members.push(MemberView {
                is_me,
                is_admin: rules.admins.contains(&m.identity.account_id),
                other_keys: known.is_some_and(|key| theirs.any(|d| d.account_key() != key)),
                account_id: hex::encode(&m.identity.account_id),
                username: m.identity.username,
            });
        }
        members.sort_by(|a, b| b.is_me.cmp(&a.is_me).then(a.username.cmp(&b.username)));
        Ok(members)
    }

    /// The safety number of a 1:1 chat. If both people see the same digits
    /// (compare in person, or scan the QR code), no one is in the middle.
    /// The safety number was compared in person: it stops showing as changed.
    pub fn mark_safety_checked(&self, conversation_id: &str) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        store::clear_safety_changed(&state.conn, &id)
    }

    pub fn safety_number(&self, conversation_id: &str) -> Result<SafetyNumber> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        let me = state.account.as_ref().ok_or(Error::NotRegistered)?.account_id.clone();
        let conv = store::conversation(&state.conn, &id)?.ok_or(Error::ConversationNotFound)?;
        if conv.kind != conversation_kind::DIRECT || !conv.active {
            return Err(Error::InvalidInput("safety numbers are for active 1:1 chats".into()));
        }
        let provider = Provider::new(&self.crypto, &state.conn);
        let group = group_ops::load_group(&provider, &id)?;
        let members = group_ops::members(&group);
        let mine = members.iter().find(|m| m.identity.account_id == me);
        let theirs = members.iter().find(|m| m.identity.account_id != me);
        let (Some(mine), Some(theirs)) = (mine, theirs) else {
            return Err(Error::InvalidInput("the other person hasn't joined yet".into()));
        };
        let mut halves = [
            // Account keys, so adding or removing a device changes nothing.
            fingerprint(&mine.account_key(), &mine.identity.account_id),
            fingerprint(&theirs.account_key(), &theirs.identity.account_id),
        ];
        halves.sort();
        let all = halves.concat();
        let digits = all.as_bytes().chunks(5).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(" ");
        Ok(SafetyNumber { digits, qr_payload: all })
    }
}

/// Part of a chat (see [`Client::messages_around`]).
#[derive(Debug, Clone, Default)]
pub struct MessagesAround {
    pub messages: Vec<MessageView>,
    /// The chat goes on before these, and after them.
    pub more_before: bool,
    pub more_after: bool,
}

/// What to look through a chat for (see [`Client::shared`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedKind {
    /// Photos and videos.
    Media,
    Files,
    Links,
}

#[derive(Debug, Clone, Default)]
pub struct SharedPage {
    pub messages: Vec<MessageView>,
    pub more: bool,
}

/// Which part of a chat to read (see [`Client::message_page`]).
#[derive(Debug, Clone, Default)]
pub(crate) struct Page<'a> {
    /// The thread this message is in, or starts. Otherwise the chat itself,
    /// without what's only in threads.
    pub thread: Option<&'a str>,
    /// Only what comes before this message.
    pub before: Option<&'a str>,
    /// Only what was sent from this time on, and before this one, by the
    /// senders' clocks.
    pub since_ms: Option<i64>,
    pub until_ms: Option<i64>,
    pub limit: u32,
}

/// What a message says where it's quoted. One of only files names them:
/// "Photo". Of a poll, it's what that asks.
fn in_short(conn: &Connection, conversation_id: &[u8], content_id: &[u8], text: &str, poll: bool) -> String {
    if text.is_empty() {
        let files = store::attachments(conn, conversation_id, content_id).ok();
        files.and_then(|rows| media::summary(&rows)).unwrap_or_default()
    } else if poll {
        formatting::plain(polls::asks(text))
    } else {
        formatting::plain(text)
    }
}

/// What shows where a message was, by who deleted it (see `store::deleted_by`).
fn in_its_place(deleted_by: i64) -> String {
    match deleted_by {
        deleted_by::TIME => "Message disappeared",
        _ => "Message deleted",
    }
    .into()
}

/// A message to quote over one that answers it but isn't sent yet.
pub(crate) fn quoted(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<ReplyPreview> {
    let found: Option<(String, String, i64)> = conn
        .query_row(
            "SELECT sender_username, text, deleted FROM messages WHERE conversation_id = ?1 AND content_id = ?2",
            params![conversation_id, content_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (sender, text) = match found {
        Some((sender, text, 0)) => {
            let poll = polls::is_poll(conn, conversation_id, content_id)?;
            (sender, in_short(conn, conversation_id, content_id, &text, poll))
        }
        Some((sender, _, by)) => (sender, in_its_place(by)),
        None if disappearing::has_gone(conn, conversation_id, content_id)? => {
            (String::new(), in_its_place(deleted_by::TIME))
        }
        None => (String::new(), "Message not available".to_string()),
    };
    Ok(ReplyPreview { id: hex::encode(content_id), sender, text })
}

/// Builds message views for one conversation: the reactions and read
/// receipts of all its messages are read once.
struct MessageViews<'a> {
    conn: &'a rusqlite::Connection,
    conversation_id: &'a [u8],
    /// For "read by everyone" on messages from before the count was kept.
    others: u32,
    readers: HashMap<Vec<u8>, Vec<String>>,
    reactions: HashMap<Vec<u8>, Vec<(String, String, bool)>>,
    threads: HashMap<Vec<u8>, ThreadSummary>,
    /// Messages sent in vanish mode.
    vanish: std::collections::HashSet<Vec<u8>>,
    /// Forwarded copies.
    forwarded: std::collections::HashSet<Vec<u8>>,
    /// Sent without a sound.
    silent: std::collections::HashSet<Vec<u8>>,
    /// Pinned to the top of the chat.
    pinned: std::collections::HashSet<Vec<u8>>,
    /// What messages were written with, for those that say.
    via: HashMap<Vec<u8>, i32>,
    polls: Polls<'a>,
    /// The chat's expenses. `None` if it has none.
    ledger: Option<Ledger>,
    /// Previews that came with messages. `None` while they're off.
    previews: Option<HashMap<Vec<u8>, previews::Kept>>,
    /// Which calls notes are about.
    calls: HashMap<Vec<u8>, Vec<u8>>,
    /// For notices.
    names: Names,
    me: Vec<u8>,
}

impl<'a> MessageViews<'a> {
    fn new(conn: &'a rusqlite::Connection, me: &[u8], conversation_id: &'a [u8]) -> Result<Self> {
        let others = store::conversation(conn, conversation_id)?.map(|c| c.member_count.saturating_sub(1)).unwrap_or(0);
        let mut readers: HashMap<Vec<u8>, Vec<String>> = HashMap::new();
        let mut stmt = conn
            .prepare("SELECT target, reader_username FROM read_receipts WHERE conversation_id = ?1 ORDER BY read_at")?;
        for row in
            stmt.query_map(params![conversation_id], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?)))?
        {
            let (target, username) = row?;
            readers.entry(target).or_default().push(username);
        }
        let mut reactions: HashMap<Vec<u8>, Vec<(String, String, bool)>> = HashMap::new();
        let mut stmt = conn.prepare(
            "SELECT target, emoji, sender_username, sender_account FROM reactions WHERE conversation_id = ?1 ORDER BY updated_at",
        )?;
        let rows = stmt.query_map(params![conversation_id], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Vec<u8>>(3)?))
        })?;
        for row in rows {
            let (target, emoji, username, account) = row?;
            reactions.entry(target).or_default().push((emoji, username, account == me));
        }
        let mut stmt = conn.prepare("SELECT content_id FROM messages WHERE conversation_id = ?1 AND vanish = 1")?;
        let vanish = stmt.query_map(params![conversation_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut stmt = conn.prepare("SELECT content_id FROM messages WHERE conversation_id = ?1 AND forwarded = 1")?;
        let forwarded = stmt.query_map(params![conversation_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut stmt = conn.prepare("SELECT content_id FROM silent WHERE conversation_id = ?1")?;
        let silent = stmt.query_map(params![conversation_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut stmt = conn.prepare("SELECT content_id, what FROM via WHERE conversation_id = ?1")?;
        let via = stmt
            .query_map(params![conversation_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self {
            conn,
            conversation_id,
            others,
            readers,
            reactions,
            threads: HashMap::new(),
            vanish,
            forwarded,
            silent,
            pinned: pins::ids(conn, conversation_id)?,
            via,
            polls: Polls::of(conn, conversation_id)?,
            ledger: Ledger::if_any(conn, conversation_id)?,
            previews: previews::in_chat(conn, conversation_id)?,
            calls: info::call_notes(conn, conversation_id)?,
            names: Names::of(conn)?,
            me: me.to_vec(),
        })
    }

    /// Messages matching `filter` (SQL on `m`; `args` are `?3` and up),
    /// newest first.
    fn query(&mut self, filter: &str, args: &[&dyn rusqlite::ToSql], limit: u32) -> Result<Vec<MessageView>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT m.content_id, m.sender_username, m.outgoing, m.system, m.text, m.sent_at, m.status, m.reply_to, \
                    m.edited_at, m.deleted, r.sender_username, r.text, m.recipients, m.sender_account, \
                    CASE WHEN {} THEN m.thread_root END, EXISTS (SELECT 1 FROM in_chat i \
                        WHERE i.conversation_id = m.conversation_id AND i.content_id = m.content_id), \
                    COALESCE(r.deleted, CASE WHEN {} THEN {} END), {} \
             FROM messages m LEFT JOIN messages r ON r.conversation_id = m.conversation_id AND r.content_id = m.reply_to \
             WHERE m.conversation_id = ?1 AND ({filter}) ORDER BY {} LIMIT ?2",
            store::IN_KNOWN_THREAD,
            disappearing::ANSWERS_ONE_GONE,
            deleted_by::TIME,
            disappearing::GOES_AT,
            store::MESSAGE_ORDER_DESC
        ))?;
        let limit = limit.clamp(1, 10_000);
        let read = |r: &rusqlite::Row<'_>| {
            let reply_id: Option<Vec<u8>> = r.get(7)?;
            let reply_sender: Option<String> = r.get(10)?;
            let reply_text: Option<String> = r.get(11)?;
            let reply_deleted: Option<i64> = r.get(16)?;
            Ok(Row {
                content_id: r.get(0)?,
                sender: r.get(1)?,
                outgoing: r.get::<_, i64>(2)? != 0,
                system: r.get::<_, i64>(3)? != 0,
                text: r.get(4)?,
                sent_at: r.get(5)?,
                status: r.get(6)?,
                reply_to: reply_id.map(|rid| ReplyPreview {
                    id: hex::encode(rid),
                    sender: reply_sender.unwrap_or_default(),
                    text: match reply_deleted {
                        Some(0) => reply_text.unwrap_or_default(),
                        Some(by) => in_its_place(by),
                        None => "Message not available".to_string(),
                    },
                }),
                edited: r.get::<_, Option<i64>>(8)?.is_some(),
                deleted_by: r.get(9)?,
                recipients: r.get(12)?,
                sender_account: r.get(13)?,
                thread_root: r.get(14)?,
                in_chat: r.get(15)?,
                goes_at: r.get(17)?,
            })
        };
        let mut all: Vec<&dyn rusqlite::ToSql> = vec![&self.conversation_id, &limit];
        all.extend(args);
        let rows = stmt.query_map(all.as_slice(), read)?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().map(|row| self.view(row)).collect())
    }

    fn view(&mut self, row: Row) -> MessageView {
        let mut reactions: Vec<ReactionSummary> = Vec::new();
        for (emoji, username, mine) in self.reactions.remove(&row.content_id).unwrap_or_default() {
            match reactions.iter_mut().find(|r| r.emoji == emoji) {
                Some(r) => {
                    r.count += 1;
                    r.mine |= mine;
                    r.usernames.push(username);
                }
                None => reactions.push(ReactionSummary { emoji, count: 1, mine, usernames: vec![username] }),
            }
        }
        let read_by = if row.outgoing { self.readers.remove(&row.content_id).unwrap_or_default() } else { Vec::new() };
        let mut status = status_of(row.status);
        // Everyone it went to has read it. Messages from before this was
        // recorded fall back to the current members.
        let needed = row.recipients.map(|n| n.max(0) as usize).unwrap_or(self.others as usize);
        if status == MessageStatus::Sent && !read_by.is_empty() && read_by.len() >= needed {
            status = MessageStatus::Read;
        }
        let attachments: Vec<AttachmentView> = store::attachments(self.conn, self.conversation_id, &row.content_id)
            .map(|rows| rows.into_iter().map(AttachmentView::from).collect())
            .unwrap_or_default();
        let mut reply_to = row.reply_to;
        if let Some(reply) = &mut reply_to {
            let id = hex::decode(&reply.id).unwrap_or_default();
            reply.text = in_short(self.conn, self.conversation_id, &id, &reply.text, self.polls.has(&id));
        }
        let parts = |text: &str| {
            let found = mentions::of_message(self.conn, self.conversation_id, &row.content_id).unwrap_or_default();
            let special = mentions::special(text, &found, &links::find(text), &self.me, row.outgoing);
            formatting::blocks(text, &special)
        };
        let blocks = if row.system { Vec::new() } else { parts(&row.text) };
        let asked = || parts(polls::asks(&row.text));
        let poll = self.polls.view(&row.content_id, &row.sender_account, &self.me, asked).unwrap_or_default();
        let money = match &self.ledger {
            Some(ledger) if row.deleted_by == 0 => ledger.view(&row.content_id, &self.me),
            _ => None,
        };
        let preview = match &self.previews {
            Some(kept) if attachments.is_empty() && !row.system && poll.is_none() && money.is_none() => {
                previews::shown(&previews::links_in(&row.text), kept.get(&row.content_id))
            }
            _ => None,
        };
        let text = if row.system { self.names.fill(&row.text) } else { row.text };
        let thread_root = row.thread_root.map(hex::encode);
        let saved = saved::of(self.conn, self.conversation_id, &row.content_id).unwrap_or_default();
        MessageView {
            saved: saved.is_some(),
            remind_at_ms: saved.and_then(|note| note.remind_at),
            blocks,
            poll,
            money,
            also_in_chat: row.in_chat && thread_root.is_some(),
            thread_root,
            preview,
            vanish: self.vanish.contains(&row.content_id),
            forwarded: self.forwarded.contains(&row.content_id),
            silent: self.silent.contains(&row.content_id),
            pinned: self.pinned.contains(&row.content_id) && row.deleted_by == 0,
            via: self.via.get(&row.content_id).map(|what| match Via::try_from(*what) {
                Ok(Via::Claude) => "Claude".to_string(),
                // From a newer app, or a connector that didn't say.
                _ => "an assistant".to_string(),
            }),
            call: self.calls.get(&row.content_id).map(hex::encode),
            id: hex::encode(&row.content_id),
            thread: self.threads.remove(&row.content_id),
            attachments,
            sender: row.sender,
            outgoing: row.outgoing,
            system: row.system,
            text,
            sent_at_ms: row.sent_at,
            status,
            reply_to,
            edited: row.edited,
            deleted: row.deleted_by != 0,
            deleted_by_admin: row.deleted_by == deleted_by::ADMIN,
            disappeared: row.deleted_by == deleted_by::TIME,
            disappears_at_ms: row.goes_at,
            reactions,
            read_by,
        }
    }
}

/// One row of the message query.
struct Row {
    content_id: Vec<u8>,
    sender: String,
    outgoing: bool,
    system: bool,
    text: String,
    sent_at: i64,
    status: i64,
    reply_to: Option<ReplyPreview>,
    edited: bool,
    /// See `store::deleted_by`.
    deleted_by: i64,
    recipients: Option<i64>,
    sender_account: Vec<u8>,
    thread_root: Option<Vec<u8>>,
    in_chat: bool,
    goes_at: Option<i64>,
}

/// The threads in a conversation, by the content id of their first message.
fn thread_summaries(conn: &rusqlite::Connection, conversation_id: &[u8]) -> Result<HashMap<Vec<u8>, ThreadSummary>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT m.thread_root, m.sender_username, m.sent_at, m.thread_unread FROM messages m \
         WHERE m.conversation_id = ?1 AND m.thread_root IS NOT NULL ORDER BY {}",
        store::MESSAGE_ORDER_DESC
    ))?;
    let rows = stmt.query_map(params![conversation_id], |r| {
        Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)? != 0))
    })?;
    let mut threads: HashMap<Vec<u8>, ThreadSummary> = HashMap::new();
    for row in rows {
        let (root, sender, sent_at, unread) = row?;
        let thread = threads.entry(root).or_insert_with(|| ThreadSummary {
            reply_count: 0,
            unread_count: 0,
            last_reply_at_ms: sent_at,
            participants: Vec::new(),
        });
        thread.reply_count += 1;
        thread.unread_count += unread as u32;
        if thread.participants.len() < 3 && !thread.participants.contains(&sender) {
            thread.participants.push(sender);
        }
    }
    Ok(threads)
}

/// 30 digits identifying one person's key. Iterated hashing makes finding a
/// key with a matching number expensive.
fn fingerprint(public_key: &[u8], account_id: &[u8]) -> String {
    let mut hash = Sha512::new().chain_update([0u8, 1]).chain_update(public_key).chain_update(account_id).finalize();
    for _ in 0..5200 {
        hash = Sha512::new().chain_update(hash).chain_update(public_key).finalize();
    }
    hash[..30]
        .chunks(5)
        .map(|chunk| {
            let value = chunk.iter().fold(0u64, |acc, &b| (acc << 8) | u64::from(b));
            format!("{:05}", value % 100_000)
        })
        .collect()
}
