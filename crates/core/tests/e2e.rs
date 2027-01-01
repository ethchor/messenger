//! End-to-end tests: real clients against a real server on a random port.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use messenger_core::{
    AttachmentKind, AttachmentState, Client, ConversationKind, Error, LinkPreview, LocationFix, MessageStatus,
    NewAttachment, NewPreview, PushTarget, ReportReason, SendOptions, Site,
};
use messenger_protocol::MAX_PAYLOAD_BYTES;
use messenger_server::push::{Delivery, PushConfig};
use tempfile::TempDir;

mod line;
use line::Line;

struct TestServer {
    url: String,
    /// The server's database, for what only its operator can do.
    db: std::path::PathBuf,
    /// Where the server keeps uploaded files.
    blobs: std::path::PathBuf,
    _runtime: tokio::runtime::Runtime,
    _dir: TempDir,
}

fn start_server() -> TestServer {
    start_server_with(PushConfig::default())
}

fn start_server_with(push: PushConfig) -> TestServer {
    start_server_full(push, messenger_server::blobs::BlobConfig::default())
}

fn start_server_full(push: PushConfig, blobs: messenger_server::blobs::BlobConfig) -> TestServer {
    // Every test client connects from one address, and some tests sign up
    // more people than a network may at once; the limits have tests of their own.
    start_server_as(ServerSettings { push, blobs, ..ServerSettings::default() })
}

#[derive(Default)]
struct ServerSettings {
    push: PushConfig,
    blobs: messenger_server::blobs::BlobConfig,
    rate_limits: bool,
    invite_only: bool,
    reports_to: Option<String>,
}

fn start_server_as(settings: ServerSettings) -> TestServer {
    let ServerSettings { push, blobs, rate_limits, invite_only, reports_to } = settings;
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let config = messenger_server::Config {
        db_path: dir.path().join("server.db"),
        retention: Duration::from_secs(3600),
        push,
        blobs,
        rate_limits,
        invite_only,
        calls: None,
        operator: None,
        reports_to,
        apps: Default::default(),
    };
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    runtime.spawn(messenger_server::serve(listener, config, std::future::pending()));
    TestServer { url, db: dir.path().join("server.db"), blobs: dir.path().join("blobs"), _runtime: runtime, _dir: dir }
}

struct Devices {
    server: TestServer,
    dir: TempDir,
}

impl Devices {
    fn new() -> Self {
        Self { server: start_server(), dir: tempfile::tempdir().unwrap() }
    }

    fn with_push(push: PushConfig) -> Self {
        Self { server: start_server_with(push), dir: tempfile::tempdir().unwrap() }
    }

    fn open(&self, name: &str) -> Client {
        Client::open(self.dir.path().join(name), &self.server.url).unwrap()
    }

    fn register(&self, name: &str) -> Client {
        let client = self.open(name);
        client.register(name).unwrap();
        client
    }
}

/// Syncs every client a few times so all queued work and replies settle.
fn settle(clients: &[&Client]) {
    for _ in 0..4 {
        for client in clients {
            client.sync(0).unwrap();
        }
    }
}

fn texts(client: &Client, conversation: &str) -> Vec<String> {
    client
        .messages(conversation, 500)
        .unwrap()
        .into_iter()
        .filter(|m| !m.system)
        .map(|m| if m.deleted { "<deleted>".to_string() } else { m.text })
        .collect()
}

fn only_conversation(client: &Client) -> String {
    let conversations = client.conversations().unwrap();
    assert_eq!(conversations.len(), 1, "expected exactly one conversation");
    conversations[0].id.clone()
}

fn member_names(client: &Client, conversation: &str) -> Vec<String> {
    let mut names: Vec<String> = client.members(conversation).unwrap().into_iter().map(|m| m.username).collect();
    names.sort();
    names
}

#[test]
fn direct_chat_round_trip() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");

    let chat = alice.start_direct_chat("bob").unwrap();
    let hello = alice.send_text(&chat, "hi bob", None).unwrap();
    let report = bob.sync(0).unwrap();
    assert_eq!(report.joined_conversations, vec![chat.clone()]);
    assert_eq!(texts(&bob, &chat), vec!["hi bob"]);
    let summary = bob.conversation(&chat).unwrap();
    assert_eq!(summary.kind, ConversationKind::Direct);
    assert_eq!(summary.title, "alice");

    // Reply, react, edit, delete.
    let reply = bob.send_text(&chat, "hey alice", Some(&hello)).unwrap();
    bob.react(&chat, &hello, Some("👍")).unwrap();
    settle(&[&alice, &bob]);
    let alice_view = alice.messages(&chat, 50).unwrap();
    let hello_view = alice_view.iter().find(|m| m.id == hello).unwrap();
    assert_eq!(hello_view.status, MessageStatus::Sent);
    assert_eq!(hello_view.reactions.len(), 1);
    assert_eq!(hello_view.reactions[0].emoji, "👍");
    assert_eq!(hello_view.reactions[0].usernames, vec!["bob"]);
    let reply_view = alice_view.iter().find(|m| m.id == reply).unwrap();
    assert_eq!(reply_view.reply_to.as_ref().unwrap().text, "hi bob");

    alice.edit_message(&chat, &hello, "hi bob!").unwrap();
    bob.delete_message(&chat, &reply).unwrap();
    // Nobody can edit or delete someone else's message.
    assert!(matches!(bob.edit_message(&chat, &hello, "hacked"), Err(Error::InvalidInput(_))));
    settle(&[&alice, &bob]);
    assert_eq!(texts(&alice, &chat), vec!["hi bob!", "<deleted>"]);
    assert_eq!(texts(&bob, &chat), vec!["hi bob!", "<deleted>"]);
    assert!(bob.messages(&chat, 50).unwrap().iter().find(|m| m.id == hello).unwrap().edited);

    // Both sides compute the same safety number.
    let a = alice.safety_number(&chat).unwrap();
    let b = bob.safety_number(&chat).unwrap();
    assert_eq!(a.digits, b.digits);
    assert_eq!(a.qr_payload.len(), 60);

    // Starting the chat again returns the same conversation.
    assert_eq!(alice.start_direct_chat("bob").unwrap(), chat);
}

/// An app shows what people do before it's sent, and sends it right after.
#[test]
fn what_people_do_shows_before_it_is_sent() {
    let net = Devices::new();
    let line = Line::to(&net.server.url);
    let alice = Client::open(net.dir.path().join("alice"), &line.url).unwrap();
    alice.register("alice").unwrap();
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let status = |client: &Client, id: &str| {
        let messages = client.messages(&chat, 500).unwrap();
        messages.into_iter().find(|m| m.id == id).unwrap().status
    };
    alice.leave_sending(true);

    let ids: Vec<_> = (1..=5).map(|n| alice.send_text(&chat, &format!("{n}"), None).unwrap()).collect();
    assert_eq!(texts(&alice, &chat), ["1", "2", "3", "4", "5"]);
    assert!(ids.iter().all(|id| status(&alice, id) == MessageStatus::Sending));
    bob.sync(0).unwrap();
    assert_eq!(texts(&bob, &chat), Vec::<String>::new());
    alice.send_queued().unwrap();
    assert!(ids.iter().all(|id| status(&alice, id) == MessageStatus::Sent));
    bob.sync(0).unwrap();
    assert_eq!(texts(&bob, &chat), ["1", "2", "3", "4", "5"]);

    // The rest of what's done to messages, and vanish mode.
    alice.react(&chat, &ids[0], Some("👍")).unwrap();
    alice.edit_message(&chat, &ids[1], "two").unwrap();
    alice.delete_message(&chat, &ids[2]).unwrap();
    alice.set_vanish_mode(&chat, true).unwrap();
    assert_eq!(texts(&alice, &chat), ["1", "two", "<deleted>", "4", "5"]);
    assert!(alice.conversation(&chat).unwrap().vanish_mode);
    bob.sync(0).unwrap();
    assert_eq!(texts(&bob, &chat), ["1", "2", "3", "4", "5"]);
    assert!(!bob.conversation(&chat).unwrap().vanish_mode);
    alice.send_queued().unwrap();
    bob.sync(0).unwrap();
    assert_eq!(texts(&bob, &chat), ["1", "two", "<deleted>", "4", "5"]);
    assert!(bob.messages(&chat, 500).unwrap().iter().any(|m| m.id == ids[0] && m.reactions.len() == 1));
    assert!(bob.conversation(&chat).unwrap().vanish_mode);
    alice.set_vanish_mode(&chat, false).unwrap();
    alice.send_queued().unwrap();

    // Several at once, as when someone types fast: each once, and in order.
    std::thread::scope(|s| {
        for n in 6..=9 {
            alice.send_text(&chat, &format!("{n}"), None).unwrap();
            s.spawn(|| alice.send_queued().unwrap());
        }
    });
    settle(&[&bob]);
    let got = texts(&bob, &chat);
    assert_eq!(got[got.len() - 4..], ["6", "7", "8", "9"]);

    // Without a network it waits, also for the app to start again.
    line.cut();
    let late = alice.send_text(&chat, "late", None).unwrap();
    assert!(matches!(alice.send_queued(), Err(Error::Network(_))));
    assert_eq!(status(&alice, &late), MessageStatus::Sending);
    drop(alice);
    line.mend();
    let alice = net.open("alice");
    assert_eq!(status(&alice, &late), MessageStatus::Sending);
    alice.sync(0).unwrap();
    assert_eq!(status(&alice, &late), MessageStatus::Sent);
    bob.sync(0).unwrap();
    assert_eq!(texts(&bob, &chat).last().unwrap(), "late");
}

/// On another network, nothing waits for connections from the last one.
#[test]
fn another_network() {
    let net = Devices::new();
    let line = Line::to(&net.server.url);
    let alice = Client::open(net.dir.path().join("alice"), &line.url).unwrap();
    alice.register("alice").unwrap();
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    alice.leave_sending(true);
    std::thread::scope(|s| {
        // A sync that waits for something new, and never hears again.
        s.spawn(|| alice.sync(5_000));
        std::thread::sleep(Duration::from_millis(500));
        line.change();
        alice.network_changed();
        let start = Instant::now();
        alice.send_text(&chat, "from here", None).unwrap();
        assert!(alice.send_queued().unwrap());
        bob.sync(0).unwrap();
        assert_eq!(texts(&bob, &chat), ["from here"]);
        bob.send_text(&chat, "to there", None).unwrap();
        alice.sync(0).unwrap();
        assert_eq!(texts(&alice, &chat), ["from here", "to there"]);
        assert!(start.elapsed() < Duration::from_secs(5), "took {:?}", start.elapsed());
        line.cut();
    });
}

/// A new look goes to every chat, which takes a while. No message waits for
/// that, and nothing goes twice, whoever sends it.
#[test]
fn what_people_did_goes_first() {
    let net = Devices::new();
    let line = Line::to(&net.server.url);
    let alice = Client::open(net.dir.path().join("alice"), &line.url).unwrap();
    alice.register("alice").unwrap();
    let bob = net.register("bob");
    let groups: Vec<String> =
        (0..30).map(|n| alice.create_group(&format!("Group {n}"), &["bob".into()], "").unwrap()).collect();
    settle(&[&alice, &bob]);
    alice.leave_sending(true);
    line.slow_down(Duration::from_millis(100));
    let before = line.asked();
    std::thread::scope(|s| {
        s.spawn(|| {
            alice.set_profile("fox", "teal").unwrap();
            while alice.send_queued().unwrap() {}
        });
        std::thread::sleep(Duration::from_millis(150));
        let quick = alice.send_text(&groups[29], "quick", None).unwrap();
        alice.send_queued().unwrap();
        let messages = alice.messages(&groups[29], 10).unwrap();
        assert_eq!(messages.iter().find(|m| m.id == quick).unwrap().status, MessageStatus::Sent);
        let went = line.asked() - before;
        assert!(went < 20, "{went} posts before it was sent");
    });
    assert_eq!(line.asked() - before, 31);
    settle(&[&bob]);
    assert_eq!(texts(&bob, &groups[29]), ["quick"]);
    assert_eq!(looks(&bob), [("alice".into(), "fox".into(), "teal".into())]);
}

/// What the server won't take stays, and the other chats go on.
#[test]
fn a_message_that_cant_go_holds_up_no_other_chat() {
    let net = Devices::new();
    let line = Line::to(&net.server.url);
    let alice = Client::open(net.dir.path().join("alice"), &line.url).unwrap();
    alice.register("alice").unwrap();
    let (bob, carol) = (net.register("bob"), net.register("carol"));
    let (with_bob, with_carol) = (alice.start_direct_chat("bob").unwrap(), alice.start_direct_chat("carol").unwrap());
    settle(&[&alice, &bob, &carol]);
    alice.leave_sending(true);
    line.cut();
    let stuck = alice.send_text(&with_bob, "too big", None).unwrap();
    // It's encrypted by now.
    assert!(matches!(alice.send_queued(), Err(Error::Network(_))));
    rusqlite::Connection::open(net.dir.path().join("alice/messenger.db"))
        .unwrap()
        .execute("UPDATE outbox SET payload = zeroblob(?1) WHERE payload IS NOT NULL", [MAX_PAYLOAD_BYTES as i64 + 1])
        .unwrap();
    line.mend();
    let fine = alice.send_text(&with_carol, "fine", None).unwrap();
    let status = |chat: &str, id: &str| {
        let messages = alice.messages(chat, 10).unwrap();
        messages.into_iter().find(|m| m.id == id).unwrap().status
    };
    // One went, which shows; then it says what's wrong.
    assert!(alice.send_queued().unwrap());
    assert_eq!(status(&with_carol, &fine), MessageStatus::Sent);
    assert!(matches!(alice.send_queued(), Err(Error::Server { .. })));
    assert_eq!(status(&with_bob, &stuck), MessageStatus::Sending);
    carol.sync(0).unwrap();
    assert_eq!(texts(&carol, &with_carol), ["fine"]);
}

/// An app that sends by itself hears what's new at once. That it came, and was
/// read, is said when it sends next, however much that is by then.
#[test]
fn what_is_new_shows_before_anything_is_said_in_return() {
    let net = Devices::new();
    let line = Line::to(&net.server.url);
    let alice = Client::open(net.dir.path().join("alice"), &line.url).unwrap();
    alice.register("alice").unwrap();
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    alice.leave_sending(true);
    let has_it = |id: &str| {
        bob.sync(0).unwrap();
        bob.message_info(&chat, id).unwrap().people.iter().any(|p| p.delivered_at_ms.is_some())
    };
    let new = bob.send_text(&chat, "new", None).unwrap();
    let before = line.asked();
    assert_eq!(alice.sync(0).unwrap().new_messages, 1);
    assert_eq!(line.asked() - before, 1);
    assert!(!has_it(&new));
    while alice.send_queued().unwrap() {}
    assert!(has_it(&new));

    let several: Vec<_> = (0..8)
        .map(|n| {
            let id = bob.send_text(&chat, &format!("{n}"), None).unwrap();
            alice.sync(0).unwrap();
            if n % 2 == 0 {
                alice.mark_read(&chat).unwrap();
            }
            id
        })
        .collect();
    alice.mark_read(&chat).unwrap();
    alice.send_text(&chat, "first of all", None).unwrap();
    assert!(alice.send_queued().unwrap());
    bob.sync(0).unwrap();
    assert_eq!(texts(&bob, &chat).last().unwrap(), "first of all");
    while alice.send_queued().unwrap() {}
    bob.sync(0).unwrap();
    for id in several {
        assert!(bob.message_info(&chat, &id).unwrap().people.iter().all(|p| p.read_at_ms.is_some()));
    }
}

