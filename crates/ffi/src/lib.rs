//! UniFFI surface of the messenger core. Swift and Kotlin bindings are
//! generated from this crate (see `scripts/bindings.sh`).
//!
//! Every method blocks: call it off the main thread (a background `Task` in
//! Swift, `Dispatchers.IO` in Kotlin). `sync(wait_ms)` long-polls, so run it
//! in its own loop; other calls don't wait for it.

use std::sync::Arc;

mod expenses;

use messenger_core as core;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum MessengerError {
    #[error("{0}")]
    NotRegistered(String),
    #[error("{0}")]
    AlreadyRegistered(String),
    #[error("{0}")]
    UsernameTaken(String),
    #[error("{0}")]
    UserNotFound(String),
    #[error("{0}")]
    NoKeyPackages(String),
    #[error("{0}")]
    InvalidInput(String),
    #[error("{0}")]
    ConversationNotFound(String),
    #[error("{0}")]
    NotAMember(String),
    #[error("{0}")]
    BadRecoveryKey(String),
    #[error("{0}")]
    Network(String),
    #[error("{0}")]
    Server(String),
    #[error("{0}")]
    Storage(String),
    #[error("{0}")]
    Encryption(String),
    #[error("{0}")]
    Internal(String),
}

impl From<core::Error> for MessengerError {
    fn from(e: core::Error) -> Self {
        let message = e.to_string();
        match e {
            core::Error::NotRegistered => Self::NotRegistered(message),
            core::Error::AlreadyRegistered(_) => Self::AlreadyRegistered(message),
            core::Error::UsernameTaken => Self::UsernameTaken(message),
            core::Error::UserNotFound(_) => Self::UserNotFound(message),
            core::Error::NoKeyPackages(_) => Self::NoKeyPackages(message),
            core::Error::InvalidInput(_)
            | core::Error::NotAllowed(_)
            | core::Error::InviteRequired
            | core::Error::InviteInvalid => Self::InvalidInput(message),
            core::Error::ConversationNotFound => Self::ConversationNotFound(message),
            core::Error::NotAMember | core::Error::FellBehind => Self::NotAMember(message),
            core::Error::BadRecoveryKey => Self::BadRecoveryKey(message),
            core::Error::Network(_) => Self::Network(message),
            // The apps show it as it reads; it needs no case of its own.
            core::Error::Server { .. } | core::Error::RateLimited => Self::Server(message),
            core::Error::Storage(_) => Self::Storage(message),
            core::Error::Mls(_) => Self::Encryption(message),
            core::Error::InjectedFault(_) | core::Error::Internal(_) => Self::Internal(message),
        }
    }
}

type Result<T> = std::result::Result<T, MessengerError>;

#[derive(Debug, Clone, uniffi::Record)]
pub struct AccountInfo {
    pub account_id: String,
    pub username: String,
    pub server_url: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Registration {
    pub account: AccountInfo,
    pub recovery_key: String,
}

/// A chat's state right now, to compare with everyone in it: the same code
/// at the same epoch means the server showed them all the same history.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ChatCheck {
    /// How many changes the chat has been through. Codes compare only at the
    /// same one.
    pub epoch: u64,
    /// 10 digits in two groups of five.
    pub code: String,
}

/// What a server asks of people signing up.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ServerInfo {
    /// Signing up needs an invite code: show a field for it.
    pub invite_only: bool,
    /// The server has a media server for calls: without it, show no call
    /// buttons.
    pub calls: bool,
    /// It keeps chat backups: without it, don't offer them.
    pub backups: bool,
    /// People accept the terms and the privacy policy by signing up: show
    /// both, at the server's `/terms` and `/privacy`.
    pub terms: bool,
    /// The account that takes reports about people. Without it, or when it's
    /// this account, show no Report button.
    pub reports_to: Option<String>,
    /// The versions of each app: give yours to `update_for`.
    pub android: AppVersions,
    pub iphone: AppVersions,
    pub mac: AppVersions,
}

/// Build numbers of one app.
#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct AppVersions {
    /// The newest people can get.
    pub latest: Option<u32>,
    /// The oldest that may still be used.
    pub oldest: Option<u32>,
}

impl From<core::AppVersions> for AppVersions {
    fn from(v: core::AppVersions) -> Self {
        Self { latest: v.latest, oldest: v.oldest }
    }
}

/// What an app does about its own version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AppUpdate {
    None,
    /// Say there's a newer one; people can carry on.
    Available,
    /// Show only that it has to be updated. Nothing on the device is touched.
    Required,
}

/// What an app of this build does, by what the server says of its versions.
#[uniffi::export]
pub fn update_for(versions: AppVersions, build: u32) -> AppUpdate {
    match (core::AppVersions { latest: versions.latest, oldest: versions.oldest }).update_for(build) {
        core::Update::None => AppUpdate::None,
        core::Update::Available => AppUpdate::Available,
        core::Update::Required => AppUpdate::Required,
    }
}

/// Why someone is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ReportReason {
    Spam,
    Abuse,
    Sexual,
    Child,
    Violence,
    Other,
}

/// A reason, as people read it in the app and in the report.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReportChoice {
    pub reason: ReportReason,
    pub label: String,
}

impl From<core::ReportReason> for ReportReason {
    fn from(r: core::ReportReason) -> Self {
        use core::ReportReason as R;
        match r {
            R::Spam => Self::Spam,
            R::Abuse => Self::Abuse,
            R::Sexual => Self::Sexual,
            R::Child => Self::Child,
            R::Violence => Self::Violence,
            R::Other => Self::Other,
        }
    }
}

impl From<ReportReason> for core::ReportReason {
    fn from(r: ReportReason) -> Self {
        match r {
            ReportReason::Spam => Self::Spam,
            ReportReason::Abuse => Self::Abuse,
            ReportReason::Sexual => Self::Sexual,
            ReportReason::Child => Self::Child,
            ReportReason::Violence => Self::Violence,
            ReportReason::Other => Self::Other,
        }
    }
}

/// A code someone can sign up with: it works once, until `expires_at_ms`.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Invite {
    /// As people type it: "XXXX-XXXX-XXXX-XXXX".
    pub code: String,
    pub expires_at_ms: u64,
}

/// One of the account's devices, for Settings → Linked devices.
#[derive(Debug, Clone, uniffi::Record)]
pub struct LinkedDevice {
    /// What `remove_device` takes.
    pub device_id: String,
    pub name: String,
    pub added_at_ms: u64,
    pub last_seen_ms: u64,
    pub this_device: bool,
}

/// Claude on one of the person's computers, reading and maybe writing in the
/// chats they picked for it, for Settings → Linked devices.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Connector {
    /// What `set_connector` and `remove_connector` take.
    pub id: String,
    /// What it's called: "Claude on Maya's MacBook".
    pub name: String,
    pub may_send: bool,
    /// Ids of the chats it may see.
    pub chats: Vec<String>,
    pub added_at_ms: i64,
    /// It has been heard from. Before that it's still being connected.
    pub connected: bool,
}

/// What the code on a computer asks for.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ConnectRequest {
    /// The name it gave itself.
    pub name: String,
    pub made_at_ms: i64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncReport {
    pub new_messages: u32,
    pub updated_conversations: Vec<String>,
    pub joined_conversations: Vec<String>,
    pub pending_outbox: u32,
    /// Conversations where someone started or stopped typing.
    pub typing_changed: Vec<String>,
    /// Conversations where someone's shared location changed.
    pub locations_changed: Vec<String>,
    /// Someone's profile changed: call `profiles` again.
    pub profiles_changed: bool,
    /// Our messages whose files haven't gone up yet: call `send_pending`.
    pub unsent_media: u32,
    /// It's time for a chat backup, or to bring one back: call
    /// `send_pending`.
    pub backup_due: bool,
    /// Calls that changed: read each with `call`.
    pub calls_changed: Vec<String>,
}

/// Why there's no chat backup, although it's on or was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BackupTrouble {
    /// The recovery key was replaced on another device: this one needs the
    /// new one.
    NeedsKey,
    /// Another device of ours makes the backups now.
    Elsewhere,
    /// The chats are more than the server takes.
    TooBig,
    /// There was one, but it couldn't be opened.
    NotOpened,
}

/// The chat backup, as far as this device knows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BackupStatus {
    pub on: bool,
    /// It can be turned on without typing the recovery key.
    pub has_key: bool,
    /// When this device last made sure there's one of all that's here.
    pub last_at_ms: Option<i64>,
    /// How big it is on the server, in bytes.
    pub size: u64,
    /// The chats are still to come back from it.
    pub restoring: bool,
    pub trouble: Option<BackupTrouble>,
}

/// Where a call is, for this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallState {
    /// We're calling; it's ringing at the other end.
    Calling,
    /// Someone's calling us: ring, unless `silent`.
    Ringing,
    /// We asked to join a group's call.
    Joining,
    /// We're in the call.
    Active,
    /// Another of our devices is in it, or is calling.
    Elsewhere,
    /// A group's call that we could join.
    Open,
    Ended,
}

impl From<core::CallState> for CallState {
    fn from(state: core::CallState) -> Self {
        match state {
            core::CallState::Calling => Self::Calling,
            core::CallState::Ringing => Self::Ringing,
            core::CallState::Joining => Self::Joining,
            core::CallState::Active => Self::Active,
            core::CallState::Elsewhere => Self::Elsewhere,
            core::CallState::Open => Self::Open,
            core::CallState::Ended => Self::Ended,
        }
    }
}

/// Why a call ended, as we saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallEndReason {
    HungUp,
    Declined,
    /// They were on another call.
    Busy,
    /// Nobody answered our call.
    NoAnswer,
    /// We didn't answer theirs.
    Missed,
    /// Another call in the same chat goes on instead: show nothing.
    Replaced,
    /// It broke off.
    Failed,
}

impl From<core::EndReason> for CallEndReason {
    fn from(reason: core::EndReason) -> Self {
        match reason {
            core::EndReason::HungUp => Self::HungUp,
            core::EndReason::Declined => Self::Declined,
            core::EndReason::Busy => Self::Busy,
            core::EndReason::NoAnswer => Self::NoAnswer,
            core::EndReason::Missed => Self::Missed,
            core::EndReason::Replaced => Self::Replaced,
            core::EndReason::Failed => Self::Failed,
        }
    }
}

/// One device in a call.
#[derive(Clone, uniffi::Record)]
pub struct CallPerson {
    /// Its name on the media server.
    pub identity: String,
    pub username: String,
    /// The 32-byte key its media is encrypted with, for LiveKit's key
    /// provider. Empty for someone we blocked: don't subscribe to them.
    pub key: Vec<u8>,
    pub blocked: bool,
    /// Its microphone is off, by its own word.
    pub muted: bool,
    /// Its camera is on, by its own word. Its picture may still be on the way.
    pub camera: bool,
}

impl From<core::CallPerson> for CallPerson {
    fn from(p: core::CallPerson) -> Self {
        Self {
            identity: p.identity,
            username: p.username,
            key: p.key,
            blocked: p.blocked,
            muted: p.muted,
            camera: p.camera,
        }
    }
}

/// What a call's media session needs. When `room` or `token` changes,
/// connect again with the new ones. When `key_index` changes, install
/// everyone's new keys at that index at once, and start sending with ours a
/// second later. Show nobody the room has that isn't in `others`.
#[derive(Clone, uniffi::Record)]
pub struct CallMedia {
    pub room: String,
    pub url: String,
    /// Lets this device into the room, within 10 minutes.
    pub token: String,
    pub key_index: u32,
    /// Our own name in the room, and the key we send with.
    pub me: CallPerson,
    pub others: Vec<CallPerson>,
}

#[derive(Clone, uniffi::Record)]
pub struct CallView {
    pub id: String,
    pub conversation_id: String,
    pub is_group: bool,
    /// It began with video, or someone's camera has been on since.
    pub video: bool,
    pub state: CallState,
    /// In a muted chat: show it, but don't ring.
    pub silent: bool,
    pub started_by: String,
    /// One of our devices started it.
    pub outgoing: bool,
    pub started_at_ms: i64,
    pub answered_at_ms: Option<i64>,
    pub end_reason: Option<CallEndReason>,
    /// What to connect with, once the media server has let us in. While a
    /// call rings, connect but send nothing until it's `Active`.
    pub media: Option<CallMedia>,
}

impl From<core::CallView> for CallView {
    fn from(c: core::CallView) -> Self {
        Self {
            id: c.id,
            conversation_id: c.conversation_id,
            is_group: c.is_group,
            video: c.video,
            state: c.state.into(),
            silent: c.silent,
            started_by: c.started_by,
            outgoing: c.outgoing,
            started_at_ms: c.started_at_ms,
            answered_at_ms: c.answered_at_ms,
            end_reason: c.end_reason.map(Into::into),
            media: c.media.map(|m| CallMedia {
                room: m.room,
                url: m.url,
                token: m.token,
                key_index: m.key_index,
                me: m.me.into(),
                others: m.others.into_iter().map(Into::into).collect(),
            }),
        }
    }
}

/// How we appear to the others. What's empty we didn't say.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Profile {
    /// A line drawing and an ink, by name. Empty means the app's default.
    pub avatar: String,
    pub ink: String,
    /// What we call ourselves.
    pub name: String,
    pub pronouns: String,
    /// What we do.
    pub title: String,
    /// Where our clock is, by its IANA name ("Asia/Kolkata"), if we show it.
    pub time_zone: String,
    pub status: Option<PersonStatus>,
}

/// What someone's up to.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PersonStatus {
    /// Either of the two may be empty.
    pub emoji: String,
    pub text: String,
    /// When it goes by itself. None: when it's cleared.
    pub until_ms: Option<i64>,
}

/// How someone appears, as they last shared it. What's empty they didn't say.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PersonProfile {
    pub username: String,
    /// What to show for them: the name they go by, or their username; both
    /// where the name could be someone else we know.
    pub shown: String,
    pub avatar: String,
    pub ink: String,
    /// They have a profile photo.
    pub has_photo: bool,
    /// Where that is on this device. If it isn't yet, `profile_photo` fetches it.
    pub photo_path: Option<String>,
    pub name: String,
    pub pronouns: String,
    pub title: String,
    pub time_zone: String,
    pub status: Option<PersonStatus>,
}

