//! Outbox, sync and message processing.
//!
//! Ordering protocol (see docs/ARCHITECTURE.md):
//! - Each epoch of a group has its own mailbox (`mls::delivery_id`).
//! - Every post carries `prev_commit_seq`, the latest commit we know of in that
//!   mailbox. The server accepts it only if that matches, so at most one
//!   commit wins per epoch and nothing is accepted after it from members who
//!   haven't processed it.
//! - We merge our own commit only when we read it back from the mailbox, after
//!   everything ordered before it. A commit that loses the race is discarded
//!   and its operation retried in the next epoch.

use std::collections::BTreeSet;

use messenger_protocol::{
    api::{Cursor, Envelope, FetchRequest, MailboxBatch, MessageKind, PostMessage},
    padding,
    v1::{content::Body, group_meta::Kind, ChatRules, Content, GroupMeta, GroupPicture, MemberIdentity},
    CONTENT_ID_LEN, MAX_TEXT_BYTES,
};
use openmls::prelude::{
    LeafNodeIndex, MlsGroup, MlsMessageIn, ProcessedMessageContent, Proposal, Sender, StagedCommit,
};
use openmls_traits::OpenMlsProvider;
use prost::Message;
use rusqlite::Connection;
use tls_codec::{DeserializeBytes, Serialize as _};

use crate::{
    api::PostResult,
    back, calls,
    client::{
        is_one_emoji, leaving, meta_key, plain_emoji, privacy_settings, queue_leave, Client, Ctx, Invitee, Op,
        COMMIT_PROPOSALS_OP, LEAVE_OP, TYPING_TTL_MS,
    },
    connector, disappearing,
    error::mls,
    expenses, group_pictures, info,
    inviters::{self, Directory, NotTaken},
    judge, keys, later,
    location::apply_location,
    media::{self, MAX_ATTACHMENTS},
    mentions,
    mls::{self as group_ops, MemberInfo},
    names::{mark, mark_all},
    pins, polls, previews,
    profile::{self, apply_profile, share_profile},
    push::{apply_wake, share_wake_token},
    rules::{self, LastWord, RuleChange},
    saved,
    store::{self, conversation_kind, message_status, op_state, outbox_state, ConversationRow, NewMessage, OutboxRow},
    sync, vanish,
    views::SyncReport,
    Error, Result,
};

/// Give up on a group change after this many lost races.
const MAX_OP_ATTEMPTS: u32 = 8;
/// Fetch rounds per sync (each round can move groups to new mailboxes).
const MAX_ROUNDS: usize = 16;
/// Typing indicators older than this when they arrive are ignored.
const TYPING_MAX_AGE_MS: i64 = 30_000;
/// Most targets of one read receipt that are looked at.
const MAX_RECEIPT_TARGETS: usize = 1000;
/// How often a refused invitation is posted again before it waits for the
/// next sync.
const INVITATION_TRIES: usize = 3;

/// What processing one message changed, besides the conversation's position.
#[derive(Default)]
struct Effects {
    new_messages: u32,
    /// Something visible changed: a reaction, edit, delete or read receipt.
    changed: bool,
    /// (sender account, username, typing)
    typing: Option<(Vec<u8>, String, bool)>,
    /// Someone's shared location changed.
    location: bool,
    /// Someone's profile changed.
    profiles: bool,
}

impl Effects {
    fn new_messages(n: u32) -> Self {
        Self { new_messages: n, ..Self::default() }
    }

    fn changed() -> Self {
        Self { changed: true, ..Self::default() }
    }
}

/// Fails (or exits the process) at a named point, to test crash recovery.
/// Inside a transaction the error rolls it back; `Client::with_tx` then
/// latches the client as crashed (see `Client::note_fault`).
pub(crate) fn checkpoint(fault: Option<&str>, name: &str) -> Result<()> {
    #[cfg(feature = "fault-injection")]
    if std::env::var("MESSENGER_CRASH_AT").ok().as_deref() == Some(name) {
        eprintln!("MESSENGER_CRASH_AT={name}: exiting without cleanup");
        std::process::exit(86);
    }
    if fault == Some(name) {
        return Err(Error::InjectedFault(name.to_string()));
    }
    Ok(())
}

enum Step {
    Continue,
    /// The group moved to a new epoch (and mailbox), or we left it.
    Moved,
}

/// What became of something in the invitation inbox.
enum Invitation {
    Joined(Vec<u8>),
    /// It wasn't one, or it was no good.
    Passed,
    /// The server has to say first who has this username.
    Ask(String),
}

impl Client {
    /// Sends what's queued, fetches new messages and processes them. With
    /// `wait_ms > 0` the first fetch long-polls until something arrives.
    ///
    /// During a call it returns sooner, when the call needs something done:
    /// keep calling it.
    pub fn sync(&self, wait_ms: u32) -> Result<SyncReport> {
        let mut report = self.sync_once(wait_ms)?;
        report.updated_conversations.extend(self.take_lost_messages());
        report.updated_conversations.sort();
        report.updated_conversations.dedup();
        report.calls_changed = self.take_changed_calls()?;
        Ok(report)
    }

    /// A sync whose report the app won't see: changed calls, and chats that
    /// lost messages, wait for one it will.
    pub(crate) fn sync_once(&self, wait_ms: u32) -> Result<SyncReport> {
        self.let_due_messages_go();
        // The app hears of those right away.
        let wait_ms = if self.has_lost_messages() { 0 } else { wait_ms };
        if self.lock()?.is_connector() {
            return self.sync_connector(wait_ms);
        }
        let mut report = SyncReport::default();
        if let Err(e) = self.add_linked_devices() {
            log::warn!("adding a linked device to our chats failed, will retry: {e}");
        }
        self.ask_for_settings()?;
        self.speak_up_everywhere()?;
        self.tend_calls()?;
        self.retry_ops()?;
        self.flush()?;
        let mut wait = self.wait_for_later(self.wait_for_calls(wait_ms)?)?;
        let mut tended = false;
        for _ in 0..MAX_ROUNDS {
            let (intro, mut cursors) = self.cursors()?;
            let connectors = self.connector_mailboxes()?;
            cursors.extend(connectors.iter().map(|c| c.cursor.clone()));
            let devices = self.devices_mailbox()?;
            cursors.extend(devices.iter().map(|d| d.cursor.clone()));
            let response = self.api.fetch(&FetchRequest { cursors, wait_ms: wait })?;
            wait = 0;
            let news = !response.batches.is_empty();
            let mut again = false;
            for batch in response.batches {
                again |= batch.more;
                if batch.mailbox == intro {
                    // A new group's mailbox is fetched in the next round.
                    again |= self.process_intro(batch, &mut report)?;
                } else if let Some(from) = connectors.iter().find(|c| c.cursor.mailbox == batch.mailbox) {
                    self.hear_connector(from, &batch)?;
                } else if let Some(from) = devices.iter().find(|d| d.cursor.mailbox == batch.mailbox) {
                    self.hear_device(from, &batch)?;
                } else {
                    again |= self.process_mailbox(batch, &mut report)?;
                }
            }
            again |= self.process_held_invitations(&mut report)?;
            if news {
                self.with_tx(|ctx| store::release_conflicts(ctx.conn).map(|_| ()))?;
                self.tend_calls()?;
                self.retry_ops()?;
                // A commit we just posted (say, for someone leaving) comes
                // back in the next round, where we merge it.
                again |= self.flush()?;
            }
            // Only once we've caught up: a device that was away mustn't undo
            // what the others of ours decided meanwhile, nor send what they
            // have sent.
            if !again && !tended {
                tended = true;
                self.note_caught_up();
                match self.send_due() {
                    Ok(chats) => {
                        again = !chats.is_empty();
                        report.updated_conversations.extend(chats.iter().map(hex::encode));
                    }
                    Err(e) => log::warn!("sending what was due failed, will retry: {e}"),
                }
                if again {
                    self.flush()?;
                }
                let connectors = self.tend_connectors().unwrap_or_else(|e| {
                    log::warn!("seeing to our connectors failed, will retry: {e}");
                    false
                });
                let devices = self.tend_devices().unwrap_or_else(|e| {
                    log::warn!("bringing our devices back into chats failed, will retry: {e}");
                    false
                });
                if connectors || devices {
                    self.retry_ops()?;
                    self.flush()?;
                    again = true;
                }
            }
            if !again {
                break;
            }
        }
        self.confirm_deliveries();
        // While an account is being removed, its invitation keys must stay gone.
        let removing = store::meta_get(&self.lock()?.conn, meta_key::PENDING_REMOVAL)?.is_some();
        if !removing {
            if let Err(e) = self.top_up_key_packages(!report.joined_conversations.is_empty()) {
                log::warn!("key package top-up failed: {e}");
            }
        }
        if let Err(e) = self.purge_deleted() {
            log::warn!("finishing deleted chats: {e}");
        }
        // What arrived in chats merged into another moves over.
        match self.with_tx(|ctx| store::fold_merged(ctx.conn)) {
            Ok((changed, files)) => {
                media::remove_files(&files);
                report.updated_conversations.extend(changed.iter().map(hex::encode));
            }
            Err(e) => log::warn!("folding merged chats: {e}"),
        }
        self.with_tx(|ctx| store::catch_up_read(ctx.conn))?;
        if let Err(e) = self.tend_index() {
            log::warn!("putting messages in the search index: {e}");
        }
        report.pending_outbox = store::outbox_len(&self.lock()?.conn)?;
        report.unsent_media = store::unsent_media(&self.lock()?.conn)?.len() as u32;
        report.backup_due = self.backup_is_due()?;
        for list in [&mut report.updated_conversations, &mut report.typing_changed, &mut report.locations_changed] {
            list.sort();
            list.dedup();
        }
        Ok(report)
    }

    /// Records someone starting or stopping typing. Returns whether that
    /// changes what the app shows.
    fn note_typing(&self, conversation_id: &[u8], account: Vec<u8>, username: String, typing: bool) -> bool {
        let Ok(mut state) = self.typing.lock() else { return false };
        let key = (conversation_id.to_vec(), account);
        if typing {
            let expires = store::now_ms() + TYPING_TTL_MS;
            state.incoming.insert(key, (username, expires)).is_none()
        } else {
            state.incoming.remove(&key).is_some()
        }
    }

    /// The invitation inbox, and where we are in it, unless invitations wait,
    /// and in every chat.
    pub(crate) fn cursors(&self) -> Result<(Vec<u8>, Vec<Cursor>)> {
        let state = self.lock()?;
        let account = state.account.as_ref().ok_or(Error::NotRegistered)?;
        let mut cursors = Vec::new();
        if self.reads_invitations() {
            cursors.push(Cursor {
                mailbox: account.intro_inbox.clone(),
                after: store::meta_get_u64(&state.conn, meta_key::INTRO_CURSOR)?,
            });
        }
        // A chat this device fell behind in has nothing it could read.
        let behind = store::fell_behind_ids(&state.conn)?;
        for conv in store::conversations(&state.conn)?.into_iter().chain(store::call_groups(&state.conn)?) {
            if conv.active && !behind.contains(&conv.id) {
                cursors.push(Cursor { mailbox: conv.mailbox, after: conv.cursor });
            }
        }
        Ok((account.intro_inbox.clone(), cursors))
    }

    // ---- outbox ----

    /// Posts everything that is ready, until nothing more can be posted.
    /// Returns whether a commit of ours was accepted.
    pub(crate) fn flush(&self) -> Result<bool> {
        let mut committed = false;
        loop {
            self.encrypt_queued()?;
            let rows = store::outbox_in_state(&self.lock()?.conn, outbox_state::READY)?;
            if rows.is_empty() {
                return Ok(committed);
            }
            let mut accepted_any = false;
            for row in rows {
                let (Some(mailbox), Some(payload)) = (&row.mailbox, &row.payload) else { continue };
                let kind = MessageKind::from_i64(row.kind).ok_or_else(|| Error::Internal("bad outbox kind".into()))?;
                // Wake the others' devices for messages worth a notification.
                let mut wake = Vec::new();
                if row.notify {
                    let state = self.lock()?;
                    let me = state.account.as_ref().map(|a| a.account_id.as_slice()).unwrap_or_default();
                    wake = match &row.content_id {
                        _ if row.ring => store::ring_tokens(&state.conn, &row.conversation_id, me)?,
                        Some(content_id) => {
                            let quiet = rules::of(&state.conn, &row.conversation_id)?.known.quiet;
                            store::wake_tokens_for_message(&state.conn, &row.conversation_id, content_id, me, quiet)?
                        }
                        None => store::wake_tokens(&state.conn, &row.conversation_id)?,
                    };
                }
                let post = |prev_commit_seq| PostMessage {
                    client_msg_id: row.client_msg_id.clone(),
                    kind,
                    prev_commit_seq,
                    payload: payload.clone(),
                    wake: wake.clone(),
                    ring: row.ring,
                };
                let mut answer = self.post_and_wake(mailbox, post(row.prev_commit_seq))?;
                // An invitation has no place among commits. But anyone can
                // leave a commit where someone's invitations go, and a server
                // that isn't up to date then refuses all that don't name it.
                for _ in 0..INVITATION_TRIES {
                    match answer {
                        PostResult::Conflict(latest) if kind == MessageKind::Welcome => {
                            answer = self.post_and_wake(mailbox, post(latest))?;
                        }
                        _ => break,
                    }
                }
                match answer {
                    PostResult::Accepted(seq) => {
                        if kind == MessageKind::Commit {
                            self.checkpoint("commit-accepted")?;
                            committed = true;
                        }
                        self.with_tx(|ctx| on_accepted(ctx, row.id, seq))?;
                        accepted_any = true;
                    }
                    PostResult::Conflict(_) => self.with_tx(|ctx| on_conflict(ctx, row.id))?,
                }
            }
            if !accepted_any {
                return Ok(committed);
            }
        }
    }

    /// Encrypts queued application messages for groups with no commit in flight.
    fn encrypt_queued(&self) -> Result<()> {
        self.with_tx(|ctx| {
            // What to say in which chat about those that don't go, once each.
            let mut notices: BTreeSet<(Vec<u8>, &str)> = BTreeSet::new();
            for row in store::outbox_in_state(ctx.conn, outbox_state::QUEUED)? {
                let Some(conv) = store::conversation(ctx.conn, &row.conversation_id)? else {
                    store::delete_outbox(ctx.conn, row.id)?;
                    continue;
                };
                if !conv.active {
                    store::delete_outbox(ctx.conn, row.id)?;
                    if let Some(content_id) = &row.content_id {
                        store::set_message_status(ctx.conn, &conv.id, content_id, message_status::FAILED)?;
                    }
                    continue;
                }
                if store::pending_commit_row(ctx.conn, &conv.id)?.is_some() {
                    continue;
                }
                let mut group = group_ops::load_group(ctx.provider, &conv.id)?;
                // MLS takes no application messages while proposals wait for
                // a commit; ours go out once someone commits them.
                if group.pending_commit().is_some() || group.has_pending_proposals() {
                    continue;
                }
                let plaintext =
                    row.plaintext.as_deref().ok_or_else(|| Error::Internal("queued row without content".into()))?;
                let plaintext = match rules::last_word(ctx, &conv.id, plaintext)? {
                    LastWord::Goes(plaintext) => plaintext,
                    LastWord::Stays(notice) => {
                        store::delete_outbox(ctx.conn, row.id)?;
                        if let Some(content_id) = &row.content_id {
                            store::set_message_status(ctx.conn, &conv.id, content_id, message_status::FAILED)?;
                        }
                        notices.extend(notice.map(|notice| (conv.id, notice)));
                        continue;
                    }
                };
                let Some(plaintext) = expenses::last_word(ctx, &conv, &group, plaintext)? else {
                    store::delete_outbox(ctx.conn, row.id)?;
                    if let Some(content_id) = &row.content_id {
                        store::set_message_status(ctx.conn, &conv.id, content_id, message_status::FAILED)?;
                    }
                    notices.insert((conv.id, "Not sent: someone in this expense isn’t in the chat any more"));
                    continue;
                };
                let message = group.create_message(ctx.provider, ctx.signer, &plaintext).map_err(mls)?;
                let bytes = message.tls_serialize_detached().map_err(mls)?;
                store::set_outbox_ready(ctx.conn, row.id, &conv.mailbox, conv.epoch, conv.prev_commit_seq, &bytes)?;
                // Everyone else in this epoch gets it: those people (not
                // devices) have to read it for "read by everyone".
                if let Some(content_id) = &row.content_id {
                    let others = group_ops::people(&group).len().saturating_sub(1) as u32;
                    store::set_message_recipients(ctx.conn, &conv.id, content_id, others)?;
                    disappearing::sealed(ctx, &conv.id, content_id)?;
                    info::sealed(ctx, &conv.id, content_id, &group)?;
                }
            }
            for (chat, notice) in notices {
                system_message(ctx, &chat, None, notice, None)?;
            }
            Ok(())
        })
    }

