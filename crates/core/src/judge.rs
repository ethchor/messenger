//! Whether a chat's rules allow a change to it (docs/TEAMS.md).
//!
//! The rules are in the group, and every member holds a copy. The server can't
//! read them, so it can't enforce them. Instead every member holds each change
//! against them, and skips one they don't allow, as it skips one that's
//! malformed.
//!
//! That only works while every member comes to the same answer. When two
//! don't, each goes on in a chat of its own, and they never hear each other
//! again. So:
//!
//! - [`judge`] goes by the chat and the change, and nothing else: no database,
//!   no clock, nothing random, nothing this device happens to know.
//! - It compares what was written, not what this app makes of it, and reads
//!   only the fields the rules turn on. Another version may know more of them,
//!   or stumble over one that this one passes by.
//! - What it decides, and which requests to leave a chat keeps ([`may_ask`]),
//!   never changes in a later version. `tests/judged.json` holds it to that. A
//!   rule that needs more comes with an extension of its own, which a chat can
//!   only get once every device in it knows it.
//! - A refusal is a verdict. Trouble with this device (a full disk, say) must
//!   never pass for one.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::RangeBounds,
};

use messenger_protocol::{
    v1::{chat_rules::Who, group_meta::Kind, ChatRules, GroupMeta, JoinLink, MemberIdentity},
    CHAT_RULES_EXTENSION_TYPE, GROUP_META_EXTENSION_TYPE, PLACES_EXTENSION_TYPE,
};
use openmls::prelude::{
    BasicCredential, Extension, ExtensionType, Extensions, GroupContext, KeyPackage, LeafNode, LeafNodeIndex, MlsGroup,
    Proposal, Sender, StagedCommit,
};
use prost::Message;
use sha2::{Digest, Sha256};
use tls_codec::Serialize as _;

use crate::{keys, mls::required_capabilities};

/// Whether a change is allowed, or else why not, for the person who tried.
pub(crate) type Verdict = Result<(), &'static str>;

pub(crate) const ADD: &str = "only admins can add people to this chat";
pub(crate) const ADD_BOTS: &str = "only admins can add bots to this chat";
pub(crate) const REMOVE: &str = "only admins can take people out of this chat";
pub(crate) const EDIT: &str = "only admins can change this chat’s name, picture, pins and description";
pub(crate) const RULES: &str = "only admins can change this chat’s rules";
const UNREADABLE: &str = "what it says about the chat can’t be read";
const OUTSIDER: &str = "someone who isn’t in the chat asked for it";

/// The most a chat's details can take, in bytes, and its rules: everyone who's
/// let in is sent all of them, in one message.
const MAX_BYTES: usize = 64 * 1024;

/// The fields of `GroupMeta` for whoever may edit a chat: its name, colour and
/// picture.
const LOOKS: [u32; 3] = [2, 3, 6];
/// Those for nobody: what kind of chat it is, which one it replaces, and which
/// one a call is in.
const FOR_GOOD: [u32; 3] = [1, 4, 5];
/// The fields of `ChatRules` for whoever may edit a chat: its pins and its
/// description.
const NOTES: [u32; 2] = [8, 9];

/// A message as its fields, each as it was written: under each number, all the
/// bytes of the fields that have it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Fields(BTreeMap<u32, Vec<u8>>);

impl Fields {
    fn read(bytes: &[u8]) -> Option<Self> {
        let mut fields = BTreeMap::<u32, Vec<u8>>::new();
        let mut rest = bytes;
        while !rest.is_empty() {
            let (number, length) = first_field(rest)?;
            let (field, others) = rest.split_at(length);
            fields.entry(number).or_default().extend_from_slice(field);
            rest = others;
        }
        Some(Self(fields))
    }

    fn of(message: &impl Message) -> Self {
        Self::read(&message.encode_to_vec()).unwrap_or_default()
    }

    fn write(&self) -> Vec<u8> {
        self.0.values().flatten().copied().collect()
    }

    fn length(&self) -> usize {
        self.0.values().map(Vec::len).sum()
    }

    /// The message with only some of its fields. That another one can't be
    /// read is no reason to refuse it: apps that don't know it can't tell.
    fn part<M: Message + Default>(&self, numbers: impl RangeBounds<u32>) -> Option<M> {
        let bytes: Vec<u8> = self.0.range(numbers).flat_map(|(_, field)| field).copied().collect();
        M::decode(bytes.as_slice()).ok()
    }

    /// The numbers of the fields that aren't the same in both.
    fn differences(&self, other: &Self) -> Vec<u32> {
        let numbers: BTreeSet<_> = self.0.keys().chain(other.0.keys()).collect();
        numbers.into_iter().filter(|n| self.0.get(n) != other.0.get(n)).copied().collect()
    }

    /// The same, with what's different between two readings of it. Everything
    /// else is handed on as it came, whatever this app makes of it.
    fn with<M: Message>(&self, before: &M, after: &M) -> Self {
        let (old, mut new) = (Self::of(before), Self::of(after));
        let mut all = self.clone();
        for number in old.differences(&new) {
            match new.0.remove(&number) {
                Some(field) => all.0.insert(number, field),
                None => all.0.remove(&number),
            };
        }
        all
    }
}

/// The number of the field `bytes` begin with, and how many of them it takes.
fn first_field(bytes: &[u8]) -> Option<(u32, usize)> {
    let mut read = 0;
    let mut varint = || {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *bytes.get(read)?;
            read += 1;
            value |= u64::from(byte & 0x7F) << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    };
    let key = varint()?;
    let number = u32::try_from(key >> 3).ok()?;
    let length = match key & 7 {
        0 => varint().map(|_| 0)?,
        1 => 8,
        2 => usize::try_from(varint()?).ok()?,
        5 => 4,
        _ => return None,
    };
    let length = length.checked_add(read)?;
    (number > 0 && length <= bytes.len()).then_some((number, length))
}

/// What a chat is: its name, colour, picture, and what never changes.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Details(Fields);

impl Details {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        Fields::read(bytes).map(Self)
    }

    pub fn write(&self) -> Vec<u8> {
        self.0.write()
    }

    pub fn with(&self, before: &GroupMeta, after: &GroupMeta) -> Self {
        Self(self.0.with(before, after))
    }

    fn kind(&self) -> i32 {
        self.0.part::<GroupMeta>(1..=1).map_or(0, |meta| meta.kind)
    }
}

/// A message with what's different between two readings of it, as
/// [`Fields::with`] does that. `None` if it can't be read.
pub(crate) fn rewritten<M: Message>(message: &[u8], before: &M, after: &M) -> Option<Vec<u8>> {
    Some(Fields::read(message)?.with(before, after).write())
}

/// A chat's rules.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Rules {
    fields: Fields,
    /// What this app reads in them.
    pub known: ChatRules,
}

impl Rules {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let fields = Fields::read(bytes)?;
        Some(Self { known: fields.part(..=17)?, fields })
    }

    pub fn write(&self) -> Vec<u8> {
        self.fields.write()
    }

    pub fn with(&self, known: ChatRules) -> Self {
        Self { fields: self.fields.with(&self.known, &known), known }
    }

    /// Whether someone leads the chat: they're an admin, or nobody is.
    pub fn led_by(&self, account_id: &[u8]) -> bool {
        self.known.admins.is_empty() || self.known.admins.iter().any(|a| a == account_id)
    }

    /// Whether someone may do what's left to `who`.
    pub fn allow(&self, who: i32, account_id: &[u8]) -> bool {
        who == Who::Everyone as i32 || self.led_by(account_id)
    }

    /// Whether anyone in the chat may let this person in: its link is open to
    /// everyone, and no admin took them out before.
    fn open_to(&self, account_id: &[u8]) -> bool {
        let link = Fields::read(&self.known.join_link).and_then(|link| link.part::<JoinLink>(3..=3));
        link.is_some_and(|link| link.open) && !self.known.removed.iter().any(|r| r == account_id)
    }

    /// The rules once a chat that had the leaves `before` has only `after`:
    /// who has gone is no admin and no guest any more. When the last admin
    /// has, everyone may do everything, so that what was left to admins
    /// doesn't come back with the next one.
    pub fn once(&self, before: &BTreeMap<u32, Leaf>, after: &[&Leaf]) -> Self {
        let stays = |account_id: &Vec<u8>| {
            let was = before.values().find(|leaf| leaf.account_id() == account_id);
            was.is_some_and(|leaf| has_device(after, leaf))
        };
        let mut known = self.known.clone();
        known.admins.retain(stays);
        known.guests.retain(stays);
        if known.admins.is_empty() && !self.known.admins.is_empty() {
            open_up(&mut known);
        }
        self.with(known)
    }
}

