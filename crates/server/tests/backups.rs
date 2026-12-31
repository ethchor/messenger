//! Chat backups over HTTP: whose they are, that they outlive other files, and
//! when they go.

mod common;

use common::{key, now_ms, random, start_with, Server};
use ed25519_dalek::{Signer, SigningKey};
use messenger_protocol::{
    api::{
        error_code, BackupResponse, ErrorBody, NewBlobRequest, NewBlobResponse, NewRecoveryKeyRequest,
        PutBackupRequest, RegisterResponse,
    },
    auth::new_recovery_key_payload,
    b64,
};
use reqwest::{Method, StatusCode};
use sha2::{Digest, Sha256};

struct Someone {
    account: Vec<u8>,
    key: SigningKey,
    recovery: Vec<u8>,
}

async fn sign_up(server: &Server, name: &str) -> Someone {
    let (key, recovery) = (key(), key());
    let response = server.register_with(name, &key, &recovery).await;
    let account = response.json::<RegisterResponse>().await.unwrap().account_id;
    Someone { account, key, recovery: recovery.verifying_key().to_bytes().to_vec() }
}

async fn upload(server: &Server, who: &Someone, bytes: &[u8]) -> Vec<u8> {
    let digest = Sha256::digest(bytes).to_vec();
    let ask = serde_json::to_string(&NewBlobRequest { size: bytes.len() as u64, digest }).unwrap();
    let response = server.signed(Method::POST, "/v1/blobs", &who.account, &who.key, None, Some(ask)).await;
    let id = response.json::<NewBlobResponse>().await.unwrap().id;
    let url = format!("{}/v1/blobs/{}", server.url, b64::encode(&id));
    assert!(server.http.put(url).body(bytes.to_vec()).send().await.unwrap().status().is_success());
    id
}

async fn put(server: &Server, who: &Someone, blob_id: &[u8], recovery_key: &[u8]) -> reqwest::Response {
    let request = PutBackupRequest {
        blob_id: blob_id.to_vec(),
        sealed: vec![7; 60],
        recovery_key: recovery_key.to_vec(),
        take_over: false,
    };
    let body = serde_json::to_string(&request).unwrap();
    server.signed(Method::PUT, "/v1/backup", &who.account, &who.key, None, Some(body)).await
}

async fn stored(server: &Server, who: &Someone) -> Option<Vec<u8>> {
    let response = server.signed(Method::GET, "/v1/backup", &who.account, &who.key, None, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    response.json::<BackupResponse>().await.unwrap().backup.map(|b| b.blob_id)
}

async fn is_there(server: &Server, blob_id: &[u8]) -> bool {
    let url = format!("{}/v1/blobs/{}", server.url, b64::encode(blob_id));
    server.http.get(url).send().await.unwrap().status().is_success()
}

#[tokio::test]
async fn a_backup_is_its_accounts_and_the_next_takes_its_place() {
    let server = start_with(|_| {}).await;
    let (alice, bob) = (sign_up(&server, "alice").await, sign_up(&server, "bob").await);
    assert_eq!(stored(&server, &alice).await, None);

    let first = upload(&server, &alice, b"first").await;
    // Not one that isn't there, nor someone else's.
    assert_eq!(put(&server, &alice, &random::<32>()[..first.len()], &alice.recovery).await.status(), 400);
    assert_eq!(put(&server, &bob, &first, &bob.recovery).await.status(), 400);
    // Nor one that the recovery key doesn't open.
    let refused = put(&server, &alice, &first, &bob.recovery).await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert_eq!(refused.json::<ErrorBody>().await.unwrap().error, error_code::BACKUP_KEY);

    assert_eq!(put(&server, &alice, &first, &alice.recovery).await.status(), 200);
    // A request that was sent twice doesn't delete it.
    assert_eq!(put(&server, &alice, &first, &alice.recovery).await.status(), 200);
    assert_eq!(stored(&server, &alice).await.as_ref(), Some(&first));
    assert_eq!(stored(&server, &bob).await, None);

    let second = upload(&server, &alice, b"second").await;
    assert_eq!(put(&server, &alice, &second, &alice.recovery).await.status(), 200);
    assert_eq!(stored(&server, &alice).await.as_ref(), Some(&second));
    assert!(!is_there(&server, &first).await);

    let gone = server.signed(Method::DELETE, "/v1/backup", &alice.account, &alice.key, None, None).await;
    assert_eq!(gone.status(), 200);
    assert_eq!(stored(&server, &alice).await, None);
    assert!(!is_there(&server, &second).await);
}

#[tokio::test]
async fn a_new_recovery_key_or_a_deleted_account_takes_the_backup_along() {
    let server = start_with(|_| {}).await;
    for deletes in [false, true] {
        let alice = sign_up(&server, if deletes { "alice" } else { "anna" }).await;
        let file = upload(&server, &alice, b"chats").await;
        assert_eq!(put(&server, &alice, &file, &alice.recovery).await.status(), 200);
        let response = if deletes {
            server.signed(Method::DELETE, "/v1/accounts/me", &alice.account, &alice.key, None, None).await
        } else {
            let (new, timestamp_ms) = (key(), now_ms());
            let recovery_key = new.verifying_key().to_bytes().to_vec();
            let payload = new_recovery_key_payload(&alice.account, &recovery_key, timestamp_ms);
            let recovery_signature = new.sign(&payload).to_bytes().to_vec();
            let body = NewRecoveryKeyRequest { recovery_key, timestamp_ms, recovery_signature };
            let body = serde_json::to_string(&body).unwrap();
            let path = "/v1/accounts/me/recovery-key";
            server.signed(Method::POST, path, &alice.account, &alice.key, None, Some(body)).await
        };
        assert_eq!(response.status(), 200);
        assert!(!is_there(&server, &file).await);
    }
}