/// What we sent comes back to us. Once we know that it went, that's no news: an
/// app that waits for some isn't woken for it.
#[test]
fn our_own_words_coming_back_end_no_wait() {
    let net = Devices::new();
    let (alice, bob) = (net.register("alice"), net.register("bob"));
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    alice.leave_sending(true);
    alice.send_text(&chat, "mine", None).unwrap();
    while alice.send_queued().unwrap() {}
    assert!(alice.waiting_to_send().unwrap());
    std::thread::scope(|s| {
        let waits = s.spawn(|| alice.sync(20_000).unwrap());
        // Until it's back.
        while alice.waiting_to_send().unwrap() {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert!(!waits.is_finished());
        bob.send_text(&chat, "his", None).unwrap();
        assert_eq!(waits.join().unwrap().new_messages, 1);
    });
}

/// A message says itself that nobody is typing any more.
#[test]
fn a_message_takes_the_place_of_typing() {
    let net = Devices::new();
    let line = Line::to(&net.server.url);
    let alice = Client::open(net.dir.path().join("alice"), &line.url).unwrap();
    alice.register("alice").unwrap();
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    alice.leave_sending(true);
    line.cut();
    alice.set_typing(&chat, true).unwrap();
    alice.send_text(&chat, "there", None).unwrap();
    line.mend();
    let before = line.asked();
    while alice.send_queued().unwrap() {}
    assert_eq!(line.asked() - before, 1);
    bob.sync(0).unwrap();
    assert_eq!(texts(&bob, &chat), ["there"]);
    assert!(bob.typing_users(&chat).unwrap().is_empty());

    // As when Send is tapped: the text box is empty, and the message goes.
    alice.set_typing(&chat, true).unwrap();
    let before = line.asked();
    std::thread::scope(|s| {
        let stops = s.spawn(|| alice.set_typing(&chat, false).unwrap());
        std::thread::sleep(Duration::from_millis(50));
        alice.send_text(&chat, "and there", None).unwrap();
        while alice.send_queued().unwrap() {}
        stops.join().unwrap();
    });
    assert_eq!(line.asked() - before, 1);
    // Nothing sent: it's said after a moment.
    alice.set_typing(&chat, true).unwrap();
    bob.sync(0).unwrap();
    assert_eq!(bob.typing_users(&chat).unwrap(), ["alice"]);
    alice.set_typing(&chat, false).unwrap();
    bob.sync(0).unwrap();
    assert!(bob.typing_users(&chat).unwrap().is_empty());
}

#[test]
fn group_add_and_remove() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let dave = net.register("dave");

    let group = alice.create_group("Friends", &["bob".into(), "carol".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(member_names(&carol, &group), vec!["alice", "bob", "carol"]);
    alice.send_text(&group, "from alice", None).unwrap();
    bob.send_text(&group, "from bob", None).unwrap();
    carol.send_text(&group, "from carol", None).unwrap();
    settle(&[&alice, &bob, &carol]);
    for client in [&alice, &bob, &carol] {
        let mut got = texts(client, &group);
        got.sort();
        assert_eq!(got, vec!["from alice", "from bob", "from carol"]);
    }

    // Dave joins later and sees only what's sent after.
    bob.add_members(&group, &["dave".into()]).unwrap();
    settle(&[&alice, &bob, &carol, &dave]);
    assert_eq!(member_names(&alice, &group), vec!["alice", "bob", "carol", "dave"]);
    dave.send_text(&group, "hi all", None).unwrap();
    settle(&[&alice, &bob, &carol, &dave]);
    assert_eq!(texts(&dave, &group), vec!["hi all"]);
    assert!(texts(&carol, &group).contains(&"hi all".to_string()));

    // Carol is removed and can't read what follows.
    alice.remove_member(&group, "carol").unwrap();
    settle(&[&alice, &bob, &carol, &dave]);
    assert!(!carol.conversation(&group).unwrap().active);
    alice.send_text(&group, "after carol", None).unwrap();
    settle(&[&alice, &bob, &carol, &dave]);
    assert!(!texts(&carol, &group).contains(&"after carol".to_string()));
    assert!(texts(&bob, &group).contains(&"after carol".to_string()));
    assert!(texts(&dave, &group).contains(&"after carol".to_string()));
    assert_eq!(member_names(&dave, &group), vec!["alice", "bob", "dave"]);
    assert!(matches!(carol.send_text(&group, "still here?", None), Err(Error::NotAMember)));
    // Membership notices are shown.
    let notices: Vec<String> =
        bob.messages(&group, 100).unwrap().into_iter().filter(|m| m.system).map(|m| m.text).collect();
    assert!(notices.iter().any(|t| t == "alice removed carol"), "{notices:?}");
}

#[test]
fn concurrent_commits_converge() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let dave = net.register("dave");

    let group = alice.create_group("Race", &["bob".into()], "").unwrap();
    settle(&[&alice, &bob]);
    // Bob queues messages and a change without seeing Alice's change first:
    // his commit and messages lose the race and must be redone in the next epoch.
    bob.send_text(&group, "bob before", None).unwrap();
    alice.add_members(&group, &["carol".into()]).unwrap();
    bob.add_members(&group, &["dave".into()]).unwrap();
    bob.send_text(&group, "bob after", None).unwrap();
    settle(&[&alice, &bob, &carol, &dave]);

    for client in [&alice, &bob, &carol, &dave] {
        assert_eq!(member_names(client, &group), vec!["alice", "bob", "carol", "dave"]);
    }
    let alice_texts = texts(&alice, &group);
    assert!(alice_texts.contains(&"bob before".to_string()), "{alice_texts:?}");
    assert!(alice_texts.contains(&"bob after".to_string()), "{alice_texts:?}");
    // Everyone ends in the same epoch, so a new message reaches everyone.
    carol.send_text(&group, "all here", None).unwrap();
    settle(&[&alice, &bob, &carol, &dave]);
    for client in [&alice, &bob, &dave] {
        assert!(texts(client, &group).contains(&"all here".to_string()));
    }
}

/// Crashes at each point of a commit's life, restarts the client from disk,
/// and checks the group still forms and works.
#[test]
fn crash_mid_commit_recovers() {
    for point in ["commit-created", "commit-accepted", "commit-merge"] {
        let net = Devices::new();
        let alice = net.register("alice");
        let bob = net.register("bob");

        alice.inject_fault(Some(point));
        let chat = alice.start_direct_chat("bob").unwrap();
        // The fault fired: sync keeps failing at the same point.
        assert!(matches!(alice.sync(0), Err(Error::InjectedFault(p)) if p == point), "{point}");
        drop(alice);

        // Restart from the same directory.
        let alice = net.open("alice");
        settle(&[&alice, &bob]);
        assert_eq!(only_conversation(&bob), chat, "{point}");
        alice.send_text(&chat, "after the crash", None).unwrap();
        bob.send_text(&chat, "got it", None).unwrap();
        settle(&[&alice, &bob]);
        assert_eq!(texts(&bob, &chat), vec!["after the crash", "got it"], "{point}");
        assert_eq!(texts(&alice, &chat), vec!["after the crash", "got it"], "{point}");
    }
}

#[test]
fn messages_queue_while_a_commit_is_in_flight() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    alice.inject_fault(Some("commit-created"));
    let chat = alice.start_direct_chat("bob").unwrap();
    // Restart: the commit that invites bob is saved but was never posted. A
    // message sent now waits until that commit has gone through.
    drop(alice);
    let alice = net.open("alice");
    alice.send_text(&chat, "queued", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&bob, &chat), vec!["queued"]);
    assert_eq!(alice.messages(&chat, 10).unwrap().last().unwrap().status, MessageStatus::Sent);
}

#[test]
fn recovery_moves_account_to_new_device() {
    let net = Devices::new();
    let old = net.open("alice-old");
    let registration = old.register("alice").unwrap();
    assert_eq!(old.pending_recovery_key().unwrap().as_deref(), Some(registration.recovery_key.as_str()));
    old.confirm_recovery_key_saved().unwrap();
    assert_eq!(old.pending_recovery_key().unwrap(), None);
    let bob = net.register("bob");

    let fresh = net.open("alice-new");
    assert!(matches!(fresh.recover("alice", "aaaa bbbb"), Err(Error::BadRecoveryKey)));
    let wrong = "abcd ".repeat(16);
    assert!(matches!(fresh.recover("alice", &wrong), Err(Error::BadRecoveryKey)));
    let account = fresh.recover("alice", &registration.recovery_key).unwrap();
    assert_eq!(account.account_id, registration.account.account_id);

    let chat = bob.start_direct_chat("alice").unwrap();
    bob.send_text(&chat, "new phone?", None).unwrap();
    settle(&[&fresh, &bob]);
    assert_eq!(texts(&fresh, &chat), vec!["new phone?"]);
}

/// Someone we have a chat with moves to a new phone and writes from there.
/// Their old phone, which is gone, is still in the old chat, so the new one
/// carries on. The chats' ids are random, and mustn't decide which.
#[test]
fn a_chat_from_someones_new_phone_takes_the_place_of_the_old_one() {
    let net = Devices::new();
    let bob = net.register("bob");
    let laptop = link(&net, &bob, "bob-laptop", "Laptop");
    for client in [&bob, &laptop] {
        client.set_link_previews(true).unwrap();
    }
    for n in 0..8 {
        let name = format!("friend{n}");
        let old = net.open(&format!("{name}-old"));
        let recovery_key = old.register(&name).unwrap().recovery_key;
        let chat = bob.start_direct_chat(&name).unwrap();
        settle(&[&old, &bob, &laptop]);
        old.send_text(&chat, "see you", None).unwrap();
        bob.send_with_preview(&chat, "at youtu.be/abc", &SendOptions::default(), preview_of(VIDEO, "A film")).unwrap();
        settle(&[&old, &bob, &laptop]);
        drop(old);

        let new = net.open(&format!("{name}-new"));
        new.recover(&name, &recovery_key).unwrap();
        let chat = new.start_direct_chat("bob").unwrap();
        new.send_text(&chat, "new phone", None).unwrap();
        settle(&[&new, &bob, &laptop]);
        for client in [&bob, &laptop] {
            // One chat, with what was said before, and a warning.
            assert_eq!(client.current_conversation_id(&chat).unwrap(), chat);
            assert_eq!(texts(client, &chat), ["see you", "at youtu.be/abc", "new phone"]);
            assert!(preview_with(client, &chat, "at youtu.be/abc").unwrap().from_page);
            let notice = format!("Your safety number with {name} changed");
            assert!(notices(client, &chat).contains(&notice), "{:?}", notices(client, &chat));
            let with_them = client.conversations().unwrap().into_iter().filter(|c| c.title == name).count();
            assert_eq!(with_them, 1);
        }
        bob.send_text(&chat, "who's this?", None).unwrap();
        settle(&[&bob, &laptop, &new]);
        assert_eq!(texts(&new, &chat), ["new phone", "who's this?"]);
        assert!(new.conversation(&chat).unwrap().active);
    }
}

#[test]
fn registration_rules() {
    let net = Devices::new();
    let alice = net.register("alice");
    assert!(matches!(alice.register("alice2"), Err(Error::AlreadyRegistered(_))));
    let other = net.open("other");
    assert!(matches!(other.register("ALICE"), Err(Error::UsernameTaken)));
    assert!(matches!(other.register("x"), Err(Error::InvalidInput(_))));
    let other = net.register("other");
    assert!(matches!(other.start_direct_chat("nobody"), Err(Error::UserNotFound(_))));
    assert!(matches!(other.start_direct_chat("other"), Err(Error::InvalidInput(_))));
}

#[test]
fn signing_up_by_invitation() {
    let net = Devices {
        server: start_server_as(ServerSettings { invite_only: true, ..ServerSettings::default() }),
        dir: tempfile::tempdir().unwrap(),
    };
    // Before signing up, the app can tell it needs a code.
    let alice = net.open("alice");
    assert!(alice.server_info().unwrap().invite_only);
    assert!(matches!(alice.register("alice"), Err(Error::InviteRequired)));
    // A typo is caught before anything is sent.
    assert!(matches!(alice.register_with_invite("alice", Some("not a code")), Err(Error::InviteInvalid)));
    assert!(matches!(alice.register_with_invite("alice", Some("0000-0000-0000-0000")), Err(Error::InviteInvalid)));

    // The first person comes in with a code from whoever runs the server,
    // typed however they like.
    let codes = messenger_server::make_invites(&net.server.db, 1, 7).unwrap();
    alice.register_with_invite("alice", Some(&codes[0].to_lowercase().replace('-', " "))).unwrap();
    let mallory = net.open("mallory");
    assert!(matches!(mallory.register_with_invite("mallory", Some(&codes[0])), Err(Error::InviteInvalid)));

    // Then she invites bob. A taken username doesn't use the code up.
    let invite = alice.create_invite().unwrap();
    let week = 7 * 24 * 3600 * 1000;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    assert!(invite.expires_at_ms.abs_diff(now + week) < 60_000);
    let bob = net.open("bob");
    assert!(matches!(bob.register_with_invite("alice", Some(&invite.code)), Err(Error::UsernameTaken)));
    bob.register_with_invite("bob", Some(&invite.code)).unwrap();
    assert!(matches!(mallory.register_with_invite("mallory", Some(&invite.code)), Err(Error::InviteInvalid)));

    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "welcome", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&bob, &only_conversation(&bob)), vec!["welcome"]);

    // An account has at most ten codes waiting; bob's, used, doesn't count.
    for _ in 0..10 {
        alice.create_invite().unwrap();
    }
    assert!(matches!(alice.create_invite(), Err(Error::InvalidInput(_))));
    bob.create_invite().unwrap();
}

#[test]
fn an_open_server_needs_no_invite() {
    let net = Devices::new();
    let alice = net.open("alice");
    assert!(!alice.server_info().unwrap().invite_only);
    // A code given anyway is ignored.
    alice.register_with_invite("alice", Some("0000-0000-0000-0000")).unwrap();
    net.register("bob");
}

#[test]
fn key_packages_are_replenished() {
    let net = Devices::new();
    let alice = net.register("alice");
    // More invitations than the 20 uploaded key packages: the last-resort
    // package keeps alice reachable, and her syncs top the supply back up.
    let mut friends = Vec::new();
    for i in 0..22 {
        let friend = net.register(&format!("friend{i}"));
        friend.start_direct_chat("alice").unwrap();
        friends.push(friend);
    }
    settle(&[&alice]);
    assert_eq!(alice.conversations().unwrap().len(), 22);
}

/// An app that sends by itself sees to that when it sends.
#[test]
fn key_packages_are_replenished_without_holding_up_a_sync() {
    let net = Devices::new();
    let (alice, bob) = (net.register("alice"), net.register("bob"));
    alice.leave_sending(true);
    let claim = || -> Vec<u8> {
        let mut response =
            ureq::post(&format!("{}/v1/directory/alice/key-package", net.server.url)).send_empty().unwrap();
        response.body_mut().read_to_vec().unwrap()
    };
    for _ in 0..20 {
        claim();
    }
    let last_resort = claim();
    assert_eq!(claim(), last_resort);
    bob.start_direct_chat("alice").unwrap();
    assert_eq!(alice.sync(0).unwrap().joined_conversations.len(), 1);
    assert_eq!(claim(), last_resort);
    while alice.send_queued().unwrap() {}
    assert_ne!(claim(), last_resort);
}

#[test]
fn key_packages_cant_be_drained() {
    let net = Devices {
        server: start_server_as(ServerSettings { rate_limits: true, ..ServerSettings::default() }),
        dir: tempfile::tempdir().unwrap(),
    };
    let alice = net.register("alice");
    // Anyone can claim alice's key packages, without signing in. Only a few of
    // her one-time ones go out; after that every claim gets her last-resort
    // package, which isn't used up, so she stays reachable.
    let claim = || -> Vec<u8> {
        let mut response =
            ureq::post(&format!("{}/v1/directory/alice/key-package", net.server.url)).send_empty().unwrap();
        response.body_mut().read_to_vec().unwrap()
    };
    let claimed: Vec<Vec<u8>> = (0..12).map(|_| claim()).collect();
    let mut one_time = claimed[..6].to_vec();
    one_time.sort();
    one_time.dedup();
    assert_eq!(one_time.len(), 6, "the first claims each get a key package of their own");
    assert!(claimed[6..].iter().all(|kp| kp == &claimed[6]), "then the same last-resort one");
    assert!(!one_time.contains(&claimed[6]));

    // Adding her still works, with the package she has to spare.
    let bob = net.register("bob");
    let chat = bob.start_direct_chat("alice").unwrap();
    bob.send_text(&chat, "hi", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&alice, &only_conversation(&alice)), vec!["hi"]);
}

fn notices(client: &Client, conversation: &str) -> Vec<String> {
    client.messages(conversation, 500).unwrap().into_iter().filter(|m| m.system).map(|m| m.text).collect()
}

#[test]
fn leaving_a_group() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");

    let group = alice.create_group("Trip", &["bob".into(), "carol".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    carol.leave_conversation(&group).unwrap();
    // Until someone processes it, carol shows as leaving and can't post.
    assert!(carol.conversation(&group).unwrap().leaving);
    assert!(matches!(carol.send_text(&group, "bye?", None), Err(Error::NotAMember)));
    settle(&[&alice, &bob, &carol]);

    let summary = carol.conversation(&group).unwrap();
    assert!(!summary.active && !summary.leaving);
    assert!(notices(&carol, &group).contains(&"You left".to_string()), "{:?}", notices(&carol, &group));
    for client in [&alice, &bob] {
        assert_eq!(member_names(client, &group), vec!["alice", "bob"]);
        assert!(notices(client, &group).contains(&"carol left".to_string()), "{:?}", notices(client, &group));
    }
    // The group carries on without her.
    bob.send_text(&group, "just us", None).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(texts(&alice, &group), vec!["just us"]);
    assert!(texts(&carol, &group).is_empty());
}

#[test]
fn leaving_races_with_other_changes() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let dave = net.register("dave");

    let group = alice.create_group("Busy", &["bob".into(), "carol".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    // Bob and carol leave while alice adds dave, none of them having seen the
    // others: whichever lands first, everyone ends up agreeing.
    bob.leave_conversation(&group).unwrap();
    carol.leave_conversation(&group).unwrap();
    alice.add_members(&group, &["dave".into()]).unwrap();
    for _ in 0..3 {
        settle(&[&alice, &bob, &carol, &dave]);
    }
    assert_eq!(member_names(&alice, &group), vec!["alice", "dave"]);
    assert_eq!(member_names(&dave, &group), vec!["alice", "dave"]);
    assert!(!bob.conversation(&group).unwrap().active);
    assert!(!carol.conversation(&group).unwrap().active);
    dave.send_text(&group, "hello alice", None).unwrap();
    settle(&[&alice, &dave]);
    assert_eq!(texts(&alice, &group), vec!["hello alice"]);
}

#[test]
fn leaving_a_direct_chat_ends_it() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "hi", None).unwrap();
    settle(&[&alice, &bob]);
    bob.leave_conversation(&chat).unwrap();
    settle(&[&alice, &bob]);
    let summary = alice.conversation(&chat).unwrap();
    assert!(!summary.active);
    assert!(notices(&alice, &chat).contains(&"bob left".to_string()), "{:?}", notices(&alice, &chat));
    // Starting a chat with bob again makes a new one, which carries on from
    // the old: its messages come first, and the old one is gone.
    let again = alice.start_direct_chat("bob").unwrap();
    assert_ne!(again, chat);
    alice.send_text(&again, "you there?", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&bob, &again), vec!["hi", "you there?"]);
    assert!(alice.conversation(&chat).is_err());
}

#[test]
fn deleting_an_account() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let chat = alice.start_direct_chat("bob").unwrap();
    let group = alice.create_group("Three", &["bob".into(), "carol".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);

    bob.delete_account().unwrap();
    // Bob's device is empty, like a fresh install.
    assert!(bob.account().unwrap().is_none());
    assert!(bob.conversations().unwrap().is_empty());
    settle(&[&alice, &carol]);
    assert!(!alice.conversation(&chat).unwrap().active);
    assert!(notices(&alice, &chat).contains(&"bob left".to_string()));
    assert_eq!(member_names(&carol, &group), vec!["alice", "carol"]);
    assert!(matches!(alice.start_direct_chat("bob"), Err(Error::UserNotFound(_))));

    // The username is free again, and the same device can sign up anew.
    bob.register("bob").unwrap();
    let fresh = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&fresh, "new bob?", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&bob, &fresh), vec!["new bob?"]);
}

#[test]
fn removing_the_account_from_a_device() {
    let net = Devices::new();
    let phone = net.open("alice-phone");
    let registration = phone.register("alice").unwrap();
    let bob = net.register("bob");
    let chat = bob.start_direct_chat("alice").unwrap();
    settle(&[&phone, &bob]);

    phone.remove_from_device().unwrap();
    assert!(phone.account().unwrap().is_none());
    assert!(phone.conversations().unwrap().is_empty());
    settle(&[&bob]);
    assert!(!bob.conversation(&chat).unwrap().active);
    // With no device, nobody can start a chat with alice...
    let carol = net.register("carol");
    assert!(matches!(carol.start_direct_chat("alice"), Err(Error::NoKeyPackages(_))));
    // ...until the recovery key brings the account back.
    let laptop = net.open("alice-laptop");
    laptop.recover("alice", &registration.recovery_key).unwrap();
    let chat = carol.start_direct_chat("alice").unwrap();
    carol.send_text(&chat, "welcome back", None).unwrap();
    settle(&[&laptop, &carol]);
    assert_eq!(texts(&laptop, &chat), vec!["welcome back"]);
}

#[test]
fn wiping_this_device() {
    let net = Devices::new();
    let phone = net.open("alice-phone");
    let registration = phone.register("alice").unwrap();
    phone.confirm_recovery_key_saved().unwrap();
    let bob = net.register("bob");
    let chat = bob.start_direct_chat("alice").unwrap();
    bob.send_text(&chat, "hi alice", None).unwrap();
    settle(&[&phone, &bob]);
    assert_eq!(texts(&phone, &chat), vec!["hi alice"]);

    phone.wipe_this_device().unwrap();
    assert!(phone.account().unwrap().is_none());
    assert!(phone.conversations().unwrap().is_empty());
    assert!(phone.pending_recovery_key().unwrap().is_none());
    // Nothing went out: for bob the chat carries on as before.
    settle(&[&bob]);
    assert!(bob.conversation(&chat).unwrap().active);
    assert_eq!(texts(&bob, &chat), vec!["hi alice"]);

    // Reopened, the device is as empty as a fresh install...
    drop(phone);
    let phone = net.open("alice-phone");
    assert!(phone.account().unwrap().is_none());
    assert!(phone.conversations().unwrap().is_empty());
    // ...and the recovery key brings the account back, without the old chats.
    phone.recover("alice", &registration.recovery_key).unwrap();
    assert!(phone.conversations().unwrap().is_empty());
    let carol = net.register("carol");
    let fresh = carol.start_direct_chat("alice").unwrap();
    carol.send_text(&fresh, "still here?", None).unwrap();
    settle(&[&phone, &carol]);
    assert_eq!(texts(&phone, &fresh), vec!["still here?"]);
}

