//! Calls end to end: real clients against a real server, with a stand-in for
//! the media server that only keeps track of rooms.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{extract::State, routing::post, Json, Router};
use messenger_core::{CallInfo, CallMedia, CallState, CallView, Client, EndReason, Error, PushTarget};
use messenger_server::{
    calls::CallsConfig,
    push::{Delivery, PushConfig},
};
use tempfile::TempDir;

mod line;
use line::Line;

const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;

/// The rooms that are open.
#[derive(Clone, Default)]
struct Rooms(Arc<Mutex<HashSet<String>>>);

type Json_ = Json<serde_json::Value>;

impl Rooms {
    async fn create(State(rooms): State<Rooms>, Json(body): Json_) -> Json_ {
        rooms.0.lock().unwrap().insert(body["name"].as_str().unwrap().into());
        Json(serde_json::json!({}))
    }

    async fn list(State(rooms): State<Rooms>, Json(body): Json_) -> Json_ {
        let open = rooms.0.lock().unwrap().contains(body["names"][0].as_str().unwrap());
        Json(if open { serde_json::json!({"rooms": [{}]}) } else { serde_json::json!({}) })
    }

    fn close_all(&self) {
        self.0.lock().unwrap().clear();
    }

    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

struct Net {
    url: String,
    dir: TempDir,
    rooms: Rooms,
    pushes: Arc<Mutex<Vec<Delivery>>>,
    _runtime: tokio::runtime::Runtime,
}

impl Net {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let rooms = Rooms::default();
        let listen = || runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let livekit = listen();
        let livekit_url = format!("ws://{}", livekit.local_addr().unwrap());
        let app = Router::new()
            .route("/twirp/livekit.RoomService/CreateRoom", post(Rooms::create))
            .route("/twirp/livekit.RoomService/ListRooms", post(Rooms::list))
            .with_state(rooms.clone());
        runtime.spawn(async move { axum::serve(livekit, app).await });
        let pushes = Arc::new(Mutex::new(Vec::new()));
        let log = pushes.clone();
        let config = messenger_server::Config {
            db_path: dir.path().join("server.db"),
            retention: Duration::from_secs(3600),
            push: PushConfig {
                min_gap: Duration::ZERO,
                recorder: Some(Arc::new(move |delivery| log.lock().unwrap().push(delivery))),
                ..PushConfig::default()
            },
            blobs: Default::default(),
            rate_limits: false,
            invite_only: false,
            calls: Some(CallsConfig { url: livekit_url, api_key: "key".into(), api_secret: "secret".into() }),
            operator: None,
            reports_to: None,
            apps: Default::default(),
        };
        let listener = listen();
        let url = format!("http://{}", listener.local_addr().unwrap());
        runtime.spawn(messenger_server::serve(listener, config, std::future::pending()));
        Self { url, dir, rooms, pushes, _runtime: runtime }
    }

    fn open(&self, name: &str) -> Client {
        Client::open(self.dir.path().join(name), &self.url).unwrap()
    }

    /// Signs up, with an app that takes calls.
    fn register(&self, name: &str) -> Client {
        let client = self.open(name);
        client.register(name).unwrap();
        client.set_calls_enabled(true).unwrap();
        client
    }

    /// Links another device to `existing`'s account.
    fn link(&self, existing: &Client, dir: &str) -> Client {
        let device = self.open(dir);
        let code = device.begin_link(dir).unwrap();
        existing.approve_link(&code, false).unwrap();
        assert!(device.finish_link().unwrap());
        device.set_calls_enabled(true).unwrap();
        device
    }

    /// Alice and bob with a 1:1 chat.
    fn pair(&self) -> (Client, Client, String) {
        let (alice, bob) = (self.register("alice"), self.register("bob"));
        let chat = alice.start_direct_chat("bob").unwrap();
        settle(&[&alice, &bob]);
        (alice, bob, chat)
    }

    /// Alice, bob and carol in a group.
    fn trio(&self) -> (Client, Client, Client, String) {
        let (alice, bob, carol) = (self.register("alice"), self.register("bob"), self.register("carol"));
        let chat = alice.create_group("Friends", &["bob".into(), "carol".into()], "").unwrap();
        settle(&[&alice, &bob, &carol]);
        (alice, bob, carol, chat)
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

fn skip(clients: &[&Client], ms: i64) {
    for client in clients {
        client.skip_time(ms);
    }
}

fn state(client: &Client, call: &str) -> CallState {
    client.call(call).unwrap().state
}

fn ended(client: &Client, call: &str) -> Option<EndReason> {
    let view = client.call(call).unwrap();
    assert_eq!(view.state, CallState::Ended, "{view:?}");
    assert!(view.media.is_none(), "no keys are left");
    view.end_reason
}

fn media(client: &Client, call: &str) -> CallMedia {
    client.call(call).unwrap().media.expect("media")
}

/// The only call a client knows of that isn't over.
fn only_call(client: &Client) -> CallView {
    let mut calls = client.calls().unwrap();
    assert_eq!(calls.len(), 1, "{calls:?}");
    calls.remove(0)
}

fn notes(client: &Client, chat: &str) -> Vec<String> {
    client.messages(chat, 500).unwrap().into_iter().filter(|m| m.system).map(|m| m.text).collect()
}

fn last_note(client: &Client, chat: &str) -> String {
    notes(client, chat).pop().unwrap_or_default()
}

/// What the last note in a chat leads to.
fn noted_call(client: &Client, chat: &str) -> CallInfo {
    let messages = client.messages(chat, 500).unwrap();
    let note = messages.into_iter().rev().find_map(|m| m.call).expect("a note about a call");
    client.call_info(&note).unwrap()
}

/// Everyone in `clients` is in the call, in one room, sees all the others by
/// name, and has the same key for each device.
fn assert_connected(clients: &[&Client], call: &str) {
    let all: Vec<CallMedia> = clients.iter().map(|c| media(c, call)).collect();
    let mut keys = HashSet::new();
    for (client, mine) in clients.iter().zip(&all) {
        assert_eq!(state(client, call), CallState::Active);
        assert_eq!((&mine.room, mine.key_index), (&all[0].room, all[0].key_index));
        assert_eq!(mine.others.len(), clients.len() - 1, "{mine:?}");
        assert_eq!(mine.me.key.len(), 32);
        assert!(keys.insert(mine.me.key.clone()), "each device has a key of its own");
        for theirs in all.iter().filter(|m| m.me.identity != mine.me.identity) {
            assert!(mine.others.contains(&theirs.me), "{:?} knows {:?}", mine.me, theirs.me);
        }
    }
    let codes: HashSet<_> = clients.iter().map(|c| c.call_check(call).unwrap().code).collect();
    assert_eq!(codes.len(), 1);
}

#[test]
fn a_call_is_answered_and_hung_up() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    assert!(alice.can_call(&chat).unwrap() && bob.can_call(&chat).unwrap());

    let call = alice.start_call(&chat, true).unwrap();
    assert_eq!(state(&alice, &call), CallState::Calling);
    let report = bob.sync(0).unwrap();
    assert_eq!(report.calls_changed, vec![call.clone()]);
    let ringing = only_call(&bob);
    assert_eq!((ringing.state, ringing.silent, ringing.video), (CallState::Ringing, false, true));
    assert_eq!((ringing.started_by.as_str(), ringing.outgoing), ("alice", false));
    assert_eq!(ringing.conversation_id, chat);
    // He can connect while it rings.
    assert!(ringing.media.is_some());
    // The call's group is no chat.
    assert_eq!(bob.conversations().unwrap().len(), 1);
    assert_eq!(alice.conversations().unwrap().len(), 1);

    bob.answer_call(&call).unwrap();
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &call);
    assert_eq!(alice.sync(0).unwrap().calls_changed, Vec::<String>::new(), "nothing new");

