//! Coming back after a long time away.
//!
//! The server keeps messages only so long. A device that was away longer may
//! have missed a change to a chat, and can't follow it any more (it "fell
//! behind"). It may also have been invited to chats it never heard of. The
//! others of our devices know better, so it asks them:
//!
//! - **Asking:** it leaves a note in a mailbox that only our devices can find
//!   and read, made from the account key they share. The note says which chats
//!   it follows and which it can't any more, and brings a key package to let
//!   it in with. It asks again now and then, for as long as it takes.
//! - **Letting it back in:** whichever of our devices reads that, and is up
//!   to date itself, lets it into every chat it should be in: in place of its
//!   old self where it fell behind (one commit takes that out and brings it
//!   in), or anew where it's missing. What another of them did already isn't
//!   done again.
//!
//! A device we removed still knows that mailbox. But a note is signed by the
//! device it's from, and only one that's in our devices' own group, and that
//! the server lists too, is let in anywhere. The server alone can't bring one
//! back.

use std::collections::{BTreeMap, BTreeSet};

use hkdf::Hkdf;
use messenger_protocol::{
    api::{Cursor, DeviceInfo, MailboxBatch},
    b64,
};
use openmls::prelude::{KeyPackageRef, LeafNode, LeafNodeIndex, MlsGroup};
use openmls_traits::{storage::StorageProvider, OpenMlsProvider};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use tls_codec::Serialize as _;

use crate::{
    client::{leaving, meta_key, Client, Ctx, Invitee, Op},
    connector::Channel,
    devices::{self, key_pair_bytes},
    error::mls,
    judge::Leaf,
    keys, mls as group_ops,
    store::{self, conversation_kind},
    sync, Error, Result,
};

const VERSION: u32 = 1;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// After asking, it asks again this many days later, and then every so many
/// as the last says.
const AGAIN_DAYS: [i64; 4] = [1, 2, 4, 7];
/// How often it asks when it may be for nothing: about chats it may not have
/// heard of, or one it isn't in that may have ended.
const MOST_GUESSES: u32 = 5;
/// An invitation that's on its way gets this long before it asks, or is asked
/// about.
const PATIENCE_MS: i64 = 60 * 60 * 1000;
/// How long it can be let in with a key package it asked with. The others
/// don't use older ones: longer than the server keeps a note, and shorter.
const KEEPS_KEYS_MS: i64 = 45 * DAY_MS;
const USES_KEYS_MS: i64 = 35 * DAY_MS;
/// When a device was removed, the others look after this long whether it's
/// out of every chat, each at its own moment.
const LOOK_AGAIN_MS: i64 = 10 * 60 * 1000;
/// Most devices whose notes are kept.
const MAX_NOTES: usize = 16;
/// How many of the places it asked for a device remembers.
const MAX_PLACES: usize = 100;
const SIGNED: &[u8] = b"messenger back v1";

/// What a device asks the others.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Note {
    /// Another number would mean that an app like this one mustn't go by it.
    v: u32,
    /// Its clock; a later note takes an earlier one's place.
    at_ms: i64,
    #[serde(with = "b64")]
    device_key: Vec<u8>,
    /// Where its invitations go.
    #[serde(with = "b64")]
    intro_inbox: Vec<u8>,
    /// Lets it in, more than once.
    #[serde(with = "b64")]
    key_package: Vec<u8>,
    /// The chats it follows (hex).
    follows: BTreeSet<String>,
    /// Those it can't any more, and the place it had there (see [`place_of`]).
    behind: BTreeMap<String, String>,
    /// Places it may have been given since, when it asked before.
    asked_for: BTreeSet<String>,
}

/// A note as it goes into the mailbox: its JSON, and the device's signature.
#[derive(Serialize, Deserialize)]
struct Signed {
    #[serde(with = "b64")]
    note: Vec<u8>,
    #[serde(with = "b64")]
    signature: Vec<u8>,
}

impl Signed {
    fn payload(note: &[u8]) -> Vec<u8> {
        [SIGNED, note].concat()
    }

