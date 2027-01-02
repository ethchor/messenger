//! Teams end to end (docs/TEAMS.md): real clients against a real server.
//! A relay between them notes who each post wakes, and can pass the server
//! off as the version from before all this.

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};

use axum::{
    body::{to_bytes, Body},
    extract::{Request, State},
    http::{Method, Response, StatusCode},
    Router,
};
use messenger_core::{
    AttachmentKind, BlockKind, Client, ConversationKind, Error, GroupPicture, HitKind, LaterProblem, LocationFix,
    MessageStatus, MessageView, MustUpdate, NewAttachment, NewGroupPicture, NewPreview, NotificationLevel, Permission,
    Profile, PushTarget, ReminderChanges, ReminderKind, RulesView, SearchKind, SearchPage, SendOptions, SharedKind,
    Status, TextBlock, TextRun, MAX_LATER, MAX_LATER_MS, MAX_REMINDER_MS, MAX_SAVED, MUTED_FOREVER,
};
use messenger_protocol::{
    api::{ConflictResponse, MessageKind, PostMessage},
    v1::{Profile as ProfileMessage, Saved},
};
use prost::Message as _;
use rusqlite::{params, Connection};
use tempfile::TempDir;

#[path = "teams/away_at_random.rs"]
mod away_at_random;
#[path = "teams/back.rs"]
mod back;
#[path = "teams/directs.rs"]
mod directs;
#[path = "teams/disappearing.rs"]
mod disappearing;
#[path = "teams/expenses.rs"]
mod expenses;
#[path = "teams/invitations.rs"]
mod invitations;
#[path = "teams/new_keys.rs"]
mod new_keys;
#[path = "teams/pins.rs"]
mod pins;
#[path = "teams/rules.rs"]
mod rules;

const EVERYTHING: NotificationLevel = NotificationLevel::All;
const FOR_US: NotificationLevel = NotificationLevel::ForUs;

#[derive(Clone)]
struct Relay {
    server: String,
    http: ureq::Agent,
    /// The server is one from before mentions: it takes 100 wake tokens,
    /// and doesn't say so.
    old: Arc<AtomicBool>,
    /// Nobody gets through.
    down: Arc<AtomicBool>,
    /// The server can't say who anyone is.
    no_directory: Arc<AtomicBool>,
    /// Who was looked up.
    looked_up: Arc<Mutex<Vec<String>>>,
    /// The server is one that wants invitations to name the latest commit
    /// where they go, and someone is about to leave this many there.
    in_the_way: Arc<Mutex<Vec<u64>>>,
    /// The wake tokens of each post that wakes someone.
    wakes: Arc<Mutex<Vec<Vec<Vec<u8>>>>>,
}

impl Relay {
    async fn pass(State(relay): State<Self>, request: Request) -> Response<Body> {
        let answer = |status: StatusCode, body: Vec<u8>| {
            let json = "application/json";
            Response::builder().status(status).header("content-type", json).body(Body::from(body)).unwrap()
        };
        if relay.down.load(Ordering::Relaxed) {
            return answer(StatusCode::BAD_GATEWAY, Vec::new());
        }
        let old = relay.old.load(Ordering::Relaxed);
        let (parts, body) = request.into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap().to_vec();
        if let (&Method::GET, Some(name)) = (&parts.method, parts.uri.path().strip_prefix("/v1/directory/")) {
            if relay.no_directory.load(Ordering::Relaxed) {
                return answer(StatusCode::SERVICE_UNAVAILABLE, Vec::new());
            }
            relay.looked_up.lock().unwrap().push(name.to_string());
        }
        if parts.method == Method::POST && parts.uri.path().ends_with("/messages") {
            let post: PostMessage = serde_json::from_slice(&body).unwrap();
            if post.kind == MessageKind::Welcome {
                if let Some(refusal) = relay.refuses(&post) {
                    return answer(StatusCode::CONFLICT, refusal);
                }
            }
            if old && post.wake.len() > 100 {
                return answer(StatusCode::BAD_REQUEST, r#"{"error":"bad_request","message":"too many"}"#.into());
            }
            if !post.wake.is_empty() {
                relay.wakes.lock().unwrap().push(post.wake);
            }
        }
        if old && parts.uri.path() == "/v1/server" {
            return answer(StatusCode::OK, r#"{"invite_only":false}"#.into());
        }
        let mut upstream = ureq::http::Request::builder().method(parts.method).uri(format!(
            "{}{}",
            relay.server,
            parts.uri.path_and_query().unwrap()
        ));
        *upstream.headers_mut().unwrap() = parts.headers;
        upstream.headers_mut().unwrap().remove("host");
        let upstream = upstream.body(body).unwrap();
        let (status, body) = tokio::task::spawn_blocking(move || {
            let mut response = relay.http.run(upstream).unwrap();
            (response.status(), response.body_mut().read_to_vec().unwrap())
        })
        .await
        .unwrap();
        answer(status, body)
    }
}

impl Relay {
    /// What a server from before says to an invitation while commits get in
    /// its way: each time, the number of the latest.
    fn refuses(&self, post: &PostMessage) -> Option<Vec<u8>> {
        let mut commits = self.in_the_way.lock().unwrap();
        let latest = commits.first().copied()?;
        if post.prev_commit_seq == Some(latest) {
            commits.remove(0);
        }
        let latest_commit_seq = commits.first().copied();
        latest_commit_seq.is_some().then(|| serde_json::to_vec(&ConflictResponse { latest_commit_seq }).unwrap())
    }
}

struct Net {
    url: String,
    relay: Relay,
    server_db: PathBuf,
    /// The apps opened from here on know chat rules.
    knows_rules: bool,
    dir: TempDir,
    _runtime: tokio::runtime::Runtime,
}

impl Net {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listen = || runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let server_db = dir.path().join("server.db");
        let config = messenger_server::Config {
            db_path: server_db.clone(),
            retention: Duration::from_secs(3600),
            push: Default::default(),
            blobs: Default::default(),
            rate_limits: false,
            invite_only: false,
            calls: None,
            operator: None,
            reports_to: None,
            apps: Default::default(),
        };
        let listener = listen();
        let relay = Relay {
            server: format!("http://{}", listener.local_addr().unwrap()),
            http: ureq::Agent::config_builder().http_status_as_error(false).build().into(),
            old: Default::default(),
            down: Default::default(),
            no_directory: Default::default(),
            looked_up: Default::default(),
            in_the_way: Default::default(),
            wakes: Default::default(),
        };
        runtime.spawn(messenger_server::serve(listener, config, std::future::pending()));
        let listener = listen();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new().fallback(Relay::pass).with_state(relay.clone());
        runtime.spawn(async move { axum::serve(listener, app).await });
        Self { url, relay, server_db, knows_rules: false, dir, _runtime: runtime }
    }

    /// One where everyone's app knows chat rules.
    fn with_rules() -> Self {
        Self { knows_rules: true, ..Self::new() }
    }

    fn open(&self, name: &str) -> Client {
        let client = Client::open(self.dir.path().join(name), &self.url).unwrap();
        client.play_knowing_rules(self.knows_rules);
        client
    }

    /// Someone new, with a phone that can be woken.
    fn register(&self, name: &str) -> Client {
        let client = self.open(name);
        client.register(name).unwrap();
        client.set_push_target(phone()).unwrap();
        client
    }

    /// Links another device to `existing`'s account.
    fn link(&self, existing: &Client, dir: &str, with_history: bool) -> Client {
        let device = self.open(dir);
        let code = device.begin_link(dir).unwrap();
        existing.approve_link(&code, with_history).unwrap();
        assert!(device.finish_link().unwrap());
        device
    }

    /// These people in a group, with nothing unread.
    fn group<const N: usize>(&self, names: [&str; N]) -> ([Client; N], String) {
        let people = names.map(|name| self.register(name));
        let others: Vec<String> = names[1..].iter().map(|n| n.to_string()).collect();
        let group = people[0].create_group("Design", &others, "").unwrap();
        settle(&people.each_ref());
        read(&people.each_ref(), &group);
        self.relay.wakes.lock().unwrap().clear();
        (people, group)
    }

    /// A device's own database, for what only its owner can do.
    fn db(&self, name: &str) -> Connection {
        Connection::open(self.dir.path().join(name).join("messenger.db")).unwrap()
    }

    /// Who each post since the last look woke. Each person once, in an order
    /// that says nothing about the message.
    fn woken(&self) -> Vec<Vec<String>> {
        let conn = Connection::open(&self.server_db).unwrap();
        let mut stmt = conn
            .prepare("SELECT a.username FROM wake_tokens w JOIN accounts a USING (account_id) WHERE w.token = ?1")
            .unwrap();
        let posts = std::mem::take(&mut *self.relay.wakes.lock().unwrap());
        posts
            .into_iter()
            .map(|tokens| {
                assert!(tokens.windows(2).all(|pair| pair[0] < pair[1]), "in an order of their own: {tokens:?}");
                let mut names: Vec<String> =
                    tokens.iter().filter_map(|t| stmt.query_row(params![t], |r| r.get(0)).ok()).collect();
                names.sort();
                names
            })
            .collect()
    }
}

fn phone() -> PushTarget {
    PushTarget::Apns { token: (0..32).map(|_| rand_byte()).collect(), sandbox: true }
}

fn rand_byte() -> u8 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish() as u8
}

/// Syncs every client a few times so all queued work and replies settle.
fn settle(clients: &[&Client]) {
    for _ in 0..4 {
        for client in clients {
            client.sync(0).unwrap();
        }
    }
}

fn message(client: &Client, group: &str, id: &str) -> MessageView {
    let mut messages = client.messages(group, 100).unwrap();
    for root in messages.clone().iter().filter(|m| m.thread.is_some()) {
        messages.extend(client.thread_messages(group, &root.id, 100).unwrap().into_iter().skip(1));
    }
    messages.into_iter().find(|m| m.id == id).unwrap()
}

/// The pieces a message's text is drawn in. None: just as it is.
fn pieces(message: MessageView) -> Vec<TextRun> {
    message.blocks.into_iter().flat_map(|b| b.runs).collect()
}

/// Who a message mentions, as `client` sees it.
fn mentioned(client: &Client, group: &str, id: &str) -> Vec<String> {
    pieces(message(client, group, id)).into_iter().filter_map(|r| r.mention).collect()
}

/// What in a message makes it for `client`.
fn marked(client: &Client, group: &str, id: &str) -> Vec<String> {
    pieces(message(client, group, id)).into_iter().filter(|r| r.for_us).map(|r| r.text).collect()
}

/// (unread, of those for us, on the app's icon)
fn counts(client: &Client, group: &str) -> (u32, u32, u32) {
    let chat = client.conversation(group).unwrap();
    (chat.unread, chat.unread_for_us, chat.badge)
}

/// The texts it would notify for now.
fn notified(client: &Client) -> Vec<String> {
    client.take_notifications(100).unwrap().into_iter().map(|n| n.text).collect()
}

fn read(clients: &[&Client], group: &str) {
    for client in clients {
        client.mark_read(group).unwrap();
        client.take_notifications(100).unwrap();
    }
}

#[test]
fn a_mention_reaches_the_person_it_names() {
    let net = Net::new();
    let ([alice, bob, carol, dave], group) = net.group(["alice", "bob", "carol", "dave"]);
    let bobs_mac = net.link(&bob, "bob-mac", true);
    let everyone = [&alice, &bob, &bobs_mac, &carol, &dave];
    settle(&everyone);

    let text = "Hi @Bob! Is @carol in? Not me@bob.com, nor @zoe.";
    let id = alice.send_text(&group, text, None).unwrap();
    settle(&everyone);
    // Everyone sees the same names marked. Bob's stands out for bob, on both
    // of his devices, and carol's for carol.
    for (client, own) in [(&alice, ""), (&bob, "@Bob"), (&bobs_mac, "@Bob"), (&carol, "@carol"), (&dave, "")] {
        assert_eq!(mentioned(client, &group, &id), ["bob", "carol"]);
        assert_eq!(marked(client, &group, &id).concat(), own);
        let message = message(client, &group, &id);
        assert_eq!(message.text, text);
        assert_eq!(message.for_us(), !own.is_empty());
        assert_eq!(pieces(message).iter().map(|r| r.text.as_str()).collect::<String>(), text);
        let unread = u32::from(!std::ptr::eq(client, &alice));
        assert_eq!(counts(client, &group), (unread, u32::from(!own.is_empty()), unread));
    }

    // Read on one of bob's devices is read on the other.
    bobs_mac.mark_read(&group).unwrap();
    settle(&everyone);
    assert_eq!(counts(&bob, &group), (0, 0, 0));

    // Someone who has left isn't mentioned any more; a message without
    // mentions has no pieces.
    carol.leave_conversation(&group).unwrap();
    settle(&everyone);
    let id = bob.send_text(&group, "@carol isn't here, @alice", None).unwrap();
    let plain = bob.send_text(&group, "Never mind", None).unwrap();
    settle(&everyone);
    for client in [&alice, &bob, &dave] {
        assert_eq!(mentioned(client, &group, &id), ["alice"]);
        assert!(message(client, &group, &plain).blocks.is_empty());
    }

    // In a 1:1 chat everything is for the other person, and nothing is marked.
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    let id = alice.send_text(&chat, "@bob hello", None).unwrap();
    settle(&everyone);
    assert!(message(&bob, &chat, &id).blocks.is_empty());
    assert_eq!(counts(&bob, &chat), (1, 0, 1));
}

#[test]
fn text_can_have_bold_words_lists_and_code() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    read(&everyone, &group);

    // It goes out as it was typed, and everyone draws the same.
    let text = "*Today*, @bob:\n- read _the notes_\n- run `make @carol`";
    let id = alice.send_text(&group, text, None).unwrap();
    settle(&everyone);
    for client in everyone {
        let message = message(client, &group, &id);
        assert_eq!(message.text, text);
        let said = |b: &TextBlock| b.runs.iter().map(|r| r.text.as_str()).collect::<String>();
        let parts: Vec<(BlockKind, &str, String)> =
            message.blocks.iter().map(|b| (b.kind, b.marker.as_str(), said(b))).collect();
        assert_eq!(
            parts,
            [
                (BlockKind::Text, "", "Today, @bob:".to_string()),
                (BlockKind::Item, "•", "read the notes".to_string()),
                (BlockKind::Item, "•", "run make @carol".to_string()),
            ]
        );
        let styled: Vec<TextRun> =
            pieces(message).into_iter().filter(|r| r.bold || r.italic || r.strike || r.code).collect();
        let run = |text: &str| TextRun { text: text.into(), ..Default::default() };
        assert_eq!(
            styled,
            [
                TextRun { bold: true, ..run("Today") },
                TextRun { italic: true, ..run("the notes") },
                TextRun { code: true, ..run("make @carol") },
            ]
        );
        // A name in code is only code.
        assert_eq!(mentioned(client, &group, &id), ["bob"]);
    }
    assert_eq!((counts(&bob, &group).1, counts(&carol, &group).1), (1, 0));

    // In short it has no marks: in the list, a notification, an answer to it.
    let short = "Today, @bob:\n- read the notes\n- run make @carol";
    assert_eq!(notified(&bob), [short]);
    assert_eq!(bob.conversation(&group).unwrap().last_message.as_deref(), Some(short));
    let answer = bob.send_text(&group, "On it", Some(&id)).unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(message(client, &group, &answer).reply_to.unwrap().text, short);
    }

    // Edited, and forwarded to a 1:1 chat.
    alice.edit_message(&group, &id, "~Today~ tomorrow").unwrap();
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.forward_message(&group, &id, std::slice::from_ref(&chat)).unwrap();
    settle(&everyone);
    let copy = bob.messages(&chat, 5).unwrap().pop().unwrap();
    for message in [message(&bob, &group, &id), copy] {
        assert_eq!(message.text, "~Today~ tomorrow");
        let looks: Vec<(String, bool)> = pieces(message).into_iter().map(|r| (r.text, r.strike)).collect();
        assert_eq!(looks, [("Today".to_string(), true), (" tomorrow".to_string(), false)]);
    }
}

/// A poll as `client` sees it: who chose each answer, with a star if they
/// did themselves, and how many people voted.
fn poll(client: &Client, group: &str, id: &str) -> String {
    let poll = message(client, group, id).poll.expect("a poll");
    let answers = poll.options.iter().map(|o| {
        let mine = if o.mine { "*" } else { "" };
        format!("{}{mine}: {}", o.text, o.voters.join(" "))
    });
    let closed = if poll.closed { ", closed" } else { "" };
    format!("{} ({}{closed})", answers.collect::<Vec<_>>().join(", "), poll.voters)
}

fn refused<T: std::fmt::Debug>(result: messenger_core::Result<T>) -> String {
    match result {
        Err(Error::InvalidInput(why)) => why,
        other => panic!("{other:?}"),
    }
}

fn answers(all: &[&str]) -> Vec<String> {
    all.iter().map(|a| a.to_string()).collect()
}

