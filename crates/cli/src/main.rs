//! `messenger`: a command-line client over messenger-core.
//!
//! Each data directory is one device. Conversations can be named by id, id
//! prefix, group title or the other person's username.
//!
//! ```text
//! messenger --data ./alice register alice
//! messenger --data ./alice chat bob
//! messenger --data ./alice send bob "hello"
//! messenger --data ./bob watch
//! ```

mod connector;

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use clap::{Parser, Subcommand};
use messenger_core::{
    is_connector_code, link_to_preview, money_text, parse_money, timer_words, AttachmentKind, AttachmentState,
    CallState, CallView, Client, ConversationKind, ConversationSummary, ExpensePart, ExpenseSplit, GroupPicture,
    LaterMessage, LaterProblem, LinkDraft, LocationFix, MessageStatus, MessageView, NewAttachment, NewExpense,
    NewGroupPicture, NewPreview, NotificationLevel, Permission, PinnedMessage, PrivacySettings, PushTarget, Reminder,
    ReminderKind, RulesView, SavedMessage, SendOptions, SplitKind,
};

#[derive(Debug, Parser)]
#[command(name = "messenger", version, about = "End-to-end encrypted messenger (development client)")]
struct Cli {
    /// Directory holding this device's keys and messages.
    #[arg(long, env = "MESSENGER_DATA", default_value = "./messenger-data")]
    data: PathBuf,
    /// Server URL (used until an account is registered).
    #[arg(long, env = "MESSENGER_SERVER", default_value = "http://127.0.0.1:8080")]
    server: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum BackupAction {
    /// Back up once a day from now on, and right away.
    On {
        /// Needed if this device hasn't seen it: it was linked, or signed up
        /// before there were backups.
        #[arg(long)]
        recovery_key: Option<String>,
    },
    /// Stop, and delete the backup on the server.
    Off,
    /// Back up now, or try again to bring the chats back.
    Now,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create an account. Prints the recovery key once.
    Register {
        username: String,
        /// Invite code, for a server that lets people in by invitation.
        #[arg(long)]
        invite: Option<String>,
    },
    /// Make an invite code for someone to sign up with (works once, for a week).
    Invite,
    /// Move an account onto this (empty) data directory.
    Recover { username: String, recovery_key: String },
    /// Show the account on this device.
    Whoami,
    /// Replace the recovery key; prints the new one. The old one stops working.
    NewRecoveryKey,
    /// The encrypted chat backup, which only the recovery key opens.
    Backup {
        #[command(subcommand)]
        action: Option<BackupAction>,
    },
    /// Leave every conversation, delete the account and erase this device.
    DeleteAccount {
        /// Type the username again to confirm.
        #[arg(long)]
        confirm: String,
    },
    /// Leave every conversation and erase this device; the recovery key
    /// brings the account back.
    SignOut,
    /// Erase this device at once, without the network (panic wipe). The
    /// recovery key brings the account back.
    Wipe,
    /// Show or change read receipts, typing indicators and link previews.
    Privacy {
        #[arg(long)]
        read_receipts: Option<Toggle>,
        #[arg(long)]
        typing: Option<Toggle>,
        /// Show what links lead to, and send that along with yours. Reading
        /// a link shows its site your internet address.
        #[arg(long)]
        link_previews: Option<Toggle>,
    },
    /// Open (or create) the 1:1 chat with a user.
    Chat { username: String },
    /// Create a group, in a colour (rose, blue, green, marigold, lilac, graphite).
    Group {
        title: String,
        members: Vec<String>,
        #[arg(long, default_value = "")]
        colour: String,
    },
    /// Rename a group.
    Rename { conversation: String, title: String },
    /// Change a group's picture, its colour, or both. With neither, say what
    /// they are.
    GroupLook {
        conversation: String,
        /// One of the apps' avatars: "fox".
        #[arg(long, group = "picture")]
        avatar: Option<String>,
        /// One of the apps' drawings ("sun"), or an emoji.
        #[arg(long, group = "picture")]
        icon: Option<String>,
        /// A JPEG, already square.
        #[arg(long, group = "picture")]
        photo: Option<String>,
        /// No picture: its initials show.
        #[arg(long, group = "picture")]
        initials: bool,
        /// Default: the one it has.
        #[arg(long)]
        colour: Option<String>,
    },
    /// Add people to a group.
    Add { conversation: String, members: Vec<String> },
    /// Remove someone from a group.
    Remove { conversation: String, member: String },
    /// Say who leads a group, and what's left to them.
    Rules { conversation: String },
    /// Make someone an admin of a group, or not any more.
    Admin { conversation: String, member: String, state: Toggle },
    /// Say who may do something in a group. The first thing you leave to
    /// admins makes you one.
    Allow { conversation: String, what: Doing, who: Whom },
    /// Have a group's messages wake only the people they're for, or everyone
    /// again.
    Quiet { conversation: String, state: Toggle },
    /// Have a group's calls show in it without ringing anyone, or ring again.
    QuietCalls { conversation: String, state: Toggle },
    /// Have what's written in a chat from now on disappear, that long after
    /// it arrived.
    Timer {
        conversation: String,
        /// 1d, 1w, 4w, 90d, or off.
        after: String,
    },
    /// Say what a group is about, for everyone in it and those who come later.
    /// An empty text takes it away.
    Describe { conversation: String, text: String },
    /// Pin a message to the top of a chat, for everyone in it and those who
    /// come later (`pin` is for a chat in your list).
    PinMessage {
        conversation: String,
        /// Id (or prefix) of the message.
        message: String,
    },
    /// Take a pinned message down again: its id (or a prefix).
    UnpinMessage { conversation: String, message: String },
    /// List what's pinned in a chat.
    Pins { conversation: String },
    /// Leave a conversation.
    Leave { conversation: String },
    /// Tell the others you're typing (or stopped).
    Typing { conversation: String, state: Toggle },
    /// Start sharing your location in a conversation.
    ShareLocation {
        conversation: String,
        /// Stop after this many minutes (default: until `stop-location`).
        #[arg(long)]
        minutes: Option<u32>,
    },
    /// Stop sharing your location in a conversation.
    StopLocation { conversation: String },
    /// Send your position to every conversation you share it in.
    Locate {
        #[arg(allow_hyphen_values = true)]
        latitude: f64,
        #[arg(allow_hyphen_values = true)]
        longitude: f64,
        /// Accuracy radius in metres.
        #[arg(long, default_value_t = 10.0)]
        accuracy: f32,
        #[arg(long)]
        battery: Option<u8>,
    },
    /// Show where people sharing with you are, and where you share.
    Locations,
    /// Show what the server can push to, and its VAPID public key.
    PushInfo,
    /// Have the server push this device: a Web Push (UnifiedPush) endpoint
    /// with its keys, or an APNs device token.
    Push {
        /// Web Push endpoint URL.
        #[arg(long, requires_all = ["p256dh", "auth"], conflicts_with = "apns")]
        webpush: Option<String>,
        /// Subscription public key, base64url.
        #[arg(long)]
        p256dh: Option<String>,
        /// Subscription auth secret, base64url.
        #[arg(long)]
        auth: Option<String>,
        /// APNs device token, hex.
        #[arg(long)]
        apns: Option<String>,
        /// The APNs token is from a development build.
        #[arg(long)]
        sandbox: bool,
    },
    /// Stop pushes to this device.
    PushOff,
    /// Sync, then print messages that would get a notification.
    Notifications,
    /// Show or set how you appear to others. "" takes something back.
    Profile {
        /// The names of a drawing and an ink.
        #[arg(long)]
        avatar: Option<String>,
        #[arg(long)]
        ink: Option<String>,
        /// What you go by.
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        pronouns: Option<String>,
        /// What you do.
        #[arg(long)]
        title: Option<String>,
        /// Show others your clock, by its zone: Asia/Kolkata.
        #[arg(long)]
        time_zone: Option<String>,
    },
    /// Say what you're up to: `status 📅 "In a meeting" --for 1h`. Without
    /// anything, it's cleared.
    Status {
        emoji: Option<String>,
        text: Option<String>,
        /// When it goes by itself: 30m, 4h, 3d.
        #[arg(long)]
        r#for: Option<String>,
    },
    /// How everyone you know of appears.
    Profiles,
    /// Send a text message.
    Send {
        conversation: String,
        text: String,
        /// Id (or prefix) of the message to reply to.
        #[arg(long, conflicts_with = "thread")]
        reply_to: Option<String>,
        /// Reply in the thread under this message (id or prefix).
        #[arg(long)]
        thread: Option<String>,
        /// The reply in the thread shows in the chat too.
        #[arg(long, requires = "thread")]
        also_in_chat: bool,
        /// Without a sound: nobody is notified of it.
        #[arg(long)]
        silent: bool,
        /// Not now but after this long: 30m, 4h, 3d. A device of yours has to
        /// be on then: `messenger watch` will do.
        #[arg(long = "in")]
        after: Option<String>,
    },
    /// List your messages that wait for their time.
    Later {
        /// Only in this chat, locked or not.
        #[arg(long)]
        chat: Option<String>,
    },
    /// Change what a waiting message says, or how long from now it goes.
    ChangeLater {
        /// Its id (or a prefix).
        message: String,
        #[arg(long)]
        text: Option<String>,
        #[arg(long = "in")]
        after: Option<String>,
    },
    /// Send a waiting message now.
    SendNow { message: String },
    /// Drop a waiting message.
    CancelLater { message: String },
    /// Save a message for yourself, on all your devices.
    Save {
        conversation: String,
        /// Id (or prefix) of the message.
        message: String,
        /// Be reminded of it after this long: 30m, 4h, 3d. `messenger watch`
        /// says when it's time.
        #[arg(long)]
        remind_in: Option<String>,
    },
    /// List the messages you saved.
    Saved {
        /// Only in this chat, locked or not.
        #[arg(long)]
        chat: Option<String>,
    },
    /// Take a message off what you saved: its id (or a prefix).
    Unsave { message: String },
    /// Show what you were writing in a chat, or keep `text` there for the next
    /// time (an empty one clears it).
    Draft {
        conversation: String,
        text: Option<String>,
        /// In the thread under this message (id or prefix).
        #[arg(long)]
        thread: Option<String>,
    },
    /// Ask everyone in a chat to choose: a question and 2 to 10 answers.
    Poll {
        conversation: String,
        question: String,
        #[arg(required = true)]
        answers: Vec<String>,
        /// More than one answer can be chosen.
        #[arg(long)]
        multiple: bool,
        /// In the thread under this message (id or prefix).
        #[arg(long)]
        thread: Option<String>,
    },
    /// Vote in a poll: the numbers of its answers. None takes your vote back.
    Vote {
        conversation: String,
        /// Id (or prefix) of the poll.
        message: String,
        answers: Vec<u32>,
    },
    /// Close a poll of yours, so nobody can vote any more.
    ClosePoll { conversation: String, message: String },
    /// Add an expense to a chat, split equally: `expense trip Dinner 1200`.
    Expense {
        conversation: String,
        what: String,
        amount: String,
        #[arg(long, default_value = "INR")]
        currency: String,
        /// Who paid. You, if nobody's named.
        #[arg(long)]
        by: Option<String>,
        /// Whom it was for. Everyone in the chat, if nobody's named.
        #[arg(long = "for")]
        for_whom: Vec<String>,
        /// Money that came back.
        #[arg(long)]
        refund: bool,
        /// Change this expense (id or prefix) instead of adding one.
        #[arg(long)]
        change: Option<String>,
    },
    /// Delete an expense, or bring it back.
    DeleteExpense {
        conversation: String,
        message: String,
        #[arg(long)]
        restore: bool,
    },
    /// Record that you paid someone back, or with --received that they paid you.
    Paid {
        conversation: String,
        username: String,
        amount: String,
        #[arg(long, default_value = "INR")]
        currency: String,
        #[arg(long)]
        received: bool,
    },
    /// Say that a payment to you arrived, that it didn't (--no), or take back one you recorded (--undo).
    Arrived {
        conversation: String,
        message: String,
        #[arg(long)]
        no: bool,
        #[arg(long, conflicts_with = "no")]
        undo: bool,
    },
    /// Say in a chat where you can be paid (name@bank). An empty one takes it back.
    Upi { conversation: String, upi: String },
    /// Who owes whom in a chat; without one, in all of them.
    Expenses { conversation: Option<String> },
    /// Send files (photos, videos, voice notes, anything), maybe with a caption.
    SendFile {
        conversation: String,
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long, default_value = "")]
        caption: String,
        /// Reply in the thread under this message (id or prefix).
        #[arg(long)]
        thread: Option<String>,
        /// The reply in the thread shows in the chat too.
        #[arg(long, requires = "thread")]
        also_in_chat: bool,
        /// Without a sound: nobody is notified of it.
        #[arg(long)]
        silent: bool,
    },
    /// Fetch a file someone sent.
    Download {
        conversation: String,
        /// Id (or prefix) of the message.
        message: String,
        /// Which of its files, from 0.
        #[arg(long, default_value_t = 0)]
        position: u32,
        /// Copy it here; otherwise print where it is.
        #[arg(long)]
        to: Option<PathBuf>,
    },
    /// React to a message (no emoji removes your reaction).
    React { conversation: String, message: String, emoji: Option<String> },
    /// Edit one of your messages.
    Edit { conversation: String, message: String, text: String },
    /// Delete one of your messages for everyone, or anyone's in a group you
    /// lead.
    Delete { conversation: String, message: String },
    /// Fetch and process new messages.
    Sync {
        /// Seconds to wait for new messages.
        #[arg(long, default_value_t = 0)]
        wait: u32,
    },
    /// List conversations.
    List,
    /// Show the latest messages of a conversation.
    Show {
        conversation: String,
        #[arg(long, default_value_t = 30)]
        limit: u32,
    },
    /// Show a thread: the message it hangs off and the replies.
    Thread {
        conversation: String,
        /// Id (or prefix) of the thread's first message, or of a reply in it.
        message: String,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Find messages by their words, or the starts of them. "In quotes" are
    /// the same words in a row, and from:maya, in:design, has:photo,
    /// before:2026-12-23 and after:yesterday narrow it down.
    Search {
        #[arg(required = true)]
        words: Vec<String>,
        /// Look only in this chat, locked or not.
        #[arg(long)]
        chat: Option<String>,
        #[arg(long, default_value_t = 30)]
        limit: u32,
    },
    /// List the members of a conversation.
    Members { conversation: String },
    /// Show the safety number of a 1:1 chat.
    Safety { conversation: String },
    // ---- linked devices ----
    /// On a new device (an empty data directory): make a link code for one of
    /// your devices to approve, then run `link-wait`.
    LinkCode {
        /// What the other devices will call this one.
        name: String,
    },
    /// On the new device: wait (up to 10 minutes) until the link is approved.
    LinkWait,
    /// On a device you have: approve a new one from its link code, or Claude
    /// on a computer from the code `messenger mcp connect` shows.
    Approve {
        code: String,
        /// Without the messages from before.
        #[arg(long)]
        fresh: bool,
        /// Claude's code only: a chat it may see. Once for each.
        #[arg(long = "chat")]
        chats: Vec<String>,
        /// Claude's code only: it may read, and not write.
        #[arg(long)]
        read_only: bool,
    },
    /// Where Claude is connected to this account, and what it may see there.
    Connectors,
    /// Change which chats Claude may see on one of those computers, and
    /// whether it may write.
    SetConnector {
        /// Its name, or its id (or a prefix).
        connector: String,
        /// A chat it may see, once for each. All others are taken away.
        #[arg(long = "chat")]
        chats: Vec<String>,
        /// It may read, and not write.
        #[arg(long)]
        read_only: bool,
        /// New ones without the messages from before.
        #[arg(long)]
        fresh: bool,
    },
    /// End one of those connections.
    RemoveConnector { connector: String },
    /// This account's devices.
    Devices,
    /// Remove one of your devices (by id or id prefix) from every chat.
    RemoveDevice { device: String },
    /// Replace the account key with the recovery key, signing out every
    /// other device. Contacts see a new safety number.
    ResetIdentity { recovery_key: String },
    // ---- chat actions (on this account's devices only) ----
    /// Pin a chat to the top (at most 5), or unpin it.
    Pin { conversation: String, state: Toggle },
    /// Archive a chat, or bring it back.
    Archive { conversation: String, state: Toggle },
    /// Mute a chat: for 8h, 1w or always; `off` unmutes.
    Mute { conversation: String, r#for: String },
    /// Set what a group notifies for: everything, or only mentions and replies.
    Notify { conversation: String, about: About },
    /// Count a word as a mention of you, or stop.
    Keyword { word: String, state: Toggle },
    /// The words that count as a mention of you.
    Keywords,
    /// Lock a chat behind the device's own unlock, or unlock it.
    Lock { conversation: String, state: Toggle },
    /// Show a chat as unread until it's opened.
    Unread { conversation: String },
    /// Block someone, or unblock them.
    Block { username: String, state: Toggle },
    /// The people you've blocked.
    Blocked,
    /// Clear a chat's messages from this device.
    Clear { conversation: String },
    /// Delete a chat (leaving it if it's still going).
    DeleteChat { conversation: String },
    /// Turn vanish mode on or off in a 1:1 chat.
    Vanish { conversation: String, state: Toggle },
    /// Forward a message to other chats.
    Forward { conversation: String, message: String, to: Vec<String> },
    /// Start a 1:1 chat again after this device fell behind in it.
    StartOver { conversation: String },
    /// The chat's state right now, to compare with everyone in it.
    Check { conversation: String },
    /// Take calls on this device, or stop. The CLI can place, answer and end
    /// calls, but has no sound or picture.
    TakeCalls { on: Toggle },
    /// Call someone, or start a call in a group.
    Call {
        conversation: String,
        #[arg(long)]
        video: bool,
    },
    /// Calls going on, and who's in the ones this device is in.
    Calls,
    /// Answer the call that's ringing, or join the one in a group.
    Answer,
    /// Hang up, or decline the call that's ringing.
    HangUp,
    /// On a call, say whether your microphone is off and your camera on, as an
    /// app would. Nothing is sent: it only shows on the others' screens.
    Sending {
        #[arg(long)]
        muted: bool,
        #[arg(long)]
        camera: bool,
    },
    /// Keep syncing and print new messages as they arrive.
    Watch,
    /// Let Claude read and write in the chats you pick for it: Claude Code and
    /// Claude Desktop run this. It has a folder of its own, not --data.
    Mcp(connector::Args),
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Toggle {
    On,
    Off,
}

/// Something a group can leave to its admins.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Doing {
    /// Adding people.
    Add,
    /// Changing its name, colour, picture, pins and description.
    Edit,
    /// Writing in it. Left to admins, the others can still react, vote and
    /// answer in threads.
    Post,
    /// Mentioning @everyone.
    MentionEveryone,
    /// Starting calls.
    StartCalls,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Whom {
    Everyone,
    Admins,
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum About {
    All,
    Mentions,
}

impl Toggle {
    fn on(self) -> bool {
        matches!(self, Toggle::On)
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    if let Command::Mcp(args) = cli.command {
        return connector::run(args);
    }
    let client = Client::open(&cli.data, &cli.server).context("opening the data directory")?;
    match cli.command {
        Command::Register { username, invite } => {
            let registration = client.register_with_invite(&username, invite.as_deref())?;
            client.confirm_recovery_key_saved()?;
            println!("Registered as {} (account {})", registration.account.username, registration.account.account_id);
            println!("Recovery key (write it down; it is shown only once):");
            println!("  {}", registration.recovery_key);
        }
        Command::Recover { username, recovery_key } => {
            let account = client.recover(&username, &recovery_key)?;
            println!("Recovered {} onto this device. Contacts will see a new safety number.", account.username);
        }
        Command::Whoami => match client.account()? {
            Some(a) => println!("{} (account {}) on {}", a.username, a.account_id, a.server_url),
            None => println!("Not registered. Run: messenger register <username>"),
        },
        Command::Invite => {
            let invite = client.create_invite()?;
            let day = 24 * 3600 * 1000;
            let days = (invite.expires_at_ms.saturating_sub(now_ms() as u64) + day / 2) / day;
            println!("{}", invite.code);
            println!("It works once, for the next {days} days.");
        }
        Command::NewRecoveryKey => {
            let key = client.new_recovery_key()?;
            client.confirm_recovery_key_saved()?;
            println!("New recovery key (write it down; the old one no longer works):");
            println!("  {key}");
        }
        Command::Backup { action } => {
            match action {
                Some(BackupAction::On { recovery_key }) => client.turn_on_backup(recovery_key.as_deref())?,
                Some(BackupAction::Off) => client.turn_off_backup()?,
                Some(BackupAction::Now) => client.back_up_now()?,
                None => {}
            }
            let status = client.backup_status()?;
            match (status.restoring, status.on) {
                (true, _) => println!("There's a backup to bring back; it's tried again while syncing."),
                (_, true) => println!("On. {} bytes on the server.", status.size),
                _ => println!("Off."),
            }
            if let Some(trouble) = status.trouble {
                println!("Trouble: {trouble:?}");
            }
        }
        Command::DeleteAccount { confirm } => {
            let account = client.account()?.context("no account on this device")?;
            if confirm.trim().to_lowercase() != account.username {
                bail!("--confirm must be your username ({})", account.username);
            }
            client.delete_account()?;
            println!("Deleted {}. This device is empty now.", account.username);
        }
        Command::SignOut => {
            client.remove_from_device()?;
            println!("Signed out. Use `messenger recover` with your recovery key to sign in again.");
        }
        Command::Wipe => {
            client.wipe_this_device()?;
            println!("Erased this device. Use `messenger recover` with your recovery key to sign in again.");
        }
        Command::Privacy { read_receipts, typing, link_previews } => {
            let mut settings = client.privacy_settings()?;
            if let Some(t) = read_receipts {
                settings.read_receipts = t.on();
            }
            if let Some(t) = typing {
                settings.typing_indicators = t.on();
            }
            client.set_privacy_settings(settings)?;
            if let Some(t) = link_previews {
                client.set_link_previews(t.on())?;
            }
            let PrivacySettings { read_receipts, typing_indicators } = settings;
            let word = |on: bool| if on { "on" } else { "off" };
            println!(
                "read receipts: {}, typing indicators: {}, link previews: {}",
                word(read_receipts),
                word(typing_indicators),
                word(client.link_previews()?)
            );
        }
        Command::Chat { username } => {
            let id = client.start_direct_chat(&username)?;
            println!("{id}");
        }
        Command::Group { title, members, colour } => {
            let id = client.create_group(&title, &members, &colour)?;
            println!("{id}");
        }
        Command::Rename { conversation, title } => {
            let id = resolve(&client, &conversation)?;
            client.rename_group(&id, &title)?;
        }
        Command::GroupLook { conversation, avatar, icon, photo, initials, colour } => {
            let id = resolve(&client, &conversation)?;
            let now = client.conversation(&id)?;
            let picture = match (avatar, icon, photo) {
                (Some(name), ..) => NewGroupPicture::Avatar(name),
                (_, Some(name), _) => NewGroupPicture::Icon(name),
                (.., Some(path)) => NewGroupPicture::Photo(path),
                _ if initials => NewGroupPicture::Initials,
                _ if colour.is_some() => NewGroupPicture::Same,
                _ => {
                    let picture = match now.picture {
                        Some(GroupPicture::Avatar(name)) => format!("avatar {name}"),
                        Some(GroupPicture::Icon(name)) => format!("icon {name}"),
                        Some(GroupPicture::Photo(_)) => {
                            format!("photo {}", client.group_photo(&id)?.unwrap_or_default())
                        }
                        None => "initials".into(),
                    };
                    println!("{} · {picture}", if now.colour.is_empty() { "no colour" } else { &now.colour });
                    return Ok(());
                }
            };
            client.set_group_look(&id, &colour.unwrap_or(now.colour), picture)?;
        }
        Command::Add { conversation, members } => {
            let id = resolve(&client, &conversation)?;
            client.add_members(&id, &members)?;
            println!("Adding {}", members.join(", "));
        }
        Command::Remove { conversation, member } => {
            let id = resolve(&client, &conversation)?;
            client.remove_member(&id, &member)?;
            println!("Removing {member}");
        }
        Command::Rules { conversation } => {
            let id = resolve(&client, &conversation)?;
            print_rules(&client.chat_rules(&id)?);
        }
        Command::Admin { conversation, member, state } => {
            let id = resolve(&client, &conversation)?;
            client.set_admin(&id, &member, state.on())?;
            println!("{} {member} an admin", if state.on() { "Making" } else { "No longer making" });
        }
        Command::Allow { conversation, what, who } => {
            let id = resolve(&client, &conversation)?;
            let what = match what {
                Doing::Add => Permission::Add,
                Doing::Edit => Permission::Edit,
                Doing::Post => Permission::Post,
                Doing::MentionEveryone => Permission::MentionEveryone,
                Doing::StartCalls => Permission::StartCalls,
            };
            client.set_permission(&id, what, matches!(who, Whom::Admins))?;
        }
        Command::Quiet { conversation, state } => {
            client.set_quiet(&resolve(&client, &conversation)?, state.on())?;
        }
        Command::QuietCalls { conversation, state } => {
            client.set_quiet_calls(&resolve(&client, &conversation)?, state.on())?;
        }
        Command::Timer { conversation, after } => {
            let after_ms = if after == "off" { 0 } else { span_ms(&after)? };
            client.set_message_timer(&resolve(&client, &conversation)?, u32::try_from(after_ms / 1000)?)?;
        }
        Command::Describe { conversation, text } => {
            client.set_description(&resolve(&client, &conversation)?, &text)?;
        }
        Command::PinMessage { conversation, message } => {
            let id = resolve(&client, &conversation)?;
            client.pin_message(&id, &resolve_message(&client, &id, &message)?)?;
        }
        Command::UnpinMessage { conversation, message } => {
            let id = resolve(&client, &conversation)?;
            // One from before we came isn't among the messages.
            let pinned = client.pinned_messages(&id)?.into_iter().map(|p| p.message_id).collect();
            client.unpin_message(&id, &the_one(pinned, &message, "pinned message", "pins <chat>")?)?;
        }
        Command::Pins { conversation } => {
            let pinned = client.pinned_messages(&resolve(&client, &conversation)?)?;
            if pinned.is_empty() {
                println!("Nothing is pinned.");
            }
            for pin in pinned {
                print_pin(&pin);
            }
        }
        Command::Leave { conversation } => {
            let id = resolve(&client, &conversation)?;
            if client.only_admin_in()?.contains(&id) {
                println!("You're its only admin. Everyone may change it from now on.");
            }
            client.leave_conversation(&id)?;
            println!("Leaving; the others see it once one of them is online.");
        }
        Command::Typing { conversation, state } => {
            let id = resolve(&client, &conversation)?;
            client.set_typing(&id, state.on())?;
        }
        Command::ShareLocation { conversation, minutes } => {
            let id = resolve(&client, &conversation)?;
            let until = minutes.map(|m| now_ms() + i64::from(m) * 60_000);
            client.start_sharing_location(&id, until)?;
            println!("Sharing your location. Send positions with `messenger locate <lat> <lon>`.");
        }
        Command::StopLocation { conversation } => {
            let id = resolve(&client, &conversation)?;
            client.stop_sharing_location(&id)?;
            println!("Stopped sharing your location.");
        }
        Command::Locate { latitude, longitude, accuracy, battery } => {
            let fix = LocationFix {
                latitude,
                longitude,
                accuracy_m: accuracy,
                measured_at_ms: now_ms(),
                speed_mps: None,
                course_deg: None,
                battery_percent: battery,
            };
            let sent = client.update_location(fix)?;
            client.sync(0).ok();
            println!("Sent to {sent} conversation(s).");
        }
        Command::Locations => {
            for share in client.location_shares()? {
                let until = share.until_ms.map(|u| format!(" for {} more min", (u - now_ms()).max(0) / 60_000));
                println!("you → {}{}", share.title, until.unwrap_or_default());
            }
            for l in client.shared_locations()? {
                let age = (now_ms() - l.measured_at_ms).max(0) / 1000;
                println!(
                    "{}: {:.5}, {:.5} (±{:.0} m, {age} s ago{})",
                    l.username,
                    l.latitude,
                    l.longitude,
                    l.accuracy_m,
                    l.battery_percent.map(|b| format!(", battery {b}%")).unwrap_or_default()
                );
            }
        }
        Command::PushInfo => {
            let info = client.push_info()?;
            println!("APNs: {}", if info.apns { "on" } else { "off" });
            println!("VAPID public key: {}", URL_SAFE_NO_PAD.encode(&info.vapid_public_key));
            match client.push_target()? {
                Some(PushTarget::Apns { sandbox, .. } | PushTarget::ApnsVoip { sandbox, .. }) => {
                    println!("This device: APNs{}", if sandbox { " (sandbox)" } else { "" })
                }
                Some(PushTarget::Webpush { endpoint, .. }) => println!("This device: Web Push to {endpoint}"),
                None => println!("This device: no pushes"),
            }
        }
        Command::Push { webpush, p256dh, auth, apns, sandbox } => {
            let target = match (webpush, apns) {
                (Some(endpoint), None) => PushTarget::Webpush {
                    endpoint,
                    p256dh: URL_SAFE_NO_PAD.decode(p256dh.unwrap_or_default()).context("--p256dh isn't base64url")?,
                    auth: URL_SAFE_NO_PAD.decode(auth.unwrap_or_default()).context("--auth isn't base64url")?,
                },
                (None, Some(token)) => {
                    PushTarget::Apns { token: hex::decode(token.trim()).context("--apns isn't hex")?, sandbox }
                }
                _ => bail!("give either --webpush (with --p256dh and --auth) or --apns"),
            };
            client.set_push_target(target)?;
            client.sync(0).ok();
            println!("Pushes on.");
        }
        Command::PushOff => {
            client.clear_push_target()?;
            client.sync(0).ok();
            println!("Pushes off.");
        }
        Command::Profile { avatar, ink, name, pronouns, title, time_zone } => {
            let current = client.profile()?.unwrap_or_default();
            if avatar.is_some() || ink.is_some() {
                client.set_profile(&avatar.unwrap_or(current.avatar), &ink.unwrap_or(current.ink))?;
            }
            if name.is_some() || pronouns.is_some() || title.is_some() {
                client.set_about(
                    &name.unwrap_or(current.name),
                    &pronouns.unwrap_or(current.pronouns),
                    &title.unwrap_or(current.title),
                )?;
            }
            if let Some(zone) = time_zone {
                client.share_time_zone(Some(zone.as_str()).filter(|z| !z.is_empty()))?;
            }
            println!("{}", describe(&client.profile()?.unwrap_or_default()));
        }
        Command::Status { emoji, text, r#for } => {
            let until_ms = r#for.map(|span| from_now(&span)).transpose()?;
            let (emoji, text) = (emoji.unwrap_or_default(), text.unwrap_or_default());
            client.set_status(Some(&messenger_core::Status { emoji, text, until_ms }))?;
            println!("{}", describe(&client.profile()?.unwrap_or_default()));
        }
        Command::Profiles => {
            client.sync(0)?;
            for p in client.profiles()? {
                println!("{} (@{}): {}", p.shown, p.username, describe(&p.profile));
            }
        }
        Command::Notifications => {
            client.sync(0)?;
            for n in client.take_notifications(100)? {
                let thread = if n.thread_root.is_some() { " (in a thread)" } else { "" };
                if n.is_group {
                    println!("{} · {}{thread}: {}", n.title, n.sender_name, n.text);
                } else {
                    println!("{}{thread}: {}", n.title, n.text);
                }
            }
        }
        Command::Send { conversation, text, reply_to, thread, also_in_chat, silent, after } => {
            let id = resolve(&client, &conversation)?;
            let in_thread = thread.is_some();
            let answers = thread.or(reply_to).map(|m| resolve_message(&client, &id, &m)).transpose()?;
            let at_ms = after.map(|span| from_now(&span)).transpose()?;
            let how = SendOptions { reply_to: answers.as_deref(), in_thread, also_in_chat, silent, at_ms };
            let preview = preview_for(&client, &text)?;
            let message = client.send_with_preview(&id, &text, &how, preview)?;
            client.sync(0).ok();
            println!("{message}");
        }
        Command::Later { chat } => {
            client.sync(0).ok();
            let chat = chat.map(|c| resolve(&client, &c)).transpose()?;
            let waiting = client.later_messages(chat.as_deref())?;
            if waiting.is_empty() {
                println!("Nothing is waiting.");
            }
            for m in waiting {
                print_later(&client, &m)?;
            }
        }
        Command::ChangeLater { message, text, after } => {
            let id = resolve_later(&client, &message)?;
            let at_ms = after.map(|span| from_now(&span)).transpose()?;
            client.change_later(&id, text.as_deref(), at_ms)?;
        }
        Command::SendNow { message } => {
            client.send_later_now(&resolve_later(&client, &message)?)?;
            client.sync(0).ok();
        }
        Command::CancelLater { message } => client.cancel_later(&resolve_later(&client, &message)?)?,
        Command::Save { conversation, message, remind_in } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            let at_ms = remind_in.map(|span| from_now(&span)).transpose()?;
            client.save_message(&id, &message, at_ms)?;
        }
        Command::Saved { chat } => {
            client.sync(0).ok();
            let chat = chat.map(|c| resolve(&client, &c)).transpose()?;
            let saved = client.saved_messages(chat.as_deref())?;
            if saved.is_empty() {
                println!("Nothing is saved.");
            }
            for s in saved {
                print_saved(&client, &s)?;
            }
        }
        Command::Unsave { message } => client.unsave_message(&resolve_saved(&client, &message)?)?,
        Command::Draft { conversation, text, thread } => {
            let id = resolve(&client, &conversation)?;
            let thread = thread.map(|t| resolve_message(&client, &id, &t)).transpose()?;
            match text {
                Some(text) => client.set_draft(&id, thread.as_deref(), &text, None)?,
                None => {
                    if let Some(draft) = client.draft(&id, thread.as_deref())? {
                        println!("{}", draft.text);
                    }
                }
            }
        }
        Command::Poll { conversation, question, answers, multiple, thread } => {
            let id = resolve(&client, &conversation)?;
            let root = thread.map(|t| resolve_message(&client, &id, &t)).transpose()?;
            let how = root.as_deref().map(SendOptions::in_thread).unwrap_or_default();
            let message = client.send_poll(&id, &question, &answers, multiple, &how)?;
            client.sync(0).ok();
            println!("{message}");
        }
        Command::Vote { conversation, message, answers } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            if answers.contains(&0) {
                bail!("answers are numbered from 1");
            }
            let choices: Vec<u32> = answers.iter().map(|a| a - 1).collect();
            client.vote(&id, &message, &choices)?;
            client.sync(0).ok();
        }
        Command::ClosePoll { conversation, message } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            client.close_poll(&id, &message)?;
            client.sync(0).ok();
        }
        Command::Expense { conversation, what, amount, currency, by, for_whom, refund, change } => {
            let id = resolve(&client, &conversation)?;
            let me = client.account()?.map(|a| a.username).unwrap_or_default();
            let amount = parse_money(&amount, &currency).context("that isn't an amount")?;
            let everyone =
                || -> Result<Vec<String>> { Ok(client.members(&id)?.into_iter().map(|m| m.username).collect()) };
            let for_whom = if for_whom.is_empty() { everyone()? } else { for_whom };
            let expense = NewExpense {
                what,
                currency,
                amount,
                paid: vec![ExpensePart { username: by.unwrap_or(me), amount }],
                split: ExpenseSplit {
                    kind: SplitKind::Equal,
                    parts: for_whom.into_iter().map(|username| ExpensePart { username, amount: 0 }).collect(),
                },
                day_ms: now_ms(),
                refund,
                ..Default::default()
            };
            match change {
                Some(message) => {
                    client.change_expense(&id, &resolve_message(&client, &id, &message)?, Some(&expense))?
                }
                None => println!("{}", client.add_expense(&id, &expense)?),
            }
            client.sync(0).ok();
        }
        Command::DeleteExpense { conversation, message, restore } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            if restore {
                client.restore_expense(&id, &message)?;
            } else {
                client.change_expense(&id, &message, None)?;
            }
            client.sync(0).ok();
        }
        Command::Paid { conversation, username, amount, currency, received } => {
            let id = resolve(&client, &conversation)?;
            let amount = parse_money(&amount, &currency).context("that isn't an amount")?;
            println!("{}", client.record_payment(&id, &username, !received, &currency, amount)?);
            client.sync(0).ok();
        }
        Command::Arrived { conversation, message, no, undo } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            if undo {
                client.take_back_payment(&id, &message)?;
            } else {
                client.confirm_payment(&id, &message, !no)?;
            }
            client.sync(0).ok();
        }
        Command::Upi { conversation, upi } => {
            client.share_upi(&resolve(&client, &conversation)?, &upi)?;
            client.sync(0).ok();
        }
        Command::Expenses { conversation: Some(conversation) } => {
            let id = resolve(&client, &conversation)?;
            let list = client.expenses(&id)?;
            for b in &list.balances {
                let (does, amount) = owed(&b.currency, b.amount);
                println!("{} {does} {amount}", b.username);
            }
            if list.balances.is_empty() {
                println!("All settled up.");
            }
            for t in &list.plan {
                println!("  {} → {}  {}", t.from, t.to, money_text(&t.currency, t.amount));
            }
            for entry in &list.entries {
                if let Some(e) = &entry.money.expense {
                    let gone = if e.deleted { " (deleted)" } else { "" };
                    println!("{}  {}: {}{gone}", &e.id[..8], e.what, money_text(&e.currency, e.amount));
                }
                if let Some(p) = &entry.money.payment {
                    let amount = money_text(&p.currency, p.amount);
                    println!("{}  {} paid {} {amount} ({:?})", &p.id[..8], p.from, p.to, p.state);
                }
            }
            if list.may_lack {
                println!("Some may be missing here.");
            }
            for name in &list.doubts {
                println!("{name} has other balances.");
            }
        }
        Command::Expenses { conversation: None } => {
            let home = client.expense_home()?;
            for person in &home.people {
                for a in &person.amounts {
                    let (_, amount) = owed(&a.currency, a.amount);
                    println!(
                        "{} {} {amount}",
                        person.username,
                        if a.amount > 0 { "owes you" } else { "gets from you" }
                    );
                }
            }
            if home.people.is_empty() {
                println!("All settled up.");
            }
            if home.some_locked {
                println!("There are more in a locked chat.");
            }
        }
        Command::SendFile { conversation, files, caption, thread, also_in_chat, silent } => {
            let id = resolve(&client, &conversation)?;
            let root = thread.map(|t| resolve_message(&client, &id, &t)).transpose()?;
            let mut attachments = Vec::new();
            for path in &files {
                attachments.push(attachment_for(&cli.data, path)?);
            }
            let (reply_to, in_thread) = (root.as_deref(), root.is_some());
            let how = SendOptions { reply_to, in_thread, also_in_chat, silent, at_ms: None };
            let message = client.send_media(&id, &caption, attachments, &how)?;
            client.send_pending()?;
            client.sync(0).ok();
            println!("{message}");
        }
        Command::Download { conversation, message, position, to } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            let path = client.download_attachment(&id, &message, position)?;
            match to {
                Some(dest) => {
                    std::fs::copy(&path, &dest).with_context(|| format!("copying to {}", dest.display()))?;
                    println!("{}", dest.display());
                }
                None => println!("{path}"),
            }
        }
        Command::React { conversation, message, emoji } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            client.react(&id, &message, emoji.as_deref())?;
            client.sync(0).ok();
        }
        Command::Edit { conversation, message, text } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            client.edit_message(&id, &message, &text)?;
            client.sync(0).ok();
        }
        Command::Delete { conversation, message } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            client.delete_message(&id, &message)?;
            client.sync(0).ok();
        }
        Command::Sync { wait } => {
            let report = client.sync(wait.saturating_mul(1000))?;
            if report.unsent_media > 0 {
                client.send_pending()?;
            }
            println!(
                "{} new message(s), {} new conversation(s), {} waiting to send, {} with files to upload",
                report.new_messages,
                report.joined_conversations.len(),
                report.pending_outbox,
                report.unsent_media
            );
        }
        Command::List => {
            for c in client.conversations()? {
                print_conversation(&c);
            }
        }
        Command::Show { conversation, limit } => {
            let id = resolve(&client, &conversation)?;
            for m in client.messages(&id, limit)? {
                print_message(&m);
            }
            client.mark_read(&id)?;
        }
        Command::Thread { conversation, message, limit } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            let thread = client.thread_messages(&id, &message, limit)?;
            for (i, m) in thread.iter().enumerate() {
                if i == 1 {
                    println!("          ── {} repl{}", thread.len() - 1, if thread.len() == 2 { "y" } else { "ies" });
                }
                print_message(m);
            }
            if let Some(first) = thread.first() {
                client.mark_thread_read(&id, &first.id)?;
            }
        }
        Command::Search { words, chat, limit } => {
            let chat = chat.map(|c| resolve(&client, &c)).transpose()?;
            let page = client.search(&words.join(" "), chat.as_deref(), None, limit)?;
            let titles: std::collections::HashMap<String, String> =
                client.conversations()?.into_iter().map(|c| (c.id, c.title)).collect();
            for hit in &page.hits {
                let title = titles.get(&hit.conversation_id).map_or("", String::as_str);
                let thread = if hit.thread_root.is_some() { " (in a thread)" } else { "" };
                let text: String = hit.text.iter().map(|run| run.text.as_str()).collect();
                println!("{}  {title}{thread}  {}: {text}", &hit.message_id[..8], hit.sender);
            }
            match (&page.note, page.hits.is_empty(), page.next.is_some()) {
                (Some(note), ..) => println!("{note}"),
                (_, true, _) => println!("Nothing found."),
                (_, _, true) => println!("There's more: raise --limit."),
                _ => {}
            }
        }
        Command::Members { conversation } => {
            let id = resolve(&client, &conversation)?;
            for m in client.members(&id)? {
                let about = [
                    (m.is_me, " (you)"),
                    (m.is_admin, " · admin"),
                    (m.other_keys, " · other keys here than in your chat with them"),
                ];
                let about: String = about.iter().filter(|(so, _)| *so).map(|(_, what)| *what).collect();
                println!("{}{about}", m.username);
            }
        }
        Command::Safety { conversation } => {
            let id = resolve(&client, &conversation)?;
            let number = client.safety_number(&id)?;
            println!("{}", number.digits);
        }
        Command::LinkCode { name } => {
            println!("{}", client.begin_link(&name)?);
            println!("Approve it on one of your devices (messenger approve <code>), then run: messenger link-wait");
        }
        Command::LinkWait => {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
            loop {
                if client.finish_link()? {
                    let account = client.account()?.context("linked, but no account")?;
                    println!("Linked as {} (account {})", account.username, account.account_id);
                    break;
                }
                if std::time::Instant::now() > deadline {
                    bail!("the link wasn't approved within 10 minutes; make a new code");
                }
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        }
        Command::Approve { code, fresh, chats, read_only } if is_connector_code(&code) => {
            if chats.is_empty() {
                bail!("say which chats Claude may see: --chat <chat>, once for each");
            }
            let name = client.connector_request(&code)?.name;
            let chats = resolve_all(&client, &chats)?;
            client.approve_connector(&code, &chats, !read_only, !fresh)?;
            // It says how to bring it into the chats once it has the answer.
            for _ in 0..10 {
                client.sync(1_000)?;
                if client.connectors()?.iter().any(|c| c.name == name && c.connected) {
                    break;
                }
            }
            client.sync(0)?;
            println!("{name:?} may see {} from now on.", count(chats.len(), "chat"));
        }
        Command::Approve { chats, read_only, .. } if !chats.is_empty() || read_only => {
            bail!("--chat and --read-only are for Claude's codes; a linked device has everything")
        }
        Command::Connectors => {
            let connectors = client.connectors()?;
            if connectors.is_empty() {
                println!("Claude isn't connected anywhere.");
            }
            for c in connectors {
                let may = if c.may_send { "reads and writes" } else { "reads only" };
                let waiting = if c.connected { "" } else { "  (not heard from yet)" };
                println!("{}  {}  {may}{waiting}", &c.id[..12.min(c.id.len())], c.name);
                for chat in &c.chats {
                    let title = client.conversation(chat).map(|c| c.title);
                    println!("    {}", title.unwrap_or_else(|_| "(a chat this device isn't in)".into()));
                }
            }
        }
        Command::SetConnector { connector, chats, read_only, fresh } => {
            let id = resolve_connector(&client, &connector)?;
            let chats = resolve_all(&client, &chats)?;
            client.set_connector(&id, &chats, !read_only, !fresh)?;
            client.sync(0)?;
            println!("It may see {} from now on.", count(chats.len(), "chat"));
        }
        Command::RemoveConnector { connector } => {
            client.remove_connector(&resolve_connector(&client, &connector)?)?;
            client.sync(0)?;
            println!("Ended. What it had is erased there as soon as that computer is online.");
        }
        Command::Approve { code, fresh, .. } => {
            let name = client.link_request_name(&code)?;
            client.approve_link(&code, !fresh)?;
            println!("Approved {name:?}{}.", if fresh { ", starting fresh" } else { ", with the chats' history" });
        }
        Command::Devices => {
            for d in client.devices()? {
                let seen = if d.last_seen_ms == 0 {
                    "not active yet".to_string()
                } else {
                    format!("active {}", ago(d.last_seen_ms as i64))
                };
                println!(
                    "{}  {}{}  {seen}",
                    &d.device_id[..12.min(d.device_id.len())],
                    d.name,
                    if d.this_device { " (this device)" } else { "" }
                );
            }
        }
        Command::RemoveDevice { device } => {
            let query = device.trim().to_lowercase();
            let found: Vec<_> = client.devices()?.into_iter().filter(|d| d.device_id.starts_with(&query)).collect();
            let [one] = found.as_slice() else {
                bail!("{query:?} doesn't name exactly one device (try: messenger devices)")
            };
            client.remove_device(&one.device_id)?;
            println!("Removed {:?}.", one.name);
        }
        Command::ResetIdentity { recovery_key } => {
            let account = client.reset_identity(&recovery_key)?;
            println!("New identity for {}; every other device is signed out.", account.username);
        }
        Command::Pin { conversation, state } => client.set_pinned(&resolve(&client, &conversation)?, state.on())?,
        Command::Archive { conversation, state } => {
            client.set_archived(&resolve(&client, &conversation)?, state.on())?
        }
        Command::Mute { conversation, r#for } => {
            let id = resolve(&client, &conversation)?;
            let until = match r#for.as_str() {
                "off" => None,
                "always" => Some(messenger_core::MUTED_FOREVER),
                "8h" => Some(now_ms() + 8 * 3600 * 1000),
                "1w" => Some(now_ms() + 7 * 24 * 3600 * 1000),
                other => bail!("mute for 8h, 1w or always, or off; not {other:?}"),
            };
            client.mute_conversation(&id, until)?;
        }
        Command::Notify { conversation, about } => {
            let level = match about {
                About::All => NotificationLevel::All,
                About::Mentions => NotificationLevel::ForUs,
            };
            client.set_notification_level(&resolve(&client, &conversation)?, level)?;
        }
        Command::Keyword { word, state: Toggle::On } => client.add_keyword(&word)?,
        Command::Keyword { word, state: Toggle::Off } => client.remove_keyword(&word)?,
        Command::Keywords => {
            for word in client.keywords()? {
                println!("{word}");
            }
        }
        Command::Lock { conversation, state } => client.set_locked(&resolve(&client, &conversation)?, state.on())?,
        Command::Unread { conversation } => client.mark_unread(&resolve(&client, &conversation)?)?,
        Command::Block { username, state } => client.set_blocked(&username, state.on())?,
        Command::Blocked => {
            for name in client.blocked_users()? {
                println!("{name}");
            }
        }
        Command::Clear { conversation } => client.clear_conversation(&resolve(&client, &conversation)?)?,
        Command::DeleteChat { conversation } => client.delete_conversation(&resolve(&client, &conversation)?)?,
        Command::Vanish { conversation, state } => {
            client.set_vanish_mode(&resolve(&client, &conversation)?, state.on())?
        }
        Command::Forward { conversation, message, to } => {
            let id = resolve(&client, &conversation)?;
            let message = resolve_message(&client, &id, &message)?;
            let targets = to.iter().map(|t| resolve(&client, t)).collect::<Result<Vec<_>>>()?;
            let sent = client.forward_message(&id, &message, &targets)?;
            println!("Forwarded to {} chat{}.", sent.len(), if sent.len() == 1 { "" } else { "s" });
        }
        Command::StartOver { conversation } => {
            let id = client.start_over(&resolve(&client, &conversation)?)?;
            println!("Started again: {id}");
        }
        Command::Check { conversation } => {
            let check = client.chat_check(&resolve(&client, &conversation)?)?;
            println!("{}  (version {})", check.code, check.epoch);
        }
        Command::TakeCalls { on } => client.set_calls_enabled(matches!(on, Toggle::On))?,
        Command::Call { conversation, video } => {
            let id = client.start_call(&resolve(&client, &conversation)?, video)?;
            print_call(&client, &client.call(&id)?)?;
        }
        Command::Calls => {
            client.sync(0)?;
            for call in client.calls()? {
                print_call(&client, &call)?;
            }
        }
        Command::Answer => {
            client.sync(0)?;
            let calls = client.calls()?;
            let Some(call) = calls.iter().find(|c| matches!(c.state, CallState::Ringing | CallState::Open)) else {
                bail!("no call to answer or join");
            };
            match call.state {
                CallState::Ringing => client.answer_call(&call.id)?,
                _ => client.join_call(&call.id)?,
            }
            print_call(&client, &client.call(&call.id)?)?;
        }
        Command::HangUp => {
            client.sync(0)?;
            client.end_call(&call_we_are_on(&client)?.id)?;
        }
        Command::Sending { muted, camera } => {
            client.sync(0)?;
            client.set_call_sending(&call_we_are_on(&client)?.id, muted, camera)?;
        }
        Command::Watch => watch(&client)?,
        Command::Mcp(_) => unreachable!("run above"),
    }
    Ok(())
}