    /// The note, if it's one this app can read, from the device it says.
    fn opened(&self) -> Option<Note> {
        let note: Note = serde_json::from_slice(&self.note).ok()?;
        let signed = keys::verify(&note.device_key, &Self::payload(&self.note), &self.signature);
        (note.v == VERSION && signed).then_some(note)
    }
}

/// How often, and since when, this device has asked about something.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
struct Round {
    since_ms: i64,
    asked_ms: i64,
    times: u32,
}

impl Round {
    fn from(now: i64) -> Self {
        Self { since_ms: now, ..Self::default() }
    }

    fn is_due(&self, now: i64, patience: i64) -> bool {
        let (since, wait) = match self.times as usize {
            0 => (self.since_ms, patience),
            times => (self.asked_ms, AGAIN_DAYS[(times - 1).min(AGAIN_DAYS.len() - 1)] * DAY_MS),
        };
        // It doesn't wait for longer because the clock was set back.
        !(-PATIENCE_MS..wait).contains(&(now - since))
    }

    fn asked(&mut self, now: i64) {
        self.asked_ms = now;
        self.times += 1;
    }
}

/// A key package this device asked with.
#[derive(Clone, Serialize, Deserialize)]
struct Made {
    at_ms: i64,
    /// The place it's let in at with it.
    place: String,
    /// Its private keys, until they're gone.
    keys: Option<KeyPackageRef>,
    /// Itself, until it has gone out.
    #[serde(with = "b64")]
    key_package: Vec<u8>,
}

/// What this device keeps about all this.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// The mailbox it's about: a new account key makes another.
    mailbox: String,
    read_to: u64,
    /// The latest note of each device, by its key, until it's seen to.
    heard: BTreeMap<String, Heard>,
    /// The chats this device should be in and isn't (hex).
    missing: BTreeMap<String, Round>,
    /// It may not have heard of some at all.
    unheard_of: Option<Round>,
    made: Vec<Made>,
    /// The one for the next note.
    next: Option<Made>,
    /// The time in the last one.
    said_at_ms: i64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Heard {
    at_ms: i64,
    note: Option<Note>,
    /// Chats (hex) where it asked to be let in, but has a place it didn't
    /// name: which one, and when that was. Its invitation may be on its way.
    doubts: BTreeMap<String, (String, i64)>,
}

/// The mailbox our devices leave each other word in.
pub(crate) struct DevicesMailbox {
    pub cursor: Cursor,
    channel: Channel,
}

/// Which place a device has in a chat: it's another one each time it's let in,
/// or changes its keys there.
fn place_of(leaf: &LeafNode) -> String {
    hex::encode(Leaf::of(leaf).place)
}

/// The place at `index` in a group.
pub(crate) fn place(group: &MlsGroup, index: LeafNodeIndex) -> Option<String> {
    group.public_group().leaf(index).map(place_of)
}

/// Whether one of our devices is still one: in our devices' own group, as far
/// as this device can follow that.
pub(crate) fn is_still_ours(ctx: &Ctx<'_>, device_key: &[u8]) -> Result<bool> {
    let Some(group) = sync::device_group(ctx)? else { return Ok(false) };
    let members = group_ops::members(&group_ops::load_group(ctx.provider, &group.id)?);
    Ok(members.iter().any(|m| m.signature_key == device_key))
}

/// This device may not know of all its chats: it was away for so long that
/// invitations to it are gone, or that nobody could invite it any more, or it
/// was left out for its old app.
pub(crate) fn may_have_missed_chats(ctx: &Ctx<'_>) -> Result<()> {
    ask_about_all(ctx.conn, ctx.now)
}

/// This device was just linked. Whoever started a chat with us at that moment
/// may not have known of it yet, and the one that adds it to our chats not of
/// that chat. It asks once it's in the others.
pub(crate) fn just_linked(conn: &Connection, now: i64) -> Result<()> {
    ask_about_all(conn, now + PATIENCE_MS)
}

