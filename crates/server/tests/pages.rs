//! What whoever runs the server owes people: its terms and privacy policy, a
//! way to delete an account without the app, and one to close an account.

mod common;

use common::*;
use ed25519_dalek::{Signer, SigningKey};
use messenger_protocol::{
    api::{AppVersions, Apps, DeleteAccountRequest, ServerInfo},
    auth::delete_account_payload,
};
use messenger_server::pages::Operator;
use reqwest::StatusCode;

fn operator() -> Option<Operator> {
    Some(Operator {
        name: "Ann Example".into(),
        contact: "ann@example.com".into(),
        hosting: "It runs on a computer under Ann's desk.".into(),
    })
}

async fn info(server: &Server) -> ServerInfo {
    server.http.get(format!("{}/v1/server", server.url)).send().await.unwrap().json().await.unwrap()
}

async fn delete(server: &Server, username: &str, signer: &SigningKey, timestamp_ms: u64) -> StatusCode {
    let request = DeleteAccountRequest {
        username: username.into(),
        timestamp_ms,
        recovery_signature: signer.sign(&delete_account_payload(username, timestamp_ms)).to_bytes().to_vec(),
    };
    server.http.post(format!("{}/v1/accounts/delete", server.url)).json(&request).send().await.unwrap().status()
}

async fn exists(server: &Server, username: &str) -> bool {
    let answer = server.http.get(format!("{}/v1/directory/{username}", server.url)).send().await.unwrap();
    answer.status() != StatusCode::NOT_FOUND
}

#[tokio::test]
async fn the_pages_need_somebody_to_speak_for_them() {
    let server = start().await;
    assert!(!info(&server).await.terms);
    assert_eq!(info(&server).await.reports_to, None);
    for path in ["/privacy", "/terms", "/delete-account", "/pages/page.css"] {
        let answer = server.http.get(format!("{}{path}", server.url)).send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn the_server_says_which_apps_are_too_old() {
    let server = start().await;
    assert!(info(&server).await.apps.is_empty());
    let apps = Apps { android: AppVersions { latest: Some(499_700), oldest: Some(499_641) }, ..Apps::default() };
    let server = start_with(|config| config.apps = apps).await;
    assert_eq!(info(&server).await.apps, apps);
}

#[tokio::test]
async fn the_pages_name_whoever_runs_the_server() {
    let server = start_with(|config| {
        config.operator = operator();
        config.reports_to = Some("ann".into());
    })
    .await;
    assert!(info(&server).await.terms);
    assert_eq!(info(&server).await.reports_to.as_deref(), Some("ann"));
    for (path, kind) in [
        ("/privacy", "text/html"),
        ("/terms", "text/html"),
        ("/delete-account", "text/html"),
        ("/pages/page.css", "text/css"),
        ("/pages/icon.svg", "image/svg+xml"),
        ("/pages/delete-account.js", "text/javascript"),
    ] {
        let answer = server.http.get(format!("{}{path}", server.url)).send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK, "{path}");
        let header = |name: &str| answer.headers()[name].to_str().unwrap().to_string();
        assert!(header("content-type").starts_with(kind), "{path}: {}", header("content-type"));
        assert!(header("content-security-policy").starts_with("default-src 'none'"));
        assert_eq!(header("x-content-type-options"), "nosniff");
        let text = answer.text().await.unwrap();
        if kind == "text/html" {
            assert!(text.contains("Ann Example") && text.contains("ann@example.com") && !text.contains("{{"), "{path}");
        }
    }
}

#[tokio::test]
async fn a_recovery_key_deletes_its_account_and_no_other() {
    let server = start().await;
    let (recovery, others) = (key(), key());
    assert_eq!(server.register_with("maya", &key(), &recovery).await.status(), StatusCode::OK);
    assert_eq!(server.register_with("noah", &key(), &others).await.status(), StatusCode::OK);

    let now = now_ms();
    // Someone else's key, a name nobody has, a request from last week: no.
    assert_eq!(delete(&server, "maya", &others, now).await, StatusCode::UNAUTHORIZED);
    assert_eq!(delete(&server, "nobody", &recovery, now).await, StatusCode::UNAUTHORIZED);
    assert_eq!(delete(&server, "maya", &recovery, now - 7 * 24 * 3600 * 1000).await, StatusCode::UNAUTHORIZED);
    assert!(exists(&server, "maya").await);

    assert_eq!(delete(&server, "maya", &recovery, now).await, StatusCode::OK);
    assert!(!exists(&server, "maya").await);
    assert!(exists(&server, "noah").await);
    // The same request again finds nothing, even once the name is taken anew.
    assert_eq!(delete(&server, "maya", &recovery, now).await, StatusCode::UNAUTHORIZED);
    server.register("maya", &key()).await;
    assert_eq!(delete(&server, "maya", &recovery, now).await, StatusCode::UNAUTHORIZED);
    assert!(exists(&server, "maya").await);
}

#[tokio::test]
async fn whoever_runs_the_server_can_close_an_account() {
    let server = start().await;
    server.register("spammer", &key()).await;
    let asked = messenger_server::remove_account(&server.db(), "@Spammer", false).unwrap();
    assert!(asked.contains("made less than a day ago, last used less than a day ago"), "{asked}");
    assert!(exists(&server, "spammer").await, "asking deletes nothing");
    messenger_server::remove_account(&server.db(), "spammer", true).unwrap();
    assert!(!exists(&server, "spammer").await);
    assert!(messenger_server::remove_account(&server.db(), "spammer", true).is_err());
}

/// The website is the files in its folder and nothing more: the pages and the
/// paths the apps know answer as before.
#[tokio::test]
async fn a_website_has_the_front_page_and_changes_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    assert!(messenger_server::pages::website(dir.path()).is_err(), "there's no index.html");
    std::fs::write(dir.path().join("index.html"), "<h1>Hello</h1>").unwrap();
    std::fs::write(dir.path().join("assets/site.css"), "h1 {}").unwrap();
    std::fs::write(dir.path().join("privacy.html"), "the website's").unwrap();

    let plain = start().await;
    let missing = plain.http.post(format!("{}/v1/nothing", plain.url)).send().await.unwrap().status();
    let website = messenger_server::pages::website(dir.path()).unwrap();
    let server = start_with_site(|config| config.operator = operator(), website).await;
    let url = &server.url;

    for (path, kind, text) in [
        ("/", "text/html", "Hello"),
        ("/index.html", "text/html", "Hello"),
        ("/assets/site.css", "text/css", "h1 {}"),
        ("/privacy.html", "text/html", "the website's"),
        ("/privacy", "text/html; charset=utf-8", "Ann Example"),
        ("/v1/health", "text/plain; charset=utf-8", "ok"),
    ] {
        let answer = server.http.get(format!("{url}{path}")).send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::OK, "{path}");
        assert_eq!(answer.headers()["content-type"], kind, "{path}");
        assert_eq!(answer.headers().contains_key("content-security-policy"), path != "/v1/health", "{path}");
        assert!(answer.text().await.unwrap().contains(text), "{path}");
    }
    for path in ["/assets", "/assets/", "/server.db", "/assets/..%2f..%2fetc/passwd", "/nothing"] {
        let answer = server.http.get(format!("{url}{path}")).send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let posted = server.http.post(format!("{url}/v1/nothing")).send().await.unwrap().status();
    assert_eq!(posted, missing);
}
