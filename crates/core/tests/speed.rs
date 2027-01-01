//! How quick the core is for someone who uses it a lot, and how often it has
//! to go to the server. Not a test that passes or fails: it prints.
//!
//!     cargo test --release -p messenger-core --test speed -- --ignored --nocapture
//!
//! `SPEED_CHATS` and `SPEED_MESSAGES` say how much there is (150 chats, and
//! 20,000 messages in the busiest). A phone takes some five times as long as
//! a Mac for the same.

use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{extract::State, routing::post, Json, Router};
use messenger_core::{CallState, Client, MessageStatus, NotificationLevel, SendOptions};
use messenger_server::calls::CallsConfig;
use rusqlite::{params, Connection};
use tempfile::TempDir;

mod line;
use line::Line;

const KEY: [u8; 32] = [7; 32];
const FRIENDS: [&str; 5] = ["bob", "carol", "dave", "erin", "frank"];

type Body = Json<serde_json::Value>;
type Rooms = Arc<Mutex<HashSet<String>>>;

async fn create_room(State(rooms): State<Rooms>, Json(body): Body) -> Body {
    rooms.lock().unwrap().insert(body["name"].as_str().unwrap().into());
    Json(serde_json::json!({}))
}

async fn list_rooms(State(rooms): State<Rooms>, Json(body): Body) -> Body {
    let open = rooms.lock().unwrap().contains(body["names"][0].as_str().unwrap());
    Json(if open { serde_json::json!({"rooms": [{}]}) } else { serde_json::json!({}) })
}

struct Net {
    url: String,
    dir: TempDir,
    _runtime: tokio::runtime::Runtime,
}

impl Net {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listen = || runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let (media, listener) = (listen(), listen());
        let media_url = format!("ws://{}", media.local_addr().unwrap());
        let app = Router::new()
            .route("/twirp/livekit.RoomService/CreateRoom", post(create_room))
            .route("/twirp/livekit.RoomService/ListRooms", post(list_rooms))
            .with_state(Rooms::default());
        runtime.spawn(async move { axum::serve(media, app).await });
        let config = messenger_server::Config {
            db_path: dir.path().join("server.db"),
            retention: Duration::from_secs(3600),
            push: Default::default(),
            blobs: Default::default(),
            rate_limits: false,
            invite_only: false,
            calls: Some(CallsConfig { url: media_url, api_key: "key".into(), api_secret: "secret".into() }),
            operator: None,
            reports_to: None,
            apps: Default::default(),
        };
        let url = format!("http://{}", listener.local_addr().unwrap());
        runtime.spawn(messenger_server::serve(listener, config, std::future::pending()));
        Self { url, dir, _runtime: runtime }
    }

    fn open(&self, name: &str, url: &str) -> Client {
        Client::open_with_key(self.dir.path().join(name), url, Some(&KEY)).unwrap()
    }

    /// Signs up, with an app that takes calls and sends what's done later,
    /// as ours do.
    fn register(&self, name: &str, url: &str) -> Client {
        let client = self.open(name, url);
        client.register(name).unwrap();
        client.confirm_recovery_key_saved().unwrap();
        client.set_calls_enabled(true).unwrap();
        client
    }
}

fn settle(clients: &[&Client]) {
    for _ in 0..4 {
        for client in clients {
            client.sync(0).unwrap();
        }
    }
}

fn setting(name: &str, otherwise: usize) -> usize {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(otherwise)
}

/// Numbers that look random and are the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }

    fn id(&mut self) -> Vec<u8> {
        (0..2).flat_map(|_| self.roll(u64::MAX).to_be_bytes()).collect()
    }

    fn text(&mut self) -> String {
        const WORDS: [&str; 24] = [
            "the", "train", "is", "late", "again", "so", "we", "could", "meet", "at", "seven", "instead", "what", "do",
            "you", "think", "about", "dinner", "tomorrow", "maybe", "near", "station", "ok", "haha",
        ];
        let words = 2 + self.roll(14) * (1 + self.roll(3));
        let mut text = (0..words).map(|_| WORDS[self.roll(24) as usize]).collect::<Vec<_>>().join(" ");
        match self.roll(40) {
            0 => text += " https://example.com/a/page?of=something",
            1 => text = format!("*{text}* and _more_ of it"),
            2 => text += "\n- one\n- two\n- three",
            _ => {}
        }
        text
    }
}

