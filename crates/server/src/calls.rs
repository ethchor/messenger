//! Calls (docs/CALLS.md): opening rooms on the media server, LiveKit, and
//! letting devices into them.
//!
//! It works like files do. Opening a room is signed, so each account can be
//! held to a limit; it answers with the room's id and a ticket. Both travel to
//! the others inside MLS, and joining takes only the ticket, so the server
//! isn't told which account joined which call. LiveKit sees a fresh random
//! identity for each device, and frames it has no keys for.
//!
//! Nothing about a call is kept here: a ticket is an HMAC of its room's id
//! under a key of the server's own, and LiveKit knows which rooms are open.

use std::{sync::Arc, time::Duration};

use axum::{
    body::Bytes,
    extract::{OriginalUri, Path, State},
    http::{HeaderMap, Method, StatusCode},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use messenger_protocol::{
    api::{error_code, header, CallJoined, CallStatus, NewCallResponse},
    b64, CALL_ROOM_ID_LEN, CALL_TICKET_LEN, MAX_CALL_DEVICES,
};
use serde::Deserialize;
use serde_json::json;
use sha2::Sha256;

use crate::{auth, db, push, ApiError, AppState};

/// How long a device has to connect with its token. LiveKit gives it new ones
/// while it's connected.
const JOIN_TOKEN_S: u64 = 10 * 60;
/// How long a token for LiveKit's API works; each request makes its own.
const API_TOKEN_S: u64 = 60;
/// LiveKit closes a room nobody joined after this long…
const EMPTY_TIMEOUT_S: u32 = 5 * 60;
/// …and one everybody left after this long.
const DEPARTURE_TIMEOUT_S: u32 = 60;

/// Where LiveKit is, and the key it shares with this server.
#[derive(Clone)]
pub struct CallsConfig {
    /// Its address as apps connect to it: `wss://…` (`ws://` for one on this
    /// machine). Its API is at the same address over https.
    pub url: String,
    pub api_key: String,
    pub api_secret: String,
}

impl std::fmt::Debug for CallsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallsConfig").field("url", &self.url).field("api_key", &self.api_key).finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
enum LiveKitError {
    #[error("can't reach LiveKit: {0}")]
    Request(#[from] reqwest::Error),
    #[error("LiveKit answered {0}")]
    Status(StatusCode),
}

impl From<LiveKitError> for ApiError {
    fn from(e: LiveKitError) -> Self {
        tracing::warn!(error = %e, "calls");
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, error_code::CALLS_UNAVAILABLE, "the call server isn't answering")
    }
}

/// The part of LiveKit's `Room` we read. It leaves out fields that are zero.
#[derive(Debug, Deserialize)]
struct Room {
    #[serde(default, alias = "numParticipants")]
    num_participants: u32,
}

#[derive(Debug, Deserialize)]
struct Rooms {
    #[serde(default)]
    rooms: Vec<Room>,
}

pub(crate) struct Calls {
    url: String,
    api_url: String,
    api_key: String,
    api_secret: String,
    ticket_key: Vec<u8>,
    client: reqwest::Client,
}

impl Calls {
    pub(crate) fn new(config: &CallsConfig, ticket_key: Vec<u8>) -> anyhow::Result<Self> {
        let url = config.url.trim_end_matches('/').to_string();
        let parsed = url::Url::parse(&url).map_err(|e| anyhow::anyhow!("LiveKit's address {url}: {e}"))?;
        let api_url = match parsed.scheme() {
            "wss" => url.replacen("wss", "https", 1),
            "ws" => url.replacen("ws", "http", 1),
            _ => anyhow::bail!("LiveKit's address has to start with wss:// (or ws://), not {url}"),
        };
        anyhow::ensure!(
            !config.api_key.is_empty() && !config.api_secret.is_empty(),
            "calls need LiveKit's API key and secret"
        );
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            url,
            api_url,
            api_key: config.api_key.clone(),
            api_secret: config.api_secret.clone(),
            ticket_key,
            client,
        })
    }

    fn ticket_mac(&self, room: &[u8]) -> Hmac<Sha256> {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.ticket_key).expect("HMAC takes any key length");
        mac.update(b"messenger call ticket v1");
        mac.update(room);
        mac
    }

    fn ticket(&self, room: &[u8]) -> [u8; CALL_TICKET_LEN] {
        self.ticket_mac(room).finalize().into_bytes().into()
    }

    /// The room a request names, if its ticket is that room's. A wrong ticket
    /// and a room that never was get the same answer.
    fn admitted(&self, room: &str, headers: &HeaderMap) -> Result<String, ApiError> {
        let refused = || ApiError::unauthorized("no such call, or the wrong ticket for it");
        let room = b64::decode(room).map_err(|_| refused())?;
        let ticket = headers.get(header::CALL_TICKET).and_then(|v| v.to_str().ok()).ok_or_else(refused)?;
        let ticket = b64::decode(ticket).map_err(|_| refused())?;
        if room.len() != CALL_ROOM_ID_LEN {
            return Err(refused());
        }
        // Compares in constant time.
        self.ticket_mac(&room).verify_slice(&ticket).map_err(|_| refused())?;
        Ok(b64::encode(&room))
    }

    /// A LiveKit access token: a JWT signed with HMAC-SHA256.
    fn token(&self, identity: Option<&str>, lifetime_s: u64, grant: serde_json::Value) -> String {
        let now = push::now_s();
        let mut claims = json!({
            "iss": self.api_key,
            // Our clocks may differ a little.
            "nbf": now.saturating_sub(10),
            "exp": now + lifetime_s,
            "video": grant,
        });
        if let Some(identity) = identity {
            claims["sub"] = identity.into();
        }
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(json!({"alg": "HS256", "typ": "JWT"}).to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let mut mac =
            <Hmac<Sha256> as Mac>::new_from_slice(self.api_secret.as_bytes()).expect("HMAC takes any key length");
        mac.update(input.as_bytes());
        format!("{input}.{}", URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
    }

    /// Lets `identity` into `room` alone, to send and receive media and
    /// nothing else: everything people say goes through MLS, not LiveKit.
    fn join_token(&self, room: &str, identity: &str) -> String {
        self.token(
            Some(identity),
            JOIN_TOKEN_S,
            json!({
                "room": room,
                "roomJoin": true,
                "canPublish": true,
                "canSubscribe": true,
                "canPublishData": false,
            }),
        )
    }

    /// One call to LiveKit's room service.
    async fn api(
        &self,
        method: &str,
        grant: serde_json::Value,
        body: serde_json::Value,
    ) -> Result<reqwest::Response, LiveKitError> {
        let response = self
            .client
            .post(format!("{}/twirp/livekit.RoomService/{method}", self.api_url))
            .bearer_auth(self.token(None, API_TOKEN_S, grant))
            .json(&body)
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(LiveKitError::Status(response.status()));
        }
        Ok(response)
    }

    async fn open_room(&self, room: &str) -> Result<(), LiveKitError> {
        let settings = json!({
            "name": room,
            "max_participants": MAX_CALL_DEVICES,
            "empty_timeout": EMPTY_TIMEOUT_S,
            "departure_timeout": DEPARTURE_TIMEOUT_S,
        });
        self.api("CreateRoom", json!({"roomCreate": true}), settings).await.map(drop)
    }

    /// How many devices are in a room, or `None` once it has closed.
    async fn devices_in(&self, room: &str) -> Result<Option<u32>, LiveKitError> {
        let response = self.api("ListRooms", json!({"roomList": true}), json!({"names": [room]})).await?;
        Ok(response.json::<Rooms>().await?.rooms.first().map(|r| r.num_participants))
    }
}