#[test]
fn a_poll_goes_by_everyones_latest_vote() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let mac = net.link(&bob, "bob-mac", true);
    let everyone = [&alice, &bob, &mac, &carol];
    settle(&everyone);
    read(&everyone, &group);
    let send = |answers: &[String], multiple: bool| {
        alice.send_poll(&group, "Where do we *eat*, @bob?", answers, multiple, &SendOptions::default())
    };
    let places = answers(&["Pizza", "Sushi", "Soup"]);
    let id = send(&places, false).unwrap();
    settle(&everyone);
    for client in everyone {
        let message = message(client, &group, &id);
        let poll = message.poll.unwrap();
        assert_eq!((poll.question.as_str(), poll.multiple, poll.closed), ("Where do we *eat*, @bob?", false, false));
        // What an app without polls shows, as a list.
        assert_eq!(message.text, "📊 Where do we *eat*, @bob?\n1. Pizza\n2. Sushi\n3. Soup");
        assert_eq!(message.blocks.iter().map(|b| b.marker.as_str()).collect::<Vec<_>>(), ["", "1.", "2.", "3."]);
        // What it asks looks as it would in any message.
        assert_eq!(poll.question_blocks.len(), 1);
        let drawn: Vec<_> =
            poll.question_blocks[0].runs.iter().map(|r| (r.text.as_str(), r.bold, r.mention.is_some())).collect();
        assert_eq!(
            drawn,
            [
                ("Where do we ", false, false),
                ("eat", true, false),
                (", ", false, false),
                ("@bob", false, true),
                ("?", false, false)
            ]
        );
        let last = client.conversation(&group).unwrap().last_message;
        assert_eq!(last.as_deref(), Some("📊 Where do we eat, @bob?"));
    }
    assert_eq!(notified(&carol), ["📊 Where do we eat, @bob?"]);
    assert_eq!((counts(&bob, &group), counts(&carol, &group)), ((1, 1, 1), (1, 0, 1)));
    let answer = carol.send_text(&group, "Good question", Some(&id)).unwrap();
    settle(&everyone);
    assert_eq!(message(&bob, &group, &answer).reply_to.unwrap().text, "📊 Where do we eat, @bob?");
    read(&everyone, &group);

    // Two people vote. That wakes nobody and is no news in the list.
    let other = alice.create_group("Lunch", &["bob".into(), "carol".into()], "").unwrap();
    settle(&everyone);
    read(&everyone, &other);
    net.woken();
    bob.vote(&group, &id, &[0]).unwrap();
    assert_eq!(poll(&bob, &group, &id), "Pizza*: bob, Sushi: , Soup:  (1)");
    settle(&everyone);
    carol.vote(&group, &id, &[1]).unwrap();
    settle(&everyone);
    assert_eq!(net.woken(), [[""; 0]; 0]);
    assert_eq!(poll(&alice, &group, &id), "Pizza: bob, Sushi: carol, Soup:  (2)");
    assert_eq!(poll(&mac, &group, &id), "Pizza*: bob, Sushi: carol, Soup:  (2)");
    assert_eq!(poll(&carol, &group, &id), "Pizza: bob, Sushi*: carol, Soup:  (2)");
    for client in everyone {
        assert_eq!(counts(client, &group), (0, 0, 0));
        assert!(notified(client).is_empty());
        assert_eq!(client.conversations().unwrap()[0].id, other);
    }

    // Bob changes his mind on his Mac, and carol takes hers back.
    mac.vote(&group, &id, &[1]).unwrap();
    settle(&everyone);
    assert_eq!(poll(&alice, &group, &id), "Pizza: , Sushi: carol bob, Soup:  (2)");
    assert_eq!(poll(&bob, &group, &id), "Pizza: , Sushi*: carol bob, Soup:  (2)");
    carol.vote(&group, &id, &[]).unwrap();
    settle(&everyone);
    for client in everyone {
        assert!(poll(client, &group, &id).ends_with(": bob, Soup:  (1)"));
    }

    // What can't be.
    assert!(refused(bob.vote(&group, &id, &[0, 1])).contains("aren't answers"));
    assert!(refused(bob.vote(&group, &id, &[3])).contains("aren't answers"));
    assert!(refused(bob.vote(&group, &answer, &[0])).contains("isn't a poll"));
    assert!(refused(bob.close_poll(&group, &id)).contains("whoever made"));
    assert!(refused(alice.edit_message(&group, &id, "Sushi it is")).contains("can't be edited"));
    assert!(refused(send(&answers(&["Pizza"]), false)).contains("2 to 10"));

    // Bob votes again and carol for the first time, not knowing that alice
    // has closed it: that doesn't count, on their own phones either.
    alice.close_poll(&group, &id).unwrap();
    bob.vote(&group, &id, &[2]).unwrap();
    carol.vote(&group, &id, &[2]).unwrap();
    assert_eq!(poll(&bob, &group, &id), "Pizza: , Sushi: , Soup*: bob (1)");
    settle(&everyone);
    assert_eq!(poll(&bob, &group, &id), "Pizza: , Sushi*: bob, Soup:  (1, closed)");
    assert_eq!(poll(&mac, &group, &id), "Pizza: , Sushi*: bob, Soup:  (1, closed)");
    assert_eq!(poll(&alice, &group, &id), "Pizza: , Sushi: bob, Soup:  (1, closed)");
    assert_eq!(poll(&carol, &group, &id), "Pizza: , Sushi: bob, Soup:  (1, closed)");
    assert!(refused(bob.vote(&group, &id, &[0])).contains("closed"));

    // In another chat it's only text: nobody there was asked.
    let chat = alice.start_direct_chat("bob").unwrap();
    alice.forward_message(&group, &id, std::slice::from_ref(&chat)).unwrap();
    settle(&everyone);
    let copy = bob.messages(&chat, 5).unwrap().pop().unwrap();
    assert!(copy.poll.is_none() && copy.forwarded && copy.text.starts_with("📊 Where do we"), "{copy:?}");

    // Deleted, it goes with every vote.
    alice.delete_message(&group, &id).unwrap();
    bob.vote(&group, &answer, &[]).unwrap_err();
    settle(&everyone);
    for (client, name) in [(&alice, "alice"), (&bob, "bob"), (&carol, "carol")] {
        let message = message(client, &group, &id);
        assert!(message.deleted && message.poll.is_none());
        for table in ["polls", "votes"] {
            let left = net.db(name).query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get::<_, i64>(0));
            assert_eq!(left.unwrap(), 0, "{name}'s {table}");
        }
    }
}

#[test]
fn a_vote_that_never_went_out_counts_nowhere() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    net.register("dave");
    let options = answers(&["Sea", "Hills", "City"]);
    let id = alice.send_poll(&group, "Where?", &options, false, &SendOptions::default()).unwrap();
    settle(&everyone);
    bob.vote(&group, &id, &[0]).unwrap();
    settle(&everyone);
    // Bob changes his mind without a connection, which shows at once.
    net.relay.down.store(true, Ordering::Relaxed);
    bob.vote(&group, &id, &[1]).unwrap();
    assert_eq!(poll(&bob, &group, &id), "Sea: , Hills*: bob, City:  (1)");
    net.relay.down.store(false, Ordering::Relaxed);
    // By the time he has one, the group has moved on without him.
    alice.add_members(&group, &["dave".into()]).unwrap();
    settle(&[&alice, &carol]);
    messenger_server::forget_messages_before(&net.server_db, now_ms() + 1000).unwrap();
    settle(&everyone);
    assert!(bob.conversation(&group).unwrap().fell_behind);
    assert_eq!(poll(&bob, &group, &id), "Sea*: bob, Hills: , City:  (1)");
    assert_eq!(poll(&alice, &group, &id), "Sea: bob, Hills: , City:  (1)");

    // Back in it, his next vote is his latest, for him too.
    carol.remove_member(&group, "bob").unwrap();
    settle(&[&alice, &carol]);
    carol.add_members(&group, &["bob".into()]).unwrap();
    settle(&everyone);
    bob.vote(&group, &id, &[2]).unwrap();
    settle(&everyone);
    assert_eq!(poll(&bob, &group, &id), "Sea: , Hills: , City*: bob (1)");
    assert_eq!(poll(&alice, &group, &id), "Sea: , Hills: , City: bob (1)");
}

#[test]
fn a_poll_can_take_more_than_one_answer_and_works_anywhere() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    // In a thread.
    let root = alice.send_text(&group, "The party", None).unwrap();
    settle(&everyone);
    let days = answers(&["Friday", "Saturday", "Sunday"]);
    let id = bob.send_poll(&group, "Which day?", &days, true, &SendOptions::in_thread(&root)).unwrap();
    settle(&everyone);
    alice.vote(&group, &id, &[2, 0, 2]).unwrap();
    carol.vote(&group, &id, &[2]).unwrap();
    settle(&everyone);
    for client in everyone {
        let poll = message(client, &group, &id).poll.unwrap();
        let chosen: Vec<usize> = poll.options.iter().map(|o| o.voters.len()).collect();
        assert_eq!((chosen, poll.voters, poll.multiple), (vec![1, 0, 2], 2, true));
        assert!(!client.messages(&group, 100).unwrap().iter().any(|m| m.id == id));
    }
    // A link in the question opens, and has no card beside the poll's.
    bob.set_link_previews(true).unwrap();
    let film = "Shall we watch youtu.be/abc?";
    let film = alice.send_poll(&group, film, &answers(&["Yes", "No"]), false, &SendOptions::default()).unwrap();
    settle(&everyone);
    let film = message(&bob, &group, &film);
    assert!(film.preview.is_none());
    assert!(film.poll.unwrap().question_blocks[0].runs.iter().any(|run| run.link.is_some()));
    // Votes of someone who has left still count; someone blocked can't vote.
    carol.leave_conversation(&group).unwrap();
    settle(&everyone);
    bob.set_blocked("alice", true).unwrap();
    alice.vote(&group, &id, &[1]).unwrap();
    settle(&everyone);
    assert_eq!(poll(&alice, &group, &id), "Friday: , Saturday*: alice, Sunday: carol (2)");
    assert_eq!(poll(&bob, &group, &id), "Friday: alice, Saturday: , Sunday: alice carol (2)");

    // In a 1:1 chat, and in vanish mode, where it goes with its votes.
    let chat = alice.start_direct_chat("carol").unwrap();
    settle(&everyone);
    let kept = alice.send_poll(&chat, "Tea?", &answers(&["Yes", "No"]), false, &SendOptions::default()).unwrap();
    settle(&everyone);
    carol.vote(&chat, &kept, &[0]).unwrap();
    alice.set_vanish_mode(&chat, true).unwrap();
    settle(&everyone);
    let gone = carol.send_poll(&chat, "Or cake?", &answers(&["Yes", "No"]), false, &SendOptions::default()).unwrap();
    settle(&everyone);
    alice.vote(&chat, &gone, &[0]).unwrap();
    alice.mark_read(&chat).unwrap();
    settle(&everyone);
    assert_eq!(poll(&carol, &chat, &gone), "Yes: alice, No:  (1)");
    for client in [&alice, &carol] {
        client.close_conversation(&chat).unwrap();
    }
    settle(&everyone);
    for (client, name) in [(&alice, "alice"), (&carol, "carol")] {
        assert!(!client.messages(&chat, 100).unwrap().iter().any(|m| m.id == gone));
        assert_eq!(message(client, &chat, &kept).poll.unwrap().voters, 1);
        let votes = "SELECT COUNT(*) FROM votes WHERE target = ?1";
        let left: i64 = net.db(name).query_row(votes, [hex::decode(&gone).unwrap()], |r| r.get(0)).unwrap();
        assert_eq!(left, 0, "{name}");
    }
}

#[test]
fn a_reply_in_a_thread_can_show_in_the_chat_too() {
    let net = Net::new();
    let ([alice, bob, carol, dave], group) = net.group(["alice", "bob", "carol", "dave"]);
    let everyone = [&alice, &bob, &carol, &dave];
    let root = alice.send_text(&group, "The lights flicker", None).unwrap();
    settle(&everyone);
    bob.reply_in_thread(&group, &root, "Since when?").unwrap();
    settle(&everyone);
    read(&everyone, &group);
    for client in &everyone {
        client.mark_thread_read(&group, &root).unwrap();
    }
    net.woken();

    // Everyone gets it, not only those in the thread.
    let both = SendOptions { also_in_chat: true, ..SendOptions::in_thread(&root) };
    let id = bob.send(&group, "Fixed it. A loose bulb", &both).unwrap();
    assert_eq!(net.woken(), [["alice", "carol", "dave"]]);
    settle(&everyone);
    for client in everyone {
        let chat = client.messages(&group, 100).unwrap();
        let thread = client.thread_messages(&group, &root, 100).unwrap();
        for (place, messages) in [("chat", &chat), ("thread", &thread)] {
            let last = messages.last().unwrap();
            assert_eq!((&last.id, last.also_in_chat), (&id, true), "{place}");
            assert_eq!(last.thread_root.as_deref(), Some(root.as_str()));
        }
        // It quotes what it answers where that isn't above it already.
        assert_eq!(chat.last().unwrap().reply_to.as_ref().unwrap().text, "The lights flicker");
        assert!(thread.last().unwrap().reply_to.is_none());
        // The other reply stays in the thread, which has both.
        assert_eq!(chat.iter().filter(|m| !m.system).count(), 2);
        assert_eq!(message(client, &group, &root).thread.unwrap().reply_count, 2);
        assert_eq!(client.conversation(&group).unwrap().last_message.as_deref(), Some("Fixed it. A loose bulb"));
    }
    assert_eq!(counts(&carol, &group), (1, 0, 1));
    assert_eq!(counts(&alice, &group), (1, 1, 1), "it answers her");
    let unread_in_thread = |client: &Client| message(client, &group, &root).thread.unwrap().unread_count;
    // Read in either place is read in both, and seen.
    assert_eq!((unread_in_thread(&carol), unread_in_thread(&dave)), (1, 1));
    // The notification opens the chat, not the thread.
    let shown = carol.take_notifications(10).unwrap();
    assert_eq!(
        shown.iter().map(|n| (n.text.as_str(), &n.thread_root)).collect::<Vec<_>>(),
        [("Fixed it. A loose bulb", &None)]
    );
    carol.mark_read(&group).unwrap();
    dave.mark_thread_read(&group, &root).unwrap();
    settle(&everyone);
    for client in [&carol, &dave] {
        assert_eq!((counts(client, &group).0, unread_in_thread(client)), (0, 0));
        assert!(notified(client).is_empty());
    }
    let mut seen = message(&bob, &group, &id).read_by;
    seen.sort();
    assert_eq!(seen, ["carol", "dave"]);
    read(&everyone, &group);

    // @everyone in it is everyone in the chat.
    dave.set_notification_level(&group, FOR_US).unwrap();
    bob.send(&group, "@everyone: thread", &SendOptions::in_thread(&root)).unwrap();
    bob.send(&group, "@everyone: chat", &both).unwrap();
    settle(&everyone);
    assert_eq!(notified(&dave), ["@everyone: chat"]);
    read(&everyone, &group);

    // Changed, reacted to and deleted, it's so in both.
    bob.edit_message(&group, &id, "Fixed").unwrap();
    alice.react(&group, &id, Some("🎉")).unwrap();
    settle(&everyone);
    let in_both = |client: &Client| {
        let find = |all: Vec<MessageView>| all.into_iter().find(|m| m.id == id).unwrap();
        [find(client.messages(&group, 100).unwrap()), find(client.thread_messages(&group, &root, 100).unwrap())]
    };
    for message in in_both(&carol) {
        assert_eq!((message.text.as_str(), message.reactions.len()), ("Fixed", 1));
    }
    bob.delete_message(&group, &id).unwrap();
    settle(&everyone);
    assert!(in_both(&carol).iter().all(|m| m.deleted));

    // Files too. Without a thread there's nothing to show it in too.
    let photo = NewAttachment {
        path: a_photo(&net, "bulb.jpg", 5).0,
        kind: AttachmentKind::Photo,
        content_type: "image/jpeg".into(),
        file_name: String::new(),
        width: 4,
        height: 4,
        duration_ms: 0,
        thumbnail: None,
        waveform: Vec::new(),
    };
    let photo = bob.send_media(&group, "This one", vec![photo], &both).unwrap();
    bob.send_pending().unwrap();
    let plain = bob.send(&group, "Bye", &SendOptions { also_in_chat: true, ..Default::default() }).unwrap();
    settle(&everyone);
    for client in everyone {
        let chat = client.messages(&group, 100).unwrap();
        let [photo_there, plain_there] = [&photo, &plain].map(|id| chat.iter().find(|m| m.id == *id).unwrap());
        assert!(photo_there.also_in_chat && photo_there.attachments.len() == 1);
        assert!(!plain_there.also_in_chat && plain_there.thread_root.is_none());
    }

    // Writing one means having seen the chat, on our other devices too.
    let mac = net.link(&bob, "bob-mac", true);
    settle(&[&alice, &bob, &carol, &dave, &mac]);
    alice.send_text(&group, "Thanks", None).unwrap();
    settle(&[&alice, &bob, &mac]);
    assert_eq!(counts(&bob, &group).0, 1);
    mac.send(&group, "No trouble", &both).unwrap();
    settle(&[&mac, &bob]);
    assert_eq!(counts(&bob, &group).0, 0);
    // A device linked with the earlier messages has both where they were.
    for id in [&photo, &id] {
        let found = mac.messages(&group, 100).unwrap().into_iter().find(|m| m.id == *id).unwrap();
        assert!(found.also_in_chat && found.thread_root.as_deref() == Some(root.as_str()));
    }
}

