//! Sending what waits in the outbox.
//!
//! Each post is a trip to the server, and on some networks a trip takes a
//! second. So what people did goes before what nobody waits for, several
//! chats' at once, and no two threads post the same thing. Within a mailbox
//! they go one after the other, in the order they were encrypted in: a device
//! can't read one that comes long after those encrypted after it.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::{atomic::Ordering, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use messenger_protocol::{
    api::{MessageKind, PostMessage},
    v1::content::Body,
};
use tls_codec::Serialize as _;

use crate::{
    api::PostResult,
    client::{Client, Ctx},
    disappearing,
    engine::{lose_commit, system_message},
    error::mls,
    expenses, info, later, mls as group_ops,
    rules::{self, LastWord},
    store::{self, message_status, op_state, outbox_state, rank},
    Error, Result,
};

/// Most mailboxes posted to at once, by all threads. Each takes a connection,
/// and a new one takes two trips before its first post: what comes up
/// meanwhile is sooner there over the next one that's free.
const MOST_AT_ONCE: usize = 4;
/// Most messages encrypted in one go: nothing else is read or kept meanwhile.
const SEALED_AT_ONCE: usize = 16;
/// How long a post keeps others away from its mailbox. One that takes longer
/// may be on a connection that's gone, and does no harm posted again: the
/// server takes it once.
const TURN_LASTS: Duration = Duration::from_secs(5);
/// How often a refused invitation is posted again before it waits for the
/// next sync.
const INVITATION_TRIES: usize = 3;

/// When this goes, if a lot waits.
pub(crate) fn rank_of(body: Option<&Body>) -> i64 {
    match body {
        Some(Body::CallOffer(_) | Body::CallAnswer(_) | Body::CallEnd(_) | Body::CallJoin(_) | Body::CallMoved(_)) => {
            rank::CALL
        }
        Some(Body::Typing(_) | Body::Receipt(_) | Body::Location(_)) => rank::SOON,
        Some(
            Body::Delivered(_)
            | Body::Profile(_)
            | Body::Wake(_)
            | Body::Abilities(_)
            | Body::DeviceSync(_)
            | Body::Balances(_)
            | Body::AskBalances(_),
        ) => rank::ANY_TIME,
        _ => rank::FIRST,
    }
}

// ---- one thread at a time ----

/// Whose turn it is to post to a mailbox, for those posted to right now.
#[derive(Default)]
pub(crate) struct Turns {
    taken: Mutex<Taken>,
    given_back: Condvar,
}

#[derive(Default)]
struct Taken {
    /// By mailbox: which turn it is, and since when.
    now: HashMap<Vec<u8>, (u64, Instant)>,
    /// Turns there have been, to tell them apart.
    turns: u64,
    /// Goes up when one is given back.
    given_back: u64,
}

/// A mailbox only we post to, until this is dropped.
struct Turn<'a> {
    turns: &'a Turns,
    mailbox: Vec<u8>,
    number: u64,
}

impl Taken {
    /// How long the turns have lasted that still count.
    fn lasted(&self) -> impl Iterator<Item = Duration> + '_ {
        self.now.values().map(|(_, since)| since.elapsed()).filter(|lasted| *lasted < TURN_LASTS)
    }

    fn is_free(&self, mailbox: &[u8]) -> bool {
        self.now.get(mailbox).is_none_or(|(_, since)| since.elapsed() >= TURN_LASTS)
    }
}

impl Turns {
    fn lock(&self) -> MutexGuard<'_, Taken> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self, mailbox: &[u8]) -> Option<Turn<'_>> {
        let mut taken = self.lock();
        if !taken.is_free(mailbox) || taken.lasted().count() >= MOST_AT_ONCE {
            return None;
        }
        taken.turns += 1;
        let number = taken.turns;
        taken.now.insert(mailbox.to_vec(), (number, Instant::now()));
        Some(Turn { turns: self, mailbox: mailbox.to_vec(), number })
    }

    /// Waits until more turns have been given back than `seen`, or one has
    /// lasted too long.
    fn wait(&self, seen: u64) {
        let taken = self.lock();
        if let Some(longest) = taken.lasted().max() {
            let _ = self.given_back.wait_timeout_while(taken, TURN_LASTS - longest, |t| t.given_back == seen);
        }
    }

    /// Nobody waits for what's being posted now: its connection is gone.
    pub(crate) fn forget(&self) {
        let mut taken = self.lock();
        taken.now.clear();
        taken.given_back += 1;
        self.given_back.notify_all();
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut taken = self.turns.lock();
        // Someone else may have taken over.
        if taken.now.get(&self.mailbox).is_some_and(|(number, _)| *number == self.number) {
            taken.now.remove(&self.mailbox);
            taken.given_back += 1;
            self.turns.given_back.notify_all();
        }
    }
}

