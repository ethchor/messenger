//! Chat backups: one encrypted file per account, for the day someone has only
//! their recovery key left.
//!
//! The file goes up like any other (blobs.rs), then the device names it here,
//! with a small header that only the recovery key opens. Unlike other files it
//! doesn't age out. The server sees how big it is, when it was made and by
//! which device, and can't open it.

use std::sync::Arc;

use axum::{
    body::Bytes,
    extract::{OriginalUri, State},
    http::{HeaderMap, Method, StatusCode},
    Json,
};
use messenger_protocol::{
    api::{error_code, BackupResponse, Empty, PutBackupRequest, StoredBackup, MAX_BACKUP_HEADER},
    BLOB_ID_LEN,
};

use crate::{auth, db, ApiError, AppState};

/// `PUT /v1/backup`: an uploaded file is the account's backup from now on.
pub(crate) async fn put_backup(
    State(state): State<Arc<AppState>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Empty>, ApiError> {
    let gone = state
        .with_db(move |conn, state| {
            let account = auth::authenticate(conn, &state.replay, &method, &uri, &headers, &body)?;
            let req: PutBackupRequest =
                serde_json::from_slice(&body).map_err(|e| ApiError::bad_request(format!("bad body: {e}")))?;
            if req.blob_id.len() != BLOB_ID_LEN || req.sealed.is_empty() || req.sealed.len() > MAX_BACKUP_HEADER {
                return Err(ApiError::bad_request("malformed backup"));
            }
            if req.recovery_key != account.recovery_key {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    error_code::BACKUP_KEY,
                    "that isn't the account's recovery key",
                ));
            }
            match db::put_backup(conn, &account, &req.blob_id, &req.sealed, req.take_over)? {
                db::PutBackup::Done(gone) => Ok(gone),
                db::PutBackup::NoFile => Err(ApiError::bad_request("the backup hasn't been uploaded")),
                db::PutBackup::Elsewhere => Err(ApiError::new(
                    StatusCode::CONFLICT,
                    error_code::BACKUP_ELSEWHERE,
                    "another device of this account makes its backups",
                )),
            }
        })
        .await?;
    state.blobs.remove(&gone).await;
    Ok(Json(Empty {}))
}

/// `GET /v1/backup`: where the account's backup is, if it has one.
pub(crate) async fn get_backup(
    State(state): State<Arc<AppState>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Result<Json<BackupResponse>, ApiError> {
    state
        .with_db(move |conn, state| {
            let account = auth::authenticate(conn, &state.replay, &method, &uri, &headers, &[])?;
            let backup = db::backup(conn, &account.account_id)?.map(|b| StoredBackup {
                ours: b.device_id == account.device_id,
                blob_id: b.blob_id,
                sealed: b.sealed,
                size: b.size,
                at_ms: b.created_at,
            });
            Ok(Json(BackupResponse { backup }))
        })
        .await
}

/// `DELETE /v1/backup`: the backup and its file go at once.
pub(crate) async fn delete_backup(
    State(state): State<Arc<AppState>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Result<Json<Empty>, ApiError> {
    let gone = state
        .with_db(move |conn, state| {
            let account = auth::authenticate(conn, &state.replay, &method, &uri, &headers, &[])?;
            Ok(db::drop_backup(conn, &account.account_id)?)
        })
        .await?;
    state.blobs.remove(&gone).await;
    Ok(Json(Empty {}))
}
