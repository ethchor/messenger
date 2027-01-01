//! A server to test over HTTP, with accounts that sign their requests.
#![allow(dead_code)] // Each test file uses its own part of this.

use ed25519_dalek::{Signer, SigningKey};
use messenger_protocol::{
    api::{header, RegisterRequest, RegisterResponse},
    auth::{register_payload, request_payload},
    b64,
};
use reqwest::{Method, StatusCode};

pub fn key() -> SigningKey {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).unwrap();
    SigningKey::from_bytes(&seed)
}

pub fn random<const N: usize>() -> Vec<u8> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).unwrap();
    bytes.to_vec()
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

pub struct Server {
    pub url: String,
    pub http: reqwest::Client,
    _dir: tempfile::TempDir,
}

pub async fn start() -> Server {
    start_with(|_| {}).await
}

/// A server with its settings changed by `change`.
pub async fn start_with(change: impl FnOnce(&mut messenger_server::Config)) -> Server {
    start_with_site(change, axum::Router::new()).await
}

/// `start_with`, with a website at its front page.
pub async fn start_with_site(change: impl FnOnce(&mut messenger_server::Config), site: axum::Router) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let mut config = messenger_server::Config {
        db_path: dir.path().join("server.db"),
        retention: std::time::Duration::from_secs(3600),
        push: Default::default(),
        blobs: Default::default(),
        rate_limits: true,
        invite_only: false,
        calls: None,
        operator: None,
        reports_to: None,
        apps: Default::default(),
    };
    change(&mut config);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(messenger_server::serve_with(listener, config, site, std::future::pending()));
    // reqwest brings rustls without a crypto provider; the server uses ring.
    let _ = rustls::crypto::ring::default_provider().install_default();
    Server { url, http: reqwest::Client::new(), _dir: dir }
}

impl Server {
    /// A signed request, by `key`; as `device` when given.
    pub async fn signed(
        &self,
        method: Method,
        path: &str,
        account: &[u8],
        key: &SigningKey,
        device: Option<&[u8]>,
        body: Option<String>,
    ) -> reqwest::Response {
        let body = body.unwrap_or_default();
        let timestamp = now_ms();
        let nonce = random::<16>();
        let payload = request_payload(method.as_str(), path, account, timestamp, &nonce, body.as_bytes());
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.url))
            .header(header::ACCOUNT, b64::encode(account))
            .header(header::TIMESTAMP, timestamp.to_string())
            .header(header::NONCE, b64::encode(&nonce))
            .header(header::SIGNATURE, b64::encode(key.sign(&payload).to_bytes()))
            .header("content-type", "application/json")
            .body(body);
        if let Some(device) = device {
            request = request.header(header::DEVICE, b64::encode(device));
        }
        request.send().await.unwrap()
    }

    /// The database, for what an operator does beside the running server.
    pub fn db(&self) -> std::path::PathBuf {
        self._dir.path().join("server.db")
    }

    pub async fn register(&self, username: &str, account_key: &SigningKey) -> Vec<u8> {
        let response = self.try_register(username, account_key).await;
        assert_eq!(response.status(), StatusCode::OK, "{}", response.text().await.unwrap());
        response.json::<RegisterResponse>().await.unwrap().account_id
    }

    pub async fn try_register(&self, username: &str, account_key: &SigningKey) -> reqwest::Response {
        self.register_with(username, account_key, &key()).await
    }

    pub async fn register_with(
        &self,
        username: &str,
        account_key: &SigningKey,
        recovery: &SigningKey,
    ) -> reqwest::Response {
        let intro_inbox = random::<32>();
        let timestamp = now_ms();
        let identity = account_key.verifying_key().to_bytes().to_vec();
        let recovery_public = recovery.verifying_key().to_bytes().to_vec();
        let payload = register_payload(username, &identity, &recovery_public, &intro_inbox, timestamp);
        let request = RegisterRequest {
            username: username.into(),
            identity_key: identity,
            recovery_key: recovery_public,
            intro_inbox,
            timestamp_ms: timestamp,
            identity_signature: account_key.sign(&payload).to_bytes().to_vec(),
            recovery_signature: recovery.sign(&payload).to_bytes().to_vec(),
            invite: None,
        };
        self.http.post(format!("{}/v1/accounts", self.url)).json(&request).send().await.unwrap()
    }
}
