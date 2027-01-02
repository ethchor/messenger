//! Client core of the messenger.
//!
//! Owns all client state: MLS groups (OpenMLS, X-Wing ciphersuite), the
//! local SQLite store, the outbox and sync. The apps (SwiftUI, Compose) and
//! the CLI are thin layers over [`Client`].
//!
//! ```no_run
//! let alice = messenger_core::Client::open("./alice", "http://127.0.0.1:8080")?;
//! let registration = alice.register("alice")?;
//! println!("write this down: {}", registration.recovery_key);
//! let chat = alice.start_direct_chat("bob")?;
//! alice.send_text(&chat, "hi bob", None)?;
//! let report = alice.sync(25_000)?; // long-poll for replies
//! # Ok::<(), messenger_core::Error>(())
//! ```

mod ahead;
mod api;
mod back;
mod backup;
mod calls;
mod chats;
mod client;
mod connector;
mod connector_tools;
mod devices;
mod disappearing;
mod drafts;
mod engine;
mod error;
mod expenses;
mod formatting;
mod group_pictures;
mod info;
mod inviters;
mod judge;
mod keys;
mod later;
mod links;
mod location;
mod lock;
mod media;
mod mentions;
mod mls;
mod names;
mod opening;
mod outgoing;
mod pages;
mod pins;
mod polls;
mod previews;
mod profile;
mod provider;
mod push;
mod reminders;
mod reports;
mod rules;
mod saved;
mod search;
mod settings;
mod sites;
mod store;
mod sync;
mod vanish;
mod views;

pub use backup::{BackupStatus, BackupTrouble};
pub use calls::{CallMedia, CallPerson, CallState, CallView, EndReason};
pub use chats::{MAX_PINNED, MUTED_FOREVER};
pub use client::{Client, SendOptions};
pub use connector::{is_connector_code, ConnectRequest, Connection, Connector, MAX_CONNECTORS, MAX_CONNECTOR_CHATS};
pub use connector_tools::Freshness;
pub use devices::LinkedDevice;
pub use disappearing::{timer_words, MESSAGE_TIMERS};
pub use drafts::Draft;
pub use error::{Error, Result};
pub use expenses::{
    currency_digits, money_text, parse_money, split_expense, BalanceView, ExpenseEntry, ExpenseHistory, ExpenseHome,
    ExpenseList, ExpensePart, ExpenseSplit, ExpenseView, HistoryKind, HomeChat, HomePerson, MoneyAmount, MoneyView,
    NewExpense, PaymentState, PaymentView, SplitKind, TotalView, Transfer, MAX_EXPENSE_PEOPLE, MAX_EXPENSE_WHAT,
};
pub use formatting::{mark_selection, BlockKind, TextBlock, TextChange, TextMark};
pub use group_pictures::{GroupPicture, NewGroupPicture};
pub use info::{CallGuest, CallInfo, MessageInfo, MessagePerson};
pub use later::{LaterMessage, LaterProblem, MAX_LATER, MAX_LATER_MS};
pub use location::{LocationFix, LocationShare, SharedLocation};
pub use lock::FolderLock;
pub use media::{AttachmentKind, NewAttachment, MAX_ATTACHMENTS, MAX_ATTACHMENT_BYTES};
pub use mentions::{mention_being_typed, NotificationLevel, TextRun, MAX_KEYWORDS};
pub use messenger_protocol::api::{AppVersions, PushInfo, PushTarget, ServerInfo, Update};
pub use messenger_protocol::invite::normalize_invite;
pub use opening::LinkCheck;
pub use pins::{PinnedMessage, MAX_PINNED_MESSAGES};
pub use polls::{
    PollOption, PollView, MAX_POLL_OPTION, MAX_POLL_OPTIONS, MAX_POLL_QUESTION, MIN_POLL_OPTIONS, POLL_SIGN,
};
pub use previews::{link_from_address, link_to_preview, LinkDraft, LinkPreview, NewPreview, MAX_PREVIEW_PICTURE};
pub use profile::{PersonProfile, Profile, Status};
pub use reminders::{Reminder, ReminderChanges, ReminderKind};
pub use reports::ReportReason;
pub use rules::{MustUpdate, Permission, RulesView, MAX_DESCRIPTION};
pub use saved::{SavedMessage, MAX_REMINDER_MS, MAX_SAVED};
pub use search::{HitKind, SearchHit, SearchKind, SearchPage, SearchRun};
pub use sites::Site;
pub use views::{
    AccountInfo, AttachmentState, AttachmentView, ChatCheck, ConversationKind, ConversationSummary, Invite, MemberView,
    MessageNotification, MessageStatus, MessageView, MessagesAround, PrivacySettings, ReactionSummary, Registration,
    ReplyPreview, SafetyNumber, SharedKind, SharedPage, SyncReport, ThreadSummary,
};