    skip(&[&alice, &bob], 12 * MINUTE);
    bob.end_call(&call).unwrap();
    settle(&[&alice, &bob]);
    for client in [&alice, &bob] {
        assert_eq!(ended(client, &call), Some(EndReason::HungUp));
        assert_eq!(last_note(client, &chat), "Video call · 12 min");
        assert!(client.calls().unwrap().is_empty());
        assert_eq!(client.conversation(&chat).unwrap().unread, 0);
        assert!(matches!(client.call_check(&call), Err(Error::InvalidInput(_))));
        assert_eq!(client.sync(0).unwrap().pending_outbox, 0);
        let info = noted_call(client, &chat);
        assert!(info.video && !info.is_group && info.people.is_empty());
        assert_eq!((info.started_by.as_str(), info.outgoing), ("alice", std::ptr::eq(client, &alice)));
        assert_eq!(info.end_reason, Some(EndReason::HungUp));
        let lasted = info.ended_at_ms.unwrap() - info.answered_at_ms.unwrap();
        assert!((12 * MINUTE..13 * MINUTE).contains(&lasted), "{lasted}");
    }
    // And again.
    let again = bob.start_call(&chat, false).unwrap();
    alice.sync(0).unwrap();
    alice.answer_call(&again).unwrap();
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &again);
}

#[test]
fn calls_need_an_app_that_takes_them() {
    let net = Net::new();
    let alice = net.register("alice");
    let bob = net.open("bob");
    bob.register("bob").unwrap();
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    assert!(!alice.can_call(&chat).unwrap());
    assert!(matches!(alice.start_call(&chat, false), Err(Error::InvalidInput(_))));
    assert_eq!(net.rooms.count(), 0);
    // He updates.
    bob.set_calls_enabled(true).unwrap();
    settle(&[&alice, &bob]);
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    assert_eq!(state(&bob, &call), CallState::Ringing);
}

#[test]
fn a_call_rings_phones_and_a_missed_one_wakes_them() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    bob.set_push_target(PushTarget::Apns { token: vec![1; 32], sandbox: true }).unwrap();
    bob.set_push_target(PushTarget::ApnsVoip { token: vec![2; 32], sandbox: true }).unwrap();
    settle(&[&alice, &bob]);
    let pushed = || {
        std::thread::sleep(Duration::from_millis(600));
        std::mem::take(&mut *net.pushes.lock().unwrap())
    };
    pushed();
    let call = alice.start_call(&chat, false).unwrap();
    assert_eq!(pushed(), vec![Delivery { username: "bob".into(), kind: "apns_voip", ring: true }]);
    alice.end_call(&call).unwrap();
    assert_eq!(pushed(), vec![Delivery { username: "bob".into(), kind: "apns", ring: false }]);
}

/// A call in a chat where some can't take it, from someone with two phones:
/// it rings only those it's for.
#[test]
fn a_call_rings_nobody_it_is_not_for() {
    let net = Net::new();
    let (alice, bob) = (net.register("alice"), net.register("bob"));
    let dave = net.open("dave");
    dave.register("dave").unwrap(); // an app from before calls
    let spare = net.link(&alice, "alice-spare");
    let everyone = [&alice, &bob, &dave, &spare];
    let chat = alice.create_group("Friends", &["bob".into(), "dave".into()], "").unwrap();
    settle(&everyone);
    for (client, byte) in everyone.iter().zip(1..) {
        client.set_push_target(PushTarget::Apns { token: vec![byte; 32], sandbox: true }).unwrap();
    }
    settle(&everyone);
    settle(&everyone);
    std::thread::sleep(Duration::from_millis(600));
    net.pushes.lock().unwrap().clear();
    alice.start_call(&chat, false).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    let rung = std::mem::take(&mut *net.pushes.lock().unwrap());
    assert_eq!(rung, vec![Delivery { username: "bob".into(), kind: "apns", ring: true }]);
}

/// Someone in a chat passes the chat itself off as a call: whatever becomes
/// of that "call", the chat is untouched.
#[test]
fn a_forged_call_cannot_harm_a_chat() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let group = alice.create_group("Both", &["bob".into()], "").unwrap();
    settle(&[&alice, &bob]);
    for id in [&chat, &group] {
        bob.send_text(id, "still here", None).unwrap();
    }
    settle(&[&alice, &bob]);
    let intact = |when: &str| {
        for id in [&chat, &group] {
            let texts: Vec<_> = bob.messages(id, 50).unwrap().into_iter().filter(|m| !m.system).collect();
            assert_eq!(texts.len(), 1, "{when}: the chat's messages");
            let codes = [&alice, &bob].map(|c| c.chat_check(id).unwrap().code);
            assert_eq!(codes[0], codes[1], "{when}: the chat's keys");
        }
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    intact("before");
    for sent_at in [0, now] {
        for (within, posing) in [(&chat, &chat), (&group, &group), (&chat, &group), (&group, &chat)] {
            alice.forge_call_offer(within, posing, sent_at).unwrap();
            bob.sync(0).unwrap();
            intact("offered");
            skip(&[&bob], MINUTE);
            bob.sync(0).unwrap();
            intact("rung out");
        }
    }
    assert!(bob.calls().unwrap().is_empty());
    // And they still work, both ways.
    for id in [&chat, &group] {
        alice.send_text(id, "good", None).unwrap();
        settle(&[&alice, &bob]);
        assert_eq!(bob.messages(id, 50).unwrap().last().unwrap().text, "good");
    }
}

