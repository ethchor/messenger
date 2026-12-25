//! Whether whoever invites us is who they say they are.
//!
//! Anyone can leave an invitation where someone's invitations go, and write
//! any name and account into it. When we invite someone, the server says
//! whose key is whose, and an invitation is held to the same: it's taken only
//! if the server has the key behind it under the name it gives.
//!
//! Asking tells the server who we asked about, so we don't ask when we know:
//! our own key vouches for our own devices, and someone we have a 1:1 chat
//! with is the same person as long as their key is the same.

use std::{collections::HashMap, sync::atomic::Ordering};

use messenger_protocol::{b64, normalize_username};
use serde::{Deserialize, Serialize};

use crate::{
    client::{meta_key, Client, Ctx},
    mls::{self as group_ops, MemberInfo},
    store, Error, Result,
};

/// How long invitations wait once the server couldn't say who one is from.
const WAIT_MS: i64 = 15_000;
/// Most invitations held back, in all and for one chat, and for how long: the
/// server keeps what's in the chat no longer either.
const MAX_HELD: usize = 12;
const MAX_HELD_PER_CHAT: usize = 3;
const HOLD_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// Why an invitation wasn't taken.
pub(crate) enum NotTaken {
    /// It's no good, or this device can't store it now.
    Refused(Error),
    /// The server has to say first whether this is really them.
    Ask(Box<MemberInfo>),
    /// It's to a later state of a chat we're in (see [`hold`]).
    Later { chat: Vec<u8>, epoch: u64 },
}

impl<E: Into<Error>> From<E> for NotTaken {
    fn from(e: E) -> Self {
        Self::Refused(e.into())
    }
}

/// An account's id and key.
type Entry = (Vec<u8>, Vec<u8>);

/// What the server said about the names on the invitations being read: whose
/// each is, or that nobody goes by it.
#[derive(Default)]
pub(crate) struct Directory(HashMap<String, Option<Entry>>);

impl Directory {
    pub fn says(&mut self, username: &str, account: Option<Entry>) {
        self.0.insert(username.to_string(), account);
    }

    /// Whether `by`, who isn't one of us, may invite us: whether they are who
    /// they say.
    pub fn check(&self, ctx: &Ctx<'_>, by: &MemberInfo) -> Result<(), NotTaken> {
        if have_chat_with(ctx, by)? {
            return Ok(());
        }
        let name = &by.identity.username;
        // Not one the server could have, nor one to put into an address.
        if normalize_username(name).ok().as_ref() != Some(name) {
            return Err(Error::Mls("nobody can have the username it's from".into()).into());
        }
        match self.0.get(name) {
            None => Err(NotTaken::Ask(Box::new(by.clone()))),
            Some(Some((id, key))) if *id == by.identity.account_id && *key == by.account_key() => Ok(()),
            Some(_) => Err(Error::Mls(format!("it says it's from {name}, but isn't")).into()),
        }
    }
}

/// An invitation to a chat we're in, to a later state of it than ours.
#[derive(Serialize, Deserialize)]
struct Held {
    chat: String,
    epoch: u64,
    at_ms: i64,
    #[serde(with = "b64")]
    welcome: Vec<u8>,
}

/// Holds an invitation back: we may have been taken out of the chat and let in
/// again while this device was off. What's in the chat says so, but it may
/// take a while to read, and nothing that comes after may wait for it.
pub(crate) fn hold(ctx: &Ctx<'_>, chat: &[u8], epoch: u64, welcome: &[u8]) -> Result<()> {
    let mut held = held(ctx)?;
    let chat = hex::encode(chat);
    held.push(Held { chat: chat.clone(), epoch, at_ms: ctx.now, welcome: welcome.to_vec() });
    // The latest are the likeliest.
    while held.iter().filter(|h| h.chat == chat).count() > MAX_HELD_PER_CHAT {
        let first = held.iter().position(|h| h.chat == chat);
        held.remove(first.unwrap_or_default());
    }
    let too_many = held.len().saturating_sub(MAX_HELD);
    held.drain(..too_many);
    keep_held(ctx, &held)
}

/// The invitations held back whose time has come, the latest first: this
/// device isn't in the chat any more, or can't follow it. Lets go of those
/// that turned out to be for nothing: it was still in the chat at that point.
pub(crate) fn release(ctx: &Ctx<'_>) -> Result<Vec<Vec<u8>>> {
    let mut released = Vec::new();
    let (held, mut still) = (held(ctx)?, Vec::new());
    let before = held.len();
    for invitation in held {
        let chat = hex::decode(&invitation.chat).unwrap_or_default();
        let Some(conv) = store::conversation(ctx.conn, &chat)? else { continue };
        let in_it = conv.active && !store::fell_behind(ctx.conn, &chat)?;
        if conv.epoch >= invitation.epoch || (in_it && ctx.now - invitation.at_ms > HOLD_MS) {
            continue;
        }
        if !in_it {
            released.insert(0, invitation.welcome.clone());
        }
        still.push(invitation);
    }
    if still.len() < before {
        keep_held(ctx, &still)?;
    }
    Ok(released)
}