/// A file to send: a copy, since the core takes the file it's given.
fn attachment_for(data: &std::path::Path, path: &std::path::Path) -> Result<NewAttachment> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let (kind, content_type) = match ext.as_str() {
        "jpg" | "jpeg" => (AttachmentKind::Photo, "image/jpeg"),
        "png" => (AttachmentKind::Photo, "image/png"),
        "heic" => (AttachmentKind::Photo, "image/heic"),
        "gif" => (AttachmentKind::Photo, "image/gif"),
        "webp" => (AttachmentKind::Photo, "image/webp"),
        "mp4" | "m4v" => (AttachmentKind::Video, "video/mp4"),
        "mov" => (AttachmentKind::Video, "video/quicktime"),
        "m4a" => (AttachmentKind::Voice, "audio/mp4"),
        "aac" => (AttachmentKind::Voice, "audio/aac"),
        "ogg" | "opus" => (AttachmentKind::Voice, "audio/ogg"),
        "pdf" => (AttachmentKind::File, "application/pdf"),
        _ => (AttachmentKind::File, "application/octet-stream"),
    };
    let copy = data.join(format!("outgoing-{}-{name}", now_ms()));
    std::fs::copy(path, &copy).with_context(|| format!("reading {}", path.display()))?;
    Ok(NewAttachment {
        path: copy.to_string_lossy().into_owned(),
        kind,
        content_type: content_type.into(),
        file_name: name,
        width: 0,
        height: 0,
        duration_ms: 0,
        thumbnail: None,
        waveform: Vec::new(),
    })
}