#[test]
fn nobody_answers() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    // It rings for 45 s. The clocks keep going between the skips, so leave a
    // slow machine a few seconds.
    skip(&[&alice, &bob], 40 * SECOND);
    settle(&[&alice, &bob]);
    assert_eq!((state(&alice, &call), state(&bob, &call)), (CallState::Calling, CallState::Ringing));
    skip(&[&alice, &bob], 6 * SECOND);
    settle(&[&alice, &bob]);
    assert_eq!(ended(&alice, &call), Some(EndReason::NoAnswer));
    assert_eq!(ended(&bob, &call), Some(EndReason::Missed));
    assert_eq!(last_note(&alice, &chat), "Call · no answer");
    assert_eq!(last_note(&bob, &chat), "Missed call");
    assert_eq!(bob.conversation(&chat).unwrap().unread, 1);
    assert_eq!(alice.conversation(&chat).unwrap().unread, 0);

    // The caller's app dies: the phone it rings stops by itself.
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    skip(&[&bob], 51 * SECOND);
    bob.sync(0).unwrap();
    assert_eq!(ended(&bob, &call), Some(EndReason::Missed));
    assert!(matches!(bob.answer_call(&call), Err(Error::InvalidInput(_))));
}

#[test]
fn a_call_that_comes_late_never_rings() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    // Off the whole time.
    let call = alice.start_call(&chat, true).unwrap();
    alice.end_call(&call).unwrap();
    let report = bob.sync(0).unwrap();
    assert_eq!(report.calls_changed, vec![call.clone()]);
    assert_eq!(ended(&bob, &call), Some(EndReason::Missed));
    assert_eq!(last_note(&bob, &chat), "Missed video call");

    // The caller's app died, so nothing says it's over but the closed room.
    let call = alice.start_call(&chat, false).unwrap();
    net.rooms.close_all();
    bob.sync(0).unwrap();
    assert_eq!(ended(&bob, &call), Some(EndReason::Missed));
}

#[test]
fn declined_and_busy() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    bob.decline_call(&call).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(ended(&alice, &call), Some(EndReason::Declined));
    assert_eq!(ended(&bob, &call), Some(EndReason::Declined));
    assert_eq!(last_note(&alice, &chat), "Call declined");
    assert_eq!(last_note(&bob, &chat), "You declined a call");

    let carol = net.register("carol");
    let with_carol = carol.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob, &carol]);
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    bob.answer_call(&call).unwrap();
    settle(&[&alice, &bob]);
    let other = carol.start_call(&with_carol, false).unwrap();
    settle(&[&bob, &carol]);
    assert_eq!(ended(&carol, &other), Some(EndReason::Busy));
    assert_eq!(ended(&bob, &other), Some(EndReason::Missed));
    assert_eq!(last_note(&bob, &with_carol), "Missed call");
    // He can't start one either, and the one he's on isn't disturbed.
    assert!(matches!(bob.start_call(&with_carol, false), Err(Error::InvalidInput(_))));
    assert_connected(&[&alice, &bob], &call);
}

#[test]
fn every_device_rings_and_one_answers() {
    let net = Net::new();
    let (alice, phone, chat) = net.pair();
    let mac = net.link(&phone, "bob-mac");
    let ipad = net.link(&alice, "alice-ipad");
    settle(&[&phone, &alice, &mac, &ipad]);

    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&phone, &mac, &ipad]);
    assert_eq!((state(&phone, &call), state(&mac, &call)), (CallState::Ringing, CallState::Ringing));
    assert_eq!(state(&ipad, &call), CallState::Elsewhere);
    let before = media(&mac, &call);

    phone.answer_call(&call).unwrap();
    settle(&[&alice, &phone, &mac, &ipad]);
    assert_eq!(state(&mac, &call), CallState::Elsewhere);
    assert!(mac.call(&call).unwrap().media.is_none());
    assert_connected(&[&alice, &phone], &call);
    // The Mac had keys while it rang; they're no good any more.
    let now = media(&alice, &call);
    assert_ne!(before.key_index, now.key_index);
    assert!(before.others.iter().all(|p| p.key != now.me.key));
    assert!(matches!(mac.answer_call(&call), Err(Error::InvalidInput(_))));
    assert!(matches!(mac.start_call(&chat, false), Err(Error::InvalidInput(_))));

    alice.end_call(&call).unwrap();
    settle(&[&alice, &phone, &mac, &ipad]);
    for client in [&alice, &phone, &mac, &ipad] {
        assert_eq!(ended(client, &call), Some(EndReason::HungUp));
        assert_eq!(last_note(client, &chat), "Call · under a minute");
    }

    // Declining on one stops the other.
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&phone, &mac]);
    mac.decline_call(&call).unwrap();
    settle(&[&alice, &phone, &mac, &ipad]);
    for client in [&alice, &phone, &mac, &ipad] {
        assert_eq!(ended(client, &call), Some(EndReason::Declined));
    }
}

/// Both apps in a call crash, so nothing says it ended: the other devices
/// find out from its room.
#[test]
fn a_call_elsewhere_that_broke_off_is_forgotten() {
    let net = Net::new();
    let (alice, phone, chat) = net.pair();
    let mac = net.link(&phone, "bob-mac");
    settle(&[&phone, &alice, &mac]);
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&phone, &mac]);
    phone.answer_call(&call).unwrap();
    settle(&[&alice, &phone, &mac]);
    assert!(matches!(mac.start_call(&chat, false), Err(Error::InvalidInput(_))), "it's still going");
    net.rooms.close_all();
    let next = mac.start_call(&chat, false).unwrap();
    assert_eq!(ended(&mac, &call), Some(EndReason::HungUp));
    assert_eq!(state(&mac, &next), CallState::Calling);
}

