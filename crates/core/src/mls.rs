//! MLS group helpers: configuration, creation, delivery ids, member lists.

use std::collections::HashSet;

use messenger_protocol::{
    v1::{ChatRules, GroupMeta, MemberIdentity},
    CHAT_RULES_EXTENSION_TYPE, DELIVERY_ID_LABEL, GROUP_META_EXTENSION_TYPE, MAILBOX_ID_LEN,
};
use openmls::prelude::{
    CommitBuilderStageError, CredentialType, Extension, ExtensionType, Extensions, GroupContext, GroupId, KeyPackage,
    KeyPackageIn, KeyPackageVerifyError, LeafNodeIndex, LeafNodeParameters, Member, MlsGroup, MlsGroupJoinConfig,
    MlsMessageBodyIn, MlsMessageIn, MlsMessageOut, Proposal, ProtocolVersion, RequiredCapabilitiesExtension, Sender,
    StagedWelcome, UnknownExtension, PURE_CIPHERTEXT_WIRE_FORMAT_POLICY,
};
use openmls_basic_credential::SignatureKeyPair;
use openmls_traits::OpenMlsProvider;
use prost::Message;
use tls_codec::DeserializeBytes;

use crate::{
    error::mls,
    judge::{self, Chat, Details, Leaf, Rules},
    keys::{self, CIPHERSUITE},
    names::mark,
    provider::Provider,
    rules, Error, Result,
};

/// OpenMLS pads every encrypted message to a multiple of this many bytes, on
/// top of the Padmé padding applied to message content.
const PADDING_SIZE: usize = 64;

/// Settings for groups we join. Commits and application messages are always
/// encrypted (PrivateMessage), so the server can't see membership changes.
pub fn join_config() -> MlsGroupJoinConfig {
    MlsGroupJoinConfig::builder()
        .wire_format_policy(PURE_CIPHERTEXT_WIRE_FORMAT_POLICY)
        .use_ratchet_tree_extension(true)
        .padding_size(PADDING_SIZE)
        // No past-epoch secrets: the server's ordering rule means nothing
        // from an old epoch is ever delivered after a commit.
        .max_past_epochs(0)
        .build()
}

/// What every device in a group must know: what's in it. A chat with rules
/// always has exactly this (see judge.rs).
pub fn required_capabilities(rules: bool) -> RequiredCapabilitiesExtension {
    let kinds = [GROUP_META_EXTENSION_TYPE, CHAT_RULES_EXTENSION_TYPE].map(ExtensionType::Unknown);
    let kinds = if rules { &kinds[..] } else { &kinds[..1] };
    RequiredCapabilitiesExtension::new(kinds, &[], &[CredentialType::Basic])
}

/// The group context's extensions: what kind of group it is with its title
/// and so on, and a chat's rules, once it has some.
fn group_extensions(details: &Details, rules: Option<&Rules>) -> Result<Extensions<GroupContext>> {
    let mut all = vec![Extension::Unknown(GROUP_META_EXTENSION_TYPE, UnknownExtension(details.write()))];
    if let Some(rules) = rules {
        all.push(Extension::Unknown(CHAT_RULES_EXTENSION_TYPE, UnknownExtension(rules.write())));
    }
    all.push(Extension::RequiredCapabilities(required_capabilities(rules.is_some())));
    Extensions::from_vec(all).map_err(mls)
}

/// Creates a new group with only us in it.
pub fn create_group(
    provider: &Provider<'_>,
    signer: &SignatureKeyPair,
    account_id: &[u8],
    username: &str,
    device: Option<&keys::DeviceCert>,
    meta: &GroupMeta,
) -> Result<MlsGroup> {
    create_group_as(&keys::random_bytes::<16>()?, provider, signer, account_id, username, device, meta)
}

/// The same, under an id made before (16 random bytes too).
pub fn create_group_as(
    id: &[u8],
    provider: &Provider<'_>,
    signer: &SignatureKeyPair,
    account_id: &[u8],
    username: &str,
    device: Option<&keys::DeviceCert>,
    meta: &GroupMeta,
) -> Result<MlsGroup> {
    let extensions = group_extensions(&Details::default().with(&GroupMeta::default(), meta), None)?;
    MlsGroup::builder()
        .with_group_id(GroupId::from_slice(id))
        .ciphersuite(CIPHERSUITE)
        .with_wire_format_policy(PURE_CIPHERTEXT_WIRE_FORMAT_POLICY)
        .use_ratchet_tree_extension(true)
        .padding_size(PADDING_SIZE)
        .max_past_epochs(0)
        .with_capabilities(keys::capabilities(provider.knows_rules()))
        .with_group_context_extensions(extensions)
        .build(provider, signer, keys::credential(account_id, username, signer, device))
        .map_err(mls)
}