#[test]
fn a_device_linked_later_knows_the_votes() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    let id = alice.send_poll(&group, "Tea?", &answers(&["Yes", "No"]), false, &SendOptions::default()).unwrap();
    settle(&everyone);
    bob.vote(&group, &id, &[0]).unwrap();
    settle(&everyone);
    alice.vote(&group, &id, &[0]).unwrap();
    settle(&everyone);
    bob.vote(&group, &id, &[1]).unwrap();
    settle(&everyone);
    let mac = net.link(&bob, "bob-mac", true);
    let everyone = [&alice, &bob, &mac];
    settle(&everyone);
    assert_eq!(poll(&mac, &group, &id), "Yes: alice, No*: bob (2)");
    // Votes from before and after go together, whichever device they're from.
    alice.vote(&group, &id, &[1]).unwrap();
    settle(&everyone);
    mac.vote(&group, &id, &[0]).unwrap();
    settle(&everyone);
    for (client, stands) in [(&alice, "Yes: bob, No*: alice (2)"), (&bob, "Yes*: bob, No: alice (2)")] {
        assert_eq!(poll(client, &group, &id), stands);
    }
    assert_eq!(poll(&mac, &group, &id), "Yes*: bob, No: alice (2)");
}

/// A 1:1 chat that ends and starts again carries on: so do the polls in it.
#[test]
fn votes_keep_their_order_when_a_chat_carries_on_in_another() {
    let net = Net::new();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let everyone = [&alice, &bob];
    let first = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    let id = alice.send_poll(&first, "Tea?", &answers(&["Yes", "No"]), false, &SendOptions::default()).unwrap();
    settle(&everyone);
    bob.vote(&first, &id, &[0]).unwrap();
    settle(&everyone);
    bob.vote(&first, &id, &[1]).unwrap();
    settle(&everyone);
    bob.leave_conversation(&first).unwrap();
    settle(&everyone);
    let second = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    assert_ne!(first, second);
    assert_eq!(poll(&alice, &second, &id), "Yes: , No: bob (1)");
    // The new chat counts from nothing again, but it comes after.
    bob.vote(&second, &id, &[0]).unwrap();
    settle(&everyone);
    assert_eq!(poll(&alice, &second, &id), "Yes: bob, No:  (1)");
    assert_eq!(poll(&bob, &second, &id), "Yes*: bob, No:  (1)");
    alice.close_poll(&second, &id).unwrap();
    settle(&everyone);
    assert_eq!(poll(&bob, &second, &id), "Yes*: bob, No:  (1, closed)");
}

// ---- search ----

/// What was found, with the words it was found by in brackets.
fn hits(page: SearchPage) -> Vec<String> {
    let run = |r: messenger_core::SearchRun| if r.found { format!("[{}]", r.text) } else { r.text };
    let text =
        |h: messenger_core::SearchHit| format!("{}: {}", h.sender, h.text.into_iter().map(run).collect::<String>());
    page.hits.into_iter().map(text).collect()
}

fn found(client: &Client, typed: &str) -> Vec<String> {
    hits(client.search(typed, None, None, 50).unwrap())
}

fn note(client: &Client, typed: &str) -> String {
    let page = client.search(typed, None, None, 50).unwrap();
    assert!(page.hits.is_empty(), "{page:?}");
    page.note.unwrap_or_default()
}

fn a_file(net: &Net, name: &str, kind: AttachmentKind) -> NewAttachment {
    NewAttachment {
        path: a_photo(net, name, 5).0,
        kind,
        content_type: "application/octet-stream".into(),
        file_name: name.into(),
        width: 4,
        height: 3,
        duration_ms: 0,
        thumbnail: None,
        waveform: Vec::new(),
    }
}

#[test]
fn a_search_looks_in_every_chat_that_may_be_seen() {
    let net = Net::new();
    let ([alice, bob, maya], design) = net.group(["alice", "bob", "maya"]);
    let everyone = [&alice, &bob, &maya];
    maya.set_about("Maya Rao", "", "").unwrap();
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    let asked = bob.send_text(&chat, "Sushi tonight?", None).unwrap();
    settle(&everyone);
    let place = maya.send_text(&design, "The *sushi* place, near the café: https://sushi.example/menu", None).unwrap();
    settle(&everyone);
    alice.send_text(&design, "明日の会議は寿司屋で", None).unwrap();
    settle(&everyone);

    let maya_says = "maya: The [sushi] place, near the café: https://[sushi].example/menu";
    assert_eq!(found(&alice, "sushi"), [maya_says, "bob: [Sushi] tonight?"]);
    assert_eq!(found(&alice, "SUSH"), found(&alice, "sushi"));
    // Every word, wherever it is in the message; in quotes, as it's written.
    assert_eq!(found(&alice, "sushi ton"), ["bob: [Sushi] [ton]ight?".replace("[ton]ight", "[tonight]")]);
    assert_eq!(found(&alice, "cafe the").len(), 1);
    assert_eq!((found(&alice, "\"sushi place\"").len(), found(&alice, "\"place sushi\"").len()), (1, 0));
    assert_eq!(found(&maya, "会議"), ["alice: 明日の[会議]は寿司屋で"]);
    // Bob isn't told what's in chats he isn't in, nor maya.
    assert_eq!(found(&maya, "tonight"), [""; 0]);
    // The chat's own notices aren't messages.
    assert!(bob.messages(&design, 50).unwrap().iter().any(|m| m.system && m.text.contains("added you")));
    assert_eq!(found(&bob, "added"), [""; 0]);
    assert_eq!(alice.search("  ", None, None, 50).unwrap(), SearchPage::default());

    // By who wrote it, by username or name, and where.
    assert_eq!(found(&alice, "from:maya"), [maya_says.replace(['[', ']'], "")]);
    assert_eq!(found(&bob, "from:rao sushi"), [maya_says]);
    assert_eq!(found(&bob, "from:\"maya rao\" from:alice").len(), 2);
    assert_eq!(found(&bob, "from:me"), ["bob: Sushi tonight?"]);
    assert_eq!(found(&alice, "sushi in:design"), [maya_says]);
    assert_eq!(found(&alice, "sushi in:bob"), ["bob: [Sushi] tonight?"]);
    assert_eq!(found(&alice, "sushi in:design from:bob in:bob"), ["bob: [Sushi] tonight?"]);
    assert_eq!(note(&alice, "sushi in:kitchen"), "No chat called “kitchen”.");
    assert_eq!(note(&alice, "from:zed"), "Nobody called “zed” wrote here.");
    // And when.
    assert_eq!(found(&alice, "sushi after:yesterday").len(), 2);
    assert_eq!(found(&alice, "sushi after:2020 before:2021"), [""; 0]);
    assert!(note(&alice, "sushi before:soon").contains("2026-12-23"));
    // Nothing that means something to a database does anything.
    for odd in ["\"", "sushi\"", "'; DROP TABLE messages; --", "NEAR(sushi, 2)", "text:sushi OR", "* ^ + -", "%", "\0"]
    {
        alice.search(odd, None, None, 50).unwrap();
    }

    // What an edit changed, and what's deleted.
    bob.edit_message(&chat, &asked, "Ramen tonight?").unwrap();
    maya.delete_message(&design, &place).unwrap();
    settle(&everyone);
    assert_eq!((found(&alice, "sushi"), found(&alice, "ramen")), (vec![], vec!["bob: [Ramen] tonight?".to_string()]));
    // What vanishes once it's seen is never found, even in its own chat.
    bob.set_vanish_mode(&chat, true).unwrap();
    bob.send_text(&chat, "Ramen, and don't tell", None).unwrap();
    settle(&everyone);
    assert_eq!(alice.messages(&chat, 1).unwrap()[0].text, "Ramen, and don't tell");
    assert_eq!(hits(alice.search("ramen", Some(&chat), None, 50).unwrap()), ["bob: [Ramen] tonight?"]);
    // A locked chat says nothing from outside.
    alice.set_locked(&chat, true).unwrap();
    assert_eq!(found(&alice, "ramen"), [""; 0]);
    assert_eq!(note(&alice, "ramen in:bob"), "No chat called “bob”.");
    assert_eq!(hits(alice.search("ramen", Some(&chat), None, 50).unwrap()), ["bob: [Ramen] tonight?"]);
}

#[test]
fn a_search_finds_files_polls_and_threads() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    let how = SendOptions::default();
    let photo = a_file(&net, "IMG_2041.jpg", AttachmentKind::Photo);
    let plan = a_file(&net, "Floor plan été.pdf", AttachmentKind::File);
    let root = bob.send_media(&group, "The hall", vec![photo], &how).unwrap();
    bob.send_media(&group, "", vec![plan], &how).unwrap();
    bob.send_pending().unwrap();
    settle(&everyone);
    bob.send_poll(&group, "Which colour?", &answers(&["Blue", "Green"]), false, &how).unwrap();
    settle(&everyone);
    bob.send_text(&group, "Like qwantarc.com", None).unwrap();
    settle(&everyone);

    // By name, whether or not there's a word with it.
    assert_eq!(found(&alice, "plan ete"), ["bob: Floor [plan] [été].pdf"]);
    assert_eq!(found(&alice, "img_20"), ["bob: [IMG_2041].jpg"]);
    assert_eq!(found(&alice, "has:photo"), ["bob: The hall"]);
    assert_eq!(found(&alice, "hall has:pictures"), ["bob: The [hall]"]);
    assert_eq!(found(&alice, "has:file"), ["bob: Floor plan été.pdf"]);
    assert_eq!(found(&alice, "has:link"), ["bob: Like qwantarc.com"]);
    assert_eq!(found(&alice, "green has:poll"), ["bob: 📊 Which colour? 1. Blue 2. [Green]"]);
    assert_eq!(found(&alice, "has:video"), [""; 0]);
    assert!(note(&alice, "has:cheese").contains("photo, video, voice, file, link, poll"));

    // The same with a button, which takes photos and videos for one, and
    // needs no words.
    let clip = a_file(&net, "clip.mp4", AttachmentKind::Video);
    let (menu, prices) =
        (a_file(&net, "Menu.pdf", AttachmentKind::File), a_file(&net, "Prices.xlsx", AttachmentKind::File));
    bob.send_media(&group, "The hall at night", vec![clip], &how).unwrap();
    bob.send_media(&group, "For the hall", vec![menu, prices], &how).unwrap();
    bob.send_pending().unwrap();
    settle(&everyone);
    let only = |kind: SearchKind, typed: &str| alice.search_only(Some(kind), typed, None, None, 50).unwrap();
    assert_eq!(hits(only(SearchKind::Photos, "")), ["bob: The hall at night", "bob: The hall"]);
    assert_eq!(hits(only(SearchKind::Photos, "night")), ["bob: The hall at [night]"]);
    assert_eq!(hits(only(SearchKind::Links, "")), ["bob: Like qwantarc.com"]);
    assert_eq!(hits(only(SearchKind::Polls, "")), ["bob: 📊 Which colour? 1. Blue 2. Green"]);
    assert_eq!(hits(only(SearchKind::Polls, "hall")), [""; 0]);
    // Files go by their names, unless only the words with them fit.
    assert_eq!(hits(only(SearchKind::Files, "")), ["bob: Menu.pdf, Prices.xlsx", "bob: Floor plan été.pdf"]);
    assert_eq!(hits(only(SearchKind::Files, "price")), ["bob: Menu.pdf, [Prices].xlsx"]);
    assert_eq!(hits(only(SearchKind::Files, "hall")), ["bob: For the [hall]"]);
    // What a result has is there to draw.
    let is = |page: SearchPage| -> Vec<_> {
        page.hits.into_iter().map(|h| (h.kind, h.picture.map(|p| (p.position, p.kind)))).collect()
    };
    assert_eq!(is(only(SearchKind::Files, "price")), [(HitKind::File, None)]);
    assert_eq!(is(only(SearchKind::Polls, "")), [(HitKind::Poll, None)]);
    assert_eq!(is(only(SearchKind::Links, "")), [(HitKind::Message, None)]);
    let pictures = [AttachmentKind::Video, AttachmentKind::Photo].map(|kind| (HitKind::Message, Some((0, kind))));
    assert_eq!(is(only(SearchKind::Photos, "")), pictures);

    // A reply in a thread leads to the thread, unless it's in the chat too.
    bob.reply_in_thread(&group, &root, "Paint it teal").unwrap();
    let both = SendOptions { also_in_chat: true, ..SendOptions::in_thread(&root) };
    bob.send(&group, "Teal it is", &both).unwrap();
    settle(&everyone);
    let page = alice.search("teal", None, None, 50).unwrap();
    let threads: Vec<_> = page.hits.iter().map(|h| h.thread_root.clone()).collect();
    assert_eq!(threads, [None, Some(root)]);
    assert!(page.hits.iter().all(|h| h.conversation_id == group && !h.outgoing));
}

#[test]
fn a_search_comes_in_pages() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    for n in 1..=5 {
        bob.send_text(&group, &format!("tick {n}"), None).unwrap();
    }
    settle(&everyone);
    let first = alice.search("tick", None, None, 2).unwrap();
    // What comes in meanwhile is on none of the pages after it.
    bob.send_text(&group, "tick 6", None).unwrap();
    settle(&everyone);
    let second = alice.search("tick", None, first.next.as_deref(), 2).unwrap();
    let third = alice.search("tick", None, second.next.as_deref(), 2).unwrap();
    assert_eq!(third.next, None);
    let all: Vec<String> = [first, second, third].into_iter().flat_map(hits).collect();
    assert_eq!(all, [5, 4, 3, 2, 1].map(|n| format!("bob: [tick] {n}")));
    assert!(alice.search("tick", None, Some("nowhere"), 2).is_err());
}

#[test]
fn a_new_device_finds_what_came_with_it() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    bob.send_text(&group, "The key is under the mat", None).unwrap();
    settle(&[&alice, &bob]);
    let mac = net.link(&alice, "alice-mac", true);
    let tablet = net.link(&alice, "alice-tablet", false);
    settle(&[&alice, &bob, &mac, &tablet]);
    assert_eq!(found(&mac, "mat"), ["bob: The key is under the [mat]"]);
    assert_eq!(found(&tablet, "mat"), [""; 0]);
    bob.send_text(&group, "Or in the mat box", None).unwrap();
    settle(&[&alice, &bob, &mac, &tablet]);
    assert_eq!((found(&mac, "mat").len(), found(&tablet, "mat").len()), (2, 1));
}

#[test]
fn a_chat_opens_at_a_message_from_long_ago() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let ids: Vec<String> = (0..30).map(|n| bob.send_text(&group, &format!("m{n}"), None).unwrap()).collect();
    let reply = bob.reply_in_thread(&group, &ids[12], "aside").unwrap();
    settle(&[&alice, &bob]);
    let around = |id: &str, earlier: u32, later: u32| {
        let part = alice.messages_around(&group, id, earlier, later).unwrap();
        let texts: Vec<String> = part.messages.into_iter().filter(|m| !m.system).map(|m| m.text).collect();
        (texts, part.more_before, part.more_after)
    };
    let from_to = |a: u32, b: u32| (a..=b).map(|n| format!("m{n}")).collect::<Vec<_>>();
    assert_eq!(around(&ids[10], 3, 4), (from_to(7, 14), true, true));
    assert_eq!(around(&ids[29], 2, 10), (from_to(27, 29), true, false));
    assert_eq!(around(&ids[27], 0, 2), (from_to(27, 29), true, false));
    let (texts, before, after) = around(&ids[1], 50, 1);
    assert_eq!((texts, before, after), (from_to(0, 2), false, true));
    // The message has all it has in the chat.
    let part = alice.messages_around(&group, &ids[12], 0, 0).unwrap();
    assert_eq!(part.messages[0].thread.as_ref().unwrap().reply_count, 1);
    // One in a thread isn't in the chat, and one from nowhere is in neither.
    for nowhere in [reply.as_str(), &"0".repeat(32)] {
        assert!(alice.messages_around(&group, nowhere, 5, 5).is_err());
    }
}

#[test]
fn a_chat_shows_its_photos_files_and_links_by_themselves() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    let how = SendOptions::default();
    let mut photos = Vec::new();
    for n in 0..5 {
        let kind = if n == 3 { AttachmentKind::Video } else { AttachmentKind::Photo };
        photos.push(bob.send_media(&group, "", vec![a_file(&net, &format!("{n}.jpg"), kind)], &how).unwrap());
        bob.send_pending().unwrap();
    }
    let file = alice.send_media(&group, "", vec![a_file(&net, "plan.pdf", AttachmentKind::File)], &how).unwrap();
    alice.send_pending().unwrap();
    // In a thread too.
    let link = bob.reply_in_thread(&group, &photos[0], "See qwantarc.com").unwrap();
    bob.send_text(&group, "No link. At all", None).unwrap();
    settle(&everyone);

    let shared = |kind: SharedKind, before: Option<&str>, limit: u32| {
        let page = alice.shared(&group, kind, before, limit).unwrap();
        (page.messages.into_iter().map(|m| m.id).collect::<Vec<_>>(), page.more)
    };
    let latest_first: Vec<String> = photos.iter().rev().cloned().collect();
    assert_eq!(shared(SharedKind::Media, None, 50), (latest_first.clone(), false));
    assert_eq!(shared(SharedKind::Media, None, 2), (latest_first[..2].to_vec(), true));
    assert_eq!(shared(SharedKind::Media, Some(&latest_first[1]), 3), (latest_first[2..].to_vec(), false));
    assert_eq!(shared(SharedKind::Files, None, 50), (vec![file], false));
    assert_eq!(shared(SharedKind::Links, None, 50), (vec![link], false));
    // Deleted, it's gone from there.
    bob.delete_message(&group, &photos[4]).unwrap();
    settle(&everyone);
    assert_eq!(shared(SharedKind::Media, None, 50).0, latest_first[1..]);
}