#[test]
fn two_devices_answer_at_once() {
    let net = Net::new();
    let (alice, phone, chat) = net.pair();
    let mac = net.link(&phone, "bob-mac");
    settle(&[&phone, &alice, &mac]);
    let call = alice.start_call(&chat, false).unwrap();
    phone.sync(0).unwrap();
    mac.sync(0).unwrap();
    std::thread::scope(|s| {
        s.spawn(|| phone.answer_call(&call).unwrap());
        s.spawn(|| mac.answer_call(&call).unwrap());
    });
    settle(&[&alice, &phone, &mac]);
    let (on_it, off) = if state(&phone, &call) == CallState::Active { (&phone, &mac) } else { (&mac, &phone) };
    assert_eq!(state(off, &call), CallState::Elsewhere);
    assert_connected(&[&alice, on_it], &call);
}

#[test]
fn both_call_at_once() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let (a, b) = std::thread::scope(|s| {
        let a = s.spawn(|| alice.start_call(&chat, false).unwrap());
        let b = s.spawn(|| bob.start_call(&chat, false).unwrap());
        (a.join().unwrap(), b.join().unwrap())
    });
    settle(&[&alice, &bob]);
    let kept = (&a).min(&b);
    assert_connected(&[&alice, &bob], kept);
    assert_eq!(only_call(&alice).id, *kept);
    if a != b {
        let dropped = (&a).max(&b);
        assert_eq!(ended(&alice, dropped), Some(EndReason::Replaced));
        assert_eq!(ended(&bob, dropped), Some(EndReason::Replaced));
        // Nobody missed anything.
        assert!(!notes(&alice, &chat).iter().chain(&notes(&bob, &chat)).any(|n| n.contains("issed")));
    }
}

/// An app shows a call before it's put through, which takes some trips to the
/// server.
#[test]
fn a_call_is_begun_before_it_is_put_through() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let call = alice.begin_call(&chat, false).unwrap();
    let begun = only_call(&alice);
    assert_eq!((begun.id.as_str(), begun.state, begun.outgoing), (call.as_str(), CallState::Calling, true));
    assert!(begun.media.is_none());
    // A second tap is the same call.
    assert_eq!(alice.begin_call(&chat, true).unwrap(), call);
    // Syncing leaves it alone: there's no room to ask about, and no hurry.
    assert_eq!(alice.sync(0).unwrap().calls_changed, vec![call.clone()]);
    let waited = std::time::Instant::now();
    alice.sync(1000).unwrap();
    assert!(waited.elapsed() >= Duration::from_millis(900), "waits as long as it's told to");
    assert_eq!(net.rooms.count(), 0);
    bob.sync(0).unwrap();
    assert!(bob.calls().unwrap().is_empty());

    // What's done to it meanwhile stays: her camera goes on, so it's a video call.
    alice.set_call_sending(&call, true, true).unwrap();
    assert_eq!(alice.place_call(&call).unwrap(), call);
    assert_eq!(state(&alice, &call), CallState::Calling);
    bob.sync(0).unwrap();
    assert_eq!((state(&bob, &call), only_call(&bob).video), (CallState::Ringing, true));
    bob.answer_call(&call).unwrap();
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &call);
    assert_eq!(sending(&bob, &call), vec![is_sending("alice", true, true)]);
    // Once more changes nothing.
    assert_eq!(alice.place_call(&call).unwrap(), call);
    assert_connected(&[&alice, &bob], &call);
}

#[test]
fn a_call_ended_before_it_is_put_through_leaves_no_trace() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let before = (notes(&alice, &chat), notes(&bob, &chat));
    let call = alice.begin_call(&chat, true).unwrap();
    alice.end_call(&call).unwrap();
    assert_eq!(ended(&alice, &call), Some(EndReason::HungUp));
    assert_eq!(alice.place_call(&call).unwrap(), call, "it was on its way");
    settle(&[&alice, &bob]);
    // Nor does one the app didn't live to put through.
    let next = alice.begin_call(&chat, true).unwrap();
    alice.end_interrupted_calls().unwrap();
    assert_eq!(ended(&alice, &next), Some(EndReason::HungUp));
    settle(&[&alice, &bob]);
    assert!(bob.call(&call).is_err() && bob.call(&next).is_err());
    assert_eq!((notes(&alice, &chat), notes(&bob, &chat)), before);
    assert_eq!(net.rooms.count(), 0);
    assert_eq!(alice.sync(0).unwrap().pending_outbox, 0);
}

/// Hanging up while the server is being asked, over and over: whichever comes
/// first, both see the same.
#[test]
fn hanging_up_while_a_call_is_put_through() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    for wait in [0, 2, 5, 10, 20, 40, 80] {
        let call = alice.begin_call(&chat, false).unwrap();
        std::thread::scope(|s| {
            s.spawn(|| alice.place_call(&call).unwrap());
            std::thread::sleep(Duration::from_millis(wait));
            alice.end_call(&call).unwrap();
        });
        settle(&[&alice, &bob]);
        ended(&alice, &call);
        assert!(bob.calls().unwrap().is_empty(), "nothing rings on");
        assert_eq!(alice.sync(0).unwrap().pending_outbox, 0);
    }
}

#[test]
fn a_call_that_cannot_be_put_through() {
    let net = Net::new();
    let line = Line::to(&net.url);
    let alice = Client::open(net.dir.path().join("alice"), &line.url).unwrap();
    alice.register("alice").unwrap();
    alice.set_calls_enabled(true).unwrap();
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    settle(&[&alice, &bob]);
    let before = (notes(&alice, &chat), notes(&bob, &chat));

    line.cut();
    let call = alice.begin_call(&chat, false).unwrap();
    assert_eq!(state(&alice, &call), CallState::Calling);
    let failed = alice.place_call(&call);
    assert!(matches!(failed, Err(Error::Network(_))), "{failed:?}");
    assert_eq!(ended(&alice, &call), Some(EndReason::Failed));
    // We hung up on this one, so it's nobody's trouble.
    let next = alice.begin_call(&chat, false).unwrap();
    alice.end_call(&next).unwrap();
    assert_eq!(alice.place_call(&next).unwrap(), next);

    line.mend();
    settle(&[&alice, &bob]);
    assert!(bob.calls().unwrap().is_empty());
    assert_eq!((notes(&alice, &chat), notes(&bob, &chat)), before);
    // The kept connections are all gone, and nobody notices.
    let call = alice.begin_call(&chat, false).unwrap();
    line.cut();
    line.mend();
    assert_eq!(alice.place_call(&call).unwrap(), call);
    bob.sync(0).unwrap();
    assert_eq!(state(&bob, &call), CallState::Ringing);
}

