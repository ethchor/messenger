//! Signing up by invitation: on a server that asks for one, a new account
//! needs a code from someone already there, or from whoever runs the server
//! (`messenger-server invite`). A code works once, for a week; the server
//! keeps only its SHA-256, and forgets it once it's used, so it never holds
//! on to who invited whom.

use std::{path::Path, sync::Arc};

use axum::{
    body::Bytes,
    extract::{OriginalUri, State},
    http::{HeaderMap, Method, StatusCode},
    Json,
};
use messenger_protocol::{
    api::{error_code, InviteResponse, ServerInfo, MAX_WAKE_TOKENS},
    invite::{format_invite, normalize_invite, INVITE_BYTES, INVITE_TTL_MS, MAX_OPEN_INVITES},
};
use sha2::{Digest, Sha256};

use crate::{auth, db, ApiError, AppState};

/// What's kept of a code: the SHA-256 of the form it was written in.
fn hash(code: &str) -> Vec<u8> {
    Sha256::digest(code.as_bytes()).to_vec()
}

fn new_code() -> Result<String, ApiError> {
    let mut bytes = [0u8; INVITE_BYTES];
    getrandom::fill(&mut bytes).map_err(|_| ApiError::internal("no randomness"))?;
    Ok(format_invite(&bytes))
}

/// The hash of the invite a sign-up has to use up, if this server asks for one.
pub(crate) fn needed_for_sign_up(state: &AppState, invite: Option<&str>) -> Result<Option<Vec<u8>>, ApiError> {
    if !state.invite_only {
        return Ok(None);
    }
    let Some(invite) = invite else {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            error_code::INVITE_REQUIRED,
            "this server lets people in by invitation: sign up with an invite code",
        ));
    };
    let code = normalize_invite(invite).ok_or_else(invalid)?;
    Ok(Some(hash(&code)))
}

pub(crate) fn invalid() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        error_code::INVITE_INVALID,
        "no such invite code, or it was used or has expired",
    )
}

pub(crate) async fn server_info(State(state): State<Arc<AppState>>) -> Json<ServerInfo> {
    Json(ServerInfo {
        invite_only: state.invite_only,
        calls: state.calls.is_some(),
        max_wake_tokens: MAX_WAKE_TOKENS as u32,
        backups: true,
        terms: state.operator.is_some(),
        reports_to: state.reports_to.clone(),
        apps: state.apps,
    })
}

/// POST /v1/invites: a new code from someone already here.
pub(crate) async fn new_invite(
    State(state): State<Arc<AppState>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<InviteResponse>, ApiError> {
    state
        .with_db(move |conn, state| {
            let account = auth::authenticate(conn, &state.replay, &method, &uri, &headers, &body)?;
            let code = new_code()?;
            let expires_at = db::now_ms() + INVITE_TTL_MS as i64;
            if !db::insert_invite(conn, &hash(&code), Some(&account.account_id), expires_at, MAX_OPEN_INVITES)? {
                return Err(ApiError::quota(format!(
                    "you have {MAX_OPEN_INVITES} invites waiting to be used; more can be made as they're used or expire"
                )));
            }
            tracing::info!("invite made");
            Ok(Json(InviteResponse { code, expires_at_ms: expires_at as u64 }))
        })
        .await
}

/// Makes `count` codes as the server's operator, each working for `ttl_days`,
/// in the database at `db_path`. Safe while the server runs.
pub fn make_invites(db_path: &Path, count: u32, ttl_days: u32) -> anyhow::Result<Vec<String>> {
    let mut conn = db::open(db_path)?;
    let expires_at = db::now_ms() + i64::from(ttl_days.max(1)) * 24 * 3600 * 1000;
    (0..count.max(1))
        .map(|_| {
            let code = new_code().map_err(|e| anyhow::anyhow!(e.message))?;
            db::insert_invite(&mut conn, &hash(&code), None, expires_at, 0)?;
            Ok(code)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_operator_can_make_codes_while_the_server_runs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("server.db");
        let running = db::open(&path).unwrap();
        let codes = make_invites(&path, 3, 7).unwrap();
        assert_eq!(codes.len(), 3);
        for code in &codes {
            assert_eq!(normalize_invite(code).as_deref(), Some(code.as_str()));
        }
        let kept: Vec<Vec<u8>> = running
            .prepare("SELECT code_hash FROM invites WHERE created_by IS NULL")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        // Only the hashes are kept, never the codes.
        assert_eq!(kept.len(), 3);
        assert!(codes.iter().all(|code| kept.contains(&hash(code))));
    }
}