/// Finds a conversation by id, id prefix, title or peer username.
fn resolve(client: &Client, query: &str) -> Result<String> {
    let query = query.trim().to_lowercase();
    let conversations = client.conversations()?;
    let matches: Vec<&ConversationSummary> =
        conversations.iter().filter(|c| c.id == query || c.title.to_lowercase() == query).collect();
    let matches =
        if matches.is_empty() { conversations.iter().filter(|c| c.id.starts_with(&query)).collect() } else { matches };
    match matches.as_slice() {
        [one] => Ok(one.id.clone()),
        [] => bail!("no conversation matches {query:?} (try: messenger list)"),
        _ => bail!("{query:?} matches several conversations; use the id"),
    }
}

fn resolve_all(client: &Client, chats: &[String]) -> Result<Vec<String>> {
    chats.iter().map(|chat| resolve(client, chat)).collect()
}

fn resolve_connector(client: &Client, query: &str) -> Result<String> {
    let query = query.trim().to_lowercase();
    let mut found = client.connectors()?;
    found.retain(|c| c.id.starts_with(&query) || c.name.to_lowercase() == query);
    match found.as_slice() {
        [one] => Ok(one.id.clone()),
        [] => bail!("Claude isn't connected at {query:?} (try: messenger connectors)"),
        _ => bail!("{query:?} fits several connections; use the id"),
    }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Finds a message, in the chat or in a thread, by id or id prefix.
fn resolve_message(client: &Client, conversation: &str, query: &str) -> Result<String> {
    let query = query.trim().to_lowercase();
    let mut messages = client.messages(conversation, 10_000)?;
    let roots: Vec<String> = messages.iter().filter(|m| m.thread.is_some()).map(|m| m.id.clone()).collect();
    for root in roots {
        messages.extend(client.thread_messages(conversation, &root, 10_000)?.into_iter().skip(1));
    }
    let found: Vec<_> = messages.iter().filter(|m| m.id.starts_with(&query)).collect();
    match found.as_slice() {
        [one] => Ok(one.id.clone()),
        [] => bail!("no message id starts with {query:?}"),
        _ => bail!("{query:?} matches several messages; use more characters"),
    }
}

fn print_conversation(c: &ConversationSummary) {
    let kind = match c.kind {
        ConversationKind::Direct => "1:1".to_string(),
        ConversationKind::Group => format!("group of {}", c.member_count),
    };
    let unread = match (c.unread, c.unread_for_us) {
        (0, _) => String::new(),
        (unread, 0) => format!(" [{unread} unread]"),
        (unread, for_us) => format!(" [{unread} unread, {for_us} for you]"),
    };
    let state = if c.leaving {
        " (leaving)"
    } else if !c.active {
        " (ended)"
    } else if c.comes_back {
        " (fell behind: another of your devices lets it back in)"
    } else if c.fell_behind && c.kind == ConversationKind::Direct {
        " (fell behind: `start-over` carries on)"
    } else if c.fell_behind {
        " (fell behind: ask someone in it to remove you and add you again)"
    } else {
        ""
    };
    let waiting = match (c.later, c.later_stuck) {
        (0, _) => String::new(),
        (n, false) => format!(" [{n} for later]"),
        (n, true) => format!(" [{n} for later, needs you]"),
    };
    let last = match &c.draft {
        Some(draft) => format!("Draft: {draft}"),
        None => {
            let thread = if c.last_in_thread { "(in a thread) " } else { "" };
            format!("{thread}{}", c.last_message.as_deref().unwrap_or(""))
        }
    };
    println!("{}  {:<20} {kind}{unread}{waiting}{state}  {last}", &c.id[..8], c.title);
}

fn print_pin(pin: &PinnedMessage) {
    let text = if pin.blocked {
        "Someone you blocked".to_string()
    } else {
        format!("{}: {}", pin.sender, pin.text.replace('\n', "\n          "))
    };
    let goes = pin.disappears_at_ms.map(|at| format!(" (disappears in {})", how_long(at - now_ms())));
    let before = if pin.message.is_none() && !pin.blocked { " (not on this device)" } else { "" };
    println!("{}  {text} ({}){}{before}", &pin.message_id[..8], ago(pin.sent_at_ms), goes.unwrap_or_default());
}

fn print_rules(rules: &RulesView) {
    if !rules.description.is_empty() {
        println!("{}\n", rules.description);
    }
    if rules.admins.is_empty() {
        println!("Nobody leads it, so everyone may change it.");
    } else {
        println!("Led by {}{}.", rules.admins.join(", "), if rules.may_lead { " (you too)" } else { "" });
        let who = |only_admins| if only_admins { "only admins" } else { "everyone" };
        println!("Adding people: {}", who(rules.only_admins_add));
        println!("Changing its name, picture, pins and description: {}", who(rules.only_admins_edit));
        println!("Sending messages: {}", who(rules.only_admins_post));
        println!("Mentioning @everyone: {}", who(rules.only_admins_mention_everyone));
        println!("Starting calls: {}", who(rules.only_admins_start_calls));
        println!("Deleting what others wrote: only admins");
    }
    if rules.quiet {
        println!("It's quiet: a message wakes only the people it's for.");
    }
    if rules.quiet_calls {
        println!("Its calls ring nobody.");
    }
    if rules.disappear_after_s != 0 {
        println!("Messages disappear after {}.", timer_words(rules.disappear_after_s));
    }
    if rules.hears_nobody {
        println!("Only admins write in it, and you blocked them all, so nothing new shows here.");
    }
    if rules.needs_another_admin {
        println!("Make someone else an admin too: if you lose your phone, nobody can change it any more.");
    }
    if !rules.must_update.is_empty() || !rules.must_rejoin.is_empty() {
        println!("Before it can have rules:");
        for m in &rules.must_update {
            let what = match (m.connector, m.is_me) {
                (true, _) => "the program their Claude is connected with has to be updated",
                (_, true) => "your other devices have to be updated",
                _ => "has to update the app on every device",
            };
            println!("  {}: {what}", m.username);
        }
        for username in &rules.must_rejoin {
            println!("  {username}: has to be taken out, and added again");
        }
    }
}

fn print_later(client: &Client, m: &LaterMessage) -> Result<()> {
    let chat = client.conversation(&m.conversation_id)?.title;
    let when = match m.problem {
        None if m.send_at_ms <= now_ms() => "now".into(),
        None => format!("in {}", how_long(m.send_at_ms - now_ms())),
        Some(LaterProblem::Late) => "not sent: none of your devices was on (messenger send-now sends it)".into(),
        Some(LaterProblem::NewSafetyNumber) => {
            format!("held back: your safety number with {chat} changed (messenger send-now sends it)")
        }
        Some(LaterProblem::Blocked) => format!("can't go: you blocked {chat}"),
        Some(LaterProblem::OnlyAdmins) => "can't go: only admins can send messages there now".into(),
        Some(LaterProblem::FellBehind) => "can't go from here: this device can't follow the chat any more".into(),
        Some(LaterProblem::Ended) => "can't go: you're not in that chat any more".into(),
    };
    let thread = if m.thread_root.is_some() { " (in a thread)" } else { "" };
    let silent = if m.silent { " (without a sound)" } else { "" };
    println!("{}  {chat}, {when}{thread}{silent}: {}", &m.id[..8], m.text.replace('\n', "\n          "));
    Ok(())
}

/// Finds a waiting message by a prefix of its id, in locked chats too.
fn resolve_later(client: &Client, query: &str) -> Result<String> {
    let mut ids = Vec::new();
    for c in client.conversations()?.iter().filter(|c| c.later > 0) {
        ids.extend(client.later_messages(Some(&c.id))?.into_iter().map(|m| m.id));
    }
    the_one(ids, query, "waiting message", "later")
}

/// The same for a saved message.
fn resolve_saved(client: &Client, query: &str) -> Result<String> {
    let mut ids = Vec::new();
    for c in client.conversations()? {
        ids.extend(client.saved_messages(Some(&c.id))?.into_iter().map(|s| s.message.id));
    }
    the_one(ids, query, "saved message", "saved")
}

fn the_one(ids: Vec<String>, query: &str, what: &str, command: &str) -> Result<String> {
    let query = query.trim().to_lowercase();
    let mut found = ids.into_iter().filter(|id| id.starts_with(&query));
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one),
        (None, _) => bail!("no {what}'s id starts with {query:?} (try: messenger {command})"),
        _ => bail!("{query:?} matches more than one {what}; use more characters"),
    }
}

