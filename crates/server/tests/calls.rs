//! Calls over HTTP, against a stand-in for LiveKit that checks the tokens it
//! gets as LiveKit does: opening a room, joining it by ticket, and ringing.

mod common;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{extract::State, http::HeaderMap, routing::post, Json, Router};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use common::{key, random, start, start_with, Server};
use ed25519_dalek::SigningKey;
use hmac::{Hmac, Mac};
use messenger_protocol::{
    api::{
        error_code, header, CallJoined, CallStatus, ErrorBody, MessageKind, NewCallResponse, PostMessage,
        PushRegistered, PushRegistration, PushTarget, ServerInfo,
    },
    b64,
};
use messenger_server::{calls::CallsConfig, push::Delivery};
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};
use sha2::Sha256;

const SECRET: &str = "a secret shared with LiveKit";

/// What a token says, if it's signed with our secret and valid now.
fn claims(token: &str) -> Value {
    let (input, signature) = token.rsplit_once('.').unwrap();
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(input.as_bytes());
    mac.verify_slice(&URL_SAFE_NO_PAD.decode(signature).unwrap()).expect("signed with the secret");
    let (header, claims) = input.split_once('.').unwrap();
    let part = |text: &str| serde_json::from_slice::<Value>(&URL_SAFE_NO_PAD.decode(text).unwrap()).unwrap();
    assert_eq!(part(header), json!({"alg": "HS256", "typ": "JWT"}));
    let claims = part(claims);
    let now = common::now_ms() / 1000;
    assert_eq!(claims["iss"], "the-key");
    assert!(claims["nbf"].as_u64().unwrap() <= now && now < claims["exp"].as_u64().unwrap());
    claims
}

/// Open rooms, with how many devices are in each.
#[derive(Clone, Default)]
struct LiveKit(Arc<Mutex<HashMap<String, u32>>>);

impl LiveKit {
    fn grant(headers: &HeaderMap) -> Value {
        let auth = headers["authorization"].to_str().unwrap();
        claims(auth.strip_prefix("Bearer ").unwrap())["video"].clone()
    }

    async fn create(State(rooms): State<LiveKit>, headers: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
        assert_eq!(Self::grant(&headers), json!({"roomCreate": true}));
        assert_eq!(body["max_participants"], 16);
        assert_eq!(body["departure_timeout"], 60);
        let name = body["name"].as_str().unwrap();
        rooms.0.lock().unwrap().insert(name.into(), 0);
        Json(json!({"name": name}))
    }

    async fn list(State(rooms): State<LiveKit>, headers: HeaderMap, Json(body): Json<Value>) -> Json<Value> {
        assert_eq!(Self::grant(&headers), json!({"roomList": true}));
        let name = body["names"][0].as_str().unwrap();
        // LiveKit leaves out what's zero or empty.
        Json(match rooms.0.lock().unwrap().get(name) {
            Some(0) => json!({"rooms": [{"name": name}]}),
            Some(n) => json!({"rooms": [{"name": name, "num_participants": n}]}),
            None => json!({}),
        })
    }

    async fn start(&self) -> String {
        let app = Router::new()
            .route("/twirp/livekit.RoomService/CreateRoom", post(Self::create))
            .route("/twirp/livekit.RoomService/ListRooms", post(Self::list))
            .with_state(self.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        url
    }
}

fn calls_at(url: &str) -> Option<CallsConfig> {
    Some(CallsConfig { url: url.into(), api_key: "the-key".into(), api_secret: SECRET.into() })
}

impl Server {
    async fn call(&self, account: &[u8], key: &SigningKey) -> reqwest::Response {
        self.signed(Method::POST, "/v1/calls", account, key, None, None).await
    }

    async fn join(&self, room: &[u8], ticket: &[u8]) -> reqwest::Response {
        let url = format!("{}/v1/calls/{}/join", self.url, b64::encode(room));
        self.http.post(url).header(header::CALL_TICKET, b64::encode(ticket)).send().await.unwrap()
    }

    async fn status(&self, room: &[u8], ticket: &[u8]) -> reqwest::Response {
        let url = format!("{}/v1/calls/{}", self.url, b64::encode(room));
        self.http.get(url).header(header::CALL_TICKET, b64::encode(ticket)).send().await.unwrap()
    }