pub fn load_group(provider: &Provider<'_>, id: &[u8]) -> Result<MlsGroup> {
    provider.note_load();
    MlsGroup::load(provider.storage(), &GroupId::from_slice(id))?
        .ok_or_else(|| Error::Internal("group state missing".into()))
}

/// A group that stays loaded while its messages are opened one after another:
/// loading it takes longer than the rest together.
///
/// Opening a message deletes the key it used, and that's stored right away. So
/// this group is as it would be loaded again, until someone else loads it: they
/// may change it, and used keys would come back with this one. It's for one
/// transaction, which nobody else can write in.
#[derive(Default)]
pub struct Kept(Option<(MlsGroup, u32)>);

impl Kept {
    /// The group, and what to give back with it ([`Self::keep`]) if nothing
    /// but opening a message was done with it.
    pub fn take(&mut self, provider: &Provider<'_>, id: &[u8]) -> Result<(MlsGroup, u32)> {
        match self.0.take() {
            Some((group, loads)) if loads == provider.loads() && group.group_id().as_slice() == id => {
                Ok((group, loads))
            }
            _ => Ok((load_group(provider, id)?, provider.loads())),
        }
    }

    pub fn keep(&mut self, group: MlsGroup, loads: u32) {
        self.0 = Some((group, loads));
    }
}

/// The mailbox for the group's current epoch. Every member derives the same
/// id from the MLS exporter, and nobody else can. It says nothing about the
/// group; what's posted there still names it (see docs/ARCHITECTURE.md).
pub fn delivery_id(provider: &Provider<'_>, group: &MlsGroup) -> Result<Vec<u8>> {
    group.export_secret(provider.crypto(), DELIVERY_ID_LABEL, &[], MAILBOX_ID_LEN).map_err(mls)
}

pub fn group_meta(group: &MlsGroup) -> GroupMeta {
    group
        .extensions()
        .unknown(GROUP_META_EXTENSION_TYPE)
        .and_then(|ext| GroupMeta::decode(ext.0.as_slice()).ok())
        .unwrap_or_default()
}

/// A change to a group, for one commit.
#[derive(Default)]
pub struct Change<'a> {
    pub adds: Vec<KeyPackage>,
    pub removes: Vec<LeafNodeIndex>,
    /// The details it should have from now on.
    pub details: Option<GroupMeta>,
    /// What to change about a chat's rules. One without any gets them.
    pub rules: Option<&'a dyn Fn(&mut ChatRules)>,
    /// New keys for this device in the group, even if nothing else changes.
    pub renew: bool,
    /// Whatever the chat's rules say (tests only).
    pub regardless: bool,
}