fn print_saved(client: &Client, s: &SavedMessage) -> Result<()> {
    let chat = client.conversation(&s.conversation_id)?.title;
    let when = match s.message.remind_at_ms {
        None => format!("saved {}", ago(s.saved_at_ms)),
        Some(at) if at <= now_ms() => format!("to remind you of, {}", ago(at)),
        Some(at) => format!("to remind you of in {}", how_long(at - now_ms())),
    };
    println!("{chat}, {when}");
    print_message(&s.message);
    Ok(())
}

/// What `watch` says when it's time for something.
fn print_reminder(r: &Reminder) {
    let what = match (r.kind, r.locked) {
        (ReminderKind::Saved, true) => "a message in a locked chat".into(),
        (ReminderKind::Saved, false) => format!("[{}] {}: {}", r.title, r.sender_name, r.text),
        (_, true) => "a message of yours didn't go out (messenger later)".into(),
        (_, false) => format!("[{}] your message didn't go out (messenger later): {}", r.title, r.text),
    };
    println!("{}  ⏰ {what}", &r.message_id[..8]);
}

fn print_message(m: &MessageView) {
    if m.system {
        println!("          · {}", m.text);
        return;
    }
    let status = match m.status {
        MessageStatus::Sending => " (sending)",
        MessageStatus::Failed => " (failed)",
        MessageStatus::Read => " ✓✓",
        _ => "",
    };
    let edited = if m.edited { " (edited)" } else { "" };
    let silent = if m.silent { " (without a sound)" } else { "" };
    let for_us = if m.for_us() { " (mentions you)" } else { "" };
    let goes = m.disappears_at_ms.map(|at| format!(" (disappears in {})", how_long(at - now_ms())));
    let goes = goes.unwrap_or_default();
    let pinned = if m.pinned { " (pinned)" } else { "" };
    let text = match &m.poll {
        _ if m.disappeared => "Message disappeared".to_string(),
        _ if m.deleted_by_admin => "Deleted by an admin".to_string(),
        _ if m.deleted => "Message deleted".to_string(),
        Some(poll) => format!("📊 {}", poll.question),
        None => m.text.clone(),
    };
    if m.also_in_chat {
        println!("          ⤷ also in the thread");
    }
    if let Some(reply) = &m.reply_to {
        println!("          ↳ {}: {}", reply.sender, reply.text);
    }
    let reactions: String = m.reactions.iter().map(|r| format!(" {}{}", r.emoji, r.count)).collect();
    let from = if m.sender.is_empty() { String::new() } else { format!("{}: ", m.sender) };
    println!("{}  {from}{text}{for_us}{pinned}{edited}{silent}{goes}{status}{reactions}", &m.id[..8]);
    if let Some(poll) = &m.poll {
        for (i, option) in poll.options.iter().enumerate() {
            let mine = if option.mine { "✓" } else { " " };
            println!(
                "         {mine}{}. {} ({}) {}",
                i + 1,
                option.text,
                option.voters.len(),
                option.voters.join(", ")
            );
        }
        let many = if poll.multiple { ", more than one answer" } else { "" };
        println!("          {} voted{many}{}", poll.voters, if poll.closed { ", closed" } else { "" });
    }
    for a in &m.attachments {
        let kind = match a.kind {
            AttachmentKind::Photo => "photo",
            AttachmentKind::Video => "video",
            AttachmentKind::Voice => "voice note",
            AttachmentKind::File => "file",
        };
        let state = match a.state {
            AttachmentState::Uploading => " (sending)".to_string(),
            AttachmentState::Ready => String::new(),
            AttachmentState::Remote => {
                format!(" (not fetched: download <chat> {} --position {})", &m.id[..8], a.position)
            }
            AttachmentState::Failed => format!(" ({})", a.error.as_deref().unwrap_or("can't fetch")),
        };
        let name = if a.file_name.is_empty() { String::new() } else { format!(" {}", a.file_name) };
        println!("          📎 {kind}{name}, {} KB{state}", a.size.div_ceil(1024));
    }
    if let Some(p) = &m.preview {
        let words: Vec<&str> =
            [&*p.site_name, &*p.title, &*p.description].into_iter().filter(|w| !w.is_empty()).collect();
        let picture = if p.width > 0 { format!(" [{}x{} picture]", p.width, p.height) } else { String::new() };
        println!("          🔗 {}{picture}", words.join(" · ").replace('\n', " "));
    }
    if let Some(thread) = &m.thread {
        let new = if thread.unread_count > 0 { format!(", {} new", thread.unread_count) } else { String::new() };
        let replies = if thread.reply_count == 1 { "reply" } else { "replies" };
        println!("          ⤷ {} {replies}{new} from {}", thread.reply_count, thread.participants.join(", "));
    }
}