    async fn info(&self) -> ServerInfo {
        self.http.get(format!("{}/v1/server", self.url)).send().await.unwrap().json().await.unwrap()
    }
}

async fn refused(response: reqwest::Response, status: StatusCode, code: &str) {
    assert_eq!(response.status(), status);
    assert_eq!(response.json::<ErrorBody>().await.unwrap().error, code);
}

#[tokio::test]
async fn a_call_is_opened_by_an_account_and_joined_by_ticket() {
    let livekit = LiveKit::default();
    let livekit_url = livekit.start().await;
    let server = start_with(|config| config.calls = calls_at(&livekit_url)).await;
    assert!(server.info().await.calls);
    let alice_key = key();
    let alice = server.register("alice", &alice_key).await;

    // Only someone with an account opens a room.
    let unsigned = server.http.post(format!("{}/v1/calls", server.url)).send().await.unwrap();
    refused(unsigned, StatusCode::UNAUTHORIZED, error_code::UNAUTHORIZED).await;
    assert!(livekit.0.lock().unwrap().is_empty());

    let call: NewCallResponse = server.call(&alice, &alice_key).await.json().await.unwrap();
    assert_eq!(call.url, livekit_url);
    let name = b64::encode(&call.room);
    assert!(livekit.0.lock().unwrap().contains_key(&name));
    let status: CallStatus = server.status(&call.room, &call.ticket).await.json().await.unwrap();
    assert_eq!(status, CallStatus { open: true, devices: 0 });

    // Anyone with the ticket joins, without saying who they are.
    let first: CallJoined = server.join(&call.room, &call.ticket).await.json().await.unwrap();
    let second: CallJoined = server.join(&call.room, &call.ticket).await.json().await.unwrap();
    assert_eq!(first.url, livekit_url);
    assert_ne!(first.identity, second.identity);
    let claims = claims(&first.token);
    assert_eq!(claims["sub"], first.identity);
    assert!(claims["exp"].as_u64().unwrap() <= common::now_ms() / 1000 + 600);
    assert_eq!(
        claims["video"],
        json!({"room": name, "roomJoin": true, "canPublish": true, "canSubscribe": true, "canPublishData": false})
    );
    livekit.0.lock().unwrap().insert(name.clone(), 2);
    let status: CallStatus = server.status(&call.room, &call.ticket).await.json().await.unwrap();
    assert_eq!(status, CallStatus { open: true, devices: 2 });

    // Not with another room's ticket, or none.
    let other: NewCallResponse = server.call(&alice, &alice_key).await.json().await.unwrap();
    for ticket in [&other.ticket[..], &[]] {
        refused(server.join(&call.room, ticket).await, StatusCode::UNAUTHORIZED, error_code::UNAUTHORIZED).await;
        refused(server.status(&call.room, ticket).await, StatusCode::UNAUTHORIZED, error_code::UNAUTHORIZED).await;
    }

    // Once the room closes, the ticket no longer lets anyone in.
    livekit.0.lock().unwrap().remove(&name);
    refused(server.join(&call.room, &call.ticket).await, StatusCode::NOT_FOUND, error_code::NOT_FOUND).await;
    let status: CallStatus = server.status(&call.room, &call.ticket).await.json().await.unwrap();
    assert_eq!(status, CallStatus { open: false, devices: 0 });
}

#[tokio::test]
async fn an_account_opens_only_so_many_rooms() {
    let livekit_url = LiveKit::default().start().await;
    let server = start_with(|config| config.calls = calls_at(&livekit_url)).await;
    let (alice_key, bob_key) = (key(), key());
    let alice = server.register("alice", &alice_key).await;
    let bob = server.register("bob", &bob_key).await;
    for _ in 0..10 {
        assert_eq!(server.call(&alice, &alice_key).await.status(), StatusCode::OK);
    }
    refused(server.call(&alice, &alice_key).await, StatusCode::TOO_MANY_REQUESTS, error_code::QUOTA).await;
    assert_eq!(server.call(&bob, &bob_key).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn without_a_media_server_calls_are_off() {
    let server = start().await;
    assert!(!server.info().await.calls);
    let alice_key = key();
    let alice = server.register("alice", &alice_key).await;
    refused(server.call(&alice, &alice_key).await, StatusCode::NOT_IMPLEMENTED, error_code::CALLS_OFF).await;
    refused(server.join(&[1; 16], &[2; 32]).await, StatusCode::NOT_IMPLEMENTED, error_code::CALLS_OFF).await;
}

#[tokio::test]
async fn a_media_server_that_is_down_is_reported() {
    // A port nothing listens on any more.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gone = format!("ws://{}", listener.local_addr().unwrap());
    drop(listener);
    let server = start_with(|config| config.calls = calls_at(&gone)).await;
    let alice_key = key();
    let alice = server.register("alice", &alice_key).await;
    let refusal = server.call(&alice, &alice_key).await;
    refused(refusal, StatusCode::SERVICE_UNAVAILABLE, error_code::CALLS_UNAVAILABLE).await;
}

#[tokio::test]
async fn a_post_that_rings_reaches_the_ring_target() {
    let (sent, mut pushed) = tokio::sync::mpsc::unbounded_channel::<Delivery>();
    let server = start_with(|config| {
        config.push.recorder = Some(Arc::new(move |delivery| drop(sent.send(delivery))));
        config.push.min_gap = Duration::ZERO;
    })
    .await;
    let bob_key = key();
    let bob = server.register("bob", &bob_key).await;
    let mut wake_token = Vec::new();
    for target in [
        PushTarget::Apns { token: vec![1; 32], sandbox: true },
        PushTarget::ApnsVoip { token: vec![2; 32], sandbox: true },
    ] {
        let body = serde_json::to_string(&PushRegistration { target }).unwrap();
        let registered = server.signed(Method::PUT, "/v1/push", &bob, &bob_key, None, Some(body)).await;
        assert_eq!(registered.status(), StatusCode::OK);
        wake_token = registered.json::<PushRegistered>().await.unwrap().wake_token;
    }

    let mailbox = b64::encode(random::<32>());
    let mut next = async |ring: bool| {
        let post = PostMessage {
            client_msg_id: random::<16>(),
            kind: MessageKind::Application,
            prev_commit_seq: None,
            payload: b"sealed".to_vec(),
            wake: vec![wake_token.clone()],
            ring,
        };
        let url = format!("{}/v1/mailboxes/{mailbox}/messages", server.url);
        assert_eq!(server.http.post(url).json(&post).send().await.unwrap().status(), StatusCode::OK);
        tokio::time::timeout(Duration::from_secs(5), pushed.recv()).await.expect("a push").unwrap()
    };
    let bobs = |kind, ring| Delivery { username: "bob".into(), kind, ring };
    assert_eq!(next(false).await, bobs("apns", false));
    for _ in 0..10 {
        assert_eq!(next(true).await, bobs("apns_voip", true));
    }
    // Rung too often this minute: an ordinary push, so the post isn't missed.
    assert_eq!(next(true).await, bobs("apns", false));
}

/// The same against a real LiveKit, when there's one to test with:
///
/// ```sh
/// LIVEKIT_KEYS="the-key: a secret shared with LiveKit" livekit-server --dev --bind 127.0.0.1
/// TEST_LIVEKIT_URL=ws://127.0.0.1:7880 cargo test -p messenger-server --test calls
/// ```
#[tokio::test]
async fn a_real_livekit_takes_our_rooms_and_tokens() {
    let Ok(livekit_url) = std::env::var("TEST_LIVEKIT_URL") else { return };
    let server = start_with(|config| config.calls = calls_at(&livekit_url)).await;
    let alice_key = key();
    let alice = server.register("alice", &alice_key).await;
    let call: NewCallResponse = server.call(&alice, &alice_key).await.json().await.unwrap();
    let status: CallStatus = server.status(&call.room, &call.ticket).await.json().await.unwrap();
    assert_eq!(status, CallStatus { open: true, devices: 0 });
    let joined: CallJoined = server.join(&call.room, &call.ticket).await.json().await.unwrap();

    // What the SDKs ask before they connect.
    let validate = format!("{}/rtc/validate?access_token=", livekit_url.replacen("ws", "http", 1));
    let ask = |token: &str| server.http.get(format!("{validate}{token}")).send();
    let answer = ask(&joined.token).await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK, "{}", answer.text().await.unwrap());
    // The same claims, signed by someone without the secret.
    let (claims, _) = joined.token.rsplit_once('.').unwrap();
    let forged = format!("{claims}.{}", URL_SAFE_NO_PAD.encode([0; 32]));
    assert_eq!(ask(&forged).await.unwrap().status(), StatusCode::UNAUTHORIZED);
}