/// Makes the commit for a change, and the invitation for whoever it adds. The
/// requests to leave that are waiting go along with it, and a change without
/// anything in it is only for them. `None` if there's nothing to do.
///
/// Every commit in a chat is made here, since one with rules asks more of it
/// than the change itself: whoever goes is no admin any more, their connector
/// goes along, and what this app doesn't know stays as it is. It's held
/// against the rules as everyone else will do, so that one they'd refuse is
/// never sent.
pub fn commit(
    provider: &Provider<'_>,
    signer: &SignatureKeyPair,
    group: &mut MlsGroup,
    change: Change<'_>,
) -> Result<Option<(MlsMessageOut, Option<MlsMessageOut>)>> {
    let Change { adds, mut removes, details, rules: new_rules, renew, regardless } = change;
    let only_requests = adds.is_empty() && removes.is_empty() && details.is_none() && new_rules.is_none() && !renew;
    let chat = Chat::of(group).map_err(|why| Error::Mls(why.into()))?;
    let details = details.map_or(chat.details.clone(), |new| chat.details.with(&group_meta(group), &new));
    let mut new = chat.rules.clone();
    if new.is_some() || new_rules.is_some() {
        let coming: Vec<Leaf> = adds.iter().map(Leaf::coming).collect();
        let taken: HashSet<u32> = removes.iter().map(|place| place.u32()).collect();
        let mut going = drop_requests(provider, group, &chat)?;
        going.extend(&taken);
        let stay = |going: &HashSet<u32>| -> Vec<&Leaf> {
            chat.leaves.iter().filter(|(place, _)| !going.contains(place)).map(|(_, l)| l).chain(&coming).collect()
        };
        let after = stay(&going);
        for (place, leaf) in &chat.leaves {
            if !going.contains(place) && leaf.is_connector() && !judge::has_device(&after, leaf) {
                removes.push(LeafNodeIndex::new(*place));
            }
        }
        let me = chat.leaves.get(&group.own_leaf_index().u32()).ok_or_else(|| Error::Internal("we're gone".into()))?;
        if let Some(old) = after.iter().find(|leaf| !leaf.knows_rules) {
            return Err(Error::NotAllowed(if old.account_id() == me.account_id() {
                rules::OURS_NEED_NEWER_APP.into()
            } else {
                rules::needs_newer_app(&mark(&old.identity.username))
            }));
        }
        let before = chat.rules.clone().unwrap_or_default();
        let due = before.once(&chat.leaves, &after);
        let mut known = due.known.clone();
        if !known.admins.is_empty() && due.led_by(me.account_id()) {
            let out = taken.iter().filter_map(|place| chat.leaves.get(place)).filter(|l| !judge::has_device(&after, l));
            rules::shut_out(&mut known, out.map(Leaf::account_id), coming.iter().map(Leaf::account_id));
        }
        if let Some(change) = new_rules {
            change(&mut known);
        }
        new = Some(due.with(known));
    }

    let outdated = is_outdated(provider, group);
    let changed = details != chat.details || new != chat.rules;
    let nothing = adds.is_empty() && removes.is_empty() && !changed && !renew;
    if nothing && !(only_requests && group.has_pending_proposals()) {
        return Ok(None);
    }
    let extensions = if changed { Some(group_extensions(&details, new.as_ref())?) } else { None };
    let mut commit = group
        .commit_builder()
        .force_self_update(renew || outdated || !adds.is_empty())
        .propose_adds(adds)
        .propose_removals(removes);
    if let Some(extensions) = extensions {
        commit = commit.propose_group_context_extensions(extensions).map_err(mls)?;
    }
    if outdated {
        let capabilities = keys::capabilities(provider.knows_rules());
        commit = commit.leaf_node_parameters(LeafNodeParameters::builder().with_capabilities(capabilities).build());
    }
    let made = commit
        .load_psks(provider.storage())
        .map_err(mls)?
        .build(provider.rand(), provider.crypto(), signer, |_| true)
        .map_err(mls)?
        .stage_commit(provider)
        .map_err(|e| match e {
            CommitBuilderStageError::KeyStoreError(e) => e.into(),
            e => mls(e),
        })?;
    let staged = group.pending_commit().ok_or_else(|| Error::Internal("the commit is gone".into()))?;
    match judge::check(group, &Sender::Member(group.own_leaf_index()), staged) {
        Err(why) if !regardless => return Err(Error::NotAllowed(why.into())),
        _ => {}
    }
    let (commit, welcome, _) = made.into_messages();
    Ok(Some((commit, welcome)))
}

/// Whether this device's app knows something its leaf in the group doesn't
/// tell the others yet.
pub fn is_outdated(provider: &Provider<'_>, group: &MlsGroup) -> bool {
    let Some(leaf) = group.own_leaf_node() else { return false };
    let told = leaf.capabilities().extensions();
    keys::capabilities(provider.knows_rules()).extensions().iter().any(|kind| !told.contains(kind))
}

/// Forgets the requests to leave that a chat's rules don't allow, which were
/// kept before it had any. Returns who goes on account of the others.
fn drop_requests(provider: &Provider<'_>, group: &mut MlsGroup, chat: &Chat) -> Result<HashSet<u32>> {
    let mut going = HashSet::new();
    let mut refused = Vec::new();
    for request in group.pending_proposals() {
        let (Proposal::Remove(remove), Sender::Member(asks)) = (request.proposal(), request.sender()) else {
            refused.push(request.proposal_reference_ref().clone());
            continue;
        };
        let goes = remove.removed().u32();
        match (chat.leaves.get(&asks.u32()), chat.leaves.get(&goes)) {
            (Some(asks), Some(leaf)) if judge::may_ask(asks, leaf) => {
                going.insert(goes);
            }
            _ => refused.push(request.proposal_reference_ref().clone()),
        }
    }
    for request in refused {
        group.remove_pending_proposal(provider.storage(), &request).map_err(mls)?;
    }
    Ok(going)
}

/// One leaf of a group: one device of someone in it.
#[derive(Clone)]
pub struct MemberInfo {
    pub index: LeafNodeIndex,
    pub identity: MemberIdentity,
    pub signature_key: Vec<u8>,
}

impl MemberInfo {
    /// The key this person's safety number is made from.
    pub fn account_key(&self) -> Vec<u8> {
        keys::account_key_of(&self.identity, &self.signature_key)
    }

    /// Whether it's a connector, not a device (see connector.rs).
    pub fn is_connector(&self) -> bool {
        keys::is_connector(&self.identity, &self.signature_key)
    }

    /// Whether another leaf is the same person's: the same account, name and
    /// key.
    pub fn is_same_person(&self, other: &Self) -> bool {
        self.identity.account_id == other.identity.account_id
            && self.identity.username == other.identity.username
            && self.account_key() == other.account_key()
    }
}