/// Leaves nothing to admins, for a chat that has none.
pub(crate) fn open_up(rules: &mut ChatRules) {
    for who in [
        &mut rules.add,
        &mut rules.edit,
        &mut rules.post,
        &mut rules.mention_everyone,
        &mut rules.start_calls,
        &mut rules.share_history,
    ] {
        *who = Who::Everyone as i32;
    }
    rules.admins_add_bots = false;
}

/// A device in a chat, or a connector.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Leaf {
    /// Its own key.
    pub key: Vec<u8>,
    pub identity: MemberIdentity,
    /// Its app holds changes against the rules.
    pub knows_rules: bool,
    /// Its place in the group, by the key it has there: another one each time
    /// it's let in, or changes its keys. A hash of that, as MLS writes it.
    pub place: Vec<u8>,
    /// The places it may take, one after the other, as its key package says:
    /// it can't follow those chats any more (see `keys::place_in`).
    pub takes: Vec<u8>,
}

/// Whether someone is in a chat with these leaves: they are as long as a
/// device of theirs is.
pub(crate) fn has_device(leaves: &[&Leaf], person: &Leaf) -> bool {
    leaves.iter().any(|leaf| leaf.same_person(person) && !leaf.is_connector())
}

impl Leaf {
    pub fn of(node: &LeafNode) -> Self {
        let credential = BasicCredential::try_from(node.credential().clone()).ok();
        let leaf = Self::new(
            node.signature_key().as_slice().to_vec(),
            credential.as_ref().map(|c| c.identity()).unwrap_or_default(),
            node.capabilities().extensions().contains(&ExtensionType::Unknown(CHAT_RULES_EXTENSION_TYPE)),
        );
        let key = node.encryption_key().tls_serialize_detached().unwrap_or_default();
        Self { place: Sha256::digest(key).to_vec(), ..leaf }
    }

    /// One that's let in with this key package.
    pub fn coming(package: &KeyPackage) -> Self {
        let takes = package.extensions().unknown(PLACES_EXTENSION_TYPE).map(|places| places.0.clone());
        Self { takes: takes.unwrap_or_default(), ..Self::of(package.leaf_node()) }
    }

    fn new(key: Vec<u8>, identity: &[u8], knows_rules: bool) -> Self {
        // One that can't be read is nobody's, and nobody vouches for that.
        let identity = Fields::read(identity).and_then(|fields| fields.part(..=7)).unwrap_or_default();
        Self { key, identity, knows_rules, ..Self::default() }
    }

    pub fn account_id(&self) -> &[u8] {
        &self.identity.account_id
    }

    pub fn is_connector(&self) -> bool {
        keys::is_connector(&self.identity, &self.key)
    }

    /// Whether both belong to the same person. Someone who had to use their
    /// recovery key has a new account key, and is someone new.
    pub fn same_person(&self, other: &Leaf) -> bool {
        let account_key = |leaf: &Leaf| keys::account_key_of(&leaf.identity, &leaf.key);
        self.account_id() == other.account_id() && account_key(self) == account_key(other)
    }

    /// Whether its account key vouches for it.
    pub fn is_valid(&self) -> bool {
        !self.account_id().is_empty() && keys::member_is_valid(&self.identity, &self.key)
    }

    /// Whether this is the same device, with fresh keys for the chat.
    fn renews(&self, old: &Leaf) -> bool {
        self.key == old.key
            && self.same_person(old)
            && self.identity.device_id == old.identity.device_id
            && self.identity.username == old.identity.username
            && self.identity.bot == old.identity.bot
    }

    /// Whether this is a device that said it can't follow the chat any more,
    /// coming in again in the place it had.
    pub fn comes_back(&self, chat: &[u8], old: &Leaf) -> bool {
        let place = keys::place_in(chat, &old.place);
        self.renews(old) && self.takes.chunks(place.len()).any(|may_take| may_take == place)
    }
}

/// A chat, as far as its rules go.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Chat {
    pub id: Vec<u8>,
    pub details: Details,
    /// `None` while nobody has set any.
    pub rules: Option<Rules>,
    /// By their place in the group.
    pub leaves: BTreeMap<u32, Leaf>,
}

/// A change to a chat.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Change {
    /// The leaf that makes it.
    pub by: u32,
    /// That leaf with its fresh keys.
    pub renewed: Option<Leaf>,
    pub adds: Vec<Leaf>,
    /// Who asks for whom to go. That's `by` itself, or a device that said it
    /// wants to leave.
    pub removes: Vec<(u32, u32)>,
    /// What the chat is after it.
    pub details: Details,
    pub rules: Option<Rules>,
}

/// Holds a commit against its chat's rules, before it's taken or sent.
pub(crate) fn check(group: &MlsGroup, by: &Sender, staged: &StagedCommit) -> Verdict {
    if !has_rules(group.extensions()) && !has_rules(staged.group_context().extensions()) {
        // Apps from before rules take any change here, so this one has to too.
        return Ok(());
    }
    let Sender::Member(by) = by else { return Err(OUTSIDER) };
    judge(&Chat::of(group)?, &Change::of(*by, staged)?)
}

/// Holds a chat we're let into against what every chat with rules keeps to.
pub(crate) fn check_chat(group: &MlsGroup) -> Verdict {
    let chat = Chat::of(group)?;
    let leaves: Vec<&Leaf> = chat.leaves.values().collect();
    chat.rules.as_ref().map_or(Ok(()), |rules| sound(&chat.details, rules, &leaves, &leaves))
}

/// Whether a member may ask for this device to be taken out, for anyone in the
/// chat to do. A chat with rules keeps these requests and no others: one that
/// is kept goes into the next change, whoever makes it, and has to be allowed
/// there.
pub(crate) fn may_ask(asks: &Leaf, goes: &Leaf) -> bool {
    asks.same_person(goes) && (!asks.is_connector() || asks.key == goes.key)
}

/// Whether a group keeps a request to be taken out.
pub(crate) fn keeps(group: &MlsGroup, asks: LeafNodeIndex, goes: LeafNodeIndex) -> bool {
    let leaf = |place| group.public_group().leaf(place).map(Leaf::of);
    let (Some(asks), Some(goes)) = (leaf(asks), leaf(goes)) else { return false };
    if has_rules(group.extensions()) {
        may_ask(&asks, &goes)
    } else {
        // As apps from before rules do.
        !asks.account_id().is_empty() && asks.account_id() == goes.account_id()
    }
}

pub(crate) fn has_rules(extensions: &Extensions<GroupContext>) -> bool {
    extensions.unknown(CHAT_RULES_EXTENSION_TYPE).is_some()
}

/// A group's rules as they're written in it, if it has any.
pub(crate) fn rules_of(group: &MlsGroup) -> Option<&[u8]> {
    group.extensions().unknown(CHAT_RULES_EXTENSION_TYPE).map(|rules| rules.0.as_slice())
}

impl Chat {
    pub fn of(group: &MlsGroup) -> Result<Self, &'static str> {
        let (details, rules) = context(group.extensions())?;
        let leaf = |place| group.public_group().leaf(place).map(Leaf::of);
        let leaves = group.members().filter_map(|m| Some((m.index.u32(), leaf(m.index)?))).collect();
        Ok(Self { id: group.group_id().as_slice().to_vec(), details, rules, leaves })
    }
}