// ---- sending ----

/// A mailbox with something to post.
struct Post {
    mailbox: Vec<u8>,
    /// The chat with something still to encrypt for it.
    chat: Option<Vec<u8>>,
    ready: bool,
    rank: i64,
    oldest: i64,
}

enum Next<'a> {
    /// This one, and how many others nobody posts to.
    Post(Post, Turn<'a>, usize),
    /// Other threads are at it. With how many turns had been given back.
    Others(u64),
    Nothing,
}

/// What to send.
#[derive(Clone, Copy, Default)]
pub(crate) enum What<'a> {
    #[default]
    Everything,
    /// What people did, and what has to go before it.
    FirstOnly,
    /// What starts, answers or ends a call, and what has to go before it.
    CallsOnly,
    /// What's for this chat.
    In(&'a [u8]),
}

/// One go at sending, by one or more threads.
#[derive(Default)]
struct Go<'a> {
    what: What<'a>,
    so_far: Mutex<SoFar>,
}

#[derive(Default)]
struct SoFar {
    /// Mailboxes that wouldn't take what's next for them.
    refused: HashSet<Vec<u8>>,
    /// Chats where nothing can be encrypted until a commit comes in.
    held_up: HashSet<Vec<u8>>,
    /// Commits other threads were posting.
    others_commits: HashSet<i64>,
    committed: bool,
    over: bool,
    failed: Option<Error>,
}

impl Go<'_> {
    fn so_far(&self) -> MutexGuard<'_, SoFar> {
        self.so_far.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Posting to `mailbox` failed. The first error is the one that's told.
    fn failed(&self, mailbox: &[u8], e: Error) {
        let mut so_far = self.so_far();
        match e {
            // It's about that one; the others may go.
            Error::Server { status: 400..=499, .. } | Error::Mls(_) => {
                so_far.refused.insert(mailbox.to_vec());
            }
            _ => so_far.over = true,
        }
        so_far.failed.get_or_insert(e);
    }
}

impl Client {
    /// Posts everything that is ready, until nothing more can be posted.
    /// Returns whether a commit of ours was accepted.
    pub(crate) fn flush(&self) -> Result<bool> {
        self.send_out(What::Everything)
    }

    /// [`Self::flush`], for less than everything. What other threads are
    /// posting of that has gone too, or failed, by the time it returns.
    pub(crate) fn send_out(&self, what: What<'_>) -> Result<bool> {
        let go = Go { what, ..Go::default() };
        while !go.so_far().over {
            match self.next_post(&go) {
                Ok(Next::Post(post, turn, others)) => {
                    // With a connection of its own, another thread is worth it
                    // from the third mailbox on.
                    let helpers = (others + 1).div_ceil(2).min(MOST_AT_ONCE) - 1;
                    std::thread::scope(|s| {
                        for _ in 0..helpers {
                            s.spawn(|| self.help_out(&go));
                        }
                        self.post(&go, post, turn);
                        if helpers > 0 {
                            self.help_out(&go);
                        }
                    });
                }
                Ok(Next::Others(seen)) => self.turns.wait(seen),
                Ok(Next::Nothing) => break,
                Err(e) => return Err(e),
            }
        }
        let so_far = go.so_far.into_inner().unwrap_or_else(PoisonError::into_inner);
        if let Some(e) = so_far.failed {
            return Err(e);
        }
        let mut committed = so_far.committed;
        for commit in so_far.others_commits {
            // Once it's back there's no row any more.
            let row = store::outbox_row(&self.lock()?.conn, commit)?;
            committed |= row.is_none_or(|row| row.state == outbox_state::ACCEPTED);
        }
        Ok(committed)
    }

    /// Posts along until all that's left is being posted.
    fn help_out(&self, go: &Go<'_>) {
        while !go.so_far().over {
            match self.next_post(go) {
                Ok(Next::Post(post, turn, _)) => self.post(go, post, turn),
                // The thread that asked for help meets the same error.
                Ok(_) | Err(_) => return,
            }
        }
    }