#[test]
fn replacing_the_recovery_key() {
    let net = Devices::new();
    let alice = net.open("alice");
    let registration = alice.register("alice").unwrap();
    alice.confirm_recovery_key_saved().unwrap();

    let new_key = alice.new_recovery_key().unwrap();
    assert_ne!(new_key, registration.recovery_key);
    assert_eq!(alice.pending_recovery_key().unwrap().as_deref(), Some(new_key.as_str()));
    alice.confirm_recovery_key_saved().unwrap();

    let other = net.open("other");
    assert!(matches!(other.recover("alice", &registration.recovery_key), Err(Error::BadRecoveryKey)));
    other.recover("alice", &new_key).unwrap();
}

#[test]
fn read_receipts_both_ways() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    let hello = alice.send_text(&chat, "hello", None).unwrap();
    settle(&[&alice, &bob]);
    let status =
        |client: &Client, id: &str| client.messages(&chat, 50).unwrap().into_iter().find(|m| m.id == id).unwrap();
    assert_eq!(status(&alice, &hello).status, MessageStatus::Sent);

    bob.mark_read(&chat).unwrap();
    settle(&[&alice, &bob]);
    let view = status(&alice, &hello);
    assert_eq!(view.status, MessageStatus::Read);
    assert_eq!(view.read_by, vec!["bob"]);

    // Bob turns receipts off: his reads aren't reported, and alice's aren't shown to him.
    let mut settings = bob.privacy_settings().unwrap();
    settings.read_receipts = false;
    bob.set_privacy_settings(settings).unwrap();
    let second = alice.send_text(&chat, "second", None).unwrap();
    let reply = bob.send_text(&chat, "reply", None).unwrap();
    settle(&[&alice, &bob]);
    bob.mark_read(&chat).unwrap();
    alice.mark_read(&chat).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(status(&alice, &second).status, MessageStatus::Sent);
    assert_eq!(status(&bob, &reply).status, MessageStatus::Sent);
    // Turning them back on doesn't report what was read while off.
    settings.read_receipts = true;
    bob.set_privacy_settings(settings).unwrap();
    bob.mark_read(&chat).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(status(&alice, &second).status, MessageStatus::Sent);
}

/// Who has a message and who read it, in a group: in that order, and only the
/// people it went to.
#[test]
fn message_info_says_who_has_it_and_who_read_it() {
    let net = Devices::new();
    let (alice, bob, carol) = (net.register("alice"), net.register("bob"), net.register("carol"));
    let group = alice.create_group("plans", &["bob".to_string(), "carol".to_string()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    let id = alice.send_text(&group, "who has this?", None).unwrap();
    let told = |client: &Client| -> Vec<(String, bool, bool)> {
        let people = client.message_info(&group, &id).unwrap().people;
        people.into_iter().map(|p| (p.username, p.delivered_at_ms.is_some(), p.read_at_ms.is_some())).collect()
    };
    let who = |name: &str, delivered: bool, read: bool| (name.to_string(), delivered, read);
    alice.sync(0).unwrap();
    assert_eq!(told(&alice), [who("bob", false, false), who("carol", false, false)]);

    // Carol's phone has it. That isn't reading it.
    settle(&[&alice, &carol]);
    assert_eq!(told(&alice), [who("carol", true, false), who("bob", false, false)]);
    let shown = alice.messages(&group, 50).unwrap().into_iter().find(|m| m.id == id).unwrap();
    assert_eq!((shown.status, shown.read_by.len()), (MessageStatus::Sent, 0));

    settle(&[&alice, &bob]);
    bob.mark_read(&group).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(told(&alice), [who("bob", true, true), who("carol", true, false)]);

    // Someone who joins later never got it.
    let dave = net.register("dave");
    alice.add_members(&group, &["dave".to_string()]).unwrap();
    settle(&[&alice, &bob, &carol, &dave]);
    assert_eq!(told(&alice).len(), 2);

    // For whoever got it: when. Who else has it is the sender's to know.
    let theirs = bob.message_info(&group, &id).unwrap();
    assert!(theirs.received_at_ms.is_some() && theirs.people.is_empty());
    assert_eq!(bob.sync(0).unwrap().pending_outbox, 0);

    // A deleted one has nothing to tell.
    alice.delete_message(&group, &id).unwrap();
    assert!(alice.message_info(&group, &id).is_err());
}

/// With read receipts off, nobody hears what reached us, nor do we of them.
#[test]
fn deliveries_are_told_only_with_read_receipts_on() {
    let net = Devices::new();
    let (alice, bob) = (net.register("alice"), net.register("bob"));
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let delivered = |client: &Client, id: &str| {
        client.message_info(&chat, id).unwrap().people.iter().any(|p| p.delivered_at_ms.is_some())
    };
    let first = bob.send_text(&chat, "first", None).unwrap();
    settle(&[&alice, &bob]);
    assert!(delivered(&bob, &first));

    let mut settings = bob.privacy_settings().unwrap();
    settings.read_receipts = false;
    bob.set_privacy_settings(settings).unwrap();
    assert!(!delivered(&bob, &first), "what they said is gone");
    assert!(!bob.message_info(&chat, &first).unwrap().receipts_on);
    let to_bob = alice.send_text(&chat, "to bob", None).unwrap();
    let to_alice = bob.send_text(&chat, "to alice", None).unwrap();
    settle(&[&alice, &bob]);
    assert!(!delivered(&alice, &to_bob));
    assert!(!delivered(&bob, &to_alice));
}

/// Our other devices know as much, those linked later too.
#[test]
fn message_info_is_on_all_our_devices() {
    let net = Devices::new();
    let (alice, bob) = (net.register("alice"), net.register("bob"));
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let before = alice.send_text(&chat, "before", None).unwrap();
    settle(&[&alice, &bob]);
    let laptop = net.open("laptop");
    let code = laptop.begin_link("laptop").unwrap();
    alice.approve_link(&code, true).unwrap();
    assert!(laptop.finish_link().unwrap());
    settle(&[&alice, &laptop, &bob]);
    let after = alice.send_text(&chat, "after", None).unwrap();
    settle(&[&alice, &laptop, &bob]);
    for id in [&before, &after] {
        let people = laptop.message_info(&chat, id).unwrap().people;
        assert_eq!(people.len(), 1);
        assert!(people[0].username == "bob" && people[0].delivered_at_ms.is_some());
    }
}

#[test]
fn read_ticks_count_the_people_a_message_went_to() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let group = alice.create_group("plans", &["bob".to_string()], "").unwrap();
    settle(&[&alice, &bob]);
    let status = |id: &str| alice.messages(&group, 50).unwrap().into_iter().find(|m| m.id == id).unwrap().status;

    let early = alice.send_text(&group, "before carol", None).unwrap();
    settle(&[&alice, &bob]);
    bob.mark_read(&group).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(status(&early), MessageStatus::Read);

    // Carol joins later: she never got the early message, so it stays read.
    alice.add_members(&group, &["carol".to_string()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(status(&early), MessageStatus::Read);
    let late = alice.send_text(&group, "with carol", None).unwrap();
    settle(&[&alice, &bob, &carol]);
    bob.mark_read(&group).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(status(&late), MessageStatus::Sent);
    carol.mark_read(&group).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(status(&late), MessageStatus::Read);

    // Bob leaving doesn't take anything back.
    bob.leave_conversation(&group).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!((status(&early), status(&late)), (MessageStatus::Read, MessageStatus::Read));
}

#[test]
fn read_ticks_stay_when_a_one_to_one_chat_ends() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    let hello = alice.send_text(&chat, "hello", None).unwrap();
    settle(&[&alice, &bob]);
    // A new chat counts as unread for its message, not for being started.
    assert_eq!(bob.conversation(&chat).unwrap().unread, 1);
    bob.mark_read(&chat).unwrap();
    settle(&[&alice, &bob]);
    bob.leave_conversation(&chat).unwrap();
    settle(&[&alice, &bob]);
    assert!(!alice.conversation(&chat).unwrap().active);
    let view = alice.messages(&chat, 50).unwrap().into_iter().find(|m| m.id == hello).unwrap();
    assert_eq!(view.status, MessageStatus::Read);
}

#[test]
fn typing_indicators() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);

    alice.set_typing(&chat, true).unwrap();
    let report = bob.sync(0).unwrap();
    assert_eq!(report.typing_changed, vec![chat.clone()]);
    assert_eq!(bob.typing_users(&chat).unwrap(), vec!["alice"]);
    // Sending the message clears it.
    alice.send_text(&chat, "done typing", None).unwrap();
    bob.sync(0).unwrap();
    assert!(bob.typing_users(&chat).unwrap().is_empty());

    // Off on bob's side: he neither shows nor sends them.
    bob.set_privacy_settings(messenger_core::PrivacySettings { read_receipts: true, typing_indicators: false })
        .unwrap();
    alice.set_typing(&chat, true).unwrap();
    bob.set_typing(&chat, true).unwrap();
    settle(&[&alice, &bob]);
    assert!(bob.typing_users(&chat).unwrap().is_empty());
    assert!(alice.typing_users(&chat).unwrap().is_empty());
    // Typing indicators are never stored as messages.
    assert_eq!(texts(&bob, &chat), vec!["done typing"]);
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

fn fix(latitude: f64, longitude: f64) -> LocationFix {
    LocationFix {
        latitude,
        longitude,
        accuracy_m: 12.0,
        measured_at_ms: now_ms(),
        speed_mps: Some(1.4),
        course_deg: Some(90.0),
        battery_percent: Some(80),
    }
}

#[test]
fn sharing_location() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "hi", None).unwrap();
    settle(&[&alice, &bob]);
    let unread = bob.conversation(&chat).unwrap().unread;

    // Nothing goes out before alice starts sharing.
    assert_eq!(alice.update_location(fix(18.52, 73.85)).unwrap(), 0);
    alice.start_sharing_location(&chat, None).unwrap();
    assert_eq!(alice.location_shares().unwrap().len(), 1);
    assert_eq!(alice.update_location(fix(18.52, 73.85)).unwrap(), 1);
    let report = bob.sync(0).unwrap();
    assert_eq!(report.locations_changed, vec![chat.clone()]);
    let seen = bob.shared_locations().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].username, "alice");
    assert_eq!((seen[0].latitude, seen[0].longitude), (18.52, 73.85));
    assert_eq!(seen[0].battery_percent, Some(80));
    assert_eq!(seen[0].until_ms, None);
    // Positions never show up as messages or unread chats.
    assert_eq!(texts(&bob, &chat), vec!["hi"]);
    assert_eq!(bob.conversation(&chat).unwrap().unread, unread);
    // Alice doesn't see her own location, and bob shares nothing.
    assert!(alice.shared_locations().unwrap().is_empty());

    // A newer position replaces the old one; updates closer than 2 s apart are skipped.
    assert_eq!(alice.update_location(fix(18.53, 73.86)).unwrap(), 0);
    std::thread::sleep(Duration::from_millis(2100));
    assert_eq!(alice.update_location(fix(18.53, 73.86)).unwrap(), 1);
    bob.sync(0).unwrap();
    let seen = bob.shared_locations().unwrap();
    assert_eq!((seen[0].latitude, seen[0].longitude), (18.53, 73.86));

    // Stopping makes bob forget it at once.
    alice.stop_sharing_location(&chat).unwrap();
    assert!(alice.location_shares().unwrap().is_empty());
    let report = bob.sync(0).unwrap();
    assert_eq!(report.locations_changed, vec![chat.clone()]);
    assert!(bob.shared_locations().unwrap().is_empty());
}

#[test]
fn only_the_latest_location_goes_out() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let group = alice.create_group("family", &["bob".to_string(), "carol".to_string()], "").unwrap();
    settle(&[&alice, &bob, &carol]);

    alice.start_sharing_location(&group, Some(now_ms() + 3_600_000)).unwrap();
    // Bob adds someone while alice's updates wait: her first ones lose the race
    // for the epoch, and only the newest is sent again.
    let dave = net.register("dave");
    bob.add_members(&group, &["dave".to_string()]).unwrap();
    for (i, lat) in [10.0, 11.0, 12.0].into_iter().enumerate() {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(2100));
        }
        alice.update_location(fix(lat, 20.0)).unwrap();
    }
    settle(&[&alice, &bob, &carol, &dave]);
    for viewer in [&bob, &carol, &dave] {
        let seen = viewer.shared_locations().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!((seen[0].username.as_str(), seen[0].latitude), ("alice", 12.0));
        assert!(seen[0].until_ms.is_some());
    }
}

#[test]
fn shared_locations_expire_and_leave_with_their_owner() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let group = alice.create_group("trip", &["bob".to_string(), "carol".to_string()], "").unwrap();
    settle(&[&alice, &bob, &carol]);

    // Bob shares briefly: once the time is up, nobody shows it any more. Long
    // enough for a slow machine to get to where it's looked at.
    let until = now_ms() + 6_000;
    bob.start_sharing_location(&group, Some(until)).unwrap();
    assert_eq!(bob.update_location(fix(1.0, 2.0)).unwrap(), 1);
    // Carol shares until she stops.
    carol.start_sharing_location(&group, None).unwrap();
    carol.update_location(fix(3.0, 4.0)).unwrap();
    settle(&[&alice, &bob, &carol]);
    let names = |client: &Client| {
        let mut names: Vec<String> = client.shared_locations().unwrap().into_iter().map(|l| l.username).collect();
        names.sort();
        names
    };
    assert_eq!(names(&alice), vec!["bob", "carol"]);
    std::thread::sleep(Duration::from_millis((until - now_ms()).max(0) as u64 + 100));
    assert_eq!(names(&alice), vec!["carol"]);
    assert!(bob.location_shares().unwrap().is_empty());
    assert_eq!(bob.update_location(fix(1.0, 2.0)).unwrap(), 0);

    // Carol leaves the group: her location goes with her.
    carol.leave_conversation(&group).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert!(names(&alice).is_empty());
    assert!(carol.location_shares().unwrap().is_empty());
}

#[test]
fn bad_positions_are_refused() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    alice.start_sharing_location(&chat, None).unwrap();
    for bad in [fix(91.0, 0.0), fix(0.0, 181.0), fix(f64::NAN, 0.0), LocationFix { accuracy_m: -1.0, ..fix(0.0, 0.0) }]
    {
        assert!(matches!(alice.update_location(bad), Err(Error::InvalidInput(_))));
    }
    assert!(matches!(alice.start_sharing_location(&chat, Some(now_ms() - 1)), Err(Error::InvalidInput(_))));
    // A stale position (from long ago) isn't worth sending.
    let old = LocationFix { measured_at_ms: now_ms() - 3_600_000, ..fix(1.0, 1.0) };
    assert_eq!(alice.update_location(old).unwrap(), 0);
}

// ---- push notifications ----

/// Pushes the server would have sent, by username.
#[derive(Clone, Default)]
struct Pushes(Arc<Mutex<Vec<String>>>);

impl Pushes {
    fn config(&self) -> PushConfig {
        let log = self.0.clone();
        PushConfig {
            min_gap: Duration::ZERO,
            recorder: Some(Arc::new(move |delivery: Delivery| log.lock().unwrap().push(delivery.username))),
            ..PushConfig::default()
        }
    }

    /// Waits for the server's push queue to drain, then returns and clears
    /// what was pushed, sorted.
    fn take(&self) -> Vec<String> {
        std::thread::sleep(Duration::from_millis(600));
        let mut pushed = std::mem::take(&mut *self.0.lock().unwrap());
        pushed.sort();
        pushed
    }
}

fn apns(byte: u8) -> PushTarget {
    PushTarget::Apns { token: vec![byte; 32], sandbox: true }
}

#[test]
fn pushes_wake_only_the_people_a_message_is_for() {
    let pushes = Pushes::default();
    let net = Devices::with_push(pushes.config());
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    for (client, byte) in [(&alice, 1), (&bob, 2), (&carol, 3)] {
        client.set_push_target(apns(byte)).unwrap();
    }
    assert_eq!(alice.push_target().unwrap(), Some(apns(1)));
    assert!(alice.push_info().unwrap().vapid_public_key.len() == 65);

    // The invitation wakes bob.
    let chat = alice.start_direct_chat("bob").unwrap();
    assert_eq!(pushes.take(), vec!["bob"]);
    settle(&[&alice, &bob]);
    pushes.take();

    // Messages wake the others, not the sender.
    alice.send_text(&chat, "hi bob", None).unwrap();
    assert_eq!(pushes.take(), vec!["bob"]);
    bob.sync(0).unwrap();
    let chat_for_bob = only_conversation(&bob);
    bob.send_text(&chat_for_bob, "hi alice", None).unwrap();
    assert_eq!(pushes.take(), vec!["alice"]);

    // Typing, receipts and locations wake nobody.
    settle(&[&alice, &bob]);
    pushes.take();
    bob.set_typing(&chat_for_bob, true).unwrap();
    bob.mark_read(&chat_for_bob).unwrap();
    bob.start_sharing_location(&chat_for_bob, None).unwrap();
    bob.update_location(fix(52.5, 13.4)).unwrap();
    settle(&[&alice, &bob]);
    assert!(pushes.take().is_empty());

    // Someone added to a group can wake everyone, and be woken.
    let group = alice.create_group("Trip", &["bob".into()], "").unwrap();
    settle(&[&alice, &bob]);
    alice.add_members(&group, &["carol".into()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    pushes.take();
    let group_for_carol =
        carol.conversations().unwrap().into_iter().find(|c| c.kind == ConversationKind::Group).unwrap().id;
    carol.send_text(&group_for_carol, "hello both", None).unwrap();
    assert_eq!(pushes.take(), vec!["alice", "bob"]);
    alice.send_text(&group, "welcome carol", None).unwrap();
    assert_eq!(pushes.take(), vec!["bob", "carol"]);

    // Someone who turns notifications off isn't woken any more.
    bob.clear_push_target().unwrap();
    settle(&[&alice, &bob, &carol]);
    pushes.take();
    alice.send_text(&group, "still there?", None).unwrap();
    assert_eq!(pushes.take(), vec!["carol"]);
    alice.send_text(&chat, "bob?", None).unwrap();
    assert!(pushes.take().is_empty());

    // Whoever leaves can't be woken by the group any more.
    carol.leave_conversation(&group_for_carol).unwrap();
    settle(&[&alice, &bob, &carol]);
    pushes.take();
    alice.send_text(&group, "carol left", None).unwrap();
    assert!(pushes.take().is_empty());
}

#[test]
fn notifications_are_handed_out_once_and_not_for_read_messages() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    // Joining a chat is no notification; its first message is.
    assert!(bob.take_notifications(10).unwrap().is_empty());
    alice.send_text(&chat, "one", None).unwrap();
    alice.send_text(&chat, "two", None).unwrap();
    bob.sync(0).unwrap();
    let notes = bob.take_notifications(10).unwrap();
    assert_eq!(notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), vec!["one", "two"]);
    assert_eq!(notes[0].title, "alice");
    assert_eq!(notes[0].sender, "alice");
    assert!(!notes[0].is_group);
    assert_eq!(notes[0].conversation_id, only_conversation(&bob));
    assert!(bob.take_notifications(10).unwrap().is_empty());
    // Our own messages never notify.
    assert!(alice.take_notifications(10).unwrap().is_empty());

    // Read in the app first: no notification.
    alice.send_text(&chat, "three", None).unwrap();
    bob.sync(0).unwrap();
    bob.mark_read(&only_conversation(&bob)).unwrap();
    assert!(bob.take_notifications(10).unwrap().is_empty());

    // A limit leaves the rest for the next call.
    alice.send_text(&chat, "four", None).unwrap();
    alice.send_text(&chat, "five", None).unwrap();
    bob.sync(0).unwrap();
    assert_eq!(bob.take_notifications(1).unwrap()[0].text, "four");
    assert_eq!(bob.take_notifications(5).unwrap()[0].text, "five");

    // Groups are titled by their name.
    alice.create_group("Trip", &["bob".into()], "").unwrap();
    settle(&[&alice, &bob]);
    let group = alice.conversations().unwrap().into_iter().find(|c| c.kind == ConversationKind::Group).unwrap().id;
    alice.send_text(&group, "packing list?", None).unwrap();
    bob.sync(0).unwrap();
    let note = &bob.take_notifications(10).unwrap()[0];
    assert_eq!((note.title.as_str(), note.sender.as_str(), note.is_group), ("Trip", "alice", true));
}

