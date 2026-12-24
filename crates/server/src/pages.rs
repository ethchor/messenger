//! The pages people read in a browser: the privacy policy, the terms, and
//! deleting an account without the app. They speak in the name of whoever
//! runs the server, so they're only there once it knows that name and an
//! address to write to (`MESSENGER_OPERATOR`, `MESSENGER_CONTACT`).

use std::{sync::Arc, time::Duration};

use axum::{
    http::{header, HeaderName, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};

use crate::AppState;

/// Whoever runs the server, as its pages name them.
#[derive(Debug, Clone)]
pub struct Operator {
    pub name: String,
    /// Their e-mail address.
    pub contact: String,
    /// Where the server and the files are and who else has a hand in it, as
    /// sentences for the privacy policy.
    pub hosting: String,
}

const LAYOUT: &str = include_str!("pages/page.html");
const CSS: &str = include_str!("pages/page.css");
const ICON: &str = include_str!("pages/icon.svg");
const DELETE_ACCOUNT_JS: &str = include_str!("pages/delete-account.js");

/// Nothing from anywhere else runs or loads on these pages, and no other site
/// can show them inside its own.
const POLICY: &str = "default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self'; connect-src 'self'; \
                      form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn page(title: &str, body: &str, operator: &Operator, retention: Duration) -> String {
    let days = (retention.as_secs() / (24 * 3600)).max(1).to_string();
    // The body goes in first, so that its own places are filled in too.
    LAYOUT
        .replace("{{body}}", body.trim_end())
        .replace("{{title}}", title)
        .replace("{{days}}", &days)
        .replace("{{name}}", &escape(&operator.name))
        .replace("{{contact}}", &escape(&operator.contact))
        .replace("{{hosting}}", &escape(&operator.hosting))
}

fn answer(kind: &'static str, text: String) -> Response {
    let headers: [(HeaderName, &str); 5] = [
        (header::CONTENT_TYPE, kind),
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "public, max-age=300"),
    ];
    (StatusCode::OK, headers, text).into_response()
}

pub(crate) fn router(operator: &Operator, retention: Duration) -> Router<Arc<AppState>> {
    let html = |title, body| page(title, body, operator, retention);
    [
        ("/privacy", "text/html; charset=utf-8", html("Privacy policy", include_str!("pages/privacy.html"))),
        ("/terms", "text/html; charset=utf-8", html("Terms of use", include_str!("pages/terms.html"))),
        (
            "/delete-account",
            "text/html; charset=utf-8",
            html("Delete your account", include_str!("pages/delete-account.html")),
        ),
        ("/pages/page.css", "text/css; charset=utf-8", CSS.into()),
        ("/pages/icon.svg", "image/svg+xml", ICON.into()),
        ("/pages/delete-account.js", "text/javascript; charset=utf-8", DELETE_ACCOUNT_JS.into()),
    ]
    .into_iter()
    .fold(Router::new(), |router, (path, kind, text)| router.route(path, get(async move || answer(kind, text))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_in_the_pages_is_filled_in() {
        let operator = Operator {
            name: "Ann & Co <x>".into(),
            contact: "ann@example.com".into(),
            hosting: "On a shelf at Ann's.".into(),
        };
        for body in [
            include_str!("pages/privacy.html"),
            include_str!("pages/terms.html"),
            include_str!("pages/delete-account.html"),
        ] {
            let html = page("Title", body, &operator, Duration::from_secs(30 * 24 * 3600));
            assert!(!html.contains("{{"), "{html}");
            assert!(html.contains("Ann &amp; Co &lt;x&gt;") && !html.contains("<x>"));
            assert!(html.contains("mailto:ann@example.com"));
        }
        let privacy = page("", include_str!("pages/privacy.html"), &operator, Duration::from_secs(30 * 24 * 3600));
        assert!(privacy.contains("30 days at most") && privacy.contains("On a shelf at Ann&#39;s."));
    }

    /// The page makes the same key and signs the same bytes as the apps do.
    #[test]
    fn the_page_signs_what_the_server_checks() {
        let signed = messenger_protocol::auth::delete_account_payload("ann", 5);
        assert_eq!(signed[0], 0xff);
        let label = "messenger delete account v1";
        assert!(signed[1..].starts_with(label.as_bytes()));
        assert!(DELETE_ACCOUNT_JS.contains(&format!("utf8(\"{label}\")")));
    }
}