    /// What to post next. It looks anew each time, as something more urgent
    /// may have come up.
    fn next_post(&self, go: &Go<'_>) -> Result<Next<'_>> {
        let seen = self.turns.lock().given_back;
        let state = self.lock()?;
        let mut waiting = store::waiting_to_go(&state.conn)?;
        if let What::In(chat) = go.what {
            waiting.retain(|row| row.conversation_id == chat);
        }
        let mut so_far = go.so_far();
        let mut posts: BTreeMap<Vec<u8>, Post> = BTreeMap::new();
        let mut not_yet: HashSet<&[u8]> = HashSet::new();
        for row in &waiting {
            // Invitations reach someone in the order they were made in, our
            // devices' own group first, though their commits go at once.
            if let Some(commit_goes_to) = &row.behind {
                if !so_far.refused.contains(commit_goes_to) && !posts.contains_key(&row.mailbox) {
                    not_yet.insert(&row.mailbox);
                }
                continue;
            }
            let held_up = !row.ready && so_far.held_up.contains(&row.conversation_id);
            if held_up || so_far.refused.contains(&row.mailbox) || not_yet.contains(row.mailbox.as_slice()) {
                continue;
            }
            let post = posts.entry(row.mailbox.clone()).or_insert_with(|| Post {
                mailbox: row.mailbox.clone(),
                chat: None,
                ready: false,
                rank: row.rank,
                oldest: row.id,
            });
            post.ready |= row.ready;
            post.rank = post.rank.min(row.rank);
            if !row.ready {
                post.chat = Some(row.conversation_id.clone());
            }
        }
        let least = match go.what {
            What::Everything | What::In(_) => rank::ANY_TIME,
            What::FirstOnly => rank::FIRST,
            What::CallsOnly => rank::CALL,
        };
        let mut posts: Vec<Post> = posts.into_values().filter(|post| post.rank <= least).collect();
        posts.sort_by_key(|p| (p.rank, p.oldest));
        let (mut next, mut free, mut taken) = (None, 0, HashSet::new());
        for post in posts {
            if next.is_some() {
                free += usize::from(self.turns.lock().is_free(&post.mailbox));
            } else if let Some(turn) = self.turns.take(&post.mailbox) {
                next = Some((post, turn));
            } else {
                taken.insert(post.mailbox);
            }
        }
        Ok(match next {
            Some((post, turn)) => Next::Post(post, turn, free),
            None if taken.is_empty() => Next::Nothing,
            None => {
                let theirs = waiting.iter().filter(|row| row.commit && row.ready && taken.contains(&row.mailbox));
                so_far.others_commits.extend(theirs.map(|row| row.id));
                Next::Others(seen)
            }
        })
    }

    fn post(&self, go: &Go<'_>, post: Post, _turn: Turn<'_>) {
        if let Err(e) = self.post_to(go, &post) {
            go.failed(&post.mailbox, e);
        }
    }

    /// Posts the next message for a mailbox, encrypted first if it has to be.
    fn post_to(&self, go: &Go<'_>, post: &Post) -> Result<()> {
        if let (false, Some(chat)) = (post.ready, &post.chat) {
            if !self.seal(chat)? {
                go.so_far().held_up.insert(chat.clone());
                return Ok(());
            }
        }
        let (row, wake) = {
            let state = self.lock()?;
            let Some(row) = store::next_ready(&state.conn, &post.mailbox)? else { return Ok(()) };
            // Wake the others' devices for messages worth a notification.
            let me = state.account.as_ref().map(|a| a.account_id.as_slice()).unwrap_or_default();
            let wake = match &row.content_id {
                _ if !row.notify => Vec::new(),
                _ if row.ring => store::ring_tokens(&state.conn, &row.conversation_id, me)?,
                Some(content_id) => {
                    let quiet = rules::of(&state.conn, &row.conversation_id)?.known.quiet;
                    store::wake_tokens_for_message(&state.conn, &row.conversation_id, content_id, me, quiet)?
                }
                None => store::wake_tokens(&state.conn, &row.conversation_id)?,
            };
            (row, wake)
        };
        let kind = MessageKind::from_i64(row.kind).ok_or_else(|| Error::Internal("bad outbox kind".into()))?;
        let message = |prev_commit_seq| PostMessage {
            client_msg_id: row.client_msg_id.clone(),
            kind,
            prev_commit_seq,
            payload: row.payload.clone().unwrap_or_default(),
            wake: wake.clone(),
            ring: row.ring,
        };
        let mut answer = self.post_and_wake(&post.mailbox, message(row.prev_commit_seq))?;
        // An invitation has no place among commits. But anyone can leave a
        // commit where someone's invitations go, and a server that isn't up to
        // date then refuses all that don't name it.
        for _ in 0..INVITATION_TRIES {
            match answer {
                PostResult::Conflict(latest) if kind == MessageKind::Welcome => {
                    answer = self.post_and_wake(&post.mailbox, message(latest))?;
                }
                _ => break,
            }
        }
        match answer {
            PostResult::Accepted(seq) => {
                if kind == MessageKind::Commit {
                    self.checkpoint("commit-accepted")?;
                    go.so_far().committed = true;
                }
                if self.with_tx(|ctx| on_accepted(ctx, row.id, seq))? {
                    self.shows_news.store(true, Ordering::Relaxed);
                }
            }
            PostResult::Conflict(_) => {
                self.with_tx(|ctx| on_conflict(ctx, row.id))?;
                if kind == MessageKind::Welcome {
                    go.so_far().refused.insert(post.mailbox.clone());
                }
            }
        }
        Ok(())
    }

    /// Encrypts what's next in a chat. Returns false if nothing can be now: a
    /// commit has to come in first.
    fn seal(&self, chat: &[u8]) -> Result<bool> {
        let (went, news) = self.with_tx(|ctx| seal_next(ctx, chat))?;
        if news {
            self.shows_news.store(true, Ordering::Relaxed);
        }
        Ok(went)
    }
}

/// Returns whether anything became of what's queued in a chat, and whether
/// the chat shows that.
fn seal_next(ctx: &Ctx<'_>, chat: &[u8]) -> Result<(bool, bool)> {
    let conv = store::conversation(ctx.conn, chat)?;
    let conv = match conv {
        Some(conv) if conv.active => conv,
        conv => {
            let mut news = false;
            for row in store::next_queued(ctx.conn, chat, SEALED_AT_ONCE)? {
                store::delete_outbox(ctx.conn, row.id)?;
                if let (Some(conv), Some(content_id)) = (&conv, &row.content_id) {
                    news |= store::set_message_status(ctx.conn, &conv.id, content_id, message_status::FAILED)?;
                }
            }
            return Ok((true, news));
        }
    };
    // What's ready goes first: it was encrypted earlier. Another thread may
    // have done that just now, if our turn is over.
    if store::next_ready(ctx.conn, &conv.mailbox)?.is_some() {
        return Ok((true, false));
    }
    if store::pending_commit_row(ctx.conn, &conv.id)?.is_some() {
        return Ok((false, false));
    }
    let mut group = group_ops::load_group(ctx.provider, &conv.id)?;
    // MLS takes no application messages while proposals wait for a commit;
    // ours go out once someone commits them.
    if group.pending_commit().is_some() || group.has_pending_proposals() {
        return Ok((false, false));
    }
    let mut news = false;
    // What to say about those that don't go, once each.
    let mut notices: BTreeSet<&str> = BTreeSet::new();
    for row in store::next_queued(ctx.conn, &conv.id, SEALED_AT_ONCE)? {
        let plaintext = row.plaintext.as_deref().ok_or_else(|| Error::Internal("queued row without content".into()))?;
        let (plaintext, notice) = match rules::last_word(ctx, &conv.id, plaintext)? {
            LastWord::Stays(notice) => (None, notice),
            LastWord::Goes(plaintext) => match expenses::last_word(ctx, &conv, &group, plaintext)? {
                None => (None, Some("Not sent: someone in this expense isn’t in the chat any more")),
                plaintext => (plaintext, None),
            },
        };
        let Some(plaintext) = plaintext else {
            store::delete_outbox(ctx.conn, row.id)?;
            if let Some(content_id) = &row.content_id {
                news |= store::set_message_status(ctx.conn, &conv.id, content_id, message_status::FAILED)?;
            }
            notices.extend(notice);
            continue;
        };
        let message = group.create_message(ctx.provider, ctx.signer, &plaintext).map_err(mls)?;
        let bytes = message.tls_serialize_detached().map_err(mls)?;
        store::set_outbox_ready(ctx.conn, row.id, &conv.mailbox, conv.epoch, conv.prev_commit_seq, &bytes)?;
        // Everyone else in this epoch gets it: those people (not devices) have
        // to read it for "read by everyone".
        if let Some(content_id) = &row.content_id {
            let others = group_ops::people(&group).len().saturating_sub(1) as u32;
            store::set_message_recipients(ctx.conn, &conv.id, content_id, others)?;
            disappearing::sealed(ctx, &conv.id, content_id)?;
            info::sealed(ctx, &conv.id, content_id, &group)?;
        }
    }
    for notice in &notices {
        system_message(ctx, &conv.id, None, notice, None)?;
    }
    Ok((true, news || !notices.is_empty()))
}

/// Returns whether that's news about a message the app shows.
fn on_accepted(ctx: &Ctx<'_>, row_id: i64, seq: u64) -> Result<bool> {
    let Some(row) = store::outbox_row(ctx.conn, row_id)? else { return Ok(false) };
    if row.state != outbox_state::READY {
        return Ok(false); // another thread posted it too
    }
    match MessageKind::from_i64(row.kind) {
        Some(MessageKind::Commit) => {
            store::set_outbox_accepted(ctx.conn, row.id, seq)?;
            store::release_dependents(ctx.conn, row.id)?;
        }
        Some(MessageKind::Application) => {
            store::set_outbox_accepted(ctx.conn, row.id, seq)?;
            if let Some(content_id) = &row.content_id {
                let news = store::set_message_status(ctx.conn, &row.conversation_id, content_id, message_status::SENT)?;
                if let Some(epoch) = row.epoch {
                    store::set_message_position(ctx.conn, &row.conversation_id, content_id, epoch, seq)?;
                }
                disappearing::sent(ctx, &row.conversation_id, content_id)?;
                later::sent(ctx, content_id)?;
                return Ok(news);
            }
        }
        // Kept until it comes back, so the echo isn't processed as someone
        // else's proposal.
        Some(MessageKind::Proposal) => store::set_outbox_accepted(ctx.conn, row.id, seq)?,
        _ => store::delete_outbox(ctx.conn, row.id)?,
    }
    Ok(false)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::OutboxRow;

    #[test]
    fn a_mailbox_is_one_threads_at_a_time() {
        let turns = Turns::default();
        let turn = turns.take(b"a").unwrap();
        assert!(turns.take(b"a").is_none());
        assert!(turns.take(b"b").is_some());
        let seen = turns.lock().given_back;
        let began = Instant::now();
        std::thread::scope(|s| {
            s.spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                drop(turn);
            });
            turns.wait(seen);
        });
        assert!(began.elapsed() < TURN_LASTS);
        assert!(turns.take(b"a").is_some());
        // With nothing to wait for it doesn't.
        let seen = turns.lock().given_back;
        turns.wait(seen);
        // No more at once than there are connections.
        let all: Vec<_> = (0..MOST_AT_ONCE).map(|n| turns.take(&[n as u8]).unwrap()).collect();
        assert!(turns.take(b"b").is_none());
        drop(all);
        assert!(turns.take(b"b").is_some());
    }

    /// Two groups let the same person in, and the first one's commit takes
    /// longer. If it's our own device, the first is our devices' own group, and
    /// what's told there goes by who is in it.
    #[test]
    fn invitations_go_in_the_order_they_were_made() {
        let dir = tempfile::tempdir().unwrap();
        let client = Client::open(dir.path(), "http://127.0.0.1:1").unwrap();
        let keep = |kind: MessageKind, state, mailbox: &[u8], depends_on| {
            let row = OutboxRow {
                id: 0,
                conversation_id: mailbox.to_vec(),
                kind: kind.as_i64(),
                state,
                mailbox: Some(mailbox.to_vec()),
                client_msg_id: vec![0; 16],
                prev_commit_seq: None,
                payload: Some(vec![0]),
                plaintext: None,
                content_id: None,
                depends_on,
                op_id: None,
                epoch: None,
                seq: None,
                ephemeral: false,
                notify: false,
                ring: false,
            };
            store::insert_outbox(&client.lock().unwrap().conn, &row).unwrap()
        };
        let one = keep(MessageKind::Commit, outbox_state::READY, b"one", None);
        keep(MessageKind::Welcome, outbox_state::BLOCKED, b"inbox", Some(one));
        keep(MessageKind::Commit, outbox_state::READY, b"two", None);
        keep(MessageKind::Welcome, outbox_state::READY, b"inbox", None);
        let go = Go::default();
        let next = || match client.next_post(&go).unwrap() {
            Next::Post(post, turn, _) => Some((String::from_utf8(post.mailbox).unwrap(), turn)),
            _ => None,
        };
        let (first, second) = (next().unwrap(), next().unwrap());
        assert_eq!([first.0.as_str(), second.0.as_str()], ["one", "two"]);
        // The second invitation could go, but it isn't its turn.
        assert!(next().is_none());
        // Unless there won't be a first.
        go.so_far().refused.insert(b"one".to_vec());
        assert_eq!(next().unwrap().0, "inbox");
    }

    #[test]
    fn on_another_network_nobody_waits_for_the_last_one() {
        let turns = Turns::default();
        let old = turns.take(b"a").unwrap();
        turns.forget();
        let new = turns.take(b"a").unwrap();
        // The old one ends as its connection times out.
        drop(old);
        assert!(turns.take(b"a").is_none());
        drop(new);
        assert!(turns.take(b"a").is_some());
    }
}