#[test]
fn removing_the_account_from_a_device_stops_its_pushes() {
    let pushes = Pushes::default();
    let net = Devices::with_push(pushes.config());
    let alice = net.register("alice");
    let bob = net.register("bob");
    bob.set_push_target(apns(2)).unwrap();
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    pushes.take();
    alice.send_text(&chat, "hi", None).unwrap();
    assert_eq!(pushes.take(), vec!["bob"]);
    bob.remove_from_device().unwrap();
    settle(&[&alice]);
    pushes.take();
    // The chat may have ended by now; either way nobody is woken.
    let _ = alice.send_text(&chat, "anyone?", None);
    assert!(pushes.take().is_empty());
}

fn looks(client: &Client) -> Vec<(String, String, String)> {
    client.profiles().unwrap().into_iter().map(|p| (p.username, p.profile.avatar, p.profile.ink)).collect()
}

#[test]
fn profiles_reach_everyone_including_later_members() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");

    // Set before any chat: shared when the chat starts.
    alice.set_profile("fox", "teal").unwrap();
    let group = alice.create_group("Friends", &["bob".into()], "").unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(looks(&bob), vec![("alice".into(), "fox".into(), "teal".into())]);

    // Set after: goes to every chat, and says something changed.
    bob.set_profile("owl", "").unwrap();
    bob.sync(0).unwrap();
    let report = alice.sync(0).unwrap();
    assert!(report.profiles_changed);
    assert!(looks(&alice).contains(&("bob".into(), "owl".into(), String::new())));

    // A newcomer can't read the past, so both share again when she joins.
    alice.add_members(&group, &["carol".into()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    let mut seen = looks(&carol);
    seen.sort();
    assert_eq!(seen, vec![("alice".into(), "fox".into(), "teal".into()), ("bob".into(), "owl".into(), String::new())]);

    // Our own is kept too, and setting the same again sends nothing new.
    assert_eq!(alice.profile().unwrap().unwrap().avatar, "fox");
    alice.set_profile("fox", "teal").unwrap();
    assert!(!carol.sync(0).unwrap().profiles_changed);

    // Names are checked.
    assert!(matches!(alice.set_profile("Fox!", "teal"), Err(Error::InvalidInput(_))));
    assert!(matches!(alice.set_profile(&"x".repeat(33), ""), Err(Error::InvalidInput(_))));
}

// ---- threads and reactions ----

fn group_for(client: &Client) -> String {
    client.conversations().unwrap().into_iter().find(|c| c.kind == ConversationKind::Group).unwrap().id
}

fn thread_texts(client: &Client, conversation: &str, message: &str) -> Vec<String> {
    client.thread_messages(conversation, message, 100).unwrap().into_iter().map(|m| m.text).collect()
}

fn unread(client: &Client, conversation: &str) -> u32 {
    client.conversation(conversation).unwrap().unread
}

/// The thread under `message`, as `client` sees it in the chat.
fn thread_of(client: &Client, conversation: &str, message: &str) -> messenger_core::ThreadSummary {
    client.messages(conversation, 100).unwrap().into_iter().find(|m| m.id == message).unwrap().thread.unwrap()
}

#[test]
fn threads_keep_replies_together_and_notify_the_people_in_them() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let group = alice.create_group("Trip", &["bob".into(), "carol".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    let (group_b, group_c) = (group_for(&bob), group_for(&carol));
    let root = alice.send_text(&group, "Where shall we eat?", None).unwrap();
    settle(&[&alice, &bob, &carol]);
    for (client, chat) in [(&alice, &group), (&bob, &group_b), (&carol, &group_c)] {
        client.mark_read(chat).unwrap();
        client.take_notifications(100).unwrap();
    }

    let noodles = bob.reply_in_thread(&group_b, &root, "The noodle place").unwrap();
    settle(&[&alice, &bob, &carol]);

    // The reply stays out of the chat, counted under the message it answers.
    assert_eq!(texts(&carol, &group_c), vec!["Where shall we eat?"]);
    let thread = thread_of(&carol, &group_c, &root);
    assert_eq!((thread.reply_count, thread.unread_count), (1, 1));
    assert_eq!(thread.participants, vec!["bob"]);
    assert_eq!(thread_texts(&carol, &group_c, &root), vec!["Where shall we eat?", "The noodle place"]);
    // Any message in a thread opens it, and replies don't quote the first one.
    assert_eq!(thread_texts(&carol, &group_c, &noodles), thread_texts(&carol, &group_c, &root));
    assert!(carol.thread_messages(&group_c, &root, 10).unwrap()[1].reply_to.is_none());
    assert!(carol.conversation(&group_c).unwrap().last_in_thread);

    // Alice started the thread, so the reply is for her; carol isn't in it.
    assert_eq!(unread(&alice, &group), 1);
    let notes = alice.take_notifications(10).unwrap();
    assert_eq!(notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), vec!["The noodle place"]);
    assert_eq!(notes[0].thread_root.as_deref(), Some(root.as_str()));
    assert_eq!(unread(&carol, &group_c), 0);
    assert!(carol.take_notifications(10).unwrap().is_empty());

    // Opening the chat doesn't read the thread; opening the thread does,
    // and only then does bob hear that alice read his reply.
    alice.mark_read(&group).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(thread_of(&alice, &group, &root).unread_count, 1);
    let read_by = |c: &Client| c.thread_messages(&group_b, &root, 10).unwrap()[1].read_by.clone();
    assert!(read_by(&bob).is_empty());
    alice.mark_thread_read(&group, &root).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(thread_of(&alice, &group, &root).unread_count, 0);
    assert_eq!(read_by(&bob), vec!["alice"]);

    // Replying to a reply goes in the same thread, and joins carol to it.
    carol.reply_in_thread(&group_c, &noodles, "Count me in").unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(thread_texts(&alice, &group, &root), vec!["Where shall we eat?", "The noodle place", "Count me in"]);
    let thread = thread_of(&alice, &group, &root);
    assert_eq!((thread.reply_count, thread.participants.clone()), (2, vec!["carol".to_string(), "bob".to_string()]));
    carol.take_notifications(10).unwrap();
    bob.reply_in_thread(&group_b, &root, "7 o'clock?").unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(unread(&carol, &group_c), 1);
    assert_eq!(carol.take_notifications(10).unwrap()[0].text, "7 o'clock?");

    // Threads hang off messages we have.
    assert!(matches!(bob.reply_in_thread(&group_b, &"00".repeat(16), "?"), Err(Error::InvalidInput(_))));

    // In a 1:1 chat, a thread is always for both people.
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let chat_b = bob.conversations().unwrap().into_iter().find(|c| c.kind == ConversationKind::Direct).unwrap().id;
    let question = bob.send_text(&chat_b, "Train or bus?", None).unwrap();
    settle(&[&alice, &bob]);
    bob.mark_read(&chat_b).unwrap();
    bob.take_notifications(10).unwrap();
    let train = alice.reply_in_thread(&chat, &question, "Train").unwrap();
    settle(&[&alice, &bob]);
    bob.reply_in_thread(&chat_b, &train, "Booked").unwrap();
    alice.mark_read(&chat).unwrap();
    alice.take_notifications(10).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&bob, &chat_b), vec!["Train or bus?"]);
    assert_eq!(unread(&bob, &chat_b), 1);
    assert_eq!(unread(&alice, &chat), 1);
    assert_eq!(alice.take_notifications(10).unwrap()[0].text, "Booked");
}

#[test]
fn replies_in_a_group_thread_wake_only_the_people_in_it() {
    let pushes = Pushes::default();
    let net = Devices::with_push(pushes.config());
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    for (client, byte) in [(&alice, 1), (&bob, 2), (&carol, 3)] {
        client.set_push_target(apns(byte)).unwrap();
    }
    let group = alice.create_group("Trip", &["bob".into(), "carol".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    let (group_b, group_c) = (group_for(&bob), group_for(&carol));
    let root = alice.send_text(&group, "Who's driving?", None).unwrap();
    settle(&[&alice, &bob, &carol]);
    pushes.take();

    bob.reply_in_thread(&group_b, &root, "Me").unwrap();
    assert_eq!(pushes.take(), vec!["alice"]);
    settle(&[&alice, &bob, &carol]);
    carol.reply_in_thread(&group_c, &root, "I'll bring snacks").unwrap();
    assert_eq!(pushes.take(), vec!["alice", "bob"]);
    settle(&[&alice, &bob, &carol]);
    alice.reply_in_thread(&group, &root, "Perfect").unwrap();
    assert_eq!(pushes.take(), vec!["bob", "carol"]);
    // The chat itself still wakes everyone.
    bob.send_text(&group_b, "See you at 8", None).unwrap();
    assert_eq!(pushes.take(), vec!["alice", "carol"]);
}

#[test]
fn reactions_are_emoji_of_any_kind_but_not_words() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let chat_b = only_conversation(&bob);
    let message = bob.send_text(&chat_b, "Made it!", None).unwrap();
    settle(&[&alice, &bob]);

    for emoji in ["👍", "👍🏽", "❤️", "🏳️‍🌈", "🇮🇳", "1️⃣", "👩🏻‍❤️‍💋‍👨🏼", "🫠", "🏴󠁧󠁢󠁳󠁣󠁴󠁿"]
    {
        alice.react(&chat, &message, Some(emoji)).unwrap();
        settle(&[&alice, &bob]);
        let reactions = bob.messages(&chat_b, 10).unwrap().into_iter().find(|m| m.id == message).unwrap().reactions;
        assert_eq!(reactions.iter().map(|r| r.emoji.as_str()).collect::<Vec<_>>(), vec![emoji], "{emoji}");
    }
    // 👍 with and without the emoji variation selector is one reaction.
    alice.react(&chat, &message, Some("👍\u{FE0F}")).unwrap();
    bob.react(&chat_b, &message, Some("👍")).unwrap();
    settle(&[&alice, &bob]);
    let reactions = bob.messages(&chat_b, 10).unwrap().into_iter().find(|m| m.id == message).unwrap().reactions;
    assert_eq!(reactions.iter().map(|r| (r.emoji.as_str(), r.count)).collect::<Vec<_>>(), vec![("👍", 2)]);
    for words in ["", "lol", "a👍", " 👍", "👍 ", "\u{200D}👍", "1", "#"] {
        assert!(matches!(alice.react(&chat, &message, Some(words)), Err(Error::InvalidInput(_))), "{words:?}");
    }
    alice.react(&chat, &message, None).unwrap();
    bob.react(&chat_b, &message, None).unwrap();
    settle(&[&alice, &bob]);
    assert!(bob.messages(&chat_b, 10).unwrap().into_iter().find(|m| m.id == message).unwrap().reactions.is_empty());
}

// ---- photos, videos, voice notes and files ----

/// A file of `size` made-up bytes in `dir`, and its bytes.
fn made_up_file(dir: &std::path::Path, name: &str, size: usize, seed: u8) -> (String, Vec<u8>) {
    let bytes: Vec<u8> = (0..size).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect();
    let path = dir.join(name);
    std::fs::write(&path, &bytes).unwrap();
    (path.to_string_lossy().into_owned(), bytes)
}

fn file(path: String, kind: AttachmentKind, content_type: &str, name: &str) -> NewAttachment {
    NewAttachment {
        path,
        kind,
        content_type: content_type.into(),
        file_name: name.into(),
        width: 0,
        height: 0,
        duration_ms: 0,
        thumbnail: None,
        waveform: Vec::new(),
    }
}

/// Every file the server holds, with its bytes.
fn server_files(server: &TestServer) -> Vec<Vec<u8>> {
    blob_paths(server).into_iter().map(|path| std::fs::read(path).unwrap()).collect()
}

/// Where the server keeps each of them.
fn blob_paths(server: &TestServer) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for folder in std::fs::read_dir(&server.blobs).unwrap().flatten() {
        if folder.file_name() == "incoming" || !folder.path().is_dir() {
            continue;
        }
        found.extend(std::fs::read_dir(folder.path()).unwrap().flatten().map(|entry| entry.path()));
    }
    found
}

#[test]
fn files_arrive_encrypted_and_whole() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let chat_b = only_conversation(&bob);
    let scratch = tempfile::tempdir().unwrap();
    let (plan_path, plan) = made_up_file(scratch.path(), "plan.pdf", 300_000, 1);
    let (photo_path, photo) = made_up_file(scratch.path(), "IMG_0001.jpg", 70_000, 2);
    let mut picture = file(photo_path.clone(), AttachmentKind::Photo, "image/jpeg", "IMG_0001.jpg");
    picture.width = 4000;
    picture.height = 3000;
    picture.thumbnail = Some(vec![0xFF, 0xD8, 0xFF]);
    let sent = alice
        .send_media(
            &chat,
            "the plan",
            vec![file(plan_path.clone(), AttachmentKind::File, "application/pdf", "plan.pdf"), picture],
            &SendOptions::default(),
        )
        .unwrap();

    // It shows at once, from our own copy; the app's file is ours now.
    let mine = alice.messages(&chat, 10).unwrap().into_iter().find(|m| m.id == sent).unwrap();
    assert_eq!(mine.status, MessageStatus::Sending);
    assert!(mine.attachments.iter().all(|a| a.state == AttachmentState::Uploading && a.path.is_some()));
    assert!(!std::path::Path::new(&plan_path).exists() && !std::path::Path::new(&photo_path).exists());
    assert_eq!(alice.sync(0).unwrap().unsent_media, 1);

    alice.send_pending().unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(
        alice.messages(&chat, 10).unwrap().into_iter().find(|m| m.id == sent).unwrap().status,
        MessageStatus::Sent
    );
    assert_eq!(alice.sync(0).unwrap().unsent_media, 0);

    // The server holds two padded, encrypted files, and neither file's bytes.
    let held = server_files(&net.server);
    assert_eq!(held.len(), 2);
    for blob in &held {
        assert!(blob.len() != plan.len() && blob.len() != photo.len());
        assert!(!blob.windows(64).any(|w| w == &plan[1000..1064] || w == &photo[1000..1064]));
    }

    let message = bob.messages(&chat_b, 10).unwrap().into_iter().find(|m| m.id == sent).unwrap();
    assert_eq!(message.text, "the plan");
    let (doc, pic) = (&message.attachments[0], &message.attachments[1]);
    assert_eq!(
        (doc.kind, doc.file_name.as_str(), doc.size, doc.state),
        (AttachmentKind::File, "plan.pdf", 300_000, AttachmentState::Remote)
    );
    assert_eq!((pic.kind, pic.width, pic.height), (AttachmentKind::Photo, 4000, 3000));
    assert_eq!(pic.thumbnail.as_deref(), Some(&[0xFF, 0xD8, 0xFF][..]));
    assert!(doc.path.is_none());

    let path = bob.download_attachment(&chat_b, &sent, 0).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), plan);
    assert_eq!(bob.download_attachment(&chat_b, &sent, 0).unwrap(), path);
    assert_eq!(std::fs::read(bob.download_attachment(&chat_b, &sent, 1).unwrap()).unwrap(), photo);
    let message = bob.messages(&chat_b, 10).unwrap().into_iter().find(|m| m.id == sent).unwrap();
    assert!(message.attachments.iter().all(|a| a.state == AttachmentState::Ready));

    // A message that is only a photo is called one, in the list and in notifications.
    bob.mark_read(&chat_b).unwrap();
    bob.take_notifications(10).unwrap();
    let (snap, _) = made_up_file(scratch.path(), "snap.jpg", 5_000, 3);
    let snapped = alice
        .send_media(
            &chat,
            "",
            vec![file(snap, AttachmentKind::Photo, "image/jpeg", "snap.jpg")],
            &SendOptions::default(),
        )
        .unwrap();
    alice.send_pending().unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(bob.conversation(&chat_b).unwrap().last_message.as_deref(), Some("Photo"));
    assert_eq!(bob.take_notifications(10).unwrap()[0].text, "Photo");
    // And quoted as one in a reply.
    bob.send_text(&chat_b, "nice", Some(&snapped)).unwrap();
    settle(&[&alice, &bob]);
    let reply = alice.messages(&chat, 10).unwrap().into_iter().find(|m| m.text == "nice").unwrap();
    assert_eq!(reply.reply_to.unwrap().text, "Photo");

    // Files go in threads like any reply.
    let (voice, _) = made_up_file(scratch.path(), "note.m4a", 9_000, 4);
    let mut note = file(voice, AttachmentKind::Voice, "audio/mp4", "");
    note.duration_ms = 4_200;
    note.waveform = vec![10, 200, 90];
    alice.send_media(&chat, "", vec![note], &SendOptions::in_thread(&sent)).unwrap();
    alice.send_pending().unwrap();
    settle(&[&alice, &bob]);
    let thread = bob.thread_messages(&chat_b, &sent, 10).unwrap();
    let reply = &thread[1].attachments[0];
    assert_eq!(
        (reply.kind, reply.duration_ms, reply.waveform.clone()),
        (AttachmentKind::Voice, 4_200, vec![10, 200, 90])
    );
}