impl Change {
    fn of(by: LeafNodeIndex, staged: &StagedCommit) -> Result<Self, &'static str> {
        let (details, rules) = context(staged.group_context().extensions())?;
        let renewed = staged.update_path_leaf_node().map(Leaf::of);
        let mut change = Self { by: by.u32(), renewed, details, rules, ..Self::default() };
        for queued in staged.queued_proposals() {
            let Sender::Member(asks) = queued.sender() else {
                return Err(OUTSIDER);
            };
            match queued.proposal() {
                Proposal::Remove(remove) => change.removes.push((asks.u32(), remove.removed().u32())),
                Proposal::Add(add) if *asks == by => change.adds.push(Leaf::coming(add.key_package())),
                Proposal::GroupContextExtensions(_) if *asks == by => {}
                _ => return Err("no app makes changes like this one"),
            }
        }
        Ok(change)
    }
}

/// A chat's details and its rules, out of what its group holds. One with rules
/// holds nothing else but that every device has to know them, which only a new
/// extension could change (see above).
fn context(extensions: &Extensions<GroupContext>) -> Result<(Details, Option<Rules>), &'static str> {
    let bytes = |kind| extensions.unknown(kind).map(|e| e.0.as_slice());
    let details = Details::read(bytes(GROUP_META_EXTENSION_TYPE).unwrap_or_default());
    let Some(rules) = bytes(CHAT_RULES_EXTENSION_TYPE) else { return Ok((details.unwrap_or_default(), None)) };
    if extensions.required_capabilities() != Some(&required_capabilities(true)) {
        return Err("it would let in apps that don’t know the rules, or keep out ones that do");
    }
    let known = |e: &Extension| match e.extension_type() {
        ExtensionType::Unknown(kind) => [GROUP_META_EXTENSION_TYPE, CHAT_RULES_EXTENSION_TYPE].contains(&kind),
        kind => kind == ExtensionType::RequiredCapabilities,
    };
    if !extensions.iter().all(known) {
        return Err("it gives the chat something no app knows");
    }
    Ok((details.ok_or(UNREADABLE)?, Some(Rules::read(rules).ok_or(UNREADABLE)?)))
}

/// Whether a change is allowed. While nobody has set rules, everyone may do
/// everything, so anyone may set the first ones.
pub(crate) fn judge(chat: &Chat, change: &Change) -> Verdict {
    let Some(rules) = &change.rules else {
        return if chat.rules.is_none() { Ok(()) } else { Err("a chat keeps its rules") };
    };
    let first = Rules::default();
    let before = chat.rules.as_ref().unwrap_or(&first);
    let by = chat.leaves.get(&change.by).ok_or("nobody in the chat made it")?;
    // A connector sees out those who want to leave and renews its own keys,
    // and that's all.
    let leads = !by.is_connector() && before.led_by(by.account_id());
    let may = |who: i32| !by.is_connector() && before.allow(who, by.account_id());

    if change.renewed.as_ref().is_some_and(|new| !new.renews(by)) {
        return Err("a device can’t turn into another");
    }
    let going: HashSet<u32> = change.removes.iter().map(|(_, goes)| *goes).collect();
    let mut after: Vec<&Leaf> = Vec::with_capacity(chat.leaves.len() + change.adds.len());
    for (place, leaf) in &chat.leaves {
        if !going.contains(place) {
            after.push(change.renewed.as_ref().filter(|_| *place == change.by).unwrap_or(leaf));
        }
    }
    after.extend(&change.adds);

    for (asks, goes) in &change.removes {
        let by_itself = *asks == change.by;
        let (Some(asks), Some(goes)) = (chat.leaves.get(asks), chat.leaves.get(goes)) else {
            return Err("it takes out nobody");
        };
        // The same device comes in again, because it fell behind and says so;
        // or it's a connector whose person has gone. A device that didn't ask
        // for it may well be fine where it is. It would be out for good if it
        // couldn't use its new place, which nobody else can tell.
        let brought_back = || change.adds.iter().any(|new| new.comes_back(&chat.id, goes));
        let left_behind = || goes.is_connector() && !has_device(&after, goes);
        if !may_ask(asks, goes) && !(by_itself && (leads || brought_back() || left_behind())) {
            return Err(REMOVE);
        }
    }
    for new in &change.adds {
        if by.is_connector() {
            return Err("a connector lets nobody in");
        }
        if new.is_connector() {
            if !by.same_person(new) {
                return Err("a connector is let in by its own person");
            }
            continue;
        }
        // Another device of someone who's in the chat already.
        if chat.leaves.values().any(|leaf| leaf.same_person(new) && !leaf.is_connector()) {
            continue;
        }
        if new.identity.bot && before.known.admins_add_bots && !leads {
            return Err(ADD_BOTS);
        }
        if !may(before.known.add) && !before.open_to(new.account_id()) {
            return Err(ADD);
        }
    }

    let changed = chat.details.0.differences(&change.details.0);
    if changed.iter().any(|field| FOR_GOOD.contains(field)) {
        return Err("what kind of chat it is never changes");
    }
    if changed.iter().any(|field| !LOOKS.contains(field)) && !leads {
        return Err(RULES);
    }
    if !changed.is_empty() && !may(before.known.edit) {
        return Err(EDIT);
    }
    // Whoever goes is no admin any more, and that needs nobody's leave.
    let changed = before.once(&chat.leaves, &after).fields.differences(&rules.fields);
    if changed.iter().any(|field| !NOTES.contains(field)) && !leads {
        return Err(RULES);
    }
    if !changed.is_empty() && !may(before.known.edit) {
        return Err(EDIT);
    }

    let new: Vec<&Leaf> = change.adds.iter().chain(&change.renewed).collect();
    sound(&change.details, rules, &after, if chat.rules.is_none() { &after } else { &new })
}

