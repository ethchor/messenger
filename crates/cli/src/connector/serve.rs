//! The conversation with a Claude app, over this program's input and output:
//! one JSON message a line, and nothing else on the output.
//!
//! What this program says about itself, it answers at once. Tools run one
//! after the other on a thread of their own, each opening what's kept here
//! anew, since every Claude app runs a program like this one. In between, it
//! looks for messages now and then, so it doesn't fall behind.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, TryRecvError},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::Result;
use messenger_core::{Client, Error, Freshness, SyncReport};
use messenger_protocol::mcp::{self, Call, Received};
use serde_json::Value;

use super::{code_for, let_in, page, Place, Shown, Visit, LOOK};

/// How long a tool waits for the latest messages, and for another Claude app
/// to be done here.
const PATIENCE: Duration = Duration::from_secs(20);
/// How often it looks for messages when nobody asks for any, and while
/// something is waiting to go out.
const EVERY: Duration = Duration::from_secs(10 * 60);
const WHILE_UNSENT: Duration = Duration::from_secs(10);
/// How soon after it was started.
const AT_FIRST: Duration = Duration::from_secs(3);
/// Tools that read right after each other don't each ask the server.
const STILL_FRESH: Duration = Duration::from_secs(3);
/// How long it keeps looking for the answer to a code every other second,
/// and when the page with the code may be opened again.
const LOOK_FOR: Duration = Duration::from_secs(15 * 60);
const OPEN_AGAIN: Duration = Duration::from_secs(2 * 60);

type Outcome = std::result::Result<String, String>;

/// This program's output, and who still waits for something on it.
#[derive(Default)]
struct Out {
    /// By request id: whether the answer is still wanted.
    asked: Mutex<HashMap<String, bool>>,
    /// Nobody's there any more.
    closed: AtomicBool,
}

impl Out {
    fn asked(&self) -> MutexGuard<'_, HashMap<String, bool>> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn say(&self, answer: &Value) {
        let mut line = answer.to_string();
        line.push('\n');
        let mut out = std::io::stdout().lock();
        if out.write_all(line.as_bytes()).and_then(|()| out.flush()).is_err() {
            self.closed.store(true, Ordering::Relaxed);
        }
    }

    fn wanted(&self, id: &Value) -> bool {
        self.asked().get(&id.to_string()).copied().unwrap_or(false)
    }

    fn answer(&self, call: &Call, outcome: Outcome) {
        if self.asked().remove(&call.id.to_string()) == Some(true) {
            self.say(&call.answer(outcome));
        }
    }
}

pub fn serve(place: Place, read_only: bool) -> Result<()> {
    let server = mcp::Server {
        version: env!("CARGO_PKG_VERSION").into(),
        instructions: mcp::INSTRUCTIONS.into(),
        tools: mcp::tools(!read_only),
    };
    let out = Arc::new(Out::default());
    let (calls, queue) = mpsc::channel();
    let worker = {
        let out = out.clone();
        thread::spawn(move || Worker::new(place, out).work(&queue))
    };
    let mut session = mcp::Session::default();
    let mut input = BufReader::new(std::io::stdin().lock());
    let mut line = Vec::new();
    while !out.closed.load(Ordering::Relaxed) {
        line.clear();
        if !input.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        if text.trim().is_empty() {
            continue;
        }
        match server.receive(&mut session, text.trim()) {
            Received::Answer(answer) => out.say(&answer),
            Received::Call(call) => {
                out.asked().insert(call.id.to_string(), true);
                if calls.send(call).is_err() {
                    break;
                }
            }
            Received::Cancelled(id) => {
                if let Some(wanted) = out.asked().get_mut(&id.to_string()) {
                    *wanted = false;
                }
            }
            Received::Nothing => {}
        }
    }
    // Claude is done. What it asked before that is still answered.
    out.closed.store(true, Ordering::Relaxed);
    drop(calls);
    let _ = worker.join();
    Ok(())
}

type Heard = Receiver<messenger_core::Result<SyncReport>>;

