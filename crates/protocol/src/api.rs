//! JSON bodies of the HTTP API. All binary fields are base64url without padding.
//!
//! | Method | Path | Auth | Body → Response |
//! |---|---|---|---|
//! | GET | `/v1/server` | none | → [`ServerInfo`] (whether signing up needs an invite, whether calls are on, how many devices a post can wake, whether it has terms, and who takes reports) |
//! | POST | `/v1/accounts` | proof of key possession | [`RegisterRequest`] → [`RegisterResponse`] |
//! | POST | `/v1/accounts/recover` | recovery key | [`RecoverRequest`] → [`RegisterResponse`] |
//! | POST | `/v1/accounts/delete` | recovery key | [`DeleteAccountRequest`] → [`Empty`] (without a device; frees the username) |
//! | DELETE | `/v1/accounts/me` | signed | → [`Empty`] (frees the username) |
//! | POST | `/v1/invites` | signed | → [`InviteResponse`], or 429 with [`crate::invite::MAX_OPEN_INVITES`] waiting |
//! | POST | `/v1/accounts/me/recovery-key` | signed + new recovery key | [`NewRecoveryKeyRequest`] → [`Empty`] |
//! | GET | `/v1/directory/{username}` | none | → [`DirectoryEntry`] |
//! | POST | `/v1/directory/{username}/key-package` | none | → [`KeyPackageResponse`] (consumes one) |
//! | POST | `/v1/key-packages` | signed | [`UploadKeyPackagesRequest`] → [`KeyPackageCount`] |
//! | DELETE | `/v1/key-packages` | signed | → [`KeyPackageCount`] (removes all) |
//! | GET | `/v1/key-packages/count` | signed | → [`KeyPackageCount`] |
//! | POST | `/v1/mailboxes/{mailbox}/messages` | none | [`PostMessage`] → [`PostResponse`], or 409 [`ConflictResponse`] |
//! | POST | `/v1/fetch` | none | [`FetchRequest`] → [`FetchResponse`] |
//! | GET | `/v1/push` | none | → [`PushInfo`] |
//! | PUT | `/v1/push` | signed | [`PushRegistration`] → [`PushRegistered`] |
//! | DELETE | `/v1/push` | signed | → [`Empty`] (no more pushes) |
//! | POST | `/v1/push/wake-token` | signed | → [`PushRegistered`] (a new wake token; the old one stops working) |
//! | POST | `/v1/blobs` | signed | [`NewBlobRequest`] → [`NewBlobResponse`], or 413 / 429 |
//! | PUT | `/v1/blobs/{id}` | none | the encrypted file → [`Empty`] (when the server keeps files itself) |
//! | POST | `/v1/blobs/{id}/done` | none | → [`Empty`], once the file is in the bucket [`UploadTarget`] named |
//! | GET | `/v1/blobs/{id}` | none | → the encrypted file, or a redirect to a short-lived link to it |
//! | PUT | `/v1/backup` | signed | [`PutBackupRequest`] → [`Empty`], or 409 [`error_code::BACKUP_KEY`] / [`error_code::BACKUP_ELSEWHERE`] |
//! | GET | `/v1/backup` | signed | → [`BackupResponse`] |
//! | DELETE | `/v1/backup` | signed | → [`Empty`] |
//! | GET | `/v1/directory/{username}/devices` | none | → [`DeviceList`] |
//! | POST | `/v1/directory/{username}/device-key-packages` | none | → [`DeviceKeyPackages`] (consumes one per device) |
//! | GET | `/v1/devices` | signed | → [`DeviceList`] (ours) |
//! | POST | `/v1/devices` | signed by the account key | [`RegisterDeviceRequest`] → [`DeviceList`], or 409 past [`crate::MAX_DEVICES`] |
//! | DELETE | `/v1/devices/{device_id}` | signed | → [`DeviceList`] |
//! | PUT | `/v1/links/{link_id}` | signed | [`LinkBundle`] → [`Empty`] (kept 10 minutes) |
//! | GET | `/v1/links/{link_id}` | none | → [`LinkBundle`], deleted once fetched; 404 until it's there |
//! | POST | `/v1/calls` | signed | → [`NewCallResponse`]: opens a room for a call, or 429 |
//! | POST | `/v1/calls/{room}/join` | ticket | → [`CallJoined`], or 404 once the call has ended |
//! | GET | `/v1/calls/{room}` | ticket | → [`CallStatus`] |
//!
//! Signed requests come from a device: [`header::DEVICE`] names it and its
//! device key signs them. Without that header the account key signs, as
//! every request did before an account could have several devices.
//!
//! Mailbox ids are capabilities: whoever knows one can read and post. Group
//! mailboxes are derived from the MLS exporter, so only members know them.
//!
//! Wake tokens are capabilities too: a post that names an account's wake
//! token makes the server push that account's device. Members share theirs
//! inside the group, so only they can wake each other.
//!
//! So are blob ids. An account asks for one, then uploads an encrypted file
//! under it; whoever is given the id can fetch the file, which is useless
//! without the key that travels with the id inside MLS. Fetching needs no
//! account, so the server can't tell who fetched what.
//!
//! And so are call tickets: whoever has a room's ticket, which travels inside
//! MLS too, can join it, by sending it in [`header::CALL_TICKET`]. What's said
//! there is encrypted with keys the ticket doesn't give.