/// What the first link in a message leads to, with previews on.
fn preview_for(client: &Client, text: &str) -> Result<Option<NewPreview>> {
    let Some(url) = link_to_preview(text).filter(|_| client.link_previews().unwrap_or(false)) else {
        return Ok(None);
    };
    let LinkDraft { preview, picture } = client.read_link(&url)?;
    // Only a picture that's small already goes along: making one smaller is
    // for the apps.
    Ok(preview.from_page.then_some(NewPreview {
        url: preview.url,
        title: preview.title,
        description: preview.description,
        picture,
    }))
}

fn call_we_are_on(client: &Client) -> Result<CallView> {
    let on = |c: &CallView| !matches!(c.state, CallState::Open | CallState::Elsewhere | CallState::Ended);
    client.calls()?.into_iter().find(on).context("not on a call")
}

fn print_call(client: &Client, call: &CallView) -> Result<()> {
    let title = client.conversation(&call.conversation_id)?.title;
    let kind = if call.video { "video call" } else { "call" };
    print!("{title}: {kind} from {}, {:?}", call.started_by, call.state);
    if let Some(reason) = call.end_reason {
        print!(" ({reason:?})");
    }
    if call.state == CallState::Active {
        let people: Vec<_> = call
            .media
            .iter()
            .flat_map(|m| &m.others)
            .map(|p| {
                let muted = if p.muted { " (muted)" } else { "" };
                let camera = if p.camera { " (camera on)" } else { "" };
                format!("{}{muted}{camera}", p.username)
            })
            .collect();
        print!(", with {}  check {}", people.join(", "), client.call_check(&call.id)?.code);
    }
    println!();
    Ok(())
}