/// A position from the device's location service.
#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct LocationFix {
    /// WGS 84 degrees.
    pub latitude: f64,
    pub longitude: f64,
    /// Horizontal accuracy (radius) in metres.
    pub accuracy_m: f32,
    /// When the position was measured, ms since the Unix epoch.
    pub measured_at_ms: i64,
    pub speed_mps: Option<f32>,
    /// Direction of travel, degrees clockwise from true north.
    pub course_deg: Option<f32>,
    pub battery_percent: Option<u8>,
}

/// A conversation we share our location in.
#[derive(Debug, Clone, uniffi::Record)]
pub struct LocationShare {
    pub conversation_id: String,
    pub title: String,
    pub kind: ConversationKind,
    pub started_at_ms: i64,
    /// None: until we stop.
    pub until_ms: Option<i64>,
}

/// The latest position of someone sharing their location with us.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SharedLocation {
    /// The conversation the freshest update came through.
    pub conversation_id: String,
    pub username: String,
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy_m: f32,
    pub measured_at_ms: i64,
    pub received_at_ms: i64,
    /// None: until they stop.
    pub until_ms: Option<i64>,
    pub speed_mps: Option<f32>,
    pub course_deg: Option<f32>,
    pub battery_percent: Option<u8>,
}

/// Read receipts and typing indicators work both ways: with one off, we
/// neither send ours nor show other people's.
#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct PrivacySettings {
    pub read_receipts: bool,
    pub typing_indicators: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ConversationKind {
    Direct,
    Group,
}

/// What a group notifies for, unless it's muted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationLevel {
    All,
    /// "Mentions and replies": only what's for us.
    ForUs,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ConversationSummary {
    pub id: String,
    pub kind: ConversationKind,
    pub title: String,
    pub last_message: Option<String>,
    pub last_sender: Option<String>,
    /// The last message is a reply in a thread.
    pub last_in_thread: bool,
    pub last_activity_ms: i64,
    /// What was being written in it when it was left (`set_draft`): shown as
    /// "Draft: …" in place of the last message.
    pub draft: Option<String>,
    /// How many of our messages wait for their time in it, and whether
    /// something is in the way of any (`later_messages`).
    pub later: u32,
    pub later_stuck: bool,
    pub unread: u32,
    /// Groups: how many of the unread messages are for us (they mention us,
    /// use one of our keywords, or answer us). More than none shows an @.
    pub unread_for_us: u32,
    /// Groups: what they notify for, unless muted.
    pub level: NotificationLevel,
    /// How many it adds to the number on the app's icon.
    pub badge: u32,
    pub member_count: u32,
    /// False once we've left or been removed, or the other person in a 1:1
    /// chat has left.
    pub active: bool,
    /// We asked to leave and are waiting for the others to process it.
    pub leaving: bool,
    /// Pinned to the top; pinned chats come first in `conversations()`.
    pub pinned: bool,
    /// What we picked for its card while it's pinned: the name of one of the
    /// app's drawings, or an emoji. Nil: the app picks.
    pub icon: Option<String>,
    /// The colour we picked for that card: the name of one of the app's
    /// colours. Nil: the app picks.
    pub card_colour: Option<String>,
    /// In Archived rather than the main list.
    pub archived: bool,
    /// Muted until this time (ms; `i64::MAX` for always), or not muted.
    pub muted_until_ms: Option<i64>,
    /// Opening it needs the device's own unlock.
    pub locked: bool,
    /// Marked unread by hand; shows unread until opened.
    pub marked_unread: bool,
    /// A 1:1 chat with someone we blocked.
    pub blocked: bool,
    /// False where only admins may send messages, for everyone else: say so
    /// in place of the text box. They can still answer in threads.
    pub may_post: bool,
    /// What's written disappears this many seconds after it arrived; 0: it
    /// stays.
    pub disappear_after_s: u32,
    /// In vanish mode: messages go once seen and the chat is closed.
    pub vanish_mode: bool,
    /// Groups: the colour picked for it ("rose", "blue", "green",
    /// "marigold", "lilac", "graphite"); empty for none.
    pub colour: String,
    /// Groups: what it shows for a face, to everyone in it. Nil: its
    /// initials.
    pub picture: Option<GroupPicture>,
    /// 1:1 chats: when the other person's safety number changed, until
    /// it's been compared again.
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

/// What a group shows for a face.
#[derive(Debug, Clone, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum GroupPicture {
    /// One of the app's avatars, by name.
    Avatar { name: String },
    /// One of the app's small drawings, by name, or an emoji.
    Icon { name: String },
    /// A photo, by an id that changes with it: `group_photo` fetches it.
    Photo { id: String },
}

impl From<core::GroupPicture> for GroupPicture {
    fn from(p: core::GroupPicture) -> Self {
        match p {
            core::GroupPicture::Avatar(name) => Self::Avatar { name },
            core::GroupPicture::Icon(name) => Self::Icon { name },
            core::GroupPicture::Photo(id) => Self::Photo { id },
        }
    }
}

/// What to make a group's picture.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum NewGroupPicture {
    /// The one it has.
    Same,
    /// None: its initials show.
    Initials,
    /// One of the app's avatars, by name.
    Avatar { name: String },
    /// One of the app's small drawings, by name, or an emoji.
    Icon { name: String },
    /// The JPEG at this path (at most 1 MB, already cropped square).
    Photo { path: String },
}

impl From<NewGroupPicture> for core::NewGroupPicture {
    fn from(p: NewGroupPicture) -> Self {
        match p {
            NewGroupPicture::Same => Self::Same,
            NewGroupPicture::Initials => Self::Initials,
            NewGroupPicture::Avatar { name } => Self::Avatar(name),
            NewGroupPicture::Icon { name } => Self::Icon(name),
            NewGroupPicture::Photo { path } => Self::Photo(path),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MessageStatus {
    Sending,
    Sent,
    /// Read by everyone else in the conversation.
    Read,
    Failed,
    Received,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ReplyPreview {
    pub id: String,
    pub sender: String,
    pub text: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ReactionSummary {
    pub emoji: String,
    pub count: u32,
    pub mine: bool,
    pub usernames: Vec<String>,
}

/// What a file is, for showing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AttachmentKind {
    Photo,
    Video,
    Voice,
    File,
}

impl From<AttachmentKind> for core::AttachmentKind {
    fn from(kind: AttachmentKind) -> Self {
        match kind {
            AttachmentKind::Photo => Self::Photo,
            AttachmentKind::Video => Self::Video,
            AttachmentKind::Voice => Self::Voice,
            AttachmentKind::File => Self::File,
        }
    }
}

impl From<core::AttachmentKind> for AttachmentKind {
    fn from(kind: core::AttachmentKind) -> Self {
        match kind {
            core::AttachmentKind::Photo => Self::Photo,
            core::AttachmentKind::Video => Self::Video,
            core::AttachmentKind::Voice => Self::Voice,
            core::AttachmentKind::File => Self::File,
        }
    }
}

/// Where a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AttachmentState {
    /// Ours, on its way up; it's on this device already.
    Uploading,
    /// On this device: ours, or theirs once fetched.
    Ready,
    /// Theirs, not fetched yet: `download_attachment`.
    Remote,
    /// Theirs, and it can't be fetched: see `error`.
    Failed,
}

/// A photo, video, voice note or file in a message.
#[derive(Debug, Clone, uniffi::Record)]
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

impl From<core::AttachmentView> for AttachmentView {
    fn from(a: core::AttachmentView) -> Self {
        Self {
            position: a.position,
            kind: a.kind.into(),
            content_type: a.content_type,
            file_name: a.file_name,
            size: a.size,
            width: a.width,
            height: a.height,
            duration_ms: a.duration_ms,
            thumbnail: a.thumbnail,
            waveform: a.waveform,
            state: match a.state {
                core::AttachmentState::Uploading => AttachmentState::Uploading,
                core::AttachmentState::Ready => AttachmentState::Ready,
                core::AttachmentState::Remote => AttachmentState::Remote,
                core::AttachmentState::Failed => AttachmentState::Failed,
            },
            path: a.path,
            error: a.error,
        }
    }
}

/// A file to send, as the app prepared it: a photo made smaller, without
/// its location; a video, a voice note or a document.
#[derive(Debug, Clone, uniffi::Record)]
pub struct NewAttachment {
    /// A file the app wrote for this message. The core moves it into its
    /// own folder, so it's gone from here afterwards.
    pub path: String,
    pub kind: AttachmentKind,
    pub content_type: String,
    pub file_name: String,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u32,
    /// Photos and videos: a small JPEG, at most 8 KiB.
    pub thumbnail: Option<Vec<u8>>,
    /// Voice notes: loudness over time, 0 to 255, at most 256 steps.
    pub waveform: Vec<u8>,
}

/// The replies under a message that starts a thread.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ThreadSummary {
    pub reply_count: u32,
    /// Replies not yet read in the thread.
    pub unread_count: u32,
    pub last_reply_at_ms: i64,
    /// The latest people to reply, newest first, at most three.
    pub participants: Vec<String>,
}

/// What a part of a message's text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BlockKind {
    Text,
    /// Someone's words: drawn with a bar beside them.
    Quote,
    /// An item of a list, behind its `marker`.
    Item,
    /// Lines of code, in letters of one width.
    Code,
}

/// A part of a message's text. The parts are drawn one below the other.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TextBlock {
    pub kind: BlockKind,
    /// What stands before an item: "•" or "2.". Otherwise empty.
    pub marker: String,
    /// How far in an item is: 0 to 3.
    pub indent: u8,
    /// An empty line came before it.
    pub gap: bool,
    /// What it says: these in a row.
    pub runs: Vec<TextRun>,
}

/// A piece of a message's text.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TextRun {
    pub text: String,
    /// "@maya": the username it mentions; "everyone" for `@everyone`.
    pub mention: Option<String>,
    /// It's what makes the message for us: our name, `@everyone`, or one of
    /// our keywords. Stands out more, and not by colour alone.
    pub for_us: bool,
    /// A web address: where it goes, always http or https. Underlined, and
    /// opens when tapped.
    pub link: Option<String>,
    /// How it looks.
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct MessageView {
    pub id: String,
    pub sender: String,
    pub outgoing: bool,
    pub system: bool,
    /// As it was typed: for copying and editing.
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
    /// When it disappears here. Take it off the screen then, with
    /// `let_messages_go`. Nil: it stays, or it's ours and not sent yet.
    pub disappears_at_ms: Option<i64>,
    /// It's pinned to the top of its chat (see `pinned_messages`).
    pub pinned: bool,
    pub reactions: Vec<ReactionSummary>,
    /// Our own messages: who has read them.
    pub read_by: Vec<String>,
    /// Messages with replies in a thread under them.
    pub thread: Option<ThreadSummary>,
    /// Photos, videos, voice notes and files. The text is their caption.
    pub attachments: Vec<AttachmentView>,
    /// Sent in vanish mode: it goes once seen and the chat is closed.
    pub vanish: bool,
    /// A copy of a message from another chat: shown as "Forwarded".
    pub forwarded: bool,
    /// Sent without a sound: nobody was notified.
    pub silent: bool,
    /// What its sender wrote it with, such as "Claude": shown as "with
    /// Claude" next to the time.
    pub via: Option<String>,
    /// A poll: draw this instead of the text.
    pub poll: Option<PollView>,
    /// An expense, a change to one, or a payment: draw this instead of the text.
    pub money: Option<expenses::MoneyView>,
    /// A reply in a thread: the thread's first message.
    pub thread_root: Option<String>,
    /// Such a reply that shows in the chat too.
    pub also_in_chat: bool,
    /// What a link in the text leads to: a card, or a chip when nobody read
    /// the page. Only with link previews on.
    pub preview: Option<LinkPreview>,
    /// The person saved it, and when to remind them of it. Nobody else knows.
    pub saved: bool,
    pub remind_at_ms: Option<i64>,
    /// A note about a call: which, for `call_info`.
    pub call: Option<String>,
}

/// Someone one of our messages went to.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MessagePerson {
    pub username: String,
    /// When it reached a device of theirs. Nil if they haven't said so: their
    /// app may be too old to, or their read receipts off.
    pub delivered_at_ms: Option<i64>,
    pub read_at_ms: Option<i64>,
}

/// What there is to know about a message.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MessageInfo {
    pub sent_at_ms: i64,
    /// When someone else's came in.
    pub received_at_ms: Option<i64>,
    pub edited_at_ms: Option<i64>,
    /// Our own: who it went to. First who read it, then who has it, the
    /// latest on top, then the rest.
    pub people: Vec<MessagePerson>,
    /// Our read receipts are on. Otherwise nobody's are noted here.
    pub receipts_on: bool,
}

/// Someone who joined a group's call.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CallGuest {
    pub username: String,
    pub joined_at_ms: i64,
}

/// What a call was, or is so far.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CallInfo {
    pub is_group: bool,
    pub video: bool,
    pub started_by: String,
    /// One of our devices started it.
    pub outgoing: bool,
    pub started_at_ms: i64,
    /// When it was answered; in a group, when we joined it.
    pub answered_at_ms: Option<i64>,
    /// Nil while it goes on.
    pub ended_at_ms: Option<i64>,
    pub end_reason: Option<CallEndReason>,
    /// In a group: who joined, in that order.
    pub people: Vec<CallGuest>,
}

