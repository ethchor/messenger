//! How quick the core is for someone who uses it a lot, and how often it has
//! to go to the server and to the disk. Not a test that passes or fails: it
//! prints.
//!
//!     cargo test --release -p messenger-core --test speed -- --ignored --nocapture how_quick
//!
//! `SPEED_CHATS` and `SPEED_MESSAGES` say how much there is (150 chats, and
//! 20,000 messages in the busiest). A phone takes some five times as long as a
//! Mac for the same, and longer still for its disk.
//!
//! For a change to what's read that shouldn't change what it says:
//! `SPEED_KEEP=<folder>` leaves the database there, and `what_it_reads` writes
//! down everything it says.
//!
//!     READ_FROM=<folder> READ_TO=<file> cargo test … -- --ignored what_it_reads

use std::{
    collections::HashSet,
    fmt::Debug,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{extract::State, routing::post, Json, Router};
use messenger_core::{
    CallState, Client, ExpensePart, ExpenseSplit, MessageStatus, MessageView, NewExpense, SendOptions, SharedKind,
    SplitKind, SyncReport,
};
use messenger_protocol::v1::Poll;
use messenger_server::calls::CallsConfig;
use prost::Message as _;
use rusqlite::{params, Connection, ToSql};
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
        let client = Client::open_with_key(self.dir.path().join(name), url, Some(&KEY)).unwrap();
        // For pins, which not every app out there can have yet.
        client.play_knowing_rules(true);
        client
    }

    /// Signs up, with an app that takes calls.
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

// ---- a lot to read ----

/// Numbers that look random and are the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }

    fn one_in(&mut self, times: usize) -> bool {
        self.roll(times) == 0
    }

    fn id(&mut self) -> Vec<u8> {
        (0..16).map(|_| self.roll(256) as u8).collect()
    }

    fn text(&mut self) -> String {
        const WORDS: [&str; 24] = [
            "the", "train", "is", "late", "again", "so", "we", "could", "meet", "at", "seven", "instead", "what", "do",
            "you", "think", "about", "dinner", "tomorrow", "maybe", "near", "station", "ok", "haha",
        ];
        let words = 2 + self.roll(14) * (1 + self.roll(3));
        let text = (0..words).map(|_| WORDS[self.roll(24)]).collect::<Vec<_>>().join(" ");
        match self.roll(40) {
            0 => format!("{text} {LINK}"),
            1 => format!("*{text}* and _more_ of it"),
            2 => format!("{text}\n- one\n- two\n- three"),
            _ => text,
        }
    }
}

const LINK: &str = "https://example.com/a/page?of=something";

/// An account id, and its username.
type Person = (Vec<u8>, String);

fn person(client: &Client) -> Person {
    let me = client.account().unwrap().unwrap();
    (hex::decode(me.account_id).unwrap(), me.username)
}