/// This device came into a chat. If one of ours let it in because it asked,
/// that one saw to every chat it knows of, and there's no more to guess.
pub(crate) fn came_in(ctx: &Ctx<'_>, group: &MlsGroup) -> Result<()> {
    let (mut state, here) = (load(ctx.conn)?, place(group, group.own_leaf_index()));
    if state.unheard_of.is_some() && state.made.iter().any(|made| Some(&made.place) == here.as_ref()) {
        state.unheard_of = None;
        save(ctx.conn, &state)?;
    }
    Ok(())
}

fn ask_about_all(conn: &Connection, from: i64) -> Result<()> {
    let mut state = load(conn)?;
    state.unheard_of = Some(Round::from(from));
    save(conn, &state)
}

/// Whether none of our devices but this one is in any chat, going by the
/// server's list: those waiting to be added to ours by this one aren't.
pub(crate) fn is_only_one(ctx: &Ctx<'_>, listed: &[DeviceInfo]) -> Result<bool> {
    let waiting = devices::waiting(ctx.conn)?;
    Ok(listed.iter().all(|d| d.device_key == ctx.signer.public() || waiting.contains(&d.device_id)))
}

/// Nobody could let this device back in any more. If it can't follow our
/// devices' group, that ends here, and the next device we link starts another.
/// What this device has is all there is.
pub(crate) fn only_device_left(ctx: &Ctx<'_>) -> Result<()> {
    for conv in store::conversations(ctx.conn)?.into_iter().filter(|c| c.active && c.kind == conversation_kind::DEVICES)
    {
        if store::fell_behind(ctx.conn, &conv.id)? {
            store::end_conversation_locally(ctx.conn, &conv.id)?;
        }
    }
    store::meta_delete(ctx.conn, meta_key::OUT_OF_STEP)
}

/// Devices of ours aren't in our own group any more: they were removed, or
/// signed out. Whoever saw to that takes them out of our chats as well, but
/// may have gone offline halfway, and another of ours may have been letting
/// one back in at that moment. So each of ours looks again a little later.
pub(crate) fn devices_left(ctx: &Ctx<'_>, device_keys: &[Vec<u8>]) -> Result<()> {
    for key in device_keys {
        forget_device(ctx, key)?;
    }
    let op = serde_json::to_string(&Op::RemoveDevices { device_keys: device_keys.to_vec() })?;
    for conv in store::conversations(ctx.conn)? {
        if conv.active && conv.kind != conversation_kind::DEVICES {
            let op = store::insert_op(ctx.conn, &conv.id, &op)?;
            let own_moment = u64::from_le_bytes(keys::random_bytes()?) % LOOK_AGAIN_MS as u64;
            store::delay_op(ctx.conn, op, ctx.now + LOOK_AGAIN_MS + own_moment as i64)?;
        }
    }
    Ok(())
}

/// One of our devices was removed: nothing it asked for is done any more.
pub(crate) fn forget_device(ctx: &Ctx<'_>, device_key: &[u8]) -> Result<()> {
    let mut state = load(ctx.conn)?;
    if state.heard.remove(&hex::encode(device_key)).is_some() {
        save(ctx.conn, &state)?;
    }
    let brings_it = |op: &str| match serde_json::from_str(op) {
        Ok(Op::LetBack { device, .. }) => device.device_key() == device_key,
        Ok(Op::Add { members }) => members.iter().all(|m| m.device_key() == device_key),
        _ => false,
    };
    let ops = store::pending_ops(ctx.conn, i64::MAX)?;
    let gone: Vec<i64> = ops.iter().filter(|op| brings_it(&op.op)).map(|op| op.id).collect();
    store::delete_open_ops(ctx.conn, &gone)
}

fn load(conn: &Connection) -> Result<State> {
    Ok(match store::meta_get(conn, meta_key::BACK)? {
        Some(json) => serde_json::from_slice(&json)?,
        None => State::default(),
    })
}

/// The same for a mailbox: nothing from before a new account key counts.
fn load_for(conn: &Connection, channel: &Channel) -> Result<State> {
    let (mut state, mailbox) = (load(conn)?, hex::encode(&channel.mailbox));
    if state.mailbox != mailbox {
        if !state.mailbox.is_empty() {
            state = State { unheard_of: state.unheard_of, ..State::default() };
        }
        state.mailbox = mailbox;
        save(conn, &state)?;
    }
    Ok(state)
}