#[test]
fn damaged_and_missing_files_are_refused() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let chat_b = only_conversation(&bob);
    let scratch = tempfile::tempdir().unwrap();
    let (path, _) = made_up_file(scratch.path(), "a.bin", 100_000, 5);
    let sent = alice
        .send_media(
            &chat,
            "",
            vec![file(path, AttachmentKind::File, "application/octet-stream", "a.bin")],
            &SendOptions::default(),
        )
        .unwrap();
    alice.send_pending().unwrap();
    settle(&[&alice, &bob]);

    // Someone with the server's disk changes a byte.
    let stored = std::fs::read_dir(&net.server.blobs)
        .unwrap()
        .flatten()
        .filter(|f| f.file_name() != "incoming" && f.path().is_dir())
        .flat_map(|f| std::fs::read_dir(f.path()).unwrap().flatten())
        .map(|f| f.path())
        .next()
        .unwrap();
    let mut bytes = std::fs::read(&stored).unwrap();
    bytes[500] ^= 0x40;
    std::fs::write(&stored, &bytes).unwrap();
    assert!(bob.download_attachment(&chat_b, &sent, 0).is_err());
    let attachment = &bob.messages(&chat_b, 10).unwrap().into_iter().find(|m| m.id == sent).unwrap().attachments[0];
    assert_eq!(attachment.state, AttachmentState::Failed);
    assert!(attachment.error.as_deref().unwrap().contains("damaged"));

    // And a file that's gone from the server.
    let (path, _) = made_up_file(scratch.path(), "b.bin", 2_000, 6);
    let second = alice
        .send_media(
            &chat,
            "",
            vec![file(path, AttachmentKind::File, "application/octet-stream", "b.bin")],
            &SendOptions::default(),
        )
        .unwrap();
    alice.send_pending().unwrap();
    settle(&[&alice, &bob]);
    for folder in std::fs::read_dir(&net.server.blobs).unwrap().flatten() {
        if folder.file_name() != "incoming" && folder.path().is_dir() {
            std::fs::remove_dir_all(folder.path()).unwrap();
        }
    }
    assert!(bob.download_attachment(&chat_b, &second, 0).is_err());
    let attachment = &bob.messages(&chat_b, 10).unwrap().into_iter().find(|m| m.id == second).unwrap().attachments[0];
    assert!(attachment.error.as_deref().unwrap().contains("no longer on the server"));
}

/// An iPhone gives an app's folder a new address with every update.
#[test]
fn files_stay_when_the_apps_folder_moves() {
    let net = Devices::new();
    let at = |place: &str| net.dir.path().join(place);
    let (alice, bob) = (net.register("alice"), net.register("bob"));
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let scratch = tempfile::tempdir().unwrap();
    let send = |from: &Client, name: &str, seed: u8| {
        let (path, bytes) = made_up_file(scratch.path(), name, 20_000, seed);
        let photo = file(path, AttachmentKind::Photo, "image/jpeg", name);
        (from.send_media(&chat, "", vec![photo], &SendOptions::default()).unwrap(), bytes)
    };
    let the_file = |client: &Client, id: &str| {
        let message = client.messages(&chat, 20).unwrap().into_iter().find(|m| m.id == id).unwrap();
        message.attachments.into_iter().next().unwrap()
    };
    let (sent, bytes) = send(&alice, "a.jpg", 1);
    let (face, face_bytes) = made_up_file(scratch.path(), "face.jpg", 9_000, 2);
    alice.set_profile_photo(Some(&face)).unwrap();
    alice.send_pending().unwrap();
    settle(&[&alice, &bob]);
    bob.download_attachment(&chat, &sent, 0).unwrap();
    bob.profile_photo("alice").unwrap().unwrap();
    // One is still waiting to go out.
    let (waiting, waiting_bytes) = send(&alice, "b.jpg", 3);
    // The server deletes files after a while: these are the only copies now.
    let gone_from_the_server = || {
        for folder in std::fs::read_dir(&net.server.blobs).unwrap().flatten() {
            if folder.file_name() != "incoming" && folder.path().is_dir() {
                std::fs::remove_dir_all(folder.path()).unwrap();
            }
        }
    };
    gone_from_the_server();

    drop((alice, bob));
    for name in ["alice", "bob"] {
        std::fs::rename(at(name), at(&format!("{name}-2"))).unwrap();
    }
    let (alice, bob) = (net.open("alice-2"), net.open("bob-2"));
    for (client, place) in [(&alice, "alice-2"), (&bob, "bob-2")] {
        let found = the_file(client, &sent);
        assert_eq!(found.state, AttachmentState::Ready, "{place}");
        let path = found.path.unwrap();
        assert!(std::path::Path::new(&path).starts_with(at(place)), "{path}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(client.download_attachment(&chat, &sent, 0).unwrap(), path);
        let photo = client.profile_photo("alice").unwrap().unwrap();
        assert!(std::path::Path::new(&photo).starts_with(at(place)), "{photo}");
        assert_eq!(std::fs::read(&photo).unwrap(), face_bytes);
    }
    alice.send_pending().unwrap();
    settle(&[&alice, &bob]);
    let fetched = bob.download_attachment(&chat, &waiting, 0).unwrap();
    assert_eq!(std::fs::read(fetched).unwrap(), waiting_bytes);

    // Versions before this one didn't look in the new place, asked the
    // server, and gave up on files that were here. They come back.
    gone_from_the_server();
    let hidden = net.dir.path().join("hidden");
    std::fs::rename(at("alice-2").join("media"), &hidden).unwrap();
    assert!(alice.download_attachment(&chat, &sent, 0).is_err());
    let lost = the_file(&alice, &sent);
    assert_eq!((lost.state, lost.path), (AttachmentState::Failed, None));
    drop(alice);
    std::fs::remove_dir_all(at("alice-2").join("media")).ok();
    std::fs::rename(&hidden, at("alice-2").join("media")).unwrap();
    std::fs::rename(at("alice-2"), at("alice-3")).unwrap();
    let alice = net.open("alice-3");
    let found = the_file(&alice, &sent);
    assert_eq!((found.state, found.error), (AttachmentState::Ready, None));
    let path = found.path.unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), bytes);

    // And they go with their message, wherever they are now.
    alice.delete_message(&chat, &sent).unwrap();
    assert!(!std::path::Path::new(&path).exists());
}

#[test]
fn files_go_with_their_message() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let chat_b = only_conversation(&bob);
    let scratch = tempfile::tempdir().unwrap();
    let (path, _) = made_up_file(scratch.path(), "c.jpg", 20_000, 7);
    let sent = alice
        .send_media(&chat, "", vec![file(path, AttachmentKind::Photo, "image/jpeg", "c.jpg")], &SendOptions::default())
        .unwrap();
    alice.send_pending().unwrap();
    settle(&[&alice, &bob]);
    let theirs = bob.download_attachment(&chat_b, &sent, 0).unwrap();
    let ours = alice.messages(&chat, 10).unwrap().into_iter().find(|m| m.id == sent).unwrap().attachments[0]
        .path
        .clone()
        .unwrap();
    alice.delete_message(&chat, &sent).unwrap();
    settle(&[&alice, &bob]);
    assert!(!std::path::Path::new(&ours).exists());
    assert!(!std::path::Path::new(&theirs).exists());
    assert!(bob.messages(&chat_b, 10).unwrap().into_iter().find(|m| m.id == sent).unwrap().attachments.is_empty());
}

#[test]
fn files_the_server_refuses_fail_their_message() {
    let server = start_server_full(
        PushConfig::default(),
        messenger_server::blobs::BlobConfig { max_bytes: 4096, ..Default::default() },
    );
    let net = Devices { server, dir: tempfile::tempdir().unwrap() };
    let alice = net.register("alice");
    let _bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let (path, _) = made_up_file(scratch.path(), "big.bin", 50_000, 8);
    let sent = alice
        .send_media(
            &chat,
            "",
            vec![file(path, AttachmentKind::File, "application/octet-stream", "big.bin")],
            &SendOptions::default(),
        )
        .unwrap();
    alice.send_pending().unwrap();
    assert_eq!(
        alice.messages(&chat, 10).unwrap().into_iter().find(|m| m.id == sent).unwrap().status,
        MessageStatus::Failed
    );
    // Nothing to send, nothing sent.
    assert!(matches!(alice.send_media(&chat, "", vec![], &SendOptions::default()), Err(Error::InvalidInput(_))));
    let (empty, _) = made_up_file(scratch.path(), "empty.bin", 0, 9);
    assert!(matches!(
        alice.send_media(&chat, "", vec![file(empty, AttachmentKind::File, "", "")], &SendOptions::default()),
        Err(Error::InvalidInput(_))
    ));
}

/// Files through an S3-compatible bucket, as with Cloudflare R2: the phones
/// upload and download straight to and from it. Runs only when a bucket is
/// given, e.g. a local MinIO:
/// `MESSENGER_TEST_S3=http://127.0.0.1:9100,messenger-test,minioadmin,minioadmin`.
#[test]
fn files_go_through_a_bucket() {
    let Ok(spec) = std::env::var("MESSENGER_TEST_S3") else {
        eprintln!("skipped: set MESSENGER_TEST_S3 to endpoint,bucket,access key,secret key");
        return;
    };
    let parts: Vec<&str> = spec.split(',').collect();
    let s3 = messenger_server::s3::S3Config {
        endpoint: parts[0].into(),
        bucket: parts[1].into(),
        region: "us-east-1".into(),
        access_key: parts[2].into(),
        secret_key: parts[3].into(),
    };
    let blobs = messenger_server::blobs::BlobConfig { s3: Some(s3), ..Default::default() };
    let net = Devices { server: start_server_full(PushConfig::default(), blobs), dir: tempfile::tempdir().unwrap() };
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let chat_b = only_conversation(&bob);
    let scratch = tempfile::tempdir().unwrap();
    let (plan_path, plan) = made_up_file(scratch.path(), "plan.pdf", 1_300_000, 5);
    let sent = alice
        .send_media(
            &chat,
            "the plan",
            vec![file(plan_path, AttachmentKind::File, "application/pdf", "plan.pdf")],
            &SendOptions::default(),
        )
        .unwrap();
    alice.send_pending().unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(
        alice.messages(&chat, 10).unwrap().into_iter().find(|m| m.id == sent).unwrap().status,
        MessageStatus::Sent
    );
    // Nothing went into the server's own folder.
    assert!(!net.server.blobs.exists() || server_files(&net.server).is_empty());
    let path = bob.download_attachment(&chat_b, &sent, 0).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), plan);
}

/// Ending a 1:1 chat and starting one again with the same person carries on
/// in one chat, on both sides, with the old messages first.
/// Alice starts a chat with bob that doesn't reach the server before bob
/// starts his with her: neither has seen the other's.
fn crossed_chats(net: &Devices) -> (Client, Client, String, String) {
    let alice = net.register("alice");
    let bob = net.register("bob");
    alice.inject_fault(Some("commit-created"));
    let a = alice.start_direct_chat("bob").unwrap();
    drop(alice);
    let b = bob.start_direct_chat("alice").unwrap();
    assert_ne!(a, b);
    (net.open("alice"), bob, a, b)
}

#[test]
fn two_people_starting_a_chat_at_once_end_up_with_one() {
    let net = Devices::new();
    let (alice, bob, a, b) = crossed_chats(&net);
    alice.send_text(&a, "hi bob", None).unwrap();
    bob.send_text(&b, "hi alice", None).unwrap();
    settle(&[&alice, &bob]);
    settle(&[&alice, &bob]);

    // Both keep the same one, with everything said in either.
    let kept = a.clone().min(b.clone());
    for client in [&alice, &bob] {
        assert_eq!(only_conversation(client), kept);
        let mut said = texts(client, &kept);
        said.sort();
        assert_eq!(said, vec!["hi alice", "hi bob"]);
        // The dropped chat's own notes don't come along: at most the kept
        // chat's own "alice started this chat" (its creator has none).
        let started = notices(client, &kept).iter().filter(|n| n.contains("started this chat")).count();
        assert!(started <= 1, "{:?}", notices(client, &kept));
        assert!(!notices(client, &kept).iter().any(|n| n.contains("left")), "{:?}", notices(client, &kept));
        assert!(client.conversation(&kept).unwrap().active);
    }
    // A chat left open on the dropped one carries on in the kept one.
    let dropped = if kept == a { &a } else { &b };
    let (on_dropped, other) = if dropped == &a { (&alice, &bob) } else { (&bob, &alice) };
    on_dropped.send_text(dropped, "one chat now", None).unwrap();
    assert_eq!(on_dropped.conversation(dropped).unwrap().id, kept);
    settle(&[&alice, &bob]);
    assert_eq!(texts(other, &kept).last().map(String::as_str), Some("one chat now"));
    // Starting a chat again finds it.
    assert_eq!(alice.start_direct_chat("bob").unwrap(), kept);
    assert_eq!(bob.start_direct_chat("alice").unwrap(), kept);
}

#[test]
fn a_merged_chat_shows_what_someone_said_before_going_quiet() {
    let net = Devices::new();
    let (alice, bob, a, b) = crossed_chats(&net);
    bob.send_text(&b, "are you there?", None).unwrap();
    // Bob's phone goes in a drawer: he never sees alice's chat, and nobody
    // finishes taking him out of whichever is dropped.
    drop(bob);
    settle(&[&alice]);
    settle(&[&alice]);
    let kept = a.min(b);
    assert_eq!(only_conversation(&alice), kept);
    assert_eq!(texts(&alice, &kept), vec!["are you there?"]);
}

/// Who chose each answer of a poll, as this device shows it.
fn stands(client: &Client, chat: &str, poll: &str) -> Vec<String> {
    let message = client.messages(chat, 500).unwrap().into_iter().find(|m| m.id == poll).unwrap();
    message.poll.unwrap().options.iter().map(|o| o.voters.join(" ")).collect()
}

#[test]
fn polls_and_words_carry_on_when_two_chats_become_one() {
    let net = Devices::new();
    let (alice, bob, a, b) = crossed_chats(&net);
    let (answers, how) = (["Pizza".to_string(), "Sushi".to_string()], SendOptions::default());
    let hers = alice.send_poll(&a, "Tonight?", &answers, false, &how).unwrap();
    let his = bob.send_poll(&b, "Tomorrow?", &answers, false, &how).unwrap();
    alice.vote(&a, &hers, &[0]).unwrap();
    bob.vote(&b, &his, &[1]).unwrap();
    settle(&[&alice, &bob]);
    settle(&[&alice, &bob]);
    // Two chats became one, which has both polls and what was chosen.
    let chat = only_conversation(&alice);
    assert_eq!(only_conversation(&bob), chat);
    let check = |want_hers: [&str; 2], want_his: [&str; 2]| {
        for client in [&alice, &bob] {
            assert_eq!(
                (stands(client, &chat, &hers), stands(client, &chat, &his)),
                (want_hers.map(String::from).into(), want_his.map(String::from).into())
            );
        }
    };
    check(["alice", ""], ["", "bob"]);
    // A vote from after that takes the place of one from before.
    alice.vote(&chat, &hers, &[1]).unwrap();
    bob.vote(&chat, &his, &[0]).unwrap();
    bob.vote(&chat, &hers, &[0]).unwrap();
    settle(&[&alice, &bob]);
    check(["bob", "alice"], ["bob", ""]);
    // What was said in either is found in the one there is.
    alice.send_text(&chat, "Tonight it is", None).unwrap();
    settle(&[&alice, &bob]);
    for client in [&alice, &bob] {
        let found = client.search("tonight", None, None, 10).unwrap().hits;
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|hit| hit.conversation_id == chat));
    }
}

#[test]
fn a_chat_already_waiting_is_joined_rather_than_doubled() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let a = alice.start_direct_chat("bob").unwrap();
    // Bob hasn't synced since: starting his own finds hers.
    assert_eq!(bob.start_direct_chat("alice").unwrap(), a);
    assert_eq!(only_conversation(&bob), a);
}

#[test]
fn a_restarted_chat_carries_on_in_one_chat() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let first = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&first, "before", None).unwrap();
    settle(&[&alice, &bob]);
    bob.send_text(&first, "reply before", None).unwrap();
    settle(&[&alice, &bob]);

    // Bob ends it; Alice later starts a chat with him again.
    bob.leave_conversation(&first).unwrap();
    settle(&[&alice, &bob]);
    let second = alice.start_direct_chat("bob").unwrap();
    assert_ne!(second, first);
    alice.send_text(&second, "after", None).unwrap();
    settle(&[&alice, &bob]);

    for (who, client) in [("alice", &alice), ("bob", &bob)] {
        let chats = client.conversations().unwrap();
        assert_eq!(chats.len(), 1, "{who} sees one chat");
        assert_eq!(chats[0].id, second);
        let words: Vec<String> = texts(client, &second);
        let before = words.iter().position(|t| t == "before").unwrap_or_else(|| panic!("{who}: {words:?}"));
        let reply = words.iter().position(|t| t == "reply before").unwrap();
        let after = words.iter().position(|t| t == "after").unwrap();
        assert!(before < reply && reply < after, "{who}: {words:?}");
    }
    // It works as a chat: Bob answers in it.
    bob.send_text(&second, "back again", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&alice, &second).last().map(String::as_str), Some("back again"));
}

// ---- what each device does with its chats ----

#[test]
fn pinning_archiving_and_marking_unread() {
    let net = Devices::new();
    let alice = net.register("alice");
    let _bob = net.register("bob");
    let _carol = net.register("carol");
    let bob_chat = alice.start_direct_chat("bob").unwrap();
    let carol_chat = alice.start_direct_chat("carol").unwrap();
    alice.send_text(&carol_chat, "newest", None).unwrap();
    // Carol's chat is newest, so first, until Bob's is pinned.
    assert_eq!(alice.conversations().unwrap()[0].id, carol_chat);
    alice.set_pinned(&bob_chat, true).unwrap();
    let list = alice.conversations().unwrap();
    assert_eq!(list[0].id, bob_chat);
    assert!(list[0].pinned);

    // Archiving unpins and moves it to Archived; it stays there.
    alice.set_archived(&bob_chat, true).unwrap();
    let bob_summary = alice.conversation(&bob_chat).unwrap();
    assert!(bob_summary.archived && !bob_summary.pinned);
    alice.set_archived(&bob_chat, false).unwrap();

    // Marked unread until opened.
    alice.mark_unread(&carol_chat).unwrap();
    assert!(alice.conversation(&carol_chat).unwrap().marked_unread);
    alice.mark_read(&carol_chat).unwrap();
    assert!(!alice.conversation(&carol_chat).unwrap().marked_unread);
}

#[test]
fn at_most_five_chats_are_pinned() {
    let net = Devices::new();
    let alice = net.register("alice");
    let mut chats = Vec::new();
    for name in ["bob", "carol", "dave", "erin", "frank", "grace"] {
        net.register(name);
        chats.push(alice.start_direct_chat(name).unwrap());
    }
    for chat in &chats[..5] {
        alice.set_pinned(chat, true).unwrap();
    }
    assert!(matches!(alice.set_pinned(&chats[5], true), Err(Error::InvalidInput(_))));
    // Pinning one already pinned is fine.
    alice.set_pinned(&chats[0], true).unwrap();
}

