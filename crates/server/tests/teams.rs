//! What teams need from the server (docs/TEAMS.md), over HTTP.

mod common;

use common::*;
use messenger_protocol::{
    api::{error_code, ErrorBody, MessageKind, PostMessage, ServerInfo, MAX_WAKE_TOKENS},
    b64,
};
use reqwest::StatusCode;

/// "@everyone" means everyone, so it's nobody's name.
#[tokio::test]
async fn nobody_can_be_called_everyone() {
    let server = start().await;
    let refused = server.try_register("everyone", &key()).await;
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert_eq!(refused.json::<ErrorBody>().await.unwrap().error, error_code::USERNAME_TAKEN);
    server.register("everyone_else", &key()).await;
}

#[tokio::test]
async fn a_post_wakes_as_many_as_the_server_says() {
    let server = start().await;
    let info: ServerInfo =
        server.http.get(format!("{}/v1/server", server.url)).send().await.unwrap().json().await.unwrap();
    assert_eq!(info.max_wake_tokens as usize, MAX_WAKE_TOKENS);
    let post = async |wake: usize| {
        let post = PostMessage {
            client_msg_id: random::<16>(),
            kind: MessageKind::Application,
            prev_commit_seq: None,
            payload: b"sealed".to_vec(),
            wake: (0..wake).map(|_| random::<16>()).collect(),
            ring: false,
        };
        let url = format!("{}/v1/mailboxes/{}/messages", server.url, b64::encode(random::<32>()));
        server.http.post(url).json(&post).send().await.unwrap().status()
    };
    assert_eq!(post(MAX_WAKE_TOKENS).await, StatusCode::OK);
    assert_eq!(post(MAX_WAKE_TOKENS + 1).await, StatusCode::BAD_REQUEST);
}