/// A call we only began gives way to theirs, whichever has the smaller id.
#[test]
fn theirs_comes_in_while_ours_is_begun() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    for _ in 0..4 {
        let ours = alice.begin_call(&chat, false).unwrap();
        let theirs = bob.start_call(&chat, false).unwrap();
        assert_eq!(alice.place_call(&ours).unwrap(), theirs);
        settle(&[&alice, &bob]);
        assert_eq!(ended(&alice, &ours), Some(EndReason::Replaced));
        assert_connected(&[&alice, &bob], &theirs);
        assert!(bob.call(&ours).is_err());
        alice.end_call(&theirs).unwrap();
        settle(&[&alice, &bob]);
    }
}

#[test]
fn a_group_call_is_begun_before_it_is_put_through() {
    let net = Net::new();
    let (alice, bob, carol, chat) = net.trio();
    let call = alice.begin_call(&chat, true).unwrap();
    assert_eq!(state(&alice, &call), CallState::Calling);
    assert!(notes(&alice, &chat).iter().all(|n| !n.contains("call")));
    assert_eq!(alice.place_call(&call).unwrap(), call);
    assert_eq!(state(&alice, &call), CallState::Active);
    assert_eq!(last_note(&alice, &chat), "You started a video call");
    settle(&[&alice, &bob, &carol]);
    bob.answer_call(&call).unwrap();
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &call);
    // Carol taps on "call" and is in the one that's going.
    carol.decline_call(&call).unwrap();
    assert_eq!(carol.begin_call(&chat, false).unwrap(), call);
    assert_eq!(state(&carol, &call), CallState::Joining);
    assert_eq!(carol.place_call(&call).unwrap(), call);
    settle(&[&alice, &bob, &carol]);
    assert_connected(&[&alice, &bob, &carol], &call);
    for client in [&alice, &bob, &carol] {
        client.end_call(&call).unwrap();
        settle(&[&alice, &bob, &carol]);
    }

    // Bob's comes in while alice's is only begun: she's in his.
    let ours = alice.begin_call(&chat, false).unwrap();
    let theirs = bob.start_call(&chat, false).unwrap();
    assert_eq!(alice.place_call(&ours).unwrap(), theirs);
    settle(&[&alice, &bob, &carol]);
    assert_eq!(ended(&alice, &ours), Some(EndReason::Replaced));
    assert_connected(&[&alice, &bob], &theirs);
}

/// An app that sends by itself shows what's done to a call without waiting.
#[test]
fn what_is_done_to_a_call_shows_before_it_is_sent() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    alice.leave_sending(true);
    bob.leave_sending(true);
    let call = alice.begin_call(&chat, false).unwrap();
    alice.place_call(&call).unwrap();
    assert!(alice.call(&call).unwrap().media.is_some(), "she's in the room");
    bob.sync(0).unwrap();
    bob.answer_call(&call).unwrap();
    assert_eq!(state(&bob, &call), CallState::Active);
    alice.sync(0).unwrap();
    assert_eq!(state(&alice, &call), CallState::Calling, "she can't know yet");
    bob.catch_up();
    alice.sync(0).unwrap();
    assert_eq!(state(&alice, &call), CallState::Active);
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &call);
    alice.end_call(&call).unwrap();
    assert_eq!(ended(&alice, &call), Some(EndReason::HungUp));
    bob.sync(0).unwrap();
    assert_eq!(state(&bob, &call), CallState::Active);
    alice.catch_up();
    bob.sync(0).unwrap();
    assert_eq!(ended(&bob, &call), Some(EndReason::HungUp));
}

/// It rings as soon as it's known, and only then does this device go into the
/// call's room, which takes a trip to the server.
#[test]
fn a_call_rings_before_we_are_in_its_room() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    bob.leave_sending(true);
    let call = alice.start_call(&chat, false).unwrap();
    assert_eq!(bob.sync(0).unwrap().calls_changed, [call.as_str()]);
    assert_eq!(state(&bob, &call), CallState::Ringing);
    assert!(bob.call(&call).unwrap().media.is_none());
    assert_eq!(bob.sync(25_000).unwrap().calls_changed, [call.as_str()]);
    assert!(bob.call(&call).unwrap().media.is_some());

    // Keys change during a call, and what that takes is sent by the sync.
    bob.answer_call(&call).unwrap();
    bob.catch_up();
    settle(&[&alice, &bob]);
    let before = media(&bob, &call).key_index;
    skip(&[&alice, &bob], 11 * MINUTE);
    for _ in 0..3 {
        bob.sync(0).unwrap();
        alice.sync(0).unwrap();
    }
    assert_ne!(media(&bob, &call).key_index, before);
    assert_connected(&[&alice, &bob], &call);
}

/// Two apps that send by themselves call each other at the same moment, and
/// end up in one call.
#[test]
fn calls_that_cross_while_apps_send_by_themselves() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    for client in [&alice, &bob] {
        client.leave_sending(true);
    }
    for _ in 0..4 {
        let calls = [&alice, &bob].map(|client| client.begin_call(&chat, false).unwrap());
        std::thread::scope(|s| {
            s.spawn(|| alice.place_call(&calls[0]).unwrap());
            s.spawn(|| bob.place_call(&calls[1]).unwrap());
        });
        for _ in 0..4 {
            for client in [&alice, &bob] {
                client.sync(0).unwrap();
                while client.send_queued().unwrap() {}
            }
        }
        let call = only_call(&alice).id;
        assert!(calls.contains(&call));
        assert_connected(&[&alice, &bob], &call);
        alice.end_call(&call).unwrap();
        alice.catch_up();
        bob.sync(0).unwrap();
        assert!(alice.calls().unwrap().is_empty() && bob.calls().unwrap().is_empty());
    }
}

/// A new name is on its way to every chat: a call doesn't wait for that.
#[test]
fn a_call_goes_out_before_anything_else() {
    let net = Net::new();
    let line = Line::to(&net.url);
    let alice = Client::open(net.dir.path().join("alice"), &line.url).unwrap();
    alice.register("alice").unwrap();
    alice.set_calls_enabled(true).unwrap();
    let bob = net.register("bob");
    let chat = alice.start_direct_chat("bob").unwrap();
    for n in 0..20 {
        alice.create_group(&format!("Group {n}"), &["bob".into()], "").unwrap();
    }
    settle(&[&alice, &bob]);
    alice.leave_sending(true);
    alice.set_about("Alice Rao", "", "").unwrap();
    alice.send_text(&chat, "call me", None).unwrap();
    let call = alice.begin_call(&chat, false).unwrap();
    let before = line.asked();
    alice.place_call(&call).unwrap();
    // Who bob is, his key packages, a room, what's new, the offer, the message
    // before it, and into the room.
    let asked = line.asked() - before;
    assert!(asked <= 7, "{asked} requests");
    bob.sync(0).unwrap();
    assert_eq!(state(&bob, &call), CallState::Ringing);
}