// ---- drafts, sending later, without a sound ----

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

/// To go out then.
fn at(at_ms: i64) -> SendOptions<'static> {
    SendOptions { at_ms: Some(at_ms), ..Default::default() }
}

/// What was said in a chat.
fn said(client: &Client, chat: &str) -> Vec<String> {
    client.messages(chat, 200).unwrap().into_iter().filter(|m| !m.system).map(|m| m.text).collect()
}

/// What waits in a chat, and what's in the way of each.
fn waiting(client: &Client, chat: &str) -> Vec<(String, Option<LaterProblem>)> {
    client.later_messages(Some(chat)).unwrap().into_iter().map(|m| (m.text, m.problem)).collect()
}

#[test]
fn a_draft_stays_until_it_is_sent() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let root = bob.send_text(&group, "Who brings *what*?", None).unwrap();
    settle(&[&alice, &bob]);
    let draft = |client: &Client, thread: Option<&str>| client.draft(&group, thread).unwrap().map(|d| d.text);

    // One for the chat, which the list shows, and one for each thread.
    alice.set_draft(&group, None, "I could bring ", Some(&root)).unwrap();
    alice.set_draft(&group, Some(&root), "Salad", None).unwrap();
    assert_eq!(alice.conversation(&group).unwrap().draft.as_deref(), Some("I could bring "));
    // They're still there once the app has been closed.
    drop(alice);
    let alice = net.open("alice");
    let kept = alice.draft(&group, None).unwrap().unwrap();
    let answers = kept.reply_to.unwrap();
    assert_eq!((kept.text.as_str(), answers.id == root), ("I could bring ", true));
    assert_eq!((answers.sender.as_str(), answers.text.as_str()), ("bob", "Who brings what?"));
    let reply = bob.reply_in_thread(&group, &root, "Bread").unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(draft(&alice, Some(&reply)).as_deref(), Some("Salad"));
    assert!(draft(&bob, None).is_none() && draft(&bob, Some(&root)).is_none());

    // Another message (from a notification, say) leaves them. Sending what
    // one says clears that one.
    alice.send_text(&group, "On my way", None).unwrap();
    assert_eq!(draft(&alice, None).as_deref(), Some("I could bring "));
    alice.send_text(&group, "I could bring", Some(&root)).unwrap();
    assert_eq!(draft(&alice, None), None);
    assert_eq!(alice.conversation(&group).unwrap().draft, None);
    assert_eq!(draft(&alice, Some(&root)).as_deref(), Some("Salad"));
    alice.reply_in_thread(&group, &reply, "Salad").unwrap();
    assert_eq!(draft(&alice, Some(&root)), None);
    // So does a caption, and putting it aside for later.
    alice.set_draft(&group, None, "The beach", None).unwrap();
    let photo = a_file(&net, "beach.jpg", AttachmentKind::Photo);
    assert!(refused(alice.send_media(&group, "The beach", vec![photo.clone()], &at(now_ms() + HOUR))).contains("file"));
    assert_eq!(draft(&alice, None).as_deref(), Some("The beach"));
    alice.send_media(&group, "The beach", vec![photo], &SendOptions::default()).unwrap();
    assert_eq!(draft(&alice, None), None);
    alice.set_draft(&group, None, "Tomorrow, then", None).unwrap();
    alice.send(&group, "Tomorrow, then", &at(now_ms() + HOUR)).unwrap();
    assert_eq!(draft(&alice, None), None);

    // Nothing but spaces is none, and it goes with the chat's messages.
    alice.set_draft(&group, None, "Never mind", None).unwrap();
    alice.set_draft(&group, None, "  \n", None).unwrap();
    assert_eq!(draft(&alice, None), None);
    alice.set_draft(&group, None, "Never mind", None).unwrap();
    alice.clear_conversation(&group).unwrap();
    assert_eq!(draft(&alice, None), None);

    // Vanish mode leaves nothing behind.
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    alice.set_draft(&chat, None, "Between us", None).unwrap();
    alice.set_vanish_mode(&chat, true).unwrap();
    assert!(alice.draft(&chat, None).unwrap().is_none());
    assert_eq!(alice.conversation(&chat).unwrap().draft, None);
    alice.set_draft(&chat, None, "Between us two", None).unwrap();
    alice.set_vanish_mode(&chat, false).unwrap();
    assert!(alice.draft(&chat, None).unwrap().is_none());
}

#[test]
fn a_message_goes_at_its_time() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    let text = "Happy *birthday*, @bob!";
    let id = alice.send(&group, text, &at(now_ms() + HOUR)).unwrap();
    settle(&everyone);
    // Until then only its writer knows, and it isn't in the chat.
    assert!(said(&alice, &group).is_empty() && said(&bob, &group).is_empty());
    let chat = alice.conversation(&group).unwrap();
    assert_eq!((chat.later, chat.later_stuck), (1, false));
    let later = alice.later_messages(None).unwrap().remove(0);
    assert_eq!((&later.id, later.text.as_str(), later.problem, later.can_send), (&id, text, None, true));
    let runs: Vec<TextRun> = later.blocks.into_iter().flat_map(|b| b.runs).collect();
    assert!(runs.iter().any(|r| r.bold && r.text == "birthday"));
    assert!(runs.iter().any(|r| r.mention.as_deref() == Some("bob")));
    alice.skip_time(HOUR - MINUTE);
    settle(&everyone);
    assert!(said(&bob, &group).is_empty());
    assert!(net.woken().is_empty());

    alice.skip_time(MINUTE);
    settle(&everyone);
    for client in everyone {
        assert_eq!(message(client, &group, &id).text, text);
        assert_eq!(mentioned(client, &group, &id), ["bob"]);
    }
    assert_eq!(counts(&bob, &group), (1, 1, 1));
    assert_eq!(notified(&bob), ["Happy birthday, @bob!"]);
    assert_eq!(net.woken(), [["bob"]]);
    assert!(alice.later_messages(None).unwrap().is_empty());
    assert_eq!(alice.conversation(&group).unwrap().later, 0);

    // A fetch that's waiting for news is back in time for the next one.
    let started = std::time::Instant::now();
    let id = alice.send(&group, "And many more", &at(now_ms() + HOUR + 1500)).unwrap();
    let report = alice.sync(20_000).unwrap();
    assert!(started.elapsed() >= Duration::from_millis(1500) && started.elapsed() < Duration::from_secs(10));
    assert_eq!(report.updated_conversations, std::slice::from_ref(&group));
    bob.sync(0).unwrap();
    assert_eq!(message(&bob, &group, &id).text, "And many more");
    // One whose time came while the app was closed goes as soon as it's open.
    alice.send(&group, "Cake!", &at(now_ms() + HOUR + 100)).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    let started = std::time::Instant::now();
    alice.sync(20_000).unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
    bob.sync(0).unwrap();
    assert_eq!(said(&bob, &group).last().unwrap(), "Cake!");
}

/// Where a device has a message: the order everyone sees goes by that.
fn places(net: &Net, names: &[&str], id: &str) -> Vec<(i64, i64)> {
    let mut places = Vec::new();
    for name in names {
        let conn = net.db(name);
        let mut stmt = conn.prepare("SELECT epoch, seq FROM messages WHERE lower(hex(content_id)) = ?1").unwrap();
        let found = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap());
        let found: Vec<_> = found.collect();
        assert_eq!(found.len(), 1, "{name} has it once");
        places.extend(found);
        let queued = conn.query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(queued, 0, "{name} has nothing left to send");
    }
    places
}

#[test]
fn one_of_our_devices_sends_what_waits() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    net.register("carol");
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    let pass = |ms| [&alice, &mac].iter().for_each(|client| client.skip_time(ms));

    // The one it was written on goes first, whoever looks first.
    alice.send(&group, "One", &at(now_ms() + HOUR)).unwrap();
    settle(&everyone);
    assert_eq!(waiting(&mac, &group), [("One".into(), None)]);
    pass(HOUR);
    settle(&[&mac, &bob]);
    assert!(said(&bob, &group).is_empty());
    settle(&everyone);
    // It's switched off this time, so another goes a little later.
    alice.send(&group, "Two", &at(now_ms() + 2 * HOUR)).unwrap();
    settle(&everyone);
    pass(HOUR);
    settle(&[&mac, &bob]);
    assert_eq!(said(&bob, &group), ["One"]);
    pass(MINUTE);
    settle(&[&mac, &bob]);
    // Back on hours later, it sees that it has gone, and never says it hasn't.
    drop(alice);
    let alice = net.open("alice");
    alice.skip_time(6 * HOUR);
    assert_eq!(waiting(&alice, &group), [("Two".into(), None)]);
    assert!(!alice.conversation(&group).unwrap().later_stuck);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    for client in everyone {
        assert_eq!(said(client, &group), ["One", "Two"]);
        assert!(client.later_messages(None).unwrap().is_empty());
    }

    // Both send it, the Mac without a connection at first. It's one message
    // all the same, in the same place for everyone, also when the group has
    // changed in between.
    for (text, someone_joins) in [("Three", false), ("Four", true)] {
        let id = alice.send(&group, text, &at(now_ms() + 7 * HOUR)).unwrap();
        settle(&everyone);
        net.relay.down.store(true, Ordering::Relaxed);
        mac.send_later_now(&id).unwrap();
        assert_eq!(message(&mac, &group, &id).status, MessageStatus::Sending);
        net.relay.down.store(false, Ordering::Relaxed);
        alice.send_later_now(&id).unwrap();
        if someone_joins {
            bob.sync(0).unwrap();
            bob.add_members(&group, &["carol".into()]).unwrap();
            settle(&[&bob]);
        }
        settle(&everyone);
        let places = places(&net, &["alice", "alice-mac", "bob"], &id);
        assert!(places.iter().all(|place| *place == places[0]), "{places:?}");
        for client in [&alice, &mac] {
            assert_eq!(message(client, &group, &id).status, MessageStatus::Sent);
            assert!(client.later_messages(None).unwrap().is_empty());
        }
    }
    for client in everyone {
        assert_eq!(said(client, &group), ["One", "Two", "Three", "Four"]);
    }
}

#[test]
fn a_message_that_waits_can_be_changed_on_any_device() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    let id = alice.send(&group, "Dinner at 7", &at(now_ms() + HOUR)).unwrap();
    let gone = alice.send(&group, "Bring wine", &at(now_ms() + 2 * HOUR)).unwrap();
    settle(&everyone);
    mac.change_later(&id, Some("Dinner at 8 "), Some(now_ms() + 3 * HOUR)).unwrap();
    mac.cancel_later(&gone).unwrap();
    settle(&everyone);
    for client in [&alice, &mac] {
        assert_eq!(waiting(client, &group), [("Dinner at 8".into(), None)]);
        assert_eq!(client.conversation(&group).unwrap().later, 1);
    }
    assert!(refused(alice.cancel_later(&gone)).contains("isn't waiting"));
    alice.skip_time(2 * HOUR);
    mac.skip_time(2 * HOUR);
    settle(&everyone);
    assert!(said(&bob, &group).is_empty());

    // A device linked later knows of it too, whether or not it got what was
    // said before.
    for (name, with_history) in [("alice-pad", true), ("alice-pc", false)] {
        let device = net.link(&alice, name, with_history);
        settle(&[&alice, &mac, &bob, &device]);
        assert_eq!(waiting(&device, &group), [("Dinner at 8".into(), None)], "{name}");
    }
    alice.send_later_now(&id).unwrap();
    settle(&everyone);
    assert_eq!(said(&bob, &group), ["Dinner at 8"]);
    assert!(waiting(&mac, &group).is_empty());

    // What can't be.
    let now = now_ms() + 2 * HOUR;
    assert!(refused(alice.send(&group, "Yesterday", &at(now - MINUTE))).contains("still to come"));
    assert!(refused(alice.send(&group, "Some day", &at(now + MAX_LATER_MS + MINUTE))).contains("a year"));
    let id = alice.send(&group, "Tomorrow", &at(now + HOUR)).unwrap();
    assert!(refused(alice.change_later(&id, Some(" "), None)).contains("empty"));
    assert!(refused(alice.change_later(&id, None, Some(now - MINUTE))).contains("still to come"));
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    alice.set_vanish_mode(&chat, true).unwrap();
    assert!(refused(alice.send(&chat, "Psst", &at(now + HOUR))).contains("vanish mode"));
    for _ in 1..MAX_LATER {
        alice.send(&group, "Again", &at(now + HOUR)).unwrap();
    }
    assert!(refused(alice.send(&group, "Again", &at(now + HOUR))).contains("too many"));
    assert_eq!(waiting(&alice, &group).len(), MAX_LATER);
    // Deleting the chat drops them all, everywhere.
    settle(&everyone);
    assert_eq!(waiting(&mac, &group).len(), MAX_LATER);
    alice.delete_conversation(&group).unwrap();
    settle(&everyone);
    assert!(mac.later_messages(None).unwrap().is_empty());
}

#[test]
fn anything_said_can_wait_but_files() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    let root = bob.send_text(&group, "Who brings *what*?", None).unwrap();
    settle(&everyone);
    read(&everyone, &group);
    let time = now_ms() + HOUR;
    let quietly = SendOptions { silent: true, ..at(time) };
    let how = SendOptions { reply_to: Some(&root), in_thread: true, also_in_chat: true, ..quietly };
    let reply = alice.send(&group, "Salad", &how).unwrap();
    let how = SendOptions { reply_to: Some(&root), ..at(time) };
    let answer = alice.send(&group, "Good question", &how).unwrap();
    let ask = alice.send_poll(&group, "Red or white?", &answers(&["Red", "White"]), false, &at(time)).unwrap();
    let later = |id: &str| alice.later_messages(Some(&group)).unwrap().into_iter().find(|m| m.id == id).unwrap();
    let salad = later(&reply);
    assert_eq!((salad.thread_root, salad.also_in_chat, salad.silent), (Some(root.clone()), true, true));
    assert!(salad.reply_to.is_none());
    let quoted = later(&answer).reply_to.unwrap();
    assert_eq!((quoted.sender.as_str(), quoted.text.as_str()), ("bob", "Who brings what?"));
    let wine = later(&ask).poll.unwrap();
    let choices: Vec<&str> = wine.options.iter().map(|o| o.text.as_str()).collect();
    assert_eq!((wine.question.as_str(), choices, wine.voters), ("Red or white?", vec!["Red", "White"], 0));
    assert!(refused(alice.change_later(&ask, Some("Red?"), None)).contains("poll"));
    alice.change_later(&ask, None, Some(time - MINUTE)).unwrap();

    // What it answers can go before it does.
    bob.delete_message(&group, &root).unwrap();
    settle(&everyone);
    assert_eq!(later(&answer).reply_to.unwrap().text, "Message deleted");
    alice.skip_time(HOUR);
    settle(&everyone);
    bob.vote(&group, &ask, &[1]).unwrap();
    settle(&everyone);
    for client in everyone {
        let salad = message(client, &group, &reply);
        assert_eq!((salad.thread_root, salad.also_in_chat, salad.silent), (Some(root.clone()), true, true));
        assert_eq!(message(client, &group, &answer).reply_to.unwrap().id, root);
        assert!(poll(client, &group, &ask).contains("White") && poll(client, &group, &ask).ends_with("bob (1)"));
    }
}

#[test]
fn what_is_in_the_way_of_a_message_is_said() {
    let net = Net::new();
    let alice = net.register("alice");
    let bob = net.open("bob");
    let recovery = bob.register("bob").unwrap().recovery_key;
    let everyone = [&alice, &bob];
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);

    // Nobody was there at its time, nor for an hour after.
    let lunch = "Are we still on for lunch?";
    let id = alice.send(&chat, lunch, &at(now_ms() + HOUR)).unwrap();
    alice.skip_time(3 * HOUR);
    settle(&everyone);
    assert_eq!(waiting(&alice, &chat), [(lunch.into(), Some(LaterProblem::Late))]);
    let summary = alice.conversation(&chat).unwrap();
    assert_eq!((summary.later, summary.later_stuck), (1, true));
    assert!(alice.later_messages(None).unwrap()[0].can_send);
    assert!(said(&bob, &chat).is_empty());
    // Changing only the words doesn't make it go; a new time does.
    assert!(refused(alice.change_later(&id, Some("Lunch?"), None)).contains("still to come"));
    alice.change_later(&id, Some("Lunch?"), Some(now_ms() + 4 * HOUR)).unwrap();
    assert_eq!(waiting(&alice, &chat), [("Lunch?".into(), None)]);
    alice.skip_time(3 * HOUR);
    settle(&everyone);
    alice.send_later_now(&id).unwrap();
    settle(&everyone);
    assert_eq!(said(&bob, &chat), ["Lunch?"]);

    // Someone we block gets nothing, until we let them through again.
    let time = now_ms() + 7 * HOUR;
    let id = alice.send(&chat, "Sorry I missed you", &at(time)).unwrap();
    alice.set_blocked("bob", true).unwrap();
    alice.skip_time(HOUR);
    settle(&everyone);
    assert_eq!(waiting(&alice, &chat), [("Sorry I missed you".into(), Some(LaterProblem::Blocked))]);
    assert!(!alice.later_messages(None).unwrap()[0].can_send);
    refused(alice.send_later_now(&id));
    alice.set_blocked("bob", false).unwrap();
    settle(&everyone);
    assert_eq!(said(&bob, &chat), ["Lunch?", "Sorry I missed you"]);

    // It was written for the bob of then: with a new safety number, we say.
    let time = now_ms() + 8 * HOUR;
    let id = alice.send(&chat, "The door code is 4711", &at(time)).unwrap();
    bob.reset_identity(&recovery).unwrap();
    settle(&everyone);
    assert_eq!(waiting(&alice, &chat), [("The door code is 4711".into(), Some(LaterProblem::Ended))]);
    let again = bob.start_direct_chat("alice").unwrap();
    settle(&everyone);
    alice.skip_time(HOUR);
    settle(&everyone);
    assert_eq!(waiting(&alice, &again), [("The door code is 4711".into(), Some(LaterProblem::NewSafetyNumber))]);
    assert!(said(&bob, &again).iter().all(|text| !text.contains("4711")));
    alice.send_later_now(&id).unwrap();
    settle(&everyone);
    assert_eq!(said(&bob, &again).last().unwrap(), "The door code is 4711");

    // A group we've left.
    let group = alice.create_group("Trip", &["bob".into()], "").unwrap();
    settle(&everyone);
    let id = alice.send(&group, "Tickets are booked", &at(now_ms() + 10 * HOUR)).unwrap();
    alice.leave_conversation(&group).unwrap();
    settle(&everyone);
    assert_eq!(waiting(&alice, &group), [("Tickets are booked".into(), Some(LaterProblem::Ended))]);
    alice.cancel_later(&id).unwrap();
    assert!(!alice.conversation(&group).unwrap().later_stuck);
}