use serde::{Deserialize, Serialize};

use crate::b64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterRequest {
    pub username: String,
    /// Ed25519 public key; also the MLS signature key of the device.
    #[serde(with = "b64")]
    pub identity_key: Vec<u8>,
    /// Ed25519 public key derived from the recovery key.
    #[serde(with = "b64")]
    pub recovery_key: Vec<u8>,
    /// Mailbox where invitations (MLS Welcomes) for this account arrive.
    #[serde(with = "b64")]
    pub intro_inbox: Vec<u8>,
    pub timestamp_ms: u64,
    /// Signature by `identity_key` over [`crate::auth::register_payload`].
    #[serde(with = "b64")]
    pub identity_signature: Vec<u8>,
    /// Signature by `recovery_key` over the same payload.
    #[serde(with = "b64")]
    pub recovery_signature: Vec<u8>,
    /// An invite code, which a server that lets people in by invitation
    /// needs (see [`ServerInfo`]); it's used up once the account is made.
    /// Not signed: it's a one-time pass, not part of the account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterResponse {
    #[serde(with = "b64")]
    pub account_id: Vec<u8>,
}

/// Moves an account to a new device key. Signed by the recovery key (proves
/// ownership) and by the new identity key (proves possession).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoverRequest {
    pub username: String,
    #[serde(with = "b64")]
    pub identity_key: Vec<u8>,
    #[serde(with = "b64")]
    pub intro_inbox: Vec<u8>,
    pub timestamp_ms: u64,
    #[serde(with = "b64")]
    pub identity_signature: Vec<u8>,
    #[serde(with = "b64")]
    pub recovery_signature: Vec<u8>,
}

/// Deletes an account without one of its devices. `recovery_signature` is made
/// with the recovery key, over [`crate::auth::delete_account_payload`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteAccountRequest {
    pub username: String,
    pub timestamp_ms: u64,
    #[serde(with = "b64")]
    pub recovery_signature: Vec<u8>,
}

/// Replaces the account's recovery key. The request is signed by the device
/// key; `recovery_signature` by the new recovery key over
/// [`crate::auth::new_recovery_key_payload`] proves it is held. The old
/// recovery key stops working.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewRecoveryKeyRequest {
    #[serde(with = "b64")]
    pub recovery_key: Vec<u8>,
    pub timestamp_ms: u64,
    #[serde(with = "b64")]
    pub recovery_signature: Vec<u8>,
}

/// Response with nothing to say.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Empty {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryEntry {
    #[serde(with = "b64")]
    pub account_id: Vec<u8>,
    pub username: String,
    #[serde(with = "b64")]
    pub identity_key: Vec<u8>,
    #[serde(with = "b64")]
    pub intro_inbox: Vec<u8>,
}

/// One of an account's devices, as the others see it. `certificate` is the
/// account key's signature over [`crate::auth::device_certificate_payload`];
/// it's empty for the account's first device, whose key is the account key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    #[serde(with = "b64")]
    pub device_id: Vec<u8>,
    #[serde(with = "b64")]
    pub device_key: Vec<u8>,
    #[serde(with = "b64")]
    pub certificate: Vec<u8>,
    #[serde(with = "b64")]
    pub intro_inbox: Vec<u8>,
    /// Shown only to the account itself.
    #[serde(default)]
    pub name: String,
    pub added_at_ms: i64,
    /// Only to the account itself; 0 for others.
    #[serde(default)]
    pub last_seen_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceList {
    pub devices: Vec<DeviceInfo>,
}