/// Puts `count` messages from before in a chat, of every kind there is, with
/// all that comes with them. The last `unread` of the others' are unread.
fn fill(db: &Connection, dice: &mut Dice, chat: &str, others: &[Person], me: &Person, count: usize, unread: usize) {
    let tx = db.unchecked_transaction().unwrap();
    let put = |sql: &str, args: &[&dyn ToSql]| {
        tx.prepare_cached(sql).unwrap().execute(args).unwrap();
    };
    let chat = hex::decode(chat).unwrap();
    let began = now_ms() - count as i64 * 60_000;
    let mut latest: Vec<Vec<u8>> = Vec::new();
    for n in 0..count {
        let (id, mine, at, seq) = (dice.id(), dice.one_in(3), began + n as i64 * 60_000, n as i64 + 1);
        let (account, name) = if mine { me } else { &others[dice.roll(others.len())] };
        let kind = match dice.roll(300) {
            0..10 => "photo",
            10..12 => "poll",
            12..18 => "note",
            18 => "call",
            19..24 => "deleted",
            24 => "gone",
            _ => "words",
        };
        let said = !["note", "call"].contains(&kind);
        let text = match kind {
            "words" => dice.text(),
            "photo" if dice.one_in(3) => dice.text(),
            "poll" => "📊 Where do we eat?\n1. Here\n2. There\n3. Nowhere".into(),
            "note" => format!("\u{2063}{name}\u{2063} added \u{2063}{}\u{2063}", others[0].1),
            "call" => "Missed voice call".into(),
            _ => String::new(),
        };
        let pick = |dice: &mut Dice| latest[latest.len() - 1 - dice.roll(latest.len().min(60))].clone();
        let thread = (said && !latest.is_empty() && dice.one_in(25)).then(|| pick(dice));
        let answers = match dice.roll(100) {
            _ if thread.is_some() => thread.clone(),
            0..10 if said && !latest.is_empty() => Some(pick(dice)),
            // One that isn't here, and one that was and has disappeared.
            10 if said => Some(dice.id()),
            11 if said => {
                let gone = dice.id();
                put(
                    "INSERT INTO disappearing (conversation_id, content_id, state, after_ms, at_ms) VALUES (?1, ?2, 1, 3600000, ?3)",
                    params![chat, gone, at],
                );
                Some(gone)
            }
            _ => None,
        };
        let deleted = match kind {
            "deleted" => 1 + dice.roll(2),
            "gone" => 3,
            _ => 0,
        };
        let (edited, forwarded, vanish) = (dice.one_in(30), dice.one_in(50), dice.one_in(200));
        put(
            "INSERT INTO messages (conversation_id, content_id, sender_account, sender_username, outgoing, system, \
             sent_at, received_at, text, reply_to, edited_at, deleted, status, epoch, seq, receipt_sent, recipients, \
             notified, thread_root, thread_unread, forwarded, vanish) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?9, ?10, ?11, ?12, 0, ?13, 1, ?14, 1, ?15, ?16, ?17, ?18)",
            params![
                chat,
                id,
                account,
                name,
                mine && said,
                !said,
                at,
                text,
                answers,
                (edited && said).then_some(at + 1000),
                deleted,
                if mine && said { 1 } else { 3 },
                seq,
                others.len(),
                thread,
                thread.is_some() && !mine && n + 200 > count,
                forwarded && said,
                vanish && said,
            ],
        );
        match kind {
            "photo" => put(
                "INSERT INTO attachments (conversation_id, content_id, position, kind, blob_id, key, digest, size, \
                 content_type, file_name, width, height, thumbnail, state, path) \
                 VALUES (?1, ?2, 0, 1, ?3, ?3, ?3, 90000, 'image/jpeg', 'photo.jpg', 1200, 900, ?4, 3, ?5)",
                params![
                    chat,
                    id,
                    dice.id(),
                    (0..700).flat_map(|_| dice.id()).take(5600).collect::<Vec<u8>>(),
                    // There, or not any more.
                    if dice.one_in(4) { "/nowhere" } else { "/etc/hosts" }
                ],
            ),
            "poll" => {
                let options = ["Here", "There", "Nowhere"].map(String::from).to_vec();
                let poll = Poll { question: "Where do we eat?".into(), options, multiple: false };
                put(
                    "INSERT INTO polls (conversation_id, content_id, poll) VALUES (?1, ?2, ?3)",
                    params![chat, id, poll.encode_to_vec()],
                );
                let closes = dice.one_in(3).then_some((me, true));
                for (who, closes) in others.iter().map(|who| (who, false)).chain(closes) {
                    let choices: Vec<u8> = if closes { Vec::new() } else { vec![dice.roll(3) as u8] };
                    put(
                        "INSERT INTO votes (conversation_id, content_id, target, account_id, username, choices, closes, epoch, seq) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8)",
                        params![chat, dice.id(), id, who.0, who.1, choices, closes, seq],
                    );
                }
            }
            "call" => {
                let call = dice.id();
                put(
                    "INSERT INTO past_calls (id, is_group, video, started_by, ours, started_at) VALUES (?1, 0, 0, ?2, 0, ?3)",
                    params![call, name, at],
                );
                put(
                    "INSERT INTO call_notes (conversation_id, content_id, call_id) VALUES (?1, ?2, ?3)",
                    params![chat, id, call],
                );
            }
            "gone" => put(
                "INSERT INTO disappearing (conversation_id, content_id, state, after_ms, at_ms) VALUES (?1, ?2, 2, 3600000, ?3)",
                params![chat, id, at],
            ),
            _ => {}
        }
        if mine && said {
            for (account, name) in others {
                put(
                    "INSERT INTO read_receipts (conversation_id, target, reader_account, reader_username, read_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![chat, id, account, name, at],
                );
                put(
                    "INSERT INTO went_to (conversation_id, content_id, account_id, username, delivered_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![chat, id, account, name, at],
                );
            }
        }
        if said && dice.one_in(6) {
            for (account, name) in others.iter().take(1 + dice.roll(3)) {
                put(
                    "INSERT INTO reactions (conversation_id, target, sender_account, sender_username, emoji, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![chat, id, account, name, ["👍", "😂", "🎉"][dice.roll(3)], at],
                );
            }
        }
        if text.contains(LINK) {
            put(
                "INSERT INTO link_previews (conversation_id, content_id, url, title, description, width, height) \
                 VALUES (?1, ?2, ?3, 'A page', 'What it is about', 0, 0)",
                params![chat, id, LINK],
            );
        }
        if kind == "words" && dice.one_in(40) {
            put(
                "INSERT INTO mentions (conversation_id, content_id, start, length, kind, account_id, username) \
                 VALUES (?1, ?2, 0, 2, 1, ?3, ?4)",
                params![chat, id, me.0, me.1],
            );
            put("INSERT INTO for_us (conversation_id, content_id, why) VALUES (?1, ?2, 1)", params![chat, id]);
        }
        for (table, column, times) in
            [("silent", None, 40), ("via", Some("what"), 60), ("disappearing", Some("at_ms, after_ms"), 50)]
        {
            if kind != "words" || !dice.one_in(times) {
                continue;
            }
            let (columns, values) = match column {
                None => (String::new(), ""),
                Some("what") => (", what".into(), ", 1"),
                Some(both) => (format!(", {both}"), ", 9000000000000, 3600000"),
            };
            put(
                &format!("INSERT INTO {table} (conversation_id, content_id{columns}) VALUES (?1, ?2{values})"),
                params![chat, id],
            );
        }
        if thread.is_some() && dice.one_in(4) {
            put("INSERT INTO in_chat (conversation_id, content_id) VALUES (?1, ?2)", params![chat, id]);
        }
        if thread.is_none() {
            latest.push(id);
        }
    }
    put(
        "UPDATE messages SET unread = 1, receipt_sent = 0 WHERE local_id IN (SELECT local_id FROM messages \
         WHERE conversation_id = ?1 AND outgoing = 0 AND system = 0 AND deleted = 0 AND thread_root IS NULL \
         ORDER BY local_id DESC LIMIT ?2)",
        params![chat, unread],
    );
    put(
        "UPDATE conversations SET updated_at = ?2, unread = (SELECT COUNT(*) FROM messages m \
         WHERE m.conversation_id = conversations.id AND m.unread = 1) WHERE id = ?1",
        params![chat, began + count as i64 * 60_000 - dice.roll(1_000_000_000) as i64],
    );
    tx.commit().unwrap();
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

fn database(dir: &Path) -> Connection {
    let db = Connection::open(dir.join("messenger.db")).unwrap();
    db.execute_batch(&format!("PRAGMA key = \"x'{}'\";", hex::encode(KEY))).unwrap();
    db.set_prepared_statement_cache_capacity(64);
    db
}

/// What people do with their chats, besides writing in them.
fn live_in(client: &Client, group: &str, direct: &str, chats: &[String]) {
    client.set_link_previews(true).unwrap();
    for (n, chat) in chats.iter().enumerate().skip(1).step_by(9) {
        match n % 5 {
            0 => client.set_pinned(chat, true).unwrap(),
            1 => client.mute_conversation(chat, Some(i64::MAX)).unwrap(),
            2 => client.set_archived(chat, true).unwrap(),
            3 => client.set_draft(chat, None, "what I meant to", None).unwrap(),
            _ => client.mark_unread(chat).unwrap(),
        }
    }
    client.set_pinned(group, true).unwrap();
    client.set_icon(group, Some("heart")).unwrap();
    client.set_card_colour(group, Some("rose")).unwrap();
    let here: Vec<MessageView> = client.messages(group, 400).unwrap();
    let kept = here.iter().filter(|m| !m.system && !m.deleted && !m.vanish);
    for (n, message) in kept.step_by(12).enumerate() {
        client.save_message(group, &message.id, (n % 3 == 0).then(|| now_ms() + 86_400_000)).unwrap();
        if n < 4 {
            client.pin_message(group, &message.id).unwrap();
        }
    }
    let (me, later) = (client.account().unwrap().unwrap().username, now_ms() + 86_400_000);
    client.send(group, "not yet", &SendOptions { at_ms: Some(later), ..Default::default() }).unwrap();
    let part = |username: &str, amount| ExpensePart { username: username.into(), amount };
    for n in 1..=12 {
        let expense = NewExpense {
            what: format!("Dinner {n}"),
            currency: "INR".into(),
            amount: 1_000 * n,
            paid: vec![part(if n % 2 == 0 { "bob" } else { &me }, 1_000 * n)],
            split: ExpenseSplit { kind: SplitKind::Equal, parts: vec![part(&me, 0), part("bob", 0)] },
            ..Default::default()
        };
        client.add_expense(direct, &expense).unwrap();
    }
}

// ---- what it costs ----

/// Counts requests, new connections, and how often the database is written to
/// the disk.
struct Meter<'a> {
    line: &'a Line,
    data: PathBuf,
}