/// A 1:1 chat that ends and starts again carries on, with what was still to
/// be said in it.
#[test]
fn what_waits_goes_along_when_a_chat_starts_again() {
    let net = Net::new();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    let mut chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    alice.send(&chat, "See you there", &at(now_ms() + HOUR)).unwrap();
    alice.set_draft(&chat, None, "By the way", None).unwrap();
    settle(&everyone);
    for _ in 0..2 {
        bob.leave_conversation(&chat).unwrap();
        settle(&everyone);
        let next = bob.start_direct_chat("alice").unwrap();
        settle(&everyone);
        assert_ne!(next, chat);
        chat = next;
    }
    for client in [&alice, &mac] {
        assert_eq!(waiting(client, &chat), [("See you there".into(), None)]);
    }
    assert_eq!(alice.conversation(&chat).unwrap().draft.as_deref(), Some("By the way"));
    alice.skip_time(HOUR);
    settle(&everyone);
    for client in everyone {
        assert_eq!(said(client, &chat), ["See you there"]);
        assert!(client.later_messages(None).unwrap().is_empty());
    }
}

#[test]
fn a_locked_chat_keeps_what_waits_to_itself() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    alice.send(&group, "Surprise!", &at(now_ms() + HOUR)).unwrap();
    alice.set_locked(&group, true).unwrap();
    assert!(alice.later_messages(None).unwrap().is_empty());
    assert_eq!(waiting(&alice, &group), [("Surprise!".into(), None)]);
    // It still goes.
    alice.skip_time(HOUR);
    settle(&[&alice, &bob]);
    assert_eq!(said(&bob, &group), ["Surprise!"]);
}

#[test]
fn a_message_can_come_without_a_sound() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    let quiet = SendOptions { silent: true, ..Default::default() };
    let text = "Notes from today, @bob";
    let id = alice.send(&group, text, &quiet).unwrap();
    let photo = alice.send_media(&group, "", vec![a_file(&net, "notes.jpg", AttachmentKind::Photo)], &quiet).unwrap();
    alice.send_pending().unwrap();
    settle(&everyone);
    // Nobody is woken or notified. It's unread all the same, and says whom
    // it's for.
    assert!(net.woken().is_empty());
    assert!(notified(&bob).is_empty() && notified(&carol).is_empty());
    assert_eq!((counts(&bob, &group), counts(&carol, &group)), ((2, 1, 2), (2, 0, 2)));
    for client in everyone {
        assert!(message(client, &group, &id).silent && message(client, &group, &photo).silent);
    }
    // One with a sound tells only of itself.
    let loud = alice.send_text(&group, "Read them by Friday", None).unwrap();
    settle(&everyone);
    assert!(!message(&bob, &group, &loud).silent);
    assert_eq!(notified(&bob), ["Read them by Friday"]);
    assert_eq!(net.woken(), [["bob", "carol"]]);
    // A device linked later knows which was which.
    let mac = net.link(&bob, "bob-mac", true);
    settle(&[&alice, &bob, &carol, &mac]);
    assert!(message(&mac, &group, &id).silent && !message(&mac, &group, &loud).silent);
}

// ---- saved messages and reminders ----

/// What we saved, in the order it's listed.
fn saved(client: &Client) -> Vec<String> {
    client.saved_messages(None).unwrap().into_iter().map(|s| s.message.text).collect()
}

/// What an app that has `has` is told, on a device that can't wake up.
fn look(client: &Client, has: &[String]) -> ReminderChanges {
    client.reminders_to_show(has, false, 10).unwrap()
}

/// The same on one that can.
fn rings(client: &Client) -> ReminderChanges {
    client.reminders_to_show(&[], true, 10).unwrap()
}

fn ids(changes: &ReminderChanges) -> Vec<String> {
    changes.show.iter().map(|r| r.id.clone()).collect()
}

/// Leaves everything as it is.
fn quiet(changes: ReminderChanges) -> bool {
    changes.show.is_empty() && changes.withdraw.is_empty()
}

#[test]
fn what_we_save_is_on_all_our_devices_and_nobody_elses() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    let invoice = bob.send_text(&group, "The invoice is due on Friday", None).unwrap();
    let ours = alice.send_text(&group, "I'll see to it", None).unwrap();
    let reply = bob.reply_in_thread(&group, &invoice, "Thanks!").unwrap();
    settle(&everyone);
    for id in [&invoice, &ours, &reply] {
        alice.save_message(&group, id, None).unwrap();
        alice.skip_time(10);
    }
    settle(&everyone);
    for client in [&alice, &mac] {
        assert_eq!(saved(client), ["Thanks!", "I'll see to it", "The invoice is due on Friday"]);
        assert!(message(client, &group, &reply).saved);
        let last = client.saved_messages(Some(&group)).unwrap().remove(0);
        assert_eq!((&last.conversation_id, last.message.thread_root.as_ref()), (&group, Some(&invoice)));
    }
    assert!(saved(&bob).is_empty() && !message(&bob, &group, &invoice).saved);

    // It's the message itself: it reads as it does now. Saving it again
    // leaves it where it is.
    bob.edit_message(&group, &invoice, "The invoice is due on Monday").unwrap();
    settle(&everyone);
    alice.save_message(&group, &invoice, None).unwrap();
    mac.unsave_message(&reply).unwrap();
    settle(&everyone);
    for client in [&alice, &mac] {
        assert_eq!(saved(client), ["I'll see to it", "The invoice is due on Monday"]);
        assert!(!message(client, &group, &reply).saved);
    }
    // Devices linked later have it too, as far as they have the messages.
    let [pad, pc] = [("alice-pad", true), ("alice-pc", false)].map(|(name, history)| net.link(&alice, name, history));
    settle(&[&alice, &mac, &bob, &pad, &pc]);
    assert_eq!(saved(&pad), ["I'll see to it", "The invoice is due on Monday"]);
    assert!(saved(&pc).is_empty());

    // What's saved in a locked chat shows only in there.
    alice.set_locked(&group, true).unwrap();
    assert!(saved(&alice).is_empty());
    assert_eq!(alice.saved_messages(Some(&group)).unwrap().len(), 2);
}

#[test]
fn only_what_someone_said_can_be_saved() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    let id = alice.send_text(&group, "Buy milk", None).unwrap();
    let gone = alice.send_text(&group, "Buy mlik", None).unwrap();
    alice.delete_message(&group, &gone).unwrap();
    let notice = alice.messages(&group, 10).unwrap().into_iter().find(|m| m.system).unwrap().id;
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    alice.set_vanish_mode(&chat, true).unwrap();
    let secret = alice.send_text(&chat, "The code is 4711", None).unwrap();
    for (chat, id, why) in [
        (&group, &notice, "someone said"),
        (&group, &gone, "deleted"),
        (&chat, &secret, "vanish mode"),
        (&chat, &id, "no such message"),
    ] {
        assert!(refused(alice.save_message(chat, id, None)).contains(why), "{why}");
    }
    let now = now_ms();
    assert!(refused(alice.save_message(&group, &id, Some(now - MINUTE))).contains("still to come"));
    assert!(refused(alice.save_message(&group, &id, Some(now + MAX_REMINDER_MS + MINUTE))).contains("a year"));
    assert!(alice.saved_messages(None).unwrap().is_empty());

    // There's an end to it.
    alice.save_message(&group, &id, None).unwrap();
    let conn = net.db("alice");
    let conversation_id = hex::decode(&group).unwrap();
    for n in 1..MAX_SAVED as u128 {
        let (id, now) = (n.to_be_bytes(), now_ms());
        conn.execute(
            "INSERT INTO messages (conversation_id, content_id, sender_account, sender_username, outgoing, system, \
             sent_at, received_at, text, status) VALUES (?1, ?2, x'01', 'alice', 1, 0, ?3, ?3, 'Buy more', 1)",
            params![conversation_id, id, now],
        )
        .unwrap();
        let saved = Saved { conversation_id: conversation_id.clone(), saved_at_ms: now, remind_at_ms: 0 };
        conn.execute("INSERT INTO settings VALUES (9, ?1, ?2, ?3)", params![id, saved.encode_to_vec(), now]).unwrap();
    }
    assert_eq!(saved(&alice).len(), MAX_SAVED);
    let one_more = alice.send_text(&group, "And eggs", None).unwrap();
    assert!(refused(alice.save_message(&group, &one_more, None)).contains("too many"));
    // What's saved already can still get a reminder.
    alice.save_message(&group, &id, Some(now + HOUR)).unwrap();
    alice.unsave_message(&id).unwrap();
    alice.save_message(&group, &one_more, None).unwrap();
}

#[test]
fn a_saved_message_that_goes_leaves_the_list() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    let theirs = bob.send_text(&group, "Meet at the *old* place", None).unwrap();
    let ours = alice.send_text(&group, "On my way", None).unwrap();
    let kept = bob.send_text(&group, "Bring a coat", None).unwrap();
    settle(&everyone);
    let time = now_ms() + HOUR;
    for id in [&theirs, &ours, &kept] {
        alice.save_message(&group, id, Some(time)).unwrap();
    }
    settle(&everyone);
    let has = ids(&look(&alice, &[]));
    assert_eq!(has.len(), 3);

    bob.delete_message(&group, &theirs).unwrap();
    alice.delete_message(&group, &ours).unwrap();
    settle(&everyone);
    for client in [&alice, &mac] {
        assert_eq!(saved(client), ["Bring a coat"]);
        assert_eq!(look(client, &has).withdraw.len(), 2);
    }
    // Nothing's left of them, on either.
    for name in ["alice", "alice-mac"] {
        let left = "SELECT COUNT(*) FROM settings WHERE kind = 9 AND value != x''";
        assert_eq!(net.db(name).query_row(left, [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    // A chat that's cleared on one device keeps its messages on the others,
    // and what was saved of them.
    alice.clear_conversation(&group).unwrap();
    settle(&everyone);
    assert!(saved(&alice).is_empty());
    assert_eq!(look(&alice, &has).withdraw.len(), 3);
    assert_eq!(saved(&mac), ["Bring a coat"]);
    // So does one that's deleted there.
    alice.delete_conversation(&group).unwrap();
    settle(&everyone);
    assert_eq!(saved(&mac), ["Bring a coat"]);
    mac.delete_conversation(&group).unwrap();
    assert!(saved(&mac).is_empty());
}

#[test]
fn a_reminder_rings_once_on_each_device() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    let id = bob.send_text(&group, "The invoice is due on *Friday*", None).unwrap();
    settle(&everyone);
    let ours = alice.reply_in_thread(&group, &id, "I'll pay it").unwrap();
    settle(&everyone);
    let time = now_ms() + HOUR;
    alice.save_message(&group, &ours, Some(time + MINUTE)).unwrap();
    alice.save_message(&group, &id, Some(time)).unwrap();
    settle(&everyone);
    // Until then, each knows when to look again.
    for client in [&alice, &mac] {
        assert_eq!(message(client, &group, &id).remind_at_ms, Some(time));
        let changes = rings(client);
        assert_eq!(changes.next_at_ms, Some(time));
        assert!(quiet(changes));
    }
    assert!(rings(&bob).next_at_ms.is_none());
    for client in [&alice, &mac] {
        client.skip_time(HOUR + 1000);
        let changes = rings(client);
        assert_eq!(changes.next_at_ms, Some(time + MINUTE));
        let [reminder] = <[_; 1]>::try_from(changes.show).unwrap();
        assert_eq!((reminder.kind, reminder.at_ms, &reminder.message_id), (ReminderKind::Saved, time, &id));
        assert_eq!((reminder.title.as_str(), reminder.is_group, reminder.locked), ("Design", true, false));
        assert_eq!((reminder.sender_name.as_str(), reminder.text.as_str()), ("bob", "The invoice is due on Friday"));
        // It may have been swiped away since. It's still to be done, so it's
        // on top of the list, although the other was saved later.
        assert!(quiet(rings(client)));
        assert_eq!(client.saved_messages(None).unwrap()[0].message.id, id);
    }
    // One that's up stays, until it's done with on any device.
    mac.skip_time(MINUTE);
    let last = rings(&mac).show.remove(0);
    assert_eq!((last.sender_name.as_str(), last.thread_root.as_ref()), ("You", Some(&id)));
    let up = [last.id];
    assert!(quiet(mac.reminders_to_show(&up, true, 10).unwrap()));
    alice.unsave_message(&ours).unwrap();
    settle(&everyone);
    assert_eq!(mac.reminders_to_show(&up, true, 10).unwrap().withdraw, up);
    // The phone was a minute behind: that one never rings there.
    alice.skip_time(HOUR);
    assert!(quiet(rings(&alice)));

    // Put off, it rings again. Without a time it's only saved.
    alice.save_message(&group, &id, Some(time + 3 * HOUR)).unwrap();
    settle(&everyone);
    for client in [&alice, &mac] {
        client.skip_time(3 * HOUR);
        assert_eq!(rings(client).show.len(), 1);
    }
    mac.save_message(&group, &id, None).unwrap();
    settle(&everyone);
    assert_eq!(saved(&alice).len(), 1);
    assert_eq!(message(&alice, &group, &id).remind_at_ms, None);
    assert_eq!(rings(&alice).next_at_ms, None);
}

/// An iPhone can't wake up at a time, so its app gives the system what's to be
/// shown ahead of time, and keeps that up to date.
#[test]
fn reminders_can_be_given_to_the_system_ahead_of_time() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    let id = bob.send_text(&group, "The meeting is at 5", None).unwrap();
    settle(&everyone);
    let time = now_ms() + HOUR;
    alice.save_message(&group, &id, Some(time)).unwrap();
    let first = look(&alice, &[]);
    let has = ids(&first);
    assert_eq!((first.show[0].at_ms, first.show[0].text.as_str()), (time, "The meeting is at 5"));
    assert!(quiet(look(&alice, &has)));
    // The system lost it: once more.
    assert_eq!(ids(&look(&alice, &[])), has);

    // Its words change with the message, and go when the chat is locked.
    bob.edit_message(&group, &id, "The meeting is at 6").unwrap();
    settle(&everyone);
    let changed = look(&alice, &has);
    assert_eq!((ids(&changed), changed.withdraw.len()), (has.clone(), 0));
    assert_eq!(changed.show[0].text, "The meeting is at 6");
    assert!(quiet(look(&alice, &has)));
    alice.set_locked(&group, true).unwrap();
    let locked = look(&alice, &has).show.remove(0);
    assert_eq!((&locked.id, locked.locked), (&has[0], true));
    assert_eq!([locked.title, locked.sender_name, locked.text], ["", "", ""]);
    alice.set_locked(&group, false).unwrap();
    assert_eq!(look(&alice, &has).show[0].title, "Design");

    // At another time it's another one.
    alice.save_message(&group, &id, Some(time + MINUTE)).unwrap();
    let moved = look(&alice, &has);
    assert_eq!((moved.withdraw.clone(), moved.show[0].at_ms), (has.clone(), time + MINUTE));
    let has = ids(&moved);
    // It has rung. What's on the screen stays, whatever becomes of the
    // message; what's swiped away doesn't come back.
    alice.skip_time(2 * HOUR);
    bob.edit_message(&group, &id, "The meeting is off").unwrap();
    settle(&everyone);
    assert!(quiet(look(&alice, &has)));
    assert!(quiet(look(&alice, &[])));
    // But not what's in a chat that's locked now.
    alice.set_locked(&group, true).unwrap();
    assert_eq!(look(&alice, &has).withdraw, has);
    assert!(quiet(look(&alice, &[])));
    alice.set_locked(&group, false).unwrap();

    // The system takes only so many: the first ones first.
    let now = now_ms() + 2 * HOUR;
    let texts = ["three", "one", "two"];
    for (text, minutes) in texts.into_iter().zip([3, 1, 2]) {
        let id = bob.send_text(&group, text, None).unwrap();
        settle(&everyone);
        alice.save_message(&group, &id, Some(now + minutes * MINUTE)).unwrap();
    }
    let some = alice.reminders_to_show(&[], false, 2).unwrap();
    let said: Vec<&str> = some.show.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(said, ["one", "two"]);
    let rest = look(&alice, &ids(&some));
    assert_eq!((rest.show.len(), rest.show[0].text.as_str()), (1, "three"));
}

#[test]
fn a_device_that_was_off_rings_when_it_is_back() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    settle(&[&alice, &mac, &bob]);
    let id = bob.send_text(&group, "Water the plants", None).unwrap();
    settle(&[&alice, &mac, &bob]);
    assert!(quiet(rings(&mac)));
    // The Mac is off while the phone is told, and at the time.
    drop(mac);
    alice.save_message(&group, &id, Some(now_ms() + HOUR)).unwrap();
    settle(&[&alice, &bob]);
    let mac = net.open("alice-mac");
    mac.skip_time(5 * HOUR);
    assert!(quiet(rings(&mac)));
    settle(&[&mac]);
    assert_eq!(rings(&mac).show[0].text, "Water the plants");
    assert!(quiet(rings(&mac)));

    // One linked only then has it on its list, but doesn't ring for what's
    // from before its time.
    let pad = net.link(&alice, "alice-pad", true);
    pad.skip_time(5 * HOUR);
    settle(&[&alice, &pad]);
    assert_eq!(saved(&pad), ["Water the plants"]);
    assert!(quiet(rings(&pad)));
    let next = now_ms() + 6 * HOUR;
    alice.skip_time(5 * HOUR);
    alice.save_message(&group, &id, Some(next)).unwrap();
    settle(&[&alice, &pad]);
    pad.skip_time(HOUR);
    assert_eq!(rings(&pad).show.len(), 1);
}