/// An invitation that was held back has been read.
pub(crate) fn let_go(ctx: &Ctx<'_>, welcome: &[u8]) -> Result<()> {
    let mut held = held(ctx)?;
    held.retain(|h| h.welcome != welcome);
    keep_held(ctx, &held)
}

fn held(ctx: &Ctx<'_>) -> Result<Vec<Held>> {
    let json = store::meta_get(ctx.conn, meta_key::HELD_INVITATIONS)?;
    Ok(json.map(|json| serde_json::from_slice(&json)).transpose()?.unwrap_or_default())
}

fn keep_held(ctx: &Ctx<'_>, held: &[Held]) -> Result<()> {
    if held.is_empty() {
        return store::meta_delete(ctx.conn, meta_key::HELD_INVITATIONS);
    }
    store::meta_set(ctx.conn, meta_key::HELD_INVITATIONS, &serde_json::to_vec(held)?)
}

/// Whether we have a 1:1 chat with exactly this person.
fn have_chat_with(ctx: &Ctx<'_>, person: &MemberInfo) -> Result<bool> {
    for chat in store::unmerged_directs_with(ctx.conn, &person.identity.username)? {
        let group = group_ops::load_group(ctx.provider, &chat.id)?;
        if group_ops::members(&group).iter().any(|m| m.is_same_person(person)) {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Client {
    /// Asks the server who has a username. If it can't say now, invitations
    /// wait a while, so that nothing else is held up.
    pub(crate) fn look_up_inviter(&self, username: &str, directory: &mut Directory) -> Result<()> {
        let account = match self.api.directory(username) {
            Ok(entry) => (entry.username == username).then_some((entry.account_id, entry.identity_key)),
            Err(Error::UserNotFound(_)) => None,
            Err(e) => {
                self.invitations_wait.store(self.now() + WAIT_MS, Ordering::Relaxed);
                return Err(e);
            }
        };
        directory.says(username, account);
        Ok(())
    }

    /// Whether any invitation is held back.
    pub(crate) fn holds_invitations(&self) -> Result<bool> {
        Ok(store::meta_get(&self.lock()?.conn, meta_key::HELD_INVITATIONS)?.is_some())
    }

    /// Whether to fetch invitations now.
    pub(crate) fn reads_invitations(&self) -> bool {
        // They don't wait for longer because the clock was set back.
        !(1..=WAIT_MS).contains(&(self.invitations_wait.load(Ordering::Relaxed) - self.now()))
    }
}

#[cfg(test)]
mod tests {
    use messenger_protocol::v1::group_meta::Kind;

    use super::*;
    use crate::engine::tests::Device;

    #[test]
    fn invitations_wait_until_this_device_is_out() {
        let alice = Device::first(1, "alice");
        let (chat, others) = (alice.make(Kind::Group), [(); 5].map(|()| alice.make(Kind::Group)));
        let test = |ctx: &Ctx<'_>| {
            let waiting = |ctx| -> Vec<u64> { held(ctx).unwrap().iter().map(|h| h.epoch).collect() };
            for epoch in 3..8 {
                hold(ctx, &chat, epoch, &[epoch as u8])?;
            }
            // The latest few of each chat, and nothing is read while it's in.
            assert_eq!((waiting(ctx), release(ctx)?.len()), (vec![5, 6, 7], 0));
            store::set_fell_behind(ctx.conn, &chat, store::behind::AWAY)?;
            assert_eq!(release(ctx)?, [[7], [6], [5]]);
            let_go(ctx, &[7])?;
            assert_eq!(waiting(ctx), [5, 6]);
            // It got in, and that at a later point.
            ctx.conn.execute("UPDATE conversations SET epoch = 6, fell_behind = 0 WHERE id = ?1", [&chat])?;
            assert_eq!((release(ctx)?.len(), waiting(ctx)), (0, vec![]));

            // A month later they'd be for nothing, unless it's out by then.
            hold(ctx, &chat, 9, b"stays in")?;
            hold(ctx, &others[0], 9, b"is out")?;
            store::set_fell_behind(ctx.conn, &others[0], store::behind::AWAY)?;
            hold(ctx, b"no such chat", 9, b"unknown")?;
            release(ctx)?;
            assert_eq!(waiting(ctx), [9, 9]);
            let later = Ctx { now: ctx.now + HOLD_MS + 1, ..*ctx };
            assert_eq!((release(&later)?, waiting(ctx)), (vec![b"is out".to_vec()], vec![9]));

            // Not more than so many in all.
            for (n, chat) in others.iter().enumerate() {
                for epoch in 1..4 {
                    hold(ctx, chat, n as u64 * 10 + epoch, b"one of many")?;
                }
            }
            assert_eq!(waiting(ctx).len(), MAX_HELD);
            assert_eq!((waiting(ctx)[0], waiting(ctx)[MAX_HELD - 1]), (11, 43));
            Ok(())
        };
        alice.with(test).unwrap();
    }
}