    /// Turns pending group changes into commits, one per group at a time.
    pub(crate) fn retry_ops(&self) -> Result<()> {
        let ops = store::pending_ops(&self.lock()?.conn, self.now())?;
        for op in ops {
            let result = self.with_tx(|ctx| {
                // Re-read inside the transaction: another thread may have run it.
                let still_pending = store::pending_ops(ctx.conn, ctx.now)?.into_iter().any(|o| o.id == op.id);
                if !still_pending {
                    return Ok(());
                }
                let Some(conv) = store::conversation(ctx.conn, &op.conversation_id)? else {
                    return store::set_op_state(ctx.conn, op.id, op_state::FAILED);
                };
                if !conv.active {
                    return store::set_op_state(ctx.conn, op.id, op_state::FAILED);
                }
                if store::fell_behind(ctx.conn, &conv.id)? {
                    return Ok(()); // once this device is back in it
                }
                if store::pending_commit_row(ctx.conn, &conv.id)?.is_some() {
                    return Ok(()); // one commit in flight per group
                }
                let parsed: Op = serde_json::from_str(&op.op)?;
                // A connector sees out whoever asks to leave, as every
                // member does. It changes nothing else about a chat.
                if ctx.is_connector() && !matches!(parsed, Op::Leave | Op::CommitProposals | Op::Refresh) {
                    return store::set_op_state(ctx.conn, op.id, op_state::FAILED);
                }
                // While we're leaving we make no commits: they would carry our
                // own removal, which MLS doesn't allow.
                if !matches!(parsed, Op::Leave) && leaving(ctx.conn, &conv.id)? {
                    return store::set_op_state(ctx.conn, op.id, op_state::DONE);
                }
                // Leaving never gives up: it is proposed again in every epoch.
                // Nor does telling what this app knows.
                if op.attempts >= MAX_OP_ATTEMPTS && !matches!(parsed, Op::Leave | Op::Refresh) {
                    store::set_op_state(ctx.conn, op.id, op_state::FAILED)?;
                    let by_itself = match &parsed {
                        Op::Rules { change } => change.by_itself(),
                        // It asks again.
                        Op::LetBack { .. } => true,
                        _ => false,
                    };
                    if conv.kind == conversation_kind::CALL || by_itself {
                        return Ok(());
                    }
                    let text = "A group change kept conflicting with others and was dropped";
                    return system_message(ctx, &conv.id, None, text, None);
                }
                let mut group = group_ops::load_group(ctx.provider, &conv.id)?;
                if group.pending_commit().is_some() {
                    group.clear_pending_commit(ctx.provider.storage())?;
                }
                let members = group_ops::members(&group);
                if let Op::Leave = parsed {
                    return propose_leaving(ctx, &conv, &mut group, op.id);
                }
                let done = || store::set_op_state(ctx.conn, op.id, op_state::DONE);
                let regardless = ctx.fault == Some(rules::BREAK_THE_RULES);
                let mut change = group_ops::Change { regardless, ..Default::default() };
                let mut invitees = Vec::new();
                let new_rule;
                let old_keys = match &parsed {
                    Op::AddAgain { old_keys, .. } if !regardless => old_keys.clone(),
                    _ => BTreeSet::new(),
                };
                match parsed {
                    Op::Add { members: wanted } | Op::AddAgain { members: wanted, .. } => {
                        // Someone who's back with new keys takes the place of
                        // who they were: a phone they lost mustn't read on.
                        let (old, stay): (Vec<_>, Vec<_>) =
                            members.into_iter().partition(|m| old_keys.contains(&m.account_key()));
                        change.removes = old.iter().map(|m| m.index).collect();
                        // Each device is its own member: a new device of
                        // someone already here is still new. But if someone
                        // has come in with other keys since we asked, it's
                        // what we know that is old. (A call takes people as
                        // they are in its chat.)
                        let as_they_are = conv.kind == conversation_kind::CALL || regardless;
                        let is_newer = |w: &Invitee, m: &MemberInfo| {
                            !as_they_are && w.account_id != ctx.account.account_id && w.has_new_keys_since(m)
                        };
                        invitees = wanted;
                        invitees.retain(|w| !stay.iter().any(|m| m.signature_key == w.device_key() || is_newer(w, m)));
                        let crypto = ctx.provider.crypto_ref();
                        if judge::has_rules(group.extensions()) {
                            rules::leave_out(crypto, &stay, &mut invitees);
                        }
                        if invitees.is_empty() && change.removes.is_empty() {
                            return done();
                        }
                        change.adds = invitees.iter().map(|w| w.checked(crypto)).collect::<Result<_>>()?;
                    }
                    Op::LetBack { device, place } => {
                        let old = members.iter().find(|m| m.signature_key == device.device_key());
                        // Another of our devices did it, or this one was
                        // removed meanwhile.
                        if old.and_then(|m| back::place(&group, m.index)) != place
                            || !back::is_still_ours(ctx, device.device_key())?
                        {
                            return done();
                        }
                        let crypto = ctx.provider.crypto_ref();
                        change.removes = old.map(|m| m.index).into_iter().collect();
                        invitees = vec![device];
                        if judge::has_rules(group.extensions()) {
                            rules::leave_out(crypto, &members, &mut invitees);
                        }
                        if invitees.is_empty() {
                            return done();
                        }
                        change.adds = invitees.iter().map(|w| w.checked(crypto)).collect::<Result<_>>()?;
                    }
                    Op::Remove { account_ids } => {
                        let going = members.iter().filter(|m| account_ids.contains(&m.identity.account_id));
                        change.removes = going.map(|m| m.index).collect();
                        if change.removes.is_empty() {
                            return done();
                        }
                    }
                    Op::RemoveDevices { device_keys } => {
                        let own = group.own_leaf_index();
                        let going = members.iter().filter(|m| device_keys.contains(&m.signature_key));
                        change.removes = going.map(|m| m.index).filter(|index| *index != own).collect();
                        if change.removes.is_empty() {
                            return done();
                        }
                    }
                    // Someone else may have committed them already.
                    Op::CommitProposals => {}
                    Op::Rename { .. } | Op::Look { .. } | Op::RenewPhoto { .. } => {
                        change.details = changed_details(ctx, &conv, &group, parsed)?;
                        if change.details.is_none() {
                            return done();
                        }
                    }
                    Op::Rekey { epoch } => {
                        // Someone's commit changed them meanwhile.
                        if group.epoch().as_u64() != epoch {
                            return done();
                        }
                        change.renew = true;
                    }
                    Op::Rules { change: rule } => {
                        // The first rules need everyone in the chat to know
                        // them. That's those on their way out too, so they go
                        // first; and it has to hear that we do.
                        if !judge::has_rules(group.extensions()) {
                            if group.has_pending_proposals() {
                                return commit_proposals(ctx, &conv, &group, &[]);
                            }
                            if group_ops::is_outdated(ctx.provider, &group) {
                                return rules::speak_up_now(ctx, &conv);
                            }
                        }
                        // They may have left since.
                        if matches!(&rule, rules::RuleChange::Admin { account_id, .. }
                            if !members.iter().any(|m| m.identity.account_id == *account_id))
                        {
                            return done();
                        }
                        let now = rules::of(ctx.conn, &conv.id)?.known.pins;
                        let pins = pins::once(ctx, &conv.id, &now, &rule)?;
                        if rule.by_itself() {
                            // Should another change get in first.
                            store::delay_op(ctx.conn, op.id, rules::some_time_soon(ctx, &group)?)?;
                        }
                        new_rule = move |known: &mut ChatRules| match &pins {
                            Some(pins) => known.pins = pins.clone(),
                            None => rule.make(known, &ctx.account.account_id),
                        };
                        change.rules = Some(&new_rule);
                    }
                    Op::Refresh => {
                        if !group_ops::is_outdated(ctx.provider, &group) {
                            return done();
                        }
                        change.renew = true;
                        // Should another change get in first.
                        store::delay_op(ctx.conn, op.id, rules::some_time_soon(ctx, &group)?)?;
                    }
                    Op::Leave => unreachable!("handled above"),
                };
                let Some((commit, welcome)) = group_ops::commit(ctx.provider, ctx.signer, &mut group, change)? else {
                    return done();
                };
                let commit_id = store::insert_outbox(
                    ctx.conn,
                    &OutboxRow {
                        id: 0,
                        conversation_id: conv.id.clone(),
                        kind: MessageKind::Commit.as_i64(),
                        state: outbox_state::READY,
                        mailbox: Some(conv.mailbox.clone()),
                        client_msg_id: keys::random_bytes::<16>()?.to_vec(),
                        prev_commit_seq: conv.prev_commit_seq,
                        payload: Some(commit.tls_serialize_detached().map_err(mls)?),
                        plaintext: None,
                        content_id: None,
                        depends_on: None,
                        op_id: Some(op.id),
                        epoch: Some(conv.epoch),
                        seq: None,
                        ephemeral: false,
                        notify: false,
                        ring: false,
                    },
                )?;
                if let Some(welcome) = welcome {
                    let bytes = welcome.tls_serialize_detached().map_err(mls)?;
                    if conv.kind == conversation_kind::CALL {
                        calls::queue_welcomes(ctx, &conv, commit_id, &bytes, &invitees)?;
                        return store::bump_op(ctx.conn, op.id);
                    }
                    for invitee in invitees {
                        store::insert_outbox(
                            ctx.conn,
                            &OutboxRow {
                                id: 0,
                                conversation_id: conv.id.clone(),
                                kind: MessageKind::Welcome.as_i64(),
                                state: outbox_state::BLOCKED,
                                mailbox: Some(invitee.intro_inbox),
                                client_msg_id: keys::random_bytes::<16>()?.to_vec(),
                                prev_commit_seq: None,
                                payload: Some(bytes.clone()),
                                plaintext: None,
                                content_id: None,
                                depends_on: Some(commit_id),
                                op_id: None,
                                epoch: None,
                                seq: None,
                                ephemeral: false,
                                notify: false,
                                ring: false,
                            },
                        )?;
                    }
                }
                store::bump_op(ctx.conn, op.id)
            });
            match result {
                // The chat's rules don't allow it, or not any more.
                Err(Error::NotAllowed(why)) => self.with_tx(|ctx| turned_down(ctx, &op, &why))?,
                // The change can't be made in this group (say, a key package
                // that no longer validates). Drop it rather than block sync.
                Err(Error::Mls(e)) => {
                    log::warn!("dropping a group change that can't be made: {e}");
                    self.with_tx(|ctx| store::set_op_state(ctx.conn, op.id, op_state::FAILED))?;
                }
                other => other?,
            }
            self.checkpoint("commit-created")?;
        }
        Ok(())
    }

    // ---- inbound ----

    /// Joins groups from invitations. Returns true if it joined any.
    pub(crate) fn process_intro(&self, batch: MailboxBatch, report: &mut SyncReport) -> Result<bool> {
        // Invitations kept past the server's limit are gone: move past them,
        // or the same news would come back on every fetch.
        if let (true, Some(last)) = (batch.missed && batch.messages.is_empty(), batch.last_seq) {
            self.with_tx(|ctx| store::meta_set_u64(ctx.conn, meta_key::INTRO_CURSOR, last))?;
        }
        if batch.missed {
            log::warn!("invitations sent while this device was away were gone before it read them");
            self.with_tx(back::may_have_missed_chats)?;
        }
        let (joined, mut directory) = (report.joined_conversations.len(), Directory::default());
        for envelope in batch.messages {
            if !self.read_invitation(&mut directory, report, |ctx, dir| take_invitation(ctx, &envelope, dir))? {
                break; // it stays where it is, and so do those after it
            }
        }
        Ok(report.joined_conversations.len() > joined)
    }

