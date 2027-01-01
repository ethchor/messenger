//! Mailbox server.
//!
//! What it stores: usernames, random account ids, public keys, MLS key
//! packages, and ciphertext in mailboxes named by random 32-byte ids. It never
//! sees message content or who is in a group, and a group's mailbox changes
//! with every MLS epoch. Two things say more: to wake a device, it has to know
//! whose (see [`push`]); and a group's id stands in what's posted, so it could
//! tell which mailboxes belong together. See `docs/ARCHITECTURE.md`.
//!
//! Phase 0 runs on SQLite; the storage layer is one module (`db`) so Postgres
//! can replace it without touching the handlers.

mod auth;
mod backups;
pub mod blobs;
pub mod calls;
mod db;
mod devices;
mod error;
mod invites;
mod key_packages;
mod limits;
pub mod pages;
pub mod push;
mod routes;
pub mod s3;

use std::{
    future::Future,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::Router;
use tokio::sync::Notify;

pub use error::ApiError;
pub use invites::make_invites;

/// Server settings.
#[derive(Debug, Clone)]
pub struct Config {
    pub db_path: PathBuf,
    /// How long undelivered messages, and uploaded files, are kept.
    pub retention: Duration,
    pub push: push::PushConfig,
    pub blobs: blobs::BlobConfig,
    /// Limit how fast anyone can sign up, look people up and claim their key
    /// packages (see `limits`). Off only for testing the server under load.
    pub rate_limits: bool,
    /// Signing up needs an invite code (see `invites`).
    pub invite_only: bool,
    /// The media server for calls; without it, calls are off.
    pub calls: Option<calls::CallsConfig>,
    /// Who runs the server. With it, there are pages with the terms and the
    /// privacy policy, and signing up accepts them (see `pages`).
    pub operator: Option<pages::Operator>,
    /// The account that people's reports go to.
    pub reports_to: Option<String>,
    /// The newest version of each app, and the oldest that may still be used.
    pub apps: messenger_protocol::api::Apps,
}

pub(crate) struct AppState {
    pub db: std::sync::Mutex<rusqlite::Connection>,
    /// Woken on every accepted post, for long-polling fetches.
    pub posted: Notify,
    pub replay: auth::ReplayCache,
    pub crypto: openmls_libcrux_crypto::CryptoProvider,
    pub push: push::Pusher,
    pub blobs: blobs::BlobStore,
    pub limits: limits::Limits,
    pub invite_only: bool,
    pub calls: Option<calls::Calls>,
    pub operator: Option<pages::Operator>,
    pub reports_to: Option<String>,
    pub apps: messenger_protocol::api::Apps,
    pub retention: Duration,
}

impl AppState {
    fn open(config: &Config) -> anyhow::Result<Arc<Self>> {
        let conn = db::open(&config.db_path)?;
        let vapid = match db::server_key(&conn, "vapid")?.and_then(|secret| push::VapidKey::from_secret(&secret)) {
            Some(key) => key,
            None => {
                let (key, secret) = push::VapidKey::generate().ok_or_else(|| anyhow::anyhow!("no randomness"))?;
                db::set_server_key(&conn, "vapid", &secret)?;
                key
            }
        };
        let ticket_key = calls::ticket_key(&conn)?;
        // After the pusher, which installs rustls' crypto provider.
        let push = push::Pusher::new(config.push.clone(), vapid)?;
        let calls = config.calls.as_ref().map(|calls| calls::Calls::new(calls, ticket_key)).transpose()?;
        Ok(Arc::new(Self {
            db: std::sync::Mutex::new(conn),
            posted: Notify::new(),
            replay: auth::ReplayCache::default(),
            crypto: openmls_libcrux_crypto::CryptoProvider::new()
                .map_err(|e| anyhow::anyhow!("crypto provider: {e:?}"))?,
            push,
            blobs: blobs::BlobStore::open(&config.blobs, &config.db_path)?,
            limits: limits::Limits::new(config.rate_limits)?,
            invite_only: config.invite_only,
            calls,
            operator: config.operator.clone(),
            reports_to: config.reports_to.clone(),
            apps: config.apps,
            retention: config.retention,
        }))
    }

    /// Runs a blocking database closure off the async runtime.
    pub async fn with_db<T, F>(self: &Arc<Self>, f: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&mut rusqlite::Connection, &AppState) -> Result<T, ApiError> + Send + 'static,
    {
        let state = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut conn = state.db.lock().map_err(|_| ApiError::internal("database lock poisoned"))?;
            f(&mut conn, &state)
        })
        .await
        .map_err(|e| ApiError::internal(format!("database task failed: {e}")))?
    }
}

