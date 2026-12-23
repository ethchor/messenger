//! The page with the code that connects Claude, for the browser, and the
//! same code for a terminal.
//!
//! It's a file rather than a small web server, so nothing listens on this
//! computer. A script next to it says how things stand; the page reads that
//! every other second, and shows itself anew when it changed.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{anyhow, Context, Result};
use qrcodegen::{QrCode, QrCodeEcc};

const PAGE: &str = "connect.html";
const STATE: &str = "connect-state.js";

/// What the page shows.
pub enum Shown<'a> {
    Code { code: &'a str, good_until_ms: i64 },
    Connected { username: &'a str },
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join(PAGE)
}

/// Writes the page, or changes the one that's open.
pub fn show(dir: &Path, shown: &Shown<'_>) -> Result<()> {
    let (state, body) = match shown {
        Shown::Code { code, good_until_ms } => (format!("code {good_until_ms}"), waiting(code, *good_until_ms)?),
        Shown::Connected { username } => (format!("connected {username}"), connected(username)),
    };
    let html =
        format!("{HEAD}<body data-state=\"{}\">\n{body}\n<script>{WATCH}</script>\n</body>\n</html>\n", escape(&state));
    // The page first: what's open reads the other one to know there's news.
    write(&dir.join(PAGE), html.as_bytes())?;
    write(&dir.join(STATE), format!("window.connectState = {};\n", serde_json::json!(state)).as_bytes())
}

pub fn remove(dir: &Path) {
    for file in [PAGE, STATE] {
        let _ = std::fs::remove_file(dir.join(file));
    }
}

/// All at once, so a browser never reads half of it.
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let part = path.with_extension("part");
    std::fs::write(&part, bytes)
        .and_then(|()| std::fs::rename(&part, path))
        .with_context(|| format!("writing {}", path.display()))
}

/// Opens the page in the person's browser. `false` if there's no screen here
/// to open it on, or nothing to open it with.
pub fn open(dir: &Path) -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    if set("SSH_CONNECTION") {
        return false;
    }
    let mut command = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", ""]);
        command
    } else if set("DISPLAY") || set("WAYLAND_DISPLAY") {
        Command::new("xdg-open")
    } else {
        return false;
    };
    // Its output isn't ours: Claude reads that.
    command.arg(path(dir)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if cfg!(target_os = "macos") {
        return command.status().is_ok_and(|status| status.success());
    }
    // Some of these stay until the browser is closed.
    command.spawn().is_ok()
}

fn qr(code: &str) -> Result<QrCode> {
    QrCode::encode_text(code, QrCodeEcc::Medium).map_err(|e| anyhow!("making the code: {e:?}"))
}