fn watch(client: &Client) -> Result<()> {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for c in client.conversations()? {
        for m in client.messages(&c.id, 10_000)? {
            if m.thread.is_some() {
                seen.extend(client.thread_messages(&c.id, &m.id, 10_000)?.into_iter().map(|r| r.id));
            }
            seen.insert(m.id);
        }
    }
    eprintln!("Watching for messages (Ctrl-C to stop)…");
    let mut wait_ms = 0;
    loop {
        match client.sync(wait_ms) {
            Ok(report) => {
                if report.unsent_media > 0 {
                    if let Err(e) = client.send_pending() {
                        eprintln!("can't send files yet: {e}");
                    }
                }
                for id in &report.joined_conversations {
                    if let Ok(c) = client.conversation(id) {
                        println!("+ joined {}", c.title);
                    }
                }
                for id in &report.calls_changed {
                    print_call(client, &client.call(id)?)?;
                }
                for id in &report.typing_changed {
                    let typing = client.typing_users(id)?;
                    if let (Ok(c), false) = (client.conversation(id), typing.is_empty()) {
                        println!("[{}] {} typing…", c.title, typing.join(", "));
                    }
                }
                for c in client.conversations()? {
                    for m in client.messages(&c.id, 200)? {
                        if seen.insert(m.id.clone()) && !m.outgoing {
                            print!("[{}] ", c.title);
                            print_message(&m);
                        }
                        if m.thread.is_some() {
                            for reply in client.thread_messages(&c.id, &m.id, 200)?.into_iter().skip(1) {
                                if seen.insert(reply.id.clone()) && !reply.outgoing {
                                    print!("[{} · thread] ", c.title);
                                    print_message(&reply);
                                }
                            }
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!("sync failed: {e}; retrying in 5 s");
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        }
        // These ring without a connection too.
        let reminders = client.reminders_to_show(&[], true, 20)?;
        reminders.show.iter().for_each(print_reminder);
        // Back in time for the next one.
        let next = reminders.next_at_ms.map_or(i64::MAX, |at| at - now_ms());
        wait_ms = next.clamp(1, 25_000) as u32;
    }
}

/// "just now", "5 min ago", "3 h ago", "2 days ago".
fn ago(at_ms: i64) -> String {
    let minutes = (now_ms() - at_ms).max(0) / 60_000;
    match minutes {
        0 => "just now".into(),
        1..=59 => format!("{minutes} min ago"),
        60..=2879 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A profile in one line, without what it doesn't say.
fn describe(p: &messenger_core::Profile) -> String {
    let status = p.status.as_ref().map(|s| {
        let until = s.until_ms.map(|at| format!(" for another {} min", (at - now_ms()) / 60_000 + 1));
        format!("{} {}{}", s.emoji, s.text, until.unwrap_or_default()).trim().to_string()
    });
    let said = [
        ("avatar", or_default(&p.avatar)),
        ("ink", or_default(&p.ink)),
        ("name", &p.name),
        ("pronouns", &p.pronouns),
        ("title", &p.title),
        ("time zone", &p.time_zone),
        ("status", status.as_deref().unwrap_or_default()),
    ];
    said.iter().filter(|(_, v)| !v.is_empty()).map(|(what, v)| format!("{what} {v}")).collect::<Vec<_>>().join(", ")
}

/// "45s", "30m", "4h", "3d" or "1w", in milliseconds.
fn span_ms(span: &str) -> Result<i64> {
    let unit = match span.chars().last() {
        Some('s') => 1000,
        Some('m') => 60_000,
        Some('h') => 3_600_000,
        Some('d') => 86_400_000,
        Some('w') => 7 * 86_400_000,
        _ => bail!("write how long as 30m, 4h or 3d, not {span:?}"),
    };
    let count: i64 = span[..span.len() - 1].parse().with_context(|| format!("{span:?} isn't a time"))?;
    Ok(count.clamp(1, 3650) * unit)
}

/// That long from now.
fn from_now(span: &str) -> Result<i64> {
    Ok(now_ms() + span_ms(span)?)
}

/// "1 min", "3 h 20 min", "2 days 4 h".
fn how_long(ms: i64) -> String {
    let minutes = (ms.max(0) + 59_999) / 60_000;
    let (days, hours, minutes) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    let parts = match (days, hours) {
        (0, 0) => [(minutes, "min"), (0, "")],
        (0, _) => [(hours, "h"), (minutes, "min")],
        _ => [(days, if days == 1 { "day" } else { "days" }), (hours, "h")],
    };
    let said: Vec<_> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, unit)| format!("{n} {unit}")).collect();
    said.join(" ")
}

fn or_default(name: &str) -> &str {
    if name.is_empty() {
        "(default)"
    } else {
        name
    }
}

/// What someone's balance says, and how much it is.
fn owed(currency: &str, amount: i64) -> (&'static str, String) {
    (if amount > 0 { "gets" } else { "owes" }, money_text(currency, amount.unsigned_abs()))
}
