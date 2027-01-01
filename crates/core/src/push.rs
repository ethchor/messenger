//! Push notifications.
//!
//! The server pushes a device only to make its app fetch; a push carries
//! nothing. Here we:
//! - register where to push this device, and get back our wake token;
//! - share that token inside each of our groups (a `Wake` message), and keep
//!   the other members' tokens;
//! - name those tokens with messages worth a notification, so the server
//!   wakes the members' devices (see `engine::Client::flush`);
//! - hand the app the incoming messages to show notifications for.
//!
//! A new member gets everyone's token because members share theirs again
//! whenever someone joins.

use std::collections::{HashMap, HashSet};

use messenger_protocol::{
    api::{PostMessage, PushInfo, PushRegistration, PushTarget, OLD_MAX_WAKE_TOKENS},
    v1::{content::Body, Content, MemberIdentity, Wake},
    CONTENT_ID_LEN, WAKE_TOKEN_LEN,
};
use rusqlite::Connection;

use crate::outgoing::What;
use crate::{
    api::{PostResult, RequestSigner},
    client::{leaving, meta_key, queue_content, Client, Ctx},
    keys,
    mentions::{self, NotificationLevel},
    names::Names,
    polls,
    store::{self, conversation_kind, latest_only, ConversationRow},
    views::MessageNotification,
    Error, Result,
};

/// How long we go by what the server said it takes, in ms.
const MAX_WAKE_TTL_MS: u64 = 24 * 60 * 60 * 1000;

impl Client {
    /// Posts a message, with as many of its wake tokens as the server takes,
    /// the first ones. Only a post with more than any server takes makes us
    /// ask it, about once a day.
    pub(crate) fn post_and_wake(&self, mailbox: &[u8], mut post: PostMessage) -> Result<PostResult> {
        let many = post.wake.len() > OLD_MAX_WAKE_TOKENS as usize;
        if many {
            post.wake.truncate(self.max_wake_tokens()?);
        }
        // They come with the people it mentions first, which the server has
        // no business knowing.
        post.wake.sort();
        let result = self.api.post(mailbox, &post);
        if let (true, Err(Error::Server { status: 400, .. })) = (many, &result) {
            // It may be an older version again, which takes fewer: ask anew.
            store::meta_delete(&self.lock()?.conn, meta_key::MAX_WAKE_AT)?;
        }
        result
    }

    fn max_wake_tokens(&self) -> Result<usize> {
        let now = self.now().max(0) as u64;
        {
            let state = self.lock()?;
            let asked_at = store::meta_get_u64(&state.conn, meta_key::MAX_WAKE_AT)?;
            if asked_at > 0 && now.saturating_sub(asked_at) < MAX_WAKE_TTL_MS {
                return Ok(store::meta_get_u64(&state.conn, meta_key::MAX_WAKE)? as usize);
            }
        }
        let most = match self.api.server_info() {
            Ok(info) => info.max_wake_tokens,
            Err(e) => {
                log::info!("asking how many devices a post can wake failed: {e}");
                return Ok(OLD_MAX_WAKE_TOKENS as usize);
            }
        };
        let state = self.lock()?;
        store::meta_set_u64(&state.conn, meta_key::MAX_WAKE, most.into())?;
        store::meta_set_u64(&state.conn, meta_key::MAX_WAKE_AT, now)?;
        Ok(most as usize)
    }

    /// What the server can push to, and its VAPID key for Web Push
    /// (UnifiedPush) registrations.
    pub fn push_info(&self) -> Result<PushInfo> {
        self.api.push_info()
    }

    /// Where pushes for this device go now, if anywhere.
    pub fn push_target(&self) -> Result<Option<PushTarget>> {
        let state = self.lock()?;
        let Some(json) = store::meta_get(&state.conn, meta_key::PUSH_TARGET)? else { return Ok(None) };
        Ok(serde_json::from_slice(&json).ok())
    }

    /// Registers where to push this device (call it again whenever the
    /// platform hands out a new token or endpoint). The first registration
    /// shares our wake token with every conversation.
    pub fn set_push_target(&self, target: PushTarget) -> Result<()> {
        let (account, signer) = self.identity()?;
        let sign = |payload: &[u8]| keys::sign(&signer, payload);
        let request_signer =
            RequestSigner { account_id: &account.account_id, device_id: account.device_id(), sign: &sign };
        let registered = self.api.register_push(&PushRegistration { target: target.clone() }, &request_signer)?;
        let shared = self.with_tx(|ctx| {
            // A VoIP token only adds rings to the pushes the device gets.
            if !matches!(target, PushTarget::ApnsVoip { .. }) {
                store::meta_set(ctx.conn, meta_key::PUSH_TARGET, &serde_json::to_vec(&target)?)?;
            }
            if store::meta_get(ctx.conn, meta_key::WAKE_TOKEN)?.as_deref() == Some(registered.wake_token.as_slice()) {
                return Ok(false);
            }
            store::meta_set(ctx.conn, meta_key::WAKE_TOKEN, &registered.wake_token)?;
            share_everywhere(ctx, &registered.wake_token)?;
            Ok(true)
        })?;
        if shared {
            self.send_quietly(What::Everything);
        }
        Ok(())
    }

