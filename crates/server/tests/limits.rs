//! Rate limits over HTTP, as the proxies in front of the server pass clients
//! on: lookups from one client run out and say when to try again, while
//! other clients, and signed calls, go on as before.

use messenger_protocol::api::{error_code, ErrorBody};
use reqwest::{header::RETRY_AFTER, StatusCode};

async fn start(rate_limits: bool) -> (String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let config = messenger_server::Config {
        db_path: dir.path().join("server.db"),
        retention: std::time::Duration::from_secs(3600),
        push: Default::default(),
        blobs: Default::default(),
        rate_limits,
        invite_only: false,
        calls: None,
        operator: None,
        reports_to: None,
        apps: Default::default(),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(messenger_server::serve(listener, config, std::future::pending()));
    // reqwest brings rustls without a crypto provider; the server uses ring.
    let _ = rustls::crypto::ring::default_provider().install_default();
    (url, dir)
}

async fn look_up(http: &reqwest::Client, url: &str, client: &str) -> reqwest::Response {
    http.get(format!("{url}/v1/directory/nobody")).header("cf-connecting-ip", client).send().await.unwrap()
}

#[tokio::test]
async fn lookups_from_one_client_run_out_and_say_when_to_come_back() {
    let (url, _dir) = start(true).await;
    let http = reqwest::Client::new();
    for _ in 0..60 {
        assert_eq!(look_up(&http, &url, "198.51.100.1").await.status(), StatusCode::NOT_FOUND);
    }
    let refused = look_up(&http, &url, "198.51.100.1").await;
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    let wait: u64 = refused.headers()[RETRY_AFTER].to_str().unwrap().parse().unwrap();
    assert!((1..=2).contains(&wait), "{wait}");
    let body: ErrorBody = refused.json().await.unwrap();
    assert_eq!(body.error, error_code::RATE_LIMITED);

    // Someone else, behind the same proxy, has their own allowance.
    assert_eq!(look_up(&http, &url, "198.51.100.2").await.status(), StatusCode::NOT_FOUND);
    // Calls that aren't limited still work for the first client.
    let health = http.get(format!("{url}/v1/health")).header("cf-connecting-ip", "198.51.100.1").send().await.unwrap();
    assert_eq!(health.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_limits_can_be_switched_off() {
    let (url, _dir) = start(false).await;
    let http = reqwest::Client::new();
    for _ in 0..100 {
        assert_eq!(look_up(&http, &url, "198.51.100.1").await.status(), StatusCode::NOT_FOUND);
    }
}
