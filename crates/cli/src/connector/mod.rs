//! `messenger mcp`: Claude's way into Messenger on this computer.
//!
//! Claude Code or Claude Desktop starts this program and talks to it over its
//! input and output (serve.rs). It's a small device of its person's own, in
//! the chats they picked for it and no others: see connector.rs in
//! messenger-core, and docs/TEAMS.md.

mod key;
mod page;
mod serve;

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{bail, Context, Result};
use messenger_core::{Client, FolderLock};

use key::Key;
use page::Shown;

const HOUR_MS: i64 = 3_600_000;
/// How long a code is shown. It's good for a day; one that's about to run out
/// helps nobody.
const CODE_GOOD_MS: i64 = 23 * HOUR_MS;
/// How often to look for the answer to it.
const LOOK: Duration = Duration::from_secs(2);

#[derive(Debug, clap::Args)]
pub struct Args {
    /// The server your account is on.
    #[arg(long, env = "MESSENGER_CONNECTOR_SERVER", default_value = "https://qchat.qwantarc.com")]
    server: String,
    /// Offer Claude only the tools that read.
    #[arg(long)]
    read_only: bool,
    /// Where this connection keeps its copy of the chats. By default a folder
    /// among your applications' data.
    #[arg(long, env = "MESSENGER_CONNECTOR_DATA")]
    data: Option<PathBuf>,
    /// Keep the key to that copy in this file, instead of in the Mac's
    /// Keychain.
    #[arg(long)]
    key_file: Option<PathBuf>,
    /// What this connection is called in the app.
    #[arg(long)]
    name: Option<String>,
    /// Don't open the page with the code in a browser; say where it is.
    #[arg(long)]
    no_browser: bool,
    /// How many seconds a tool waits for the code to be approved.
    #[arg(long, default_value_t = 50, hide = true)]
    wait: u64,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, clap::Subcommand)]
enum Command {
    /// Connect this computer: shows a code to scan in Messenger.
    Connect,
    /// What this computer is connected to.
    Status,
    /// End the connection, and erase what it has here.
    Forget,
}

/// Where a connection lives, and how it's to behave.
struct Place {
    dir: PathBuf,
    server: String,
    key: Key,
    name: String,
    browser: bool,
    wait: Duration,
}

/// What's kept here, open. Nobody else has it meanwhile.
struct Visit {
    client: Client,
    // After the client, so it's closed first.
    _lock: FolderLock,
}

impl Place {
    fn new(args: &Args) -> Result<Self> {
        let dir = args.data.clone().map_or_else(usual_dir, Ok)?;
        Ok(Self {
            key: Key::of(&dir, args.key_file.clone()),
            server: args.server.clone(),
            name: args.name.clone().unwrap_or_else(|| format!("Claude on {}", computer_name())),
            browser: !args.no_browser,
            wait: Duration::from_secs(args.wait),
            dir,
        })
    }

    /// Whether anything was ever kept here.
    fn used(&self) -> bool {
        self.dir.join("messenger.db").exists()
    }

    /// Opens what's here. Every Claude app runs this program, so it waits its
    /// turn, at most `wait`; `None` if it didn't get one.
    fn visit(&self, wait: Duration) -> Result<Option<Visit>> {
        make_private(&self.dir)?;
        let Some(lock) = FolderLock::take(&self.dir, wait)? else { return Ok(None) };
        let open = || -> Result<Client> {
            let key = self.key.get(self.used())?;
            Ok(Client::open_with_key(&self.dir, &self.server, Some(&key))?)
        };
        let client = open().or_else(|_| {
            // Perhaps another program started over, with a new key.
            self.key.doubt();
            open()
        })?;
        Ok(Some(Visit { client, _lock: lock }))
    }

    /// For a command someone typed: waits a little, then says why not.
    fn visit_now(&self) -> Result<Visit> {
        self.visit(Duration::from_secs(20))?
            .context("a Claude app is using this connection right now; try again in a moment")
    }
}

/// The code to show, and until when it's good. One that's waiting already
/// stays, so a page that's open stays right.
fn code_for(client: &Client, name: &str) -> messenger_core::Result<(String, i64)> {
    if let Some((code, made_at)) = client.connect_code()? {
        if now_ms() - made_at < CODE_GOOD_MS {
            return Ok((code, made_at + CODE_GOOD_MS));
        }
    }
    Ok((client.begin_connect(name)?, now_ms() + CODE_GOOD_MS))
}