fn save(conn: &Connection, state: &State) -> Result<()> {
    store::meta_set(conn, meta_key::BACK, &serde_json::to_vec(state)?)
}

impl Client {
    /// Our devices' own channel.
    fn devices_channel(&self) -> Result<Channel> {
        let account_key = key_pair_bytes(&self.account_signer()?)?;
        let hk = Hkdf::<Sha256>::new(Some(b"messenger back v1 secret"), &account_key);
        let mut secret = [0u8; 32];
        hk.expand(b"our devices", &mut secret).expect("32 bytes is a valid HKDF length");
        Ok(Channel::new(&secret, "back"))
    }

    /// Where our other devices leave word for this one, if we ever had any.
    pub(crate) fn devices_mailbox(&self) -> Result<Option<DevicesMailbox>> {
        let several = {
            let db = self.lock()?;
            store::conversations(&db.conn)?.iter().any(|c| c.active && c.kind == conversation_kind::DEVICES)
        };
        if !several {
            return Ok(None);
        }
        let channel = self.devices_channel()?;
        let read_to = self.with_tx(|ctx| Ok(load_for(ctx.conn, &channel)?.read_to))?;
        Ok(Some(DevicesMailbox { cursor: Cursor { mailbox: channel.mailbox.clone(), after: read_to }, channel }))
    }

    /// Takes in what our other devices ask.
    pub(crate) fn hear_device(&self, from: &DevicesMailbox, batch: &MailboxBatch) -> Result<()> {
        self.with_tx(|ctx| {
            let mut state = load(ctx.conn)?;
            for message in batch.messages.iter().filter(|m| m.seq > from.cursor.after) {
                if message.seq <= state.read_to {
                    continue;
                }
                state.read_to = message.seq;
                let signed: Option<Signed> = from.channel.open_json(ctx.provider.crypto_ref(), &message.payload);
                let Some(note) = signed.and_then(|s| s.opened()) else { continue };
                let device = hex::encode(&note.device_key);
                let known = state.heard.get(&device).map_or(0, |heard| heard.at_ms);
                if note.device_key == ctx.signer.public() || note.at_ms <= known {
                    continue;
                }
                let heard = state.heard.entry(device).or_default();
                (heard.at_ms, heard.note) = (note.at_ms, Some(note));
                while state.heard.len() > MAX_NOTES {
                    let oldest = state.heard.iter().min_by_key(|(_, h)| h.at_ms).map(|(device, _)| device.clone());
                    state.heard.remove(&oldest.unwrap_or_default());
                }
            }
            if let (true, Some(last)) = (batch.missed && batch.messages.is_empty(), batch.last_seq) {
                state.read_to = state.read_to.max(last);
            }
            save(ctx.conn, &state)
        })
    }

    /// Asks our other devices to let this one back in where it's due, and lets
    /// back in those that asked. Only once this device has caught up. Returns
    /// whether a chat's members are to change.
    pub(crate) fn tend_devices(&self) -> Result<bool> {
        {
            let db = self.lock()?;
            if store::meta_get(&db.conn, meta_key::PENDING_REMOVAL)?.is_some() {
                return Ok(false);
            }
        }
        if let Err(e) = self.ask_to_be_let_back_in() {
            log::warn!("asking our other devices failed, will retry: {e}");
        }
        self.let_devices_back_in()
    }

    // ---- asking ----