struct Worker {
    place: Place,
    out: Arc<Out>,
    /// A sync that's still going on. What's kept here stays open for it.
    syncing: Option<(Arc<Visit>, Heard)>,
    synced: Option<Instant>,
    next_sync: Instant,
    /// When the page with the code was last opened, and until when to keep
    /// looking for the answer.
    page_opened: Option<Instant>,
    looking_until: Option<Instant>,
}

impl Worker {
    fn new(place: Place, out: Arc<Out>) -> Self {
        let next_sync = Instant::now() + AT_FIRST;
        Self { place, out, syncing: None, synced: None, next_sync, page_opened: None, looking_until: None }
    }

    fn work(mut self, queue: &Receiver<Call>) {
        loop {
            match queue.recv_timeout(self.next_look().saturating_duration_since(Instant::now())) {
                Ok(call) => {
                    if self.out.wanted(&call.id) {
                        let outcome = self.run(&call);
                        self.out.answer(&call, outcome);
                    } else {
                        self.out.asked().remove(&call.id.to_string());
                    }
                }
                Err(RecvTimeoutError::Timeout) => self.in_between(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn next_look(&self) -> Instant {
        let now = Instant::now();
        if self.syncing.is_some() {
            now + Duration::from_secs(1)
        } else if self.looking_until.is_some_and(|until| until > now) {
            now + LOOK
        } else {
            self.next_sync
        }
    }

    fn run(&mut self, call: &Call) -> Outcome {
        let visit = self.enter()?;
        if !connected(&visit.client)? {
            self.connect(&visit)?;
        }
        let reads = !mcp::SENDING_TOOLS.contains(&call.tool.as_str());
        let fresh = if reads && self.synced.is_some_and(|at| at.elapsed() < STILL_FRESH) {
            Freshness::UpToDate
        } else {
            self.sync(&visit, PATIENCE)
        };
        if !connected(&visit.client)? {
            return Err(
                "The person ended this connection in Messenger, and what it had is gone from this computer. If \
                        they want Claude to see their chats again, try again and they can connect it anew."
                    .into(),
            );
        }
        let outcome = visit.client.run_tool(&call.tool, &call.arguments, fresh);
        self.plan(&visit.client);
        outcome
    }

    /// Opens what's kept here, unless a sync has it open still.
    fn enter(&self) -> std::result::Result<Arc<Visit>, String> {
        if let Some((visit, _)) = &self.syncing {
            return Ok(visit.clone());
        }
        match self.place.visit(PATIENCE) {
            Ok(Some(visit)) => Ok(Arc::new(visit)),
            Ok(None) => {
                Err("Another Claude app on this computer is using this connection right now. Try again in a moment."
                    .into())
            }
            Err(e) => Err(format!(
                "What this connection keeps on this computer can't be opened: {e:#}. If trying again doesn't help, \
                 the person can start over: remove this computer in Messenger, under Linked devices, delete the \
                 folder {}, and ask Claude again.",
                self.place.dir.display()
            )),
        }
    }

    /// Fetches what's new, for at most `patience`. What takes longer goes on
    /// by itself.
    fn sync(&mut self, visit: &Arc<Visit>, patience: Duration) -> Freshness {
        let heard = match self.syncing.take() {
            Some((_, heard)) => heard,
            None => {
                let (say, heard) = mpsc::channel();
                let visit = visit.clone();
                thread::spawn(move || {
                    let _ = say.send(visit.client.sync(0));
                });
                heard
            }
        };
        match heard.recv_timeout(patience) {
            Ok(result) => self.heard(result),
            Err(RecvTimeoutError::Timeout) => {
                self.syncing = Some((visit.clone(), heard));
                Freshness::CatchingUp
            }
            Err(RecvTimeoutError::Disconnected) => Freshness::Offline,
        }
    }

    fn heard(&mut self, result: messenger_core::Result<SyncReport>) -> Freshness {
        match result {
            Ok(_) => {
                self.synced = Some(Instant::now());
                Freshness::UpToDate
            }
            // The connection was ended: whoever asks sees that next.
            Err(Error::NotRegistered) => Freshness::UpToDate,
            Err(e) => {
                eprintln!("messenger: {e}");
                Freshness::Offline
            }
        }
    }

    /// When to look for messages next.
    fn plan(&mut self, client: &Client) {
        let unsent = client.waiting_to_send().unwrap_or(false);
        self.next_sync = Instant::now() + if unsent { WHILE_UNSENT } else { EVERY };
    }

    /// Nobody is asking for anything.
    fn in_between(&mut self) {
        if let Some((visit, heard)) = self.syncing.take() {
            match heard.try_recv() {
                Ok(result) => {
                    self.heard(result);
                    self.plan(&visit.client);
                }
                Err(TryRecvError::Empty) => self.syncing = Some((visit, heard)),
                Err(TryRecvError::Disconnected) => self.plan(&visit.client),
            }
            return;
        }
        self.next_sync = Instant::now() + EVERY;
        // Before it was ever connected there's nothing to do, and the
        // Keychain isn't asked for a key.
        if !self.place.used() {
            return;
        }
        // Another Claude app may be at it. Then it's looked after.
        let Ok(Some(visit)) = self.place.visit(Duration::ZERO) else { return };
        let visit = Arc::new(visit);
        match visit.client.connection() {
            Ok(Some(_)) => {
                self.sync(&visit, Duration::ZERO);
            }
            Ok(None) => {
                let asking = visit.client.connect_code().is_ok_and(|code| code.is_some());
                if asking && visit.client.finish_connect().unwrap_or(false) {
                    self.welcome(&visit.client);
                }
            }
            Err(_) => {}
        }
    }

    /// Shows the code that connects this computer, and waits a while for it
    /// to be approved. `Err` is what to tell Claude meanwhile.
    fn connect(&mut self, visit: &Visit) -> std::result::Result<(), String> {
        let client = &visit.client;
        let problem = |e: Error| match e {
            Error::Network(_) => "Messenger isn't connected to Claude yet, and its server can't be reached to start \
                                  that. Check the internet connection and try again."
                .to_string(),
            e => format!("Messenger isn't connected to Claude yet, and connecting it didn't work: {e}."),
        };
        // The answer may have come while nobody was looking.
        let waiting = client.connect_code().map_err(problem)?.is_some();
        if waiting && client.finish_connect().unwrap_or(false) {
            self.welcome(client);
            return Ok(());
        }
        let (code, good_until_ms) = code_for(client, &self.place.name).map_err(problem)?;
        page::show(&self.place.dir, &Shown::Code { code: &code, good_until_ms }).map_err(|e| format!("{e:#}"))?;
        let mut opened = true;
        if self.page_opened.is_none_or(|at| at.elapsed() > OPEN_AGAIN) {
            opened = self.place.browser && page::open(&self.place.dir);
            self.page_opened = Some(Instant::now());
        }
        self.looking_until = Some(Instant::now() + LOOK_FOR);
        while self.page_opened.is_some_and(|at| at.elapsed() < self.place.wait)
            && !self.out.closed.load(Ordering::Relaxed)
        {
            thread::sleep(LOOK.min(self.place.wait));
            // What isn't an answer, or no network just now, changes nothing.
            if client.finish_connect().unwrap_or(false) {
                self.welcome(client);
                return Ok(());
            }
        }
        let steps = "open Messenger on their phone, go to You › Linked devices › Connect Claude, scan the code, and \
                     pick the chats Claude may see";
        Err(if opened {
            format!(
                "Messenger isn't connected to Claude yet. A page with a code is open in the browser on this computer. \
                 Ask the person to {steps}. Try again once they have."
            )
        } else {
            format!(
                "Messenger isn't connected to Claude yet. There's a page with a code at {}, which the person can open \
                 in a browser; in a terminal, `{} connect` shows the same code. Ask them to {steps}. Try again once \
                 they have.",
                page::path(&self.place.dir).display(),
                self.place.itself
            )
        })
    }

    /// It's connected.
    fn welcome(&mut self, client: &Client) {
        self.looking_until = None;
        self.page_opened = None;
        let username = client.connection().ok().flatten().map(|c| c.username).unwrap_or_default();
        if let Err(e) = page::show(&self.place.dir, &Shown::Connected { username: &username }) {
            eprintln!("messenger: {e:#}");
        }
        let_in(client);
        self.plan(client);
    }
}

fn connected(client: &Client) -> std::result::Result<bool, String> {
    client.connection().map(|c| c.is_some()).map_err(|e| format!("That didn't work: {e}."))
}
