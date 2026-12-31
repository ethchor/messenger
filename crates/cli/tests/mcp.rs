//! `messenger mcp` as Claude's apps run it: the real program, over its input
//! and output, against a real server.

use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use messenger_core::Client;
use messenger_protocol::mcp::{CURRENT, EARLIER};
use serde_json::{json, Value};
use tempfile::TempDir;

/// Long enough for a slow machine, not for something that hangs.
const SOON: Duration = Duration::from_secs(40);

struct Net {
    url: String,
    dir: TempDir,
    _runtime: tokio::runtime::Runtime,
}

impl Net {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let config = messenger_server::Config {
            db_path: dir.path().join("server.db"),
            retention: Duration::from_secs(3600),
            push: Default::default(),
            blobs: Default::default(),
            rate_limits: false,
            invite_only: false,
            calls: None,
            operator: None,
            reports_to: None,
            apps: Default::default(),
        };
        runtime.spawn(messenger_server::serve(listener, config, std::future::pending()));
        Self { url, dir, _runtime: runtime }
    }

    fn person(&self, name: &str) -> Arc<Client> {
        let client = Client::open(self.dir.path().join(name), &self.url).unwrap();
        client.register(name).unwrap();
        Arc::new(client)
    }

    /// Where the program keeps its things.
    fn data(&self) -> PathBuf {
        self.dir.path().join("Claude's folder")
    }

    fn program(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_messenger"));
        command.arg("mcp").args(["--server", &self.url, "--no-browser", "--name", "Claude on a Mac"]);
        // Never the Keychain of whoever runs the tests.
        command.arg("--data").arg(self.data()).arg("--key-file").arg(self.dir.path().join("key"));
        command.args(args);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.program(args).stdin(Stdio::null()).output().unwrap()
    }

    /// The code on the page the program made, once it's there.
    fn code(&self) -> String {
        let page = self.data().join("connect.html");
        let started = Instant::now();
        loop {
            let html = std::fs::read_to_string(&page).unwrap_or_default();
            if let Some((_, rest)) = html.split_once("messenger-connect:") {
                return format!("messenger-connect:{}", rest.split_once('<').unwrap().0);
            }
            assert!(started.elapsed() < SOON, "no code on the page");
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Someone with Messenger open: it hears of things as they happen.
struct AppOpen {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl AppOpen {
    fn of(client: &Arc<Client>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (client, asked) = (client.clone(), stop.clone());
        let thread = thread::spawn(move || {
            while !asked.load(Ordering::Relaxed) {
                client.sync(500).unwrap();
            }
        });
        Self { stop, thread: Some(thread) }
    }
}

impl Drop for AppOpen {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A Claude app, with the program running.
struct Claude {
    child: Child,
    input: Option<ChildStdin>,
    output: Receiver<Value>,
    current: bool,
    last_id: i64,
}

impl Claude {
    fn start(net: &Net, args: &[&str], current: bool) -> Self {
        let mut child = net.program(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (say, output) = mpsc::channel();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        thread::spawn(move || {
            for line in lines {
                let line = line.unwrap();
                let message = serde_json::from_str(&line).unwrap_or_else(|_| panic!("not JSON on the output: {line}"));
                let _ = say.send(message);
            }
        });
        let input = child.stdin.take();
        let mut claude = Self { child, input, output, current, last_id: 0 };
        if current {
            let found = claude.ask("server/discover", json!({}));
            assert!(found["result"]["supportedVersions"].as_array().unwrap().contains(&json!(CURRENT)));
        } else {
            let hello = json!({ "protocolVersion": EARLIER[0], "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } });
            assert_eq!(claude.ask("initialize", hello)["result"]["protocolVersion"], EARLIER[0]);
            claude.write(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        }
        claude
    }

    fn write(&mut self, message: &Value) {
        let input = self.input.as_mut().unwrap();
        input.write_all(format!("{message}\n").as_bytes()).unwrap();
        input.flush().unwrap();
    }

    fn send(&mut self, method: &str, mut params: Value) -> i64 {
        self.last_id += 1;
        if self.current {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": CURRENT,
                "io.modelcontextprotocol/clientCapabilities": {},
            });
        }
        self.write(&json!({ "jsonrpc": "2.0", "id": self.last_id, "method": method, "params": params }));
        self.last_id
    }

    fn hear(&self) -> Value {
        self.output.recv_timeout(SOON).expect("no answer")
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        let answer = self.hear();
        assert_eq!(answer["id"], json!(id));
        answer
    }

    /// Runs a tool. `Err` is what it says went wrong.
    fn tool(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        let answer = self.ask("tools/call", json!({ "name": name, "arguments": arguments }));
        assert_eq!(answer["result"].get("resultType").is_some(), self.current, "{answer}");
        outcome(&answer)
    }

    /// Closes the program's input, as an app does when it's done with it.
    fn end(mut self) -> Vec<Value> {
        drop(self.input.take());
        let started = Instant::now();
        while self.child.try_wait().unwrap().is_none() {
            assert!(started.elapsed() < SOON, "it doesn't stop");
            thread::sleep(Duration::from_millis(20));
        }
        assert!(self.child.wait().unwrap().success());
        self.output.iter().collect()
    }
}

impl Drop for Claude {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn outcome(answer: &Value) -> Result<Value, String> {
    let text = answer["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{answer}"));
    if answer["result"]["isError"] == json!(true) {
        return Err(text.to_string());
    }
    Ok(serde_json::from_str(text).unwrap())
}

fn names(chats: &Value) -> Vec<&str> {
    chats["chats"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect()
}

fn texts(client: &Client, chat: &str) -> Vec<String> {
    client.messages(chat, 50).unwrap().into_iter().filter(|m| !m.system).map(|m| m.text).collect()
}

/// Two people in a group; the first approves whatever code the program shows.
fn a_group(net: &Net) -> (Arc<Client>, Arc<Client>, String) {
    let (alice, bob) = (net.person("alice"), net.person("bob"));
    let design = alice.create_group("Design", &["bob".into()], "").unwrap();
    for client in [&bob, &alice, &bob] {
        client.sync(0).unwrap();
    }
    bob.send_text(&design, "Blue or green?", None).unwrap();
    alice.sync(0).unwrap();
    (alice, bob, design)
}

#[test]
fn it_says_what_it_is_without_touching_anything() {
    let net = Net::new();
    for current in [true, false] {
        let mut claude = Claude::start(&net, &[], current);
        let list = claude.ask("tools/list", json!({}));
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 7);
        drop(claude);
        let mut reading = Claude::start(&net, &["--read-only"], current);
        assert_eq!(reading.ask("tools/list", json!({}))["result"]["tools"].as_array().unwrap().len(), 4);
        let refused = reading.ask("tools/call", json!({ "name": "send_message", "arguments": {} }));
        assert_eq!(refused["error"]["code"], -32602);
        assert!(reading.end().is_empty());
    }
    assert!(!net.data().exists(), "nothing is kept before there's something to keep");
    let status = net.run(&["status"]);
    assert!(String::from_utf8(status.stdout).unwrap().contains("isn't connected"));
    assert!(!net.data().exists());
}

#[test]
fn it_connects_reads_and_sends() {
    let net = Net::new();
    let (alice, bob, design) = a_group(&net);
    let _open = AppOpen::of(&alice);

    // The first tool shows the code, and waits a while for it to be approved.
    let mut claude = Claude::start(&net, &[], true);
    let first = claude.send("tools/call", json!({ "name": "list_chats" }));
    let code = net.code();
    alice.approve_connector(&code, std::slice::from_ref(&design), true, true).unwrap();
    let answer = claude.hear();
    assert_eq!(answer["id"], json!(first));
    assert_eq!(names(&outcome(&answer).unwrap()), ["Design"], "it goes on right where it was");
    let page = std::fs::read_to_string(net.data().join("connect.html")).unwrap();
    assert!(page.contains("@alice") && !page.contains(&code));

    let read = claude.tool("read_chat", json!({ "chat": "Design" })).unwrap();
    assert_eq!(read["messages"].as_array().unwrap().last().unwrap()["text"], "Blue or green?");
    let sent = claude.tool("send_message", json!({ "chat": "Design", "text": "Green" })).unwrap();
    assert_eq!(sent["sent"], true);
    bob.sync(0).unwrap();
    let last = bob.messages(&design, 1).unwrap().remove(0);
    assert_eq!((last.sender.as_str(), last.text.as_str(), last.via.as_deref()), ("alice", "Green", Some("Claude")));
    assert!(claude.tool("send_message", json!({ "chat": "Design" })).unwrap_err().contains("missing field `text`"));
    drop(claude);

    // What's kept can't be read by anyone who comes across it.
    let db = std::fs::read(net.data().join("messenger.db")).unwrap();
    assert!(!db.starts_with(b"SQLite format 3") && !db.windows(5).any(|w| w == b"Green"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&net.data()), mode(&net.dir.path().join("key"))), (0o700, 0o600));
    }

    // Another Claude app at the same time, which opens the old way, and only
    // reads. They take turns.
    let mut desktop = Claude::start(&net, &["--read-only"], false);
    let mut code = Claude::start(&net, &[], true);
    for n in 0..2 {
        bob.send_text(&design, &format!("Message {n}"), None).unwrap();
        desktop.send("tools/call", json!({ "name": "read_chat", "arguments": { "chat": "Design" } }));
        code.send("tools/call", json!({ "name": "read_chat", "arguments": { "chat": "Design" } }));
        for claude in [&desktop, &code] {
            let read = outcome(&claude.hear()).unwrap();
            assert_eq!(read["messages"].as_array().unwrap().last().unwrap()["text"], format!("Message {n}"));
            thread::sleep(Duration::from_millis(10));
        }
        // Past the moment in which it doesn't ask the server again.
        thread::sleep(Duration::from_millis(3_100));
    }
    drop((desktop, code));

    let status = String::from_utf8(net.run(&["status"]).stdout).unwrap();
    assert!(status.contains("@alice, to read and send") && status.contains("  Design"), "{status}");
    let again = String::from_utf8(net.run(&["connect"]).stdout).unwrap();
    assert!(again.contains("already"), "{again}");

    // Ended from here: it's gone from here, and off the list there.
    let forgotten = net.run(&["forget"]);
    assert!(forgotten.status.success(), "{forgotten:?}");
    assert!(!net.data().join("messenger.db").exists() && !net.dir.path().join("key").exists());
    let started = Instant::now();
    while !alice.connectors().unwrap().is_empty() {
        assert!(started.elapsed() < SOON);
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(texts(&alice, &design).len(), 4);
}

#[test]
fn it_says_what_to_do_until_its_connected() {
    let net = Net::new();
    let (alice, _bob, design) = a_group(&net);
    let mut claude = Claude::start(&net, &["--wait", "0"], false);
    let problem = claude.tool("read_chat", json!({ "chat": "Design" })).unwrap_err();
    assert!(problem.contains("isn't connected to Claude yet") && problem.contains("Linked devices"), "{problem}");
    assert!(problem.contains("connect.html"), "with no browser to open it in, it says where: {problem}");
    assert!(!problem.contains("messenger-connect:"), "the code doesn't go through Claude");
    let code = net.code();
    assert!(claude.tool("list_chats", json!({})).is_err());
    assert_eq!(net.code(), code, "a page that's open stays right");

    // Approved while nobody asks: the page says so by itself, and the next
    // tool just works.
    let open = AppOpen::of(&alice);
    alice.approve_connector(&code, std::slice::from_ref(&design), false, true).unwrap();
    let started = Instant::now();
    while !std::fs::read_to_string(net.data().join("connect.html")).unwrap().contains("@alice") {
        assert!(started.elapsed() < SOON);
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(names(&claude.tool("list_chats", json!({})).unwrap()), ["Design"]);
    let problem = claude.tool("send_message", json!({ "chat": "Design", "text": "x" })).unwrap_err();
    assert!(problem.contains("may only read"), "{problem}");

    // Ended in the app: it's gone here, and Claude is told once.
    let id = alice.connectors().unwrap()[0].id.clone();
    alice.remove_connector(&id).unwrap();
    thread::sleep(Duration::from_millis(3_500));
    let problem = claude.tool("list_chats", json!({})).unwrap_err();
    assert!(problem.contains("ended this connection"), "{problem}");
    let problem = claude.tool("list_chats", json!({})).unwrap_err();
    assert!(problem.contains("isn't connected to Claude yet"), "{problem}");
    assert_ne!(net.code(), code);
    drop(open);
}

#[test]
fn it_stops_when_it_should() {
    let net = Net::new();
    let (alice, _bob, design) = a_group(&net);
    let open = AppOpen::of(&alice);
    let mut claude = Claude::start(&net, &[], true);
    claude.send("tools/call", json!({ "name": "list_chats" }));
    let (skipped, kept) = (2 + 1, 2 + 2);
    assert_eq!(claude.send("tools/call", json!({ "name": "list_chats" })), skipped);
    assert_eq!(claude.send("tools/call", json!({ "name": "list_chats" })), kept);
    claude.write(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": skipped } }));
    alice.approve_connector(&net.code(), &[design], true, true).unwrap();
    // Nobody waits for the cancelled one; what was asked before the end is
    // still answered.
    let answers = claude.end();
    let ids: Vec<i64> = answers.iter().map(|a| a["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, [2, kept]);
    assert!(answers.iter().all(|a| names(&outcome(a).unwrap()) == ["Design"]), "{answers:?}");
    drop(open);
}