    /// Stops pushes to this device. The others are told to stop naming our
    /// wake token, which stops working anyway.
    pub fn clear_push_target(&self) -> Result<()> {
        let (account, signer) = self.identity()?;
        let sign = |payload: &[u8]| keys::sign(&signer, payload);
        self.api.delete_push(&RequestSigner {
            account_id: &account.account_id,
            device_id: account.device_id(),
            sign: &sign,
        })?;
        let told = self.with_tx(|ctx| {
            store::meta_delete(ctx.conn, meta_key::PUSH_TARGET)?;
            if store::meta_get(ctx.conn, meta_key::WAKE_TOKEN)?.is_none() {
                return Ok(false);
            }
            store::meta_delete(ctx.conn, meta_key::WAKE_TOKEN)?;
            share_everywhere(ctx, &[])?;
            Ok(true)
        })?;
        if told {
            self.send_quietly(What::Everything);
        }
        Ok(())
    }

    /// Incoming messages to show notifications for, oldest first: each one
    /// is handed out once. Messages already read in the app are skipped.
    pub fn take_notifications(&self, limit: u32) -> Result<Vec<MessageNotification>> {
        let mut rows = self.with_tx(|ctx| {
            // What each chat notifies for, if anything.
            let mut levels: HashMap<Vec<u8>, Option<NotificationLevel>> = HashMap::new();
            store::take_notifications(ctx.conn, limit, |chat, for_us| {
                let level = match levels.get(chat) {
                    Some(level) => *level,
                    None => {
                        let silent = store::silent_now(ctx.conn, chat, store::now_ms())?;
                        let level = if silent { None } else { Some(mentions::level(ctx.conn, chat)?) };
                        levels.insert(chat.to_vec(), level);
                        level
                    }
                };
                Ok(level.is_some_and(|level| for_us || level == NotificationLevel::All))
            })
        })?;
        let names;
        {
            let state = self.lock()?;
            names = Names::of(&state.conn)?;
            for row in rows.iter_mut() {
                // A message that is only files is named by them: "Photo". Of a
                // poll, what it asks.
                row.text = if row.text.is_empty() {
                    let files = store::attachments(&state.conn, &row.conversation_id, &row.content_id)?;
                    crate::media::summary(&files).unwrap_or_default()
                } else if polls::is_poll(&state.conn, &row.conversation_id, &row.content_id)? {
                    crate::formatting::plain(polls::asks(&row.text))
                } else {
                    crate::formatting::plain(&row.text)
                };
            }
        }
        Ok(rows
            .into_iter()
            .map(|row| {
                let group = row.conversation_kind == conversation_kind::GROUP;
                // A locked chat's notification says only that something came.
                if row.locked {
                    return MessageNotification {
                        message_id: hex::encode(&row.content_id),
                        conversation_id: hex::encode(&row.conversation_id),
                        title: "Qchat".into(),
                        is_group: false,
                        sender: String::new(),
                        sender_name: String::new(),
                        text: "New message".into(),
                        sent_at_ms: row.sent_at,
                        thread_root: None,
                    };
                }
                MessageNotification {
                    message_id: hex::encode(&row.content_id),
                    conversation_id: hex::encode(&row.conversation_id),
                    title: if group {
                        row.title
                    } else {
                        names.show(row.peer_username.as_ref().unwrap_or(&row.sender_username)).to_string()
                    },
                    is_group: group,
                    sender_name: names.show(&row.sender_username).to_string(),
                    sender: row.sender_username,
                    text: row.text,
                    sent_at_ms: row.sent_at,
                    thread_root: row.thread_root.map(hex::encode),
                }
            })
            .collect())
    }

    /// Of the messages an app shows notifications for, those still unread.
    /// The others' can go: they were read, here or on another of our
    /// devices, or deleted.
    pub fn still_unread(&self, message_ids: &[String]) -> Result<Vec<String>> {
        let ids: HashSet<Vec<u8>> = message_ids.iter().filter_map(|id| hex::decode(id).ok()).collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let state = self.lock()?;
        Ok(store::still_unread(&state.conn, &ids)?.into_iter().map(hex::encode).collect())
    }
}

fn share_everywhere(ctx: &Ctx<'_>, token: &[u8]) -> Result<()> {
    for conv in store::conversations(ctx.conn)? {
        if conv.active && !leaving(ctx.conn, &conv.id)? {
            queue_wake(ctx, &conv, token)?;
        }
    }
    Ok(())
}

/// Queues our wake token for a conversation (empty: "don't wake me"),
/// replacing one that hasn't gone out yet.
fn queue_wake(ctx: &Ctx<'_>, conv: &ConversationRow, token: &[u8]) -> Result<()> {
    store::delete_unsent_latest_only(ctx.conn, &conv.id, latest_only::WAKE)?;
    let content = Content {
        id: keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec(),
        sent_at_ms: store::now_ms() as u64,
        body: Some(Body::Wake(Wake { token: token.to_vec() })),
    };
    let row = queue_content(ctx, conv, &content, false)?;
    store::set_outbox_latest_only(ctx.conn, row, latest_only::WAKE)
}

/// Shares our wake token in a conversation, if we have one: when we join,
/// and when someone else joins.
pub(crate) fn share_wake_token(ctx: &Ctx<'_>, conv: &ConversationRow) -> Result<()> {
    match store::meta_get(ctx.conn, meta_key::WAKE_TOKEN)? {
        Some(token) => queue_wake(ctx, conv, &token),
        None => Ok(()),
    }
}

/// Applies a member's `Wake` message.
pub(crate) fn apply_wake(
    conn: &Connection,
    conv: &ConversationRow,
    sender: &MemberIdentity,
    wake: &Wake,
) -> Result<()> {
    if wake.token.len() == WAKE_TOKEN_LEN {
        store::set_wake_token(conn, &conv.id, &sender.account_id, &sender.device_id, &sender.username, &wake.token)
    } else {
        store::delete_wake_token(conn, &conv.id, &sender.account_id, &sender.device_id)
    }
}