#[test]
fn a_message_that_waits_for_us_rings_too() {
    let net = Net::new();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    let time = now_ms() + HOUR;
    alice.send(&chat, "Happy *birthday*!", &at(time)).unwrap();
    settle(&everyone);
    // A device that wakes up sends it at its turn, so it has nothing to say.
    for (client, turn) in [(&alice, 0), (&mac, 20_000)] {
        let changes = rings(client);
        assert_eq!(changes.next_at_ms, Some(time + turn));
        assert!(quiet(changes));
    }
    // One that can't says it's ready, once both have had their turn.
    let ready = look(&alice, &[]);
    assert_eq!((ready.show[0].kind, ready.show[0].at_ms), (ReminderKind::ReadyToSend, time + 40_000));
    assert_eq!((ready.show[0].title.as_str(), ready.show[0].text.as_str()), ("bob", "Happy birthday!"));
    let has = ids(&ready);
    // The Mac was there.
    mac.skip_time(HOUR + MINUTE);
    settle(&everyone);
    assert_eq!(said(&bob, &chat), ["Happy birthday!".replace("birthday", "*birthday*")]);
    let sent = look(&alice, &has);
    assert_eq!((sent.withdraw, sent.show.len()), (has, 0));

    // Nobody was, for more than an hour: each device says so, once.
    let id = alice.send(&chat, "See you at 8", &at(time + 2 * HOUR)).unwrap();
    settle(&everyone);
    alice.skip_time(5 * HOUR);
    mac.skip_time(5 * HOUR);
    settle(&everyone);
    for client in [&alice, &mac] {
        let changes = rings(client);
        assert_eq!((changes.show[0].kind, changes.show[0].text.as_str()), (ReminderKind::NotSent, "See you at 8"));
        assert!(quiet(rings(client)));
        assert!(quiet(look(client, &ids(&changes))));
    }
    let up = {
        alice.set_locked(&chat, true).unwrap();
        alice.set_blocked("bob", true).unwrap();
        look(&alice, &[])
    };
    // It's the same that's in the way, or worse, at the time it was to go.
    assert_eq!(up.show.len(), 1);
    assert!(up.show[0].locked && up.show[0].text.is_empty());
    mac.cancel_later(&id).unwrap();
    settle(&everyone);
    assert_eq!(look(&alice, &ids(&up)).withdraw, ids(&up));
}

/// What was saved in a 1:1 chat that ends and starts again is found in the
/// new one, and its reminder with it.
#[test]
fn saved_messages_go_along_when_a_chat_starts_again() {
    let net = Net::new();
    let [alice, bob] = ["alice", "bob"].map(|name| net.register(name));
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    let mut chat = alice.start_direct_chat("bob").unwrap();
    settle(&everyone);
    let id = bob.send_text(&chat, "My new number is 555", None).unwrap();
    settle(&everyone);
    let time = now_ms() + HOUR;
    alice.save_message(&chat, &id, Some(time)).unwrap();
    settle(&everyone);
    let has = ids(&look(&alice, &[]));
    for _ in 0..2 {
        bob.leave_conversation(&chat).unwrap();
        settle(&everyone);
        let next = bob.start_direct_chat("alice").unwrap();
        settle(&everyone);
        assert_ne!(next, chat);
        chat = next;
    }
    for client in [&alice, &mac] {
        let found = client.saved_messages(None).unwrap().remove(0);
        assert_eq!((&found.conversation_id, &found.message.id), (&chat, &id));
        assert_eq!(found.message.remind_at_ms, Some(time));
    }
    assert!(quiet(look(&alice, &has)));
    // Deleted there, it's gone from the list too.
    bob.delete_message(&chat, &id).unwrap();
    settle(&everyone);
    for client in [&alice, &mac] {
        assert!(client.saved_messages(None).unwrap().is_empty());
    }
    assert_eq!(look(&alice, &has).withdraw, has);
}

#[test]
fn a_group_can_notify_only_for_mentions_and_replies() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let mac = net.link(&bob, "bob-mac", true);
    let everyone = [&alice, &bob, &mac, &carol];
    settle(&everyone);
    bob.set_notification_level(&group, FOR_US).unwrap();
    let ours = bob.send_text(&group, "Which blue?", None).unwrap();
    settle(&everyone);
    read(&everyone, &group);
    for client in [&bob, &mac] {
        assert_eq!(client.conversation(&group).unwrap().level, FOR_US);
    }
    assert_eq!(carol.conversation(&group).unwrap().level, EVERYTHING);

    // What isn't for bob counts in the list, but not on the icon.
    alice.send_text(&group, "Morning all", None).unwrap();
    alice.send_text(&group, "@carol is back", None).unwrap();
    alice.send_text(&group, "The darker one", Some(&ours)).unwrap();
    alice.send_text(&group, "@bob, see?", None).unwrap();
    alice.reply_in_thread(&group, &ours, "Or navy").unwrap();
    alice.send_text(&group, "Lunch, @everyone", None).unwrap();
    settle(&everyone);
    for client in [&bob, &mac] {
        assert_eq!(notified(client), ["The darker one", "@bob, see?", "Or navy", "Lunch, @everyone"]);
        assert_eq!(counts(client, &group), (6, 4, 4));
    }
    // Carol hears everything but the reply in a thread she isn't in.
    assert_eq!(notified(&carol).len(), 5);
    assert_eq!(counts(&carol, &group), (5, 2, 5));

    // Muted is silent whatever a message says, on the icon too; the list
    // still shows that something's for him.
    read(&everyone, &group);
    bob.mute_conversation(&group, Some(MUTED_FOREVER)).unwrap();
    settle(&everyone);
    alice.send_text(&group, "@bob?", None).unwrap();
    settle(&everyone);
    for client in [&bob, &mac] {
        assert!(notified(client).is_empty());
        assert_eq!(counts(client, &group), (1, 1, 0));
    }

    // And back, from the other device.
    bob.mute_conversation(&group, None).unwrap();
    settle(&everyone);
    mac.set_notification_level(&group, EVERYTHING).unwrap();
    settle(&everyone);
    alice.send_text(&group, "Anything new?", None).unwrap();
    settle(&everyone);
    for client in [&bob, &mac] {
        assert_eq!(client.conversation(&group).unwrap().level, EVERYTHING);
        assert_eq!(notified(client), ["Anything new?"]);
    }

    // A 1:1 chat has only the mute.
    let chat = alice.start_direct_chat("bob").unwrap();
    assert!(matches!(alice.set_notification_level(&chat, FOR_US), Err(Error::InvalidInput(_))));
}

/// What one device has read is read on the others, and nothing more: a
/// device that slept shows what came after.
#[test]
fn a_device_that_slept_shows_what_nobody_read() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let mac = net.link(&bob, "bob-mac", true);
    let everyone = [&alice, &bob, &mac];
    settle(&everyone);
    read(&everyone, &group);
    settle(&everyone);
    let root = alice.send_text(&group, "@bob, one", None).unwrap();
    settle(&everyone);
    // The Mac sleeps from here. Bob reads on the phone, and more comes.
    bob.mark_read(&group).unwrap();
    alice.send_text(&group, "two", None).unwrap();
    bob.sync(0).unwrap();
    bob.mark_read(&group).unwrap();
    alice.send_text(&group, "@bob, three", None).unwrap();
    alice.reply_in_thread(&group, &root, "@bob, four").unwrap();
    alice.reply_in_thread(&group, &root, "@bob, five").unwrap();
    settle(&[&mac]);
    assert_eq!(counts(&mac, &group), (3, 3, 3));
    assert_eq!(notified(&mac), ["@bob, three", "@bob, four", "@bob, five"]);

    // Reading the thread takes what's in it off the chat's count too.
    settle(&everyone);
    assert_eq!(counts(&bob, &group), (3, 3, 3));
    bob.mark_thread_read(&group, &root).unwrap();
    alice.reply_in_thread(&group, &root, "@bob, six").unwrap();
    settle(&everyone);
    for client in [&bob, &mac] {
        assert_eq!(counts(client, &group), (2, 2, 2));
        assert_eq!(message(client, &group, &root).thread.unwrap().unread_count, 1);
    }

    // Deleted before it was read, there's nothing left to read.
    let id = alice.send_text(&group, "@bob, oops", None).unwrap();
    settle(&everyone);
    assert_eq!(counts(&mac, &group), (3, 3, 3));
    alice.delete_message(&group, &id).unwrap();
    settle(&everyone);
    for client in [&bob, &mac] {
        assert_eq!(counts(client, &group), (2, 2, 2));
    }
}

#[test]
fn a_notification_goes_once_its_message_is_read_elsewhere_or_deleted() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let bobs_mac = net.link(&bob, "bob-mac", true);
    let everyone = [&alice, &bob, &bobs_mac];
    settle(&everyone);
    read(&[&alice, &bob, &bobs_mac], &group);

    let first = alice.send_text(&group, "one", None).unwrap();
    let second = alice.send_text(&group, "two", None).unwrap();
    let third = alice.send_text(&group, "three", None).unwrap();
    settle(&everyone);
    let shown: Vec<String> = bob.take_notifications(10).unwrap().into_iter().map(|n| n.message_id).collect();
    assert_eq!(shown, [first.clone(), second.clone(), third.clone()]);
    let mut still = bob.still_unread(&shown).unwrap();
    still.sort();
    let mut all = shown.clone();
    all.sort();
    assert_eq!(still, all, "nobody has read them");

    alice.delete_message(&group, &second).unwrap();
    settle(&everyone);
    assert!(!bob.still_unread(&shown).unwrap().contains(&second), "it was deleted");
    assert_eq!(bob.still_unread(&shown).unwrap().len(), 2);

    bobs_mac.mark_read(&group).unwrap();
    settle(&everyone);
    assert!(bob.still_unread(&shown).unwrap().is_empty(), "read on the Mac");
    // Anything else an app might ask about isn't a message.
    assert!(bob.still_unread(&["call-1".into(), String::new()]).unwrap().is_empty());
}

#[test]
fn keywords_count_as_a_mention() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let mac = net.link(&bob, "bob-mac", true);
    let everyone = [&alice, &bob, &mac];
    settle(&everyone);
    bob.set_notification_level(&group, FOR_US).unwrap();
    bob.add_keyword("Design  Review").unwrap();
    mac.add_keyword("robert").unwrap();
    settle(&everyone);
    for client in [&bob, &mac] {
        assert_eq!(client.keywords().unwrap(), ["design review", "robert"]);
    }

    let id = alice.send_text(&group, "The DESIGN review is at 3, @bob or Robert", None).unwrap();
    alice.send_text(&group, "Redesign reviews are tomorrow", None).unwrap();
    settle(&everyone);
    for client in [&bob, &mac] {
        assert_eq!(marked(client, &group, &id), ["DESIGN review", "@bob", "Robert"]);
        assert_eq!(mentioned(client, &group, &id), ["bob"]);
        assert_eq!(notified(client), ["The DESIGN review is at 3, @bob or Robert"]);
    }
    // They're bob's alone, and not for his own messages.
    assert_eq!(marked(&alice, &group, &id), [""; 0]);
    let own = bob.send_text(&group, "design review it is", None).unwrap();
    settle(&everyone);
    for client in [&bob, &mac] {
        assert!(message(client, &group, &own).blocks.is_empty());
    }

    // Taken out, it's a word like any other from then on.
    mac.remove_keyword("DESIGN review").unwrap();
    settle(&everyone);
    let id = alice.send_text(&group, "Another design review", None).unwrap();
    settle(&everyone);
    assert_eq!(bob.keywords().unwrap(), ["robert"]);
    assert!(message(&bob, &group, &id).blocks.is_empty());
    assert!(notified(&bob).is_empty());

    for word in ["", "   ", "!?", &"long".repeat(20)] {
        assert!(matches!(bob.add_keyword(word), Err(Error::InvalidInput(_))), "{word:?}");
    }
    for n in 0..messenger_core::MAX_KEYWORDS - 1 {
        bob.add_keyword(&format!("word {n}")).unwrap();
    }
    assert!(matches!(bob.add_keyword("one more"), Err(Error::InvalidInput(_))));
    bob.add_keyword("Robert").unwrap();
}

#[test]
fn everyone_is_everyone() {
    let net = Net::new();
    let ([alice, bob, carol, dave, erin, frank], group) = net.group(["alice", "bob", "carol", "dave", "erin", "frank"]);
    let everyone = [&alice, &bob, &carol, &dave, &erin, &frank];
    for client in everyone {
        client.set_notification_level(&group, FOR_US).unwrap();
    }
    let id = alice.send_text(&group, "@Everyone: lunch", None).unwrap();
    settle(&everyone);
    for client in &everyone[1..] {
        assert_eq!(mentioned(client, &group, &id), ["everyone"]);
        assert_eq!(marked(client, &group, &id), ["@Everyone"]);
        assert_eq!(notified(client), ["@Everyone: lunch"]);
    }
    assert_eq!(marked(&alice, &group, &id), [""; 0]);

    // In a thread, it's everyone in the thread.
    let reply = bob.reply_in_thread(&group, &id, "Pizza, @everyone?").unwrap();
    settle(&everyone);
    assert_eq!(notified(&alice), ["Pizza, @everyone?"]);
    assert_eq!(mentioned(&carol, &group, &reply), ["everyone"]);
    for client in &everyone[2..] {
        assert!(notified(client).is_empty());
    }

    // Six people is few enough to just send it; with a seventh it asks.
    let text = "@everyone, look";
    assert_eq!(alice.everyone_to_ask_about(&group, text).unwrap(), None);
    net.register("grace");
    alice.add_members(&group, &["grace".into()]).unwrap();
    settle(&everyone);
    assert_eq!(alice.everyone_to_ask_about(&group, text).unwrap(), Some(6));
    assert_eq!(alice.everyone_to_ask_about(&group, "everyone, look").unwrap(), None);

    // So nobody can have the name.
    let taken = net.open("someone").register("Everyone");
    assert!(matches!(taken, Err(Error::UsernameTaken)), "{taken:?}");
}

#[test]
fn being_mentioned_in_a_thread_makes_you_follow_it() {
    let net = Net::new();
    let ([alice, bob, carol, dave], group) = net.group(["alice", "bob", "carol", "dave"]);
    let everyone = [&alice, &bob, &carol, &dave];
    let root = alice.send_text(&group, "Where shall we meet?", None).unwrap();
    settle(&everyone);
    read(&everyone, &group);
    net.woken();

    bob.reply_in_thread(&group, &root, "@carol knows a place").unwrap();
    assert_eq!(net.woken(), [["alice", "carol"]]);
    settle(&everyone);
    assert_eq!(notified(&carol), ["@carol knows a place"]);
    assert_eq!(counts(&carol, &group), (1, 1, 1));
    // From then on the thread is hers too, though she hasn't said a word.
    alice.reply_in_thread(&group, &root, "Does she?").unwrap();
    assert_eq!(net.woken(), [["bob", "carol"]]);
    settle(&everyone);
    assert_eq!(notified(&carol), ["Does she?"]);
    assert_eq!(counts(&carol, &group), (2, 2, 2));
    assert!(notified(&dave).is_empty());
    assert_eq!(counts(&dave, &group), (0, 0, 0));
    // Reading the thread is enough to have seen them.
    carol.mark_thread_read(&group, &root).unwrap();
    assert_eq!(carol.conversation(&group).unwrap().unread_for_us, 0);

    // Someone mentioned in the message a thread hangs off is in it too.
    let root = alice.send_text(&group, "@dave, the lights?", None).unwrap();
    settle(&everyone);
    read(&everyone, &group);
    net.woken();
    bob.reply_in_thread(&group, &root, "Flickering again").unwrap();
    assert_eq!(net.woken(), [["alice", "dave"]]);
    settle(&everyone);
    assert_eq!(notified(&dave), ["Flickering again"]);
}