/// Where a link goes, for its look and its icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LinkSite {
    /// Any site without a look of its own.
    Web,
    YouTube,
    YouTubeMusic,
    X,
    WhatsApp,
    Instagram,
    Facebook,
    TikTok,
    Spotify,
    GitHub,
    Reddit,
    LinkedIn,
    Telegram,
    GoogleMaps,
    AppleMaps,
    Discord,
    Threads,
    Snapchat,
    Pinterest,
    Twitch,
    Netflix,
    PrimeVideo,
    Hotstar,
    Imdb,
    Amazon,
    Flipkart,
    Zomato,
    Swiggy,
    Wikipedia,
    GoogleDrive,
    GoogleDocs,
    GoogleSheets,
    GoogleSlides,
    GoogleForms,
    GoogleMeet,
    Zoom,
    Teams,
    GooglePlay,
    AppStore,
    AppleMusic,
    SoundCloud,
    Medium,
    Quora,
    StackOverflow,
}

/// What's shown with a link in a message.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkPreview {
    /// What opens when it's tapped: a link in the message's text.
    pub url: String,
    pub site: LinkSite,
    /// "YouTube", or the site's address: "en.wikipedia.org".
    pub site_name: String,
    /// What the page is called, or what the address tells ("Video", "Chat
    /// with +91 98765 43210"). Empty when that's nothing.
    pub title: String,
    /// A line or two about it. Maybe empty.
    pub description: String,
    /// The size of its picture (see `preview_picture`); 0 without one.
    pub width: u32,
    pub height: u32,
    /// Whether the sender's device read the page: a card. If not, a chip.
    pub from_page: bool,
}

/// What to show before a link opens.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkCheck {
    pub url: String,
    /// The address in three parts, so its site can stand out: "https://",
    /// "www.youtube.com" and "/watch?v=…".
    pub scheme: String,
    pub host: String,
    pub page: String,
    pub site: LinkSite,
    /// "YouTube", or the site's address: "example.com".
    pub site_name: String,
    /// What's odd about it, in whole sentences to show. Without any it can
    /// still be unsafe: never call one safe.
    pub warnings: Vec<String>,
    /// Whether not opening it is the better choice.
    pub risky: bool,
    /// Whether to ask before opening it.
    pub ask: bool,
}

/// What reading a link found, for whoever is writing it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct LinkDraft {
    /// As it'll be shown, but for its picture.
    pub preview: LinkPreview,
    /// The site's own picture: any size, any format. The app makes a JPEG
    /// of at most `max_preview_picture()` bytes out of it.
    pub picture: Option<Vec<u8>>,
}

/// A preview to send along with a message.
#[derive(Debug, Clone, uniffi::Record)]
pub struct NewPreview {
    pub url: String,
    pub title: String,
    pub description: String,
    /// A JPEG of at most `max_preview_picture()` bytes; a larger one is
    /// left out.
    pub picture: Option<Vec<u8>>,
}

/// A poll and how it stands.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PollView {
    pub question: String,
    /// How to draw the question, as a message's `blocks`.
    pub question_blocks: Vec<TextBlock>,
    pub options: Vec<PollOption>,
    /// Everyone can choose more than one.
    pub multiple: bool,
    /// Whoever made it closed it: nobody can vote any more.
    pub closed: bool,
    /// How many people voted.
    pub voters: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct PollOption {
    pub text: String,
    /// Who chose it, by username.
    pub voters: Vec<String>,
    /// We did.
    pub mine: bool,
}

impl From<core::PollView> for PollView {
    fn from(p: core::PollView) -> Self {
        let option = |o: core::PollOption| PollOption { text: o.text, voters: o.voters, mine: o.mine };
        Self {
            question: p.question,
            question_blocks: p.question_blocks.into_iter().map(Into::into).collect(),
            options: p.options.into_iter().map(option).collect(),
            multiple: p.multiple,
            closed: p.closed,
            voters: p.voters,
        }
    }
}

/// A piece of the text in a search result.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SearchRun {
    pub text: String,
    /// It's what was looked for: stands out.
    pub found: bool,
}

/// What a search can be only for: the chips under the search field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SearchKind {
    /// And videos.
    Photos,
    Links,
    Files,
    Polls,
}

/// What a message that was found is, for the sign before its words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HitKind {
    Message,
    /// It has a file: a file's sign.
    File,
    Poll,
}

/// A message that was found.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SearchHit {
    pub conversation_id: String,
    pub message_id: String,
    /// It shows only in a thread: open that one, by its first message, which
    /// this is. Otherwise open the chat at the message.
    pub thread_root: Option<String>,
    /// Their username.
    pub sender: String,
    pub outgoing: bool,
    pub sent_at_ms: i64,
    /// What it says around the words looked for, or the name of its file.
    /// One line, to draw in a row.
    pub text: Vec<SearchRun>,
    pub kind: HitKind,
    /// Its first photo or video, for a small picture beside the words.
    pub picture: Option<AttachmentView>,
}

/// What a search found, the latest first.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    /// There's more: search again with this for `after`.
    pub next: Option<String>,
    /// Why nothing was found, when it's the way it was asked: "Nobody called
    /// “zed” wrote here." Show it in place of the results.
    pub note: Option<String>,
}

impl From<core::SearchPage> for SearchPage {
    fn from(p: core::SearchPage) -> Self {
        let run = |r: core::SearchRun| SearchRun { text: r.text, found: r.found };
        // The apps draw a poll's sign themselves, as they do a file's.
        let words = |mut text: Vec<core::SearchRun>, kind: core::HitKind| {
            if let (core::HitKind::Poll, Some(first)) = (kind, text.first_mut()) {
                first.text = first.text.trim_start_matches(core::POLL_SIGN).to_string();
            }
            text.into_iter().filter(|r| !r.text.is_empty()).map(run).collect()
        };
        let hit = |h: core::SearchHit| SearchHit {
            conversation_id: h.conversation_id,
            message_id: h.message_id,
            thread_root: h.thread_root,
            sender: h.sender,
            outgoing: h.outgoing,
            sent_at_ms: h.sent_at_ms,
            text: words(h.text, h.kind),
            kind: match h.kind {
                core::HitKind::Message => HitKind::Message,
                core::HitKind::File => HitKind::File,
                core::HitKind::Poll => HitKind::Poll,
            },
            picture: h.picture.map(Into::into),
        };
        Self { hits: p.hits.into_iter().map(hit).collect(), next: p.next, note: p.note }
    }
}

/// Part of a chat, oldest first.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MessagesAround {
    pub messages: Vec<MessageView>,
    /// The chat goes on before these, and after them.
    pub more_before: bool,
    pub more_after: bool,
}

/// What to look through a chat for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SharedKind {
    /// Photos and videos.
    Media,
    Files,
    Links,
}

/// Some of what was shared in a chat, the latest first.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SharedPage {
    pub messages: Vec<MessageView>,
    pub more: bool,
}

/// What a poll can be.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PollLimits {
    pub min_options: u32,
    pub max_options: u32,
    /// The longest question and answer, in characters.
    pub max_question: u32,
    pub max_option: u32,
}

#[uniffi::export]
pub fn poll_limits() -> PollLimits {
    PollLimits {
        min_options: core::MIN_POLL_OPTIONS as u32,
        max_options: core::MAX_POLL_OPTIONS as u32,
        max_question: core::MAX_POLL_QUESTION as u32,
        max_option: core::MAX_POLL_OPTION as u32,
    }
}

/// How long messages can stay in a chat before they disappear, to pick from,
/// in seconds. 0 keeps them.
#[uniffi::export]
pub fn message_timers() -> Vec<u32> {
    core::MESSAGE_TIMERS.to_vec()
}

/// A timer in words: "1 week".
#[uniffi::export]
pub fn timer_words(after_s: u32) -> String {
    core::timer_words(after_s)
}

/// A message pinned to the top of its chat.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PinnedMessage {
    pub message_id: String,
    /// Who wrote it, by username.
    pub sender: String,
    pub sent_at_ms: i64,
    /// What it says, in short: without marks, and "Photo" for only a photo.
    pub text: String,
    /// When it disappears, if it does. Take it off the screen then.
    pub disappears_at_ms: Option<i64>,
    /// Someone we blocked wrote it: show "Someone you blocked". Nothing else
    /// is said about it here.
    pub blocked: bool,
    /// The message itself. Nil for one from before we came, and once the chat
    /// was cleared on this device: `text` is how it begins, and there's
    /// nothing to go to.
    pub message: Option<MessageView>,
}

impl From<core::PinnedMessage> for PinnedMessage {
    fn from(p: core::PinnedMessage) -> Self {
        Self {
            message_id: p.message_id,
            sender: p.sender,
            sent_at_ms: p.sent_at_ms,
            text: p.text,
            disappears_at_ms: p.disappears_at_ms,
            blocked: p.blocked,
            message: p.message.map(Into::into),
        }
    }
}

/// Most messages pinned in a chat.
#[uniffi::export]
pub fn max_pinned_messages() -> u32 {
    core::MAX_PINNED_MESSAGES as u32
}

/// The longest a group's description can be, in characters.
#[uniffi::export]
pub fn max_description() -> u32 {
    core::MAX_DESCRIPTION as u32
}

/// How a message is sent, besides what it says.
#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct SendOptions {
    /// The message it answers.
    #[uniffi(default = None)]
    pub reply_to: Option<String>,
    /// In the thread under that message (or the one it's in) rather than in
    /// the chat.
    #[uniffi(default = false)]
    pub in_thread: bool,
    /// From there it shows in the chat too.
    #[uniffi(default = false)]
    pub also_in_chat: bool,
    /// Nobody's device is woken for it, and none makes a sound. It's unread
    /// like any other.
    #[uniffi(default = false)]
    pub silent: bool,
    /// Not now but at this time, at most a year ahead: until then it's one of
    /// `later_messages`. Not for files.
    #[uniffi(default = None)]
    pub at_ms: Option<i64>,
}

impl SendOptions {
    fn as_core(&self) -> core::SendOptions<'_> {
        core::SendOptions {
            reply_to: self.reply_to.as_deref(),
            in_thread: self.in_thread,
            also_in_chat: self.also_in_chat,
            silent: self.silent,
            at_ms: self.at_ms,
        }
    }
}

/// Something typed and not sent yet.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Draft {
    pub text: String,
    /// The message it answers, to show above it.
    pub reply_to: Option<ReplyPreview>,
}

/// A message that waits for its time, on all our devices.
#[derive(Debug, Clone, uniffi::Record)]
pub struct LaterMessage {
    /// The id it'll have once it's sent.
    pub id: String,
    pub conversation_id: String,
    pub send_at_ms: i64,
    /// As it was typed, and how to draw it (see `MessageView`).
    pub text: String,
    pub blocks: Vec<TextBlock>,
    /// Set for a poll, to show instead of its text.
    pub poll: Option<PollView>,
    pub reply_to: Option<ReplyPreview>,
    /// It goes in the thread under this message.
    pub thread_root: Option<String>,
    pub also_in_chat: bool,
    pub silent: bool,
    /// Why it doesn't go by itself, when something's in the way.
    pub problem: Option<LaterProblem>,
    /// Whether it goes if the person says so now (`send_later_now`).
    pub can_send: bool,
}

/// What keeps a message from going out at its time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LaterProblem {
    /// None of our devices was on at its time, or for an hour after it.
    Late,
    /// The other person's safety number has changed since it was written.
    NewSafetyNumber,
    /// We blocked the other person.
    Blocked,
    /// Only admins may send messages in the chat now.
    OnlyAdmins,
    /// This device was away too long to follow the chat any more.
    FellBehind,
    /// The chat has ended, or we're not in it any more.
    Ended,
}

impl From<core::LaterMessage> for LaterMessage {
    fn from(m: core::LaterMessage) -> Self {
        Self {
            id: m.id,
            conversation_id: m.conversation_id,
            send_at_ms: m.send_at_ms,
            text: m.text,
            blocks: m.blocks.into_iter().map(Into::into).collect(),
            poll: m.poll.map(Into::into),
            reply_to: m.reply_to.map(Into::into),
            thread_root: m.thread_root,
            also_in_chat: m.also_in_chat,
            silent: m.silent,
            problem: m.problem.map(|p| match p {
                core::LaterProblem::Late => LaterProblem::Late,
                core::LaterProblem::NewSafetyNumber => LaterProblem::NewSafetyNumber,
                core::LaterProblem::Blocked => LaterProblem::Blocked,
                core::LaterProblem::OnlyAdmins => LaterProblem::OnlyAdmins,
                core::LaterProblem::FellBehind => LaterProblem::FellBehind,
                core::LaterProblem::Ended => LaterProblem::Ended,
            }),
            can_send: m.can_send,
        }
    }
}

/// A message the person saved for themselves, on all their devices.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SavedMessage {
    pub conversation_id: String,
    /// Also says when to remind them of it, if at all.
    pub message: MessageView,
    pub saved_at_ms: i64,
}

/// What an app is to do about its reminders (`reminders_to_show`).
#[derive(Debug, Clone, uniffi::Record)]
pub struct ReminderChanges {
    /// To show at their time, in place of the one with the same id if there
    /// is one.
    pub show: Vec<Reminder>,
    /// To take back, shown or not: their ids.
    pub withdraw: Vec<String>,
    /// For a device that wakes up by itself: when to sync and ask again. Nil:
    /// not until something changes.
    pub next_at_ms: Option<i64>,
}

/// A notification to show at a time.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Reminder {
    /// Starts with "reminder-", and stays the same for as long as it's about
    /// this message at this time.
    pub id: String,
    pub kind: ReminderKind,
    /// When to show it: at once if that has passed.
    pub at_ms: i64,
    pub conversation_id: String,
    pub message_id: String,
    /// Its chat is locked: only say that there's something. What follows is
    /// empty then.
    pub locked: bool,
    /// The message is in the thread under this one: open it there.
    pub thread_root: Option<String>,
    /// The other person in a 1:1 chat, by the name they go by, or the group's
    /// name.
    pub title: String,
    pub is_group: bool,
    /// Who wrote the message, by the name they go by ("You" for us), unless
    /// it's one of ours that waits.
    pub sender_name: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ReminderKind {
    /// Of a message the person saved.
    Saved,
    /// A message of theirs goes out once the app is opened: this device can't
    /// wake up to send it, and none of their others has.
    ReadyToSend,
    /// A message of theirs didn't go out, and waits for them to see to it
    /// (`later_messages` says why).
    NotSent,
}