    fn ask_to_be_let_back_in(&self) -> Result<()> {
        if !self.with_tx(is_time_to_ask)? {
            return Ok(());
        }
        // The others may have signed out while this one was away.
        let listed = self.our_devices()?;
        let nobody = self.with_tx(|ctx| {
            let nobody = is_only_one(ctx, &listed)?;
            if nobody {
                only_device_left(ctx)?;
                asked(ctx, &mut load(ctx.conn)?)?;
            }
            Ok(nobody)
        })?;
        if nobody {
            return Ok(());
        }
        let channel = self.devices_channel()?;
        let (at_ms, signed) = self.with_tx(|ctx| what_to_ask(ctx, &channel))?;
        self.leave_in(&channel.mailbox, channel.seal(&self.crypto, &serde_json::to_vec(&signed)?)?)?;
        self.with_tx(|ctx| {
            let mut state = load(ctx.conn)?;
            state.said_at_ms = state.said_at_ms.max(at_ms);
            if let Some(next) = state.next.take() {
                state.made.push(Made { key_package: Vec::new(), ..next });
            }
            asked(ctx, &mut state)
        })
    }

    // ---- letting back in ----

    fn let_devices_back_in(&self) -> Result<bool> {
        let asked = {
            let db = self.lock()?;
            store::meta_get(&db.conn, meta_key::BACK)?
                .map(|json| serde_json::from_slice::<State>(&json))
                .transpose()?
                .is_some_and(|state| state.heard.values().any(|heard| heard.note.is_some()))
        };
        // One that can't follow our devices' group itself can't tell who's
        // still one of them: the notes wait.
        if !asked || self.with_tx(|ctx| Ok(sync::device_group(ctx)?.is_none()))? {
            return Ok(false);
        }
        // Whoever removes a device tells the server first, our chats after.
        let listed = self.our_devices()?;
        self.with_tx(|ctx| {
            let mut state = load(ctx.conn)?;
            let mut changed = false;
            for heard in state.heard.values_mut() {
                let Some(note) = heard.note.take() else { continue };
                let too_old = ctx.now - note.at_ms > USES_KEYS_MS;
                let listed = listed.iter().any(|d| d.device_key == note.device_key);
                if !too_old && listed && is_still_ours(ctx, &note.device_key)? {
                    changed |= let_back_in(ctx, &note, &mut heard.doubts)?;
                }
            }
            save(ctx.conn, &state)?;
            Ok(changed)
        })
    }

    /// Our devices, as the server knows them.
    fn our_devices(&self) -> Result<Vec<DeviceInfo>> {
        let (account, _) = self.identity()?;
        Ok(self.api.directory_devices(&account.username)?.devices)
    }
}

/// Keeps note of the chats this device should be in and isn't, and tells
/// whether it's time to ask about any.
fn is_time_to_ask(ctx: &Ctx<'_>) -> Result<bool> {
    let (now, mut state) = (ctx.now, load(ctx.conn)?);
    let (merged, behind) = (store::merged_ids(ctx.conn)?, store::fell_behind_ids(ctx.conn)?);
    let mut missing = BTreeMap::new();
    let mut due = false;
    for conv in store::conversations(ctx.conn)? {
        let fell_behind = conv.active && behind.contains(&conv.id);
        // One that goes on as another isn't missed.
        if merged.contains(&conv.id) || !(fell_behind || conv.not_joined_yet()) {
            continue;
        }
        let chat = hex::encode(&conv.id);
        let round = state.missing.get(&chat).copied().unwrap_or_else(|| Round::from(now));
        due |= if fell_behind {
            let away = store::how_behind(ctx.conn, &conv.id)? == Some(store::behind::AWAY);
            // One that was deleted here is only to be left. If nobody lets it
            // in for that, the others most likely have left it.
            let enough = round.times >= MOST_GUESSES && store::conversation_prefs(ctx.conn, &conv.id)?.hidden;
            !enough && round.is_due(now, if away { 0 } else { PATIENCE_MS })
        } else {
            round.times < MOST_GUESSES && round.is_due(now, PATIENCE_MS)
        };
        missing.insert(chat, round);
    }
    let unheard_of = state.unheard_of.filter(|round| round.times < MOST_GUESSES);
    due |= unheard_of.is_some_and(|round| round.is_due(now, 0));
    if (&missing, &unheard_of) != (&state.missing, &state.unheard_of) {
        (state.missing, state.unheard_of) = (missing, unheard_of);
        save(ctx.conn, &state)?;
    }
    // A linked one had others at least once. It may have been off ever since,
    // and its invitation to our devices' group be gone.
    Ok(due && (ctx.account.device.is_some() || sync::has_other_devices(ctx.conn, ctx.provider)?))
}