#[test]
fn muted_and_locked_chats_in_notifications() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let chat_b = only_conversation(&bob);

    bob.mute_conversation(&chat_b, Some(messenger_core::MUTED_FOREVER)).unwrap();
    assert!(bob.conversation(&chat_b).unwrap().muted_until_ms.is_some());
    alice.send_text(&chat, "while muted", None).unwrap();
    settle(&[&alice, &bob]);
    assert!(bob.take_notifications(10).unwrap().is_empty());
    // Still counted unread.
    assert_eq!(bob.conversation(&chat_b).unwrap().unread, 1);

    bob.mute_conversation(&chat_b, None).unwrap();
    bob.set_locked(&chat_b, true).unwrap();
    alice.send_text(&chat, "secret plans", None).unwrap();
    settle(&[&alice, &bob]);
    let notes = bob.take_notifications(10).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].title.as_str(), notes[0].text.as_str()), ("Qchat", "New message"));

    // A mute that has run out is no mute.
    bob.mute_conversation(&chat_b, Some(1)).unwrap();
    assert!(bob.conversation(&chat_b).unwrap().muted_until_ms.is_none());
}

#[test]
fn blocking_someone() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let chat = alice.start_direct_chat("bob").unwrap();
    let group = carol.create_group("Three", &["alice".into(), "bob".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    let chat_b = bob.conversations().unwrap().into_iter().find(|c| c.title == "alice").unwrap().id;

    alice.set_blocked("bob", true).unwrap();
    assert_eq!(alice.blocked_users().unwrap(), vec!["bob"]);
    assert!(alice.conversation(&chat).unwrap().blocked);
    // Alice can't send to him, and drops what he sends, in their chat and the group.
    assert!(matches!(alice.send_text(&chat, "hi", None), Err(Error::InvalidInput(_))));
    bob.send_text(&chat_b, "are you there?", None).unwrap();
    bob.send_text(&group, "hello all", None).unwrap();
    carol.send_text(&group, "hi from carol", None).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert!(texts(&alice, &chat).is_empty());
    assert_eq!(texts(&alice, &group), vec!["hi from carol"]);
    // Others still see him.
    assert_eq!(texts(&carol, &group), vec!["hello all", "hi from carol"]);

    alice.set_blocked("bob", false).unwrap();
    bob.send_text(&chat_b, "now?", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&alice, &chat), vec!["now?"]);
}

#[test]
fn reporting_someone() {
    let settings = ServerSettings { reports_to: Some("warden".into()), ..ServerSettings::default() };
    let net = Devices { server: start_server_as(settings), dir: tempfile::tempdir().unwrap() };
    let (alice, bob, warden) = (net.register("alice"), net.register("bob"), net.register("warden"));
    let group = bob.create_group("Three", &["alice".into(), "warden".into()], "").unwrap();
    bob.send_text(&group, "cheap watches\nbuy now", None).unwrap();
    settle(&[&alice, &bob, &warden]);
    let theirs = alice.messages(&group, 10).unwrap().into_iter().find(|m| m.sender == "bob" && !m.system).unwrap();

    // Without a message: whom and why, and what the reporter adds.
    let chat = alice.report("Bob", ReportReason::Spam, "  He writes to everyone.  ", None).unwrap();
    // With one, its words go along, and nothing else from the chat.
    let again = alice.report("bob", ReportReason::Other, "", Some((&group, &theirs.id))).unwrap();
    assert_eq!(chat, again, "one chat for all reports");
    settle(&[&alice, &bob, &warden]);
    let inbox = warden.conversations().unwrap().into_iter().find(|c| c.title == "alice").unwrap().id;
    let got = texts(&warden, &inbox);
    assert_eq!(got[0], "Report about bob\nReason: Spam or a scam\n\nHe writes to everyone.");
    assert!(got[1].starts_with("Report about bob\nReason: Something else\n\nTheir message of 20"), "{}", got[1]);
    assert!(got[1].ends_with(" UTC:\n> cheap watches\n> buy now"), "{}", got[1]);
    // Bob isn't told, and has no chat with either.
    assert_eq!(bob.conversations().unwrap().len(), 1);

    // Only their own messages can be reported as theirs.
    let ours = alice.send_text(&group, "no thanks", None).unwrap();
    assert!(alice.report("bob", ReportReason::Spam, "", Some((&group, &ours))).is_err());
    assert_eq!(texts(&alice, &chat).len(), 2);
}

#[test]
fn a_server_without_anyone_for_reports_takes_none() {
    let net = Devices::new();
    let alice = net.register("alice");
    net.register("bob");
    assert!(matches!(alice.report("bob", ReportReason::Spam, "", None), Err(Error::InvalidInput(_))));
    assert!(alice.conversations().unwrap().is_empty());
}

#[test]
fn clearing_and_deleting_chats() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "one", None).unwrap();
    settle(&[&alice, &bob]);

    alice.clear_conversation(&chat).unwrap();
    assert!(texts(&alice, &chat).is_empty());
    assert!(alice.conversation(&chat).unwrap().active);
    // The chat carries on after clearing.
    alice.send_text(&chat, "two", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&bob, &only_conversation(&bob)), vec!["one", "two"]);

    // Deleting ends the chat and removes it here at once.
    alice.delete_conversation(&chat).unwrap();
    assert!(alice.conversations().unwrap().is_empty());
    settle(&[&alice, &bob]);
    assert!(alice.conversations().unwrap().is_empty());
    assert!(!bob.conversation(&only_conversation(&bob)).unwrap().active);
    // A new chat with Bob starts afresh: deleted history doesn't come back.
    let again = alice.start_direct_chat("bob").unwrap();
    assert!(texts(&alice, &again).is_empty());
}

// ---- vanish mode ----

#[test]
fn vanish_mode_messages_go_once_seen() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "kept", None).unwrap();
    settle(&[&alice, &bob]);

    alice.set_vanish_mode(&chat, true).unwrap();
    settle(&[&alice, &bob]);
    assert!(alice.conversation(&chat).unwrap().vanish_mode && bob.conversation(&chat).unwrap().vanish_mode);
    assert!(notices(&bob, &chat).contains(&"alice turned on vanish mode".to_string()));

    alice.set_link_previews(true).unwrap();
    alice
        .send_with_preview(&chat, "gone soon youtu.be/abc", &SendOptions::default(), preview_of(VIDEO, "A film"))
        .unwrap();
    settle(&[&alice, &bob]);
    let seen = bob.messages(&chat, 50).unwrap().into_iter().find(|m| m.text == "gone soon youtu.be/abc").unwrap();
    assert!(seen.vanish);
    assert_eq!(texts(&bob, &chat), vec!["kept", "gone soon youtu.be/abc"]);
    let with_picture = |client: &Client| client.preview_picture(&chat, &seen.id).unwrap().is_some();
    assert!(with_picture(&alice) && with_picture(&bob));

    // Alice leaves the chat before Bob has seen it: her copy stays.
    alice.close_conversation(&chat).unwrap();
    assert_eq!(texts(&alice, &chat), vec!["kept", "gone soon youtu.be/abc"]);

    // Bob saw it and closed the chat: gone for him. His read receipt goes
    // even with receipts off, and Alice's copy goes when she next closes.
    bob.set_privacy_settings(messenger_core::PrivacySettings { read_receipts: false, typing_indicators: true })
        .unwrap();
    bob.mark_read(&chat).unwrap();
    bob.close_conversation(&chat).unwrap();
    assert_eq!(texts(&bob, &chat), vec!["kept"]);
    assert!(!with_picture(&bob));
    settle(&[&alice, &bob]);
    assert_eq!(texts(&alice, &chat), vec!["kept", "gone soon youtu.be/abc"]);
    alice.close_conversation(&chat).unwrap();
    assert_eq!(texts(&alice, &chat), vec!["kept"]);
    assert!(!with_picture(&alice));
    bob.set_privacy_settings(messenger_core::PrivacySettings { read_receipts: true, typing_indicators: true }).unwrap();

    // Bob answers in vanish mode too; Alice turns it off before closing:
    // everything sent in vanish mode goes for both, and new messages stay.
    bob.send_text(&chat, "secret reply", None).unwrap();
    settle(&[&alice, &bob]);
    alice.set_vanish_mode(&chat, false).unwrap();
    settle(&[&alice, &bob]);
    assert!(!bob.conversation(&chat).unwrap().vanish_mode);
    assert_eq!(texts(&alice, &chat), vec!["kept"]);
    assert_eq!(texts(&bob, &chat), vec!["kept"]);
    alice.send_text(&chat, "back to normal", None).unwrap();
    settle(&[&alice, &bob]);
    bob.close_conversation(&chat).unwrap();
    assert_eq!(texts(&bob, &chat), vec!["kept", "back to normal"]);
}

#[test]
fn vanish_mode_is_for_1_to_1_chats_and_announces_screenshots() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let _carol = net.register("carol");
    let group = alice.create_group("Three", &["bob".into(), "carol".into()], "").unwrap();
    assert!(matches!(alice.set_vanish_mode(&group, true), Err(Error::InvalidInput(_))));

    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let chat_b = bob.conversations().unwrap().into_iter().find(|c| c.title == "alice").unwrap().id;
    // Outside vanish mode a screenshot isn't announced.
    bob.report_screenshot(&chat_b).unwrap();
    settle(&[&alice, &bob]);
    assert!(!notices(&alice, &chat).iter().any(|n| n.contains("screenshot")));
    bob.set_vanish_mode(&chat_b, true).unwrap();
    bob.report_screenshot(&chat_b).unwrap();
    settle(&[&alice, &bob]);
    assert!(notices(&alice, &chat).contains(&"bob took a screenshot".to_string()), "{:?}", notices(&alice, &chat));
}

// ---- linked devices ----

/// Links a new device, named `dir`, to `existing`'s account.
fn link(net: &Devices, existing: &Client, dir: &str, name: &str) -> Client {
    let device = net.open(dir);
    let code = device.begin_link(name).unwrap();
    assert!(!device.finish_link().unwrap(), "nothing to collect before approval");
    assert_eq!(existing.link_request_name(&code).unwrap(), name);
    existing.approve_link(&code, true).unwrap();
    assert!(device.finish_link().unwrap());
    device
}

fn by_sender(client: &Client, conversation: &str) -> Vec<(String, bool, String)> {
    client
        .messages(conversation, 500)
        .unwrap()
        .into_iter()
        .filter(|m| !m.system)
        .map(|m| (m.sender, m.outgoing, m.text))
        .collect()
}

#[test]
fn a_linked_device_joins_the_chats_and_sends_as_the_account() {
    let net = Devices::new();
    let phone = net.register("alice");
    let bob = net.register("bob");
    let chat = phone.start_direct_chat("bob").unwrap();
    phone.send_text(&chat, "before the mac", None).unwrap();
    settle(&[&phone, &bob]);
    let before = phone.safety_number(&chat).unwrap();
    let notices_before = [notices(&phone, &chat), notices(&bob, &chat)];

    let mac = link(&net, &phone, "alice-mac", "Alice's Mac");
    assert_eq!(mac.account().unwrap().unwrap().username, "alice");
    settle(&[&phone, &mac, &bob]);

    // The Mac is in the chat; nobody sees an extra person or a new safety
    // number, and no notice is posted.
    assert_eq!(only_conversation(&mac), chat);
    for client in [&phone, &mac, &bob] {
        assert_eq!(member_names(client, &chat), vec!["alice", "bob"]);
        assert_eq!(client.safety_number(&chat).unwrap().digits, before.digits);
    }
    assert_eq!([notices(&phone, &chat), notices(&bob, &chat)], notices_before);
    assert!(notices(&mac, &chat).is_empty(), "{:?}", notices(&mac, &chat));
    assert_eq!(bob.conversations().unwrap().len(), 1);

    // Both devices get what bob sends; what the Mac sends is alice's, and
    // the phone shows it as its own.
    bob.send_text(&chat, "hi both", None).unwrap();
    settle(&[&phone, &mac, &bob]);
    mac.send_text(&chat, "from the mac", None).unwrap();
    settle(&[&phone, &mac, &bob]);
    // The history came across first.
    assert_eq!(texts(&mac, &chat), vec!["before the mac", "hi both", "from the mac"]);
    let on_phone = by_sender(&phone, &chat);
    assert_eq!(on_phone.last().unwrap(), &("alice".to_string(), true, "from the mac".to_string()));
    assert_eq!(by_sender(&bob, &chat).last().unwrap(), &("alice".to_string(), false, "from the mac".to_string()));
    assert_eq!(phone.conversation(&chat).unwrap().unread, 0);

    // The device list knows both, and which one this is.
    let devices = mac.devices().unwrap();
    assert_eq!(devices.len(), 2);
    assert_eq!(devices.iter().filter(|d| d.this_device).count(), 1);
    assert!(devices.iter().any(|d| d.this_device && d.name == "Alice's Mac"));
}

#[test]
fn new_chats_include_every_device_of_everyone() {
    let net = Devices::new();
    let phone = net.register("alice");
    let mac = link(&net, &phone, "alice-mac", "Mac");
    let bob = net.register("bob");
    let carol = net.register("carol");
    settle(&[&phone, &mac]);

    // Someone else starts the chat: both of alice's devices are in it.
    let from_bob = bob.start_direct_chat("alice").unwrap();
    bob.send_text(&from_bob, "hello alice", None).unwrap();
    settle(&[&phone, &mac, &bob]);
    assert_eq!(texts(&phone, &from_bob), vec!["hello alice"]);
    assert_eq!(texts(&mac, &from_bob), vec!["hello alice"]);

    // A group made on the Mac brings the phone along.
    let group = mac.create_group("Trip", &["bob".into(), "carol".into()], "").unwrap();
    mac.send_text(&group, "packing list", None).unwrap();
    settle(&[&phone, &mac, &bob, &carol]);
    assert_eq!(texts(&phone, &group), vec!["packing list"]);
    assert_eq!(member_names(&phone, &group), vec!["alice", "bob", "carol"]);
    assert_eq!(carol.conversation(&group).unwrap().member_count, 3);
}

#[test]
fn leaving_on_one_device_leaves_on_all() {
    let net = Devices::new();
    let phone = net.register("alice");
    let mac = link(&net, &phone, "alice-mac", "Mac");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let group = bob.create_group("Trip", &["alice".into(), "carol".into()], "").unwrap();
    settle(&[&phone, &mac, &bob, &carol]);
    assert!(mac.conversation(&group).unwrap().active);

    mac.leave_conversation(&group).unwrap();
    settle(&[&phone, &mac, &bob, &carol]);
    for device in [&phone, &mac] {
        assert!(!device.conversation(&group).unwrap().active);
    }
    assert_eq!(member_names(&bob, &group), vec!["bob", "carol"]);
    assert_eq!(notices(&bob, &group).iter().filter(|n| *n == "alice left").count(), 1);
    bob.send_text(&group, "just us", None).unwrap();
    settle(&[&phone, &mac, &bob, &carol]);
    assert_eq!(texts(&carol, &group), vec!["just us"]);
    assert!(texts(&phone, &group).is_empty() && texts(&mac, &group).is_empty());
}

#[test]
fn a_removed_device_is_taken_out_of_every_chat() {
    let net = Devices::new();
    let phone = net.register("alice");
    let mac = link(&net, &phone, "alice-mac", "Mac");
    let bob = net.register("bob");
    let chat = bob.start_direct_chat("alice").unwrap();
    settle(&[&phone, &mac, &bob]);

    let devices = phone.devices().unwrap();
    let this = devices.iter().find(|d| d.this_device).unwrap();
    assert!(matches!(phone.remove_device(&this.device_id), Err(Error::InvalidInput(_))));
    let other = devices.iter().find(|d| !d.this_device).unwrap();
    phone.remove_device(&other.device_id).unwrap();
    settle(&[&phone, &bob]);
    assert_eq!(phone.devices().unwrap().len(), 1);

    // The Mac can't sign as the account any more, and what bob sends next
    // isn't for it.
    assert!(mac.devices().is_err());
    let _ = mac.sync(0);
    assert!(!mac.conversation(&chat).unwrap().active);
    bob.send_text(&chat, "phone only", None).unwrap();
    settle(&[&phone, &bob]);
    let _ = mac.sync(0);
    assert_eq!(texts(&phone, &chat), vec!["phone only"]);
    assert!(texts(&mac, &chat).is_empty());
    assert_eq!(member_names(&bob, &chat), vec!["alice", "bob"]);
    assert!(bob.conversation(&chat).unwrap().active);
}

#[test]
fn a_link_code_from_another_server_is_refused() {
    let net = Devices::new();
    let other = Devices::new();
    let phone = net.register("alice");
    let stranger = other.open("mac");
    let code = stranger.begin_link("Mac").unwrap();
    assert!(matches!(phone.approve_link(&code, true), Err(Error::InvalidInput(_))));
    assert!(matches!(phone.approve_link("not a code", true), Err(Error::InvalidInput(_))));
}

#[test]
fn a_linked_device_brings_the_history_across_or_starts_fresh() {
    let net = Devices::new();
    let phone = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let chat = phone.start_direct_chat("bob").unwrap();
    phone.send_text(&chat, "old news", None).unwrap();
    settle(&[&phone, &bob]);
    bob.send_text(&chat, "older reply", None).unwrap();
    // A chat that already ended comes across too, as an ended chat.
    let ended = phone.start_direct_chat("carol").unwrap();
    phone.send_text(&ended, "bye carol", None).unwrap();
    settle(&[&phone, &bob, &carol]);
    phone.set_pinned(&chat, true).unwrap();
    phone.leave_conversation(&ended).unwrap();
    settle(&[&phone, &bob, &carol]);

    let mac = link(&net, &phone, "alice-mac", "Mac");
    // The history is there before the chats bring the Mac in.
    assert_eq!(texts(&mac, &chat), vec!["old news", "older reply"]);
    assert!(!mac.conversation(&chat).unwrap().active);
    assert!(mac.conversation(&chat).unwrap().pinned);
    settle(&[&phone, &mac, &bob]);
    // Then it's a chat like any other, history first.
    assert!(mac.conversation(&chat).unwrap().active);
    bob.send_text(&chat, "new", None).unwrap();
    settle(&[&phone, &mac, &bob]);
    assert_eq!(texts(&mac, &chat), vec!["old news", "older reply", "new"]);
    assert_eq!(texts(&mac, &ended), vec!["bye carol"]);
    assert!(!mac.conversation(&ended).unwrap().active);
    // Only the chats: the devices' own group isn't one.
    assert_eq!(mac.conversations().unwrap().len(), 2);
    assert_eq!(phone.conversations().unwrap().len(), 2);

    // Starting fresh brings nothing across.
    let tablet = net.open("alice-tablet");
    let code = tablet.begin_link("Tablet").unwrap();
    phone.approve_link(&code, false).unwrap();
    assert!(tablet.finish_link().unwrap());
    assert!(tablet.conversations().unwrap().is_empty());
    settle(&[&phone, &mac, &tablet, &bob]);
    assert_eq!(tablet.conversations().unwrap().len(), 1);
    assert!(texts(&tablet, &chat).is_empty());
}