/// The chats open a moment after the code is approved, as the app brings
/// Claude into them. Waits for that a little.
fn let_in(client: &Client) {
    for _ in 0..10 {
        match client.connection() {
            Ok(Some(c)) if c.chats_joined < c.chats => {}
            _ => return,
        }
        if let Err(e) = client.sync(0) {
            eprintln!("messenger: {e}");
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

pub fn run(args: Args) -> Result<()> {
    let place = Place::new(&args)?;
    match args.command {
        None => serve::serve(place, args.read_only),
        Some(Command::Connect) => connect(&place),
        Some(Command::Status) => status(&place),
        Some(Command::Forget) => forget(&place),
    }
}

fn connect(place: &Place) -> Result<()> {
    let visit = place.visit_now()?;
    let client = &visit.client;
    if let Some(connection) = client.connection()? {
        println!("This computer is connected to @{} already. To start over: messenger mcp forget", connection.username);
        return Ok(());
    }
    let (code, good_until_ms) = code_for(client, &place.name)?;
    page::show(&place.dir, &Shown::Code { code: &code, good_until_ms })?;
    println!("{}", page::for_terminal(&code)?);
    println!("In Messenger, go to You › Linked devices › Connect Claude, and scan this. Or paste it there:");
    println!("  {code}");
    println!("Waiting. It's good for a day, and Ctrl-C stops waiting without losing it.");
    let started = Instant::now();
    while !client.finish_connect().unwrap_or(false) {
        if started.elapsed() > Duration::from_secs(30 * 60) {
            bail!("nobody approved it yet; run this again to go on waiting");
        }
        std::thread::sleep(LOOK);
    }
    let_in(client);
    describe(client)?;
    let username = client.connection()?.map(|c| c.username).unwrap_or_default();
    page::show(&place.dir, &Shown::Connected { username: &username })
}

fn status(place: &Place) -> Result<()> {
    if !place.used() {
        println!("This computer isn't connected. To connect it: messenger mcp connect");
        return Ok(());
    }
    let visit = place.visit_now()?;
    if visit.client.connection()?.is_some() {
        if let Err(e) = visit.client.sync(0) {
            println!("({e})");
        }
    }
    describe(&visit.client)
}

fn describe(client: &Client) -> Result<()> {
    let Some(connection) = client.connection()? else {
        println!("This computer isn't connected. To connect it: messenger mcp connect");
        return Ok(());
    };
    println!(
        "Connected to @{}, to {}.",
        connection.username,
        if connection.may_send { "read and send" } else { "read" }
    );
    if connection.out_of_touch {
        println!(
            "It missed a change to what it may see, and shows nothing until Messenger has been open for a moment."
        );
        return Ok(());
    }
    let chats = client.conversations()?;
    println!("Claude may see {} chats:", connection.chats);
    for chat in &chats {
        println!("  {}", chat.title);
    }
    if connection.chats_joined < connection.chats {
        println!(
            "  and {} more, once Messenger has been open for a moment",
            connection.chats - connection.chats_joined
        );
    }
    Ok(())
}

fn forget(place: &Place) -> Result<()> {
    if !place.used() {
        println!("There's nothing here to forget.");
        return Ok(());
    }
    // If it can't be opened any more, there's still something to erase.
    match place.visit_now() {
        Ok(visit) => {
            let connected = visit.client.connection()?.is_some();
            visit.client.disconnect()?;
            println!(
                "{}",
                if connected { "Disconnected, and erased from this computer." } else { "Erased from this computer." }
            );
        }
        Err(e) if place.key.get(true).is_err() => {
            println!("{e:#}. Erasing it.");
            println!("Remove this connection in Messenger too, under You › Linked devices.");
        }
        Err(e) => return Err(e),
    }
    page::remove(&place.dir);
    for file in ["messenger.db", "messenger.db-wal", "messenger.db-shm"] {
        let _ = std::fs::remove_file(place.dir.join(file));
    }
    place.key.forget()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn make_private(dir: &Path) -> Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).with_context(|| format!("making the folder {}", dir.display()))
}

/// Where applications keep their data on this system.
fn usual_dir() -> Result<PathBuf> {
    let from = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = || from("HOME").context("HOME isn't set; say where with --data");
    Ok(if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support/Messenger Connector")
    } else if cfg!(windows) {
        from("LOCALAPPDATA").context("LOCALAPPDATA isn't set; say where with --data")?.join("Messenger Connector")
    } else {
        from("XDG_DATA_HOME")
            .map_or_else(|| Ok(home()?.join(".local/share")), Ok::<_, anyhow::Error>)?
            .join("messenger-connector")
    })
}

/// What its person calls this computer.
fn computer_name() -> String {
    let said = |command: &str, args: &[&str]| {
        let out = std::process::Command::new(command).args(args).stdin(std::process::Stdio::null()).output().ok()?;
        let name = String::from_utf8(out.stdout).ok()?.trim().to_string();
        (out.status.success() && !name.is_empty()).then_some(name)
    };
    let name = if cfg!(target_os = "macos") {
        said("scutil", &["--get", "ComputerName"])
    } else if cfg!(windows) {
        std::env::var("COMPUTERNAME").ok()
    } else {
        None
    };
    name.or_else(|| said("hostname", &[])).unwrap_or_else(|| "this computer".into())
}