fn calls(state: &AppState) -> Result<&Calls, ApiError> {
    state.calls.as_ref().ok_or_else(|| {
        ApiError::new(StatusCode::NOT_IMPLEMENTED, error_code::CALLS_OFF, "calls aren't set up on this server")
    })
}

/// `POST /v1/calls`: opens a room.
pub(crate) async fn new_call(
    State(state): State<Arc<AppState>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<NewCallResponse>, ApiError> {
    let calls = calls(&state)?;
    state
        .with_db(move |conn, state| {
            let account = auth::authenticate(conn, &state.replay, &method, &uri, &headers, &body)?;
            state.limits.new_call(&account.account_id).map_err(|wait| {
                let minutes = wait.as_secs().div_ceil(60).max(1);
                ApiError::quota(format!("you've started a lot of calls; try again in {minutes} min"))
            })
        })
        .await?;
    let room: [u8; CALL_ROOM_ID_LEN] = random()?;
    calls.open_room(&b64::encode(room)).await?;
    tracing::info!("call room opened");
    Ok(Json(NewCallResponse { room: room.to_vec(), ticket: calls.ticket(&room).to_vec(), url: calls.url.clone() }))
}

/// `POST /v1/calls/{room}/join`: a token to connect to LiveKit with.
pub(crate) async fn join_call(
    State(state): State<Arc<AppState>>,
    Path(room): Path<String>,
    headers: HeaderMap,
) -> Result<Json<CallJoined>, ApiError> {
    let calls = calls(&state)?;
    let room = calls.admitted(&room, &headers)?;
    // LiveKit opens a closed room again for anyone with a token, so an old
    // ticket doesn't get one. A token from the call's last 10 minutes still
    // can, until LiveKit runs with `room.auto_create: false`.
    if calls.devices_in(&room).await?.is_none() {
        return Err(ApiError::not_found("this call has ended"));
    }
    let identity = b64::encode(random::<16>()?);
    let token = calls.join_token(&room, &identity);
    Ok(Json(CallJoined { url: calls.url.clone(), token, identity }))
}

/// `GET /v1/calls/{room}`: whether the call is still going.
pub(crate) async fn call_status(
    State(state): State<Arc<AppState>>,
    Path(room): Path<String>,
    headers: HeaderMap,
) -> Result<Json<CallStatus>, ApiError> {
    let calls = calls(&state)?;
    let room = calls.admitted(&room, &headers)?;
    let devices = calls.devices_in(&room).await?;
    Ok(Json(CallStatus { open: devices.is_some(), devices: devices.unwrap_or(0) }))
}

fn random<const N: usize>() -> Result<[u8; N], ApiError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|_| ApiError::internal("no randomness"))?;
    Ok(bytes)
}