impl Meter<'_> {
    fn read(&self) -> [usize; 3] {
        // SQLite counts its commits in the file its connections share.
        let shared = std::fs::read(self.data.join("messenger.db-shm")).unwrap_or_default();
        let commits = shared.get(8..12).map_or(0, |n| u32::from_ne_bytes(n.try_into().unwrap()));
        [self.line.asked(), self.line.opened(), commits as usize]
    }

    fn say(&self, took: Duration, since: [usize; 3], what: &str) {
        let now = self.read();
        let some = |n: usize| match now[n] - since[n] {
            0 => String::new(),
            n => n.to_string(),
        };
        println!("{:9.2} {:>6} {:>6} {:>6}   {what}", took.as_secs_f64() * 1000.0, some(0), some(1), some(2));
    }

    fn head(&self, what: &str) {
        println!("\n{what}\n\n       ms   asks  opens writes");
    }

    /// Something done once.
    fn once<T>(&self, what: &str, work: impl FnOnce() -> T) -> T {
        let (before, began) = (self.read(), Instant::now());
        let out = work();
        self.say(began.elapsed(), before, what);
        out
    }

    /// The middle one of a few times.
    fn often(&self, what: &str, mut work: impl FnMut()) {
        let mut took: Vec<Duration> = Vec::new();
        let mut before = self.read();
        for _ in 0..15 {
            before = self.read();
            let began = Instant::now();
            work();
            took.push(began.elapsed());
        }
        took.sort();
        self.say(took[took.len() / 2], before, what);
    }

    /// Until `they` have what `happens` leads to. They wait for news meanwhile,
    /// as an app does all the time.
    fn until<T>(
        &self,
        what: &str,
        they: &Client,
        have: impl Fn(&SyncReport) -> bool + Sync,
        happens: impl FnOnce() -> T,
    ) -> T {
        std::thread::scope(|s| {
            let waiting = s.spawn(|| {
                while !have(&they.sync(25_000).unwrap()) {}
                Instant::now()
            });
            std::thread::sleep(Duration::from_millis(1500));
            let (before, began) = (self.read(), Instant::now());
            let (out, there) = (happens(), waiting.join().unwrap());
            self.say(there - began, before, what);
            out
        })
    }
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
    let mut ids = vec![direct.clone()];
    for n in 2..chats {
        ids.push(alice.create_group(&format!("Group {n}"), &names[n % 4..n % 4 + 2], "").unwrap());
        if n % 40 == 0 {
            settle(&everyone);
        }
    }
    bob.set_about("Bob Rao", "", "").unwrap();
    friends[1].set_about("Carol", "", "").unwrap();
    settle(&everyone);
    let (me, others) = (person(&alice), friends.iter().map(person).collect::<Vec<_>>());
    drop(alice);

    let data = net.dir.path().join("alice");
    {
        let db = database(&data);
        let mut dice = Dice(88172645463325252);
        fill(&db, &mut dice, &group, &others, &me, busiest, 7);
        fill(&db, &mut dice, &direct, &others[..1], &me, busiest / 4, 0);
        for (n, id) in ids.iter().enumerate().skip(1) {
            let others = &others[(n + 1) % 4..(n + 1) % 4 + 2];
            fill(&db, &mut dice, id, others, &me, 300, if n % 7 == 0 { 3 } else { 0 });
        }
    }
    let meter = Meter { line: &line, data: data.clone() };
    let alice = net.open("alice", &line.url);
    live_in(&alice, &group, &direct, &ids);
    let everyone: Vec<&Client> = friends.iter().collect();
    settle(&[&alice]);
    settle(&everyone);
    alice.leave_sending(true);
    let size = std::fs::metadata(data.join("messenger.db")).unwrap().len() / 1_000_000;
    meter.head(&format!("{chats} chats, {busiest} messages in the busiest, {size} MB, on this Mac"));
    meter
        .once("the search index, for everything that's new", || drop(alice.search("station", None, None, 20).unwrap()));
    settle(&[&alice]);
    drop(alice);
    if let Ok(folder) = std::env::var("SPEED_KEEP") {
        copy_folder(&data, Path::new(&folder));
    }

    // ---- on this device ----

    let alice = meter.once("opening the database", || net.open("alice", &line.url));
    alice.leave_sending(true);
    meter.once("the chat list, the first time", || drop(alice.conversations().unwrap()));
    meter.once("the busiest chat, the first time (500)", || drop(alice.messages(&group, 500).unwrap()));
    meter.often("the chat list", || drop(alice.conversations().unwrap()));
    meter.often("the busiest chat (500)", || drop(alice.messages(&group, 500).unwrap()));
    meter.often("the busiest chat (60)", || drop(alice.messages(&group, 60).unwrap()));
    meter.often("the 1:1 chat (500)", || drop(alice.messages(&direct, 500).unwrap()));
    meter.often("a small chat (500)", || drop(alice.messages(&ids[20], 500).unwrap()));
    let middle = alice.messages(&group, 10_000).unwrap()[0].id.clone();
    meter.often("around a message far up (40 + 40)", || {
        drop(alice.messages_around(&group, &middle, 40, 40).unwrap());
    });
    meter.often("everyone's locations", || drop((alice.shared_locations().unwrap(), alice.location_shares().unwrap())));
    meter.often("notifications to show", || drop(alice.take_notifications(50).unwrap()));
    meter.often("everyone's profiles", || drop(alice.profiles().unwrap()));
    alice.mark_read(&group).unwrap();
    meter.often("marking a chat read, with nothing new", || alice.mark_read(&group).unwrap());
    meter.often("looking for a word", || drop(alice.search("station", None, None, 20).unwrap()));
    meter.often("keeping a message to send", || drop(alice.send_text(&group, "hello there", None).unwrap()));
    meter.once("sending those on, 15 at once", || alice.send_queued().unwrap());
    let message = alice.messages(&group, 5).unwrap().pop().unwrap().id;
    meter.often("keeping a reaction", || alice.react(&group, &message, Some("👍")).unwrap());
    meter.often("keeping an edit", || alice.edit_message(&group, &message, "hello again").unwrap());
    alice.send_queued().unwrap();
    settle(&[&alice]);
    meter.often("a sync with nothing new", || drop(alice.sync(0).unwrap()));
    settle(&everyone);
    settle(&[&alice]);
    for count in [1, 200] {
        for n in 0..count {
            bob.send_text(&group, &format!("number {n}"), None).unwrap();
        }
        meter.once(&format!("a sync with {count} new"), || assert_eq!(alice.sync(0).unwrap().new_messages, count));
        meter.once("marking them read", || alice.mark_read(&group).unwrap());
        alice.send_queued().unwrap();
        settle(&[&alice, bob]);
    }

    // ---- far from the server ----

    let far = Duration::from_millis(setting("SPEED_FAR", 300) as u64);
    meter.head(&format!("with {far:?} to the server and back"));
    line.slow_down(far);
    let news = |report: &SyncReport| report.new_messages > 0;
    meter.once("a sync with nothing new", || drop(alice.sync(0).unwrap()));
    for n in 0..3 {
        let bob = || bob.send_text(&group, &format!("news {n}"), None).unwrap();
        meter.until("a message that arrives, until the app knows", &alice, news, bob);
    }
    settle(&[&alice, bob]);

    // Tapping Send, as the apps do it.
    alice.set_typing(&group, true).unwrap();
    let mut shown = Duration::ZERO;
    let id = meter.until("tapping Send, until they have it", bob, news, || {
        let began = Instant::now();
        std::thread::scope(|s| {
            // The text box is empty now.
            s.spawn(|| alice.set_typing(&group, false).unwrap());
            let id = alice.send_text(&group, "what was typed", None).unwrap();
            alice.messages(&group, 500).unwrap();
            shown = began.elapsed();
            alice.send_queued().unwrap();
            alice.conversations().unwrap();
            id
        })
    });
    println!("{:9.2}                        until it shows here", shown.as_secs_f64() * 1000.0);
    assert!(alice.messages(&group, 20).unwrap().iter().any(|m| m.id == id && m.status == MessageStatus::Sent));
    settle(&[&alice, bob]);

    let send = |what: &str, chats: &[String], count: usize| {
        for n in 0..count {
            for chat in chats {
                alice.send_text(chat, &format!("{n}"), None).unwrap();
            }
        }
        meter.once(what, || alice.send_queued().unwrap());
    };
    send("one message on its way", &ids[..1], 1);
    send("five messages in one chat", &ids[..1], 5);
    send("one message in each of five chats", &ids[..5], 1);
    alice.network_changed();
    send("the same over new connections", &ids[..5], 1);
    settle(&[&alice, bob]);
    bob.send_text(&group, "read this", None).unwrap();
    alice.sync(0).unwrap();
    alice.mark_read(&group).unwrap();
    meter.once("saying that one was read", || alice.send_queued().unwrap());
    settle(&[&alice, bob]);

    // A while away: one message in each of 20 chats.
    for id in &ids[..20] {
        let friend = everyone.iter().find(|f| f.conversations().unwrap().iter().any(|c| c.id == *id)).unwrap();
        friend.send_text(id, "while you were away", None).unwrap();
    }
    meter.once("coming back to 20 messages in 20 chats", || assert_eq!(alice.sync(0).unwrap().new_messages, 20));
    meter.once("and saying they're here", || alice.send_queued().unwrap());
    settle(&[&alice]);

    // A new name goes to every chat, and then something has to be said.
    std::thread::scope(|s| {
        let telling = s.spawn(|| {
            let began = Instant::now();
            alice.set_about("Alice Rao", "", "").unwrap();
            let back = began.elapsed();
            alice.send_queued().unwrap();
            (back, began.elapsed())
        });
        std::thread::sleep(Duration::from_millis(1000));
        meter.until("a message just after a new name, until they have it", bob, news, || {
            alice.send_text(&direct, "it's me", None).unwrap();
            alice.send_queued().unwrap();
        });
        let (back, told) = telling.join().unwrap();
        println!("{:9.2}                        a new name, until the page is back", back.as_secs_f64() * 1000.0);
        println!("{:9.2}                        until every chat knows it", told.as_secs_f64() * 1000.0);
    });
    settle(&everyone);
    settle(&[&alice]);

    meter.once("starting a group with five people", || drop(alice.create_group("Five", &names, "").unwrap()));
    alice.send_queued().unwrap();
    settle(&everyone);
    settle(&[&alice]);
    meter.once("renaming a group", || alice.rename_group(&group, "Friends!").unwrap());
    settle(&everyone);
    settle(&[&alice]);

    // ---- a call ----

    let rings = |report: &SyncReport| !report.calls_changed.is_empty();
    let call = meter.until("calling, until it rings there", bob, rings, || {
        let call = meter.once("calling, until its page shows", || alice.begin_call(&direct, false).unwrap());
        alice.place_call(&call).unwrap();
        call
    });
    assert_eq!(bob.call(&call).unwrap().state, CallState::Ringing);
    bob.answer_call(&call).unwrap();
    alice.sync(0).unwrap();
    assert_eq!(alice.call(&call).unwrap().state, CallState::Active);
    alice.end_call(&call).unwrap();
    alice.catch_up();
    settle(&[bob, &alice]);
    let call = meter.until("being called, until it rings", &alice, rings, || {
        let call = bob.begin_call(&direct, false).unwrap();
        bob.place_call(&call).unwrap();
        call
    });
    meter.once("answering, until the page knows", || alice.answer_call(&call).unwrap());
    meter.once("until they hear that", || alice.catch_up());
    bob.sync(0).unwrap();
    assert_eq!(bob.call(&call).unwrap().state, CallState::Active);

    drop(alice);
    let alice = meter.once("opening the app, until the chat list shows", || {
        let alice = net.open("alice", &line.url);
        alice.leave_sending(true);
        alice.conversations().unwrap();
        alice
    });
    meter.once("its first sync", || drop(alice.sync(25_000).unwrap()));
}