impl From<core::Reminder> for Reminder {
    fn from(r: core::Reminder) -> Self {
        Self {
            id: r.id,
            kind: match r.kind {
                core::ReminderKind::Saved => ReminderKind::Saved,
                core::ReminderKind::ReadyToSend => ReminderKind::ReadyToSend,
                core::ReminderKind::NotSent => ReminderKind::NotSent,
            },
            at_ms: r.at_ms,
            conversation_id: r.conversation_id,
            message_id: r.message_id,
            locked: r.locked,
            thread_root: r.thread_root,
            title: r.title,
            is_group: r.is_group,
            sender_name: r.sender_name,
            text: r.text,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct MemberView {
    pub username: String,
    pub account_id: String,
    pub is_me: bool,
    /// They lead the group (`chat_rules`).
    pub is_admin: bool,
    /// Their devices here have other keys than in our 1:1 chat with them: one
    /// of the two is from before they used their recovery key. Adding them
    /// again brings in the devices they have now, and takes any others out.
    pub other_keys: bool,
}

/// A group's rules, and what they mean for us (docs/TEAMS.md).
#[derive(Debug, Clone, uniffi::Record)]
pub struct RulesView {
    /// Who leads the group, by username. With nobody, everyone in it may do
    /// everything.
    pub admins: Vec<String>,
    /// We may change its rules and take people out.
    pub may_lead: bool,
    pub only_admins_add: bool,
    pub may_add: bool,
    /// Its name, colour, picture, pins and description.
    pub only_admins_edit: bool,
    pub may_edit: bool,
    /// Only admins write in the group itself: it's an announcement channel.
    /// The others react, vote, and answer in threads.
    pub only_admins_post: bool,
    pub may_post: bool,
    /// Only admins write in it and we blocked every one of them, so nothing
    /// new shows here: say why.
    pub hears_nobody: bool,
    /// Offer `@everyone` only to someone who may: from the others it's plain
    /// text.
    pub only_admins_mention_everyone: bool,
    pub may_mention_everyone: bool,
    /// Anyone can join a call that's going on.
    pub only_admins_start_calls: bool,
    pub may_start_calls: bool,
    /// We may delete what others wrote, for everyone.
    pub may_delete: bool,
    /// A message wakes only the people it's for.
    pub quiet: bool,
    /// A call shows in the group, and rings nobody.
    pub quiet_calls: bool,
    /// What's written disappears this many seconds after it arrived; 0: it
    /// stays. A 1:1 chat can have this too.
    pub disappear_after_s: u32,
    /// What the group is about, or empty.
    pub description: String,
    /// The same, cut into the parts it's drawn in, as a message's `blocks`
    /// are. Empty when it's only text.
    pub description_blocks: Vec<TextBlock>,
    /// A group without rules: these have to update before it can have any.
    pub must_update: Vec<MustUpdate>,
    /// And these have to be taken out first, and can then be added again: it
    /// isn't clear who they are, as when someone lost their phone and is in
    /// it twice, once with their old keys.
    pub must_rejoin: Vec<String>,
    /// We're its only admin, and it's big enough to need another: if we lose
    /// our phone, nobody can change it any more.
    pub needs_another_admin: bool,
}

/// Someone whose app has to be updated before a group can have rules.
#[derive(Debug, Clone, uniffi::Record)]
pub struct MustUpdate {
    pub username: String,
    /// It's another device of ours.
    pub is_me: bool,
    /// It's not one of their devices but the Claude they connected.
    pub connector: bool,
}

/// Something a group can leave to its admins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Permission {
    /// Adding people.
    Add,
    /// Changing its name, colour, picture, pins and description.
    Edit,
    /// Writing in the group itself. Left to admins, it's an announcement
    /// channel, and calls are theirs to start as well.
    Post,
    /// Mentioning `@everyone`.
    MentionEveryone,
    /// Starting calls. Anyone can join one that's going on.
    StartCalls,
}

impl From<core::RulesView> for RulesView {
    fn from(r: core::RulesView) -> Self {
        let must_update =
            |m: core::MustUpdate| MustUpdate { username: m.username, is_me: m.is_me, connector: m.connector };
        Self {
            admins: r.admins,
            may_lead: r.may_lead,
            only_admins_add: r.only_admins_add,
            may_add: r.may_add,
            only_admins_edit: r.only_admins_edit,
            may_edit: r.may_edit,
            only_admins_post: r.only_admins_post,
            may_post: r.may_post,
            hears_nobody: r.hears_nobody,
            only_admins_mention_everyone: r.only_admins_mention_everyone,
            may_mention_everyone: r.may_mention_everyone,
            only_admins_start_calls: r.only_admins_start_calls,
            may_start_calls: r.may_start_calls,
            may_delete: r.may_delete,
            quiet: r.quiet,
            quiet_calls: r.quiet_calls,
            disappear_after_s: r.disappear_after_s,
            description: r.description,
            description_blocks: r.description_blocks.into_iter().map(Into::into).collect(),
            must_update: r.must_update.into_iter().map(must_update).collect(),
            must_rejoin: r.must_rejoin,
            needs_another_admin: r.needs_another_admin,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SafetyNumber {
    pub digits: String,
    pub qr_payload: String,
}

/// Where to push this device. Pushes carry no content; they only make the
/// app fetch.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PushTarget {
    /// An APNs device token; `sandbox` for development builds.
    Apns { token: Vec<u8>, sandbox: bool },
    /// An iPhone's PushKit (VoIP) token, which rings it for calls. Register
    /// it beside the APNs one.
    ApnsVoip { token: Vec<u8>, sandbox: bool },
    /// A Web Push subscription, as UnifiedPush hands it out: the endpoint,
    /// the uncompressed P-256 public key and the 16-byte auth secret.
    Webpush { endpoint: String, p256dh: Vec<u8>, auth: Vec<u8> },
}

impl From<PushTarget> for core::PushTarget {
    fn from(t: PushTarget) -> Self {
        match t {
            PushTarget::Apns { token, sandbox } => Self::Apns { token, sandbox },
            PushTarget::ApnsVoip { token, sandbox } => Self::ApnsVoip { token, sandbox },
            PushTarget::Webpush { endpoint, p256dh, auth } => Self::Webpush { endpoint, p256dh, auth },
        }
    }
}

impl From<core::PushTarget> for PushTarget {
    fn from(t: core::PushTarget) -> Self {
        match t {
            core::PushTarget::Apns { token, sandbox } => Self::Apns { token, sandbox },
            core::PushTarget::ApnsVoip { token, sandbox } => Self::ApnsVoip { token, sandbox },
            core::PushTarget::Webpush { endpoint, p256dh, auth } => Self::Webpush { endpoint, p256dh, auth },
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct PushInfo {
    /// The server can push to iPhones.
    pub apns: bool,
    /// The server's VAPID public key, for UnifiedPush registrations.
    pub vapid_public_key: Vec<u8>,
}

/// An incoming message to show a notification for.
#[derive(Debug, Clone, uniffi::Record)]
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
    /// A reply in a thread: the thread's first message, to open it at.
    pub thread_root: Option<String>,
}

impl From<core::AccountInfo> for AccountInfo {
    fn from(a: core::AccountInfo) -> Self {
        Self { account_id: a.account_id, username: a.username, server_url: a.server_url }
    }
}

impl From<core::Status> for PersonStatus {
    fn from(s: core::Status) -> Self {
        Self { emoji: s.emoji, text: s.text, until_ms: s.until_ms }
    }
}

impl From<core::PersonProfile> for PersonProfile {
    fn from(p: core::PersonProfile) -> Self {
        let core::Profile { avatar, ink, name, pronouns, title, time_zone, status } = p.profile;
        Self {
            username: p.username,
            shown: p.shown,
            avatar,
            ink,
            has_photo: p.has_photo,
            photo_path: p.photo_path,
            name,
            pronouns,
            title,
            time_zone,
            status: status.map(Into::into),
        }
    }
}

impl From<core::NotificationLevel> for NotificationLevel {
    fn from(level: core::NotificationLevel) -> Self {
        match level {
            core::NotificationLevel::All => Self::All,
            core::NotificationLevel::ForUs => Self::ForUs,
        }
    }
}

impl From<NotificationLevel> for core::NotificationLevel {
    fn from(level: NotificationLevel) -> Self {
        match level {
            NotificationLevel::All => Self::All,
            NotificationLevel::ForUs => Self::ForUs,
        }
    }
}

impl From<core::ConversationSummary> for ConversationSummary {
    fn from(c: core::ConversationSummary) -> Self {
        Self {
            id: c.id,
            kind: match c.kind {
                core::ConversationKind::Direct => ConversationKind::Direct,
                core::ConversationKind::Group => ConversationKind::Group,
            },
            title: c.title,
            last_message: c.last_message,
            last_sender: c.last_sender,
            last_in_thread: c.last_in_thread,
            last_activity_ms: c.last_activity_ms,
            draft: c.draft,
            later: c.later,
            later_stuck: c.later_stuck,
            unread: c.unread,
            unread_for_us: c.unread_for_us,
            level: c.level.into(),
            badge: c.badge,
            member_count: c.member_count,
            active: c.active,
            leaving: c.leaving,
            pinned: c.pinned,
            icon: c.icon,
            card_colour: c.card_colour,
            archived: c.archived,
            muted_until_ms: c.muted_until_ms,
            locked: c.locked,
            marked_unread: c.marked_unread,
            blocked: c.blocked,
            may_post: c.may_post,
            disappear_after_s: c.disappear_after_s,
            vanish_mode: c.vanish_mode,
            colour: c.colour,
            picture: c.picture.map(Into::into),
            safety_changed_ms: c.safety_changed_ms,
            fell_behind: c.fell_behind,
            comes_back: c.comes_back,
            restored: c.restored,
        }
    }
}

impl From<core::TextBlock> for TextBlock {
    fn from(b: core::TextBlock) -> Self {
        Self {
            kind: match b.kind {
                core::BlockKind::Text => BlockKind::Text,
                core::BlockKind::Quote => BlockKind::Quote,
                core::BlockKind::Item => BlockKind::Item,
                core::BlockKind::Code => BlockKind::Code,
            },
            marker: b.marker,
            indent: b.indent,
            gap: b.gap,
            runs: b
                .runs
                .into_iter()
                .map(|r| TextRun {
                    text: r.text,
                    mention: r.mention,
                    for_us: r.for_us,
                    link: r.link,
                    bold: r.bold,
                    italic: r.italic,
                    strike: r.strike,
                    code: r.code,
                })
                .collect(),
        }
    }
}

impl From<core::ReplyPreview> for ReplyPreview {
    fn from(r: core::ReplyPreview) -> Self {
        Self { id: r.id, sender: r.sender, text: r.text }
    }
}

impl From<core::MessageView> for MessageView {
    fn from(m: core::MessageView) -> Self {
        Self {
            id: m.id,
            sender: m.sender,
            outgoing: m.outgoing,
            system: m.system,
            text: m.text,
            blocks: m.blocks.into_iter().map(Into::into).collect(),
            sent_at_ms: m.sent_at_ms,
            status: match m.status {
                core::MessageStatus::Sending => MessageStatus::Sending,
                core::MessageStatus::Sent => MessageStatus::Sent,
                core::MessageStatus::Read => MessageStatus::Read,
                core::MessageStatus::Failed => MessageStatus::Failed,
                core::MessageStatus::Received => MessageStatus::Received,
            },
            reply_to: m.reply_to.map(Into::into),
            edited: m.edited,
            deleted: m.deleted,
            deleted_by_admin: m.deleted_by_admin,
            disappeared: m.disappeared,
            disappears_at_ms: m.disappears_at_ms,
            pinned: m.pinned,
            reactions: m
                .reactions
                .into_iter()
                .map(|r| ReactionSummary { emoji: r.emoji, count: r.count, mine: r.mine, usernames: r.usernames })
                .collect(),
            read_by: m.read_by,
            attachments: m.attachments.into_iter().map(Into::into).collect(),
            vanish: m.vanish,
            forwarded: m.forwarded,
            silent: m.silent,
            via: m.via,
            poll: m.poll.map(Into::into),
            money: m.money.map(Into::into),
            thread_root: m.thread_root,
            also_in_chat: m.also_in_chat,
            preview: m.preview.map(Into::into),
            saved: m.saved,
            remind_at_ms: m.remind_at_ms,
            call: m.call,
            thread: m.thread.map(|t| ThreadSummary {
                reply_count: t.reply_count,
                unread_count: t.unread_count,
                last_reply_at_ms: t.last_reply_at_ms,
                participants: t.participants,
            }),
        }
    }
}

impl From<core::LinkPreview> for LinkPreview {
    fn from(p: core::LinkPreview) -> Self {
        Self {
            url: p.url,
            site: p.site.into(),
            site_name: p.site_name,
            title: p.title,
            description: p.description,
            width: p.width,
            height: p.height,
            from_page: p.from_page,
        }
    }
}

impl From<core::Site> for LinkSite {
    fn from(site: core::Site) -> Self {
        match site {
            core::Site::Web => Self::Web,
            core::Site::YouTube => Self::YouTube,
            core::Site::YouTubeMusic => Self::YouTubeMusic,
            core::Site::X => Self::X,
            core::Site::WhatsApp => Self::WhatsApp,
            core::Site::Instagram => Self::Instagram,
            core::Site::Facebook => Self::Facebook,
            core::Site::TikTok => Self::TikTok,
            core::Site::Spotify => Self::Spotify,
            core::Site::GitHub => Self::GitHub,
            core::Site::Reddit => Self::Reddit,
            core::Site::LinkedIn => Self::LinkedIn,
            core::Site::Telegram => Self::Telegram,
            core::Site::GoogleMaps => Self::GoogleMaps,
            core::Site::AppleMaps => Self::AppleMaps,
            core::Site::Discord => Self::Discord,
            core::Site::Threads => Self::Threads,
            core::Site::Snapchat => Self::Snapchat,
            core::Site::Pinterest => Self::Pinterest,
            core::Site::Twitch => Self::Twitch,
            core::Site::Netflix => Self::Netflix,
            core::Site::PrimeVideo => Self::PrimeVideo,
            core::Site::Hotstar => Self::Hotstar,
            core::Site::Imdb => Self::Imdb,
            core::Site::Amazon => Self::Amazon,
            core::Site::Flipkart => Self::Flipkart,
            core::Site::Zomato => Self::Zomato,
            core::Site::Swiggy => Self::Swiggy,
            core::Site::Wikipedia => Self::Wikipedia,
            core::Site::GoogleDrive => Self::GoogleDrive,
            core::Site::GoogleDocs => Self::GoogleDocs,
            core::Site::GoogleSheets => Self::GoogleSheets,
            core::Site::GoogleSlides => Self::GoogleSlides,
            core::Site::GoogleForms => Self::GoogleForms,
            core::Site::GoogleMeet => Self::GoogleMeet,
            core::Site::Zoom => Self::Zoom,
            core::Site::Teams => Self::Teams,
            core::Site::GooglePlay => Self::GooglePlay,
            core::Site::AppStore => Self::AppStore,
            core::Site::AppleMusic => Self::AppleMusic,
            core::Site::SoundCloud => Self::SoundCloud,
            core::Site::Medium => Self::Medium,
            core::Site::Quora => Self::Quora,
            core::Site::StackOverflow => Self::StackOverflow,
        }
    }
}

impl From<core::LinkCheck> for LinkCheck {
    fn from(c: core::LinkCheck) -> Self {
        Self {
            url: c.url,
            scheme: c.scheme,
            host: c.host,
            page: c.page,
            site: c.site.into(),
            site_name: c.site_name,
            warnings: c.warnings,
            risky: c.risky,
            ask: c.ask,
        }
    }
}

/// One account on this device.
#[derive(uniffi::Object)]
pub struct MessengerClient {
    inner: core::Client,
}

#[uniffi::export]
impl MessengerClient {
    /// Opens the client stored in `data_dir` (created if missing). With
    /// `db_key`, 32 random bytes the app keeps in the Keychain or the Android
    /// Keystore, the database is encrypted (SQLCipher); one from before is
    /// encrypted on the way.
    #[uniffi::constructor(default(db_key))]
    pub fn new(data_dir: String, server_url: String, db_key: Option<Vec<u8>>) -> Result<Arc<Self>> {
        Ok(Arc::new(Self { inner: core::Client::open_with_key(data_dir, &server_url, db_key.as_deref())? }))
    }

    pub fn account(&self) -> Result<Option<AccountInfo>> {
        Ok(self.inner.account()?.map(Into::into))
    }

    /// Signs up. `invite` is the code a server that lets people in by
    /// invitation needs (see `server_info`); it's ignored by one that doesn't.
    #[uniffi::method(default(invite))]
    pub fn register(&self, username: String, invite: Option<String>) -> Result<Registration> {
        let r = self.inner.register_with_invite(&username, invite.as_deref())?;
        Ok(Registration { account: r.account.into(), recovery_key: r.recovery_key })
    }

    /// What the server asks of people signing up. Works before signing up.
    pub fn server_info(&self) -> Result<ServerInfo> {
        let info = self.inner.server_info()?;
        Ok(ServerInfo {
            invite_only: info.invite_only,
            calls: info.calls,
            backups: info.backups,
            terms: info.terms,
            reports_to: info.reports_to,
            android: info.apps.android.into(),
            iphone: info.apps.iphone.into(),
            mac: info.apps.mac.into(),
        })
    }

    /// A new invite code for someone to sign up with. It works once, for a
    /// week; an account can have 10 waiting at a time.
    pub fn create_invite(&self) -> Result<Invite> {
        let invite = self.inner.create_invite()?;
        Ok(Invite { code: invite.code, expires_at_ms: invite.expires_at_ms })
    }

    pub fn recover(&self, username: String, recovery_key: String) -> Result<AccountInfo> {
        Ok(self.inner.recover(&username, &recovery_key)?.into())
    }

    // ---- linked devices ----

    /// On a new device: starts linking it to an account signed in on
    /// another device. Returns the text to show as a QR code. Then call
    /// `finish_link` every second or two until it returns true.
    pub fn begin_link(&self, device_name: String) -> Result<String> {
        Ok(self.inner.begin_link(&device_name)?)
    }

    /// On the new device: true once the other device approved and this one
    /// is signed in (its chats follow with the next syncs); false means not
    /// yet.
    pub fn finish_link(&self) -> Result<bool> {
        Ok(self.inner.finish_link()?)
    }

    /// On a signed-in device: the name the device showing `code` gave
    /// itself, to ask "Link this device?". Fails if it isn't a link code.
    pub fn link_request_name(&self, code: String) -> Result<String> {
        Ok(self.inner.link_request_name(&code)?)
    }

    /// On a signed-in device: approves the device that showed `code`, with
    /// the chat history unless `with_history` is false.
    pub fn approve_link(&self, code: String, with_history: bool) -> Result<()> {
        Ok(self.inner.approve_link(&code, with_history)?)
    }

    pub fn devices(&self) -> Result<Vec<LinkedDevice>> {
        Ok(self
            .inner
            .devices()?
            .into_iter()
            .map(|d| LinkedDevice {
                device_id: d.device_id,
                name: d.name,
                added_at_ms: d.added_at_ms,
                last_seen_ms: d.last_seen_ms,
                this_device: d.this_device,
            })
            .collect())
    }

    /// Signs another device out and takes it out of every chat.
    pub fn remove_device(&self, device_id: String) -> Result<()> {
        Ok(self.inner.remove_device(&device_id)?)
    }

    // ---- Claude on a computer (docs/TEAMS.md) ----

    /// What the code shown on a computer asks for, before approving it. Fails
    /// if it's no longer good, or comes from another server.
    pub fn connector_request(&self, code: String) -> Result<ConnectRequest> {
        let request = self.inner.connector_request(&code)?;
        Ok(ConnectRequest { name: request.name, made_at_ms: request.made_at_ms })
    }

    /// The chats that can be picked for Claude, the latest active first. Not
    /// locked ones, nor ones in vanish mode.
    pub fn chats_for_connector(&self) -> Result<Vec<ConversationSummary>> {
        Ok(self.inner.chats_for_connector()?.into_iter().map(Into::into).collect())
    }

    /// Lets the computer that shows `code` into `chats`: to write there too,
    /// with `may_send`, and with the messages from before, with
    /// `with_earlier`. The chats open for it over the next few syncs, so keep
    /// the app open for a moment. Returns the connector's id.
    pub fn approve_connector(
        &self,
        code: String,
        chats: Vec<String>,
        may_send: bool,
        with_earlier: bool,
    ) -> Result<String> {
        Ok(self.inner.approve_connector(&code, &chats, may_send, with_earlier)?)
    }

    pub fn connectors(&self) -> Result<Vec<Connector>> {
        Ok(self
            .inner
            .connectors()?
            .into_iter()
            .map(|c| Connector {
                id: c.id,
                name: c.name,
                may_send: c.may_send,
                chats: c.chats,
                added_at_ms: c.added_at_ms,
                connected: c.connected,
            })
            .collect())
    }

    /// Changes which chats a connector sees and whether it may write. A chat
    /// that's no longer in `chats` is erased from its computer.
    pub fn set_connector(&self, id: String, chats: Vec<String>, may_send: bool, with_earlier: bool) -> Result<()> {
        Ok(self.inner.set_connector(&id, &chats, may_send, with_earlier)?)
    }

    /// Ends a connection. What it had is erased there once that computer is
    /// online.
    pub fn remove_connector(&self, id: String) -> Result<()> {
        Ok(self.inner.remove_connector(&id)?)
    }

    /// For a lost or stolen device: a new account key on this device, with
    /// the recovery key. Every other device is signed out; chats end and
    /// carry on when started again. Contacts see a new safety number.
    pub fn reset_identity(&self, recovery_key: String) -> Result<AccountInfo> {
        Ok(self.inner.reset_identity(&recovery_key)?.into())
    }

    pub fn pending_recovery_key(&self) -> Result<Option<String>> {
        Ok(self.inner.pending_recovery_key()?)
    }

    pub fn confirm_recovery_key_saved(&self) -> Result<()> {
        Ok(self.inner.confirm_recovery_key_saved()?)
    }

    /// Replaces the recovery key; the old one stops working. Show the new
    /// one, then call `confirm_recovery_key_saved`.
    pub fn new_recovery_key(&self) -> Result<String> {
        Ok(self.inner.new_recovery_key()?)
    }

    /// The chat backup. Doesn't ask the server.
    pub fn backup_status(&self) -> Result<BackupStatus> {
        let status = self.inner.backup_status()?;
        Ok(BackupStatus {
            on: status.on,
            has_key: status.has_key,
            last_at_ms: status.last_at_ms,
            size: status.size,
            restoring: status.restoring,
            trouble: status.trouble.map(|t| match t {
                core::BackupTrouble::NeedsKey => BackupTrouble::NeedsKey,
                core::BackupTrouble::Elsewhere => BackupTrouble::Elsewhere,
                core::BackupTrouble::TooBig => BackupTrouble::TooBig,
                core::BackupTrouble::NotOpened => BackupTrouble::NotOpened,
            }),
        })
    }

    /// Backs the chats up from now on, once a day, and right away. Without
    /// `has_key` the recovery key has to be typed. Slow: run it in the
    /// background.
    pub fn turn_on_backup(&self, recovery_key: Option<String>) -> Result<()> {
        Ok(self.inner.turn_on_backup(recovery_key.as_deref())?)
    }

    /// Stops backing up, and deletes the backup on the server.
    pub fn turn_off_backup(&self) -> Result<()> {
        Ok(self.inner.turn_off_backup()?)
    }

    /// Makes a backup now, or tries again to bring one back (`restoring`).
    /// Slow: run it in the background.
    pub fn back_up_now(&self) -> Result<()> {
        Ok(self.inner.back_up_now()?)
    }

    /// Leaves every conversation, deletes the account on the server (the
    /// username becomes free) and erases this device. Afterwards the client
    /// is empty, as on a fresh install.
    pub fn delete_account(&self) -> Result<()> {
        Ok(self.inner.delete_account()?)
    }

    /// Leaves every conversation, withdraws this device's invitation keys and
    /// erases this device. The account remains; the recovery key brings it
    /// back on any device, without the old messages.
    pub fn remove_from_device(&self) -> Result<()> {
        Ok(self.inner.remove_from_device()?)
    }

    /// Panic wipe: erases everything on this device at once, with no network
    /// and no goodbyes. The account remains for the recovery key.
    pub fn wipe_this_device(&self) -> Result<()> {
        Ok(self.inner.wipe_this_device()?)
    }

    /// The chat's state right now, to compare with everyone in it.
    pub fn chat_check(&self, conversation_id: String) -> Result<ChatCheck> {
        let check = self.inner.chat_check(&conversation_id)?;
        Ok(ChatCheck { epoch: check.epoch, code: check.code })
    }

    /// The chat `conversation_id` refers to now: itself, or the one it was
    /// merged into when two 1:1 chats with the same person crossed. For a
    /// chat that's open while it drops out of the list.
    pub fn current_conversation_id(&self, conversation_id: String) -> Result<String> {
        Ok(self.inner.current_conversation_id(&conversation_id)?)
    }

    /// Starts a 1:1 chat again after this device fell behind in it
    /// (`fell_behind`): a new chat with the same person that carries on
    /// from the old one. Returns the new chat's id.
    pub fn start_over(&self, conversation_id: String) -> Result<String> {
        Ok(self.inner.start_over(&conversation_id)?)
    }

    pub fn leave_conversation(&self, conversation_id: String) -> Result<()> {
        Ok(self.inner.leave_conversation(&conversation_id)?)
    }

    // ---- what this device does with each chat ----

    /// Pins a chat to the top, or unpins it; at most `max_pinned()` chats.
    pub fn set_pinned(&self, conversation_id: String, pinned: bool) -> Result<()> {
        Ok(self.inner.set_pinned(&conversation_id, pinned)?)
    }

    /// Picks what's drawn on a chat's card while it's pinned, here and on our
    /// other devices: the name of one of the app's drawings, or an emoji.
    /// Nil leaves it to the app.
    pub fn set_icon(&self, conversation_id: String, icon: Option<String>) -> Result<()> {
        Ok(self.inner.set_icon(&conversation_id, icon.as_deref())?)
    }

    /// Picks the colour of a chat's card while it's pinned, here and on our
    /// other devices: the name of one of the app's colours. Nil leaves it to
    /// the app.
    pub fn set_card_colour(&self, conversation_id: String, colour: Option<String>) -> Result<()> {
        Ok(self.inner.set_card_colour(&conversation_id, colour.as_deref())?)
    }

    pub fn set_archived(&self, conversation_id: String, archived: bool) -> Result<()> {
        Ok(self.inner.set_archived(&conversation_id, archived)?)
    }

    /// Mutes until `until_ms` (`muted_forever()` for always), or unmutes with nil.
    pub fn mute_conversation(&self, conversation_id: String, until_ms: Option<i64>) -> Result<()> {
        Ok(self.inner.mute_conversation(&conversation_id, until_ms)?)
    }

    /// Sets what a group notifies for, here and on our other devices.
    pub fn set_notification_level(&self, conversation_id: String, level: NotificationLevel) -> Result<()> {
        Ok(self.inner.set_notification_level(&conversation_id, level.into())?)
    }

    /// Words that count as a mention of us in a group. Only our own devices
    /// know them.
    pub fn keywords(&self) -> Result<Vec<String>> {
        Ok(self.inner.keywords()?)
    }

    /// Adds a word, or a few in a row; at most `max_keywords()`.
    pub fn add_keyword(&self, word: String) -> Result<()> {
        Ok(self.inner.add_keyword(&word)?)
    }

    pub fn remove_keyword(&self, word: String) -> Result<()> {
        Ok(self.inner.remove_keyword(&word)?)
    }

    /// How many people `@everyone` in `text` would notify, when that's
    /// enough to ask first ("Notify all 24?"); nil: just send it.
    pub fn everyone_to_ask_about(&self, conversation_id: String, text: String) -> Result<Option<u32>> {
        Ok(self.inner.everyone_to_ask_about(&conversation_id, &text)?)
    }

    pub fn set_locked(&self, conversation_id: String, locked: bool) -> Result<()> {
        Ok(self.inner.set_locked(&conversation_id, locked)?)
    }

    pub fn mark_unread(&self, conversation_id: String) -> Result<()> {
        Ok(self.inner.mark_unread(&conversation_id)?)
    }

    /// Blocks or unblocks someone: their messages are dropped on this device.
    pub fn set_blocked(&self, username: String, blocked: bool) -> Result<()> {
        Ok(self.inner.set_blocked(&username, blocked)?)
    }

    /// Reports someone to whoever looks after the server, as an encrypted
    /// message to the account in `ServerInfo::reports_to`: whom, why, and
    /// `note`. With `message_id`, a message of theirs in `conversation_id`,
    /// its words go along; photos and files never do. Returns the chat it
    /// went to.
    pub fn report(
        &self,
        username: String,
        reason: ReportReason,
        note: String,
        conversation_id: Option<String>,
        message_id: Option<String>,
    ) -> Result<String> {
        let message = conversation_id.as_deref().zip(message_id.as_deref());
        Ok(self.inner.report(&username, reason.into(), &note, message)?)
    }

    pub fn blocked_users(&self) -> Result<Vec<String>> {
        Ok(self.inner.blocked_users()?)
    }

    /// Deletes the chat's messages and files on this device; the chat stays.
    pub fn clear_conversation(&self, conversation_id: String) -> Result<()> {
        Ok(self.inner.clear_conversation(&conversation_id)?)
    }

    /// Turns vanish mode on or off in a 1:1 chat, for both people.
    pub fn set_vanish_mode(&self, conversation_id: String, on: bool) -> Result<()> {
        Ok(self.inner.set_vanish_mode(&conversation_id, on)?)
    }

    /// Call when the chat leaves the screen: seen vanish-mode messages go.
    pub fn close_conversation(&self, conversation_id: String) -> Result<()> {
        Ok(self.inner.close_conversation(&conversation_id)?)
    }

    /// Call when the user takes a screenshot of a chat; announced only in vanish mode.
    pub fn report_screenshot(&self, conversation_id: String) -> Result<()> {
        Ok(self.inner.report_screenshot(&conversation_id)?)
    }

    /// Ends or leaves the chat if it's going, and removes it from this device.
    pub fn delete_conversation(&self, conversation_id: String) -> Result<()> {
        Ok(self.inner.delete_conversation(&conversation_id)?)
    }

    pub fn privacy_settings(&self) -> Result<PrivacySettings> {
        let p = self.inner.privacy_settings()?;
        Ok(PrivacySettings { read_receipts: p.read_receipts, typing_indicators: p.typing_indicators })
    }

    pub fn set_privacy_settings(&self, settings: PrivacySettings) -> Result<()> {
        Ok(self.inner.set_privacy_settings(core::PrivacySettings {
            read_receipts: settings.read_receipts,
            typing_indicators: settings.typing_indicators,
        })?)
    }

    /// Whether this device shows and makes previews of links. Off until the
    /// user turns it on: making one tells the site their internet address.
    pub fn link_previews(&self) -> Result<bool> {
        Ok(self.inner.link_previews()?)
    }

    pub fn set_link_previews(&self, on: bool) -> Result<()> {
        Ok(self.inner.set_link_previews(on)?)
    }

    /// Reads the page behind `link_to_preview(text)` for whoever is writing
    /// `text`. Takes as long as the site does, half a minute at worst; never
    /// wait for it to send. Fails when there's no way to show anything, and
    /// while previews are off.
    pub fn read_link(&self, url: String) -> Result<LinkDraft> {
        let draft = self.inner.read_link(&url)?;
        Ok(LinkDraft { preview: draft.preview.into(), picture: draft.picture })
    }

    /// Reads the page behind the link in a message that came without a
    /// preview. Only for well-known sites, and nothing else is contacted: a
    /// site of the sender's own could tell when it's read, and where. As slow
    /// as `read_link`. `None` when there's nothing to read, nothing was
    /// found, or previews are off.
    pub fn read_link_of(&self, conversation_id: String, message_id: String) -> Result<Option<LinkDraft>> {
        let draft = self.inner.read_link_of(&conversation_id, &message_id)?;
        Ok(draft.map(|draft| LinkDraft { preview: draft.preview.into(), picture: draft.picture }))
    }

    /// Keeps what `read_link_of` found with its message, on this device only.
    pub fn keep_preview(&self, conversation_id: String, message_id: String, preview: NewPreview) -> Result<()> {
        Ok(self.inner.keep_preview(&conversation_id, &message_id, preview.into())?)
    }

    /// The picture of a message's preview: a small JPEG from whoever sent it.
    pub fn preview_picture(&self, conversation_id: String, message_id: String) -> Result<Option<Vec<u8>>> {
        Ok(self.inner.preview_picture(&conversation_id, &message_id)?)
    }

    /// What to say before opening a link from a message, and whether to ask
    /// at all. Every link goes through this first; when it fails, don't open
    /// it.
    pub fn check_link(&self, url: String) -> Result<LinkCheck> {
        Ok(self.inner.check_link(&url)?.into())
    }

    /// "Don't ask again": this link's site opens without asking from now on,
    /// on this device. Not for a link with warnings; those are always asked
    /// about.
    pub fn trust_site(&self, url: String) -> Result<()> {
        Ok(self.inner.trust_site(&url)?)
    }

    /// The sites that open without asking, by name.
    pub fn trusted_sites(&self) -> Result<Vec<String>> {
        Ok(self.inner.trusted_sites()?)
    }

    /// Asks about every site again.
    pub fn ask_about_all_sites(&self) -> Result<()> {
        Ok(self.inner.ask_about_all_sites()?)
    }

    /// Call as the draft changes: true while there's text, false when it's
    /// cleared. Throttled; sending a message also ends it.
    pub fn set_typing(&self, conversation_id: String, typing: bool) -> Result<()> {
        Ok(self.inner.set_typing(&conversation_id, typing)?)
    }

    /// Who is typing in a conversation right now.
    pub fn typing_users(&self, conversation_id: String) -> Result<Vec<String>> {
        Ok(self.inner.typing_users(&conversation_id)?)
    }

    pub fn start_direct_chat(&self, username: String) -> Result<String> {
        Ok(self.inner.start_direct_chat(&username)?)
    }

    /// Makes a group, in one of the group colours (or "" for none), with a
    /// picture if it's to have one.
    pub fn create_group(
        &self,
        title: String,
        usernames: Vec<String>,
        colour: String,
        picture: NewGroupPicture,
    ) -> Result<String> {
        Ok(self.inner.create_group_with(&title, &usernames, &colour, picture.into())?)
    }

    /// Changes a group's colour and picture, for everyone in it, if its rules
    /// let us. A photo is uploaded, so that needs the network.
    pub fn set_group_look(&self, conversation_id: String, colour: String, picture: NewGroupPicture) -> Result<()> {
        Ok(self.inner.set_group_look(&conversation_id, &colour, picture.into())?)
    }

    /// Where a group's photo is on this device, fetching it first if needed.
    /// None: it has no photo.
    pub fn group_photo(&self, conversation_id: String) -> Result<Option<String>> {
        Ok(self.inner.group_photo(&conversation_id)?)
    }

    /// Renames a group, if its rules let us.
    pub fn rename_group(&self, conversation_id: String, title: String) -> Result<()> {
        Ok(self.inner.rename_group(&conversation_id, &title)?)
    }

    /// Who leads a group, and what's left to them. Nothing is allowed in one
    /// we're no longer in.
    pub fn chat_rules(&self, conversation_id: String) -> Result<RulesView> {
        Ok(self.inner.chat_rules(&conversation_id)?.into())
    }

    /// Makes someone in a group an admin, or takes that away again. In a
    /// group without admins, whoever makes the first one becomes one too.
    pub fn set_admin(&self, conversation_id: String, username: String, on: bool) -> Result<()> {
        Ok(self.inner.set_admin(&conversation_id, &username, on)?)
    }

    /// Leaves something in a group to its admins, or to everyone. In a group
    /// without admins, whoever leaves the first thing to them becomes one.
    pub fn set_permission(&self, conversation_id: String, what: Permission, only_admins: bool) -> Result<()> {
        let what = match what {
            Permission::Add => core::Permission::Add,
            Permission::Edit => core::Permission::Edit,
            Permission::Post => core::Permission::Post,
            Permission::MentionEveryone => core::Permission::MentionEveryone,
            Permission::StartCalls => core::Permission::StartCalls,
        };
        Ok(self.inner.set_permission(&conversation_id, what, only_admins)?)
    }

    /// Makes a group quiet, so that a message wakes only the people it's for:
    /// those it mentions or answers, and those who follow its thread. The
    /// others get it when they next look. Until someone picks something else,
    /// it notifies them only for what's for them.
    pub fn set_quiet(&self, conversation_id: String, on: bool) -> Result<()> {
        Ok(self.inner.set_quiet(&conversation_id, on)?)
    }

    /// Has a group's calls show in it without ringing anyone.
    pub fn set_quiet_calls(&self, conversation_id: String, on: bool) -> Result<()> {
        Ok(self.inner.set_quiet_calls(&conversation_id, on)?)
    }

    /// Has what's written in a chat from now on disappear, `after_s` seconds
    /// after it arrives, on everyone's devices; 0 keeps it (offer
    /// `message_timers`). In a group with admins that's up to them, in a 1:1
    /// chat to either person. When two people set it at once, the shorter one
    /// stays.
    pub fn set_message_timer(&self, conversation_id: String, after_s: u32) -> Result<()> {
        Ok(self.inner.set_message_timer(&conversation_id, after_s)?)
    }

    /// Says what a group is about, up to `max_description()` characters, for
    /// everyone in it and those who come later. An empty text takes it away.
    /// Offer it, like pinning, to someone who `may_edit`.
    pub fn set_description(&self, conversation_id: String, text: String) -> Result<()> {
        Ok(self.inner.set_description(&conversation_id, &text)?)
    }

    /// Pins a message to the top of its chat, for everyone in it and those who
    /// come later; at most `max_pinned_messages()`. People who come later see
    /// how it begins, though they can't read what was said before them.
    pub fn pin_message(&self, conversation_id: String, message_id: String) -> Result<()> {
        Ok(self.inner.pin_message(&conversation_id, &message_id)?)
    }

    /// Takes a pinned message down again, for everyone.
    pub fn unpin_message(&self, conversation_id: String, message_id: String) -> Result<()> {
        Ok(self.inner.unpin_message(&conversation_id, &message_id)?)
    }

    /// What's pinned in a chat, the last one first.
    pub fn pinned_messages(&self, conversation_id: String) -> Result<Vec<PinnedMessage>> {
        Ok(self.inner.pinned_messages(&conversation_id)?.into_iter().map(Into::into).collect())
    }

    /// Lets go of the messages whose time has come. Opening the app does that,
    /// and every sync; call it when one on the screen goes. Returns the chats
    /// to load again.
    pub fn let_messages_go(&self) -> Result<Vec<String>> {
        Ok(self.inner.let_messages_go()?)
    }

    /// The groups we're the only admin of, with others in them: before we
    /// leave one, or delete our account, someone else should become one. When
    /// their last admin goes, everyone may do everything again.
    pub fn only_admin_in(&self) -> Result<Vec<String>> {
        Ok(self.inner.only_admin_in()?)
    }

    /// Sends a copy of a message to up to five chats, each its own encrypted
    /// copy. Returns the new messages' ids.
    pub fn forward_message(&self, conversation_id: String, message_id: String, to: Vec<String>) -> Result<Vec<String>> {
        Ok(self.inner.forward_message(&conversation_id, &message_id, &to)?)
    }

    /// The safety number was compared: it stops showing as changed.
    pub fn mark_safety_checked(&self, conversation_id: String) -> Result<()> {
        Ok(self.inner.mark_safety_checked(&conversation_id)?)
    }

    pub fn add_members(&self, conversation_id: String, usernames: Vec<String>) -> Result<()> {
        Ok(self.inner.add_members(&conversation_id, &usernames)?)
    }

    pub fn remove_member(&self, conversation_id: String, username: String) -> Result<()> {
        Ok(self.inner.remove_member(&conversation_id, &username)?)
    }

    /// Sends a message, maybe with a preview of a link in it. Returns its id.
    #[uniffi::method(default(preview = None))]
    pub fn send_text(
        &self,
        conversation_id: String,
        text: String,
        options: SendOptions,
        preview: Option<NewPreview>,
    ) -> Result<String> {
        let preview = preview.map(Into::into);
        Ok(self.inner.send_with_preview(&conversation_id, &text, &options.as_core(), preview)?)
    }

    /// Our messages that wait for their time (`SendOptions.at_ms`), the next
    /// one first: in one chat, or in all of them but the locked ones. A sync
    /// sends each when it's due, and returns in time for that; an app that's
    /// asleep then wakes up for one.
    pub fn later_messages(&self, conversation_id: Option<String>) -> Result<Vec<LaterMessage>> {
        Ok(self.inner.later_messages(conversation_id.as_deref())?.into_iter().map(Into::into).collect())
    }

    /// Changes what a waiting message says, or when it goes; nil leaves it.
    pub fn change_later(&self, message_id: String, text: Option<String>, at_ms: Option<i64>) -> Result<()> {
        Ok(self.inner.change_later(&message_id, text.as_deref(), at_ms)?)
    }

    /// Sends a waiting message now.
    pub fn send_later_now(&self, message_id: String) -> Result<()> {
        Ok(self.inner.send_later_now(&message_id)?)
    }

    /// Drops a waiting message, on all our devices.
    pub fn cancel_later(&self, message_id: String) -> Result<()> {
        Ok(self.inner.cancel_later(&message_id)?)
    }

    /// When a message was sent and came in, and for one of ours, who has it
    /// and who read it.
    pub fn message_info(&self, conversation_id: String, message_id: String) -> Result<MessageInfo> {
        let info = self.inner.message_info(&conversation_id, &message_id)?;
        let person = |p: core::MessagePerson| MessagePerson {
            username: p.username,
            delivered_at_ms: p.delivered_at_ms,
            read_at_ms: p.read_at_ms,
        };
        Ok(MessageInfo {
            sent_at_ms: info.sent_at_ms,
            received_at_ms: info.received_at_ms,
            edited_at_ms: info.edited_at_ms,
            people: info.people.into_iter().map(person).collect(),
            receipts_on: info.receipts_on,
        })
    }

    /// What a call was, by the id its note in the chat has.
    pub fn call_info(&self, call_id: String) -> Result<CallInfo> {
        let info = self.inner.call_info(&call_id)?;
        let guest = |p: core::CallGuest| CallGuest { username: p.username, joined_at_ms: p.joined_at_ms };
        Ok(CallInfo {
            is_group: info.is_group,
            video: info.video,
            started_by: info.started_by,
            outgoing: info.outgoing,
            started_at_ms: info.started_at_ms,
            answered_at_ms: info.answered_at_ms,
            ended_at_ms: info.ended_at_ms,
            end_reason: info.end_reason.map(Into::into),
            people: info.people.into_iter().map(guest).collect(),
        })
    }

    /// Saves a message for the person alone, on all their devices, and reminds
    /// them of it at `remind_at_ms`. For one that's saved already it changes
    /// the reminder, or drops it with nil.
    pub fn save_message(&self, conversation_id: String, message_id: String, remind_at_ms: Option<i64>) -> Result<()> {
        Ok(self.inner.save_message(&conversation_id, &message_id, remind_at_ms)?)
    }

    /// Takes a message off what they saved: done with, and so is its reminder.
    pub fn unsave_message(&self, message_id: String) -> Result<()> {
        Ok(self.inner.unsave_message(&message_id)?)
    }

    /// What they saved, in one chat, or in all of them but the locked ones:
    /// first those whose reminder has come, the latest on top, then the rest,
    /// the last one saved on top.
    pub fn saved_messages(&self, conversation_id: Option<String>) -> Result<Vec<SavedMessage>> {
        let saved = self.inner.saved_messages(conversation_id.as_deref())?.into_iter();
        Ok(saved
            .map(|s| SavedMessage {
                conversation_id: s.conversation_id,
                message: s.message.into(),
                saved_at_ms: s.saved_at_ms,
            })
            .collect())
    }

    /// Goes through this device's reminders, after each sync and after saving
    /// a message or putting one off: `has` are the ids of those it's showing
    /// or has given the system to show later. At most `limit` new ones come
    /// back.
    ///
    /// `wakes_up` says that this device can wake up at a time by itself, as
    /// Android can: it gets the ones to show now, and when to sync and ask
    /// again. iPhones and Macs get those to come too, to give to the system.
    pub fn reminders_to_show(&self, has: Vec<String>, wakes_up: bool, limit: u32) -> Result<ReminderChanges> {
        let changes = self.inner.reminders_to_show(&has, wakes_up, limit)?;
        Ok(ReminderChanges {
            show: changes.show.into_iter().map(Into::into).collect(),
            withdraw: changes.withdraw,
            next_at_ms: changes.next_at_ms,
        })
    }

    /// What was being written in a chat, or in the thread under `thread`, for
    /// putting back in the text box.
    pub fn draft(&self, conversation_id: String, thread: Option<String>) -> Result<Option<Draft>> {
        let draft = self.inner.draft(&conversation_id, thread.as_deref())?;
        Ok(draft.map(|d| Draft { text: d.text, reply_to: d.reply_to.map(Into::into) }))
    }

    /// Keeps what's in the text box of a chat, or of the thread under
    /// `thread`: when typing pauses, and when it's left. An empty text clears
    /// it, and so does sending what it says. It stays on this device.
    pub fn set_draft(
        &self,
        conversation_id: String,
        thread: Option<String>,
        text: String,
        reply_to: Option<String>,
    ) -> Result<()> {
        Ok(self.inner.set_draft(&conversation_id, thread.as_deref(), &text, reply_to.as_deref())?)
    }

    /// Sends a poll with 2 to 10 answers. Returns its message's id.
    pub fn send_poll(
        &self,
        conversation_id: String,
        question: String,
        answers: Vec<String>,
        multiple: bool,
        options: SendOptions,
    ) -> Result<String> {
        Ok(self.inner.send_poll(&conversation_id, &question, &answers, multiple, &options.as_core())?)
    }

    /// Votes in a poll, in place of any vote of ours before. `choices` are
    /// places in its list of answers, from 0; none takes our vote back.
    pub fn vote(&self, conversation_id: String, message_id: String, choices: Vec<u32>) -> Result<()> {
        Ok(self.inner.vote(&conversation_id, &message_id, &choices)?)
    }

    /// Closes a poll of ours: votes after this don't count.
    pub fn close_poll(&self, conversation_id: String, message_id: String) -> Result<()> {
        Ok(self.inner.close_poll(&conversation_id, &message_id)?)
    }

    /// Sends files with `caption` as their text. Returns at once with the
    /// message's id; call `send_pending` to upload and send.
    pub fn send_media(
        &self,
        conversation_id: String,
        caption: String,
        attachments: Vec<NewAttachment>,
        options: SendOptions,
    ) -> Result<String> {
        let attachments = attachments
            .into_iter()
            .map(|a| core::NewAttachment {
                path: a.path,
                kind: a.kind.into(),
                content_type: a.content_type,
                file_name: a.file_name,
                width: a.width,
                height: a.height,
                duration_ms: a.duration_ms,
                thumbnail: a.thumbnail,
                waveform: a.waveform,
            })
            .collect();
        Ok(self.inner.send_media(&conversation_id, &caption, attachments, &options.as_core())?)
    }

    /// Uploads files waiting to go and sends their messages. Slow with big
    /// files; run it in the background after `send_media`, and when a sync
    /// reports `unsent_media`.
    pub fn send_pending(&self) -> Result<()> {
        Ok(self.inner.send_pending()?)
    }

    /// Fetches and decrypts a file someone sent, if it isn't here yet.
    /// Returns its path on this device.
    pub fn download_attachment(&self, conversation_id: String, message_id: String, position: u32) -> Result<String> {
        Ok(self.inner.download_attachment(&conversation_id, &message_id, position)?)
    }

    pub fn react(&self, conversation_id: String, message_id: String, emoji: Option<String>) -> Result<()> {
        Ok(self.inner.react(&conversation_id, &message_id, emoji.as_deref())?)
    }

    pub fn edit_message(&self, conversation_id: String, message_id: String, text: String) -> Result<()> {
        Ok(self.inner.edit_message(&conversation_id, &message_id, &text)?)
    }

    pub fn delete_message(&self, conversation_id: String, message_id: String) -> Result<()> {
        Ok(self.inner.delete_message(&conversation_id, &message_id)?)
    }

    pub fn mark_read(&self, conversation_id: String) -> Result<()> {
        Ok(self.inner.mark_read(&conversation_id)?)
    }

    /// Marks a thread's replies read. `message_id` is the thread's first message.
    pub fn mark_thread_read(&self, conversation_id: String, message_id: String) -> Result<()> {
        Ok(self.inner.mark_thread_read(&conversation_id, &message_id)?)
    }

    /// With `on`, what people do returns as soon as it's kept here, for the
    /// app to show at once, and `sync` only takes in. The app sends: it calls
    /// `send_queued` after each of them until that returns false, or
    /// `catch_up` after something was done to a call.
    pub fn leave_sending(&self, on: bool) {
        self.inner.leave_sending(on);
    }

    /// The device is on another network now, or back on one: connections
    /// from before aren't used any more. Doesn't wait for anything.
    pub fn network_changed(&self) {
        self.inner.network_changed();
    }

    /// Sends what's queued, what people did first. Returns true once
    /// something the app shows as on its way has gone: show that, and call
    /// this again, as there may be more. False: that was all. Offline it
    /// fails, and what didn't go waits for the next time.
    pub fn send_queued(&self) -> Result<bool> {
        Ok(self.inner.send_queued()?)
    }

    /// For a call: sends what was done to it, fetches what's new without
    /// waiting for more, and gets ready to connect to one that rings.
    pub fn catch_up(&self) {
        self.inner.catch_up();
    }

    /// Fetches what's new; waits up to `wait_ms` for something to arrive.
    /// Also sends what's queued, unless the app does that itself (see
    /// `leave_sending`).
    pub fn sync(&self, wait_ms: u32) -> Result<SyncReport> {
        let r = self.inner.sync(wait_ms)?;
        Ok(SyncReport {
            new_messages: r.new_messages,
            updated_conversations: r.updated_conversations,
            joined_conversations: r.joined_conversations,
            pending_outbox: r.pending_outbox,
            typing_changed: r.typing_changed,
            locations_changed: r.locations_changed,
            profiles_changed: r.profiles_changed,
            unsent_media: r.unsent_media,
            backup_due: r.backup_due,
            calls_changed: r.calls_changed,
        })
    }

    // ---- calls ----

    /// Says whether this app takes calls. An app that does calls this with
    /// true each time it starts; until then calls are ignored, and nobody is
    /// offered to call us.
    pub fn set_calls_enabled(&self, on: bool) -> Result<()> {
        Ok(self.inner.set_calls_enabled(on)?)
    }

    /// Whether anyone else in a chat has an app that takes calls.
    pub fn can_call(&self, conversation_id: String) -> Result<bool> {
        Ok(self.inner.can_call(&conversation_id)?)
    }

    /// Calls the other person in a 1:1 chat, or starts a call in a group;
    /// if one is going there, answers or joins it. Returns the call's id.
    /// It's the first half: the call shows as `calling` at once, and nobody
    /// hears of it until `place_call`.
    pub fn begin_call(&self, conversation_id: String, video: bool) -> Result<String> {
        Ok(self.inner.begin_call(&conversation_id, video)?)
    }

    /// The second half, which takes a few trips to the server: rings them.
    /// Returns the id of the call we're on, another one if theirs came in
    /// first. If theirs turns up only after this, a sync says so: ours is
    /// over then, and theirs is the one we're on. If it can't be put through,
    /// the call is over and this says why. After an answer or a join it sends
    /// that.
    pub fn place_call(&self, call_id: String) -> Result<String> {
        Ok(self.inner.place_call(&call_id)?)
    }

    /// Answers a call that's ringing. Our other devices stop.
    pub fn answer_call(&self, call_id: String) -> Result<()> {
        Ok(self.inner.answer_call(&call_id)?)
    }

    /// Says no to a call that's ringing: on every device for a 1:1 call,
    /// only here for a group's.
    pub fn decline_call(&self, call_id: String) -> Result<()> {
        Ok(self.inner.decline_call(&call_id)?)
    }

    /// Joins a group's call: we're in it once its state is `Active`.
    pub fn join_call(&self, call_id: String) -> Result<()> {
        Ok(self.inner.join_call(&call_id)?)
    }

    /// Hangs up, leaves a group's call, or gives up on one that's ringing.
    pub fn end_call(&self, call_id: String) -> Result<()> {
        Ok(self.inner.end_call(&call_id)?)
    }

    /// Every call that isn't over, oldest first.
    pub fn calls(&self) -> Result<Vec<CallView>> {
        Ok(self.inner.calls()?.into_iter().map(Into::into).collect())
    }

    /// One call, also for a while after it ended.
    pub fn call(&self, call_id: String) -> Result<CallView> {
        Ok(self.inner.call(&call_id)?.into())
    }

    /// The same code for everyone in a call means everyone is in the same
    /// call with the same keys. It changes with each change of keys.
    pub fn call_check(&self, call_id: String) -> Result<ChatCheck> {
        let check = self.inner.call_check(&call_id)?;
        Ok(ChatCheck { epoch: check.epoch, code: check.code })
    }

    /// Says whether this device's microphone is off and its camera on, for
    /// the others to see. Call it each time either changes.
    pub fn set_call_sending(&self, call_id: String, muted: bool, camera: bool) -> Result<()> {
        Ok(self.inner.set_call_sending(&call_id, muted, camera)?)
    }

    /// LiveKit reported someone's device (by its `identity`) gone from the
    /// room, or back. One gone for 30 seconds is taken out of the call.
    pub fn set_call_person_present(&self, call_id: String, identity: String, present: bool) -> Result<()> {
        Ok(self.inner.set_call_person_present(&call_id, &identity, present)?)
    }

    /// LiveKit gave up reconnecting, or closed the room. The call gets a new
    /// token, or a new room: look at its `media` again when it changes.
    pub fn call_room_lost(&self, call_id: String) -> Result<()> {
        Ok(self.inner.call_room_lost(&call_id)?)
    }

    /// Ends calls the app was in when it last stopped. Call it when the app
    /// starts, before the first sync.
    pub fn end_interrupted_calls(&self) -> Result<()> {
        Ok(self.inner.end_interrupted_calls()?)
    }

    // ---- profile ----

    /// How we appear to the others, if we ever said.
    pub fn profile(&self) -> Result<Option<Profile>> {
        Ok(self.inner.profile()?.map(|p| Profile {
            avatar: p.avatar,
            ink: p.ink,
            name: p.name,
            pronouns: p.pronouns,
            title: p.title,
            time_zone: p.time_zone,
            status: p.status.map(Into::into),
        }))
    }

    /// Sets our avatar and ink and shares them with every chat. Names are
    /// lowercase letters, digits and dashes.
    pub fn set_profile(&self, avatar: String, ink: String) -> Result<()> {
        Ok(self.inner.set_profile(&avatar, &ink)?)
    }

    /// Sets what we say about ourselves: a name (up to 64 characters, no @),
    /// our pronouns (32) and what we do (64). Empty takes it back.
    pub fn set_about(&self, name: String, pronouns: String, title: String) -> Result<()> {
        Ok(self.inner.set_about(&name, &pronouns, &title)?)
    }

    /// Sets our status (an emoji, and up to 100 characters), or clears it.
    pub fn set_status(&self, status: Option<PersonStatus>) -> Result<()> {
        let status = status.map(|s| core::Status { emoji: s.emoji, text: s.text, until_ms: s.until_ms });
        Ok(self.inner.set_status(status.as_ref())?)
    }

    /// Shows the others where our clock is (this device's time zone, by its
    /// IANA name), or no longer.
    pub fn share_time_zone(&self, zone: Option<String>) -> Result<()> {
        Ok(self.inner.share_time_zone(zone.as_deref())?)
    }

    /// This device's time zone. Call it when the app opens and when the zone
    /// changes: if we show the others ours, they hear where we are now.
    pub fn note_time_zone(&self, zone: String) -> Result<()> {
        Ok(self.inner.note_time_zone(&zone)?)
    }

    /// How everyone we know of appears, ourselves included.
    pub fn profiles(&self) -> Result<Vec<PersonProfile>> {
        Ok(self.inner.profiles()?.into_iter().map(Into::into).collect())
    }

    /// Sets our profile photo from a JPEG (at most 1 MB, already cropped
    /// square), or removes it with None, and shares it with every chat.
    /// Uploads, so it needs the network.
    pub fn set_profile_photo(&self, path: Option<String>) -> Result<()> {
        Ok(self.inner.set_profile_photo(path.as_deref())?)
    }

    /// Uploads our photo again when it's been up two weeks, so it never
    /// expires on the server; and those of our groups, by turns with the
    /// others. Cheap otherwise; call it after each sync loop start.
    pub fn refresh_profile_photo(&self) -> Result<()> {
        Ok(self.inner.refresh_profile_photo()?)
    }

    /// Where someone's profile photo is on this device, fetching it first if
    /// needed. None: they have no photo.
    pub fn profile_photo(&self, username: String) -> Result<Option<String>> {
        Ok(self.inner.profile_photo(&username)?)
    }

    // ---- location sharing ----

    /// Starts sharing our location in a conversation, or changes until when
    /// (`until_ms` None: until stopped). Positions go out with `update_location`.
    pub fn start_sharing_location(&self, conversation_id: String, until_ms: Option<i64>) -> Result<()> {
        Ok(self.inner.start_sharing_location(&conversation_id, until_ms)?)
    }

    /// Stops sharing; the others forget our location as soon as they get this.
    pub fn stop_sharing_location(&self, conversation_id: String) -> Result<()> {
        Ok(self.inner.stop_sharing_location(&conversation_id)?)
    }

    /// Sends a new position to every conversation we share in. Returns how
    /// many it went to (updates closer than 2 s apart are skipped).
    pub fn update_location(&self, fix: LocationFix) -> Result<u32> {
        Ok(self.inner.update_location(core::LocationFix {
            latitude: fix.latitude,
            longitude: fix.longitude,
            accuracy_m: fix.accuracy_m,
            measured_at_ms: fix.measured_at_ms,
            speed_mps: fix.speed_mps,
            course_deg: fix.course_deg,
            battery_percent: fix.battery_percent,
        })?)
    }

    /// Where we share our location now.
    pub fn location_shares(&self) -> Result<Vec<LocationShare>> {
        Ok(self
            .inner
            .location_shares()?
            .into_iter()
            .map(|s| LocationShare {
                conversation_id: s.conversation_id,
                title: s.title,
                kind: match s.kind {
                    core::ConversationKind::Direct => ConversationKind::Direct,
                    core::ConversationKind::Group => ConversationKind::Group,
                },
                started_at_ms: s.started_at_ms,
                until_ms: s.until_ms,
            })
            .collect())
    }

    /// The latest position of everyone sharing their location with us.
    pub fn shared_locations(&self) -> Result<Vec<SharedLocation>> {
        Ok(self
            .inner
            .shared_locations()?
            .into_iter()
            .map(|l| SharedLocation {
                conversation_id: l.conversation_id,
                username: l.username,
                latitude: l.latitude,
                longitude: l.longitude,
                accuracy_m: l.accuracy_m,
                measured_at_ms: l.measured_at_ms,
                received_at_ms: l.received_at_ms,
                until_ms: l.until_ms,
                speed_mps: l.speed_mps,
                course_deg: l.course_deg,
                battery_percent: l.battery_percent,
            })
            .collect())
    }

    // ---- push notifications ----

    /// Whether the server can push to iPhones, and its VAPID key.
    pub fn push_info(&self) -> Result<PushInfo> {
        let info = self.inner.push_info()?;
        Ok(PushInfo { apns: info.apns, vapid_public_key: info.vapid_public_key })
    }

    /// Where pushes for this device go now, if anywhere.
    pub fn push_target(&self) -> Result<Option<PushTarget>> {
        Ok(self.inner.push_target()?.map(Into::into))
    }

    /// Registers where to push this device. Call it whenever the platform
    /// hands out a new token or endpoint.
    pub fn set_push_target(&self, target: PushTarget) -> Result<()> {
        Ok(self.inner.set_push_target(target.into())?)
    }

    /// Stops pushes to this device.
    pub fn clear_push_target(&self) -> Result<()> {
        Ok(self.inner.clear_push_target()?)
    }

    /// Of the messages with a notification on screen, those still unread:
    /// take the others' down (read here or elsewhere, or deleted). Call
    /// after a sync.
    pub fn still_unread(&self, message_ids: Vec<String>) -> Result<Vec<String>> {
        Ok(self.inner.still_unread(&message_ids)?)
    }

    /// Incoming messages to show notifications for, each handed out once
    /// (messages already read are skipped). Call after a sync.
    pub fn take_notifications(&self, limit: u32) -> Result<Vec<MessageNotification>> {
        Ok(self
            .inner
            .take_notifications(limit)?
            .into_iter()
            .map(|n| MessageNotification {
                message_id: n.message_id,
                conversation_id: n.conversation_id,
                title: n.title,
                is_group: n.is_group,
                sender: n.sender,
                sender_name: n.sender_name,
                text: n.text,
                sent_at_ms: n.sent_at_ms,
                thread_root: n.thread_root,
            })
            .collect())
    }

    pub fn conversations(&self) -> Result<Vec<ConversationSummary>> {
        Ok(self.inner.conversations()?.into_iter().map(Into::into).collect())
    }

    /// The latest messages in the chat, oldest first; replies in threads are
    /// counted under the message they hang off.
    pub fn messages(&self, conversation_id: String, limit: u32) -> Result<Vec<MessageView>> {
        Ok(self.inner.messages(&conversation_id, limit)?.into_iter().map(Into::into).collect())
    }

    /// A thread: its first message, then the latest `limit` replies, oldest first.
    pub fn thread_messages(&self, conversation_id: String, message_id: String, limit: u32) -> Result<Vec<MessageView>> {
        Ok(self.inner.thread_messages(&conversation_id, &message_id, limit)?.into_iter().map(Into::into).collect())
    }

    /// The chat around one of its messages: that one, at most `earlier` from
    /// before it and `later` from after it. For opening a chat at a message
    /// that was found.
    pub fn messages_around(
        &self,
        conversation_id: String,
        message_id: String,
        earlier: u32,
        later: u32,
    ) -> Result<MessagesAround> {
        let part = self.inner.messages_around(&conversation_id, &message_id, earlier, later)?;
        Ok(MessagesAround {
            messages: part.messages.into_iter().map(Into::into).collect(),
            more_before: part.more_before,
            more_after: part.more_after,
        })
    }

    /// The messages that fit what's typed, the latest first: every word has
    /// to be in the message, or start one that is. "Quotes" are for the same
    /// words in a row, and from:maya, in:design, has:photo, before:2026-12-23
    /// and after:yesterday narrow it down.
    ///
    /// With `conversation_id` it looks in that chat, which may be a locked
    /// one: it's open. Otherwise in every chat but the locked ones. `after`
    /// is the last page's `next`. Quick enough to ask again with every
    /// letter, but drop answers to what's no longer typed.
    ///
    /// With `only` it's among the messages with photos, links, files or
    /// polls: all of those, if nothing is typed.
    #[uniffi::method(default(only = None))]
    pub fn search(
        &self,
        typed: String,
        conversation_id: Option<String>,
        after: Option<String>,
        limit: u32,
        only: Option<SearchKind>,
    ) -> Result<SearchPage> {
        let only = only.map(|kind| match kind {
            SearchKind::Photos => core::SearchKind::Photos,
            SearchKind::Links => core::SearchKind::Links,
            SearchKind::Files => core::SearchKind::Files,
            SearchKind::Polls => core::SearchKind::Polls,
        });
        Ok(self.inner.search_only(only, &typed, conversation_id.as_deref(), after.as_deref(), limit)?.into())
    }

    /// A chat's messages with photos and videos, or files, or links, the
    /// latest first, those in threads too. `before` is the id of the last
    /// one there already.
    pub fn shared(
        &self,
        conversation_id: String,
        kind: SharedKind,
        before: Option<String>,
        limit: u32,
    ) -> Result<SharedPage> {
        let kind = match kind {
            SharedKind::Media => core::SharedKind::Media,
            SharedKind::Files => core::SharedKind::Files,
            SharedKind::Links => core::SharedKind::Links,
        };
        let page = self.inner.shared(&conversation_id, kind, before.as_deref(), limit)?;
        Ok(SharedPage { messages: page.messages.into_iter().map(Into::into).collect(), more: page.more })
    }

    pub fn members(&self, conversation_id: String) -> Result<Vec<MemberView>> {
        Ok(self
            .inner
            .members(&conversation_id)?
            .into_iter()
            .map(|m| MemberView {
                username: m.username,
                account_id: m.account_id,
                is_me: m.is_me,
                is_admin: m.is_admin,
                other_keys: m.other_keys,
            })
            .collect())
    }

    pub fn safety_number(&self, conversation_id: String) -> Result<SafetyNumber> {
        let n = self.inner.safety_number(&conversation_id)?;
        Ok(SafetyNumber { digits: n.digits, qr_payload: n.qr_payload })
    }
}

/// Version of the Rust core, for the app's About screen.
/// How many chats can be pinned.
impl From<NewPreview> for core::NewPreview {
    fn from(p: NewPreview) -> Self {
        Self { url: p.url, title: p.title, description: p.description, picture: p.picture }
    }
}

/// What someone can be reported for, in the order to show.
#[uniffi::export]
pub fn report_choices() -> Vec<ReportChoice> {
    core::ReportReason::ALL.map(|r| ReportChoice { reason: r.into(), label: r.label().into() }).to_vec()
}

/// The link in a draft that gets a preview: the first one.
#[uniffi::export]
pub fn link_to_preview(text: String) -> Option<String> {
    core::link_to_preview(&text)
}

/// What an address tells by itself, to show while its page is being read.
#[uniffi::export]
pub fn link_from_address(url: String) -> LinkPreview {
    core::link_from_address(&url).into()
}

/// The largest picture that goes along with a link, in bytes.
#[uniffi::export]
pub fn max_preview_picture() -> u32 {
    core::MAX_PREVIEW_PICTURE as u32
}

#[uniffi::export]
pub fn max_pinned() -> u32 {
    core::MAX_PINNED
}

/// The name being typed when the text before the cursor ends in a mention
/// not finished yet: "ma" for "ask @ma", empty right after "@", nil when it
/// doesn't. Offer the group's people whose names start with it.
#[uniffi::export]
pub fn mention_being_typed(before_cursor: String) -> Option<String> {
    core::mention_being_typed(&before_cursor)
}

/// What can be done to the words selected in a text field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TextMark {
    Bold,
    Italic,
    Strike,
    Code,
}

/// A change to a text being typed: `text` takes the place of what's from
/// `start` to `end`, and then what's from `select_start` to `select_end` is
/// selected. In UTF-16 units, as text fields count.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TextChange {
    pub start: u32,
    pub end: u32,
    pub text: String,
    pub select_start: u32,
    pub select_end: u32,
}

/// Makes the words from `start` to `end` bold (or italic, …), or takes that
/// back if they are already. Nil when there are none.
#[uniffi::export]
pub fn mark_selection(text: String, start: u32, end: u32, mark: TextMark) -> Option<TextChange> {
    let mark = match mark {
        TextMark::Bold => core::TextMark::Bold,
        TextMark::Italic => core::TextMark::Italic,
        TextMark::Strike => core::TextMark::Strike,
        TextMark::Code => core::TextMark::Code,
    };
    let core::TextChange { start, end, text, select_start, select_end } =
        core::mark_selection(&text, start, end, mark)?;
    Some(TextChange { start, end, text, select_start, select_end })
}

/// How many keywords someone can have.
#[uniffi::export]
pub fn max_keywords() -> u32 {
    core::MAX_KEYWORDS as u32
}

/// "Always", for `mute_conversation`.
#[uniffi::export]
pub fn muted_forever() -> i64 {
    core::MUTED_FOREVER
}

/// An invite code as someone typed it, written the way the server expects
/// ("XXXX-XXXX-XXXX-XXXX"), or nil if it can't be one. Forgives case, spaces,
/// dashes, and O, I or L typed for 0 or 1.
#[uniffi::export]
pub fn normalize_invite(text: String) -> Option<String> {
    core::normalize_invite(&text)
}

/// Whether `text` is the code that connects Claude, not one that links a
/// device.
#[uniffi::export]
pub fn is_connector_code(text: String) -> bool {
    core::is_connector_code(&text)
}

/// Most chats one connector may see, and most connectors an account has.
#[uniffi::export]
pub fn max_connector_chats() -> u32 {
    core::MAX_CONNECTOR_CHATS as u32
}

#[uniffi::export]
pub fn max_connectors() -> u32 {
    core::MAX_CONNECTORS as u32
}

#[uniffi::export]
pub fn core_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}