/// A key package for each of an account's devices, to add them all to a chat.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceKeyPackage {
    pub device: DeviceInfo,
    /// TLS-serialized MLS `KeyPackage` signed by the device key.
    #[serde(with = "b64")]
    pub key_package: Vec<u8>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceKeyPackages {
    pub devices: Vec<DeviceKeyPackage>,
}

/// Registers a new device of the signing account, vouched for by the account
/// key's `certificate`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterDeviceRequest {
    #[serde(with = "b64")]
    pub device_id: Vec<u8>,
    #[serde(with = "b64")]
    pub device_key: Vec<u8>,
    #[serde(with = "b64")]
    pub certificate: Vec<u8>,
    #[serde(with = "b64")]
    pub intro_inbox: Vec<u8>,
    pub name: String,
}

/// What an existing device leaves for a new one: sealed to the one-time key
/// in the new device's QR code, so only it can open it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkBundle {
    #[serde(with = "b64")]
    pub sealed: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyPackageResponse {
    /// TLS-serialized MLS `KeyPackage`.
    #[serde(with = "b64")]
    pub key_package: Vec<u8>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UploadKeyPackagesRequest {
    #[serde(with = "b64::list")]
    pub key_packages: Vec<Vec<u8>>,
    /// Replaces the stored last-resort key package, which is handed out when
    /// the others run out and is never deleted on use.
    #[serde(default, with = "b64::option", skip_serializing_if = "Option::is_none")]
    pub last_resort: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyPackageCount {
    pub count: u32,
    pub has_last_resort: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    /// MLS commit. The server lets one commit per `prev_commit_seq` through.
    Commit,
    Application,
    Proposal,
    Welcome,
}

impl MessageKind {
    pub fn as_i64(self) -> i64 {
        match self {
            MessageKind::Commit => 1,
            MessageKind::Application => 2,
            MessageKind::Proposal => 3,
            MessageKind::Welcome => 4,
        }
    }

    pub fn from_i64(value: i64) -> Option<Self> {
        Some(match value {
            1 => MessageKind::Commit,
            2 => MessageKind::Application,
            3 => MessageKind::Proposal,
            4 => MessageKind::Welcome,
            _ => return None,
        })
    }
}

/// Appends one message to a mailbox.
///
/// Ordering rule: the post is accepted only if `prev_commit_seq` equals the
/// sequence number of the latest commit already in the mailbox (`None` when
/// there is none). A client that missed a commit gets 409 with
/// [`ConflictResponse`], catches up, and tries again. Welcomes are outside it:
/// they're taken whatever they name. Posts are idempotent per
/// `client_msg_id`: a retry returns the original sequence number.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostMessage {
    #[serde(with = "b64")]
    pub client_msg_id: Vec<u8>,
    pub kind: MessageKind,
    pub prev_commit_seq: Option<u64>,
    #[serde(with = "b64")]
    pub payload: Vec<u8>,
    /// Wake tokens of the members to push once the post is accepted (at
    /// most [`MAX_WAKE_TOKENS`]). Only for messages people should be told
    /// about; read receipts, typing and locations carry none.
    #[serde(default, with = "b64::list", skip_serializing_if = "Vec::is_empty")]
    pub wake: Vec<Vec<u8>>,
    /// The post starts a call: the devices woken should ring. It reaches them
    /// at once or not at all, so a phone that was off doesn't ring late.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ring: bool,
}

/// Most wake tokens one post may carry.
pub const MAX_WAKE_TOKENS: usize = 500;

/// Most wake tokens a post to a server that doesn't say may carry (see
/// [`ServerInfo::max_wake_tokens`]).
pub const OLD_MAX_WAKE_TOKENS: u32 = 100;

/// What the server can push to (`GET /v1/push`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushInfo {
    /// Apple's push service is set up.
    pub apns: bool,
    /// The server's VAPID public key (uncompressed P-256 point) for Web Push
    /// and UnifiedPush registrations.
    #[serde(with = "b64")]
    pub vapid_public_key: Vec<u8>,
}