/// It has just asked, or there was nobody to ask.
fn asked(ctx: &Ctx<'_>, state: &mut State) -> Result<()> {
    for round in state.missing.values_mut().chain(&mut state.unheard_of) {
        round.asked(ctx.now);
    }
    save(ctx.conn, state)
}

/// The next note, and the time in it. Its key package is kept: if the note
/// doesn't get out, it goes with the next.
fn what_to_ask(ctx: &Ctx<'_>, channel: &Channel) -> Result<(i64, Signed)> {
    let mut state = load_for(ctx.conn, channel)?;
    forget_old_keys(ctx, &mut state)?;
    let next = match state.next.take().filter(|next| ctx.now - next.at_ms < DAY_MS) {
        Some(next) => next,
        None => new_key_package(ctx)?,
    };
    let mut note = Note {
        v: VERSION,
        at_ms: ctx.now.max(state.said_at_ms + 1),
        device_key: ctx.signer.public().to_vec(),
        intro_inbox: ctx.account.intro_inbox.clone(),
        key_package: next.key_package.clone(),
        asked_for: state.made.iter().map(|made| made.place.clone()).collect(),
        ..Note::default()
    };
    state.next = Some(next);
    save(ctx.conn, &state)?;
    let behind = store::fell_behind_ids(ctx.conn)?;
    for conv in store::conversations(ctx.conn)?.into_iter().filter(|c| c.active) {
        let chat = hex::encode(&conv.id);
        if behind.contains(&conv.id) {
            let group = group_ops::load_group(ctx.provider, &conv.id)?;
            note.behind.insert(chat, place(&group, group.own_leaf_index()).unwrap_or_default());
        } else {
            note.follows.insert(chat);
        }
    }
    let json = serde_json::to_vec(&note)?;
    let signature = keys::sign(ctx.signer, &Signed::payload(&json))?;
    Ok((note.at_ms, Signed { note: json, signature }))
}

fn new_key_package(ctx: &Ctx<'_>) -> Result<Made> {
    let account = ctx.account;
    let credential = keys::credential(&account.account_id, &account.username, ctx.signer, account.device.as_ref());
    // Whether it may be let back in is for our own devices to know, so it
    // doesn't say to the chats' members which places it takes.
    let made = keys::key_package(ctx.provider, ctx.signer, &credential, true, &[])?;
    Ok(Made {
        at_ms: ctx.now,
        place: place_of(made.leaf_node()),
        keys: Some(made.hash_ref(ctx.provider.crypto()).map_err(mls)?),
        key_package: made.tls_serialize_detached().map_err(mls)?,
    })
}

/// Lets go of the private keys of key packages nobody uses any more. The
/// places they stand for are remembered: it may have been let in at one.
fn forget_old_keys(ctx: &Ctx<'_>, state: &mut State) -> Result<()> {
    for made in state.made.iter_mut().filter(|made| ctx.now - made.at_ms > KEEPS_KEYS_MS) {
        if let Some(keys) = made.keys.take() {
            ctx.provider.storage().delete_key_package(&keys).map_err(mls)?;
        }
    }
    let too_many = state.made.len().saturating_sub(MAX_PLACES);
    state.made.drain(..too_many);
    Ok(())
}