// ---- what it says ----

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for file in std::fs::read_dir(from).unwrap().map(|file| file.unwrap().path()).filter(|file| file.is_file()) {
        std::fs::copy(&file, to.join(file.file_name().unwrap())).unwrap();
    }
}

#[test]
#[ignore = "writes down what it reads"]
fn what_it_reads() {
    let (from, to) = (std::env::var("READ_FROM").unwrap(), std::env::var("READ_TO").unwrap());
    let dir = tempfile::tempdir().unwrap();
    copy_folder(Path::new(&from), dir.path());
    let client = Client::open_with_key(dir.path(), "http://127.0.0.1:1", Some(&KEY)).unwrap();
    let mut file = std::io::BufWriter::new(std::fs::File::create(to).unwrap());
    fn lines<T: Debug>(file: &mut impl std::io::Write, of: &str, all: &[T]) {
        for (n, one) in all.iter().enumerate() {
            writeln!(file, "{of} {n}: {one:?}").unwrap();
        }
    }
    let chats = client.conversations().unwrap();
    lines(&mut file, "chats", &chats);
    for chat in &chats {
        for limit in [3, 60, 500, 10_000] {
            let all = client.messages(&chat.id, limit).unwrap();
            lines(&mut file, &format!("{} {limit}", chat.id), &all);
        }
        let all = client.messages(&chat.id, 10_000).unwrap();
        for (n, message) in all.iter().enumerate().step_by(all.len().div_ceil(25).max(1)) {
            for (earlier, later) in [(40, 40), (0, 1), (200, 0)] {
                let page = client.messages_around(&chat.id, &message.id, earlier, later).unwrap();
                let of = format!("{} around {n} {} {}", chat.id, page.more_before, page.more_after);
                lines(&mut file, &of, &page.messages);
            }
        }
        for message in all.iter().filter(|m| m.thread.is_some()).take(200) {
            for limit in [1, 500] {
                let thread = client.thread_messages(&chat.id, &message.id, limit).unwrap();
                lines(&mut file, &format!("{} under {} {limit}", chat.id, message.id), &thread);
            }
        }
        for kind in [SharedKind::Media, SharedKind::Files, SharedKind::Links] {
            let first = client.shared(&chat.id, kind, None, 30).unwrap();
            lines(&mut file, &format!("{} {kind:?} {}", chat.id, first.more), &first.messages);
            let Some(last) = first.messages.last() else { continue };
            let next = client.shared(&chat.id, kind, Some(&last.id), 30).unwrap();
            lines(&mut file, &format!("{} more {kind:?} {}", chat.id, next.more), &next.messages);
        }
        lines(&mut file, &format!("{} pinned", chat.id), &client.pinned_messages(&chat.id).unwrap());
    }
    lines(&mut file, "saved", &client.saved_messages(None).unwrap());
    lines(&mut file, "later", &client.later_messages(None).unwrap());
    lines(&mut file, "found", &client.search("station", None, None, 200).unwrap().hits);
    lines(&mut file, "people", &client.profiles().unwrap());
}