#[test]
fn chat_settings_blocks_and_read_marks_reach_every_device() {
    let net = Devices::new();
    let phone = net.register("alice");
    let bob = net.register("bob");
    let chat = bob.start_direct_chat("alice").unwrap();
    bob.send_text(&chat, "hi", None).unwrap();
    settle(&[&phone, &bob]);
    let mac = link(&net, &phone, "alice-mac", "Mac");
    settle(&[&phone, &mac, &bob]);

    phone.set_pinned(&chat, true).unwrap();
    phone.mute_conversation(&chat, Some(messenger_core::MUTED_FOREVER)).unwrap();
    phone.set_locked(&chat, true).unwrap();
    phone.set_icon(&chat, Some("bolt")).unwrap();
    phone.set_card_colour(&chat, Some("lilac")).unwrap();
    settle(&[&phone, &mac]);
    let on_mac = mac.conversation(&chat).unwrap();
    assert!(on_mac.pinned && on_mac.locked && on_mac.muted_until_ms.is_some(), "{on_mac:?}");
    assert_eq!((on_mac.icon.as_deref(), on_mac.card_colour.as_deref()), (Some("bolt"), Some("lilac")));
    // An emoji of many parts fits, a sentence doesn't, and there's a way back.
    mac.set_icon(&chat, Some("👨‍👩‍👧‍👦")).unwrap();
    mac.set_icon(&chat, Some(&"heart ".repeat(20))).unwrap_err();
    settle(&[&phone, &mac]);
    assert_eq!(phone.conversation(&chat).unwrap().icon.as_deref(), Some("👨‍👩‍👧‍👦"));
    phone.set_icon(&chat, None).unwrap();
    settle(&[&phone, &mac]);
    assert_eq!(mac.conversation(&chat).unwrap().icon, None);
    // The colour is a choice of its own.
    assert_eq!(mac.conversation(&chat).unwrap().card_colour.as_deref(), Some("lilac"));
    mac.set_card_colour(&chat, None).unwrap();
    settle(&[&phone, &mac]);
    assert_eq!(phone.conversation(&chat).unwrap().card_colour, None);

    mac.set_archived(&chat, true).unwrap();
    mac.set_blocked("bob", true).unwrap();
    settle(&[&phone, &mac]);
    let on_phone = phone.conversation(&chat).unwrap();
    assert!(on_phone.archived && !on_phone.pinned);
    assert_eq!(phone.blocked_users().unwrap(), vec!["bob"]);
    mac.set_blocked("bob", false).unwrap();
    settle(&[&phone, &mac]);
    assert!(phone.blocked_users().unwrap().is_empty());

    // Read on the Mac is read on the phone.
    bob.send_text(&chat, "are you there", None).unwrap();
    settle(&[&phone, &mac, &bob]);
    assert!(phone.conversation(&chat).unwrap().unread > 0);
    mac.mark_read(&chat).unwrap();
    settle(&[&phone, &mac]);
    assert_eq!(phone.conversation(&chat).unwrap().unread, 0);
}

#[test]
fn signing_out_a_linked_device_leaves_the_others_in() {
    let net = Devices::new();
    let phone = net.register("alice");
    let bob = net.register("bob");
    let chat = bob.start_direct_chat("alice").unwrap();
    settle(&[&phone, &bob]);
    let mac = link(&net, &phone, "alice-mac", "Mac");
    settle(&[&phone, &mac, &bob]);

    mac.remove_from_device().unwrap();
    settle(&[&phone, &bob]);
    assert_eq!(phone.devices().unwrap().len(), 1);
    assert!(phone.conversation(&chat).unwrap().active);
    assert!(!notices(&bob, &chat).iter().any(|n| n.contains("left")), "{:?}", notices(&bob, &chat));
    bob.send_text(&chat, "still here?", None).unwrap();
    settle(&[&phone, &bob]);
    assert_eq!(texts(&phone, &chat), vec!["still here?"]);
}

#[test]
fn resetting_the_identity_signs_out_every_other_device() {
    let net = Devices::new();
    let phone = net.open("alice");
    let recovery_key = phone.register("alice").unwrap().recovery_key;
    let bob = net.register("bob");
    let chat = bob.start_direct_chat("alice").unwrap();
    bob.send_text(&chat, "hello", None).unwrap();
    settle(&[&phone, &bob]);
    let stolen = link(&net, &phone, "alice-mac", "Mac");
    settle(&[&phone, &stolen, &bob]);
    let before = bob.safety_number(&chat).unwrap();

    assert!(phone.reset_identity("not the key").is_err());
    assert!(phone.conversation(&chat).unwrap().active);
    phone.reset_identity(&recovery_key).unwrap();
    settle(&[&phone, &bob, &stolen]);

    // The old chat ended for everyone; its messages stay on the phone.
    assert!(!bob.conversation(&chat).unwrap().active);
    assert!(!phone.conversation(&chat).unwrap().active);
    assert_eq!(texts(&phone, &chat), vec!["hello"]);
    assert!(stolen.devices().is_err());
    assert_eq!(phone.devices().unwrap().len(), 1);

    // A new chat carries on from the old one, with a new safety number.
    let again = bob.start_direct_chat("alice").unwrap();
    bob.send_text(&again, "is this really you?", None).unwrap();
    settle(&[&phone, &bob, &stolen]);
    let on_phone = only_active(&phone);
    assert_eq!(texts(&phone, &on_phone).last().unwrap(), "is this really you?");
    assert_ne!(bob.safety_number(&again).unwrap().digits, before.digits);
    assert!(texts(&stolen, &again).is_empty());
    // Bob is told, and the chat shows the change until he compares numbers.
    assert!(bob.conversation(&again).unwrap().safety_changed_ms.is_some());
    assert!(
        notices(&bob, &again).iter().any(|n| n.contains("safety number with alice changed")),
        "{:?}",
        notices(&bob, &again)
    );
    bob.mark_safety_checked(&again).unwrap();
    assert!(bob.conversation(&again).unwrap().safety_changed_ms.is_none());
}

#[test]
fn groups_keep_their_colour_and_can_be_renamed() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    assert!(alice.create_group("Trip", &["bob".into()], "teal").is_err());
    let group = alice.create_group("Trip", &["bob".into()], "lilac").unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(bob.conversation(&group).unwrap().colour, "lilac");

    bob.rename_group(&group, "Goa Trip").unwrap();
    settle(&[&alice, &bob]);
    for client in [&alice, &bob] {
        let chat = client.conversation(&group).unwrap();
        assert_eq!(chat.title, "Goa Trip");
        assert_eq!(chat.colour, "lilac");
    }
    assert!(
        notices(&alice, &group).iter().any(|n| n == "bob renamed the group “Goa Trip”"),
        "{:?}",
        notices(&alice, &group)
    );
    assert!(alice.rename_group(&group, "  ").is_err());
}

#[test]
fn forwarding_sends_a_fresh_copy_to_each_chat() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let with_bob = alice.start_direct_chat("bob").unwrap();
    let with_carol = alice.start_direct_chat("carol").unwrap();
    let group = alice.create_group("All", &["bob".into(), "carol".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    let id = bob.send_text(&with_bob, "see you at 8", None).unwrap();
    settle(&[&alice, &bob]);

    let sent = alice.forward_message(&with_bob, &id, &[with_carol.clone(), group.clone()]).unwrap();
    assert_eq!(sent.len(), 2);
    settle(&[&alice, &bob, &carol]);
    assert_eq!(texts(&carol, &with_carol), vec!["see you at 8"]);
    assert!(carol.messages(&with_carol, 10).unwrap().iter().any(|m| m.text == "see you at 8" && m.forwarded));
    assert!(!bob.messages(&with_bob, 10).unwrap().iter().any(|m| m.forwarded));
    assert!(texts(&bob, &group).contains(&"see you at 8".to_string()));
    let six: Vec<String> = (0..6).map(|_| with_carol.clone()).collect();
    assert!(alice.forward_message(&with_bob, &id, &six).is_err());
}

fn only_active(client: &Client) -> String {
    let active: Vec<_> = client.conversations().unwrap().into_iter().filter(|c| c.active).collect();
    assert_eq!(active.len(), 1, "{active:?}");
    active[0].id.clone()
}

/// The server lets go of everything it has, as it does with messages kept
/// past its limit (30 days by default).
fn forget_everything(net: &Devices) {
    let soon = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 + 1000;
    messenger_server::forget_messages_before(&net.server.db, soon).unwrap();
}

#[test]
fn someone_taken_out_of_a_group_can_be_added_again() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let group = alice.create_group("Trip", &["bob".into(), "carol".into()], "").unwrap();
    alice.send_text(&group, "before", None).unwrap();
    settle(&[&alice, &bob, &carol]);
    alice.remove_member(&group, "carol").unwrap();
    settle(&[&alice, &bob, &carol]);
    assert!(!carol.conversation(&group).unwrap().active);

    alice.add_members(&group, &["carol".into()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert!(carol.conversation(&group).unwrap().active);
    assert!(notices(&carol, &group).contains(&"alice added you again".to_string()), "{:?}", notices(&carol, &group));
    alice.send_text(&group, "welcome back", None).unwrap();
    settle(&[&alice, &bob, &carol]);
    carol.send_text(&group, "glad to be back", None).unwrap();
    settle(&[&alice, &bob, &carol]);
    // What she had stays, and the chat carries on both ways.
    assert_eq!(texts(&carol, &group), vec!["before", "welcome back", "glad to be back"]);
    assert_eq!(texts(&bob, &group).last().map(String::as_str), Some("glad to be back"));
}

#[test]
fn messages_gone_before_a_device_came_back_are_noted() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "first", None).unwrap();
    settle(&[&alice, &bob]);
    // Bob is away; what alice says is gone before he's back.
    alice.send_text(&chat, "while you were out", None).unwrap();
    settle(&[&alice]);
    forget_everything(&net);
    settle(&[&bob]);
    let summary = bob.conversation(&chat).unwrap();
    assert!(summary.active && !summary.fell_behind);
    assert!(notices(&bob, &chat).iter().any(|n| n.contains("were lost")), "{:?}", notices(&bob, &chat));
    assert_eq!(texts(&bob, &chat), vec!["first"]);
    // The chat carries on, and the news comes once.
    alice.send_text(&chat, "still here", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&bob, &chat), vec!["first", "still here"]);
    assert_eq!(notices(&bob, &chat).iter().filter(|n| n.contains("were lost")).count(), 1);
}

#[test]
fn a_device_away_too_long_falls_behind_in_a_group_until_added_again() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let dave = net.register("dave");
    let group = alice.create_group("Trip", &["bob".into(), "carol".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    // While bob is away the group changes, and that's gone before he's back.
    alice.add_members(&group, &["dave".into()]).unwrap();
    alice.send_text(&group, "dave's here", None).unwrap();
    settle(&[&alice, &carol, &dave]);
    forget_everything(&net);
    settle(&[&bob]);
    let summary = bob.conversation(&group).unwrap();
    assert!(summary.fell_behind, "{summary:?}");
    assert!(
        notices(&bob, &group).iter().any(|n| n.contains("missed changes to this group")),
        "{:?}",
        notices(&bob, &group)
    );
    assert!(matches!(bob.send_text(&group, "hello?", None), Err(Error::FellBehind)));

    // Carol takes him out and adds him again: he's back.
    carol.remove_member(&group, "bob").unwrap();
    settle(&[&alice, &carol, &dave]);
    carol.add_members(&group, &["bob".into()]).unwrap();
    settle(&[&alice, &bob, &carol, &dave]);
    let summary = bob.conversation(&group).unwrap();
    assert!(summary.active && !summary.fell_behind, "{summary:?}");
    bob.send_text(&group, "back", None).unwrap();
    settle(&[&alice, &bob, &carol, &dave]);
    assert_eq!(texts(&dave, &group).last().map(String::as_str), Some("back"));
}

#[test]
fn a_one_to_one_chat_fallen_behind_in_starts_again() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "hi", None).unwrap();
    settle(&[&alice, &bob]);
    // While bob is away, alice links a laptop, which changes every chat of
    // hers, and that's gone before he's back.
    let laptop = link(&net, &alice, "alice-laptop", "Laptop");
    settle(&[&alice, &laptop]);
    forget_everything(&net);
    settle(&[&bob]);
    assert!(bob.conversation(&chat).unwrap().fell_behind);
    assert!(matches!(bob.send_text(&chat, "?", None), Err(Error::FellBehind)));

    let fresh = bob.start_over(&chat).unwrap();
    assert_ne!(fresh, chat);
    bob.send_text(&fresh, "sorry, I was away", None).unwrap();
    settle(&[&alice, &laptop, &bob]);
    settle(&[&alice, &laptop, &bob]);
    // Everyone is in the new chat, with the old one folded into it.
    for client in [&alice, &laptop, &bob] {
        assert_eq!(only_conversation(client), fresh);
        let said = texts(client, &fresh);
        assert!(said.contains(&"sorry, I was away".to_string()), "{said:?}");
    }
    assert!(texts(&alice, &fresh).contains(&"hi".to_string()));
    assert!(texts(&bob, &fresh).contains(&"hi".to_string()));
    alice.send_text(&fresh, "welcome back", None).unwrap();
    settle(&[&alice, &laptop, &bob]);
    assert_eq!(texts(&bob, &fresh).last().map(String::as_str), Some("welcome back"));
}

#[test]
fn everyone_in_a_chat_sees_the_same_check() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    let group = alice.create_group("Trip", &["bob".into()], "").unwrap();
    settle(&[&alice, &bob]);
    let before = alice.chat_check(&group).unwrap();
    assert_eq!(bob.chat_check(&group).unwrap(), before);
    assert_eq!(before.code.len(), 11, "{}", before.code);

    // A change to the chat moves everyone on, together.
    alice.add_members(&group, &["carol".into()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    let after = alice.chat_check(&group).unwrap();
    assert!(after.epoch > before.epoch);
    assert_ne!(after.code, before.code);
    for client in [&bob, &carol] {
        assert_eq!(client.chat_check(&group).unwrap(), after);
    }

    // 1:1 chats too, each its own.
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(alice.chat_check(&chat).unwrap(), bob.chat_check(&chat).unwrap());
    assert_ne!(alice.chat_check(&chat).unwrap().code, after.code);
}

#[test]
fn history_a_stopped_link_left_behind_is_swept() {
    let net = Devices::new();
    drop(net.register("alice"));
    // What an older version could leave if it stopped while linking.
    let transit = net.dir.path().join("alice").join("transit");
    std::fs::create_dir_all(&transit).unwrap();
    std::fs::write(transit.join("history-00aa.json"), br#"{"every":"chat"}"#).unwrap();
    std::fs::write(transit.join("out-0011-0"), b"an upload still going").unwrap();
    let _alice = net.open("alice");
    assert!(!transit.join("history-00aa.json").exists());
    assert!(transit.join("out-0011-0").exists(), "other transfers are left alone");
}

#[test]
fn an_encrypted_database_works_the_same_and_stays_encrypted() {
    let net = Devices::new();
    let key = [9u8; 32];
    let dir = net.dir.path().join("alice");
    let open = |key: Option<&[u8]>| Client::open_with_key(&dir, &net.server.url, key);
    let alice = open(Some(&key)).unwrap();
    alice.register("alice").unwrap();
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "sealed at rest", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&bob, &chat), vec!["sealed at rest"]);
    drop(alice);

    // On disk it can't be read without the key, and can with it.
    assert!(open(None).is_err());
    assert!(open(Some(&[1u8; 32])).is_err());
    let alice = open(Some(&key)).unwrap();
    assert_eq!(texts(&alice, &chat), vec!["sealed at rest"]);
    bob.send_text(&chat, "still works", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(texts(&alice, &chat), vec!["sealed at rest", "still works"]);

    // Wiping the device leaves an empty database, still encrypted.
    alice.wipe_this_device().unwrap();
    drop(alice);
    assert!(open(None).is_err());
    assert!(open(Some(&key)).unwrap().account().unwrap().is_none());
}

/// The start of a JPEG of this size, as far as its frame.
fn small_jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut file = vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8];
    file.extend(height.to_be_bytes());
    file.extend(width.to_be_bytes());
    file.extend([1, 1, 0x11, 0, 0xFF, 0xD9]);
    file
}

fn preview_of(url: &str, title: &str) -> Option<NewPreview> {
    Some(NewPreview {
        url: url.into(),
        title: title.into(),
        description: "A channel".into(),
        picture: Some(small_jpeg(480, 270)),
    })
}

/// The preview shown with the message that says `text`.
fn preview_with(client: &Client, chat: &str, text: &str) -> Option<LinkPreview> {
    let messages = client.messages(chat, 500).unwrap();
    messages.into_iter().find(|m| m.text == text).unwrap_or_else(|| panic!("no message says {text}")).preview
}

fn has_picture(client: &Client, chat: &str, text: &str) -> bool {
    let messages = client.messages(chat, 500).unwrap();
    let id = messages.into_iter().find(|m| m.text == text).unwrap().id;
    client.preview_picture(chat, &id).unwrap().is_some()
}

const VIDEO: &str = "https://youtu.be/abc";

#[test]
fn a_links_preview_comes_from_its_sender() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    assert!(!alice.link_previews().unwrap() && !bob.link_previews().unwrap(), "off until they're turned on");

    // Off: nothing is read, and nothing goes along or shows.
    assert!(alice.read_link(VIDEO).is_err());
    alice.send_with_preview(&chat, "one youtu.be/abc", &SendOptions::default(), preview_of(VIDEO, "Off")).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(preview_with(&alice, &chat, "one youtu.be/abc"), None);
    bob.set_link_previews(true).unwrap();
    let chip = preview_with(&bob, &chat, "one youtu.be/abc").unwrap();
    assert_eq!((chip.site, &*chip.site_name, &*chip.title, chip.from_page), (Site::YouTube, "YouTube", "Video", false));
    assert!(!has_picture(&bob, &chat, "one youtu.be/abc"));

    // On: what alice's device read goes along, picture and all.
    alice.set_link_previews(true).unwrap();
    alice.send_with_preview(&chat, "two youtu.be/abc", &SendOptions::default(), preview_of(VIDEO, "A film")).unwrap();
    settle(&[&alice, &bob]);
    for client in [&alice, &bob] {
        let card = preview_with(client, &chat, "two youtu.be/abc").unwrap();
        assert_eq!((&*card.url, &*card.title, &*card.description), (VIDEO, "A film", "A channel"));
        assert_eq!((card.site, card.width, card.height, card.from_page), (Site::YouTube, 480, 270, true));
        assert!(has_picture(client, &chat, "two youtu.be/abc"));
    }
    // It arrives with previews off too, and shows once they're on.
    bob.set_link_previews(false).unwrap();
    assert_eq!(preview_with(&bob, &chat, "two youtu.be/abc"), None);
    bob.set_link_previews(true).unwrap();
    assert!(preview_with(&bob, &chat, "two youtu.be/abc").unwrap().from_page);

    // A preview for something that isn't in the text stays behind.
    let elsewhere = preview_of("https://evil.com/", "Your bank");
    alice.send_with_preview(&chat, "three youtu.be/abc", &SendOptions::default(), elsewhere).unwrap();
    alice.send_with_preview(&chat, "no link at all", &SendOptions::default(), preview_of(VIDEO, "A film")).unwrap();
    settle(&[&alice, &bob]);
    assert!(!preview_with(&bob, &chat, "three youtu.be/abc").unwrap().from_page);
    assert_eq!(preview_with(&bob, &chat, "no link at all"), None);
}