/// Where to push this device. Pushes carry no content: they only make the
/// app fetch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PushTarget {
    /// Apple Push Notification service. `sandbox` for development builds.
    Apns {
        #[serde(with = "b64")]
        token: Vec<u8>,
        sandbox: bool,
    },
    /// An iPhone's PushKit (VoIP) token, which rings it for calls. Kept beside
    /// the device's other target, which gets everything else.
    ApnsVoip {
        #[serde(with = "b64")]
        token: Vec<u8>,
        sandbox: bool,
    },
    /// Web Push (RFC 8030), as used by UnifiedPush on Android: an https
    /// endpoint plus the keys to encrypt to (RFC 8291).
    Webpush {
        endpoint: String,
        /// Uncompressed P-256 public key.
        #[serde(with = "b64")]
        p256dh: Vec<u8>,
        /// 16-byte authentication secret.
        #[serde(with = "b64")]
        auth: Vec<u8>,
    },
}

/// Registers (or replaces) where to push this account's device: one target for
/// rings ([`PushTarget::ApnsVoip`]), and one for everything else.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushRegistration {
    pub target: PushTarget,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushRegistered {
    /// The account's wake token, for sharing inside its groups.
    #[serde(with = "b64")]
    pub wake_token: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostResponse {
    pub seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConflictResponse {
    pub latest_commit_seq: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cursor {
    #[serde(with = "b64")]
    pub mailbox: Vec<u8>,
    /// Return messages with a sequence number greater than this.
    pub after: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FetchRequest {
    pub cursors: Vec<Cursor>,
    /// Long-poll: if nothing is new, wait up to this long for a post.
    #[serde(default)]
    pub wait_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub seq: u64,
    #[serde(with = "b64")]
    pub client_msg_id: Vec<u8>,
    pub kind: MessageKind,
    #[serde(with = "b64")]
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailboxBatch {
    #[serde(with = "b64")]
    pub mailbox: Vec<u8>,
    pub messages: Vec<Envelope>,
    pub latest_commit_seq: Option<u64>,
    /// True when the batch was cut at the page size and more messages wait.
    pub more: bool,
    /// Messages after the cursor were deleted before this device read them:
    /// the server keeps messages only so long (30 days by default). Sent even
    /// with no messages left, with `last_seq` the newest message's sequence
    /// number, so the cursor can move past what's gone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seq: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FetchResponse {
    pub batches: Vec<MailboxBatch>,
}

/// Asks for room for one encrypted file (`POST /v1/blobs`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewBlobRequest {
    /// Exact size of the upload, in bytes.
    pub size: u64,
    /// SHA-256 of the upload; the server refuses anything else.
    #[serde(with = "b64")]
    pub digest: Vec<u8>,
}

/// The file's id (base64url in URLs), and where to upload it within the
/// hour: to `upload` if given, then `POST /v1/blobs/{id}/done`; otherwise
/// `PUT /v1/blobs/{id}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewBlobResponse {
    #[serde(with = "b64")]
    pub id: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload: Option<UploadTarget>,
}

/// Makes a finished upload the account's chat backup, in place of the one
/// before (`PUT /v1/backup`). There's one per account. It stays until it's
/// replaced, taken away, or the account or its recovery key goes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PutBackupRequest {
    #[serde(with = "b64")]
    pub blob_id: Vec<u8>,
    /// What it takes to open the file, sealed for whoever has the recovery key.
    #[serde(with = "b64")]
    pub sealed: Vec<u8>,
    /// The public half of the recovery key that opens it. The server refuses
    /// one that isn't the account's any more: nobody could restore it.
    #[serde(with = "b64")]
    pub recovery_key: Vec<u8>,
    /// Goes ahead even if another device of the account makes the backups.
    #[serde(default)]
    pub take_over: bool,
}

/// Longest `sealed` in a [`PutBackupRequest`].
pub const MAX_BACKUP_HEADER: usize = 4096;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BackupResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<StoredBackup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredBackup {
    #[serde(with = "b64")]
    pub blob_id: Vec<u8>,
    #[serde(with = "b64")]
    pub sealed: Vec<u8>,
    pub size: u64,
    pub at_ms: i64,
    /// The device that asks made it.
    pub ours: bool,
}

/// A signed link to put the file straight into storage (an S3-compatible
/// bucket), and the headers the `PUT` has to carry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadTarget {
    pub url: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: String,
    pub message: String,
}

/// Machine-readable values of [`ErrorBody::error`].
pub mod error_code {
    pub const BAD_REQUEST: &str = "bad_request";
    pub const UNAUTHORIZED: &str = "unauthorized";
    pub const NOT_FOUND: &str = "not_found";
    pub const USERNAME_TAKEN: &str = "username_taken";
    pub const NO_KEY_PACKAGES: &str = "no_key_packages";
    pub const INVALID_KEY_PACKAGE: &str = "invalid_key_package";
    pub const CONFLICT: &str = "conflict";
    pub const TOO_LARGE: &str = "too_large";
    /// The account has uploaded as much as it may for now.
    pub const QUOTA: &str = "quota";
    /// Too many requests from one network; `Retry-After` says when to try again.
    pub const RATE_LIMITED: &str = "rate_limited";
    /// The server lets people in by invitation, and the sign-up had no code.
    pub const INVITE_REQUIRED: &str = "invite_required";
    /// The invite code isn't one, or it's been used or has expired.
    pub const INVITE_INVALID: &str = "invite_invalid";
    /// Calls aren't set up on this server.
    pub const CALLS_OFF: &str = "calls_off";
    /// The call server isn't answering; messages still work.
    pub const CALLS_UNAVAILABLE: &str = "calls_unavailable";
    /// The backup is sealed for a recovery key that isn't the account's.
    pub const BACKUP_KEY: &str = "backup_key";
    /// Another device of the account makes its backups.
    pub const BACKUP_ELSEWHERE: &str = "backup_elsewhere";
    pub const INTERNAL: &str = "internal";
}

/// What a server asks of people signing up, and what it offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerInfo {
    /// Signing up needs an invite code from someone already on the server,
    /// or from whoever runs it.
    pub invite_only: bool,
    /// People can call each other: the server has a media server for it.
    #[serde(default)]
    pub calls: bool,
    /// Most wake tokens it takes with one post.
    #[serde(default = "old_max_wake_tokens")]
    pub max_wake_tokens: u32,
    /// It keeps chat backups (`/v1/backup`).
    #[serde(default)]
    pub backups: bool,
    /// It has terms and a privacy policy, at `/terms` and `/privacy`, which
    /// people accept by signing up.
    #[serde(default)]
    pub terms: bool,
    /// The account that takes reports about people. They go to it as messages
    /// like any other, so the server learns nothing from them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reports_to: Option<String>,
    /// Which versions of the apps there are, so an old one can say so.
    #[serde(default, skip_serializing_if = "Apps::is_empty")]
    pub apps: Apps,
}