/// The key tickets are made with: kept in the database, so a restart doesn't
/// end anyone's call.
pub(crate) fn ticket_key(conn: &rusqlite::Connection) -> anyhow::Result<Vec<u8>> {
    const NAME: &str = "call-tickets";
    if let Some(key) = db::server_key(conn, NAME)? {
        return Ok(key);
    }
    let mut key = [0u8; 32];
    getrandom::fill(&mut key).map_err(|_| anyhow::anyhow!("no randomness"))?;
    db::set_server_key(conn, NAME, &key)?;
    Ok(key.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calls(url: &str) -> anyhow::Result<Calls> {
        let _ = rustls::crypto::ring::default_provider().install_default();
        Calls::new(&CallsConfig { url: url.into(), api_key: "key".into(), api_secret: "secret".into() }, vec![7; 32])
    }

    fn with_ticket(ticket: &[u8]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::CALL_TICKET, b64::encode(ticket).parse().unwrap());
        headers
    }

    #[test]
    fn the_api_is_at_the_same_address() {
        assert_eq!(calls("wss://livekit.example.com/").unwrap().api_url, "https://livekit.example.com");
        assert_eq!(calls("ws://127.0.0.1:7880").unwrap().api_url, "http://127.0.0.1:7880");
        assert!(calls("https://livekit.example.com").is_err());
        assert!(calls("livekit.example.com").is_err());
    }

    #[test]
    fn a_ticket_opens_its_own_room_only() {
        let calls = calls("wss://livekit.example.com").unwrap();
        let (a, b) = ([1u8; CALL_ROOM_ID_LEN], [2u8; CALL_ROOM_ID_LEN]);
        let ticket = calls.ticket(&a);
        assert_eq!(calls.admitted(&b64::encode(a), &with_ticket(&ticket)).unwrap(), b64::encode(a));
        assert!(calls.admitted(&b64::encode(b), &with_ticket(&ticket)).is_err());
        assert!(calls.admitted(&b64::encode(a), &with_ticket(&ticket[..31])).is_err());
        assert!(calls.admitted(&b64::encode(a), &with_ticket(&[])).is_err());
        assert!(calls.admitted(&b64::encode(a), &HeaderMap::new()).is_err());
        // A short id with a ticket made for it still isn't a room.
        assert!(calls.admitted(&b64::encode(&a[..4]), &with_ticket(&calls.ticket(&a[..4]))).is_err());
    }

    #[test]
    fn the_secret_stays_out_of_logs() {
        let config = CallsConfig { url: "wss://x".into(), api_key: "key".into(), api_secret: "hush".into() };
        assert!(!format!("{config:?}").contains("hush"));
    }
}