#[test]
fn an_edit_changes_who_is_mentioned() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    for client in everyone {
        client.set_notification_level(&group, FOR_US).unwrap();
    }
    let id = alice.send_text(&group, "@bob, can you look?", None).unwrap();
    settle(&everyone);
    assert_eq!(counts(&bob, &group), (1, 1, 1));

    // It wasn't for bob after all. Carol's name is marked, but an edit
    // tells nobody.
    alice.edit_message(&group, &id, "@carol, can you look?").unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(mentioned(client, &group, &id), ["carol"]);
    }
    assert_eq!(marked(&carol, &group, &id), ["@carol"]);
    assert!(notified(&bob).is_empty() && notified(&carol).is_empty());
    assert_eq!((counts(&bob, &group).1, counts(&carol, &group).1), (0, 0));

    // A typo fixed leaves it for whom it was.
    let id = alice.send_text(&group, "@bob, adn this?", None).unwrap();
    settle(&everyone);
    alice.edit_message(&group, &id, "And this, @bob?").unwrap();
    settle(&everyone);
    assert_eq!(notified(&bob), ["And this, @bob?"]);
    assert_eq!(counts(&bob, &group).1, 1);

    // Deleted, it's for nobody.
    alice.delete_message(&group, &id).unwrap();
    settle(&everyone);
    assert!(message(&bob, &group, &id).blocks.is_empty());
    assert_eq!(counts(&bob, &group).1, 0);
}

#[test]
fn captions_mention_and_forwarded_copies_dont() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let everyone = [&alice, &bob];
    let path = net.dir.path().join("plan.pdf");
    std::fs::write(&path, vec![7; 5000]).unwrap();
    let file = NewAttachment {
        path: path.to_str().unwrap().into(),
        kind: AttachmentKind::File,
        content_type: "application/pdf".into(),
        file_name: "plan.pdf".into(),
        width: 0,
        height: 0,
        duration_ms: 0,
        thumbnail: None,
        waveform: Vec::new(),
    };
    let id = alice.send_media(&group, "@bob, the plan", vec![file], &SendOptions::default()).unwrap();
    alice.send_pending().unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(mentioned(client, &group, &id), ["bob"]);
    }
    assert_eq!(counts(&bob, &group), (1, 1, 1));
    read(&everyone, &group);

    // Passed on, text and files keep what they say, but it wasn't written
    // for the people there.
    let text = alice.send_text(&group, "@bob, and a word", None).unwrap();
    settle(&everyone);
    read(&everyone, &group);
    for original in [&id, &text] {
        let copy = alice.forward_message(&group, original, std::slice::from_ref(&group)).unwrap().remove(0);
        alice.send_pending().unwrap();
        settle(&everyone);
        for client in everyone {
            let copy = message(client, &group, &copy);
            assert!(copy.forwarded && copy.blocks.is_empty(), "{copy:?}");
        }
        assert_eq!(counts(&bob, &group).1, 0);
    }
}

#[test]
fn someone_blocked_cant_get_through_with_a_mention() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    bob.set_blocked("alice", true).unwrap();
    let id = alice.send_text(&group, "@bob @everyone", None).unwrap();
    settle(&everyone);
    assert_eq!(counts(&bob, &group), (0, 0, 0));
    assert!(notified(&bob).is_empty());
    assert_eq!(counts(&carol, &group), (1, 1, 1));
    // Unblocked, what she said meanwhile stays unsaid.
    bob.set_blocked("alice", false).unwrap();
    settle(&everyone);
    assert!(!bob.messages(&group, 100).unwrap().iter().any(|m| m.id == id));
}

#[test]
fn another_device_knows_what_was_for_us_and_our_settings() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    bob.add_keyword("launch").unwrap();
    bob.set_notification_level(&group, FOR_US).unwrap();
    let ours = bob.send_text(&group, "Friday?", None).unwrap();
    settle(&[&alice, &bob]);
    alice.send_text(&group, "@bob, this one's old", None).unwrap();
    settle(&[&alice, &bob]);
    read(&[&bob], &group);
    let launch = alice.send_text(&group, "It's the launch", None).unwrap();
    alice.send_text(&group, "Friday it is", Some(&ours)).unwrap();
    alice.send_text(&group, "Bye", None).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(counts(&bob, &group), (3, 2, 2));

    // With the history: the marks, and which of the unread are for us.
    let mac = net.link(&bob, "bob-mac", true);
    assert_eq!(marked(&mac, &group, &launch), ["launch"]);
    let chat = mac.conversation(&group).unwrap();
    assert_eq!((chat.unread, chat.unread_for_us, chat.level), (3, 2, FOR_US));

    // Started fresh: no messages, but the settings are ours all the same.
    let tablet = net.link(&bob, "bob-tablet", false);
    settle(&[&alice, &bob, &mac, &tablet]);
    assert_eq!(tablet.keywords().unwrap(), ["launch"]);
    assert_eq!(tablet.conversation(&group).unwrap().level, FOR_US);
}

#[test]
fn a_device_updated_later_catches_up_with_the_settings() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let mac = net.link(&bob, "bob-mac", true);
    settle(&[&alice, &bob, &mac]);
    bob.add_keyword("launch").unwrap();
    bob.add_keyword("party").unwrap();
    bob.set_notification_level(&group, FOR_US).unwrap();
    settle(&[&alice, &bob, &mac]);
    bob.remove_keyword("party").unwrap();
    settle(&[&alice, &bob, &mac]);
    // As if the Mac's app had been an older one so far: it kept none of it.
    let conn = net.db("bob-mac");
    conn.execute_batch("DELETE FROM settings; DELETE FROM meta WHERE key = 'settings_asked'").unwrap();
    assert!(mac.keywords().unwrap().is_empty());
    settle(&[&alice, &bob, &mac]);
    assert_eq!(mac.keywords().unwrap(), ["launch"]);
    assert_eq!(mac.conversation(&group).unwrap().level, FOR_US);

    // The Mac was off while the phone changed its mind. Whatever each says
    // when, the last change is what both end up with.
    bob.remove_keyword("launch").unwrap();
    bob.set_notification_level(&group, EVERYTHING).unwrap();
    bob.sync(0).unwrap();
    conn.execute("DELETE FROM meta WHERE key = 'settings_asked'", []).unwrap();
    net.db("bob").execute("DELETE FROM meta WHERE key = 'settings_asked'", []).unwrap();
    settle(&[&mac, &bob, &alice]);
    for client in [&bob, &mac] {
        assert!(client.keywords().unwrap().is_empty());
        assert_eq!(client.conversation(&group).unwrap().level, EVERYTHING);
    }
}

#[test]
fn a_message_wakes_each_person_once() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let mac = net.link(&alice, "alice-mac", true);
    let ipad = net.link(&bob, "bob-ipad", true);
    for device in [&mac, &ipad] {
        device.set_push_target(phone()).unwrap();
    }
    settle(&[&alice, &mac, &bob, &ipad, &carol]);
    net.woken();
    alice.send_text(&group, "@carol first, or so it seems", None).unwrap();
    // Alice's own Mac too, and bob once for his two devices.
    assert_eq!(net.woken(), [["alice", "bob", "carol"]]);
}

/// A group with more people than a post could wake so far.
#[test]
fn whom_a_message_is_for_is_woken_even_when_not_everyone_can_be() {
    let net = Net::new();
    let ([alice, bob, carol, dave], group) = net.group(["alice", "bob", "carol", "dave"]);
    let everyone = [&alice, &bob, &carol, &dave];
    let from_carol = carol.send_text(&group, "Who has the key?", None).unwrap();
    settle(&everyone);
    // 150 more whose devices alice could wake, all ahead of the real ones.
    let conn = net.db("alice");
    for n in 0..150u8 {
        let (account, token) = ([vec![0; 15], vec![n]].concat(), [[0, n]; 16].concat());
        conn.execute(
            "INSERT INTO wake_tokens (conversation_id, account_id, device_id, username, token, updated_at) \
             SELECT DISTINCT conversation_id, ?1, x'', 'extra', substr(?2, 1, length(token)), 0 FROM wake_tokens",
            params![account, token],
        )
        .unwrap();
    }
    let woken = |net: &Net| {
        let sent: Vec<usize> = net.relay.wakes.lock().unwrap().iter().map(Vec::len).collect();
        (sent, net.woken())
    };
    woken(&net);

    // A server from before: 100 at most, and those it's for are among them.
    net.relay.old.store(true, Ordering::Relaxed);
    alice.send_text(&group, "Ask @dave", Some(&from_carol)).unwrap();
    assert_eq!(woken(&net), (vec![100], vec![vec!["carol".into(), "dave".into()]]));
    // It's asked again only a day later, so it can be updated any time.
    net.relay.old.store(false, Ordering::Relaxed);
    alice.send_text(&group, "Or @bob", None).unwrap();
    assert_eq!(woken(&net), (vec![100], vec![vec!["bob".into()]]));
    alice.skip_time(25 * 3600 * 1000);
    alice.send_text(&group, "Anyone?", None).unwrap();
    assert_eq!(woken(&net), (vec![153], vec![vec!["bob".into(), "carol".into(), "dave".into()]]));

    // Back to the older version: the first try fails, the next one fits.
    net.relay.old.store(true, Ordering::Relaxed);
    alice.send_text(&group, "Still there, @dave?", None).unwrap();
    assert_eq!(woken(&net).0, [0; 0]);
    settle(&everyone);
    assert_eq!(woken(&net).1[0], ["dave"]);
    assert_eq!(dave.messages(&group, 1).unwrap()[0].text, "Still there, @dave?");
}

// ---- names, titles and statuses ----

/// How `username` appears on a device: what's shown for them, and the rest.
fn seen(client: &Client, username: &str) -> (String, Profile) {
    let found = client.profiles().unwrap().into_iter().find(|p| p.username == username);
    found.map_or_else(|| (username.to_string(), Profile::default()), |p| (p.shown, p.profile))
}

fn shown(client: &Client, username: &str) -> String {
    seen(client, username).0
}

fn status(emoji: &str, text: &str, until_ms: Option<i64>) -> Status {
    Status { emoji: emoji.into(), text: text.into(), until_ms }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

#[test]
fn what_people_say_about_themselves_reaches_everyone() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let carol = net.register("carol");
    alice.set_profile("fox", "teal").unwrap();
    alice.set_about("  Alice \n Rao ", "she/her", "Design lead").unwrap();
    alice.set_status(Some(&status("📅", "In a meeting", None))).unwrap();
    alice.share_time_zone(Some("Asia/Kolkata")).unwrap();
    assert!(bob.sync(0).unwrap().profiles_changed);
    let all = Profile {
        avatar: "fox".into(),
        ink: "teal".into(),
        name: "Alice Rao".into(),
        pronouns: "she/her".into(),
        title: "Design lead".into(),
        time_zone: "Asia/Kolkata".into(),
        status: Some(status("📅", "In a meeting", None)),
    };
    assert_eq!(seen(&bob, "alice"), ("Alice Rao".into(), all.clone()));
    assert_eq!(alice.profile().unwrap(), Some(all.clone()));

    // Someone who joins later can't read what came before.
    bob.add_members(&group, &["carol".into()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(seen(&carol, "alice"), ("Alice Rao".into(), all));

    // Taken back. Nothing's left of it anywhere.
    alice.set_about("", "", "").unwrap();
    alice.set_status(None).unwrap();
    alice.share_time_zone(None).unwrap();
    settle(&[&alice, &bob, &carol]);
    let look = Profile { avatar: "fox".into(), ink: "teal".into(), ..Default::default() };
    for client in [&alice, &bob, &carol] {
        assert_eq!(seen(client, "alice"), ("alice".into(), look.clone()));
    }

    // What wouldn't fit, or would mislead.
    let refused = |result: Result<(), Error>| assert!(matches!(result, Err(Error::InvalidInput(_))), "{result:?}");
    refused(alice.set_about(&"x".repeat(65), "", ""));
    refused(alice.set_about("@bob", "", ""));
    refused(alice.set_about("", &"x".repeat(33), ""));
    refused(alice.set_about("", "", &"x".repeat(65)));
    refused(alice.set_status(Some(&status("busy", "", None))));
    refused(alice.set_status(Some(&status("", &"x".repeat(101), None))));
    refused(alice.set_status(Some(&status("🌴", "", Some(now_ms() - 1)))));
    refused(alice.share_time_zone(Some("in the garden")));
    assert_eq!(seen(&alice, "alice"), ("alice".into(), look));
}

/// Each on its own: the phone, which hasn't heard of the Mac's change yet,
/// makes one too.
#[test]
fn our_devices_keep_one_profile_between_them() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    alice.set_about("Alice", "", "").unwrap();
    settle(&everyone);
    assert_eq!(mac.profile().unwrap().unwrap().name, "Alice");

    mac.set_status(Some(&status("🌴", "Away", None))).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    alice.set_about("Alice", "", "Design lead").unwrap();
    settle(&everyone);
    let all = Profile {
        name: "Alice".into(),
        title: "Design lead".into(),
        status: Some(status("🌴", "Away", None)),
        ..Default::default()
    };
    for client in everyone {
        assert_eq!(seen(client, "alice").1, all);
    }
    // And the same the other way round.
    alice.set_about("Alice", "", "Head of design").unwrap();
    std::thread::sleep(Duration::from_millis(5));
    mac.set_status(None).unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(seen(client, "alice").1, Profile { title: "Head of design".into(), status: None, ..all.clone() });
    }

    // A device linked later has it all, and shares all of it with newcomers.
    let ipad = net.link(&mac, "alice-ipad", false);
    settle(&[&alice, &mac, &ipad, &bob]);
    assert_eq!(ipad.profile().unwrap().unwrap().title, "Head of design");
    let carol = net.register("carol");
    ipad.add_members(&group, &["carol".into()]).unwrap();
    settle(&[&ipad, &carol]);
    assert_eq!(seen(&carol, "alice").1.title, "Head of design");
}