/// The versions of each app. They come out at different times, and count
/// differently.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Apps {
    #[serde(default)]
    pub android: AppVersions,
    #[serde(default)]
    pub iphone: AppVersions,
    #[serde(default)]
    pub mac: AppVersions,
}

impl Apps {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Build numbers of one app: Android's version code, Apple's bundle version.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppVersions {
    /// The newest people can get. An older app says there's an update.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<u32>,
    /// The oldest that may still be used. An older app asks for the update
    /// and shows nothing else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest: Option<u32>,
}

/// What an app does about its own version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Update {
    /// Nothing: it's new enough, or the server doesn't say.
    None,
    /// Say there's a newer one.
    Available,
    /// Show only that it has to be updated.
    Required,
}

impl AppVersions {
    /// What an app of this build does.
    pub fn update_for(&self, build: u32) -> Update {
        if self.oldest.is_some_and(|oldest| build < oldest) {
            Update::Required
        } else if self.latest.is_some_and(|latest| build < latest) {
            Update::Available
        } else {
            Update::None
        }
    }
}

fn old_max_wake_tokens() -> u32 {
    OLD_MAX_WAKE_TOKENS
}

impl Default for ServerInfo {
    /// A server from before it said anything.
    fn default() -> Self {
        Self {
            invite_only: false,
            calls: false,
            backups: false,
            max_wake_tokens: OLD_MAX_WAKE_TOKENS,
            terms: false,
            reports_to: None,
            apps: Apps::default(),
        }
    }
}

/// A room for a call. The id and the ticket go to the others inside MLS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewCallResponse {
    #[serde(with = "b64")]
    pub room: Vec<u8>,
    #[serde(with = "b64")]
    pub ticket: Vec<u8>,
    /// The media server's address (`wss://…`).
    pub url: String,
}

/// What a device connects to the media server with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallJoined {
    pub url: String,
    /// Lets it into this room only, within 10 minutes.
    pub token: String,
    /// The random name the media server knows this device by, new each time
    /// it joins. The device announces it to the others inside MLS.
    pub identity: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallStatus {
    pub open: bool,
    /// How many devices are in the room.
    pub devices: u32,
}