    /// Joins groups from the invitations that waited for what's in the chat
    /// they're to. Returns true if it joined any.
    pub(crate) fn process_held_invitations(&self, report: &mut SyncReport) -> Result<bool> {
        if !self.holds_invitations()? || !self.reads_invitations() {
            return Ok(false);
        }
        let (joined, mut directory) = (report.joined_conversations.len(), Directory::default());
        for welcome in self.with_tx(inviters::release)? {
            let read = |ctx: &Ctx<'_>, dir: &Directory| {
                let outcome = accept(ctx, &welcome, dir)?;
                if !matches!(outcome, Invitation::Ask(_)) {
                    inviters::let_go(ctx, &welcome)?;
                }
                Ok(outcome)
            };
            if !self.read_invitation(&mut directory, report, read)? {
                break;
            }
        }
        Ok(report.joined_conversations.len() > joined)
    }

    /// Reads one invitation, asking the server who it's from if need be.
    /// False if it can't say now.
    fn read_invitation(
        &self,
        directory: &mut Directory,
        report: &mut SyncReport,
        read: impl Fn(&Ctx<'_>, &Directory) -> Result<Invitation>,
    ) -> Result<bool> {
        loop {
            match self.with_tx(|ctx| read(ctx, directory))? {
                Invitation::Joined(id) => {
                    report.joined_conversations.push(hex::encode(id));
                    return Ok(true);
                }
                Invitation::Passed => return Ok(true),
                Invitation::Ask(username) => {
                    if let Err(e) = self.look_up_inviter(&username, directory) {
                        log::warn!("can't tell yet who an invitation is from: {e}");
                        return Ok(false);
                    }
                }
            }
        }
    }

    /// Processes one mailbox's messages in order. Returns true if the group
    /// moved to a new epoch (so its next mailbox should be fetched).
    pub(crate) fn process_mailbox(&self, batch: MailboxBatch, report: &mut SyncReport) -> Result<bool> {
        if batch.missed {
            let outcome = self.with_tx(|ctx| {
                let Some(mut conv) = store::conversation_by_mailbox(ctx.conn, &batch.mailbox)? else {
                    return Ok(None);
                };
                if conv.kind == conversation_kind::CALL {
                    // Long over: calls last hours at most.
                    calls::lost_track(ctx, &conv.id)?;
                    return Ok(None);
                }
                Ok(Some((conv.id.clone(), note_missed(ctx, &mut conv, &batch)?)))
            })?;
            match outcome {
                None => return Ok(false),
                Some((id, fell_behind)) => {
                    report.updated_conversations.push(hex::encode(&id));
                    if fell_behind {
                        return Ok(false);
                    }
                }
            }
        }
        for envelope in batch.messages {
            let outcome = self.with_tx(|ctx| {
                let Some(mut conv) = store::conversation_by_mailbox(ctx.conn, &batch.mailbox)? else {
                    return Ok(None); // moved on already, or not ours
                };
                let call = conv.kind == conversation_kind::CALL;
                if envelope.seq <= conv.cursor {
                    return Ok(Some((Step::Continue, conv.id, Effects::default(), call)));
                }
                let (step, effects) = process_envelope(ctx, &mut conv, &envelope)?;
                Ok(Some((step, conv.id, effects, call)))
            })?;
            match outcome {
                None => return Ok(false),
                // A call's group is no chat; what changed is in `calls_changed`.
                Some((step, _, _, true)) => {
                    if let Step::Moved = step {
                        return Ok(true);
                    }
                }
                Some((step, id, effects, false)) => {
                    let hex_id = hex::encode(&id);
                    if effects.new_messages > 0 || effects.changed {
                        report.new_messages += effects.new_messages;
                        report.updated_conversations.push(hex_id.clone());
                    }
                    // Typing state lives in memory, so it changes only once
                    // the transaction has committed.
                    if let Some((account, username, typing)) = effects.typing {
                        if self.note_typing(&id, account, username, typing) {
                            report.typing_changed.push(hex_id.clone());
                        }
                    }
                    if effects.location {
                        report.locations_changed.push(hex_id.clone());
                    }
                    report.profiles_changed |= effects.profiles;
                    if let Step::Moved = step {
                        report.updated_conversations.push(hex_id);
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }
}

/// Messages after our cursor were gone before this device read them: the
/// server keeps them only so long. A mailbox is one epoch, ended by a
/// commit; if that commit was among them, this device can't follow the chat
/// any more (it has fallen behind). Otherwise only those messages are lost,
/// and it carries on. Returns whether it fell behind.
fn note_missed(ctx: &Ctx<'_>, conv: &mut ConversationRow, batch: &MailboxBatch) -> Result<bool> {
    expenses::may_lack(ctx.conn, &conv.id)?;
    let first = batch.messages.first().map(|m| m.seq);
    let missed_commit = batch.latest_commit_seq.is_some_and(|commit| {
        commit > conv.cursor
            && conv.prev_commit_seq.is_none_or(|seen| commit > seen)
            && first.is_none_or(|first| commit < first)
    });
    if conv.kind == conversation_kind::DEVICES {
        sync::fell_out_of_step(ctx, &conv.id)?;
    }
    if !ctx.is_connector() {
        back::may_have_missed_chats(ctx)?;
    }
    if missed_commit {
        store::set_fell_behind(ctx.conn, &conv.id, store::behind::AWAY)?;
        // A connector asks to be brought back in itself.
        if ctx.is_connector() {
            return Ok(true);
        }
        // What helps is for the app to say (`ConversationSummary::comes_back`):
        // that can change.
        let what = if conv.kind == conversation_kind::DIRECT { "chat" } else { "group" };
        let text =
            format!("This device was away too long and missed changes to this {what}, so it can't follow it any more.");
        system_message(ctx, &conv.id, None, &text, Some((conv.epoch, conv.cursor)))?;
        return Ok(true);
    }
    let up_to = first.map_or(batch.last_seq.unwrap_or(conv.cursor), |first| first - 1);
    if up_to > conv.cursor {
        system_message(
            ctx,
            &conv.id,
            None,
            "Some messages sent while this device was away were lost: the server keeps messages only so long.",
            Some((conv.epoch, up_to)),
        )?;
        conv.cursor = up_to;
        store::update_position(ctx.conn, conv)?;
    }
    Ok(false)
}

/// Runs `f` inside a SQLite savepoint, rolling back its writes on error.
pub(crate) fn savepoint<T, E: From<rusqlite::Error>>(
    conn: &Connection,
    f: impl FnOnce(&Connection) -> Result<T, E>,
) -> Result<T, E> {
    conn.execute_batch("SAVEPOINT step")?;
    match f(conn) {
        Ok(value) => {
            conn.execute_batch("RELEASE step")?;
            Ok(value)
        }
        Err(e) => {
            conn.execute_batch("ROLLBACK TO step; RELEASE step")?;
            Err(e)
        }
    }
}

fn on_accepted(ctx: &Ctx<'_>, row_id: i64, seq: u64) -> Result<()> {
    let Some(row) = store::outbox_row(ctx.conn, row_id)? else { return Ok(()) };
    if row.state != outbox_state::READY {
        return Ok(()); // handled by a concurrent flush
    }
    match MessageKind::from_i64(row.kind) {
        Some(MessageKind::Commit) => {
            store::set_outbox_accepted(ctx.conn, row.id, seq)?;
            store::release_dependents(ctx.conn, row.id)?;
        }
        Some(MessageKind::Application) => {
            store::set_outbox_accepted(ctx.conn, row.id, seq)?;
            if let Some(content_id) = &row.content_id {
                store::set_message_status(ctx.conn, &row.conversation_id, content_id, message_status::SENT)?;
                if let Some(epoch) = row.epoch {
                    store::set_message_position(ctx.conn, &row.conversation_id, content_id, epoch, seq)?;
                }
                disappearing::sent(ctx, &row.conversation_id, content_id)?;
                later::sent(ctx, content_id)?;
            }
        }
        // Kept until it comes back, so the echo isn't processed as someone
        // else's proposal.
        Some(MessageKind::Proposal) => store::set_outbox_accepted(ctx.conn, row.id, seq)?,
        _ => store::delete_outbox(ctx.conn, row.id)?,
    }
    Ok(())
}

fn on_conflict(ctx: &Ctx<'_>, row_id: i64) -> Result<()> {
    let Some(row) = store::outbox_row(ctx.conn, row_id)? else { return Ok(()) };
    if row.state != outbox_state::READY {
        return Ok(());
    }
    match MessageKind::from_i64(row.kind) {
        // A stale typing indicator is worthless.
        Some(MessageKind::Application) if row.ephemeral => store::delete_outbox(ctx.conn, row.id),
        Some(MessageKind::Application) => store::requeue_outbox(ctx.conn, row.id),
        Some(MessageKind::Commit) => lose_commit(ctx, &row),
        // A proposal belongs to its epoch: make a new one in the next.
        Some(MessageKind::Proposal) => {
            store::delete_outbox(ctx.conn, row.id)?;
            if let Some(op_id) = row.op_id {
                store::set_op_state(ctx.conn, op_id, op_state::PENDING)?;
            }
            Ok(())
        }
        // Someone would think they had invited them. The next sync tries again.
        Some(MessageKind::Welcome) => Ok(()),
        None => store::delete_outbox(ctx.conn, row.id),
    }
}

/// Posts a proposal to remove ourselves, for another member to commit. With
/// nobody left to commit it, we just stop.
fn propose_leaving(ctx: &Ctx<'_>, conv: &ConversationRow, group: &mut MlsGroup, op_id: i64) -> Result<()> {
    store::delete_proposals(ctx.conn, &conv.id)?;
    // Signing out just this device leaves our other devices in; anything
    // else takes the whole account out.
    let just_this_device = ctx.is_connector()
        || conv.kind == conversation_kind::CALL
        || store::meta_get(ctx.conn, meta_key::PENDING_REMOVAL)?.as_deref() == Some(b"device");
    let members = group_ops::members(group);
    let ours: Vec<_> = members
        .iter()
        .filter(|m| m.identity.account_id == ctx.account.account_id && m.signature_key != ctx.signer.public())
        .collect();
    // Leaving takes the whole account out: our other devices too, as
    // proposals the same member commits along with ours. The last device to
    // sign out takes our connectors with it: nobody would look after them.
    let with_us = if just_this_device && (ctx.is_connector() || ours.iter().any(|m| !m.is_connector())) {
        Vec::new()
    } else {
        ours
    };
    // Nobody else here to commit it.
    if members.len() == with_us.len() + 1 {
        store::set_op_state(ctx.conn, op_id, op_state::DONE)?;
        if conv.kind == conversation_kind::CALL {
            return calls::taken_out(ctx, &conv.id);
        }
        store::set_conversation_active(ctx.conn, &conv.id, false)?;
        return system_message(ctx, &conv.id, None, "You left", None);
    }
    let mut proposals = Vec::new();
    for member in with_us {
        let (proposal, _) = group.propose_remove_member(ctx.provider, ctx.signer, member.index).map_err(mls)?;
        proposals.push(proposal);
    }
    proposals.push(group.leave_group(ctx.provider, ctx.signer).map_err(mls)?);
    for proposal in proposals {
        store::insert_outbox(
            ctx.conn,
            &OutboxRow {
                id: 0,
                conversation_id: conv.id.clone(),
                kind: MessageKind::Proposal.as_i64(),
                state: outbox_state::READY,
                mailbox: Some(conv.mailbox.clone()),
                client_msg_id: keys::random_bytes::<16>()?.to_vec(),
                prev_commit_seq: conv.prev_commit_seq,
                payload: Some(proposal.tls_serialize_detached().map_err(mls)?),
                plaintext: None,
                content_id: None,
                depends_on: None,
                op_id: Some(op_id),
                epoch: Some(conv.epoch),
                seq: None,
                ephemeral: false,
                notify: false,
                ring: false,
            },
        )?;
    }
    store::bump_op(ctx.conn, op_id)
}

/// Queues seeing out those who asked to leave. During a call its members take
/// turns, after the device with the key `asked`.
fn commit_proposals(ctx: &Ctx<'_>, conv: &ConversationRow, group: &MlsGroup, asked: &[u8]) -> Result<()> {
    if store::has_open_op(ctx.conn, &conv.id, COMMIT_PROPOSALS_OP)? {
        return Ok(());
    }
    let op = store::insert_op(ctx.conn, &conv.id, COMMIT_PROPOSALS_OP)?;
    if conv.kind == conversation_kind::CALL {
        store::delay_op(ctx.conn, op, calls::our_turn(ctx, group, asked))?;
    }
    Ok(())
}

/// A chat's rules don't allow a change of ours: it's dropped, and if it's one
/// we asked for ourselves the chat says so.
fn turned_down(ctx: &Ctx<'_>, op: &store::OpRow, why: &str) -> Result<()> {
    log::warn!("dropping a change the chat's rules don't allow: {why}");
    store::set_op_state(ctx.conn, op.id, op_state::FAILED)?;
    let by_us = match serde_json::from_str(&op.op)? {
        // Our own new device, or Claude, comes in by itself.
        Op::Add { members } => members.iter().any(|m| m.account_id != ctx.account.account_id),
        // A chat that carries on without the timer it had. Nobody asked for
        // that, so all the more reason to say it.
        Op::Rules { change: RuleChange::Timer { instead_of: None, .. } } => {
            let text = format!("Messages don’t disappear here any more: {why}");
            return system_message(ctx, &op.conversation_id, None, &text, None);
        }
        Op::Rules { change } => !change.by_itself(),
        Op::AddAgain { .. } | Op::Remove { .. } | Op::Rename { .. } | Op::Look { .. } => true,
        _ => false,
    };
    if by_us {
        system_message(ctx, &op.conversation_id, None, &format!("That didn’t work: {why}"), None)?;
    }
    Ok(())
}

/// Members a commit removes because they asked to leave (self-removal
/// proposals), as opposed to being removed by someone else.
fn leavers(group: &MlsGroup, staged: &StagedCommit) -> Vec<String> {
    let members = group_ops::members(group);
    let mut names: Vec<String> = staged
        .remove_proposals()
        .filter_map(|p| match p.sender() {
            Sender::Member(index) if same_account(&members, *index, p.remove_proposal().removed()) => {
                members.iter().find(|m| m.index == p.remove_proposal().removed()).map(|m| m.identity.username.clone())
            }
            _ => None,
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Whether two leaves are devices of one account: a device removing its
/// account's other devices is that account leaving.
fn same_account(members: &[group_ops::MemberInfo], a: LeafNodeIndex, b: LeafNodeIndex) -> bool {
    let account = |i| members.iter().find(|m| m.index == i).map(|m| &m.identity.account_id);
    matches!((account(a), account(b)), (Some(x), Some(y)) if x == y)
}

/// Our commit lost the race (or the server refused it): drop it and retry
/// its operation once we've caught up.
fn lose_commit(ctx: &Ctx<'_>, row: &OutboxRow) -> Result<()> {
    let mut group = group_ops::load_group(ctx.provider, &row.conversation_id)?;
    group.clear_pending_commit(ctx.provider.storage())?;
    store::discard_commit(ctx.conn, row.id)?;
    if let Some(op_id) = row.op_id {
        store::set_op_state(ctx.conn, op_id, op_state::PENDING)?;
    }
    Ok(())
}

/// A 1:1 chat started again by the other person because their device fell
/// behind in `replaced`: that one is over, here too, and folds into this one.
fn merge_replaced(ctx: &Ctx<'_>, peer: &str, meta: &GroupMeta, into: &[u8]) -> Result<()> {
    let Some(old) = store::conversation(ctx.conn, &meta.replaces)? else { return Ok(()) };
    let same_person = old.kind == conversation_kind::DIRECT && old.peer_username.as_deref() == Some(peer);
    if !same_person || old.id == into || store::resolve_merged(ctx.conn, &old.id)? != old.id {
        return Ok(());
    }
    if store::conversation_prefs(ctx.conn, &old.id)?.hidden {
        // Deleted here, and only waiting for someone to take us out: nothing
        // in it comes back.
        return store::end_conversation_locally(ctx.conn, &old.id);
    }
    let same_key = store::conversation_extras(ctx.conn, into)?.1.is_none();
    let goes_on = same_key && !meta.was_ended;
    connector::chat_moved(ctx, &old.id, into, goes_on)?;
    disappearing::go_along(ctx, &old.id, into, false)?;
    if goes_on {
        pins::go_along(ctx, &old.id, into)?;
    }
    store::set_merged_into(ctx.conn, &old.id, into)?;
    store::move_unsent(ctx.conn, &old.id, into)?;
    // Nobody could finish taking us out of it, with their device gone from
    // it: it ends here, and the sweep folds it in.
    store::end_conversation_locally(ctx.conn, &old.id)?;
    store::fold_merged(ctx.conn)?;
    Ok(())
}

/// How far apart two 1:1 chats can have been made by people who started one at
/// once, with clocks that aren't quite right.
const AT_ONCE_MS: i64 = 24 * 60 * 60 * 1000;

/// Two 1:1 chats going with one person. The newer one goes on: whoever made
/// it had none they could use. They may never have heard of the older one,
/// when the invitation was gone by the time they opened the app, and would
/// see nothing of what's said there.
///
/// Or both started one at the same moment, before either saw the other's (or
/// two of one person's devices did): then every device keeps the one with the
/// smaller id. Either way they all agree without asking anyone.
///
/// The others are merged into it, what's in them moving over now and as it
/// arrives, and left; they go once they've ended. One that this device can't
/// follow any more isn't kept: most likely that has ended, or was started
/// again. If not, our other devices let it back in.
///
/// Unless the other person has new keys, as on a new phone after losing the
/// old one. Only the chats made with those reach them, `joined` first of all,
/// so one of those is kept, and the ones from before end here at once: the
/// old phone is still in them, in whoever's hands.
fn merge_duplicate_directs(ctx: &Ctx<'_>, peer: &str, joined: &[u8]) -> Result<()> {
    let mut chats = store::unmerged_directs_with(ctx.conn, peer)?;
    // One already being left (deleted) is going anyway.
    let mut going = Vec::new();
    for chat in &chats {
        if leaving(ctx.conn, &chat.id)? {
            going.push(chat.id.clone());
        }
    }
    chats.retain(|chat| !going.contains(&chat.id));
    if chats.len() < 2 {
        return Ok(());
    }
    let their_key = |group: &MlsGroup| {
        let members = group_ops::members(group);
        members.iter().find(|m| m.identity.account_id != ctx.account.account_id).map(|m| m.account_key())
    };
    let current = their_key(&group_ops::load_group(ctx.provider, joined)?);
    let behind = store::fell_behind_ids(ctx.conn)?;
    let (mut with_it, mut before, mut made_at) = (Vec::new(), Vec::new(), Vec::new());
    for chat in chats {
        let group = group_ops::load_group(ctx.provider, &chat.id)?;
        // They aren't in one we're only just starting, which is for the keys
        // they have now.
        if their_key(&group).is_some_and(|key| Some(key) != current) {
            before.push(chat);
            continue;
        }
        if !behind.contains(&chat.id) {
            let said = group_ops::group_meta(&group).made_at_ms;
            made_at.push((with_it.len(), if said > 0 { said } else { chat.created_at }));
        }
        with_it.push(chat);
    }
    let Some(newest) = made_at.iter().map(|(_, at)| *at).max() else { return Ok(()) };
    let Some((keep, _)) = made_at.into_iter().find(|(_, at)| newest.saturating_sub(*at) <= AT_ONCE_MS) else {
        return Ok(());
    };
    let keep = with_it.remove(keep);
    for old in &before {
        // Nor does Claude go along to someone who may be another.
        connector::chat_moved(ctx, &old.id, &keep.id, false)?;
        disappearing::go_along(ctx, &old.id, &keep.id, false)?;
        store::set_merged_into(ctx.conn, &old.id, &keep.id)?;
        // What wasn't sent yet was written for the old keys, so it doesn't go
        // to the new ones by itself: it shows as not sent.
        store::end_conversation_locally(ctx.conn, &old.id)?;
    }
    for other in with_it {
        connector::chat_moved(ctx, &other.id, &keep.id, true)?;
        disappearing::go_along(ctx, &other.id, &keep.id, false)?;
        pins::go_along(ctx, &other.id, &keep.id)?;
        store::set_merged_into(ctx.conn, &other.id, &keep.id)?;
        store::move_unsent(ctx.conn, &other.id, &keep.id)?;
        if behind.contains(&other.id) {
            // It can't be left from here. The others of our devices, if there
            // are any, leave it for all of us.
            store::end_conversation_locally(ctx.conn, &other.id)?;
        } else {
            queue_leave(ctx, &other)?;
        }
    }
    store::fold_merged(ctx.conn)?;
    Ok(())
}

/// Takes one thing out of the invitation inbox.
fn take_invitation(ctx: &Ctx<'_>, envelope: &Envelope, directory: &Directory) -> Result<Invitation> {
    if envelope.seq <= store::meta_get_u64(ctx.conn, meta_key::INTRO_CURSOR)? {
        return Ok(Invitation::Passed);
    }
    let mut outcome = Invitation::Passed;
    if envelope.kind == MessageKind::Welcome {
        outcome = accept(ctx, &envelope.payload, directory)?;
        if matches!(outcome, Invitation::Ask(_)) {
            return Ok(outcome);
        }
    }
    store::meta_set_u64(ctx.conn, meta_key::INTRO_CURSOR, envelope.seq)?;
    Ok(outcome)
}

/// Joins the group an invitation is to, if it's any good.
fn accept(ctx: &Ctx<'_>, welcome: &[u8], directory: &Directory) -> Result<Invitation> {
    match savepoint(ctx.conn, |conn| join_from_welcome(ctx, conn, welcome, directory)) {
        Ok(id) => return Ok(Invitation::Joined(id)),
        Err(NotTaken::Ask(who)) => return Ok(Invitation::Ask(who.identity.username)),
        Err(NotTaken::Later { chat, epoch }) => inviters::hold(ctx, &chat, epoch, welcome)?,
        // Not the invitation's fault: it's tried again.
        Err(NotTaken::Refused(e @ Error::Storage(_))) => return Err(e),
        Err(NotTaken::Refused(e)) => log::warn!("ignoring invitation: {e}"),
    }
    Ok(Invitation::Passed)
}

fn join_from_welcome(
    ctx: &Ctx<'_>,
    conn: &Connection,
    payload: &[u8],
    directory: &Directory,
) -> Result<Vec<u8>, NotTaken> {
    let refused = |why: &str| Err(Error::Mls(why.into()).into());
    // It may be to a group we already have: whether that one may be replaced
    // is decided below, before anything is stored.
    let staged = group_ops::open_invitation(ctx.provider, payload)?;
    let members = group_ops::members_to_be(&staged);
    let Some(inviter) = members.iter().find(|m| m.index == staged.welcome_sender_index()) else {
        return refused("an invitation from nobody");
    };
    // Connectors bring nobody in.
    if inviter.is_connector() {
        return refused("an invitation from a connector");
    }
    let is_ours = |m: &MemberInfo| ctx.is_ours(&m.identity, &m.signature_key);
    let ours = is_ours(inviter);
    let id = staged.group_context().group_id().as_slice().to_vec();
    if ctx.is_connector() {
        connector::check_invitation(ctx, &id, ours)?;
    }
    // A chat that came across with this device's history is listed already,
    // without its group: this is it. One we were in before, and were taken
    // out of, left, or fell behind in, starts afresh and carries on.
    let previous = store::conversation(conn, &id)?;
    let placeholder = previous.as_ref().is_some_and(ConversationRow::not_joined_yet);
    let behind = store::how_behind(conn, &id)?;
    let rejoining = match &previous {
        Some(_) if placeholder => false,
        Some(p) if !p.active || behind.is_some() => true,
        Some(p) if staged.group_context().epoch().as_u64() > p.epoch => {
            return Err(NotTaken::Later { chat: id, epoch: staged.group_context().epoch().as_u64() });
        }
        Some(_) => return refused("already in this group"),
        None => false,
    };
    // A 1:1 chat that was started again, or merged into another: whoever asks
    // us back into the old one didn't know yet. Unless that other is over too.
    let gone_on = store::gone_on_as(conn, &id)?;
    if gone_on != id && store::conversation(conn, &gone_on)?.is_some_and(|c| c.active) {
        return refused("a chat that has gone on as another");
    }
    if rejoining {
        if let Ok(mut old) = group_ops::load_group(ctx.provider, &id) {
            old.delete(ctx.provider.storage())?;
        }
        store::clear_group_state(conn, &id)?;
    }
    let group = staged.into_group(ctx.provider)?;
    if group.ciphersuite() != keys::CIPHERSUITE {
        return refused("group uses another ciphersuite");
    }
    // Every device in it must be vouched for by its account key.
    group_ops::check_members(&group)?;
    judge::check_chat(&group).map_err(|why| Error::Mls(format!("a chat against its own rules: {why}")))?;
    let meta = group_ops::group_meta(&group);
    let people = group_ops::people(&group);
    let direct = meta.kind == Kind::Direct as i32;
    let devices = meta.kind == Kind::Devices as i32;
    // A call's group is joined from the chat it's in (see calls.rs).
    if meta.kind == Kind::Call as i32 {
        return refused("an invitation to a call outside its chat");
    }
    // Everyone in a 1:1 chat who isn't us is one person, under one name.
    let peer = members.iter().find(|m| !is_ours(m));
    let one_person = |peer: &MemberInfo| members.iter().all(|m| is_ours(m) || m.is_same_person(peer));
    if direct && (people.len() != 2 || !peer.is_some_and(one_person)) {
        return refused("a 1:1 chat must have two people");
    }
    // Our devices' group is ours alone, and tells this device what to do:
    // each of them must be vouched for by our account key.
    if devices && (ctx.is_connector() || !members.iter().all(|m| ctx.is_our_device(&m.identity, &m.signature_key))) {
        return refused("a device group with someone else in it");
    }
    // Anyone can write any name into an invitation.
    if !ours {
        directory.check(ctx, inviter)?;
    }
    let now = store::now_ms();
    let conv = ConversationRow {
        id: id.clone(),
        kind: if devices {
            conversation_kind::DEVICES
        } else if direct {
            conversation_kind::DIRECT
        } else {
            conversation_kind::GROUP
        },
        title: meta.title.chars().take(128).collect(),
        peer_username: peer.filter(|_| direct).map(|p| p.identity.username.clone()),
        mailbox: group_ops::delivery_id(ctx.provider, &group)?,
        cursor: 0,
        prev_commit_seq: None,
        epoch: group.epoch().as_u64(),
        member_count: people.len() as u32,
        active: true,
        unread: previous.as_ref().map_or(0, |p| p.unread),
        created_at: previous.as_ref().map_or(now, |p| p.created_at),
        updated_at: now,
    };
    if previous.is_some() {
        store::rejoin_conversation(conn, &conv)?;
        let here: Vec<Vec<u8>> = people.iter().map(|m| m.identity.account_id.clone()).collect();
        store::keep_wake_tokens_of(conn, &id, &here)?;
    } else {
        store::insert_conversation(conn, &conv)?;
    }
    if conv.kind == conversation_kind::GROUP {
        store::set_conversation_meta(conn, &id, &conv.title, &meta.colour)?;
        group_pictures::keep(conn, &id, &meta)?;
    }
    rules::keep(conn, &id, &group)?;
    expenses::may_lack(conn, &id)?;
    // The keys we were added with may be from before an update.
    rules::speak_up(ctx, &conv)?;
    note_peer_key(ctx, &conv, &group)?;
    // A connector is where one of our devices put it, and says nothing.
    if ctx.is_connector() {
        connector::joined(ctx, &conv, rejoining)?;
        return Ok(id);
    }
    back::came_in(ctx, &group)?;
    connector::note_leaves(ctx, &conv, &members)?;
    // Someone we had a chat with that ended starts a new one: it carries on
    // from the old one.
    if let (true, Some(peer)) = (direct, conv.peer_username.as_deref()) {
        disappearing::carry_on(ctx, peer, &id, false)?;
        if !meta.replaces.is_empty() {
            merge_replaced(ctx, peer, &meta, &id)?;
        }
        merge_duplicate_directs(ctx, peer, &id)?;
    }
    // So the others can wake us for their messages, and see our avatar.
    share_wake_token(ctx, &conv)?;
    share_profile(ctx, &conv)?;
    calls::share_abilities(ctx, &conv)?;
    if devices || placeholder {
        return Ok(id);
    }
    let place = Some((group.epoch().as_u64(), 0));
    // Brought in by another of our own devices: we started it, unless the
    // chat was already going (its creation is epoch 1), which means this
    // device was just linked and joins quietly, or that it's back.
    if ours && group.epoch().as_u64() > 1 {
        // One that was only given a new place has read all there was up to it.
        let nothing_missed =
            behind == Some(store::behind::REPLACED) && previous.is_some_and(|p| p.epoch + 1 == group.epoch().as_u64());
        if behind.is_some() && !nothing_missed {
            let what = if direct { "chat" } else { "group" };
            let text = format!("This device is back in this {what}. What was said while it was away isn't on it.");
            system_message(ctx, &id, None, &text, place)?;
        }
        return Ok(id);
    }
    let who = who(ours, Some(&inviter.identity));
    let text = match (direct, ours) {
        (true, _) => format!("{who} started this chat"),
        (false, true) => "You made this group".to_string(),
        (false, false) if rejoining => format!("{who} added you again"),
        (false, false) => format!("{who} added you"),
    };
    system_message(ctx, &id, Some(&inviter.identity), &text, place)?;
    // Good to know before writing the first word.
    let timer = disappearing::timer_of(&rules::of(conn, &id)?.known);
    if timer != 0 {
        let text = format!("Messages here disappear after {}", disappearing::timer_words(timer));
        system_message(ctx, &id, None, &text, place)?;
    }
    // Being added to a group counts as unread; a new 1:1 chat only once its
    // first message arrives.
    store::touch_conversation(conn, &id, if direct { 0 } else { 1 })?;
    Ok(id)
}

/// Handles one message from a group mailbox. Returns how processing should
/// continue and what it changed.
fn process_envelope(
    ctx: &Ctx<'_>,
    conv: &mut ConversationRow,
    envelope: &messenger_protocol::api::Envelope,
) -> Result<(Step, Effects)> {
    // Our own message coming back.
    if let Some(own) = store::own_outbox_row(ctx.conn, &conv.mailbox, &envelope.client_msg_id)? {
        if own.kind == MessageKind::Commit.as_i64() {
            let mut group = group_ops::load_group(ctx.provider, &conv.id)?;
            let before = group_ops::member_names(&group);
            let left = group.pending_commit().map(|staged| leavers(&group, staged)).unwrap_or_default();
            let let_in = group.pending_commit().map(|staged| LetIn::by(ctx, &group, staged)).unwrap_or_default();
            group.merge_pending_commit(ctx.provider)?;
            checkpoint(ctx.fault, "commit-merge")?;
            store::delete_outbox(ctx.conn, own.id)?;
            if let Some(op_id) = own.op_id {
                store::set_op_state(ctx.conn, op_id, op_state::DONE)?;
            }
            let me = MemberIdentity {
                account_id: ctx.account.account_id.clone(),
                username: ctx.account.username.clone(),
                ..MemberIdentity::default()
            };
            enter_new_epoch(ctx, conv, &group, (&before, &let_in), &left, Some((&me, true)), envelope.seq)?;
            tell_whom_we_let_in(ctx, conv, &let_in)?;
            return Ok((Step::Moved, Effects::default()));
        }
        store::delete_outbox(ctx.conn, own.id)?;
        calls::own_message_back(ctx, conv, &own)?;
        if let Some(content_id) = &own.content_id {
            store::set_message_status(ctx.conn, &conv.id, content_id, message_status::SENT)?;
            store::set_message_position(ctx.conn, &conv.id, content_id, conv.epoch, envelope.seq)?;
            disappearing::sent(ctx, &conv.id, content_id)?;
            later::sent(ctx, content_id)?;
        }
        conv.cursor = envelope.seq;
        store::update_position(ctx.conn, conv)?;
        return Ok((Step::Continue, Effects::default()));
    }

    let processed = savepoint(ctx.conn, |_| {
        let message = MlsMessageIn::tls_deserialize_exact_bytes(&envelope.payload).map_err(mls)?;
        let protocol = message.try_into_protocol_message().map_err(mls)?;
        let mut group = group_ops::load_group(ctx.provider, &conv.id)?;
        let processed = group.process_message(ctx.provider, protocol)?;
        let sender = keys::identity_of(processed.credential());
        let sent_by = processed.sender().clone();
        let sender_key = match &sent_by {
            Sender::Member(index) => group.member_at(*index).map(|m| m.signature_key).unwrap_or_default(),
            _ => Vec::new(),
        };
        match processed.into_content() {
            ProcessedMessageContent::ApplicationMessage(app) => {
                let sender = sender.ok_or_else(|| Error::Mls("sender has no identity".into()))?;
                let effects = apply_content(ctx, conv, (&sender, &sender_key), &app.into_bytes(), envelope.seq)?;
                Ok((Step::Continue, effects))
            }
            ProcessedMessageContent::StagedCommitMessage(staged) => {
                judge::check(&group, &sent_by, &staged)
                    .map_err(|why| Error::Mls(format!("a change against the chat's rules: {why}")))?;
                // A commit from someone else won this epoch; ours (if any) lost.
                if let Some(row) = store::pending_commit_row(ctx.conn, &conv.id)? {
                    group.clear_pending_commit(ctx.provider.storage())?;
                    store::discard_commit(ctx.conn, row.id)?;
                    if let Some(op_id) = row.op_id {
                        store::set_op_state(ctx.conn, op_id, op_state::PENDING)?;
                    }
                }
                let before = group_ops::member_names(&group);
                let let_in = LetIn::by(ctx, &group, &staged);
                let left = leavers(&group, &staged);
                let removed = staged.self_removed();
                // Another of our devices left (or took this one out).
                let by_us = removed && {
                    let members = group_ops::members(&group);
                    let own = group.own_leaf_index();
                    staged.remove_proposals().any(|p| match p.sender() {
                        Sender::Member(index) => {
                            p.remove_proposal().removed() == own && same_account(&members, *index, own)
                        }
                        _ => false,
                    })
                };
                group.merge_staged_commit(ctx.provider, *staged)?;
                if removed && conv.kind == conversation_kind::CALL {
                    calls::taken_out(ctx, &conv.id)?;
                    return Ok((Step::Moved, Effects::default()));
                }
                // Taken out and let in again at once: another of our devices
                // thought this one had fallen behind. The invitation to its
                // new place is on its way.
                if removed && let_in.this_device {
                    if conv.kind == conversation_kind::DEVICES {
                        sync::fell_out_of_step(ctx, &conv.id)?;
                    }
                    store::set_fell_behind(ctx.conn, &conv.id, store::behind::REPLACED)?;
                    return Ok((Step::Moved, Effects::changed()));
                }
                if removed {
                    conv.active = false;
                    conv.cursor = envelope.seq;
                    store::update_position(ctx.conn, conv)?;
                    store::delete_proposals(ctx.conn, &conv.id)?;
                    store::delete_conversation_locations(ctx.conn, &conv.id)?;
                    store::delete_conversation_wake_tokens(ctx.conn, &conv.id)?;
                    // Did we ask for this?
                    let asked = store::move_ops(
                        ctx.conn,
                        &conv.id,
                        LEAVE_OP,
                        &[op_state::PENDING, op_state::COMMITTED],
                        op_state::DONE,
                    )? > 0;
                    // Our devices took this connector out; they say the rest.
                    if ctx.is_connector() {
                        return Ok((Step::Moved, Effects::changed()));
                    }
                    let position = Some((conv.epoch, envelope.seq));
                    if asked || by_us {
                        system_message(ctx, &conv.id, None, "You left", position)?;
                        return Ok((Step::Moved, Effects::changed()));
                    }
                    let who = who(false, sender.as_ref());
                    system_message(ctx, &conv.id, sender.as_ref(), &format!("{who} removed you"), position)?;
                    store::touch_conversation(ctx.conn, &conv.id, 1)?;
                    return Ok((Step::Moved, Effects::new_messages(1)));
                }
                let actor = sender.as_ref().map(|s| (s, ctx.is_ours(s, &sender_key)));
                enter_new_epoch(ctx, conv, &group, (&before, &let_in), &left, actor, envelope.seq)?;
                Ok((Step::Moved, Effects::default()))
            }
            ProcessedMessageContent::ProposalMessage(queued) => {
                // The only proposals we act on: members asking to leave. Any
                // of us commits them; storing them holds back our own
                // messages until that commit lands, which is immediate.
                let wants_out = match (queued.proposal(), queued.sender()) {
                    (Proposal::Remove(remove), Sender::Member(asks)) => judge::keeps(&group, *asks, remove.removed()),
                    _ => false,
                };
                if wants_out {
                    group.store_pending_proposal(ctx.provider.storage(), *queued)?;
                    commit_proposals(ctx, conv, &group, &sender_key)?;
                }
                Ok((Step::Continue, Effects::default()))
            }
            ProcessedMessageContent::ExternalJoinProposalMessage(_)
            | ProcessedMessageContent::OwnPendingCommit
            | ProcessedMessageContent::OwnPrivateMessage => Ok((Step::Continue, Effects::default())),
        }
    });

    match processed {
        Ok((Step::Moved, effects)) => Ok((Step::Moved, effects)),
        Ok((Step::Continue, effects)) => {
            conv.cursor = envelope.seq;
            store::update_position(ctx.conn, conv)?;
            Ok((Step::Continue, effects))
        }
        // Only protocol-level failures are skipped; storage and other local
        // errors abort the transaction so the message is retried.
        Err(Error::Mls(e)) => {
            // Undecryptable or invalid. Every honest member skips the same
            // message; a skipped commit still counts for the ordering rule.
            log::warn!("skipping message {} in a group: {e}", envelope.seq);
            if envelope.kind == MessageKind::Commit {
                conv.prev_commit_seq = Some(envelope.seq);
            }
            conv.cursor = envelope.seq;
            store::update_position(ctx.conn, conv)?;
            Ok((Step::Continue, Effects::default()))
        }
        Err(e) => Err(e),
    }
}

/// Who a commit lets in: someone new, another device of someone who's there,
/// or one in place of its old self.
#[derive(Default)]
struct LetIn {
    anyone: bool,
    /// Not just connectors.
    a_device: bool,
    this_device: bool,
    /// One that was in the chat before.
    again: bool,
    /// People who come in with new keys, in place of who they were.
    renewed: BTreeSet<String>,
    /// And the keys of the devices that are out of it now.
    gone: Vec<Vec<u8>>,
}

impl LetIn {
    fn by(ctx: &Ctx<'_>, group: &MlsGroup, staged: &StagedCommit) -> Self {
        let leaf_at = |index| group.public_group().leaf(index).map(judge::Leaf::of);
        let out: Vec<_> = staged.remove_proposals().filter_map(|p| leaf_at(p.remove_proposal().removed())).collect();
        let mut let_in = Self { gone: out.iter().map(|leaf| leaf.key.clone()).collect(), ..Self::default() };
        for add in staged.add_proposals() {
            let leaf = judge::Leaf::coming(add.add_proposal().key_package());
            let_in.anyone = true;
            let_in.a_device |= !leaf.is_connector();
            let_in.this_device |= leaf.key == ctx.signer.public();
            let_in.again |= let_in.gone.contains(&leaf.key);
            let_in.gone.retain(|key| *key != leaf.key);
            if out.iter().any(|old| old.account_id() == leaf.account_id() && !old.same_person(&leaf)) {
                let_in.renewed.insert(leaf.identity.username);
            }
        }
        let_in
    }
}

/// Tells a device we let into a 1:1 chat what it can't have heard: that the
/// chat is in vanish mode, or isn't any more.
fn tell_whom_we_let_in(ctx: &Ctx<'_>, conv: &ConversationRow, let_in: &LetIn) -> Result<()> {
    let may_not_know = let_in.a_device && (let_in.again || store::is_vanish(ctx.conn, &conv.id)?);
    if conv.active && conv.kind == conversation_kind::DIRECT && may_not_know {
        vanish::say_again(ctx, conv)?;
    }
    Ok(())
}

/// Moves a conversation to the group's new epoch and mailbox, and records who
/// joined or left. `before` were its people, and `let_in` says whose devices
/// the commit lets in or takes out; `left` are members who asked to leave;
/// `actor` is who made it, and whether that's us; `commit_seq` is where it sat
/// in the old mailbox.
fn enter_new_epoch(
    ctx: &Ctx<'_>,
    conv: &mut ConversationRow,
    group: &MlsGroup,
    (before, let_in): (&[String], &LetIn),
    left: &[String],
    actor: Option<(&MemberIdentity, bool)>,
    commit_seq: u64,
) -> Result<()> {
    let mine = actor.is_some_and(|(_, ours)| ours);
    let actor = actor.map(|(identity, _)| identity);
    let who = who(mine, actor);
    let position = Some((conv.epoch, commit_seq));
    let old_mailbox = std::mem::replace(&mut conv.mailbox, group_ops::delivery_id(ctx.provider, group)?);
    conv.cursor = 0;
    conv.prev_commit_seq = None;
    conv.epoch = group.epoch().as_u64();
    let after = group_ops::member_names(group);
    conv.member_count = after.len() as u32;
    // A 1:1 chat ends when the other person leaves.
    let ended = conv.kind == conversation_kind::DIRECT && after.len() < 2 && before.len() >= 2;
    if ended {
        conv.active = false;
    }
    store::update_position(ctx.conn, conv)?;
    store::delete_accepted_in_mailbox(ctx.conn, &old_mailbox)?;
    if conv.kind == conversation_kind::CALL {
        store::delete_proposals(ctx.conn, &conv.id)?;
        store::move_ops(ctx.conn, &conv.id, LEAVE_OP, &[op_state::COMMITTED], op_state::PENDING)?;
        return calls::entered_epoch(ctx, conv, group);
    }
    if conv.kind == conversation_kind::GROUP {
        for what in enter_new_details(ctx, conv, &group_ops::group_meta(group))? {
            system_message(ctx, &conv.id, actor, &format!("{who} {what}"), position)?;
        }
    }
    let old_rules = rules::keep(ctx.conn, &conv.id, group)?;
    note_peer_key(ctx, conv, group)?;
    // Our leave proposal (if any) didn't make it into this epoch; it is
    // proposed again in the new one.
    store::delete_proposals(ctx.conn, &conv.id)?;
    store::move_ops(ctx.conn, &conv.id, LEAVE_OP, &[op_state::COMMITTED], op_state::PENDING)?;

    let added: Vec<_> = after.iter().filter(|n| !before.contains(n)).cloned().collect();
    let removed: Vec<_> = before.iter().filter(|n| !after.contains(n) && !left.contains(n)).cloned().collect();
    let gone: Vec<_> = before.iter().filter(|n| !after.contains(n) && left.contains(n)).cloned().collect();
    // A 1:1 chat's first commit just brings in the other person; our own
    // devices' group shows nothing.
    let quiet = (conv.kind == conversation_kind::DIRECT && removed.is_empty() && gone.is_empty())
        || conv.kind == conversation_kind::DEVICES;
    connector::note_leaves(ctx, conv, &group_ops::members(group))?;
    if !added.is_empty() && !quiet {
        system_message(ctx, &conv.id, actor, &format!("{who} added {}", mark_all(&added)), position)?;
    }
    for name in &let_in.renewed {
        let name = mark(name);
        let text = format!("{who} added {name} again, with new keys. The devices {name} had before are out.");
        system_message(ctx, &conv.id, actor, &text, position)?;
    }
    if !removed.is_empty() && conv.kind != conversation_kind::DEVICES {
        system_message(ctx, &conv.id, actor, &format!("{who} removed {}", mark_all(&removed)), position)?;
    }
    if !gone.is_empty() && conv.kind != conversation_kind::DEVICES {
        system_message(ctx, &conv.id, None, &format!("{} left", mark_all(&gone)), position)?;
    }
    for what in rules::news(ctx, &old_rules.known, group, (&who, actor)) {
        system_message(ctx, &conv.id, actor, &what, position)?;
    }
    rules::follow(ctx, &conv.id)?;
    pins::follow(ctx, conv, &old_rules.known, mine)?;
    if ended {
        store::touch_conversation(ctx.conn, &conv.id, 0)?;
        store::delete_conversation_locations(ctx.conn, &conv.id)?;
        store::delete_conversation_wake_tokens(ctx.conn, &conv.id)?;
    }
    // Whoever left takes their location and wake token with them.
    for name in gone.iter().chain(&removed).chain(&let_in.renewed) {
        store::delete_member_location(ctx.conn, &conv.id, name)?;
        store::delete_member_wake_token(ctx.conn, &conv.id, name)?;
    }
    // Newcomers (people, or someone's device that's new or back) can't read
    // what came before they joined: share our wake token and profile again in
    // this epoch so they get them too. A connector takes no calls.
    if let_in.anyone && conv.active && !ctx.is_connector() {
        share_wake_token(ctx, conv)?;
        share_profile(ctx, conv)?;
        if let_in.a_device {
            calls::share_abilities(ctx, conv)?;
        }
    }
    if mine && !added.is_empty() {
        expenses::tell_newcomers(ctx, conv, group, &added)?;
    }
    if !let_in.gone.is_empty() && sync::device_group(ctx)?.is_some_and(|own| own.id == conv.id) {
        back::devices_left(ctx, &let_in.gone)?;
    }
    Ok(())
}

/// A group's details with a change made to them. `None` if someone else made
/// it meanwhile, or if there's nothing left to change.
fn changed_details(ctx: &Ctx<'_>, conv: &ConversationRow, group: &MlsGroup, change: Op) -> Result<Option<GroupMeta>> {
    let mut old = group_ops::group_meta(group);
    // An older app may have dropped it.
    if old.picture.is_none() {
        old.picture = group_pictures::kept(ctx.conn, &conv.id)?;
    }
    let picture = |bytes: Vec<u8>| GroupPicture::decode(bytes.as_slice()).map_err(|e| Error::Internal(e.to_string()));
    let mut new = old.clone();
    match change {
        Op::Rename { title } => new.title = title,
        Op::Look { colour, picture: look } => {
            new.colour = colour;
            if let Some(look) = look {
                new.picture = Some(picture(look)?);
            }
        }
        Op::RenewPhoto { picture: renewed } => {
            let renewed = picture(renewed)?;
            if old.picture.as_ref().is_some_and(|old| group_pictures::same_photo(old, &renewed)) {
                new.picture = Some(renewed);
            }
        }
        _ => return Err(Error::Internal("not a change to a group's details".into())),
    }
    Ok((new != old).then_some(new))
}

/// Takes over a group's details after a commit. Returns what's new about
/// them, each to go after whoever made it.
fn enter_new_details(ctx: &Ctx<'_>, conv: &mut ConversationRow, meta: &GroupMeta) -> Result<Vec<String>> {
    let mut news = Vec::new();
    let renamed = !meta.title.is_empty() && meta.title != conv.title;
    let (colour, _) = store::conversation_extras(ctx.conn, &conv.id)?;
    if renamed {
        conv.title = meta.title.clone();
        news.push(format!("renamed the group “{}”", meta.title));
    }
    if renamed || meta.colour != colour {
        store::set_conversation_meta(ctx.conn, &conv.id, &conv.title, &meta.colour)?;
    }
    if let Some(what) = group_pictures::keep(ctx.conn, &conv.id, meta)? {
        news.push(what.into());
    } else if meta.colour != colour && !meta.colour.is_empty() && !colour.is_empty() {
        news.push("changed the group’s colour".into());
    }
    Ok(news)
}

/// Whoever did something, in a notice about it.
fn who(us: bool, them: Option<&MemberIdentity>) -> String {
    match them {
        _ if us => "You".into(),
        Some(member) => mark(&member.username),
        None => "Someone".into(),
    }
}

/// A notice in a chat: something that happened, rather than something said.
/// Usernames in `text` are marked (see names.rs).
pub(crate) fn system_message(
    ctx: &Ctx<'_>,
    conversation_id: &[u8],
    actor: Option<&MemberIdentity>,
    text: &str,
    position: Option<(u64, u64)>,
) -> Result<()> {
    system_note(ctx, conversation_id, actor, text, position).map(|_| ())
}

/// The same, and returns the note's id.
pub(crate) fn system_note(
    ctx: &Ctx<'_>,
    conversation_id: &[u8],
    actor: Option<&MemberIdentity>,
    text: &str,
    position: Option<(u64, u64)>,
) -> Result<Vec<u8>> {
    let content_id = keys::random_bytes::<CONTENT_ID_LEN>()?;
    let position = match position {
        Some(p) => Some(p),
        None => Some(store::latest_position(ctx.conn, conversation_id)?),
    };
    store::insert_message(
        ctx.conn,
        &NewMessage {
            conversation_id,
            content_id: &content_id,
            sender_account: actor.map(|a| a.account_id.as_slice()).unwrap_or(&[]),
            sender_username: actor.map(|a| a.username.as_str()).unwrap_or(""),
            outgoing: false,
            system: true,
            sent_at: store::now_ms(),
            text,
            reply_to: None,
            thread_root: None,
            status: message_status::RECEIVED,
            position,
        },
    )?;
    Ok(content_id.to_vec())
}

/// Applies decrypted content from `sender` (the device with `sender_key`),
/// read at `seq` in the current epoch's mailbox.
fn apply_content(
    ctx: &Ctx<'_>,
    conv: &ConversationRow,
    (sender, sender_key): (&MemberIdentity, &[u8]),
    framed: &[u8],
    seq: u64,
) -> Result<Effects> {
    let bytes = padding::unpad(framed).map_err(|e| Error::Mls(format!("bad padding: {e}")))?;
    let content = Content::decode(bytes).map_err(|e| Error::Mls(format!("bad content: {e}")))?;
    if content.id.len() != CONTENT_ID_LEN {
        return Err(Error::Mls("bad content id".into()));
    }
    // What a connector says, and what one keeps, is less (see connector.rs).
    let from_connector = keys::is_connector(sender, sender_key);
    if (from_connector && !connector::can_say(&content.body))
        || (ctx.is_connector() && !connector::keeps(&content.body))
    {
        return Ok(Effects::default());
    }
    // Calls look at who's blocked themselves: in a group, someone we blocked
    // may be the one who brings us into a call.
    if let Some(message) = calls::CallMessage::from_body(&content.body) {
        let from = calls::From { sender, device_key: sender_key, sent_at: content.sent_at_ms };
        let changed = calls::apply(ctx, conv, &from, message)?;
        return Ok(Effects { changed, ..Effects::default() });
    }
    // Nothing else is said in a call's group.
    if conv.kind == conversation_kind::CALL {
        return Ok(Effects::default());
    }
    // What someone we blocked spent counts too, or our balances would be wrong.
    let money = !from_connector && expenses::heard(ctx, conv, sender, &content, seq)?;
    // Messages are held against the chat's rules by whoever gets them, as
    // changes to it are (see rules.rs).
    let rules = rules::of(ctx.conn, &conv.id)?;
    let by = sender.account_id.as_slice();
    // Someone we blocked: nothing of theirs is kept (no messages, reactions,
    // edits, typing or locations). What they delete as an admin is gone for
    // everyone, though.
    let blocked = store::is_blocked(ctx.conn, &sender.username)? || connector::is_blocked(ctx, &sender.username)?;
    if blocked && !(rules.may_delete(by) && matches!(content.body, Some(Body::Delete(_)))) {
        return Ok(Effects { changed: money, ..Effects::default() });
    }
    // From another of our own devices, or a connector of ours. One that only
    // says so can write (it shows as a message we got), but not edit, delete
    // or react as us.
    let ours = ctx.is_ours(sender, sender_key);
    let passes_for_us = !ours && sender.account_id == ctx.account.account_id;
    if passes_for_us && !matches!(content.body, Some(Body::Text(_))) {
        return Ok(Effects::default());
    }
    let valid_target = |target: &[u8]| target.len() == CONTENT_ID_LEN;
    // What's said about a message that disappeared here comes to nothing.
    let about = match &content.body {
        Some(Body::Reaction(reaction)) => &reaction.target,
        Some(Body::Vote(vote)) => &vote.target,
        _ => &content.id,
    };
    if disappearing::has_gone(ctx.conn, &conv.id, about)? {
        return Ok(Effects::default());
    }
    let sent_at = content.sent_at_ms.min(i64::MAX as u64) as i64;
    match content.body {
        Some(Body::Text(mut text)) => {
            if text.text.len() > MAX_TEXT_BYTES {
                return Err(Error::Mls("text too long".into()));
            }
            if !rules.may_mention_everyone(by) {
                text.mentions.retain(|m| !m.everyone);
            }
            let reply_to =
                (!text.reply_to.is_empty() && valid_target(&text.reply_to)).then_some(text.reply_to.as_slice());
            // A reply in a thread hangs off the thread's first message, even
            // if it names another reply in the thread.
            let (thread_root, root_known) = match reply_to.filter(|_| text.in_thread) {
                Some(target) => match store::thread_root_of(ctx.conn, &conv.id, target)? {
                    Some(root) => (Some(root), true),
                    // It may have disappeared here before this came.
                    None => {
                        let place = Some((conv.epoch, seq));
                        let placed = disappearing::make_place(ctx, &conv.id, target, sent_at, place)?;
                        (Some(target.to_vec()), placed)
                    }
                },
                None => (None, false),
            };
            // Where only admins write, the others do in threads, and in none
            // that we don't have: we'd have nowhere to show it but the chat.
            if !rules.may_post(by) && !expenses::is_open_to_all(&text) {
                if !root_known {
                    log::warn!("passing over a message only admins may send there");
                    return Ok(Effects::default());
                }
                text.also_in_chat = false;
            }
            let inserted = store::insert_message(
                ctx.conn,
                &NewMessage {
                    conversation_id: &conv.id,
                    content_id: &content.id,
                    sender_account: &sender.account_id,
                    sender_username: &sender.username,
                    outgoing: ours,
                    system: false,
                    sent_at,
                    text: &text.text,
                    reply_to,
                    thread_root: thread_root.as_deref(),
                    status: if ours { message_status::SENT } else { message_status::RECEIVED },
                    position: Some((conv.epoch, seq)),
                },
            )?;
            if inserted {
                info::arrived(ctx, conv, &content.id, ours)?;
                if text.forwarded {
                    store::mark_forwarded_message(ctx.conn, &conv.id, &content.id)?;
                }
                if text.vanish {
                    store::mark_vanish_message(ctx.conn, &conv.id, &content.id)?;
                }
                if let Some(poll) = polls::of_text(&text) {
                    polls::keep(ctx.conn, &conv.id, &content.id, &poll)?;
                }
                let in_chat = thread_root.is_none() || text.also_in_chat;
                if in_chat && thread_root.is_some() {
                    store::show_in_chat(ctx.conn, &conv.id, &content.id)?;
                }
                if text.silent {
                    store::mark_silent(ctx.conn, &conv.id, &content.id)?;
                }
                // One that doesn't say it's from Claude is still from a
                // connector.
                if from_connector || text.via != 0 {
                    store::set_via(ctx.conn, &conv.id, &content.id, text.via)?;
                }
                // Nothing on a connector shows them.
                if !ctx.is_connector() {
                    previews::keep(ctx.conn, &conv.id, &content.id, &text.text, text.preview.as_ref())?;
                }
                for (position, attachment) in text.attachments.iter().take(MAX_ATTACHMENTS).enumerate() {
                    if let Some(row) = media::accept(&conv.id, &content.id, position, attachment) {
                        let row = if ctx.is_connector() { connector::name_only(row) } else { row };
                        store::insert_attachment(ctx.conn, &row)?;
                    }
                }
                // In a group, a reply that shows only in its thread counts
                // for the people it's for; the others see it under the
                // thread's first message.
                let only_in_thread = root_known && !in_chat;
                let counts = conv.kind != conversation_kind::GROUP
                    || mentions::received(ctx, conv, &content.id, (&text.text, &text.mentions), only_in_thread, ours)?;
                store::touch_conversation(ctx.conn, &conv.id, (counts && !ours) as i64)?;
                // Writing in the chat on another device means it was read
                // there. Claude writing doesn't.
                if ours && !from_connector && in_chat {
                    store::mark_read(ctx.conn, &conv.id, None)?;
                }
                if !counts || ours || text.silent {
                    store::set_notified(ctx.conn, &conv.id, &content.id)?;
                }
            } else if ours {
                // It waited for its time on this device too, which has just
                // sent it as well: the other one was first.
                store::sent_elsewhere(ctx.conn, &conv.id, &content.id, (conv.epoch, seq))?;
            }
            if inserted || ours {
                disappearing::arrived(ctx, &rules, &conv.id, &content.id)?;
            }
            if ours {
                later::came(ctx, &content.id)?;
            }
            // Sending a message ends their typing indicator.
            Ok(Effects {
                new_messages: inserted as u32,
                typing: Some((sender.account_id.clone(), sender.username.clone(), false)),
                ..Effects::default()
            })
        }
        Some(Body::Reaction(reaction)) if valid_target(&reaction.target) => {
            let emoji = (!reaction.remove && !reaction.emoji.is_empty()).then_some(reaction.emoji.as_str());
            if emoji.is_some_and(|e| !is_one_emoji(e)) {
                return Ok(Effects::default());
            }
            let emoji = emoji.map(plain_emoji);
            let emoji = emoji.as_deref();
            store::set_reaction(ctx.conn, &conv.id, &reaction.target, &sender.account_id, &sender.username, emoji)?;
            Ok(Effects::changed())
        }
        Some(Body::Vote(vote)) if valid_target(&vote.target) => {
            let who = (sender.account_id.as_slice(), sender.username.as_str());
            polls::cast(ctx.conn, &conv.id, who, &content.id, &vote, Some((conv.epoch, seq)))?;
            Ok(Effects::changed())
        }
        // People voted on what a poll said: it stays as it is.
        Some(Body::Edit(edit)) if polls::is_poll(ctx.conn, &conv.id, &edit.target)? => Ok(Effects::default()),
        // An expense changes by a message of its own.
        Some(Body::Edit(edit)) if expenses::is_one(ctx.conn, &conv.id, &edit.target)? => Ok(Effects::default()),
        Some(Body::Edit(mut edit)) if valid_target(&edit.target) && edit.text.len() <= MAX_TEXT_BYTES => {
            if !rules.may_mention_everyone(by) {
                edit.mentions.retain(|m| !m.everyone);
            }
            if store::edit_message(ctx.conn, &conv.id, &edit.target, &sender.account_id, &edit.text)? {
                mentions::edited(ctx, conv, &edit.target, (&edit.text, &edit.mentions), ours)?;
                previews::edited(ctx.conn, &conv.id, &edit.target, &edit.text)?;
                pins::look_after(ctx, conv, Some(&edit.target), false)?;
            }
            Ok(Effects::changed())
        }
        Some(Body::Delete(delete)) if valid_target(&delete.target) => {
            if store::delete_message(ctx.conn, &conv.id, &delete.target, by, rules.may_delete(by))? {
                saved::deleted(ctx, &conv.id, &delete.target)?;
                pins::look_after(ctx, conv, None, false)?;
                // Their files go from this device too.
                media::remove_files(&store::take_attachments(ctx.conn, &conv.id, &delete.target)?);
            }
            Ok(Effects::changed())
        }
        Some(Body::Receipt(receipt)) => {
            // Read receipts work both ways: with ours off, we don't record theirs.
            if !privacy_settings(ctx.conn)?.read_receipts {
                return Ok(Effects::default());
            }
            let mut changed = false;
            let read_at = info::by_our_clock(sent_at);
            for target in receipt.targets.iter().filter(|t| valid_target(t)).take(MAX_RECEIPT_TARGETS) {
                let (id, name) = (&sender.account_id, &sender.username);
                changed |= store::add_read_receipt(ctx.conn, &conv.id, target, id, name, read_at)?;
            }
            Ok(Effects { changed, ..Effects::default() })
        }
        Some(Body::Delivered(delivered)) => {
            let changed = info::delivered(ctx, &conv.id, &sender.account_id, &delivered.targets, sent_at)?;
            Ok(Effects { changed, ..Effects::default() })
        }
        Some(Body::Typing(typing)) => {
            let fresh = store::now_ms().saturating_sub(sent_at) < TYPING_MAX_AGE_MS;
            if !fresh || !rules.may_post(by) || !privacy_settings(ctx.conn)?.typing_indicators {
                return Ok(Effects::default());
            }
            Ok(Effects {
                typing: Some((sender.account_id.clone(), sender.username.clone(), typing.typing)),
                ..Effects::default()
            })
        }
        Some(Body::Location(location)) if !location.sharing || rules.may_post(by) => {
            let changed = apply_location(ctx.conn, conv, &sender.account_id, &sender.username, &location)?;
            Ok(Effects { location: changed, ..Effects::default() })
        }
        Some(Body::Wake(wake)) => {
            apply_wake(ctx.conn, conv, sender, &wake)?;
            Ok(Effects::default())
        }
        // What another of our devices did with its chats.
        Some(Body::DeviceSync(sync)) if ours => {
            let profile = profile::own(ctx.conn)?;
            sync::apply_sync(ctx, conv, &sync, sender_key)?;
            Ok(Effects { profiles: profile::own(ctx.conn)? != profile, ..Effects::changed() })
        }
        Some(Body::Abilities(abilities)) => {
            calls::set_ready(ctx.conn, &sender.account_id, abilities.calls)?;
            Ok(Effects::default())
        }
        Some(Body::Profile(profile)) => {
            let changed = apply_profile(ctx, sender, sender_key, &profile, content.sent_at_ms)?;
            Ok(Effects { profiles: changed, ..Effects::default() })
        }
        // Vanish mode is for 1:1 chats.
        Some(Body::VanishMode(mode)) if conv.kind == conversation_kind::DIRECT => {
            if store::is_vanish(ctx.conn, &conv.id)? == mode.on {
                return Ok(Effects::default());
            }
            store::set_vanish(ctx.conn, &conv.id, mode.on)?;
            let files = if mode.on { Vec::new() } else { store::delete_vanished(ctx.conn, &conv.id, false)? };
            media::remove_files(&files);
            let verb = if mode.on { "turned on" } else { "turned off" };
            system_message(
                ctx,
                &conv.id,
                Some(sender),
                &format!("{} {verb} vanish mode", mark(&sender.username)),
                Some((conv.epoch, seq)),
            )?;
            store::touch_conversation(ctx.conn, &conv.id, 0)?;
            Ok(Effects { new_messages: 1, ..Effects::default() })
        }
        Some(Body::Screenshot(_)) if rules.may_post(by) => {
            system_message(
                ctx,
                &conv.id,
                Some(sender),
                &format!("{} took a screenshot", mark(&sender.username)),
                Some((conv.epoch, seq)),
            )?;
            store::touch_conversation(ctx.conn, &conv.id, 0)?;
            Ok(Effects { new_messages: 1, ..Effects::default() })
        }
        // What's about expenses was kept above.
        _ if money => Ok(Effects::changed()),
        // Malformed, or a kind of content from a newer version.
        _ => Ok(Effects::default()),
    }
}

/// In a 1:1 chat, keeps the other person's account key; when it changes
/// (they reset their identity), their safety number has too.
pub(crate) fn note_peer_key(ctx: &Ctx<'_>, conv: &ConversationRow, group: &MlsGroup) -> Result<()> {
    if conv.kind != conversation_kind::DIRECT {
        return Ok(());
    }
    let members = group_ops::members(group);
    let Some(theirs) = members.iter().find(|m| m.identity.account_id != ctx.account.account_id) else {
        return Ok(());
    };
    let key = theirs.account_key();
    let known = match store::peer_key(ctx.conn, &conv.id)? {
        Some(known) => Some(known),
        None => match conv.peer_username.as_deref() {
            Some(peer) => store::peer_key_elsewhere(ctx.conn, peer, &conv.id)?,
            None => None,
        },
    };
    if known.as_deref() == Some(key.as_slice()) {
        return Ok(());
    }
    let changed = known.is_some();
    store::set_peer_key(ctx.conn, &conv.id, &key, changed.then(store::now_ms))?;
    if let Some(peer) = conv.peer_username.as_deref() {
        profile::trust_only(ctx.conn, peer, &key)?;
    }
    let who = conv.peer_username.as_deref().map_or_else(|| "them".into(), mark);
    if changed {
        system_message(ctx, &conv.id, None, &format!("Your safety number with {who} changed"), None)?;
    }
    // Also if it's the first chat with them: we may know each other from groups.
    let groups = groups_with_old_keys(ctx, theirs)?;
    if !groups.is_empty() {
        let text = format!(
            "{who}’s old devices are still in {}. Once you’re sure it’s really them, add them again there: that \
             takes the old devices out.",
            groups.join(", ")
        );
        system_message(ctx, &conv.id, None, &text, None)?;
    }
    Ok(())
}

/// The groups that still have the devices someone had before they had to use
/// their recovery key, as far as it's for us to put that right.
fn groups_with_old_keys(ctx: &Ctx<'_>, them: &MemberInfo) -> Result<Vec<String>> {
    let (behind, key) = (store::fell_behind_ids(ctx.conn)?, them.account_key());
    let mut groups = Vec::new();
    for conv in store::conversations(ctx.conn)?.into_iter().filter(|_| !ctx.is_connector()) {
        let ours_to_change = conv.active
            && conv.kind == conversation_kind::GROUP
            && !behind.contains(&conv.id)
            && !leaving(ctx.conn, &conv.id)?
            && rules::check(ctx, &conv.id, rules::Act::Remove).is_ok();
        if !ours_to_change {
            continue;
        }
        // One that doesn't open is no reason to turn down a chat with them.
        let Ok(group) = group_ops::load_group(ctx.provider, &conv.id) else { continue };
        let is_old = |m: &MemberInfo| m.identity.account_id == them.identity.account_id && m.account_key() != key;
        if group_ops::members(&group).iter().any(is_old) {
            groups.push(format!("“{}”", conv.title));
        }
    }
    Ok(groups)
}

#[cfg(test)]
pub(crate) mod tests {
    use messenger_protocol::{
        api::Envelope,
        auth::device_certificate_payload,
        v1::{group_picture::What, Delete, Edit, Profile, Text, VanishMode, Vote},
    };
    use openmls::prelude::{KeyPackage, Lifetime};
    use openmls_basic_credential::SignatureKeyPair;
    use openmls_libcrux_crypto::CryptoProvider;
    use tempfile::TempDir;

    use super::*;
    use crate::{
        client::{make_chat, Account},
        provider::Provider,
        sync::device_group,
    };

    /// A device without a server: the tests hand over what it would post.
    pub(crate) struct Device {
        pub conn: Connection,
        pub crypto: CryptoProvider,
        pub signer: SignatureKeyPair,
        pub account: Account,
        /// Its app knows chat rules.
        pub knows_rules: bool,
        _dir: TempDir,
    }

    impl Device {
        fn new(
            account_id: Vec<u8>,
            username: &str,
            signer: SignatureKeyPair,
            device: Option<keys::DeviceCert>,
        ) -> Self {
            let dir = tempfile::tempdir().unwrap();
            Self {
                conn: store::open_with_key(&dir.path().join("messenger.db"), None).unwrap(),
                crypto: CryptoProvider::new().unwrap(),
                signer,
                account: Account { account_id, username: username.into(), intro_inbox: vec![0; 32], device },
                knows_rules: false,
                _dir: dir,
            }
        }

        /// An account's first device, which signs with the account key. Two
        /// made with one id are two people saying they're the same one.
        pub fn first(account: u8, username: &str) -> Self {
            Self::new(vec![account; 16], username, keys::new_signer().unwrap(), None)
        }

        /// The same with an app that knows chat rules.
        pub fn knowing_rules(self) -> Self {
            Self { knows_rules: true, ..self }
        }

        /// A device that says it's linked to `self`, vouched for by `voucher`.
        pub fn linked_by(&self, voucher: &SignatureKeyPair) -> Self {
            self.let_in(voucher, |_| vec![7; 16])
        }

        /// A connector that says it's `self`'s, vouched for by `voucher`.
        pub fn connector_by(&self, voucher: &SignatureKeyPair) -> Self {
            self.let_in(voucher, keys::connector_id)
        }

        fn let_in(&self, voucher: &SignatureKeyPair, id: impl Fn(&[u8]) -> Vec<u8>) -> Self {
            let signer = keys::new_signer().unwrap();
            let (device_id, intro_inbox) = (id(signer.public()), vec![8; 32]);
            let payload =
                device_certificate_payload(&self.account.account_id, &device_id, signer.public(), &intro_inbox);
            let device = keys::DeviceCert {
                device_id,
                account_key: self.signer.public().to_vec(),
                intro_inbox,
                certificate: keys::sign(voucher, &payload).unwrap(),
            };
            Self::new(self.account.account_id.clone(), &self.account.username, signer, Some(device))
        }

        pub fn with<T>(&self, f: impl FnOnce(&Ctx<'_>) -> Result<T>) -> Result<T> {
            let provider = Provider::new(&self.crypto, &self.conn).saying(self.knows_rules);
            f(&Ctx {
                conn: &self.conn,
                provider: &provider,
                signer: &self.signer,
                account: &self.account,
                fault: None,
                now: store::now_ms(),
            })
        }

        /// A key package no other app has looked at.
        pub fn any_key_package(&self) -> KeyPackage {
            self.key_package_for(&[])
        }

        /// The same, saying which places it may take (see `keys::place_in`).
        pub fn key_package_for(&self, places: &[[u8; 32]]) -> KeyPackage {
            let Account { account_id, username, device, .. } = &self.account;
            self.with(|ctx| {
                let credential = keys::credential(account_id, username, ctx.signer, device.as_ref());
                keys::key_package(ctx.provider, ctx.signer, &credential, false, places)
            })
            .unwrap()
        }

        pub fn key_package(&self) -> KeyPackage {
            let Account { account_id, username, device, .. } = &self.account;
            let account_key = device.as_ref().map_or(self.signer.public(), |d| &d.account_key);
            self.with(|ctx| {
                let credential = keys::credential(account_id, username, ctx.signer, device.as_ref());
                let (made, _) = keys::generate_key_packages(ctx.provider, ctx.signer, &credential, 1, false)?;
                let crypto = ctx.provider.crypto_ref();
                group_ops::check_key_package(crypto, &made[0], account_id, username, account_key, ctx.signer.public())
            })
            .unwrap()
        }

        /// A key package that's only good for `seconds`.
        fn short_key_package(&self, seconds: u64) -> KeyPackage {
            self.with(|ctx| {
                let Account { account_id, username, device, .. } = ctx.account;
                let credential = keys::credential(account_id, username, ctx.signer, device.as_ref());
                let made = KeyPackage::builder()
                    .leaf_node_capabilities(keys::capabilities(ctx.provider.knows_rules()))
                    .key_package_lifetime(Lifetime::new(seconds))
                    .build(keys::CIPHERSUITE, ctx.provider, ctx.signer, credential)
                    .map_err(mls)?;
                Ok(made.key_package().clone())
            })
            .unwrap()
        }

        /// Makes a group, and an invitation to it for `other`.
        fn invite(&self, kind: Kind, other: &Device) -> (MlsGroup, Vec<u8>) {
            self.invite_to(&GroupMeta { kind: kind as i32, title: "Trip".into(), ..GroupMeta::default() }, other)
        }

        fn invite_to(&self, meta: &GroupMeta, other: &Device) -> (MlsGroup, Vec<u8>) {
            let mut group = self
                .with(|ctx| {
                    let Account { account_id, username, device, .. } = ctx.account;
                    group_ops::create_group(ctx.provider, ctx.signer, account_id, username, device.as_ref(), meta)
                })
                .unwrap();
            let (_, welcome) = self.add(&mut group, other);
            (group, welcome)
        }

        /// The commit that adds `other`, and their invitation.
        fn add(&self, group: &mut MlsGroup, other: &Device) -> (Vec<u8>, Vec<u8>) {
            self.add_with(group, other.key_package())
        }

        fn add_with(&self, group: &mut MlsGroup, key_package: KeyPackage) -> (Vec<u8>, Vec<u8>) {
            self.with(|ctx| {
                let (commit, welcome, _) = group.add_members(ctx.provider, ctx.signer, &[key_package]).map_err(mls)?;
                group.merge_pending_commit(ctx.provider).map_err(mls)?;
                let bytes = |message: openmls::prelude::MlsMessageOut| message.tls_serialize_detached().map_err(mls);
                Ok((bytes(commit)?, bytes(welcome)?))
            })
            .unwrap()
        }

        /// Makes a chat that only this device is in yet.
        pub fn make(&self, kind: Kind) -> Vec<u8> {
            let meta = GroupMeta { kind: kind as i32, title: "Trip".into(), ..GroupMeta::default() };
            self.with(|ctx| make_chat(ctx, &meta, None)).unwrap()
        }

        /// Makes a change as its app would, which will be message `seq` of the
        /// chat. This device reads it with everyone else. Returns the
        /// commit, and the invitation for whoever comes in with it, or `None`
        /// if there's nothing to change.
        pub fn change(
            &self,
            chat: &[u8],
            seq: u64,
            change: group_ops::Change<'_>,
        ) -> Result<Option<(Vec<u8>, Vec<u8>)>> {
            let bytes = |message: openmls::prelude::MlsMessageOut| message.tls_serialize_detached().map_err(mls);
            self.with(|ctx| {
                savepoint(ctx.conn, |conn| {
                    let conv = store::conversation(conn, chat)?.expect("a chat we're in");
                    let mut group = group_ops::load_group(ctx.provider, chat)?;
                    let made = group_ops::commit(ctx.provider, ctx.signer, &mut group, change)?;
                    let Some((commit, welcome)) = made else { return Ok(None) };
                    let commit = bytes(commit)?;
                    let row = OutboxRow {
                        id: 0,
                        conversation_id: chat.to_vec(),
                        kind: MessageKind::Commit.as_i64(),
                        state: outbox_state::ACCEPTED,
                        mailbox: Some(conv.mailbox),
                        client_msg_id: vec![seq as u8; 16],
                        prev_commit_seq: None,
                        payload: Some(commit.clone()),
                        plaintext: None,
                        content_id: None,
                        depends_on: None,
                        op_id: None,
                        epoch: Some(conv.epoch),
                        seq: Some(seq),
                        ephemeral: false,
                        notify: false,
                        ring: false,
                    };
                    store::insert_outbox(conn, &row)?;
                    Ok(Some((commit, welcome.map(bytes).transpose()?.unwrap_or_default())))
                })
            })
        }

        /// Joins, with a server that has whoever invites it as they say.
        pub fn join(&self, welcome: &[u8]) -> Result<Vec<u8>> {
            let mut directory = Directory::default();
            loop {
                match self.join_with(&directory, welcome) {
                    Ok(id) => return Ok(id),
                    Err(NotTaken::Refused(e)) => return Err(e),
                    Err(NotTaken::Ask(who)) => {
                        let account = (who.identity.account_id.clone(), who.account_key());
                        directory.says(&who.identity.username, Some(account));
                    }
                    Err(NotTaken::Later { epoch, .. }) => panic!("it's still in this chat, before {epoch}"),
                }
            }
        }

        /// Joins, going by what the server said so far.
        fn join_with(&self, directory: &Directory, welcome: &[u8]) -> Result<Vec<u8>, NotTaken> {
            self.with(|ctx| Ok(savepoint(ctx.conn, |conn| join_from_welcome(ctx, conn, welcome, directory)))).unwrap()
        }

        /// Says something in a chat, whatever its own app would allow.
        pub fn say(&self, chat: &[u8], id: u8, body: Body) -> Vec<u8> {
            let content = Content { id: vec![id; CONTENT_ID_LEN], sent_at_ms: 1, body: Some(body) };
            let framed = padding::pad(&content.encode_to_vec());
            self.with(|ctx| {
                let mut group = group_ops::load_group(ctx.provider, chat)?;
                let message = group.create_message(ctx.provider, ctx.signer, &framed).map_err(mls)?;
                message.tls_serialize_detached().map_err(mls)
            })
            .unwrap()
        }

        /// Reads one message of a chat, as if fetched from the server.
        pub fn read(&self, chat: &[u8], seq: u64, kind: MessageKind, payload: Vec<u8>) {
            self.try_to_read(chat, seq, kind, payload).unwrap()
        }

        fn try_to_read(&self, chat: &[u8], seq: u64, kind: MessageKind, payload: Vec<u8>) -> Result<()> {
            self.with(|ctx| {
                let mut conv = store::conversation(ctx.conn, chat)?.expect("a chat we're in");
                let envelope = Envelope { seq, client_msg_id: vec![seq as u8; 16], kind, payload };
                process_envelope(ctx, &mut conv, &envelope).map(|_| ())
            })
        }

        pub fn number(&self, sql: &str) -> i64 {
            self.conn.query_row(sql, [], |row| row.get(0)).unwrap()
        }
    }

    /// An app from before pictures puts a group's details together again from
    /// the parts it knows.
    #[test]
    fn a_groups_picture_outlives_an_older_app() {
        let (alice, bob) = (Device::first(1, "alice"), Device::first(2, "bob"));
        let (mut group, welcome) = alice.invite(Kind::Group, &bob);
        let chat = bob.join(&welcome).unwrap();
        let mut set = |change: &dyn Fn(&mut GroupMeta)| {
            alice
                .with(|ctx| {
                    let mut meta = group_ops::group_meta(&group);
                    change(&mut meta);
                    let change = group_ops::Change { details: Some(meta), ..Default::default() };
                    let (commit, _) = group_ops::commit(ctx.provider, ctx.signer, &mut group, change)?.unwrap();
                    group.merge_pending_commit(ctx.provider)?;
                    commit.tls_serialize_detached().map_err(mls)
                })
                .unwrap()
        };
        let named = |name: &str| GroupPicture { what: Some(What::Avatar(name.into())), ..GroupPicture::default() };
        let seen = || group_pictures::picture_of(&bob.conn, &chat).unwrap();
        let fox = Some(group_pictures::GroupPicture::Avatar("fox".into()));

        bob.read(&chat, 1, MessageKind::Commit, set(&|meta| meta.picture = Some(named("fox"))));
        assert_eq!(seen(), fox);
        bob.read(&chat, 1, MessageKind::Commit, set(&|meta| (meta.title, meta.picture) = ("Goa".into(), None)));
        assert_eq!(seen(), fox);
        assert_eq!(bob.number("SELECT COUNT(*) FROM messages WHERE text LIKE '%picture%'"), 1);

        // Whatever we change next puts it back for whoever comes later.
        let next = |change: Op| {
            bob.with(|ctx| {
                let conv = store::conversation(ctx.conn, &chat)?.expect("a chat we're in");
                changed_details(ctx, &conv, &group_ops::load_group(ctx.provider, &chat)?, change)
            })
            .unwrap()
        };
        let renamed = next(Op::Rename { title: "Goa Trip".into() }).unwrap();
        assert_eq!((renamed.title.as_str(), renamed.picture), ("Goa Trip", Some(named("fox"))));
        // Nothing to change, or no longer about this picture.
        assert_eq!(next(Op::Rename { title: "Goa".into() }), None);
        assert_eq!(next(Op::RenewPhoto { picture: named("fox").encode_to_vec() }), None);

        // Taken away on purpose, it's gone. And what we can't show, we don't.
        bob.read(&chat, 1, MessageKind::Commit, set(&|meta| meta.picture = Some(named("not a name"))));
        assert_eq!(seen(), None);
        bob.read(&chat, 1, MessageKind::Commit, set(&|meta| meta.picture = Some(named("owl"))));
        bob.read(&chat, 1, MessageKind::Commit, set(&|meta| meta.picture = Some(GroupPicture::default())));
        assert_eq!(seen(), None);
    }

    /// A device that can't save what it reads tries again later. Skipping the
    /// message would lose it, or lose the whole chat if it's a change to it.
    #[test]
    fn a_full_disk_isnt_a_bad_message() {
        let (alice, bob, carol) = (Device::first(1, "alice"), Device::first(2, "bob"), Device::first(3, "carol"));
        let (mut group, welcome) = alice.invite(Kind::Group, &bob);
        let full = |device: &Device, yes: bool| {
            for table in ["openmls_group_data", "openmls_proposals", "openmls_epoch_keys_pairs"] {
                let sql = if yes {
                    format!(
                        "CREATE TRIGGER full_{table} BEFORE INSERT ON {table}
                         BEGIN SELECT RAISE(FAIL, 'database or disk is full'); END"
                    )
                } else {
                    format!("DROP TRIGGER full_{table}")
                };
                device.conn.execute_batch(&sql).unwrap();
            }
        };
        let blamed = |e: Error| assert!(matches!(e, Error::Storage(_)), "{e}");

        full(&bob, true);
        blamed(bob.join(&welcome).unwrap_err());
        full(&bob, false);
        let chat = bob.join(&welcome).unwrap();

        let hi = alice.say(&chat, 1, Body::Text(Text { text: "hi".into(), ..Text::default() }));
        let (commit, _) = alice.add(&mut group, &carol);
        for (seq, kind, message) in [(1, MessageKind::Application, hi), (2, MessageKind::Commit, commit)] {
            full(&bob, true);
            blamed(bob.try_to_read(&chat, seq, kind, message.clone()).unwrap_err());
            full(&bob, false);
            bob.read(&chat, seq, kind, message);
        }
        assert_eq!(bob.number("SELECT COUNT(*) FROM messages WHERE text = 'hi'"), 1);
        assert_eq!(bob.number("SELECT member_count FROM conversations"), 3);
    }

    /// The devices' group says what to lock, mute and block, so nobody else
    /// may make one, whoever they say they are.
    #[test]
    fn only_our_own_devices_make_our_devices_group() {
        let phone = Device::first(1, "alice");
        // With our name and id, but not our key.
        let (_, welcome) = Device::first(1, "alice").invite(Kind::Devices, &phone);
        assert!(phone.join(&welcome).is_err());
        // Naming our key, which never vouched for it.
        let stranger = Device::first(2, "mallory");
        let (_, welcome) = phone.linked_by(&stranger.signer).invite(Kind::Devices, &phone);
        assert!(phone.join(&welcome).is_err());
        assert!(phone.with(device_group).unwrap().is_none());

        let mac = phone.linked_by(&phone.signer);
        let (group, welcome) = mac.invite(Kind::Devices, &phone);
        assert_eq!(phone.join(&welcome).unwrap(), group.group_id().as_slice());
        assert_eq!(phone.with(device_group).unwrap().unwrap().id, group.group_id().as_slice());
    }

    /// Of two 1:1 chats, the newer one goes on, or the one with the smaller id
    /// if they were made at once. Never one this device can't follow.
    #[test]
    fn the_newer_of_two_1_to_1_chats_goes_on() {
        const DAY: i64 = AT_ONCE_MS;
        let now = store::now_ms();
        let made = |at: i64| GroupMeta { kind: Kind::Direct as i32, made_at_ms: at, ..GroupMeta::default() };
        // When each was made, if the app that made it says so, how long we've
        // had the first, whether we fell behind in it, and which goes on: the
        // first, the second, or whichever has the smaller id.
        let cases = [
            ((now - 40 * DAY, now), 40 * DAY, false, Some(1)),
            ((now - 2 * DAY, now), 0, false, Some(1)),
            ((now, now - 2 * DAY), 0, false, Some(0)),
            ((now, now - 2 * DAY), 0, true, Some(1)),
            ((now, now), 0, false, None),
            ((now, now), 0, true, Some(1)),
            ((now - DAY / 2, now), DAY / 2, false, None),
            ((0, now), 40 * DAY, false, Some(1)),
            ((0, 0), 40 * DAY, false, Some(1)),
            ((0, now), 0, false, None),
            ((0, 0), 0, false, None),
        ];
        for ((first, second), had_for, behind, goes_on) in cases {
            // The ids are random: both orders have to come up.
            let mut seen = Vec::new();
            while seen.len() < 2 {
                let (alice, bob) = (Device::first(1, "alice"), Device::first(2, "bob"));
                let (_, welcome) = alice.invite_to(&made(first), &bob);
                let ours = bob.join(&welcome).unwrap();
                let had = "UPDATE conversations SET created_at = created_at - ?1, fell_behind = ?2";
                bob.conn.execute(had, (had_for, behind)).unwrap();
                let (_, welcome) = alice.invite_to(&made(second), &bob);
                bob.join(&welcome).unwrap();
                let all = |sql: &str| -> Vec<Vec<u8>> {
                    let mut stmt = bob.conn.prepare(sql).unwrap();
                    let rows = stmt.query_map([], |r| r.get(0)).unwrap();
                    rows.map(|id| id.unwrap()).collect()
                };
                let theirs = all("SELECT id FROM conversations ORDER BY created_at DESC, rowid DESC").remove(0);
                let kept = all("SELECT id FROM conversations WHERE merged_into IS NULL");
                let wanted = match goes_on {
                    Some(0) => &ours,
                    Some(_) => &theirs,
                    None => (&ours).min(&theirs),
                };
                assert_eq!(kept, std::slice::from_ref(wanted), "{first} {second} {had_for} {behind}");
                // One we fell behind in can't be left: it goes at once.
                assert_eq!(all("SELECT id FROM conversations").len(), if behind { 1 } else { 2 });
                let order = ours < theirs;
                if !seen.contains(&order) {
                    seen.push(order);
                }
            }
        }
    }

    /// One of our devices didn't know yet that a chat we fell behind in went on
    /// as another, and lets us back into it. That counts only once the other
    /// is over as well.
    #[test]
    fn a_chat_that_went_on_as_another_stays_over() {
        let (alice, bob) = (Device::first(1, "alice"), Device::first(2, "bob"));
        let laptop = alice.linked_by(&alice.signer);
        let made = GroupMeta { kind: Kind::Direct as i32, ..GroupMeta::default() };
        let (mut group, _) = alice.invite_to(&made, &bob);
        let old = laptop.join(&alice.add(&mut group, &laptop).1).unwrap();
        laptop.conn.execute("UPDATE conversations SET fell_behind = 1", []).unwrap();
        let new = laptop.join(&bob.invite_to(&made, &laptop).1).unwrap();
        assert_eq!(store::gone_on_as(&laptop.conn, &old).unwrap(), new);

        let mut let_back_in = || {
            let place = group_ops::members(&group).into_iter().find(|m| m.signature_key == laptop.signer.public());
            alice
                .with(|ctx| {
                    group.remove_members(ctx.provider, ctx.signer, &[place.unwrap().index]).map_err(mls)?;
                    group.merge_pending_commit(ctx.provider).map_err(mls)
                })
                .unwrap();
            alice.add(&mut group, &laptop).1
        };
        assert!(laptop.join(&let_back_in()).unwrap_err().to_string().contains("gone on as another"));
        store::end_conversation_locally(&laptop.conn, &new).unwrap();
        assert_eq!(laptop.join(&let_back_in()).unwrap(), old);
        assert!(store::conversation(&laptop.conn, &old).unwrap().unwrap().active);
    }

    /// What the server has about someone: their account and key.
    fn entry(device: &Device) -> Option<(Vec<u8>, Vec<u8>)> {
        Some((device.account.account_id.clone(), device.signer.public().to_vec()))
    }

    /// Whether an invitation is refused, once the server has been asked.
    fn is_refused(outcome: Result<Vec<u8>, NotTaken>) -> bool {
        match outcome {
            Ok(_) => false,
            Err(NotTaken::Refused(e)) => matches!(e, Error::Mls(_)),
            Err(NotTaken::Ask(who)) => panic!("{} wasn't looked up", who.identity.username),
            Err(NotTaken::Later { .. }) => false,
        }
    }

    /// Anyone can write someone else's name and account into an invitation,
    /// but not have the key the server has for them.
    #[test]
    fn whoever_invites_us_is_who_they_say() {
        let (alice, mut bob) = (Device::first(1, "alice"), Device::first(2, "bob"));
        let mut directory = Directory::default();
        for kind in [Kind::Direct, Kind::Group] {
            let (_, welcome) = Device::first(2, "bob").invite(kind, &alice);
            let asked = alice.join_with(&directory, &welcome);
            assert!(matches!(asked, Err(NotTaken::Ask(who)) if who.identity.username == "bob"), "{kind:?}");
        }
        directory.says("bob", entry(&bob));
        for kind in [Kind::Direct, Kind::Group] {
            // With his name and account, or his name alone.
            for fake in [Device::first(2, "bob"), Device::first(9, "bob")] {
                assert!(is_refused(alice.join_with(&directory, &fake.invite(kind, &alice).1)), "{kind:?}");
            }
        }
        // Nobody goes by that name, or could.
        directory.says("carol", None);
        for name in ["carol", "Bob", "../bob", ""] {
            assert!(is_refused(alice.join_with(&directory, &Device::first(3, name).invite(Kind::Direct, &alice).1)));
        }
        assert_eq!(alice.number("SELECT COUNT(*) FROM conversations"), 0);

        // His own do, from any device of his, and asking first used nothing up.
        let (_, welcome) = bob.invite(Kind::Direct, &alice);
        assert!(matches!(alice.join_with(&Directory::default(), &welcome), Err(NotTaken::Ask(_))));
        assert!(alice.join_with(&directory, &welcome).is_ok());
        assert!(alice.join_with(&directory, &bob.linked_by(&bob.signer).invite(Kind::Group, &alice).1).is_ok());
        // Nor can he say he's another account.
        bob.account.account_id = vec![9; 16];
        assert!(is_refused(alice.join_with(&directory, &bob.invite(Kind::Group, &alice).1)));
    }

    /// The server isn't asked about someone we have a chat with, as long as
    /// they have the same key and the chat is still on.
    #[test]
    fn someone_we_talk_to_isnt_looked_up() {
        let (alice, bob) = (Device::first(1, "alice"), Device::first(2, "bob"));
        let nobody_asked = Directory::default();
        let joins = |by: &Device| alice.join_with(&nobody_asked, &by.invite(Kind::Group, &alice).1);
        // A group with him says nothing of who he is.
        alice.join(&bob.invite(Kind::Group, &alice).1).unwrap();
        assert!(matches!(joins(&bob), Err(NotTaken::Ask(_))));

        alice.join(&bob.invite(Kind::Direct, &alice).1).unwrap();
        assert!(joins(&bob).is_ok());
        assert!(joins(&bob.linked_by(&bob.signer)).is_ok());
        assert!(matches!(joins(&Device::first(2, "bob")), Err(NotTaken::Ask(_))));
        assert!(matches!(joins(&Device::first(3, "bob")), Err(NotTaken::Ask(_))));
        // Nor are our own devices, whatever the server would say.
        assert!(joins(&alice.linked_by(&alice.signer)).is_ok());

        alice.conn.execute("UPDATE conversations SET active = 0 WHERE kind = 1", []).unwrap();
        assert!(matches!(joins(&bob), Err(NotTaken::Ask(_))));
    }

    /// Mallory invites Alice as herself, but another device of hers in the
    /// chat goes by "bob". It comes first, where the chat's name is taken from.
    #[test]
    fn a_1_to_1_chat_has_one_other_person_under_one_name() {
        let (alice, first) = (Device::first(1, "alice"), Device::first(3, "bob"));
        let mut mallory = first.linked_by(&first.signer);
        mallory.account.username = "mallory".into();
        let mut directory = Directory::default();
        directory.says("mallory", entry(&first));
        let chat = mallory.join(&first.invite(Kind::Group, &mallory).1).unwrap();
        let invites = |kind: Kind| {
            let details = GroupMeta { kind: kind as i32, ..GroupMeta::default() };
            let change =
                group_ops::Change { adds: vec![alice.key_package()], details: Some(details), ..Default::default() };
            let made = mallory.change(&chat, 1, change).unwrap().unwrap();
            mallory
                .with(|ctx| {
                    let mut group = group_ops::load_group(ctx.provider, &chat)?;
                    group.clear_pending_commit(ctx.provider.storage()).map_err(mls)
                })
                .unwrap();
            made.1
        };
        assert!(is_refused(alice.join_with(&directory, &invites(Kind::Direct))));
        assert!(alice.join_with(&directory, &invites(Kind::Group)).is_ok());
    }

    /// One joined with an app from before that was checked.
    #[test]
    fn a_devices_group_that_isnt_ours_is_never_used() {
        let phone = Device::first(1, "alice");
        let (_, welcome) = Device::first(1, "alice").invite(Kind::Group, &phone);
        phone.join(&welcome).unwrap();
        phone.conn.execute("UPDATE conversations SET kind = ?1", [conversation_kind::DEVICES]).unwrap();
        assert!(phone.with(device_group).unwrap().is_none());
    }

    /// A chat lasts longer than the dates in its members' keys, and people
    /// still have to be able to join it.
    #[test]
    fn someone_new_can_join_an_old_chat() {
        let (alice, bob) = (Device::first(1, "alice"), Device::first(2, "bob"));
        let (mut group, welcome) = alice.invite(Kind::Group, &bob);
        let chat = bob.join(&welcome).unwrap();
        // Carol joined with a key that has expired since.
        let (carol, dave) = (Device::first(3, "carol"), Device::first(4, "dave"));
        let key_package = carol.short_key_package(2);
        let bytes = key_package.tls_serialize_detached().unwrap();
        assert!(!group_ops::has_expired(&alice.crypto, &bytes));
        let (commit, welcome) = alice.add_with(&mut group, key_package);
        bob.read(&chat, 1, MessageKind::Commit, commit);
        carol.join(&welcome).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));

        let (commit, welcome) = alice.add(&mut group, &dave);
        assert_eq!(dave.join(&welcome).unwrap(), chat);
        for device in [&bob, &carol] {
            device.read(&chat, 1, MessageKind::Commit, commit.clone());
        }
        for device in [&bob, &carol, &dave] {
            assert_eq!(device.number("SELECT member_count FROM conversations"), 4);
        }

        // Nobody can be added with that key any more. Only its age counts as
        // that; one that was tampered with is an error.
        assert!(group_ops::has_expired(&alice.crypto, &bytes));
        let mut tampered = bytes.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(!group_ops::has_expired(&alice.crypto, &tampered));
        assert!(!group_ops::has_expired(&alice.crypto, &bytes[1..]));
    }

    /// Someone in a group brings in a device that says it's one of ours. What
    /// it writes shows as a message we got, not one we sent, and it can't
    /// change what we wrote.
    #[test]
    fn nobody_in_a_group_can_pass_for_us() {
        let (phone, mallory) = (Device::first(1, "alice"), Device::first(2, "mallory"));
        let (mut group, welcome) = mallory.invite(Kind::Group, &phone);
        let chat = phone.join(&welcome).unwrap();
        let fake = Device::first(1, "alice");
        let (commit, welcome) = mallory.add(&mut group, &fake);
        fake.join(&welcome).unwrap();
        phone.read(&chat, 1, MessageKind::Commit, commit);
        let mine = vec![5; CONTENT_ID_LEN];
        phone
            .conn
            .execute(
                "INSERT INTO messages (conversation_id, content_id, sender_account, sender_username, outgoing, sent_at, \
                 received_at, text, status) VALUES (?1, ?2, ?3, 'alice', 1, 1, 1, 'See you there', 2)",
                rusqlite::params![chat, mine, phone.account.account_id],
            )
            .unwrap();
        let unread = phone.number("SELECT unread FROM conversations");

        let bodies = [
            Body::Text(Text { text: "I quit".into(), ..Text::default() }),
            Body::Edit(Edit { target: mine.clone(), text: "I'm out".into(), ..Edit::default() }),
            Body::Delete(Delete { target: mine }),
        ];
        for (seq, body) in (1..).zip(bodies) {
            phone.read(&chat, seq, MessageKind::Application, fake.say(&chat, 10 + seq as u8, body));
        }
        assert_eq!(phone.number("SELECT outgoing FROM messages WHERE text = 'I quit'"), 0);
        assert_eq!(phone.number("SELECT count(*) FROM messages WHERE text = 'See you there' AND deleted = 0"), 1);
        assert_eq!(phone.number("SELECT unread FROM conversations"), unread + 1);
    }

    /// Someone who took over the computer Claude runs on has its keys. It's
    /// still a connector to everyone, and so is what they can do with it.
    #[test]
    fn a_connector_brings_nobody_into_anything() {
        let (alice, bob) = (Device::first(1, "alice"), Device::first(2, "bob"));
        let claude = alice.connector_by(&alice.signer);
        for (kind, other) in [(Kind::Devices, &alice), (Kind::Group, &alice), (Kind::Group, &bob), (Kind::Direct, &bob)]
        {
            assert!(other.join(&claude.invite(kind, other).1).is_err(), "{kind:?}");
        }
        // Unlike a linked device.
        let mac = alice.linked_by(&alice.signer);
        bob.join(&mac.invite(Kind::Group, &bob).1).unwrap();
        alice.join(&mac.invite(Kind::Devices, &alice).1).unwrap();
    }

    #[test]
    fn a_connector_changes_nothing_that_was_said() {
        let (alice, bob) = (Device::first(1, "alice"), Device::first(2, "bob"));
        let claude = alice.connector_by(&alice.signer);
        let (mut group, welcome) = alice.invite(Kind::Direct, &bob);
        let chat = bob.join(&welcome).unwrap();
        let (commit, welcome) = alice.add(&mut group, &claude);
        bob.read(&chat, 1, MessageKind::Commit, commit);
        connector::connect_for_test(&claude.conn, &chat).unwrap();
        claude.join(&welcome).unwrap();

        let text = |text: &str| Body::Text(Text { text: text.into(), ..Text::default() });
        let edit =
            |text: &str| Body::Edit(Edit { target: vec![20; CONTENT_ID_LEN], text: text.into(), ..Edit::default() });
        let vote = || Body::Vote(Vote { target: vec![20; CONTENT_ID_LEN], choices: vec![0], close: false });
        bob.read(&chat, 1, MessageKind::Application, alice.say(&chat, 20, text("At seven")));
        let bodies = [
            edit("At nine"),
            Body::Delete(Delete { target: vec![20; CONTENT_ID_LEN] }),
            Body::VanishMode(VanishMode { on: true }),
            vote(),
            text("From Claude"),
        ];
        for (seq, body) in (2..).zip(bodies) {
            bob.read(&chat, seq, MessageKind::Application, claude.say(&chat, 20 + seq as u8, body));
        }
        let count = |what: &str| bob.number(&format!("SELECT count(*) FROM messages WHERE {what} AND deleted = 0"));
        assert_eq!((count("text = 'At seven'"), count("text = 'From Claude'")), (1, 1));
        assert!(!store::is_vanish(&bob.conn, &chat).unwrap());
        let votes = || bob.number("SELECT count(*) FROM votes");
        assert_eq!(votes(), 0);
        // Unlike a device of hers.
        bob.read(&chat, 7, MessageKind::Application, alice.say(&chat, 30, edit("At eight")));
        bob.read(&chat, 8, MessageKind::Application, alice.say(&chat, 31, vote()));
        assert_eq!((count("text = 'At eight'"), votes()), (1, 1));
    }

    fn goes_by(name: &str, changed_at_ms: i64) -> Body {
        Body::Profile(Profile { name: name.into(), changed_at_ms, ..Profile::default() })
    }

    /// What a device shows for someone.
    fn shown(device: &Device, username: &str) -> String {
        crate::names::Names::of(&device.conn).unwrap().show(username).to_string()
    }

    /// One of their devices still has a version from before names. It says
    /// how they look now and then, and nothing of the rest.
    #[test]
    fn an_older_app_takes_no_name_away() {
        let (phone, bob) = (Device::first(1, "alice"), Device::first(2, "bob"));
        let mac = phone.linked_by(&phone.signer);
        let (mut group, welcome) = phone.invite(Kind::Group, &bob);
        let chat = bob.join(&welcome).unwrap();
        let (commit, welcome) = phone.add(&mut group, &mac);
        mac.join(&welcome).unwrap();
        bob.read(&chat, 1, MessageKind::Commit, commit);
        let mut seq = 0;
        let mut hears = |from: &Device, body: Body| {
            seq += 1;
            bob.read(&chat, seq, MessageKind::Application, from.say(&chat, seq as u8, body));
            shown(&bob, "alice")
        };
        let looks = |avatar: &str| Body::Profile(Profile { avatar: avatar.into(), ..Profile::default() });
        assert_eq!(hears(&mac, looks("fox")), "alice");
        assert_eq!(hears(&phone, goes_by("Alice", 50)), "Alice");
        assert_eq!(hears(&mac, looks("owl")), "Alice");
        // From two of their devices at once, and in the wrong order.
        assert_eq!(hears(&mac, goes_by("Ali", 40)), "Alice");
        assert_eq!(hears(&phone, goes_by("Alice Rao", 50)), "Alice Rao");
        assert_eq!(hears(&mac, goes_by("", 60)), "alice");
    }

    /// Someone in a group brings in a device that says it's a friend of ours,
    /// or us.
    #[test]
    fn nobody_in_a_group_can_change_how_someone_else_looks() {
        let (alice, bob) = (Device::first(1, "alice"), Device::first(2, "bob"));
        let mallory = Device::first(3, "mallory");
        let (mut group, welcome) = mallory.invite(Kind::Group, &bob);
        let chat = bob.join(&welcome).unwrap();
        let mut seq = 0;
        let mut joins = |fake: &Device| {
            let (commit, welcome) = mallory.add(&mut group, fake);
            fake.join(&welcome).unwrap();
            bob.read(&chat, 1, MessageKind::Commit, commit);
        };
        let mut hears = |from: &Device, name: &str| {
            seq += 1;
            let said = from.say(&chat, seq as u8, goes_by(name, i64::MAX - 100 + seq as i64));
            bob.read(&chat, seq, MessageKind::Application, said);
        };
        let us = Device::first(2, "bob");
        joins(&us);
        hears(&us, "Bobby");
        assert_eq!(shown(&bob, "bob"), "bob");
        // With our name, and an id of their own.
        let namesake = Device::first(9, "bob");
        joins(&namesake);
        hears(&namesake, "Bobby");
        assert_eq!(shown(&bob, "bob"), "bob");

        // Bob doesn't know alice yet.
        let fake = Device::first(1, "alice");
        joins(&fake);
        hears(&fake, "Not Alice");
        assert_eq!(shown(&bob, "alice"), "Not Alice");
        // Their own chat says who she is.
        let (_, welcome) = alice.invite(Kind::Direct, &bob);
        let theirs = bob.join(&welcome).unwrap();
        assert_eq!(shown(&bob, "alice"), "alice");
        bob.read(&theirs, 1, MessageKind::Application, alice.say(&theirs, 1, goes_by("Alice", 5)));
        hears(&fake, "Not Alice");
        assert_eq!(shown(&bob, "alice"), "Alice");
    }

    /// Anyone can make keys and give them a connector's id, and our name.
    #[test]
    fn a_connector_is_ours_only_if_we_let_it_in() {
        let phone = Device::first(1, "alice");
        let stranger = Device::first(2, "mallory");
        let what = |other: &Device| {
            let Account { account_id, username, device, .. } = &other.account;
            let credential = keys::credential(account_id, username, &other.signer, device.as_ref());
            let (identity, key) = (keys::identity_of(&credential.credential).unwrap(), other.signer.public());
            assert!(keys::is_connector(&identity, key));
            phone.with(|ctx| Ok((ctx.is_ours(&identity, key), ctx.is_our_device(&identity, key)))).unwrap()
        };
        assert_eq!(what(&phone.connector_by(&phone.signer)), (true, false));
        assert_eq!(what(&phone.connector_by(&stranger.signer)), (false, false));
        assert_eq!(what(&stranger.connector_by(&stranger.signer)), (false, false));
    }
}