/// Closes an account as whoever runs the server, in the database at `db_path`
/// (`messenger-server remove`), and says what it did. Without `yes` it only
/// says when the account was made and last used. The files it sent go when
/// they're too old, as they all do. Safe while the server runs.
pub fn remove_account(db_path: &std::path::Path, username: &str, yes: bool) -> anyhow::Result<String> {
    let mut conn = db::open(db_path)?;
    let username = messenger_protocol::normalize_username(username.trim_start_matches('@'))?;
    let Some(account) = db::account_by_username(&conn, &username)? else {
        anyhow::bail!("there's no account called {username}");
    };
    if yes {
        db::delete_account(&mut conn, &account)?;
        return Ok(format!("The account {username} is deleted."));
    }
    let ago = |at: i64| match (db::now_ms() - at) / (24 * 3600 * 1000) {
        0 => "less than a day ago".to_string(),
        1 => "a day ago".into(),
        days => format!("{days} days ago"),
    };
    let made = ago(db::account_made_at(&conn, &account.account_id)?);
    let used = db::devices(&conn, &account.account_id)?.iter().map(|d| d.last_seen).max().map_or("never".into(), ago);
    Ok(format!("{username}: made {made}, last used {used}. Add --yes to delete it; it can't be brought back."))
}

/// Deletes every message older than `cutoff_ms` from the database at
/// `db_path`, as the hourly retention sweep does with what's kept too long.
/// For tests of devices that were away longer than that.
#[doc(hidden)]
pub fn forget_messages_before(db_path: &std::path::Path, cutoff_ms: i64) -> anyhow::Result<usize> {
    let mut conn = db::open(db_path)?;
    Ok(db::delete_messages_before(&mut conn, cutoff_ms)?)
}

/// Builds the HTTP router over a fresh state. Used by `serve` and by tests.
pub fn router(config: &Config) -> anyhow::Result<Router> {
    let state = AppState::open(config)?;
    Ok(routes::router(state))
}

/// Serves until `shutdown` resolves. Also runs the retention sweeper.
pub async fn serve(
    listener: tokio::net::TcpListener,
    config: Config,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    serve_with(listener, config, Router::new(), shutdown).await
}

/// `serve`, with a website at the front page (see `pages::website`).
pub async fn serve_with(
    listener: tokio::net::TcpListener,
    config: Config,
    website: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let state = AppState::open(&config)?;
    if state.push.apns_enabled() {
        tracing::info!("pushes to iPhones are on");
    }
    if let Some(calls) = &config.calls {
        tracing::info!(url = %calls.url, "calls are on");
    }
    let sweeper = tokio::spawn(sweep_forever(state.clone(), config.retention));
    let pusher = tokio::spawn(push::run(state.clone()));
    // The connection's address is what rate limits count by.
    let app = routes::router(state).merge(website).into_make_service_with_connect_info::<SocketAddr>();
    let result = axum::serve(listener, app).with_graceful_shutdown(shutdown).await;
    sweeper.abort();
    pusher.abort();
    result.map_err(Into::into)
}

async fn sweep_forever(state: Arc<AppState>, retention: Duration) {
    let mut interval = tokio::time::interval(Duration::from_secs(3600));
    loop {
        interval.tick().await;
        let cutoff = db::now_ms() - retention.as_millis() as i64;
        if let Err(e) = state.with_db(|conn, _| Ok(db::delete_expired_invites(conn, db::now_ms())?)).await {
            tracing::warn!(error = %e, "invite sweep failed");
        }
        match state.with_db(move |conn, _| Ok(db::delete_messages_before(conn, cutoff)?)).await {
            Ok(n) if n > 0 => tracing::info!(deleted = n, "retention sweep"),
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "retention sweep failed"),
        }
        match blobs::BlobStore::sweep(&state, retention).await {
            Ok(n) if n > 0 => tracing::info!(deleted = n, "blob sweep"),
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "blob sweep failed"),
        }
        state.replay.prune(db::now_ms() as u64);
        state.limits.prune(Instant::now());
    }
}