/// A message that came without a preview gets one from the reader's own
/// device. What isn't to be read is said without contacting anyone: these
/// tests have no internet.
#[test]
fn a_missing_preview_is_made_by_the_reader() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    alice.send_text(&chat, "one youtu.be/abc", None).unwrap();
    alice.send_text(&chat, "two example.com/page", None).unwrap();
    alice.send_text(&chat, "three `youtu.be/abc`", None).unwrap();
    alice.send_text(&chat, "four amzn.to/abc", None).unwrap();
    settle(&[&alice, &bob]);
    let id = |text: &str| bob.messages(&chat, 500).unwrap().into_iter().find(|m| m.text == text).unwrap().id;
    let one = id("one youtu.be/abc");

    // Off: nothing is read, and nothing is kept.
    assert_eq!(bob.read_link_of(&chat, &one).unwrap(), None);
    bob.keep_preview(&chat, &one, preview_of(VIDEO, "Off").unwrap()).unwrap();
    bob.set_link_previews(true).unwrap();
    assert!(!preview_with(&bob, &chat, "one youtu.be/abc").unwrap().from_page);

    // Never for a site that could be the sender's, for a link in code, or for
    // one that counts who opens it.
    for text in ["two example.com/page", "three `youtu.be/abc`", "four amzn.to/abc"] {
        assert_eq!(bob.read_link_of(&chat, &id(text)).unwrap(), None, "{text}");
    }

    // What was found stays with the message, on this device only.
    bob.keep_preview(&chat, &one, preview_of(VIDEO, "A film").unwrap()).unwrap();
    let card = preview_with(&bob, &chat, "one youtu.be/abc").unwrap();
    assert_eq!((&*card.title, card.width, card.from_page), ("A film", 480, true));
    assert!(has_picture(&bob, &chat, "one youtu.be/abc"));
    assert_eq!(bob.read_link_of(&chat, &one).unwrap(), None, "there is one now");
    alice.set_link_previews(true).unwrap();
    settle(&[&alice, &bob]);
    assert!(!preview_with(&alice, &chat, "one youtu.be/abc").unwrap().from_page);

    // Not for something else, and not once the message is gone.
    bob.keep_preview(&chat, &id("two example.com/page"), preview_of(VIDEO, "A film").unwrap()).unwrap();
    assert!(!preview_with(&bob, &chat, "two example.com/page").unwrap().from_page);
    alice.delete_message(&chat, &one).unwrap();
    settle(&[&alice, &bob]);
    bob.keep_preview(&chat, &one, preview_of(VIDEO, "A film").unwrap()).unwrap();
    assert!(!bob.preview_picture(&chat, &one).unwrap().is_some());
}

#[test]
fn a_links_preview_goes_where_its_message_goes() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let carol = net.register("carol");
    for client in [&alice, &bob, &carol] {
        client.set_link_previews(true).unwrap();
    }
    let chat = alice.start_direct_chat("bob").unwrap();
    let group = bob.create_group("All", &["alice".into(), "carol".into()], "").unwrap();
    settle(&[&alice, &bob, &carol]);
    let send = |text: &str| {
        alice.send_with_preview(&chat, text, &SendOptions::default(), preview_of(VIDEO, "A film")).unwrap()
    };
    let sent = send("look youtu.be/abc");
    let edited = send("wait youtu.be/abc");
    let deleted = send("oops youtu.be/abc");
    let thread = alice.send_with_preview(
        &chat,
        "same youtu.be/abc",
        &SendOptions::in_thread(&sent),
        preview_of(VIDEO, "A film"),
    );
    settle(&[&alice, &bob, &carol]);

    // In a thread, forwarded, and on a device linked later.
    let replies = bob.thread_messages(&chat, &sent, 10).unwrap();
    assert_eq!(replies.last().unwrap().id, thread.unwrap());
    assert!(replies.last().unwrap().preview.as_ref().unwrap().from_page);
    bob.forward_message(&chat, &sent, std::slice::from_ref(&group)).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(preview_with(&carol, &group, "look youtu.be/abc").unwrap().title, "A film");
    assert!(has_picture(&carol, &group, "look youtu.be/abc"));
    let mac = link(&net, &alice, "alice-mac", "Mac");
    assert!(!mac.link_previews().unwrap(), "each device has its own switch");
    mac.set_link_previews(true).unwrap();
    assert_eq!(preview_with(&mac, &chat, "look youtu.be/abc").unwrap().title, "A film");
    assert!(has_picture(&mac, &chat, "look youtu.be/abc"));
    settle(&[&alice, &bob, &carol, &mac]);

    // An edit that keeps the link keeps the preview; one that doesn't, or
    // deleting the message, takes it away.
    alice.edit_message(&chat, &sent, "watch youtu.be/abc").unwrap();
    alice.edit_message(&chat, &edited, "never mind").unwrap();
    alice.delete_message(&chat, &deleted).unwrap();
    settle(&[&alice, &bob, &mac]);
    for client in [&alice, &bob, &mac] {
        assert!(preview_with(client, &chat, "watch youtu.be/abc").unwrap().from_page);
        assert_eq!(preview_with(client, &chat, "never mind"), None);
        assert!(client.preview_picture(&chat, &sent).unwrap().is_some());
        assert!(client.preview_picture(&chat, &edited).unwrap().is_none());
        assert!(client.preview_picture(&chat, &deleted).unwrap().is_none());
    }
    // Clearing the chat takes the rest.
    bob.clear_conversation(&chat).unwrap();
    assert!(bob.preview_picture(&chat, &sent).unwrap().is_none());
}

// ---- the chat backup ----

const DAY: i64 = 24 * 60 * 60 * 1000;

/// Someone who loses their only phone, and has the recovery key and nothing
/// else.
#[test]
fn a_reinstall_brings_the_chats_back() {
    let net = Devices::new();
    let old = net.open("alice-old");
    let (bob, carol) = (net.open("bob"), net.open("carol"));
    for client in [&old, &bob, &carol] {
        client.play_knowing_rules(true);
    }
    let recovery_key = old.register("alice").unwrap().recovery_key;
    bob.register("bob").unwrap();
    carol.register("carol").unwrap();
    // At sign-up nothing has to be typed.
    assert!(old.backup_status().unwrap().has_key);
    old.confirm_recovery_key_saved().unwrap();

    let chat = old.start_direct_chat("bob").unwrap();
    let trip = bob.create_group("Trip", &["alice".into(), "carol".into()], "").unwrap();
    let left = carol.create_group("Left", &["alice".into(), "bob".into()], "").unwrap();
    settle(&[&old, &bob, &carol]);
    old.send_text(&chat, "remember this", None).unwrap();
    carol.send_text(&trip, "ferry at nine", None).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let (path, photo) = made_up_file(scratch.path(), "IMG_1.jpg", 70_000, 2);
    let picture = file(path, AttachmentKind::Photo, "image/jpeg", "IMG_1.jpg");
    bob.send_media(&chat, "the jetty", vec![picture], &SendOptions::default()).unwrap();
    bob.send_pending().unwrap();
    old.leave_conversation(&left).unwrap();
    settle(&[&old, &bob, &carol]);
    old.set_locked(&trip, true).unwrap();
    // What disappears isn't in a backup.
    bob.set_message_timer(&trip, 3600).unwrap();
    settle(&[&bob, &old, &carol]);
    carol.send_text(&trip, "a secret", None).unwrap();
    settle(&[&carol, &old, &bob]);
    assert!(texts(&old, &trip).contains(&"a secret".into()));

    old.turn_on_backup(None).unwrap();
    let status = old.backup_status().unwrap();
    assert!(status.on && status.last_at_ms.is_some() && status.size > 0 && status.trouble.is_none(), "{status:?}");
    // The server has nothing that can be read.
    for held in server_files(&net.server) {
        for word in ["remember this", "ferry at nine", "bob"] {
            assert!(!held.windows(word.len()).any(|w| w == word.as_bytes()));
        }
    }
    drop(old);

    let new = net.open("alice-new");
    new.play_knowing_rules(true);
    new.recover("alice", &recovery_key).unwrap();
    let status = new.backup_status().unwrap();
    assert!(status.on && !status.restoring && status.trouble.is_none(), "{status:?}");
    assert_eq!(texts(&new, &chat), ["remember this", "the jetty"]);
    assert_eq!(texts(&new, &trip), ["ferry at nine"]);
    let find = |id: &str| new.conversation(id).unwrap();
    assert!(find(&chat).restored && find(&trip).restored && find(&trip).locked);
    // A group that was left isn't one to be let back into.
    assert!(!find(&left).restored);
    let with_photo = new.messages(&chat, 10).unwrap().into_iter().find(|m| m.text == "the jetty").unwrap();
    let path = new.download_attachment(&chat, &with_photo.id, 0).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), photo);

    // The 1:1 chat goes on, as one chat, for both.
    let goes_on = new.start_over(&chat).unwrap();
    new.send_text(&goes_on, "new phone", None).unwrap();
    settle(&[&new, &bob, &carol]);
    for client in [&new, &bob] {
        let chat = client.current_conversation_id(&goes_on).unwrap();
        assert_eq!(texts(client, &chat), ["remember this", "the jetty", "new phone"]);
        let one = client.conversations().unwrap().into_iter().filter(|c| c.kind == ConversationKind::Direct).count();
        assert_eq!(one, 1);
    }
    assert!(!new.conversation(&goes_on).unwrap().restored);

    // The group goes on once someone adds her again, with what was said.
    bob.add_members(&trip, &["alice".into()]).unwrap();
    settle(&[&bob, &new, &carol]);
    carol.send_text(&trip, "you're back", None).unwrap();
    settle(&[&carol, &new]);
    let trip = new.conversation(&trip).unwrap();
    assert!(trip.active && !trip.restored && trip.locked);
    let said = texts(&new, &trip.id);
    assert!(said.contains(&"ferry at nine".into()) && said.contains(&"you're back".into()), "{said:?}");
}

#[test]
fn backups_are_made_once_a_day_if_anything_changed() {
    let net = Devices::new();
    let alice = net.register("alice");
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    assert!(!alice.sync(0).unwrap().backup_due, "it's off until it's turned on");
    alice.turn_on_backup(None).unwrap();
    let first = server_files(&net.server);
    assert_eq!(first.len(), 1);

    alice.send_text(&chat, "one more", None).unwrap();
    assert!(!alice.sync(0).unwrap().backup_due);
    alice.skip_time(DAY);
    assert!(alice.sync(0).unwrap().backup_due);
    alice.send_pending().unwrap();
    let second = server_files(&net.server);
    assert_eq!(second.len(), 1, "the one before is gone");
    assert_ne!(first, second);
    assert!(!alice.sync(0).unwrap().backup_due);

    // Nothing new: nothing goes up.
    alice.skip_time(DAY);
    alice.send_pending().unwrap();
    assert_eq!(server_files(&net.server), second);
    assert!(!alice.sync(0).unwrap().backup_due);

    alice.turn_off_backup().unwrap();
    assert!(server_files(&net.server).is_empty());
    alice.skip_time(DAY);
    assert!(!alice.sync(0).unwrap().backup_due);
}

/// With no signal just when the account is recovered, the chats come later,
/// and no empty backup takes the place of the one that has them.
#[test]
fn a_backup_isnt_replaced_before_it_came_back() {
    let net = Devices::new();
    let old = net.open("old");
    let recovery_key = old.register("alice").unwrap().recovery_key;
    let bob = net.register("bob");
    let chat = old.start_direct_chat("bob").unwrap();
    old.send_text(&chat, "keep me", None).unwrap();
    settle(&[&old, &bob]);
    old.turn_on_backup(None).unwrap();

    // The file can't be read for now.
    let held = net.server.blobs.with_file_name("elsewhere");
    let backup = blob_paths(&net.server).remove(0);
    std::fs::rename(&backup, &held).unwrap();
    std::fs::create_dir(&backup).unwrap();
    let new = net.open("new");
    new.recover("alice", &recovery_key).unwrap();
    std::fs::remove_dir(&backup).unwrap();
    std::fs::rename(&held, &backup).unwrap();

    let status = new.backup_status().unwrap();
    assert!(status.restoring || status.trouble.is_some(), "{status:?}");
    if status.restoring {
        assert!(matches!(new.turn_on_backup(None), Err(Error::InvalidInput(_))));
        new.skip_time(DAY);
        new.send_pending().unwrap();
    } else {
        new.turn_on_backup(None).unwrap();
    }
    assert_eq!(texts(&new, &chat), ["keep me"]);
    assert!(new.backup_status().unwrap().on);
}

#[test]
fn a_new_recovery_key_opens_the_next_backup() {
    let net = Devices::new();
    let alice = net.open("alice");
    let first_key = alice.register("alice").unwrap().recovery_key;
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "hello", None).unwrap();
    settle(&[&alice, &bob]);
    alice.turn_on_backup(None).unwrap();

    let second_key = alice.new_recovery_key().unwrap();
    assert!(server_files(&net.server).is_empty(), "the old key opens nothing any more");
    assert!(alice.sync(0).unwrap().backup_due);
    alice.send_pending().unwrap();

    let new = net.open("new");
    assert!(matches!(new.recover("alice", &first_key), Err(Error::BadRecoveryKey)));
    new.recover("alice", &second_key).unwrap();
    assert_eq!(texts(&new, &chat), ["hello"]);
}

/// A phone that signed up before there were backups, or a linked one, has to
/// be told the recovery key once.
#[test]
fn another_device_takes_the_backups_over_only_when_asked() {
    let net = Devices::new();
    let phone = net.open("phone");
    let recovery_key = phone.register("alice").unwrap().recovery_key;
    let bob = net.register("bob");
    let laptop = link(&net, &phone, "laptop", "Laptop");
    let chat = phone.start_direct_chat("bob").unwrap();
    settle(&[&phone, &laptop, &bob]);
    phone.turn_on_backup(None).unwrap();

    assert!(!laptop.backup_status().unwrap().has_key);
    assert!(matches!(laptop.turn_on_backup(None), Err(Error::BadRecoveryKey)));
    let wrong = "abcd ".repeat(16);
    assert!(matches!(laptop.turn_on_backup(Some(&wrong)), Err(Error::BadRecoveryKey)));
    assert!(!laptop.backup_status().unwrap().on);
    laptop.turn_on_backup(Some(&recovery_key)).unwrap();
    assert!(laptop.backup_status().unwrap().on);

    // The phone notices, and stops.
    bob.send_text(&chat, "news", None).unwrap();
    settle(&[&bob, &phone, &laptop]);
    phone.skip_time(DAY);
    phone.send_pending().unwrap();
    let status = phone.backup_status().unwrap();
    assert!(!status.on);
    assert_eq!(status.trouble, Some(messenger_core::BackupTrouble::Elsewhere));

    // A new key made on the phone: the laptop has to be told that too.
    let new_key = phone.new_recovery_key().unwrap();
    laptop.skip_time(DAY);
    laptop.send_pending().unwrap();
    let status = laptop.backup_status().unwrap();
    assert!(!status.on && !status.has_key);
    assert_eq!(status.trouble, Some(messenger_core::BackupTrouble::NeedsKey));
    laptop.turn_on_backup(Some(&new_key)).unwrap();
    assert_eq!(laptop.backup_status().unwrap().trouble, None);
}

/// Taking over brings in what the other device's backup has. If that can't be
/// read just now, it isn't replaced either.
#[test]
fn a_backup_that_cant_be_read_for_now_isnt_replaced() {
    let net = Devices::new();
    let phone = net.open("phone");
    let recovery_key = phone.register("alice").unwrap().recovery_key;
    let bob = net.register("bob");
    let chat = phone.start_direct_chat("bob").unwrap();
    phone.send_text(&chat, "only on the phone", None).unwrap();
    settle(&[&phone, &bob]);
    phone.turn_on_backup(None).unwrap();
    // A device that was linked without the history.
    let laptop = net.open("laptop");
    let code = laptop.begin_link("Laptop").unwrap();
    phone.approve_link(&code, false).unwrap();
    assert!(laptop.finish_link().unwrap());
    settle(&[&phone, &laptop, &bob]);

    let backup = blob_paths(&net.server).remove(0);
    let aside = net.server.blobs.with_file_name("aside");
    std::fs::rename(&backup, &aside).unwrap();
    std::fs::create_dir(&backup).unwrap();
    assert!(laptop.turn_on_backup(Some(&recovery_key)).is_err());
    assert!(!laptop.backup_status().unwrap().on);
    std::fs::remove_dir(&backup).unwrap();
    std::fs::rename(&aside, &backup).unwrap();

    laptop.turn_on_backup(Some(&recovery_key)).unwrap();
    assert!(!backup.exists());
    assert!(texts(&laptop, &chat).contains(&"only on the phone".into()));
}

/// Turned on with no signal, as may happen at sign-up: it's on, and the first
/// one goes up later.
#[test]
fn a_backup_turned_on_offline_is_made_later() {
    let net = Devices::new();
    let line = Line::to(&net.server.url);
    let alice = Client::open(net.dir.path().join("alice"), &line.url).unwrap();
    alice.register("alice").unwrap();
    line.cut();
    alice.turn_on_backup(None).unwrap();
    let status = alice.backup_status().unwrap();
    assert!(status.on && status.last_at_ms.is_none());
    // Turning it off means that the server deletes it, so that has to wait.
    assert!(matches!(alice.turn_off_backup(), Err(Error::Network(_))));
    line.mend();
    assert!(alice.sync(0).unwrap().backup_due);
    alice.send_pending().unwrap();
    assert!(alice.backup_status().unwrap().last_at_ms.is_some());
    assert_eq!(server_files(&net.server).len(), 1);
}

/// What's gone here isn't kept on the server, and what's to vanish neither.
#[test]
fn a_backup_leaves_out_deleted_chats_and_vanish_mode() {
    let net = Devices::new();
    let old = net.open("old");
    let recovery_key = old.register("alice").unwrap().recovery_key;
    let (bob, carol) = (net.register("bob"), net.register("carol"));
    let chat = old.start_direct_chat("bob").unwrap();
    let gone = old.start_direct_chat("carol").unwrap();
    settle(&[&old, &bob, &carol]);
    old.send_text(&chat, "stays", None).unwrap();
    old.send_text(&gone, "deleted", None).unwrap();
    settle(&[&old, &bob, &carol]);
    old.set_vanish_mode(&chat, true).unwrap();
    let secret = old.send_text(&chat, "vanishes", None).unwrap();
    settle(&[&old, &bob]);
    old.react(&chat, &secret, Some("👍")).unwrap();
    old.delete_conversation(&gone).unwrap();
    old.turn_on_backup(None).unwrap();

    let new = net.open("new");
    new.recover("alice", &recovery_key).unwrap();
    assert_eq!(texts(&new, &chat), ["stays"]);
    let titles: Vec<String> = new.conversations().unwrap().into_iter().map(|c| c.title).collect();
    assert_eq!(titles, ["bob"]);
}