/// What's so in every chat with rules, whoever changed what. `unchecked` are
/// the leaves nobody has looked at yet.
fn sound(details: &Details, rules: &Rules, leaves: &[&Leaf], unchecked: &[&Leaf]) -> Verdict {
    let direct = details.kind() == Kind::Direct as i32;
    if !direct && details.kind() != Kind::Group as i32 {
        return Err("only chats have rules");
    }
    if details.0.length().max(rules.fields.length()) > MAX_BYTES {
        return Err("it says too much about the chat");
    }
    if unchecked.iter().any(|l| !l.is_valid()) {
        return Err("nobody vouches for one of the devices in it");
    }
    if unchecked.iter().any(|l| !l.knows_rules) {
        return Err("someone’s app doesn’t know the rules yet");
    }
    let mut people: HashMap<&[u8], &Leaf> = HashMap::new();
    let mut names: HashMap<&str, &[u8]> = HashMap::new();
    for leaf in leaves {
        let first = people.entry(leaf.account_id()).or_insert(leaf);
        let (one, other) = (&first.identity, &leaf.identity);
        if !leaf.same_person(first) || (&one.username, one.bot) != (&other.username, other.bot) {
            return Err("someone is in it twice, as two different people");
        }
        if *names.entry(&other.username).or_insert(leaf.account_id()) != leaf.account_id() {
            return Err("two people in it have the same username");
        }
    }
    let present: HashSet<&[u8]> = leaves.iter().filter(|l| !l.is_connector()).map(|l| l.account_id()).collect();
    if people.keys().any(|account_id| !present.contains(account_id)) {
        return Err("a connector would stay without its person");
    }
    if direct && people.len() > 2 {
        return Err("a 1:1 chat has two people");
    }
    let rules = &rules.known;
    if direct && !rules.admins.is_empty() {
        return Err("a 1:1 chat has no admins");
    }
    if rules.admins.iter().chain(&rules.guests).any(|a| !present.contains(a.as_slice())) {
        return Err("an admin or a guest isn’t in it");
    }
    let mut open = rules.clone();
    open_up(&mut open);
    if rules.admins.is_empty() && open != *rules {
        return Err("it leaves something to admins, and has none");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use ed25519_dalek::{Signer as _, SigningKey};
    use messenger_protocol::auth::device_certificate_payload;
    use serde_json::{json, Map, Value};

    use super::*;

    const ADMINS: i32 = Who::Admins as i32;

    /// Someone, with an account key that's always the same.
    struct Person {
        id: u8,
        username: &'static str,
        key: SigningKey,
        bot: bool,
    }

    impl Person {
        fn new(id: u8, username: &'static str) -> Self {
            Self { id, username, key: SigningKey::from_bytes(&[id; 32]), bot: false }
        }

        fn account_id(&self) -> Vec<u8> {
            vec![self.id; 16]
        }

        fn leaf(&self, key: &SigningKey, device: MemberIdentity) -> Leaf {
            let identity = MemberIdentity {
                account_id: self.account_id(),
                username: self.username.into(),
                bot: self.bot,
                ..device
            };
            Leaf::new(key.verifying_key().to_bytes().to_vec(), &identity.encode_to_vec(), true)
        }

        /// Their first device, which signs with the account key.
        fn phone(&self) -> Leaf {
            self.leaf(&self.key, MemberIdentity::default())
        }

        /// A device `voucher` vouches for as theirs.
        fn let_in(&self, number: u8, voucher: &Person, id: impl Fn(&[u8]) -> Vec<u8>) -> Leaf {
            let key = SigningKey::from_bytes(&[100 + self.id * 10 + number; 32]);
            let public = key.verifying_key().to_bytes();
            let (device_id, intro_inbox) = (id(&public), vec![number; 32]);
            let payload = device_certificate_payload(&self.account_id(), &device_id, &public, &intro_inbox);
            self.leaf(
                &key,
                MemberIdentity {
                    device_id,
                    intro_inbox,
                    account_key: self.key.verifying_key().to_bytes().to_vec(),
                    certificate: voucher.key.sign(&payload).to_bytes().to_vec(),
                    ..MemberIdentity::default()
                },
            )
        }

        fn laptop(&self) -> Leaf {
            self.let_in(1, self, |_| vec![self.id; 16])
        }

        fn claude(&self) -> Leaf {
            self.let_in(2, self, keys::connector_id)
        }
    }

    /// The same device with an app from before rules.
    fn outdated(leaf: Leaf) -> Leaf {
        Leaf { knows_rules: false, ..leaf }
    }

    /// The same device calling itself something else.
    fn renamed(leaf: &Leaf, username: &str) -> Leaf {
        Leaf { identity: MemberIdentity { username: username.into(), ..leaf.identity.clone() }, ..leaf.clone() }
    }

    fn rules(set: impl FnOnce(&mut ChatRules)) -> Rules {
        let mut known = ChatRules::default();
        set(&mut known);
        Rules::default().with(known)
    }

    fn details(kind: Kind) -> Details {
        let meta = GroupMeta { kind: kind as i32, title: "Trip".into(), ..GroupMeta::default() };
        Details::default().with(&GroupMeta::default(), &meta)
    }

    /// The same bytes with a field no app knows yet.
    fn with_field(fields: &Fields, number: u32, value: u8) -> Fields {
        let key = u8::try_from(number << 3).ok().filter(|key| *key < 0x80);
        let mut bytes = fields.write();
        match key {
            Some(key) => bytes.extend([key, value]),
            None => bytes.extend([(number << 3) as u8 | 0x80, (number >> 4) as u8, value]),
        }
        Fields::read(&bytes).unwrap()
    }

    impl Chat {
        fn new(kind: Kind, rules: Option<Rules>, leaves: &[&Leaf]) -> Self {
            let leaves = leaves.iter().enumerate().map(|(place, leaf)| (place as u32, (*leaf).clone())).collect();
            Self { id: Vec::new(), details: details(kind), rules, leaves }
        }

        fn place(&self, leaf: &Leaf) -> u32 {
            *self.leaves.iter().find(|(_, l)| *l == leaf).expect("someone in the chat").0
        }

        /// A change that changes nothing yet.
        fn by(&self, leaf: &Leaf) -> Change {
            Change {
                by: self.place(leaf),
                details: self.details.clone(),
                rules: self.rules.clone(),
                ..Change::default()
            }
        }
    }

    impl Change {
        fn adding(mut self, leaf: &Leaf) -> Self {
            self.adds.push(leaf.clone());
            self
        }

        /// Takes someone out, for whoever makes the change.
        fn removing(mut self, chat: &Chat, leaf: &Leaf) -> Self {
            self.removes.push((self.by, chat.place(leaf)));
            self
        }

        /// Sees someone out because `asks` asked.
        fn seeing_out(mut self, chat: &Chat, asks: &Leaf, goes: &Leaf) -> Self {
            self.removes.push((chat.place(asks), chat.place(goes)));
            self
        }

        fn renewing(mut self, leaf: &Leaf) -> Self {
            self.renewed = Some(leaf.clone());
            self
        }

        fn setting(mut self, set: impl FnOnce(&mut ChatRules)) -> Self {
            let old = self.rules.unwrap_or_default();
            let mut known = old.known.clone();
            set(&mut known);
            self.rules = Some(old.with(known));
            self
        }

        fn looking(mut self, set: impl FnOnce(&mut GroupMeta)) -> Self {
            let old: GroupMeta = self.details.0.part(..).unwrap();
            let mut new = old.clone();
            set(&mut new);
            self.details = self.details.with(&old, &new);
            self
        }
    }

    struct Case {
        what: &'static str,
        chat: Chat,
        change: Change,
        verdict: Verdict,
    }

    /// Every kind of change there is, and what becomes of it.
    fn cases() -> Vec<Case> {
        let [alice, bob, carol, dave] =
            [(1, "alice"), (2, "bob"), (3, "carol"), (4, "dave")].map(|(id, name)| Person::new(id, name));
        // Alice after using her recovery key, and someone who took the name
        // of an account that's gone.
        let alice_anew = Person { key: SigningKey::from_bytes(&[91; 32]), ..Person::new(1, "alice") };
        let carol_anew = Person { key: SigningKey::from_bytes(&[93; 32]), ..Person::new(3, "carol") };
        let other_bob = Person::new(5, "bob");
        let robot = Person { bot: true, ..Person::new(6, "robot") };
        let [a, b, c, d] = [&alice, &bob, &carol, &dave].map(Person::phone);
        let (a2, b2, b_claude, c_claude) = (alice.laptop(), bob.laptop(), bob.claude(), carol.claude());
        // Carol vouches for a device as Alice's.
        let false_a2 = alice.let_in(3, &carol, |_| vec![9; 16]);

        let led = |set: &dyn Fn(&mut ChatRules)| {
            Some(rules(|r| {
                (r.admins, r.add, r.edit) = (vec![alice.account_id()], ADMINS, ADMINS);
                set(r);
            }))
        };
        let group = |rules, leaves: &[&Leaf]| Chat::new(Kind::Group, rules, leaves);
        let strict = group(led(&|_| ()), &[&a, &b, &c, &b_claude, &c_claude]);
        let mild = group(led(&|r| (r.add, r.edit) = (0, 0)), &[&a, &b, &c]);
        let equal = group(Some(rules(|r| r.description = "Tides".into())), &[&a, &b, &c]);
        let plain = group(None, &[&a, &b, &c]);
        let two = Chat::new(Kind::Direct, Some(rules(|r| r.disappear_after_s = 86400)), &[&a, &b]);
        let linked = group(led(&|_| ()), &[&a, &a2, &b, &c]);

        let mut cases = Vec::new();
        let mut case = |what, chat: &Chat, change, verdict| {
            cases.push(Case { what, chat: chat.clone(), change, verdict });
        };
        let no = Err::<(), &str>;

        // Coming in.
        case("an admin adds someone", &strict, strict.by(&a).adding(&d), Ok(()));
        case("a member adds someone", &strict, strict.by(&b).adding(&d), no(ADD));
        case("a member adds someone where everyone may", &mild, mild.by(&b).adding(&d), Ok(()));
        case("a member adds their own other device", &strict, strict.by(&b).adding(&b2), Ok(()));
        case("a member adds another person's other device", &strict, strict.by(&b).adding(&a2), Ok(()));
        case(
            "a member adds someone calling themselves an admin",
            &strict,
            strict.by(&c).adding(&false_a2),
            no("nobody vouches for one of the devices in it"),
        );
        case(
            "an admin adds someone with an admin's id and another key",
            &strict,
            strict.by(&a).adding(&alice_anew.phone()),
            no("someone is in it twice, as two different people"),
        );
        case(
            "an admin adds a device that has another name",
            &strict,
            strict.by(&a).adding(&renamed(&b2, "bobby")),
            no("someone is in it twice, as two different people"),
        );
        case(
            "an admin adds someone with a member's name",
            &strict,
            strict.by(&a).adding(&other_bob.phone()),
            no("two people in it have the same username"),
        );
        case(
            "an admin adds someone whose app is too old",
            &strict,
            strict.by(&a).adding(&outdated(d.clone())),
            no("someone’s app doesn’t know the rules yet"),
        );
        case(
            "an admin adds someone who's nobody",
            &strict,
            strict.by(&a).adding(&Leaf { knows_rules: true, ..Leaf::default() }),
            no("nobody vouches for one of the devices in it"),
        );
        case("a member adds their own Claude", &mild, mild.by(&b).adding(&b_claude), Ok(()));
        let small = group(led(&|_| ()), &[&a, &b, &c]);
        case(
            "a member adds their own Claude where only admins add people",
            &small,
            small.by(&b).adding(&b_claude),
            Ok(()),
        );
        case(
            "an admin adds another person's Claude",
            &mild,
            mild.by(&a).adding(&b_claude),
            no("a connector is let in by its own person"),
        );
        case(
            "someone comes in as nothing but a Claude",
            &mild,
            mild.by(&b).adding(&dave.claude()),
            no("a connector is let in by its own person"),
        );
        case("a Claude adds someone", &strict, strict.by(&b_claude).adding(&d), no("a connector lets nobody in"));
        case(
            "a Claude adds its person's other device",
            &strict,
            strict.by(&b_claude).adding(&b2),
            no("a connector lets nobody in"),
        );
        let only_admins_bots = group(led(&|r| (r.add, r.admins_add_bots) = (0, true)), &[&a, &b, &c]);
        case(
            "a member adds a bot where only admins may",
            &only_admins_bots,
            only_admins_bots.by(&b).adding(&robot.phone()),
            no(ADD_BOTS),
        );
        case("an admin adds a bot", &only_admins_bots, only_admins_bots.by(&a).adding(&robot.phone()), Ok(()));
        case("a member adds a bot where everyone may", &mild, mild.by(&b).adding(&robot.phone()), Ok(()));
        let with_robot = group(led(&|_| ()), &[&a, &b, &robot.phone()]);
        case(
            "a bot gets a device that says it's no bot",
            &with_robot,
            with_robot.by(&a).adding(&Person { bot: false, ..Person::new(6, "robot") }.laptop()),
            no("someone is in it twice, as two different people"),
        );

        // By a link.
        let link = |open| JoinLink { secret: vec![1; 32], request_key: vec![2; 32], open, until_ms: 5 }.encode_to_vec();
        let by_link = |join_link: Vec<u8>, removed: &[&Person]| {
            let removed: Vec<_> = removed.iter().map(|p| p.account_id()).collect();
            group(led(&|r| (r.join_link, r.removed) = (join_link.clone(), removed.clone())), &[&a, &b, &c])
        };
        let open = by_link(link(true), &[]);
        case("a member lets someone in by an open link", &open, open.by(&b).adding(&d), Ok(()));
        let closed = by_link(link(false), &[]);
        case("a member lets someone in by a link with approval", &closed, closed.by(&b).adding(&d), no(ADD));
        let out = by_link(link(true), &[&dave]);
        case("a member lets back in who an admin took out", &out, out.by(&b).adding(&d), no(ADD));
        case("an admin lets back in who an admin took out", &out, out.by(&a).adding(&d), Ok(()));
        let garbled = by_link(vec![0xFF; 5], &[]);
        case("a member lets someone in by a link nobody can read", &garbled, garbled.by(&b).adding(&d), no(ADD));

        // Going.
        case(
            "an admin takes someone out",
            &strict,
            strict.by(&a).removing(&strict, &c).removing(&strict, &c_claude),
            Ok(()),
        );
        case(
            "an admin takes someone out and notes it",
            &mild,
            mild.by(&a).removing(&mild, &c).setting(|r| r.removed = vec![carol.account_id()]),
            Ok(()),
        );
        case("a member takes someone out", &strict, strict.by(&b).removing(&strict, &a), no(REMOVE));
        case("a member takes someone out where nobody leads", &equal, equal.by(&b).removing(&equal, &a), Ok(()));
        case("someone who asked is seen out", &mild, mild.by(&c).seeing_out(&mild, &b, &b), Ok(()));
        case("someone else asked for it", &mild, mild.by(&a).seeing_out(&mild, &b, &c), no(REMOVE));
        case("an admin asked for it", &mild, mild.by(&b).seeing_out(&mild, &a, &c), no(REMOVE));
        case("someone asks for their other device to go", &linked, linked.by(&b).seeing_out(&linked, &a, &a2), Ok(()));
        case("someone takes their own other device out", &linked, linked.by(&a).removing(&linked, &a2), Ok(()));
        case(
            "someone goes and leaves their Claude",
            &strict,
            strict.by(&a).seeing_out(&strict, &b, &b),
            no("a connector would stay without its person"),
        );
        case(
            "someone goes and takes their Claude along",
            &strict,
            strict.by(&c).seeing_out(&strict, &b, &b).seeing_out(&strict, &b, &b_claude),
            Ok(()),
        );
        case(
            "whoever sees someone out takes their Claude out",
            &strict,
            strict.by(&c).seeing_out(&strict, &b, &b).removing(&strict, &b_claude),
            Ok(()),
        );
        case(
            "a Claude sees someone out, and their Claude",
            &strict,
            strict.by(&c_claude).seeing_out(&strict, &b, &b).removing(&strict, &b_claude),
            Ok(()),
        );
        case(
            "a member takes out another person's Claude",
            &strict,
            strict.by(&c).removing(&strict, &b_claude),
            no(REMOVE),
        );
        case("a member takes out their own Claude", &strict, strict.by(&b).removing(&strict, &b_claude), Ok(()));
        case(
            "a Claude asks for its person to go",
            &strict,
            strict.by(&c).seeing_out(&strict, &b_claude, &b),
            no(REMOVE),
        );
        case("a Claude asks to go", &strict, strict.by(&c).seeing_out(&strict, &b_claude, &b_claude), Ok(()));
        case("a Claude takes someone out", &strict, strict.by(&b_claude).removing(&strict, &c), no(REMOVE));
        let mut nobody = mild.by(&a);
        nobody.removes.push((nobody.by, 77));
        case("an admin takes out nobody", &mild, nobody, no("it takes out nobody"));

        // When an admin goes.
        let everyone = |r: &mut ChatRules| {
            r.admins.clear();
            open_up(r);
        };
        let leaving = || strict.by(&b).seeing_out(&strict, &a, &a);
        case("the last admin is seen out, and nothing stays with admins", &strict, leaving().setting(everyone), Ok(()));
        case("the last admin is seen out and stays on the list", &strict, leaving(), no(RULES));
        case(
            "the last admin is seen out by someone who takes over",
            &strict,
            leaving().setting(|r| r.admins = vec![bob.account_id()]),
            no(RULES),
        );
        case("one device of the last admin goes", &linked, linked.by(&b).seeing_out(&linked, &a, &a), Ok(()));
        let pair = group(led(&|r| r.admins.push(bob.account_id())), &[&a, &b, &c]);
        case(
            "one of two admins is seen out",
            &pair,
            pair.by(&c).seeing_out(&pair, &a, &a).setting(|r| r.admins = vec![bob.account_id()]),
            Ok(()),
        );
        case(
            "one of two admins is seen out, and the other with them",
            &pair,
            pair.by(&c).seeing_out(&pair, &a, &a).setting(everyone),
            no(RULES),
        );
        let guests = group(led(&|r| r.guests = vec![carol.account_id()]), &[&a, &b, &c]);
        case(
            "a guest is seen out",
            &guests,
            guests.by(&b).seeing_out(&guests, &c, &c).setting(|r| r.guests.clear()),
            Ok(()),
        );

        // The same device again. One that can't follow the chat any more says
        // which places it may take.
        let at = |leaf: &Leaf, place: u8| Leaf { place: vec![place; 32], ..leaf.clone() };
        let (a_in, b_in, b_claude_in) = (at(&a, 1), at(&b, 2), at(&b_claude, 3));
        let team = Chat { id: vec![7; 16], ..group(led(&|_| ()), &[&a_in, &b_in, &c, &b_claude_in, &c_claude]) };
        let elsewhere = Chat { id: vec![8; 16], ..team.clone() };
        let may_take = |leaf: &Leaf, chat: &Chat, places: &[u8]| Leaf {
            takes: places.iter().flat_map(|place| keys::place_in(&chat.id, &[*place; 32])).collect(),
            ..at(leaf, 9)
        };
        let swap = |by: &Leaf, goes: &Leaf, comes: Leaf| team.by(by).removing(&team, goes).adding(&comes);
        case("a member lets in a device that fell behind", &team, swap(&c, &b_in, may_take(&b, &team, &[2])), Ok(()));
        case(
            "a member lets in an admin's only device, which fell behind",
            &team,
            swap(&c, &a_in, may_take(&a, &team, &[1])),
            Ok(()),
        );
        case(
            "a member lets in a device that may take several places",
            &team,
            swap(&c, &b_in, may_take(&b, &team, &[5, 2, 6])),
            Ok(()),
        );
        case(
            "a member swaps a device that didn't ask for it",
            &strict,
            strict.by(&c).removing(&strict, &b).adding(&b),
            no(REMOVE),
        );
        case(
            "a member swaps a device that asked for the place it had before",
            &team,
            swap(&c, &b_in, may_take(&b, &team, &[5])),
            no(REMOVE),
        );
        case(
            "a member swaps a device that asked for its place in another chat",
            &team,
            swap(&c, &b_in, may_take(&b, &elsewhere, &[2])),
            no(REMOVE),
        );
        let asked = may_take(&b, &team, &[2]);
        for (what, takes) in [
            ("a member swaps a device that asked for most of a place", asked.takes[..31].to_vec()),
            (
                "a member swaps a device that asked for a place among others, cut wrong",
                [&[0], &asked.takes[..]].concat(),
            ),
        ] {
            case(what, &team, swap(&c, &b_in, Leaf { takes, ..asked.clone() }), no(REMOVE));
        }
        case(
            "a member swaps a device for another of theirs that may take its place",
            &team,
            swap(&c, &b_in, may_take(&b2, &team, &[2])),
            no(REMOVE),
        );
        case(
            "a member swaps a device for one with another name that may take its place",
            &team,
            swap(&c, &b_in, may_take(&renamed(&b, "bobby"), &team, &[2])),
            no(REMOVE),
        );
        let bob_anew = Person { key: SigningKey::from_bytes(&[92; 32]), ..Person::new(2, "bob") };
        case(
            "a member swaps someone for who they are after recovery, who may take their place",
            &team,
            swap(&c, &b_in, may_take(&bob_anew.phone(), &team, &[2])),
            no(REMOVE),
        );
        case(
            "a member lets in a device that fell behind, and takes someone out",
            &team,
            swap(&c, &b_in, may_take(&b, &team, &[2])).removing(&team, &a_in),
            no(REMOVE),
        );
        case(
            "a Claude lets in a device that fell behind",
            &team,
            swap(&c_claude, &b_in, may_take(&b, &team, &[2])),
            no("a connector lets nobody in"),
        );
        case(
            "a member lets in another person's Claude, which fell behind",
            &team,
            swap(&c, &b_claude_in, may_take(&b_claude, &team, &[3])),
            no("a connector is let in by its own person"),
        );
        case("a member lets in their own Claude again", &team, swap(&b_in, &b_claude_in, b_claude.clone()), Ok(()));
        case(
            "someone lets in their own other device again",
            &linked,
            linked.by(&a2).removing(&linked, &a).adding(&a),
            Ok(()),
        );
        case(
            "an admin swaps a device that didn't ask for it",
            &strict,
            strict.by(&a).removing(&strict, &b).adding(&b),
            Ok(()),
        );
        case(
            "a member swaps a device where nobody leads",
            &equal,
            equal.by(&c).removing(&equal, &b).adding(&b),
            Ok(()),
        );
        case(
            "a member swaps someone's device for another of theirs",
            &strict,
            strict.by(&c).removing(&strict, &b).adding(&b2),
            no(REMOVE),
        );
        case(
            "a member swaps someone's device for one with another name",
            &strict,
            strict.by(&c).removing(&strict, &b).adding(&renamed(&b, "bobby")),
            no(REMOVE),
        );
        let old_and_new = |chat: &Chat, by: &Leaf| chat.by(by).removing(chat, &c).adding(&carol_anew.phone());
        case("an admin swaps someone for who they are after recovery", &mild, old_and_new(&mild, &a), Ok(()));
        case("a member swaps someone for who they are after recovery", &mild, old_and_new(&mild, &b), no(REMOVE));
        case(
            "the only admin comes back with a new key, as a member",
            &mild,
            mild.by(&b).seeing_out(&mild, &a, &a).adding(&alice_anew.phone()).setting(everyone),
            Ok(()),
        );
        case(
            "the only admin comes back with a new key, and still an admin",
            &mild,
            mild.by(&b).seeing_out(&mild, &a, &a).adding(&alice_anew.phone()),
            no(RULES),
        );

        // New keys for whoever makes the change.
        case("a member renews their keys", &strict, strict.by(&b).renewing(&b), Ok(()));
        case("a Claude renews its keys", &strict, strict.by(&b_claude).renewing(&b_claude), Ok(()));
        case(
            "a member becomes someone else",
            &strict,
            strict.by(&b).renewing(&d),
            no("a device can’t turn into another"),
        );
        case(
            "a member becomes another of their devices",
            &strict,
            strict.by(&b).renewing(&b2),
            no("a device can’t turn into another"),
        );
        case(
            "a member takes another name",
            &strict,
            strict.by(&b).renewing(&renamed(&b, "alice")),
            no("a device can’t turn into another"),
        );
        case(
            "a member goes back to an app from before rules",
            &strict,
            strict.by(&b).renewing(&outdated(b.clone())),
            no("someone’s app doesn’t know the rules yet"),
        );

        // What the chat is.
        let title = |meta: &mut GroupMeta| meta.title = "Goa".into();
        case("an admin renames the chat", &strict, strict.by(&a).looking(title), Ok(()));
        case("a member renames the chat", &strict, strict.by(&b).looking(title), no(EDIT));
        case("a member renames the chat where everyone may", &mild, mild.by(&b).looking(title), Ok(()));
        case(
            "a Claude renames the chat",
            &equal,
            {
                let with_claude = equal.by(&b).looking(title);
                Change { by: 9, ..with_claude }
            },
            no("nobody in the chat made it"),
        );
        let mild_claude = group(led(&|r| (r.add, r.edit) = (0, 0)), &[&a, &b, &b_claude]);
        case(
            "a Claude renames the chat where everyone may",
            &mild_claude,
            mild_claude.by(&b_claude).looking(title),
            no(EDIT),
        );
        let never = no("what kind of chat it is never changes");
        case(
            "an admin makes the chat a 1:1 chat",
            &strict,
            strict.by(&a).looking(|meta| meta.kind = Kind::Direct as i32),
            never,
        );
        case(
            "an admin says the chat replaces another",
            &strict,
            strict.by(&a).looking(|meta| meta.replaces = vec![1; 16]),
            never,
        );
        case(
            "an admin says the chat is in another",
            &strict,
            strict.by(&a).looking(|meta| meta.chat = vec![1; 16]),
            never,
        );
        let new_detail = |change: Change| {
            let details = Details(with_field(&change.details.0, 7, 1));
            Change { details, ..change }
        };
        case("a member sets a detail no app knows yet", &mild, new_detail(mild.by(&b)), no(RULES));
        case("an admin sets a detail no app knows yet", &mild, new_detail(mild.by(&a)), Ok(()));

        // Its rules.
        let admin = |who: &Person| {
            let account_id = who.account_id();
            move |r: &mut ChatRules| r.admins.push(account_id)
        };
        case("an admin makes a member one too", &strict, strict.by(&a).setting(admin(&bob)), Ok(()));
        case("a member makes themselves an admin", &strict, strict.by(&b).setting(admin(&bob)), no(RULES));
        case(
            "an admin makes someone who isn't in it an admin",
            &strict,
            strict.by(&a).setting(admin(&dave)),
            no("an admin or a guest isn’t in it"),
        );
        case(
            "an admin makes someone an admin as they come in",
            &strict,
            strict.by(&a).adding(&d).setting(admin(&dave)),
            Ok(()),
        );
        case("the last admin steps down", &strict, strict.by(&a).setting(everyone), Ok(()));
        case(
            "the last admin steps down and leaves something to admins",
            &strict,
            strict.by(&a).setting(|r| r.admins.clear()),
            no("it leaves something to admins, and has none"),
        );
        case("an admin sets a timer", &strict, strict.by(&a).setting(|r| r.disappear_after_s = 60), Ok(()));
        case("a member sets a timer", &mild, mild.by(&b).setting(|r| r.disappear_after_s = 60), no(RULES));
        case(
            "a member sets a timer where nobody leads",
            &equal,
            equal.by(&b).setting(|r| r.disappear_after_s = 60),
            Ok(()),
        );
        case("a member pins something", &mild, mild.by(&b).setting(|r| r.pins = vec![vec![1, 2, 3]]), Ok(()));
        case(
            "a member pins something where only admins may",
            &strict,
            strict.by(&b).setting(|r| r.pins = vec![vec![1, 2, 3]]),
            no(EDIT),
        );
        case("a member describes the chat", &mild, mild.by(&b).setting(|r| r.description = "Tides".into()), Ok(()));
        case("a member resets the link", &mild, mild.by(&b).setting(|r| r.join_link = link(true)), no(RULES));
        case(
            "a member calls someone a guest",
            &mild,
            mild.by(&b).setting(|r| r.guests = vec![carol.account_id()]),
            no(RULES),
        );
        case("a member forgives someone", &out, out.by(&b).setting(|r| r.removed.clear()), no(RULES));
        let new_rule = |change: Change, number| {
            let rules = change.rules.as_ref().map(|r| Rules { fields: with_field(&r.fields, number, 1), ..r.clone() });
            Change { rules, ..change }
        };
        case("a member sets a rule no app knows yet", &mild, new_rule(mild.by(&b), 18), no(RULES));
        case("an admin sets a rule no app knows yet", &mild, new_rule(mild.by(&a), 18), Ok(()));
        case(
            "an admin drops the rules",
            &strict,
            Change { rules: None, ..strict.by(&a) },
            no("a chat keeps its rules"),
        );
        let unlikely = |r: &mut ChatRules| r.add = 7;
        case("an admin lets nobody any app knows of add people", &mild, mild.by(&a).setting(unlikely), Ok(()));
        let odd = group(led(&unlikely), &[&a, &b, &c]);
        case("a member adds someone where nobody any app knows of may", &odd, odd.by(&b).adding(&d), no(ADD));
        case(
            "a Claude sets a rule where nobody leads",
            &{ group(Some(rules(|_| ())), &[&a, &b, &b_claude]) },
            {
                let chat = group(Some(rules(|_| ())), &[&a, &b, &b_claude]);
                chat.by(&b_claude).setting(|r| r.quiet = true)
            },
            no(RULES),
        );

        // The first ones.
        let first = |set: fn(&mut ChatRules)| plain.by(&b).setting(set);
        case("someone describes a chat without rules", &plain, first(|r| r.description = "Tides".into()), Ok(()));
        case("someone becomes the first admin", &plain, plain.by(&b).setting(admin(&bob)), Ok(()));
        case(
            "someone leaves something to admins and there are none",
            &plain,
            first(|r| r.add = ADMINS),
            no("it leaves something to admins, and has none"),
        );
        let old_app = group(None, &[&a, &b, &outdated(c.clone())]);
        case(
            "the first rules while someone's app is too old",
            &old_app,
            old_app.by(&b).setting(|r| r.quiet = true),
            no("someone’s app doesn’t know the rules yet"),
        );
        let twice = group(None, &[&a, &b, &alice_anew.phone()]);
        case(
            "the first rules while someone is in it with an old key too",
            &twice,
            twice.by(&b).setting(|r| r.quiet = true),
            no("someone is in it twice, as two different people"),
        );
        case(
            "the first rules once the old key has gone",
            &twice,
            twice.by(&b).removing(&twice, &a).setting(|r| r.quiet = true),
            Ok(()),
        );
        let unvouched = group(None, &[&a, &b, &false_a2]);
        case(
            "the first rules while someone calls themselves another",
            &unvouched,
            unvouched.by(&b).setting(|r| r.quiet = true),
            no("nobody vouches for one of the devices in it"),
        );
        let left_behind = group(None, &[&a, &b, &c_claude]);
        case(
            "the first rules while a Claude is without its person",
            &left_behind,
            left_behind.by(&b).setting(|r| r.quiet = true),
            no("a connector would stay without its person"),
        );
        let claude = group(None, &[&a, &b, &b_claude]);
        case("a Claude sets the first rules", &claude, claude.by(&b_claude).setting(|r| r.quiet = true), no(RULES));
        case("anything goes without rules", &plain, plain.by(&b).removing(&plain, &a).adding(&false_a2), Ok(()));

        // 1:1 chats, and what's no chat.
        case("one of two sets a timer", &two, two.by(&b).setting(|r| r.disappear_after_s = 60), Ok(()));
        case("one of two links a device", &two, two.by(&b).adding(&b2), Ok(()));
        case("one of two leads", &two, two.by(&b).setting(admin(&bob)), no("a 1:1 chat has no admins"));
        case("one of two brings in a third", &two, two.by(&b).adding(&d), no("a 1:1 chat has two people"));
        for (what, kind) in [("a call gets rules", Kind::Call), ("our devices' group gets rules", Kind::Devices)] {
            let chat = Chat::new(kind, None, &[&a, &a2]);
            case(what, &chat, chat.by(&a).setting(|r| r.quiet = true), no("only chats have rules"));
        }

        // A change with nothing in it, and one from nowhere.
        case("nothing", &strict, strict.by(&b), Ok(()));
        case("a change by nobody", &strict, Change { by: 77, ..strict.by(&a) }, no("nobody in the chat made it"));
        cases
    }

    #[test]
    fn every_change_gets_its_verdict() {
        for case in cases() {
            assert_eq!(judge(&case.chat, &case.change), case.verdict, "{}", case.what);
        }
    }

    /// The cases as they were first judged. Someone's app from back then goes
    /// on judging them so, and has to be in the same chat as this one.
    ///
    /// New ones are added by running this with `STORE_JUDGED=1`. One that
    /// fails here is never put right by changing the file.
    #[test]
    fn verdicts_never_change() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/judged.json");
        let mut stored: Stored = match std::fs::read(&path) {
            Ok(bytes) => Stored::read(&serde_json::from_slice(&bytes).unwrap()),
            Err(_) => Stored::default(),
        };
        for (what, case) in &stored.cases {
            let (chat, change, allowed) = stored.case(case);
            let verdict = judge(&chat, &change);
            assert_eq!(verdict.is_ok(), allowed, "{what}: {verdict:?}");
        }
        for case in cases() {
            let as_stored = stored.keep(&case);
            match stored.cases.get(case.what) {
                Some(before) => assert_eq!(*before, as_stored, "this case is another one now: {}", case.what),
                None if std::env::var_os("STORE_JUDGED").is_some() => {
                    stored.cases.insert(case.what.into(), as_stored);
                }
                None => panic!("not in tests/judged.json yet: {}. Run this test with STORE_JUDGED=1", case.what),
            }
        }
        if std::env::var_os("STORE_JUDGED").is_some() {
            std::fs::write(&path, stored.write()).unwrap();
        }
    }

    /// Cases as they're stored: who's in them by name, and what's in a group
    /// or a leaf in hex, as it's written there.
    #[derive(Default)]
    struct Stored {
        leaves: Map<String, Value>,
        cases: Map<String, Value>,
    }

    impl Stored {
        fn read(all: &Value) -> Self {
            let part = |name: &str| all[name].as_object().unwrap().clone();
            Self { leaves: part("leaves"), cases: part("cases") }
        }

        /// One case, and one leaf, on each line.
        fn write(&self) -> String {
            let lines = |part: &Map<String, Value>| {
                let lines: Vec<String> =
                    part.iter().map(|(name, value)| format!("  {}: {value}", json!(name))).collect();
                lines.join(",\n")
            };
            format!("{{\"leaves\": {{\n{}\n}},\n\"cases\": {{\n{}\n}}}}\n", lines(&self.leaves), lines(&self.cases))
        }

        fn case(&self, case: &Value) -> (Chat, Change, bool) {
            let bytes = |value: &Value| hex::decode(value.as_str().unwrap()).unwrap();
            // Only what was judged since then has it.
            let later = |value: &Value| if value.is_null() { Vec::new() } else { bytes(value) };
            let leaf = |name: &Value| {
                let leaf = &self.leaves[name.as_str().unwrap()];
                let (key, identity) = (bytes(&leaf["key"]), bytes(&leaf["identity"]));
                Leaf {
                    place: later(&leaf["place"]),
                    takes: later(&leaf["takes"]),
                    ..Leaf::new(key, &identity, leaf["knows_rules"].as_bool().unwrap())
                }
            };
            let number = |value: &Value| value.as_u64().unwrap() as u32;
            let state = |of: &Value| {
                let rules = Some(&of["rules"]).filter(|r| !r.is_null());
                (Details::read(&bytes(&of["details"])).unwrap(), rules.map(|r| Rules::read(&bytes(r)).unwrap()))
            };
            let (details, rules) = state(&case["chat"]);
            let leaves = case["chat"]["leaves"].as_array().unwrap();
            let leaves = leaves.iter().enumerate().map(|(place, name)| (place as u32, leaf(name))).collect();
            let chat = Chat { id: later(&case["chat"]["id"]), details, rules, leaves };
            let change = &case["change"];
            let (details, rules) = state(change);
            let change = Change {
                by: number(&change["by"]),
                renewed: Some(&change["renewed"]).filter(|r| !r.is_null()).map(leaf),
                adds: change["adds"].as_array().unwrap().iter().map(leaf).collect(),
                removes: {
                    let removes = change["removes"].as_array().unwrap();
                    removes.iter().map(|pair| (number(&pair[0]), number(&pair[1]))).collect()
                },
                details,
                rules,
            };
            (chat, change, case["allowed"].as_bool().unwrap())
        }

        fn keep(&mut self, case: &Case) -> Value {
            let later = |stored: &mut Value, name: &str, bytes: &[u8]| {
                if !bytes.is_empty() {
                    stored[name] = json!(hex::encode(bytes));
                }
            };
            let mut leaf = |leaf: &Leaf| {
                let mut stored = json!({
                    "key": hex::encode(&leaf.key),
                    "identity": hex::encode(leaf.identity.encode_to_vec()),
                    "knows_rules": leaf.knows_rules,
                });
                later(&mut stored, "place", &leaf.place);
                later(&mut stored, "takes", &leaf.takes);
                if let Some((name, _)) = self.leaves.iter().find(|(_, known)| **known == stored) {
                    return name.clone();
                }
                let name = format!("{} {}", leaf.identity.username, self.leaves.len());
                self.leaves.insert(name.clone(), stored);
                name
            };
            let state = |details: &Details, rules: &Option<Rules>| {
                (hex::encode(details.write()), rules.as_ref().map(|r| hex::encode(r.write())))
            };
            let leaves: Vec<_> = case.chat.leaves.values().map(&mut leaf).collect();
            let adds: Vec<_> = case.change.adds.iter().map(&mut leaf).collect();
            let renewed = case.change.renewed.as_ref().map(&mut leaf);
            let (details, rules) = state(&case.chat.details, &case.chat.rules);
            let (new_details, new_rules) = state(&case.change.details, &case.change.rules);
            let mut chat = json!({"details": details, "rules": rules, "leaves": leaves});
            later(&mut chat, "id", &case.chat.id);
            json!({
                "chat": chat,
                "change": {
                    "by": case.change.by, "renewed": renewed, "adds": adds, "removes": case.change.removes,
                    "details": new_details, "rules": new_rules,
                },
                "allowed": case.verdict.is_ok(),
            })
        }
    }

    /// Too long for the file.
    #[test]
    fn a_chat_says_only_so_much_about_itself() {
        let (alice, bob) = (Person::new(1, "alice").phone(), Person::new(2, "bob").phone());
        let chat = Chat::new(Kind::Group, Some(rules(|_| ())), &[&alice, &bob]);
        let text = |length| "x".repeat(length);
        let described = |length| judge(&chat, &chat.by(&bob).setting(|r| r.description = text(length)));
        assert_eq!(described(MAX_BYTES - 4), Ok(()));
        assert_eq!(described(MAX_BYTES - 3), Err("it says too much about the chat"));
        assert_eq!(judge(&chat, &chat.by(&bob).looking(|m| m.title = text(MAX_BYTES))), described(MAX_BYTES));
    }

    /// Whatever someone writes there, it's read the same everywhere and never
    /// stops an app.
    #[test]
    fn junk_is_read_or_refused() {
        let mut seed = 1u64;
        let mut byte = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 56) as u8
        };
        let real = rules(|r| (r.admins, r.description) = (vec![vec![1; 16]], "Tides".into())).write();
        for round in 0..20_000 {
            let mut bytes: Vec<u8> =
                if round % 2 == 0 { (0..byte() % 40).map(|_| byte()).collect() } else { real.clone() };
            if let Some(at) = (byte() as usize).checked_rem(bytes.len()) {
                bytes[at] = byte();
            }
            if let Some(fields) = Fields::read(&bytes) {
                assert_eq!(fields.length(), bytes.len());
                assert_eq!(Fields::read(&fields.write()), Some(fields));
            }
            let _ = (Rules::read(&bytes), Details::read(&bytes).map(|d| d.kind()), Leaf::new(Vec::new(), &bytes, true));
        }
        // As the protocol's own reader has it, wherever both read it.
        assert_eq!(first_field(&[0x82, 0x01, 0x02, 7, 7, 9]), Some((16, 5)));
        assert_eq!(first_field(&[0x3D, 1, 2, 3, 4, 5]), Some((7, 5)));
        assert_eq!(first_field(&[0x39, 1, 2, 3, 4, 5, 6, 7, 8]), Some((7, 9)));
        assert_eq!(first_field(&[0x38, 0x80, 0x01, 5]), Some((7, 3)));
        for broken in [&[0x3A, 5, 1][..], &[0x38], &[0x38, 0x80], &[0x00, 1], &[0x3B, 1], &[0x3D, 1, 2, 3], &[0xFF; 12]]
        {
            assert_eq!(first_field(broken), None, "{broken:?}");
        }
    }
}
