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
//! a line for each thing it reads from it. Two such files differ only where
//! something reads differently; `READ_ONLY=<how that line starts>` shows what.
//!
//!     READ_FROM=<folder> READ_TO=<file> cargo test … -- --ignored what_it_reads

use std::{
    collections::HashSet,
    fmt::Debug,
    hash::{Hash as _, Hasher as _},
    io::Write as _,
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

/// As the apps send: until there's nothing left.
fn send_all(client: &Client) {
    while client.send_queued().unwrap() {}
}

fn settle(clients: &[&Client]) {
    for _ in 0..4 {
        for client in clients {
            client.sync(0).unwrap();
            send_all(client);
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
        let (id, mine, at) = (dice.id(), dice.one_in(3), began + n as i64 * 60_000);
        // Each epoch counts from one. Those from before this group's own are
        // negative, as in a chat that was merged into another.
        let (epoch, seq) = (n as i64 / 700 - count as i64 / 700, n as i64 % 700 + 1);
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
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?9, ?10, ?11, ?12, ?19, ?13, 1, ?14, 1, ?15, ?16, ?17, ?18)",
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
                epoch,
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
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                        params![chat, dice.id(), id, who.0, who.1, choices, closes, epoch, seq],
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
    // Some that didn't go.
    for n in 0..dice.roll(3) {
        put(
            "INSERT INTO messages (conversation_id, content_id, sender_account, sender_username, outgoing, sent_at, \
             received_at, text, status, notified) VALUES (?1, ?2, ?3, ?4, 1, ?5, ?5, ?6, 2, 1)",
            params![chat, dice.id(), me.0, me.1, began + n as i64, dice.text()],
        );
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
    // So far ahead that it reads the same for months.
    let later = now_ms() + 300 * 86_400_000;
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
        client.save_message(group, &message.id, (n % 3 == 0).then_some(later)).unwrap();
        if n < 4 {
            client.pin_message(group, &message.id).unwrap();
        }
    }
    let me = client.account().unwrap().unwrap().username;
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

/// How long something took, and what it cost.
type Run = (Duration, [usize; 3]);

fn ms(took: Duration) -> f64 {
    took.as_secs_f64() * 1000.0
}

impl Meter<'_> {
    fn read(&self) -> [usize; 3] {
        // SQLite counts its commits in the file its connections share.
        let shared = std::fs::read(self.data.join("messenger.db-shm")).unwrap_or_default();
        let commits = shared.get(8..12).map_or(0, |n| u32::from_ne_bytes(n.try_into().unwrap()));
        [self.line.asked(), self.line.opened(), commits as usize]
    }

    fn since(&self, before: [usize; 3]) -> [usize; 3] {
        let now = self.read();
        [0, 1, 2].map(|n| now[n] - before[n])
    }

    fn head(&self, what: &str) {
        println!("\n{what}\n\n       ms    worst   asks  opens writes");
    }

    /// The middle one of some runs, and the longest any took.
    fn say(&self, what: &str, mut runs: Vec<Run>) {
        runs.sort();
        let (took, cost) = runs[runs.len() / 2];
        let [asks, opens, writes] = cost.map(|n| if n == 0 { String::new() } else { n.to_string() });
        let worst = if runs.len() > 1 { format!("{:.2}", ms(runs[runs.len() - 1].0)) } else { String::new() };
        println!("{:9.2} {worst:>8} {asks:>6} {opens:>6} {writes:>6}   {what}", ms(took));
    }

    fn run<T>(&self, work: impl FnOnce() -> T) -> (T, Run) {
        let (before, began) = (self.read(), Instant::now());
        let out = work();
        let took = began.elapsed();
        (out, (took, self.since(before)))
    }

    /// Something done once.
    fn once<T>(&self, what: &str, work: impl FnOnce() -> T) -> T {
        let (out, run) = self.run(work);
        self.say(what, vec![run]);
        out
    }

    fn often(&self, what: &str, mut work: impl FnMut()) {
        self.say(what, (0..15).map(|_| self.run(&mut work).1).collect());
    }

    /// Until `they` have what `happens` leads to. They wait for news meanwhile,
    /// as an app does all the time.
    fn until<T>(
        &self,
        they: &Client,
        have: impl Fn(&SyncReport) -> bool + Sync,
        happens: impl FnOnce() -> T,
    ) -> (T, Run) {
        std::thread::scope(|s| {
            let waiting = s.spawn(|| {
                while !have(&they.sync(25_000).unwrap()) {}
                Instant::now()
            });
            // Long enough for them to be waiting, also over a slow line.
            std::thread::sleep(Duration::from_millis(1500));
            let (before, began) = (self.read(), Instant::now());
            let (out, there) = (happens(), waiting.join().unwrap());
            (out, (there - began, self.since(before)))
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
    meter.once("sending those on, 15 at once", || send_all(&alice));
    let message = alice.messages(&group, 5).unwrap().pop().unwrap().id;
    meter.often("keeping a reaction", || alice.react(&group, &message, Some("👍")).unwrap());
    meter.often("keeping an edit", || alice.edit_message(&group, &message, "hello again").unwrap());
    send_all(&alice);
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
        send_all(&alice);
        settle(&[&alice, bob]);
    }
    for n in 0..200 {
        bob.send_text(&group, &format!("number {n}"), None).unwrap();
    }
    // Someone who opens a chat just then doesn't want to wait for all of it.
    let opened = std::thread::scope(|s| {
        let coming = s.spawn(|| alice.sync(0).unwrap().new_messages);
        let mut opened = Vec::new();
        while !coming.is_finished() {
            opened.push((meter.run(|| drop(alice.messages(&direct, 60).unwrap())).1 .0, [0; 3]));
        }
        assert_eq!(coming.join().unwrap(), 200);
        opened
    });
    meter.say("another chat (60), while 200 messages come in", opened);
    alice.mark_read(&group).unwrap();
    send_all(&alice);
    settle(&[&alice, bob]);

    // ---- far from the server ----

    let far = Duration::from_millis(setting("SPEED_FAR", 300) as u64);
    meter.head(&format!("with {far:?} to the server and back"));
    line.slow_down(far);
    let news = |report: &SyncReport| report.new_messages > 0;
    meter.once("a sync with nothing new", || drop(alice.sync(0).unwrap()));
    let mut runs = Vec::new();
    for n in 0..5 {
        runs.push(meter.until(&alice, news, || bob.send_text(&group, &format!("news {n}"), None).unwrap()).1);
        send_all(&alice);
        settle(&[&alice, bob]);
    }
    meter.say("a message that arrives, until the app knows", runs);

    // Tapping Send, as the apps do it, while they wait for news too.
    let (mut shows, mut sent, mut theirs) = (Vec::new(), Vec::new(), Vec::new());
    for n in 0..7 {
        alice.set_typing(&group, true).unwrap();
        settle(&[&alice, bob]);
        std::thread::scope(|s| {
            s.spawn(|| alice.sync(25_000).unwrap());
            let (_, run) = meter.until(bob, news, || {
                let began = Instant::now();
                std::thread::scope(|s| {
                    // The text box is empty now.
                    s.spawn(|| alice.set_typing(&group, false).unwrap());
                    alice.send_text(&group, &format!("typed {n}"), None).unwrap();
                    let went = s.spawn(|| {
                        // Unless it was back before the server's answer: then
                        // the sync has said so.
                        alice.send_queued().unwrap();
                        began.elapsed()
                    });
                    alice.messages(&group, 500).unwrap();
                    shows.push((began.elapsed(), [0; 3]));
                    sent.push((went.join().unwrap(), [0; 3]));
                });
                send_all(&alice);
            });
            theirs.push(run);
        });
        let last = alice.messages(&group, 20).unwrap().into_iter().rfind(|m| m.text == format!("typed {n}"));
        assert_eq!(last.unwrap().status, MessageStatus::Sent);
        settle(&[&alice, bob]);
    }
    meter.say("tapping Send, until it shows here", shows);
    meter.say("until they have it", theirs);
    meter.say("until it shows as sent", sent);

    let send = |what: &str, chats: &[String], count: usize| {
        for n in 0..count {
            for chat in chats {
                alice.send_text(chat, &format!("{n}"), None).unwrap();
            }
        }
        meter.once(what, || send_all(&alice));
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
    meter.once("saying that one was read", || send_all(&alice));
    settle(&[&alice, bob]);

    // A while away: one message in each of 20 chats.
    for id in &ids[..20] {
        let friend = everyone.iter().find(|f| f.conversations().unwrap().iter().any(|c| c.id == *id)).unwrap();
        friend.send_text(id, "while you were away", None).unwrap();
    }
    meter.once("coming back to 20 messages in 20 chats", || assert_eq!(alice.sync(0).unwrap().new_messages, 20));
    meter.once("and saying they're here", || send_all(&alice));
    settle(&[&alice]);

    // A new name goes to every chat, and then something has to be said.
    std::thread::scope(|s| {
        let telling = s.spawn(|| {
            let back = meter.run(|| alice.set_about("Alice Rao", "", "").unwrap()).1;
            (back, meter.run(|| send_all(&alice)).1)
        });
        std::thread::sleep(Duration::from_millis(1000));
        let (_, run) = meter.until(bob, news, || {
            alice.send_text(&direct, "it's me", None).unwrap();
            alice.send_queued().unwrap();
        });
        meter.say("a message just after a new name, until they have it", vec![run]);
        let (back, told) = telling.join().unwrap();
        meter.say("a new name, until the page is back", vec![back]);
        meter.say("until every chat knows", vec![told]);
    });
    settle(&everyone);
    settle(&[&alice]);

    meter.once("starting a group with five people", || drop(alice.create_group("Five", &names, "").unwrap()));
    send_all(&alice);
    settle(&everyone);
    settle(&[&alice]);
    meter.once("renaming a group", || alice.rename_group(&group, "Friends!").unwrap());
    settle(&everyone);
    settle(&[&alice]);

    // ---- a call ----

    let rings = |report: &SyncReport| !report.calls_changed.is_empty();
    let connects = |who: &Client, call: &str| who.call(call).unwrap().media.is_some();
    for over in ["", ", over new connections"] {
        if !over.is_empty() {
            alice.network_changed();
        }
        let mut placed = None;
        let (call, rang) = meter.until(bob, rings, || {
            let (call, shows) = meter.run(|| alice.begin_call(&direct, false).unwrap());
            meter.say(&format!("calling{over}, until its page shows"), vec![shows]);
            placed = Some(meter.run(|| alice.place_call(&call).unwrap()).1);
            call
        });
        meter.say("until it rings there", vec![rang]);
        assert!(connects(&alice, &call));
        meter.say("until we could connect", placed.into_iter().collect());
        send_all(&alice);
        assert_eq!(bob.call(&call).unwrap().state, CallState::Ringing);
        let answered = |_: &SyncReport| alice.call(&call).unwrap().state == CallState::Active;
        let (_, run) = meter.until(&alice, answered, || bob.answer_call(&call).unwrap());
        meter.say("they answer, until we know", vec![run]);
        send_all(&alice);
        alice.end_call(&call).unwrap();
        alice.catch_up();
        settle(&[bob, &alice]);
    }
    let (mut began, rang) = (Instant::now(), Mutex::new(None));
    let (call, connected) = meter.until(
        &alice,
        |report| {
            let Some(call) = report.calls_changed.first() else { return false };
            *rang.lock().unwrap() = Some(Instant::now());
            // The app goes on waiting for news while it rings.
            while !connects(&alice, call) {
                alice.sync(1000).unwrap();
            }
            true
        },
        || {
            began = Instant::now();
            let call = bob.begin_call(&direct, false).unwrap();
            bob.place_call(&call).unwrap();
            call
        },
    );
    meter.say("being called, until it rings", vec![(rang.into_inner().unwrap().unwrap() - began, [0; 3])]);
    meter.say("until we could connect", vec![connected]);
    send_all(&alice);
    let state = |who: &Client| who.call(&call).unwrap().state;
    let (_, run) = meter.until(
        bob,
        |_| state(bob) == CallState::Active,
        || {
            meter.once("answering, until the page knows", || alice.answer_call(&call).unwrap());
            alice.catch_up();
        },
    );
    meter.say("until they know", vec![run]);
    alice.end_call(&call).unwrap();
    settle(&[&alice, bob]);

    drop(alice);
    let opened = (0..9).map(|_| {
        let (alice, run) = meter.run(|| {
            let alice = net.open("alice", &line.url);
            alice.conversations().unwrap();
            alice
        });
        drop(alice);
        run
    });
    meter.say("opening the app, until the chat list shows", opened.collect());

    // On a Mac, a copy isn't in the system's memory yet.
    let (file, aside) = (data.join("messenger.db"), net.dir.path().join("aside.db"));
    std::fs::copy(&file, &aside).unwrap();
    let cold = (0..5).map(|_| {
        std::fs::remove_file(&file).unwrap();
        std::fs::copy(&aside, &file).unwrap();
        let (alice, run) = meter.run(|| {
            let alice = net.open("alice", &line.url);
            alice.conversations().unwrap();
            alice.messages(&group, 500).unwrap();
            alice
        });
        drop(alice);
        run
    });
    meter.say("the same and a chat (500), with all of it still on the disk", cold.collect());
    let alice = net.open("alice", &line.url);
    alice.leave_sending(true);
    meter.once("its first sync", || drop(alice.sync(0).unwrap()));
}

// ---- what it says ----

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for file in std::fs::read_dir(from).unwrap().map(|file| file.unwrap().path()).filter(|file| file.is_file()) {
        std::fs::copy(&file, to.join(file.file_name().unwrap())).unwrap();
    }
}

/// Writes a line for each thing that's read: how many there were, and a
/// number that's another one if anything about them is.
struct Notes {
    file: std::io::BufWriter<std::fs::File>,
    /// Write all there is instead, of what starts with this.
    only: Option<String>,
}

impl Notes {
    fn take<T: Debug>(&mut self, of: &str, all: &[T]) {
        if let Some(only) = &self.only {
            for (n, one) in all.iter().enumerate().filter(|_| of.starts_with(only.as_str())) {
                writeln!(self.file, "{of} {n}: {one:?}").unwrap();
            }
            return;
        }
        let mut hash = std::hash::DefaultHasher::new();
        for one in all {
            format!("{one:?}").hash(&mut hash);
        }
        writeln!(self.file, "{of}: {} {:016x}", all.len(), hash.finish()).unwrap();
    }
}

#[test]
#[ignore = "writes down what it reads"]
fn what_it_reads() {
    let (from, to) = (std::env::var("READ_FROM").unwrap(), std::env::var("READ_TO").unwrap());
    let dir = tempfile::tempdir().unwrap();
    copy_folder(Path::new(&from), dir.path());
    let client = Client::open_with_key(dir.path(), "http://127.0.0.1:1", Some(&KEY)).unwrap();
    let file = std::io::BufWriter::new(std::fs::File::create(to).unwrap());
    let mut notes = Notes { file, only: std::env::var("READ_ONLY").ok() };
    let chats = client.conversations().unwrap();
    notes.take("chats", &chats);
    for chat in &chats {
        let id = &chat.id;
        notes.take(&format!("{id} itself"), &[client.conversation(id).unwrap()]);
        for limit in [1, 3, 60, 500, 10_000] {
            notes.take(&format!("{id} {limit}"), &client.messages(id, limit).unwrap());
        }
        let all = client.messages(id, 10_000).unwrap();
        for (n, message) in all.iter().enumerate().step_by(all.len().div_ceil(25).max(1)) {
            for (earlier, later) in [(40, 40), (0, 1), (200, 0)] {
                let page = client.messages_around(id, &message.id, earlier, later).unwrap();
                let of = format!("{id} around {n} ({earlier}, {later}) {} {}", page.more_before, page.more_after);
                notes.take(&of, &page.messages);
            }
        }
        for message in all.iter().filter(|m| m.thread.is_some()).take(200) {
            for limit in [1, 500] {
                let thread = client.thread_messages(id, &message.id, limit).unwrap();
                notes.take(&format!("{id} under {} {limit}", message.id), &thread);
            }
        }
        for kind in [SharedKind::Media, SharedKind::Files, SharedKind::Links] {
            let first = client.shared(id, kind, None, 30).unwrap();
            notes.take(&format!("{id} {kind:?} {}", first.more), &first.messages);
            let Some(last) = first.messages.last() else { continue };
            let next = client.shared(id, kind, Some(&last.id), 30).unwrap();
            notes.take(&format!("{id} more {kind:?} {}", next.more), &next.messages);
        }
        notes.take(&format!("{id} pinned"), &client.pinned_messages(id).unwrap());
    }
    notes.take("saved", &client.saved_messages(None).unwrap());
    notes.take("later", &client.later_messages(None).unwrap());
    notes.take("found", &client.search("station", None, None, 200).unwrap().hits);
    notes.take("people", &client.profiles().unwrap());
    client.mark_read(&chats[0].id).unwrap();
    notes.take("chats, one of them read", &client.conversations().unwrap());
    notes.take("notifications", &client.take_notifications(50).unwrap());
}