/// Every leaf of a group: each device of each person in it.
pub fn members(group: &MlsGroup) -> Vec<MemberInfo> {
    infos(group.members())
}

/// The same of a group we're invited to.
pub fn members_to_be(invitation: &StagedWelcome) -> Vec<MemberInfo> {
    infos(invitation.members())
}

fn infos(members: impl Iterator<Item = Member>) -> Vec<MemberInfo> {
    members
        .filter_map(|m| {
            keys::identity_of(&m.credential).map(|identity| MemberInfo {
                index: m.index,
                identity,
                signature_key: m.signature_key,
            })
        })
        .collect()
}

/// One leaf per person (their first in the tree): a group's people rather
/// than their devices.
pub fn people(group: &MlsGroup) -> Vec<MemberInfo> {
    let mut seen = std::collections::HashSet::new();
    members(group).into_iter().filter(|m| seen.insert(m.identity.account_id.clone())).collect()
}

pub fn member_names(group: &MlsGroup) -> Vec<String> {
    let mut names: Vec<String> = people(group).into_iter().map(|m| m.identity.username).collect();
    names.sort();
    names
}

/// Checks every leaf's credential (see [`keys::member_is_valid`]).
pub fn check_members(group: &MlsGroup) -> Result<()> {
    for member in members(group) {
        if !keys::member_is_valid(&member.identity, &member.signature_key) {
            return Err(Error::Mls(format!("a device of {} has a bad certificate", member.identity.username)));
        }
    }
    Ok(())
}

/// Opens an invitation, without storing anything yet, even one to a group of
/// an id we already have: whether that one may be replaced is the caller's to
/// decide.
///
/// The dates in the members' keys aren't checked. They say how long someone
/// can be added with that key, and whoever added them looked. A chat outlives
/// them, so checking here would keep new people and devices out of old chats.
pub fn open_invitation(provider: &Provider<'_>, payload: &[u8]) -> Result<StagedWelcome> {
    let message = MlsMessageIn::tls_deserialize_exact_bytes(payload).map_err(mls)?;
    let MlsMessageBodyIn::Welcome(welcome) = message.extract() else {
        return Err(Error::Mls("not a Welcome".into()));
    };
    Ok(StagedWelcome::build_from_welcome(provider, &join_config(), welcome)?
        .skip_lifetime_validation()
        .replace_old_group()
        .build()?)
}

/// Whether a key package has nothing wrong with it but its age: its device
/// hasn't been online for months, so it can't be added until it has.
pub fn has_expired(crypto: &openmls_libcrux_crypto::CryptoProvider, bytes: &[u8]) -> bool {
    KeyPackageIn::tls_deserialize_exact_bytes(bytes).is_ok_and(|key_package| {
        matches!(key_package.validate(crypto, ProtocolVersion::Mls10), Err(KeyPackageVerifyError::LifetimeError(_)))
    })
}

/// Parses and verifies a key package, and checks it belongs to the directory
/// entry we looked up: same account id and username, and signed either by
/// the account key (the account's first device) or by `device_key`, a linked
/// device the account key vouched for.
pub fn check_key_package(
    crypto: &openmls_libcrux_crypto::CryptoProvider,
    bytes: &[u8],
    account_id: &[u8],
    username: &str,
    identity_key: &[u8],
    device_key: &[u8],
) -> Result<KeyPackage> {
    let (key_package_in, rest) =
        KeyPackageIn::tls_deserialize_bytes(bytes).map_err(|_| Error::Mls("malformed key package".into()))?;
    if !rest.is_empty() {
        return Err(Error::Mls("trailing bytes after key package".into()));
    }
    let key_package = key_package_in.validate(crypto, ProtocolVersion::Mls10).map_err(mls)?;
    if key_package.ciphersuite() != CIPHERSUITE {
        return Err(Error::Mls("key package uses another ciphersuite".into()));
    }
    let leaf = key_package.leaf_node();
    let signature_key = leaf.signature_key().as_slice();
    if signature_key != identity_key && signature_key != device_key {
        return Err(Error::Mls(format!("key package for {username} is not signed by their registered key")));
    }
    let Some(id) = keys::identity_of(leaf.credential()) else {
        return Err(Error::Mls(format!("key package does not name {username}")));
    };
    if id.account_id != account_id || id.username != username {
        return Err(Error::Mls(format!("key package does not name {username}")));
    }
    // A linked device: the certificate must be the account key's.
    let first_device = signature_key == identity_key && id.certificate.is_empty();
    let linked =
        !id.certificate.is_empty() && id.account_key == identity_key && keys::member_is_valid(&id, signature_key);
    if !first_device && !linked {
        return Err(Error::Mls(format!("a device of {username} isn't vouched for by their account key")));
    }
    Ok(key_package)
}