/// The code for a terminal: black on white whatever its colours are, two
/// rows to a line.
pub fn for_terminal(code: &str) -> Result<String> {
    const QUIET: i32 = 2;
    let qr = qr(code)?;
    let dark = |x: i32, y: i32| qr.get_module(x - QUIET, y - QUIET);
    let size = qr.size() + 2 * QUIET;
    let mut out = String::new();
    for y in (0..size).step_by(2) {
        out += "\x1b[38;5;16m\x1b[48;5;231m";
        for x in 0..size {
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out += "\x1b[0m\n";
    }
    Ok(out)
}

fn svg(code: &str) -> Result<String> {
    const QUIET: i32 = 4;
    let qr = qr(code)?;
    let size = qr.size() + 2 * QUIET;
    let mut dark = String::new();
    for y in 0..qr.size() {
        for x in 0..qr.size() {
            if qr.get_module(x, y) {
                write!(dark, "M{} {}h1v1h-1z", x + QUIET, y + QUIET)?;
            }
        }
    }
    Ok(format!(
        "<svg viewBox=\"0 0 {size} {size}\" role=\"img\" aria-label=\"The code to scan\" shape-rendering=\"crispEdges\">\
         <rect width=\"{size}\" height=\"{size}\" fill=\"#fff\"/><path d=\"{dark}\" fill=\"#000\"/></svg>"
    ))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn waiting(code: &str, good_until_ms: i64) -> Result<String> {
    Ok(format!(
        r#"<main data-until="{good_until_ms}">
  <h1>Connect Claude to Messenger</h1>
  <p class="lead">Claude will see only the chats you pick, and you can end it at any time.</p>
  <div class="code">{}</div>
  <ol>
    <li>Open Messenger on your phone.</li>
    <li>Go to <b>You › Linked devices › Connect Claude</b>.</li>
    <li>Scan this code, and pick the chats.</li>
  </ol>
  <details>
    <summary>Is Messenger on this computer too?</summary>
    <p>Copy this, and paste it in the same place there.</p>
    <textarea readonly rows="3" aria-label="The code as text" onfocus="this.select()">{}</textarea>
  </details>
  <p class="old">This code is no longer good. Ask Claude for your chats again, and a new one opens.</p>
</main>"#,
        svg(code)?,
        escape(code)
    ))
}

fn connected(username: &str) -> String {
    format!(
        r#"<main>
  <h1>Claude is connected</h1>
  <p class="lead">It can see the chats you picked, as <b>@{}</b>. Leave Messenger open on your phone for a moment while they open.</p>
  <p>You can close this page and go back to Claude. To change the chats or end it, go to <b>You › Linked devices</b> in Messenger.</p>
</main>"#,
        escape(username)
    )
}

const HEAD: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex">
<title>Connect Claude to Messenger</title>
<style>
  :root { color-scheme: light dark; --paper: #faf7f2; --card: #fff; --ink: #1d1b18; --soft: #6b655c; --line: #e6dfd4; }
  @media (prefers-color-scheme: dark) {
    :root { --paper: #171614; --card: #22201d; --ink: #f3efe8; --soft: #a8a196; --line: #36322d; }
  }
  * { box-sizing: border-box; }
  body { margin: 0; min-height: 100vh; display: grid; place-items: center; padding: 24px; background: var(--paper);
    color: var(--ink); font: 17px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif; }
  main { width: 100%; max-width: 440px; padding: 32px; background: var(--card); border: 1px solid var(--line);
    border-radius: 24px; }
  h1 { margin: 0 0 8px; font-size: 26px; line-height: 1.2; letter-spacing: -0.01em; }
  .lead { margin: 0 0 20px; color: var(--soft); }
  .code svg { display: block; width: 100%; max-width: 320px; margin: 0 auto; border-radius: 12px; }
  ol { margin: 20px 0; padding-left: 22px; }
  li { margin: 4px 0; }
  details { border-top: 1px solid var(--line); padding-top: 16px; color: var(--soft); font-size: 15px; }
  summary { cursor: pointer; }
  textarea { width: 100%; padding: 10px; border: 1px solid var(--line); border-radius: 10px; resize: none;
    background: var(--paper); color: var(--ink); font: 13px/1.4 ui-monospace, Menlo, monospace; }
  .old, .over .code, .over ol, .over details, .over .lead { display: none; }
  .over .old { display: block; margin: 0; }
</style>
</head>
"#;

const WATCH: &str = r#"
  const main = document.querySelector("main");
  setInterval(() => {
    if (Number(main.dataset.until) < Date.now()) main.classList.add("over");
    const news = document.createElement("script");
    news.src = "connect-state.js?" + Date.now();
    news.onload = () => {
      news.remove();
      if (window.connectState && window.connectState !== document.body.dataset.state) location.reload();
    };
    news.onerror = () => news.remove();
    document.body.append(news);
  }, 2000);
"#;

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "messenger-connect:q83vEjRWeJCrze8SNFZ4kKvN7xI0VniQq83vEjRWeJA:https://chat.example.org";

    #[test]
    fn the_page_shows_the_code_then_that_it_worked() {
        let dir = tempfile::tempdir().unwrap();
        show(dir.path(), &Shown::Code { code: CODE, good_until_ms: 1_798_016_400_000 }).unwrap();
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
        let page = read(PAGE);
        assert!(page.contains(CODE) && page.contains("<svg") && page.contains("Linked devices"));
        // What the script says is what this page was made for.
        assert!(page.contains("data-state=\"code 1798016400000\""));
        assert_eq!(read(STATE), "window.connectState = \"code 1798016400000\";\n");
        show(dir.path(), &Shown::Connected { username: "alice" }).unwrap();
        let page = read(PAGE);
        assert!(page.contains("@alice") && !page.contains(CODE), "the code is gone from the disk");
        assert_eq!(read(STATE), "window.connectState = \"connected alice\";\n");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
        remove(dir.path());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn the_code_reads_in_a_terminal() {
        let text = for_terminal(CODE).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        // Every line is as wide, in colours of its own.
        let width = |line: &str| {
            line.trim_start_matches("\x1b[38;5;16m\x1b[48;5;231m").trim_end_matches("\x1b[0m").chars().count()
        };
        assert!(lines.iter().all(|l| width(l) == width(lines[0])));
        assert!(lines.len() * 2 >= width(lines[0]));
        // A finder pattern's top edge starts right after the quiet zone.
        assert!(lines[1].contains("  █▀▀▀▀▀█"), "{text}");
    }
}