#[test]
fn a_shared_time_zone_follows_whoever_travels() {
    let net = Net::new();
    let ([alice, bob], _) = net.group(["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    let zone = || {
        settle(&[&alice, &mac, &bob]);
        let zones = [&alice, &mac, &bob].map(|c| seen(c, "alice").1.time_zone);
        assert!(zones.iter().all(|z| *z == zones[0]), "{zones:?}");
        zones[0].clone()
    };
    alice.note_time_zone("Asia/Kolkata").unwrap();
    mac.note_time_zone("Asia/Kolkata").unwrap();
    alice.note_time_zone("Asia/Dubai").unwrap();
    assert_eq!(zone(), "", "nobody asked for it to be shown");
    alice.share_time_zone(Some("Asia/Kolkata")).unwrap();
    assert_eq!(zone(), "Asia/Kolkata");
    alice.note_time_zone("Asia/Tokyo").unwrap();
    assert_eq!(zone(), "Asia/Tokyo");
    // The Mac stayed at home.
    mac.note_time_zone("Asia/Kolkata").unwrap();
    assert_eq!(zone(), "Asia/Tokyo");
    alice.note_time_zone("Asia/Kolkata").unwrap();
    assert_eq!(zone(), "Asia/Kolkata");
    mac.share_time_zone(None).unwrap();
    assert_eq!(zone(), "");
    alice.note_time_zone("Asia/Tokyo").unwrap();
    assert_eq!(zone(), "");
}

#[test]
fn people_with_one_name_are_told_apart() {
    let net = Net::new();
    let ([alice, maya, mallory, dave], group) = net.group(["alice", "maya", "mallory", "dave"]);
    let everyone = [&alice, &maya, &mallory, &dave];
    maya.set_about("Maya Rao", "", "").unwrap();
    settle(&everyone);
    assert_eq!(shown(&alice, "maya"), "Maya Rao");
    mallory.set_about("maya rao", "", "").unwrap();
    settle(&everyone);
    assert_eq!(
        (shown(&alice, "maya"), shown(&alice, "mallory")),
        ("Maya Rao (@maya)".into(), "maya rao (@mallory)".into())
    );
    // Someone's username, whether or not they have a name or a phone here;
    // the reader's own too.
    for taken in ["Dave", "alice", "Everyone"] {
        mallory.set_about(taken, "", "").unwrap();
        settle(&everyone);
        assert_eq!(shown(&alice, "mallory"), format!("{taken} (@mallory)"));
    }
    mallory.set_about("Mallory", "", "").unwrap();
    settle(&everyone);
    assert_eq!((shown(&alice, "maya"), shown(&alice, "mallory")), ("Maya Rao".into(), "Mallory".into()));
    // What's typed and kept is still the username.
    let id = mallory.send_text(&group, "@maya hello", None).unwrap();
    settle(&everyone);
    assert_eq!(mentioned(&alice, &group, &id), ["maya"]);
    assert_eq!(message(&alice, &group, &id).sender, "mallory");
}

#[test]
fn notices_and_notifications_say_names() {
    let net = Net::new();
    let ([alice, bob, carol], group) = net.group(["alice", "bob", "carol"]);
    let everyone = [&alice, &bob, &carol];
    let notices = |client: &Client| -> Vec<String> {
        client.messages(&group, 100).unwrap().into_iter().filter(|m| m.system).map(|m| m.text).collect()
    };
    assert_eq!(notices(&bob), ["alice added you"]);
    alice.set_about("Alice Rao", "", "").unwrap();
    carol.set_about("Carol", "", "").unwrap();
    settle(&everyone);
    bob.take_notifications(100).unwrap();
    alice.rename_group(&group, "alice's design").unwrap();
    settle(&everyone);
    carol.send_text(&group, "Nice", None).unwrap();
    settle(&everyone);
    let news = bob.take_notifications(100).unwrap().pop().unwrap();
    assert_eq!(
        (news.title.as_str(), news.sender.as_str(), news.sender_name.as_str()),
        ("alice's design", "carol", "Carol")
    );
    alice.remove_member(&group, "carol").unwrap();
    settle(&[&alice, &bob]);
    let said = ["Alice Rao added you", "Alice Rao renamed the group “alice's design”", "Alice Rao removed Carol"];
    assert_eq!(notices(&bob), said);
    assert_eq!(notices(&alice)[1..], ["You renamed the group “alice's design”", "You removed Carol"]);
    let last = bob.conversation(&group).unwrap();
    assert_eq!(last.last_message.as_deref(), Some("Alice Rao removed Carol"));

    let chat = alice.start_direct_chat("bob").unwrap();
    alice.send_text(&chat, "Hi", None).unwrap();
    settle(&[&alice, &bob]);
    let news = bob.take_notifications(100).unwrap().pop().unwrap();
    assert_eq!((news.title.as_str(), news.sender.as_str(), news.is_group), ("Alice Rao", "alice", false));
    // The chat itself is still found by the username.
    assert_eq!(bob.conversation(&chat).unwrap().title, "alice");
}

#[test]
fn a_status_goes_by_itself() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let until = now_ms() + 1500;
    alice.set_status(Some(&status("☕", "Back soon", Some(until)))).unwrap();
    bob.sync(0).unwrap();
    assert_eq!(seen(&bob, "alice").1.status, Some(status("☕", "Back soon", Some(until))));
    std::thread::sleep(Duration::from_millis((until - now_ms()).max(0) as u64 + 5));
    for client in [&alice, &bob] {
        assert_eq!(seen(client, "alice").1.status, None);
    }
    // Nor does it reach anyone after that.
    let carol = net.register("carol");
    alice.add_members(&group, &["carol".into()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    let kept: Vec<u8> =
        net.db("carol").query_row("SELECT profile FROM people WHERE username = 'alice'", [], |r| r.get(0)).unwrap();
    assert_eq!(ProfileMessage::decode(kept.as_slice()).unwrap().status, None);
}

fn a_photo(net: &Net, name: &str, seed: u8) -> (String, Vec<u8>) {
    let bytes: Vec<u8> = (0..5000u32).map(|i| (i as u8).wrapping_mul(seed)).collect();
    let path = net.dir.path().join(name);
    std::fs::write(&path, &bytes).unwrap();
    (path.to_string_lossy().into_owned(), bytes)
}

/// The profile photos in a device's folder.
fn kept_photos(net: &Net, name: &str) -> Vec<String> {
    files(net, name, "profile-")
}

/// The files in a device's folder whose names begin with `start`.
fn files(net: &Net, name: &str, start: &str) -> Vec<String> {
    let dir = std::fs::read_dir(net.dir.path().join(name).join("media"));
    let files = dir.into_iter().flatten().map(|f| f.unwrap().file_name().to_string_lossy().into_owned());
    files.filter(|f| f.starts_with(start)).collect()
}

#[test]
fn a_photo_goes_up_again_before_the_server_lets_go_of_it() {
    let net = Net::new();
    let ([alice, bob], _) = net.group(["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    let (path, bytes) = a_photo(&net, "me.jpg", 3);
    alice.set_profile_photo(Some(&path)).unwrap();
    settle(&everyone);
    let photo = |client: &Client| client.profile_photo("alice").unwrap().unwrap();
    // What's said of it with everyone's profile fetches nothing.
    let known = |client: &Client| {
        let alice = client.profiles().unwrap().into_iter().find(|p| p.username == "alice").unwrap();
        (alice.has_photo, alice.photo_path)
    };
    assert_eq!(known(&bob), (true, None));
    for client in everyone {
        assert_eq!(std::fs::read(photo(client)).unwrap(), bytes);
        assert_eq!(known(client), (true, Some(photo(client))));
    }
    let first = photo(&bob);
    // Not yet.
    mac.refresh_profile_photo().unwrap();
    settle(&everyone);
    assert_eq!(photo(&bob), first);

    // Two weeks later the Mac is the one that's open. It didn't set the
    // photo, and never looked at it.
    for name in ["alice", "alice-mac"] {
        let old = 15 * 24 * 3_600_000i64;
        net.db(name).execute("UPDATE settings SET changed_at = changed_at - ?1 WHERE kind = 5", [old]).unwrap();
        net.db("bob").execute("UPDATE people SET sent_at = sent_at - ?1", [old]).unwrap();
    }
    for file in kept_photos(&net, "alice-mac") {
        std::fs::remove_file(net.dir.path().join("alice-mac/media").join(file)).unwrap();
    }
    mac.refresh_profile_photo().unwrap();
    settle(&everyone);
    assert_eq!(known(&bob), (true, None));
    let second = photo(&bob);
    assert_ne!(second, first);
    for client in everyone {
        assert_eq!(std::fs::read(photo(client)).unwrap(), bytes);
        // The phone hears it went up, and leaves it.
        client.refresh_profile_photo().unwrap();
    }
    settle(&everyone);
    assert_eq!(photo(&bob), second);
    for name in ["alice", "alice-mac", "bob"] {
        assert_eq!(kept_photos(&net, name).len(), 1, "{name}");
    }

    alice.set_profile_photo(None).unwrap();
    settle(&everyone);
    for (client, name) in [(&alice, "alice"), (&mac, "alice-mac"), (&bob, "bob")] {
        assert_eq!(client.profile_photo("alice").unwrap(), None);
        assert_eq!(known(client), (false, None));
        client.refresh_profile_photo().unwrap();
        assert!(kept_photos(&net, name).is_empty(), "{name}");
    }
}

fn system_lines(client: &Client, group: &str) -> Vec<String> {
    client.messages(group, 100).unwrap().into_iter().filter(|m| m.system).map(|m| m.text).collect()
}

#[test]
fn everyone_sees_a_groups_picture() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let look = |client: &Client| {
        let chat = client.conversation(&group).unwrap();
        (chat.colour, chat.picture)
    };
    assert_eq!(look(&bob), (String::new(), None));

    alice.set_group_look(&group, "blue", NewGroupPicture::Avatar("fox".into())).unwrap();
    settle(&[&alice, &bob]);
    for client in [&alice, &bob] {
        assert_eq!(look(client), ("blue".into(), Some(GroupPicture::Avatar("fox".into()))));
        assert_eq!(client.group_photo(&group).unwrap(), None);
    }
    assert_eq!(system_lines(&alice, &group).last().unwrap(), "You changed the group’s picture");
    assert_eq!(system_lines(&bob, &group).last().unwrap(), "alice changed the group’s picture");

    // Anyone in it can, and a new name leaves it.
    bob.set_group_look(&group, "blue", NewGroupPicture::Icon("🏖️".into())).unwrap();
    bob.rename_group(&group, "Goa").unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(look(&alice), ("blue".into(), Some(GroupPicture::Icon("🏖️".into()))));
    assert_eq!(alice.conversation(&group).unwrap().title, "Goa");

    let (path, bytes) = a_photo(&net, "beach.jpg", 7);
    bob.set_group_look(&group, "blue", NewGroupPicture::Photo(path)).unwrap();
    settle(&[&alice, &bob]);
    // Only the colour: the photo stays.
    alice.set_group_look(&group, "rose", NewGroupPicture::Same).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(system_lines(&bob, &group).last().unwrap(), "alice changed the group’s colour");
    // Whoever comes later has all of it.
    let carol = net.register("carol");
    alice.add_members(&group, &["carol".into()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    for client in [&alice, &bob, &carol] {
        let (colour, picture) = look(client);
        assert_eq!(colour, "rose");
        assert!(matches!(picture, Some(GroupPicture::Photo(_))), "{picture:?}");
        assert_eq!(std::fs::read(client.group_photo(&group).unwrap().unwrap()).unwrap(), bytes);
    }

    carol.set_group_look(&group, "rose", NewGroupPicture::Initials).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(look(&alice), ("rose".into(), None));
    assert_eq!(system_lines(&alice, &group).last().unwrap(), "carol removed the group’s picture");
    alice.refresh_profile_photo().unwrap();
    assert_eq!(files(&net, "alice", "group-"), Vec::<String>::new());

    // A group can have one from the start.
    let (path, bytes) = a_photo(&net, "crew.jpg", 5);
    let crew = alice.create_group_with("Crew", &["bob".into()], "green", NewGroupPicture::Photo(path)).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(std::fs::read(bob.group_photo(&crew).unwrap().unwrap()).unwrap(), bytes);
    assert!(!system_lines(&bob, &crew).iter().any(|line| line.contains("picture")), "{:?}", system_lines(&bob, &crew));
}

#[test]
fn a_groups_picture_is_one_of_ours_and_only_groups_have_one() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let (big, _) = a_photo(&net, "big.jpg", 1);
    std::fs::write(&big, vec![0; 1024 * 1024 + 1]).unwrap();
    for picture in [
        NewGroupPicture::Avatar(String::new()),
        NewGroupPicture::Avatar("a fox".into()),
        NewGroupPicture::Icon("two 🏖️🏖️".into()),
        NewGroupPicture::Icon("x".repeat(65)),
        NewGroupPicture::Photo(big),
        NewGroupPicture::Photo("/nowhere.jpg".into()),
    ] {
        assert!(alice.set_group_look(&group, "", picture.clone()).is_err(), "{picture:?}");
    }
    assert!(alice.set_group_look(&group, "teal", NewGroupPicture::Same).is_err());
    let with_bob = alice.start_direct_chat("bob").unwrap();
    assert!(alice.set_group_look(&with_bob, "", NewGroupPicture::Avatar("fox".into())).is_err());

    alice.remove_member(&group, "bob").unwrap();
    settle(&[&alice, &bob]);
    assert!(bob.set_group_look(&group, "", NewGroupPicture::Avatar("fox".into())).is_err());
}

#[test]
fn a_groups_photo_goes_up_again_by_turns() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let (path, bytes) = a_photo(&net, "beach.jpg", 7);
    bob.set_group_look(&group, "", NewGroupPicture::Photo(path)).unwrap();
    settle(&[&alice, &bob]);
    let shown = alice.conversation(&group).unwrap().picture;
    let kept = |name: &str| -> Vec<u8> {
        net.db(name).query_row("SELECT picture FROM group_pictures", [], |r| r.get(0)).unwrap()
    };
    let hours_later = |hours: i64| {
        for name in ["alice", "bob"] {
            net.db(name).execute("UPDATE group_pictures SET since = since - ?1", [hours * 3_600_000]).unwrap();
        }
    };
    let first = kept("alice");
    alice.refresh_profile_photo().unwrap();
    assert_eq!(kept("alice"), first, "it's new");

    // After two weeks it's the first one's turn, not yet the second's.
    hours_later(14 * 24 + 1);
    bob.refresh_profile_photo().unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(kept("bob"), first);
    alice.refresh_profile_photo().unwrap();
    settle(&[&alice, &bob]);
    let second = kept("bob");
    assert_ne!(second, first);
    assert_eq!(kept("alice"), second);
    // Done, for both.
    for client in [&alice, &bob] {
        client.refresh_profile_photo().unwrap();
    }
    settle(&[&alice, &bob]);
    assert_eq!(kept("alice"), second);

    // The first one isn't around this time.
    hours_later(14 * 24 + 13);
    bob.refresh_profile_photo().unwrap();
    settle(&[&alice, &bob]);
    assert_ne!(kept("alice"), second);

    // It's the same photo all along, and nobody is told anything.
    for (client, name) in [(&alice, "alice"), (&bob, "bob")] {
        assert_eq!(client.conversation(&group).unwrap().picture, shown);
        assert_eq!(files(&net, name, "group-").len(), 1);
        assert_eq!(system_lines(client, &group).iter().filter(|line| line.contains("picture")).count(), 1);
    }
    let carol = net.register("carol");
    alice.add_members(&group, &["carol".into()]).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(std::fs::read(carol.group_photo(&group).unwrap().unwrap()).unwrap(), bytes);
}

/// A device's database, as the version before names left it.
fn as_before_names(net: &Net, name: &str, photo_set_here: bool) {
    let conn = net.db(name);
    let part = |item: u8| -> ProfileMessage {
        let sql = "SELECT value FROM settings WHERE kind = 5 AND item = ?1";
        let value = conn.query_row(sql, [[item]], |r| r.get::<_, Vec<u8>>(0)).unwrap_or_default();
        ProfileMessage::decode(value.as_slice()).unwrap()
    };
    let put =
        "INSERT INTO profiles (account_id, username, avatar, ink, photo, sent_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
    let (look, photo) = (part(1), part(2).photo.map(|p| p.encode_to_vec()));
    let me: Vec<u8> = conn.query_row("SELECT value FROM meta WHERE key = 'account_id'", [], |r| r.get(0)).unwrap();
    if !look.avatar.is_empty() {
        conn.execute(put, params![me, "alice", look.avatar, look.ink, photo, now_ms() - 1000]).unwrap();
    }
    let mut stmt = conn.prepare("SELECT account_id, username, profile, sent_at FROM people").unwrap();
    let others = stmt
        .query_map([], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?, r.get::<_, Vec<u8>>(2)?, r.get::<_, i64>(3)?))
        })
        .unwrap();
    for (id, username, profile, sent_at) in others.map(Result::unwrap) {
        let p = ProfileMessage::decode(profile.as_slice()).unwrap();
        conn.execute(put, params![id, username, p.avatar, p.ink, p.photo.map(|p| p.encode_to_vec()), sent_at]).unwrap();
    }
    conn.execute_batch("DELETE FROM people; DELETE FROM settings WHERE kind = 5").unwrap();
    if let (Some(photo), true) = (photo, photo_set_here) {
        let media = net.dir.path().join(name).join("media");
        let at = (now_ms() - 60_000).to_string();
        for file in kept_photos(net, name) {
            std::fs::rename(media.join(file), media.join("profile-me.jpg")).unwrap();
        }
        let path = media.join("profile-me.jpg").to_string_lossy().into_owned();
        for (key, value) in [
            ("profile", b"fox\nteal".to_vec()),
            ("profile_photo", photo),
            ("profile_photo_path", path.into_bytes()),
            ("profile_photo_at", at.into_bytes()),
        ] {
            conn.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", params![key, value]).unwrap();
        }
    }
}

#[test]
fn profiles_from_before_names_move_over() {
    let net = Net::new();
    let ([alice, bob], group) = net.group(["alice", "bob"]);
    let mac = net.link(&alice, "alice-mac", true);
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    let (path, bytes) = a_photo(&net, "me.jpg", 7);
    alice.set_profile("fox", "teal").unwrap();
    alice.set_profile_photo(Some(&path)).unwrap();
    bob.set_profile("owl", "rust").unwrap();
    settle(&everyone);
    // Only the phone had it: the Mac's app didn't know its own profile.
    drop((alice, mac, bob));
    as_before_names(&net, "alice", true);
    as_before_names(&net, "alice-mac", false);
    net.db("alice-mac").execute("DELETE FROM profiles WHERE username = 'alice'", []).unwrap();
    as_before_names(&net, "bob", false);

    // Neither the look nor the photo needs the server.
    let (alice, mac, bob) = (net.open("alice"), net.open("alice-mac"), net.open("bob"));
    let look = |avatar: &str, ink: &str| Profile { avatar: avatar.into(), ink: ink.into(), ..Default::default() };
    assert_eq!(alice.profile().unwrap(), Some(look("fox", "teal")));
    assert_eq!(std::fs::read(alice.profile_photo("alice").unwrap().unwrap()).unwrap(), bytes);
    assert_eq!(kept_photos(&net, "alice").len(), 1);
    for client in [&alice, &mac, &bob] {
        assert_eq!(seen(client, "bob").1, look("owl", "rust"));
    }
    assert_eq!(seen(&bob, "alice").1, look("fox", "teal"));
    assert_eq!(mac.profile().unwrap(), None);
    let left = |name: &str| -> i64 {
        let sql = "SELECT (SELECT count(*) FROM profiles) + (SELECT count(*) FROM meta WHERE key LIKE 'profile%' \
                   AND key != 'profile_untold')";
        net.db(name).query_row(sql, [], |r| r.get(0)).unwrap()
    };
    assert_eq!((left("alice"), left("alice-mac"), left("bob")), (0, 0, 0));

    // The Mac hears of it, and both can change it from here on.
    let everyone = [&alice, &mac, &bob];
    settle(&everyone);
    assert_eq!(mac.profile().unwrap(), Some(look("fox", "teal")));
    mac.set_about("Alice", "", "").unwrap();
    settle(&everyone);
    for client in everyone {
        assert_eq!(seen(client, "alice"), ("Alice".into(), Profile { name: "Alice".into(), ..look("fox", "teal") }));
        assert_eq!(std::fs::read(client.profile_photo("alice").unwrap().unwrap()).unwrap(), bytes);
    }
    assert!(bob.conversation(&group).unwrap().active);
}