/// Queues letting a device into each of our chats it should be in. Returns
/// whether there are any.
fn let_back_in(ctx: &Ctx<'_>, note: &Note, doubts: &mut BTreeMap<String, (String, i64)>) -> Result<bool> {
    let device = Invitee {
        username: ctx.account.username.clone(),
        account_id: ctx.account.account_id.clone(),
        identity_key: ctx.account.account_key(ctx.signer.public()).to_vec(),
        intro_inbox: note.intro_inbox.clone(),
        key_package: note.key_package.clone(),
        device_key: note.device_key.clone(),
    };
    let coming = match device.checked(ctx.provider.crypto()) {
        Ok(package) => place_of(package.leaf_node()),
        Err(e @ Error::Storage(_)) => return Err(e),
        Err(e) => {
            log::warn!("one of our devices asks to be let in with keys that are no good: {e}");
            return Ok(false);
        }
    };
    let (merged, behind) = (store::merged_ids(ctx.conn)?, store::fell_behind_ids(ctx.conn)?);
    let mut any = false;
    for conv in sync::own_group_first(ctx)?.into_iter().filter(|c| c.active) {
        if merged.contains(&conv.id) || behind.contains(&conv.id) || leaving(ctx.conn, &conv.id)? {
            continue;
        }
        let chat = hex::encode(&conv.id);
        let doubted = doubts.remove(&chat);
        if note.follows.contains(&chat) {
            continue;
        }
        let group = group_ops::load_group(ctx.provider, &conv.id)?;
        let old = group_ops::members(&group).into_iter().find(|m| m.signature_key == note.device_key);
        let place = old.and_then(|m| place(&group, m.index));
        let needed = match (&place, note.behind.get(&chat)) {
            (None, _) => true,
            // It has been let in with these keys already.
            (Some(place), _) if *place == coming => false,
            (Some(place), Some(had)) if had == place || note.asked_for.contains(place) => true,
            // It never heard of this chat.
            (Some(_), None) if conv.created_at + DAY_MS < note.at_ms => true,
            // Someone gave it this place, and its invitation may be on its
            // way. If it still asks later on, that was lost. (Or it made the
            // change itself, and never heard that this got through.)
            (Some(place), _) => {
                let since = doubted.filter(|(doubted, _)| doubted == place).map_or(ctx.now, |(_, since)| since);
                doubts.insert(chat, (place.clone(), since));
                since + PATIENCE_MS < note.at_ms
            }
        };
        if needed {
            let op = Op::LetBack { device: device.clone(), place };
            store::insert_op(ctx.conn, &conv.id, &serde_json::to_string(&op)?)?;
            any = true;
        }
    }
    Ok(any)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_asks_less_and_less_often() {
        let days = |patience: i64, until: i64| -> Vec<i64> {
            let (mut round, mut asked) = (Round::from(0), Vec::new());
            for hour in 0..until * 24 {
                let now = hour * 60 * 60 * 1000;
                if round.is_due(now, patience) {
                    round.asked(now);
                    asked.push(hour / 24);
                }
            }
            asked
        };
        assert_eq!(days(0, 30), [0, 1, 3, 7, 14, 21, 28]);
        assert_eq!(days(2 * DAY_MS, 12), [2, 3, 5, 9]);

        // A new device asks an hour after it was linked. A clock that was
        // wrong doesn't keep it from asking.
        let (now, mut round) = (100 * DAY_MS, Round::from(100 * DAY_MS + PATIENCE_MS));
        let due = |round: &Round, later: i64| round.is_due(now + later, 0);
        assert_eq!([0, PATIENCE_MS - 1, PATIENCE_MS].map(|later| due(&round, later)), [false, false, true]);
        assert!(due(&Round::from(now + 5 * DAY_MS), 0));
        round.asked(now + 5 * DAY_MS);
        assert!(due(&round, 0) && !due(&round, 5 * DAY_MS));
    }

    #[test]
    fn a_note_counts_only_from_the_device_it_names() {
        let (ours, another) = (keys::new_signer().unwrap(), keys::new_signer().unwrap());
        let signed = |note: &Note, by| {
            let note = serde_json::to_vec(note).unwrap();
            let signature = keys::sign(by, &Signed::payload(&note)).unwrap();
            Signed { note, signature }
        };
        let note = Note { v: VERSION, at_ms: 5, device_key: ours.public().to_vec(), ..Note::default() };
        assert_eq!(signed(&note, &ours).opened().unwrap().at_ms, 5);
        assert!(signed(&note, &another).opened().is_none());
        assert!(signed(&Note { v: VERSION + 1, ..note.clone() }, &ours).opened().is_none());
        let mut changed = signed(&note, &ours);
        changed.note = serde_json::to_vec(&Note { at_ms: 6, ..note }).unwrap();
        assert!(changed.opened().is_none());
    }
}