#[test]
fn muted_blocked_and_locked_out() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    bob.mute_conversation(&chat, Some(i64::MAX)).unwrap();
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    assert!(bob.call(&call).unwrap().silent);
    alice.end_call(&call).unwrap();
    bob.sync(0).unwrap();
    assert_eq!(last_note(&bob, &chat), "Missed call");

    bob.set_blocked("alice", true).unwrap();
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    assert!(bob.call(&call).is_err(), "he's told nothing");
    assert!(bob.start_call(&chat, false).is_err());
}

/// Someone in the chat who isn't in the call has none of its keys; and those
/// who leave have none of the new ones.
#[test]
fn a_group_call_comes_and_goes() {
    let net = Net::new();
    let (alice, bob, carol, chat) = net.trio();
    let call = alice.start_call(&chat, true).unwrap();
    assert_eq!(state(&alice, &call), CallState::Active);
    settle(&[&bob, &carol]);
    assert_eq!((state(&bob, &call), state(&carol, &call)), (CallState::Ringing, CallState::Ringing));
    assert_eq!(last_note(&bob, &chat), "alice started a video call");
    assert_eq!(last_note(&alice, &chat), "You started a video call");

    bob.answer_call(&call).unwrap();
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &call);
    carol.decline_call(&call).unwrap();
    assert_eq!(state(&carol, &call), CallState::Open);
    assert!(carol.call(&call).unwrap().media.is_none());

    // She changes her mind.
    carol.join_call(&call).unwrap();
    assert_eq!(state(&carol, &call), CallState::Joining);
    settle(&[&alice, &bob, &carol]);
    assert_connected(&[&alice, &bob, &carol], &call);

    // Bob leaves: new keys, which he doesn't have.
    let before = media(&bob, &call);
    bob.end_call(&call).unwrap();
    assert!(bob.call(&call).unwrap().media.is_none());
    settle(&[&alice, &bob, &carol]);
    assert_eq!(state(&bob, &call), CallState::Open);
    assert_connected(&[&alice, &carol], &call);
    let after = media(&alice, &call);
    assert_ne!(before.key_index, after.key_index);
    assert!(before.others.iter().all(|p| p.key != after.me.key && p.key != after.others[0].key));
    // And comes back.
    bob.join_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_connected(&[&alice, &bob, &carol], &call);

    // The starter leaving doesn't end it; the last one does.
    alice.end_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_connected(&[&bob, &carol], &call);
    bob.end_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    skip(&[&alice, &bob, &carol], 3 * MINUTE);
    carol.end_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    for client in [&alice, &bob, &carol] {
        assert_eq!(ended(client, &call), Some(EndReason::HungUp));
        assert_eq!(last_note(client, &chat), "Video call ended · 3 min");
        let info = noted_call(client, &chat);
        let people: Vec<_> = info.people.iter().map(|p| p.username.as_str()).collect();
        assert_eq!(people, ["alice", "bob", "carol"]);
        assert!(info.is_group && info.ended_at_ms.is_some());
        // Nothing is left of it once its notes are gone.
        client.clear_conversation(&chat).unwrap();
        assert!(client.call_info(&call).is_err());
        assert_eq!(client.sync(0).unwrap().pending_outbox, 0);
    }
}

/// The last two hang up at the same moment: neither waits for the other to
/// take them out.
#[test]
fn the_last_two_leave_together() {
    let net = Net::new();
    let (alice, bob, carol, chat) = net.trio();
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&bob, &carol]);
    bob.join_call(&call).unwrap();
    settle(&[&alice, &bob]);
    std::thread::scope(|s| {
        s.spawn(|| alice.end_call(&call).unwrap());
        s.spawn(|| bob.end_call(&call).unwrap());
    });
    settle(&[&alice, &bob, &carol]);
    // However it fell out, nobody is in it, and it goes with its room.
    net.rooms.close_all();
    skip(&[&alice, &bob, &carol], 61 * SECOND);
    settle(&[&alice, &bob, &carol]);
    for client in [&alice, &bob, &carol] {
        assert_eq!(ended(client, &call), Some(EndReason::HungUp));
        assert_eq!(client.sync(0).unwrap().pending_outbox, 0);
    }
}

#[test]
fn two_people_join_at_once() {
    let net = Net::new();
    let (alice, bob, carol, chat) = net.trio();
    let dave = net.register("dave");
    alice.add_members(&chat, &["dave".into()]).unwrap();
    settle(&[&alice, &bob, &carol, &dave]);
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&bob, &carol, &dave]);
    bob.join_call(&call).unwrap();
    settle(&[&alice, &bob]);
    std::thread::scope(|s| {
        s.spawn(|| carol.join_call(&call).unwrap());
        s.spawn(|| dave.join_call(&call).unwrap());
    });
    // Alice, whose job it is, isn't there: bob does it when his turn comes.
    settle(&[&bob, &carol, &dave]);
    assert_eq!(state(&carol, &call), CallState::Joining);
    skip(&[&bob, &carol, &dave], 4 * SECOND);
    settle(&[&bob, &carol, &dave]);
    for client in [&carol, &dave] {
        assert_eq!(state(client, &call), CallState::Active);
    }
    settle(&[&alice, &bob, &carol, &dave]);
    assert_connected(&[&alice, &bob, &carol, &dave], &call);
}

#[test]
fn keys_change_every_ten_minutes() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    bob.answer_call(&call).unwrap();
    settle(&[&alice, &bob]);
    let mut seen = HashSet::from([media(&alice, &call).me.key]);
    for _ in 0..3 {
        skip(&[&alice, &bob], 9 * MINUTE);
        settle(&[&alice, &bob]);
        assert!(!seen.insert(media(&alice, &call).me.key), "not yet");
        let index = media(&alice, &call).key_index;
        skip(&[&alice, &bob], MINUTE + SECOND);
        settle(&[&alice, &bob]);
        assert_connected(&[&alice, &bob], &call);
        assert!(seen.insert(media(&alice, &call).me.key));
        assert_eq!(media(&alice, &call).key_index, index + 1, "once, not once each");
    }
}