/// A new invite code, which works once until `expires_at_ms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InviteResponse {
    /// As people type it: "XXXX-XXXX-XXXX-XXXX".
    pub code: String,
    pub expires_at_ms: u64,
}

/// Header names for signed requests (see [`crate::auth::request_payload`]).
pub mod header {
    pub const ACCOUNT: &str = "x-messenger-account";
    /// Which of the account's devices signed the request (base64url).
    pub const DEVICE: &str = "x-messenger-device";
    pub const TIMESTAMP: &str = "x-messenger-timestamp";
    pub const NONCE: &str = "x-messenger-nonce";
    pub const SIGNATURE: &str = "x-messenger-signature";
    /// A call's ticket (base64url). Not part of a signed request.
    pub const CALL_TICKET: &str = "x-messenger-call-ticket";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_message_json_shape() {
        let post = PostMessage {
            client_msg_id: vec![1; 16],
            kind: MessageKind::Commit,
            prev_commit_seq: None,
            payload: vec![0xff, 0x00],
            wake: Vec::new(),
            ring: false,
        };
        let json = serde_json::to_string(&post).unwrap();
        assert_eq!(
            json,
            r#"{"client_msg_id":"AQEBAQEBAQEBAQEBAQEBAQ","kind":"commit","prev_commit_seq":null,"payload":"_wA"}"#
        );
        let back: PostMessage = serde_json::from_str(&json).unwrap();
        assert_eq!(back.payload, vec![0xff, 0x00]);
        assert!(back.wake.is_empty() && !back.ring);

        let waking = PostMessage { wake: vec![vec![2; 16]], ..post };
        let json = serde_json::to_string(&waking).unwrap();
        assert!(json.ends_with(r#""wake":["AgICAgICAgICAgICAgICAg"]}"#), "{json}");

        let ringing = PostMessage { ring: true, ..waking };
        let json = serde_json::to_string(&ringing).unwrap();
        assert!(json.ends_with(r#","ring":true}"#), "{json}");
    }

    #[test]
    fn push_target_json_shape() {
        let target =
            PushTarget::Webpush { endpoint: "https://push.example/abc".into(), p256dh: vec![4; 65], auth: vec![1; 16] };
        let json = serde_json::to_string(&PushRegistration { target: target.clone() }).unwrap();
        assert!(json.starts_with(r#"{"target":{"kind":"webpush","endpoint":"https://push.example/abc","#), "{json}");
        let back: PushRegistration = serde_json::from_str(&json).unwrap();
        assert_eq!(back.target, target);
        let apns: PushTarget = serde_json::from_str(r#"{"kind":"apns","token":"AQI","sandbox":true}"#).unwrap();
        assert_eq!(apns, PushTarget::Apns { token: vec![1, 2], sandbox: true });
        let voip: PushTarget = serde_json::from_str(r#"{"kind":"apns_voip","token":"AQI","sandbox":false}"#).unwrap();
        assert_eq!(voip, PushTarget::ApnsVoip { token: vec![1, 2], sandbox: false });
    }

    #[test]
    fn an_older_server_leaves_things_out() {
        let info: ServerInfo = serde_json::from_str(r#"{"invite_only":true}"#).unwrap();
        assert_eq!(info, ServerInfo { invite_only: true, max_wake_tokens: 100, ..Default::default() });
        assert!(!serde_json::to_string(&info).unwrap().contains("apps"));
    }

    #[test]
    fn an_app_knows_when_its_too_old() {
        let says = |latest, oldest, build| AppVersions { latest, oldest }.update_for(build);
        assert_eq!(says(None, None, 1), Update::None);
        assert_eq!(says(Some(20), None, 19), Update::Available);
        assert_eq!(says(Some(20), None, 20), Update::None);
        // A build of our own can be ahead of what's out.
        assert_eq!(says(Some(20), Some(10), 21), Update::None);
        assert_eq!(says(Some(20), Some(10), 10), Update::Available);
        assert_eq!(says(Some(20), Some(10), 9), Update::Required);
        assert_eq!(says(None, Some(10), 9), Update::Required);
    }

    #[test]
    fn kind_codes_round_trip() {
        for kind in [MessageKind::Commit, MessageKind::Application, MessageKind::Proposal, MessageKind::Welcome] {
            assert_eq!(MessageKind::from_i64(kind.as_i64()), Some(kind));
        }
        assert_eq!(MessageKind::from_i64(0), None);
    }
}