fn id_of(conversation: &str) -> Vec<u8> {
    hex::decode(conversation).unwrap()
}

/// Puts `count` messages from before in a chat, with all that comes with them.
fn fill(
    db: &Connection,
    dice: &mut Dice,
    chat: &[u8],
    others: &[(Vec<u8>, String)],
    me: &(Vec<u8>, String),
    count: usize,
) {
    let db = db.unchecked_transaction().unwrap();
    let began = now_ms() - count as i64 * 60_000;
    let mut latest: Vec<Vec<u8>> = Vec::new();
    for n in 0..count {
        let id = dice.id();
        let mine = dice.roll(3) == 0;
        let (account, name) = if mine { me } else { &others[dice.roll(others.len() as u64) as usize] };
        let at = began + n as i64 * 60_000;
        let pick = |dice: &mut Dice, latest: &[Vec<u8>]| {
            latest[latest.len() - 1 - dice.roll(latest.len().min(60) as u64) as usize].clone()
        };
        let answers = (dice.roll(10) == 0 && !latest.is_empty()).then(|| pick(dice, &latest));
        let thread = if answers.is_none() && dice.roll(25) == 0 && !latest.is_empty() {
            Some(pick(dice, &latest))
        } else {
            None
        };
        let is_photo = dice.roll(30) == 0;
        let text = if is_photo { String::new() } else { dice.text() };
        db.prepare_cached(
            "INSERT INTO messages (conversation_id, content_id, sender_account, sender_username, outgoing, sent_at, \
             received_at, text, reply_to, status, epoch, seq, recipients, receipt_sent, notified, thread_root) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8, ?9, 0, ?10, ?11, 1, 1, ?12)",
        )
        .unwrap()
        .execute(params![
            chat,
            id,
            account,
            name,
            mine,
            at,
            text,
            thread.as_ref().or(answers.as_ref()),
            if mine { 1 } else { 3 },
            n as i64 + 1,
            others.len() as i64,
            thread
        ])
        .unwrap();
        if mine {
            for (account, name) in others {
                for sql in [
                    "INSERT INTO read_receipts (conversation_id, target, reader_account, reader_username, read_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    "INSERT INTO went_to (conversation_id, content_id, account_id, username, delivered_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                ] {
                    db.prepare_cached(sql).unwrap().execute(params![chat, id, account, name, at]).unwrap();
                }
            }
        }
        if dice.roll(6) == 0 {
            for (account, name) in others.iter().take(1 + dice.roll(3) as usize) {
                db.prepare_cached("INSERT INTO reactions (conversation_id, target, sender_account, sender_username, emoji, updated_at) VALUES (?1, ?2, ?3, ?4, '👍', ?5)")
                    .unwrap()
                    .execute(params![chat, id, account, name, at])
                    .unwrap();
            }
        }
        if is_photo {
            let thumbnail: Vec<u8> = (0..700).flat_map(|_| dice.roll(u64::MAX).to_be_bytes()).collect();
            db.prepare_cached(
                "INSERT INTO attachments (conversation_id, content_id, position, kind, blob_id, key, digest, size, content_type, \
                 file_name, width, height, thumbnail, state, path) VALUES (?1, ?2, 0, 1, ?3, ?3, ?3, 90000, 'image/jpeg', 'photo.jpg', 1200, 900, ?4, 3, '/nowhere')",
            )
            .unwrap()
            .execute(params![chat, id, dice.id(), thumbnail])
            .unwrap();
        }
        if dice.roll(40) == 0 {
            db.prepare_cached("INSERT INTO for_us (conversation_id, content_id, why) VALUES (?1, ?2, 1)")
                .unwrap()
                .execute(params![chat, id])
                .unwrap();
            db.prepare_cached("INSERT INTO mentions (conversation_id, content_id, start, length, kind, account_id, username) VALUES (?1, ?2, 0, 2, 1, ?3, ?4)")
                .unwrap()
                .execute(params![chat, id, me.0, me.1])
                .unwrap();
        }
        if thread.is_none() {
            latest.push(id);
        }
    }
    db.commit().unwrap();
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

fn ms(time: Duration) -> String {
    format!("{:8.2} ms", time.as_secs_f64() * 1000.0)
}

/// How long something takes: the middle one of a few times.
fn time(what: &str, times: usize, mut work: impl FnMut()) {
    let mut took: Vec<_> = (0..times)
        .map(|_| {
            let began = Instant::now();
            work();
            began.elapsed()
        })
        .collect();
    took.sort();
    println!("{}  {what}", ms(took[took.len() / 2]));
}

/// How long something takes once, and how often it goes to the server.
fn trips<T>(line: &Line, what: &str, work: impl FnOnce() -> T) -> T {
    let (before, began) = (line.asked(), Instant::now());
    let out = work();
    println!("{}  {:2} requests  {what}", ms(began.elapsed()), line.asked() - before);
    out
}

fn database(dir: &Path) -> Connection {
    let db = Connection::open(dir.join("messenger.db")).unwrap();
    db.execute_batch(&format!("PRAGMA key = \"x'{}'\";", hex::encode(KEY))).unwrap();
    db
}

#[test]
#[ignore = "prints how quick it is"]
fn how_quick_it_is() {
    let (chats, busiest) = (setting("SPEED_CHATS", 150), setting("SPEED_MESSAGES", 20_000));
    let net = Net::new();
    let line = Line::to(&net.url);
    let alice = net.register("alice", &line.url);
    let friends: Vec<Client> = FRIENDS.iter().map(|name| net.register(name, &net.url)).collect();
    let bob = &friends[0];
    let names: Vec<String> = FRIENDS.iter().map(|name| name.to_string()).collect();
    let group = alice.create_group("Friends", &names, "").unwrap();
    let direct = alice.start_direct_chat("bob").unwrap();
    let everyone: Vec<&Client> = std::iter::once(&alice).chain(&friends).collect();
    settle(&everyone);
    let began = Instant::now();
    let mut ids = vec![direct.clone()];
    for n in 2..chats {
        ids.push(alice.create_group(&format!("Group {n}"), &names[n % 4..n % 4 + 2], "").unwrap());
        if n % 40 == 0 {
            settle(&everyone);
        }
    }
    settle(&everyone);
    let everyone: Vec<&Client> = friends.iter().collect();
    let account = |client: &Client| {
        let me = client.account().unwrap().unwrap();
        (hex::decode(me.account_id).unwrap(), me.username)
    };
    let (me, others) = (account(&alice), friends.iter().map(account).collect::<Vec<_>>());
    drop(alice);

    {
        let db = database(&net.dir.path().join("alice"));
        let mut dice = Dice(88172645463325252);
        fill(&db, &mut dice, &id_of(&group), &others, &me, busiest);
        fill(&db, &mut dice, &id_of(&direct), &others[..1], &me, busiest / 4);
        for (n, id) in ids.iter().enumerate().skip(1) {
            let n = n + 1;
            fill(&db, &mut dice, &id_of(id), &others[n % 4..n % 4 + 2], &me, 300);
        }
    }
    let size = std::fs::metadata(net.dir.path().join("alice/messenger.db")).unwrap().len();
    println!(
        "\n{chats} chats, {busiest} messages in the busiest, {} MB ({:?} to make)\n",
        size / 1_000_000,
        began.elapsed()
    );

    // ---- on this device ----

    let alice = net.open("alice", &line.url);
    alice.leave_sending(true);
    time("the search index, for everything that's new", 1, || drop(alice.search("station", None, None, 20).unwrap()));
    settle(&[&alice]);
    drop(alice);

    let began = Instant::now();
    let alice = net.open("alice", &line.url);
    println!("{}  opening the database", ms(began.elapsed()));
    alice.leave_sending(true);
    time("the chat list, the first time", 1, || drop(alice.conversations().unwrap()));
    time("the busiest chat, the first time (500)", 1, || drop(alice.messages(&group, 500).unwrap()));
    time("the chat list", 15, || drop(alice.conversations().unwrap()));
    time("the busiest chat (500)", 15, || drop(alice.messages(&group, 500).unwrap()));
    time("the busiest chat (60)", 15, || drop(alice.messages(&group, 60).unwrap()));
    time("the 1:1 chat (500)", 15, || drop(alice.messages(&direct, 500).unwrap()));
    time("a small chat (500)", 15, || drop(alice.messages(&ids[20], 500).unwrap()));
    let middle = alice.messages(&group, 10_000).unwrap()[0].id.clone();
    time("around a message far up (40 + 40)", 15, || drop(alice.messages_around(&group, &middle, 40, 40).unwrap()));
    time("who's typing", 15, || drop(alice.typing_users(&group).unwrap()));
    time("everyone's locations", 15, || drop((alice.shared_locations().unwrap(), alice.location_shares().unwrap())));
    time("notifications to show", 15, || drop(alice.take_notifications(50).unwrap()));
    time("everyone's profiles", 15, || drop(alice.profiles().unwrap()));
    time("marking a chat read, with nothing new", 15, || alice.mark_read(&group).unwrap());
    time("looking for a word", 15, || drop(alice.search("station", None, None, 20).unwrap()));
    time("sending, until it shows", 15, || drop(alice.send_text(&group, "hello there", None).unwrap()));
    time("sending those on, 15 at once", 1, || drop(alice.send_queued().unwrap()));
    let message = alice.messages(&group, 5).unwrap().pop().unwrap().id;
    time("a reaction, until it shows", 15, || alice.react(&group, &message, Some("👍")).unwrap());
    time("an edit, until it shows", 15, || alice.edit_message(&group, &message, "hello again").unwrap());
    alice.send_queued().unwrap();
    settle(&[&alice]);
    time("a sync with nothing new", 15, || drop(alice.sync(0).unwrap()));
    for friend in &friends {
        friend.sync(0).unwrap();
    }
    settle(&[&alice]);

    for count in [1, 200] {
        for n in 0..count {
            bob.send_text(&group, &format!("number {n}"), None).unwrap();
        }
        time(&format!("a sync with {count} new"), 1, || assert_eq!(alice.sync(0).unwrap().new_messages, count));
        time("marking them read", 1, || alice.mark_read(&group).unwrap());
        alice.send_queued().unwrap();
        settle(&[&alice, bob]);
    }

    // ---- far from the server ----

    let far = Duration::from_millis(300);
    println!("\nwith {far:?} to the server and back\n");
    line.slow_down(far);
    let chat = alice.conversations().unwrap();
    assert!(chat.iter().any(|c| c.id == group && c.level == NotificationLevel::All));

    trips(&line, "a sync with nothing new", || alice.sync(0).unwrap());
    // Someone writes while the app waits for news.
    let mut heard = Vec::new();
    for n in 0..5 {
        let (sent, arrived) = std::thread::scope(|s| {
            let waiting = s.spawn(|| {
                while alice.sync(25_000).unwrap().new_messages == 0 {}
                Instant::now()
            });
            std::thread::sleep(Duration::from_millis(1500));
            bob.send_text(&group, &format!("news {n}"), None).unwrap();
            let sent = Instant::now();
            (sent, waiting.join().unwrap())
        });
        heard.push(arrived.saturating_duration_since(sent));
    }
    heard.sort();
    println!("{}               a message that arrives, until the app knows", ms(heard[2]));
    settle(&[&alice, bob]);

    alice.send_text(&group, "one", None).unwrap();
    trips(&line, "one message on its way", || alice.send_queued().unwrap());
    for n in 0..5 {
        alice.send_text(&group, &format!("{n}"), None).unwrap();
    }
    trips(&line, "five messages in one chat", || alice.send_queued().unwrap());
    for id in &ids[..5] {
        alice.send_text(id, "to each", None).unwrap();
    }
    trips(&line, "one message in each of five chats", || alice.send_queued().unwrap());
    trips(&line, "typing", || alice.set_typing(&group, true).unwrap());
    let id = alice.send_text(&group, "what was typed", None).unwrap();
    trips(&line, "and sending it", || alice.send_queued().unwrap());
    assert!(alice.messages(&group, 20).unwrap().iter().any(|m| m.id == id && m.status == MessageStatus::Sent));
    settle(&[&alice, bob]);

    bob.send_text(&group, "read this", None).unwrap();
    alice.sync(0).unwrap();
    alice.mark_read(&group).unwrap();
    trips(&line, "saying that one was read", || alice.send_queued().unwrap());
    settle(&[&alice, bob]);

    // A while away: one message in each of 20 chats.
    for id in &ids[..20] {
        let friend = everyone.iter().find(|f| f.conversations().unwrap().iter().any(|c| c.id == *id)).unwrap();
        friend.send_text(id, "while you were away", None).unwrap();
    }
    trips(&line, "coming back to 20 messages in 20 chats", || assert_eq!(alice.sync(0).unwrap().new_messages, 20));
    settle(&[&alice]);

    trips(&line, "starting a group with five people", || drop(alice.create_group("Five", &names, "").unwrap()));
    alice.send_queued().unwrap();
    settle(&everyone);
    settle(&[&alice]);
    trips(&line, "renaming a group", || alice.rename_group(&group, "Friends!").unwrap());
    settle(&everyone);
    settle(&[&alice]);

    // ---- a call ----

    let (began, before) = (Instant::now(), line.asked());
    let call = alice.begin_call(&direct, false).unwrap();
    println!("{}               a call, until its page shows", ms(began.elapsed()));
    alice.place_call(&call).unwrap();
    println!("{}  {:2} requests  until it rings there", ms(began.elapsed()), line.asked() - before);
    bob.sync(0).unwrap();
    assert_eq!(bob.call(&call).unwrap().state, CallState::Ringing);
    bob.answer_call(&call).unwrap();
    alice.sync(0).unwrap();
    assert_eq!(alice.call(&call).unwrap().state, CallState::Active);
    alice.end_call(&call).unwrap();
    alice.catch_up();
    settle(&[bob, &alice]);

    // The other way: we wait for news, and it has to ring here.
    let call = std::thread::scope(|s| {
        let waiting = s.spawn(|| loop {
            if let Some(id) = alice.sync(25_000).unwrap().calls_changed.first() {
                return (Instant::now(), id.clone());
            }
        });
        std::thread::sleep(Duration::from_millis(1500));
        let call = bob.begin_call(&direct, false).unwrap();
        bob.place_call(&call).unwrap();
        let sent = Instant::now();
        let (rang, id) = waiting.join().unwrap();
        assert_eq!(id, call);
        println!(
            "{}               a call that comes in, until it rings (after the caller's done)",
            ms(rang.saturating_duration_since(sent))
        );
        call
    });
    let began = Instant::now();
    alice.answer_call(&call).unwrap();
    println!("{}               answering it, until the page knows", ms(began.elapsed()));
    trips(&line, "until they hear that", || alice.catch_up());
    bob.sync(0).unwrap();
    assert_eq!(bob.call(&call).unwrap().state, CallState::Active);

    drop(alice);
    let began = Instant::now();
    let alice = net.open("alice", &line.url);
    alice.leave_sending(true);
    alice.conversations().unwrap();
    println!("\n{}               opening the app, until the chat list shows", ms(began.elapsed()));
    trips(&line, "its first sync", || alice.sync(25_000).unwrap());
    let _ = SendOptions::default();
}