#[test]
fn a_device_that_drops_out_is_taken_out() {
    let net = Net::new();
    let (alice, bob, carol, chat) = net.trio();
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&bob, &carol]);
    bob.join_call(&call).unwrap();
    carol.join_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_connected(&[&alice, &bob, &carol], &call);
    let carols = media(&carol, &call).me.identity;

    // A short gap is nothing.
    alice.set_call_person_present(&call, &carols, false).unwrap();
    skip(&[&alice, &bob], 20 * SECOND);
    alice.set_call_person_present(&call, &carols, true).unwrap();
    skip(&[&alice, &bob], 20 * SECOND);
    settle(&[&alice, &bob]);
    assert_eq!(media(&alice, &call).others.len(), 2);

    for client in [&alice, &bob] {
        client.set_call_person_present(&call, &carols, false).unwrap();
    }
    skip(&[&alice, &bob], 31 * SECOND);
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &call);
    // She finds herself out, and can come back.
    settle(&[&carol]);
    assert_eq!(state(&carol, &call), CallState::Open);
    carol.join_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_connected(&[&alice, &bob, &carol], &call);

    // Taken out of the chat, she's out of the call too.
    alice.remove_member(&chat, "carol").unwrap();
    settle(&[&alice, &bob, &carol]);
    skip(&[&alice, &bob, &carol], 4 * SECOND);
    settle(&[&alice, &bob, &carol]);
    assert_connected(&[&alice, &bob], &call);
    assert_eq!(ended(&carol, &call), Some(EndReason::Failed));
}

#[test]
fn a_one_to_one_call_ends_when_the_other_drops_out() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    bob.answer_call(&call).unwrap();
    settle(&[&alice, &bob]);
    let bobs = media(&bob, &call).me.identity;
    alice.set_call_person_present(&call, &bobs, false).unwrap();
    skip(&[&alice], 31 * SECOND);
    alice.sync(0).unwrap();
    assert_eq!(ended(&alice, &call), Some(EndReason::HungUp));
    // His app starts again.
    drop(bob);
    let bob = net.open("bob");
    bob.end_interrupted_calls().unwrap();
    bob.sync(0).unwrap();
    assert_eq!(ended(&bob, &call), Some(EndReason::HungUp));
}

#[test]
fn a_call_moves_when_its_room_closes() {
    let net = Net::new();
    let (alice, bob, carol, chat) = net.trio();
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&bob, &carol]);
    bob.join_call(&call).unwrap();
    carol.decline_call(&call).unwrap();
    settle(&[&alice, &bob]);
    let before = media(&alice, &call);

    // Only a dropped connection: back into the same room, under a new name.
    bob.call_room_lost(&call).unwrap();
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &call);
    assert_eq!(media(&bob, &call).room, before.room);

    net.rooms.close_all();
    for client in [&bob, &alice] {
        client.call_room_lost(&call).unwrap();
    }
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &call);
    let after = media(&alice, &call);
    assert_ne!(before.room, after.room);
    assert_eq!(before.key_index, after.key_index, "the group and its keys stay");
    assert_ne!(before.me.key, after.me.key, "but each room has keys of its own");
    assert_eq!(net.rooms.count(), 1, "one of them opened it");
    // Carol can still find it.
    carol.sync(0).unwrap();
    carol.join_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_connected(&[&alice, &bob, &carol], &call);
}

#[test]
fn a_call_nobody_ended_goes_away() {
    let net = Net::new();
    let (alice, bob, carol, chat) = net.trio();
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&bob, &carol]);
    skip(&[&bob, &carol], 51 * SECOND);
    settle(&[&bob, &carol]);
    assert_eq!(state(&bob, &call), CallState::Open, "it stops ringing, and can still be joined");
    drop(alice);
    net.rooms.close_all();
    skip(&[&bob, &carol], 61 * SECOND);
    settle(&[&bob]);
    assert_eq!(ended(&bob, &call), Some(EndReason::HungUp));
    // Carol hasn't noticed; calling finds out and starts a new one.
    let next = carol.start_call(&chat, false).unwrap();
    assert_ne!(next, call);
    settle(&[&bob, &carol]);
    assert_eq!(state(&bob, &next), CallState::Ringing);
}

#[test]
fn a_blocked_person_in_a_group_call_is_not_heard() {
    let net = Net::new();
    let (alice, bob, carol, chat) = net.trio();
    carol.set_blocked("alice", true).unwrap();
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&bob, &carol]);
    assert_eq!(state(&carol, &call), CallState::Open, "doesn't ring");
    bob.join_call(&call).unwrap();
    settle(&[&alice, &bob]);
    // Alice brings her in all the same.
    carol.join_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    let others = media(&carol, &call).others;
    let alices = others.iter().find(|p| p.username == "alice").unwrap();
    assert!(alices.blocked && alices.key.is_empty());
    let bobs = others.iter().find(|p| p.username == "bob").unwrap();
    assert!(!bobs.blocked && bobs.key.len() == 32);
}

/// What `client` knows the others in a call are sending: who, whether they're
/// muted, and whether their camera is on.
fn sending(client: &Client, call: &str) -> Vec<(String, bool, bool)> {
    let mut all: Vec<_> = media(client, call).others.into_iter().map(|p| (p.username, p.muted, p.camera)).collect();
    all.sort();
    all
}

fn is_sending(name: &str, muted: bool, camera: bool) -> (String, bool, bool) {
    (name.to_string(), muted, camera)
}

