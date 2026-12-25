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

use messenger_protocol::normalize_username;

use crate::{
    client::{Client, Ctx},
    mls::{self as group_ops, MemberInfo},
    store, Error, Result,
};

/// How long invitations wait once the server couldn't say who one is from.
const WAIT_MS: i64 = 15_000;

/// Why an invitation wasn't taken.
pub(crate) enum NotTaken {
    /// It's no good, or this device can't store it now.
    Refused(Error),
    /// The server has to say first whether this is really them.
    Ask(Box<MemberInfo>),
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

    /// Whether to fetch invitations now.
    pub(crate) fn reads_invitations(&self) -> bool {
        // They don't wait for longer because the clock was set back.
        !(1..=WAIT_MS).contains(&(self.invitations_wait.load(Ordering::Relaxed) - self.now()))
    }
}