/// A camera that goes on makes a call a video call, for every device of
/// everyone, and it can go off again.
#[test]
fn an_audio_call_turns_to_video_and_back() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let tablet = net.link(&bob, "bob-tablet");
    settle(&[&alice, &bob, &tablet]);
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&bob, &tablet]);
    bob.answer_call(&call).unwrap();
    settle(&[&alice, &bob, &tablet]);
    assert_eq!(sending(&bob, &call), [is_sending("alice", false, false)]);
    assert!(!alice.call(&call).unwrap().video && !bob.call(&call).unwrap().video);

    alice.set_call_sending(&call, false, true).unwrap();
    assert_eq!(bob.sync(0).unwrap().calls_changed, vec![call.clone()]);
    assert_eq!(sending(&bob, &call), [is_sending("alice", false, true)]);
    assert!(alice.call(&call).unwrap().video && bob.call(&call).unwrap().video);
    let keys = media(&bob, &call).key_index;

    // Bob turns his on, and Alice hers off, muted: only that changes.
    bob.set_call_sending(&call, false, true).unwrap();
    alice.set_call_sending(&call, true, false).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(sending(&alice, &call), [is_sending("bob", false, true)]);
    assert_eq!(sending(&bob, &call), [is_sending("alice", true, false)]);
    assert_connected(&[&alice, &bob], &call);
    assert_eq!(media(&bob, &call).key_index, keys, "the keys stay");
    // Saying the same again says nothing.
    alice.set_call_sending(&call, true, false).unwrap();
    assert!(bob.sync(0).unwrap().calls_changed.is_empty());

    bob.set_call_sending(&call, false, false).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(sending(&alice, &call), [is_sending("bob", false, false)]);
    skip(&[&alice, &bob, &tablet], 5 * MINUTE);
    settle(&[&alice, &bob, &tablet]);
    alice.end_call(&call).unwrap();
    settle(&[&alice, &bob, &tablet]);
    for client in [&alice, &bob, &tablet] {
        assert_eq!(ended(client, &call), Some(EndReason::HungUp));
        assert_eq!(last_note(client, &chat), "Video call · 5 min", "the tablet saw no camera, but is told");
    }
    assert!(matches!(alice.set_call_sending(&call, false, true), Err(Error::InvalidInput(_))), "it's over");
}

/// A camera turned on while it still rings shows on the phones that ring.
#[test]
fn a_camera_goes_on_while_it_rings() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    alice.set_call_sending(&call, false, true).unwrap();
    settle(&[&alice, &bob]);
    let ringing = only_call(&bob);
    assert_eq!((ringing.state, ringing.video), (CallState::Ringing, true));
    assert_eq!(sending(&bob, &call), [is_sending("alice", false, true)]);
    skip(&[&alice, &bob], 46 * SECOND);
    settle(&[&alice, &bob]);
    assert_eq!(last_note(&bob, &chat), "Missed video call");
    assert_eq!(last_note(&alice, &chat), "Video call · no answer");
}

/// In a group's call, someone who joins late sees who's muted and whose
/// camera is on; and whoever comes back starts afresh.
#[test]
fn who_is_muted_is_known_to_those_who_join_later() {
    let net = Net::new();
    let (alice, bob, carol, chat) = net.trio();
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&bob, &carol]);
    bob.join_call(&call).unwrap();
    settle(&[&alice, &bob]);
    alice.set_call_sending(&call, true, false).unwrap();
    bob.set_call_sending(&call, false, true).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert!(!carol.call(&call).unwrap().video, "she isn't in it, so she can't know");

    carol.join_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_connected(&[&alice, &bob, &carol], &call);
    assert_eq!(sending(&carol, &call), [is_sending("alice", true, false), is_sending("bob", false, true)]);
    assert!(carol.call(&call).unwrap().video);

    // A new room keeps it, too.
    net.rooms.close_all();
    for client in [&bob, &alice, &carol] {
        client.call_room_lost(&call).unwrap();
    }
    settle(&[&alice, &bob, &carol]);
    assert_connected(&[&alice, &bob, &carol], &call);
    assert_eq!(sending(&carol, &call), [is_sending("alice", true, false), is_sending("bob", false, true)]);

    bob.end_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(sending(&carol, &call), [is_sending("alice", true, false)]);
    bob.join_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    assert_eq!(sending(&carol, &call), [is_sending("alice", true, false), is_sending("bob", false, false)]);

    // The last one to go tells those outside that there was video.
    for client in [&alice, &bob, &carol] {
        client.end_call(&call).unwrap();
        settle(&[&alice, &bob, &carol]);
    }
    for client in [&alice, &bob, &carol] {
        assert_eq!(last_note(client, &chat), "Video call ended · under a minute");
    }
}

/// Muting doesn't make up for being gone: only the media session says who's
/// back in the room.
#[test]
fn someone_out_of_the_room_stays_out_whatever_they_send() {
    let net = Net::new();
    let (alice, bob, carol, chat) = net.trio();
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&bob, &carol]);
    bob.join_call(&call).unwrap();
    carol.join_call(&call).unwrap();
    settle(&[&alice, &bob, &carol]);
    let carols = media(&carol, &call).me.identity;
    for client in [&alice, &bob] {
        client.set_call_person_present(&call, &carols, false).unwrap();
    }
    skip(&[&alice, &bob, &carol], 20 * SECOND);
    carol.set_call_sending(&call, true, false).unwrap();
    settle(&[&alice, &bob]);
    assert_eq!(sending(&alice, &call), [is_sending("bob", false, false), is_sending("carol", true, false)]);
    skip(&[&alice, &bob, &carol], 11 * SECOND);
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &call);
}

/// The app stops at any moment, and the call is there when it's back.
#[test]
fn a_call_survives_a_restart() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let call = alice.start_call(&chat, false).unwrap();
    drop(bob);
    let bob = net.open("bob");
    bob.sync(0).unwrap();
    drop(bob);
    let bob = net.open("bob");
    bob.end_interrupted_calls().unwrap();
    assert_eq!(state(&bob, &call), CallState::Ringing);
    bob.answer_call(&call).unwrap();
    settle(&[&alice, &bob]);
    assert_connected(&[&alice, &bob], &call);
}

#[test]
fn a_long_poll_returns_when_a_call_needs_something() {
    let net = Net::new();
    let (alice, bob, chat) = net.pair();
    let call = alice.start_call(&chat, false).unwrap();
    settle(&[&alice, &bob]);
    skip(&[&alice], 44 * SECOND);
    let started = std::time::Instant::now();
    alice.sync(20_000).unwrap();
    alice.sync(0).unwrap();
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    assert_eq!(ended(&alice, &call), Some(EndReason::NoAnswer));

    // The caller's app dies. Bob's phone rings until his app hears that the
    // time is up, so it hears at once, not after another wait.
    let call = alice.start_call(&chat, false).unwrap();
    bob.sync(0).unwrap();
    skip(&[&bob], 51 * SECOND);
    let started = std::time::Instant::now();
    assert_eq!(bob.sync(20_000).unwrap().calls_changed, vec![call.clone()]);
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    assert_eq!(ended(&bob, &call), Some(EndReason::Missed));
}
