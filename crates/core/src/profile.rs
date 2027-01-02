//! Profiles: how each person appears to the others. One of the apps' line
//! drawings and an ink colour, both by name, or a photo of their own; and, if
//! they like, a name, their pronouns, what they do, where their clock is, and
//! a status that goes by itself.
//!
//! Ours goes to every chat as a `Profile` message when it changes, and again
//! when we join a chat or someone else does, since newcomers can't read what
//! came before. We keep the newest one of each person. The server sees none
//! of it.
//!
//! **Our own devices** keep one profile between them, as settings (see
//! settings.rs), each part on its own: a phone that lands in another time
//! zone while it's offline doesn't undo the status set on the Mac meanwhile.
//! The one that changes something tells the chats. If two change something at
//! once, the one with the later change hears of the other's, and tells them
//! again with both.
//!
//! **A photo** is a small JPEG, sealed with a key of its own and uploaded as a
//! blob like any attachment; the profile carries the blob id, key and digest.
//! Blobs expire on the server (30 days by default), so ours is uploaded again
//! every two weeks (`refresh_profile_photo`) and shared again.

use std::path::Path;

use messenger_protocol::{
    v1::{
        attachment::Kind as FileKind, content::Body, setting::Kind, Attachment, Content, MemberIdentity,
        Profile as Message, Setting, Status as StatusMessage,
    },
    BLOB_ID_LEN, CONTENT_ID_LEN,
};
use prost::Message as _;
use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    client::{is_one_emoji, leaving, meta_key, queue_content, Client, Ctx},
    keys,
    media::MEDIA_DIR,
    names::{one_line, Names},
    settings,
    store::{self, conversation_kind, latest_only, ConversationRow},
    Error, Result,
};

/// Longest avatar or ink name, and time zone, in bytes.
const MAX_LOOK: usize = 32;
const MAX_ZONE: usize = 64;
/// Longest name, pronouns, title and status, in characters.
const MAX_NAME: usize = 64;
const MAX_PRONOUNS: usize = 32;
const MAX_TITLE: usize = 64;
const MAX_STATUS: usize = 100;
/// Largest profile photo we send or fetch.
pub const MAX_PROFILE_PHOTO_BYTES: u64 = 1024 * 1024;
/// Our photo goes up again after this long, well inside the server's retention.
pub(crate) const PHOTO_REFRESH_MS: i64 = 14 * 24 * 60 * 60 * 1000;

/// How someone appears. What's empty they didn't say.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profile {
    /// A drawing and an ink, by name. Empty means the app's default.
    pub avatar: String,
    pub ink: String,
    /// What they call themselves.
    pub name: String,
    pub pronouns: String,
    /// What they do.
    pub title: String,
    /// Where their clock is, by its IANA name ("Asia/Kolkata").
    pub time_zone: String,
    pub status: Option<Status>,
}

/// What someone's up to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    /// Either of the two may be empty.
    pub emoji: String,
    pub text: String,
    /// When it goes by itself. None: when it's cleared.
    pub until_ms: Option<i64>,
}

/// A person's profile, as last shared with us.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonProfile {
    pub username: String,
    /// What to show for them: their name, or their username if they have
    /// none; both where the name could be someone else we know of.
    pub shown: String,
    /// They have a photo.
    pub has_photo: bool,
    /// Where that is on this device. If it isn't yet, `profile_photo` fetches it.
    pub photo_path: Option<String>,
    pub profile: Profile,
}

// ---- our own ----

/// The parts our profile is kept in: the first byte of a `PROFILE` setting's
/// item. Numbers are never used again for something else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// The drawing and the ink.
    Look = 1,
    /// Changed again each time the photo goes up.
    Photo = 2,
    Name = 3,
    Pronouns = 4,
    Title = 5,
    TimeZone = 6,
    Status = 7,
}

impl Part {
    fn item(self) -> Vec<u8> {
        vec![self as u8]
    }
}

/// Our own profile, put together from its parts. `changed_at_ms` is when any
/// of them last changed: 0 if we never set one.
pub(crate) fn own(conn: &Connection) -> Result<Message> {
    let mut stmt = conn
        .prepare_cached("SELECT value, changed_at FROM settings WHERE kind = ?1 AND length(item) = 1 ORDER BY item")?;
    let parts = stmt
        .query_map(params![Kind::Profile as i32], |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut all = Message::default();
    for (part, changed_at) in parts {
        if Message::decode(part.as_slice()).is_ok() {
            // Each has only its own fields, so nothing overwrites another's.
            all.merge(part.as_slice()).map_err(|e| Error::Storage(format!("our profile: {e}")))?;
        }
        all.changed_at_ms = all.changed_at_ms.max(changed_at);
    }
    Ok(all)
}

/// Changes parts of our profile on all our devices, and tells every chat.
/// Returns whether that changed anything.
fn change(ctx: &Ctx<'_>, parts: Vec<(Part, Message)>) -> Result<bool> {
    let before = own(ctx.conn)?;
    let parts: Vec<_> = parts.into_iter().map(|(p, value)| (Kind::Profile, p.item(), value.encode_to_vec())).collect();
    settings::set_all(ctx, &parts)?;
    if own(ctx.conn)? == before {
        return Ok(false);
    }
    share_everywhere(ctx)?;
    Ok(true)
}

/// Tells every chat how we appear.
pub(crate) fn share_everywhere(ctx: &Ctx<'_>) -> Result<()> {
    for conv in store::conversations(ctx.conn)? {
        if conv.active && conv.kind != conversation_kind::DEVICES && !leaving(ctx.conn, &conv.id)? {
            queue_profile(ctx, &conv)?;
        }
    }
    Ok(())
}

/// Shares our profile in a conversation, if we've set one: when we join, and
/// when someone else joins.
pub(crate) fn share_profile(ctx: &Ctx<'_>, conv: &ConversationRow) -> Result<()> {
    if conv.kind == conversation_kind::DEVICES || own(ctx.conn)?.changed_at_ms == 0 {
        return Ok(());
    }
    queue_profile(ctx, conv)
}

/// Queues our profile for a conversation, replacing one that hasn't gone out.
fn queue_profile(ctx: &Ctx<'_>, conv: &ConversationRow) -> Result<()> {
    store::delete_unsent_latest_only(ctx.conn, &conv.id, latest_only::PROFILE)?;
    let mut ours = own(ctx.conn)?;
    ours.status = ours.status.filter(|s| lasts(s, ctx.now));
    let content = Content {
        id: keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec(),
        sent_at_ms: store::now_ms() as u64,
        body: Some(Body::Profile(ours)),
    };
    let row = queue_content(ctx, conv, &content, false)?;
    store::set_outbox_latest_only(ctx.conn, row, latest_only::PROFILE)
}

fn blank() -> Message {
    Message::default()
}

/// Whether a status hasn't run out yet.
fn lasts(status: &StatusMessage, now: i64) -> bool {
    status.until_ms == 0 || status.until_ms > now.max(0) as u64
}

// ---- the others' ----

/// Someone's profile, as this device has it.
pub(crate) struct Person {
    pub username: String,
    account_id: Vec<u8>,
    /// The account key that vouched for the device it came from. Empty for
    /// what was kept before this was.
    account_key: Vec<u8>,
    pub profile: Message,
    sent_at: i64,
}

const PERSON: &str = "SELECT username, account_id, account_key, profile, sent_at FROM people WHERE space = x''";

fn person_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Person> {
    Ok(Person {
        username: r.get(0)?,
        account_id: r.get(1)?,
        account_key: r.get(2)?,
        profile: Message::decode(r.get_ref(3)?.as_blob()?).unwrap_or_default(),
        sent_at: r.get(4)?,
    })
}

fn person(conn: &Connection, username: &str) -> Result<Option<Person>> {
    Ok(conn
        .prepare_cached(&format!("{PERSON} AND username = ?1"))?
        .query_row(params![username], person_from_row)
        .optional()?)
}

/// Everyone whose profile we have, ourselves included, by username.
pub(crate) fn everyone(conn: &Connection) -> Result<Vec<Person>> {
    let mut stmt = conn.prepare_cached(PERSON)?;
    let mut all = stmt.query_map([], person_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    let ours = own(conn)?;
    if let (true, Some(account_id), Some(username)) = (
        ours.changed_at_ms > 0,
        store::meta_get(conn, meta_key::ACCOUNT_ID)?,
        store::meta_get_string(conn, meta_key::USERNAME)?,
    ) {
        all.push(Person { username, account_id, account_key: Vec::new(), profile: ours, sent_at: 0 });
    }
    all.sort_by(|a, b| a.username.cmp(&b.username));
    Ok(all)
}

fn keep(conn: &Connection, p: &Person) -> Result<()> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO people (space, username, account_id, account_key, profile, sent_at) \
         VALUES (x'', ?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![p.username, p.account_id, p.account_key, p.profile.encode_to_vec(), p.sent_at])?;
    Ok(())
}

/// Applies a member's `Profile` message, from the device with `sender_key`.
/// Returns whether anything changed.
pub(crate) fn apply_profile(
    ctx: &Ctx<'_>,
    sender: &MemberIdentity,
    sender_key: &[u8],
    profile: &Message,
    sent_at_ms: u64,
) -> Result<bool> {
    // Our own is a setting. What an older app of ours says is what it knew
    // before the rest of us changed it; once it's updated, it tells us of
    // what it changed. A connector hears of our settings only this way.
    let says_us = sender.account_id == ctx.account.account_id || sender.username == ctx.account.username;
    if says_us && !(ctx.is_connector() && ctx.is_ours(sender, sender_key)) {
        return Ok(false);
    }
    // Someone in a group can bring in a device that only says it's a friend
    // of ours. Where we have a chat with them, we know their key.
    let account_key = keys::account_key_of(sender, sender_key).to_vec();
    if store::peer_key_elsewhere(ctx.conn, &sender.username, &[])?.is_some_and(|known| known != account_key) {
        return Ok(false);
    }
    let mut new = Person {
        username: sender.username.clone(),
        account_id: sender.account_id.clone(),
        account_key,
        profile: checked(profile),
        sent_at: sent_at_ms.min(i64::MAX as u64) as i64,
    };
    if ctx.is_connector() {
        new.profile.photo = None;
    }
    let old = person(ctx.conn, &sender.username)?;
    if let Some(old) = old.as_ref().filter(|o| o.account_id == new.account_id && speaks_for(o, &new)) {
        let stale = match (new.profile.changed_at_ms, old.profile.changed_at_ms) {
            (0, 0) => new.sent_at < old.sent_at,
            // An app from before names, among newer ones of theirs: it can't
            // know what those say.
            (0, _) => true,
            (new, old) => new < old,
        };
        if stale {
            return Ok(false);
        }
    }
    keep(ctx.conn, &new)?;
    let shows = |p: &Message| Message { changed_at_ms: 0, ..p.clone() };
    Ok(old.is_none_or(|old| shows(&old.profile) != shows(&new.profile)))
}

/// Whether two profiles of an account come from devices of the same person.
fn speaks_for(old: &Person, new: &Person) -> bool {
    old.account_key.is_empty() || old.account_key == new.account_key
}

/// We've just learned someone's account key from our chat with them: a
/// profile from anyone else using their name goes.
pub(crate) fn trust_only(conn: &Connection, username: &str, account_key: &[u8]) -> Result<()> {
    conn.execute(
        "DELETE FROM people WHERE username = ?1 AND account_key NOT IN (x'', ?2)",
        params![username, account_key],
    )?;
    Ok(())
}

/// Whether a photo is well formed, and small enough to fetch.
pub(crate) fn can_be_fetched(photo: &Attachment) -> bool {
    photo.blob_id.len() == BLOB_ID_LEN
        && photo.key.len() == 32
        && photo.digest.len() == 32
        && photo.size > 0
        && photo.size <= MAX_PROFILE_PHOTO_BYTES
}

/// A profile as we keep it: only what's well formed, and no longer than ours
/// can be.
fn checked(p: &Message) -> Message {
    let look = |name: &str| -> String {
        name.chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-').take(MAX_LOOK).collect()
    };
    let line = |text: &str, most: usize| -> String { one_line(text).chars().take(most).collect() };
    let status = p.status.as_ref().map(|s| StatusMessage {
        emoji: if is_one_emoji(&s.emoji) { s.emoji.clone() } else { String::new() },
        text: line(&s.text, MAX_STATUS),
        until_ms: s.until_ms,
    });
    let photo = p.photo.as_ref().filter(|p| can_be_fetched(p));
    Message {
        avatar: look(&p.avatar),
        ink: look(&p.ink),
        photo: photo.map(|p| Attachment { thumbnail: Vec::new(), waveform: Vec::new(), ..p.clone() }),
        // It would read as a username.
        name: line(&p.name.replace('@', " "), MAX_NAME),
        title: line(&p.title, MAX_TITLE),
        time_zone: if is_zone(&p.time_zone) { p.time_zone.clone() } else { String::new() },
        status: status.filter(|s| !(s.emoji.is_empty() && s.text.is_empty())),
        pronouns: line(&p.pronouns, MAX_PRONOUNS),
        changed_at_ms: p.changed_at_ms.max(0),
    }
}

/// Whether this looks like the name of a time zone. Whether there is one by
/// that name, the apps know.
fn is_zone(zone: &str) -> bool {
    let part = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"_+-:".contains(&b));
    zone.len() <= MAX_ZONE && zone.split('/').all(part)
}

fn view(p: Message, now: i64) -> Profile {
    let status = p.status.filter(|s| lasts(s, now)).map(|s| Status {
        emoji: s.emoji,
        text: s.text,
        until_ms: (s.until_ms > 0).then_some(s.until_ms.min(i64::MAX as u64) as i64),
    });
    Profile {
        avatar: p.avatar,
        ink: p.ink,
        name: p.name,
        pronouns: p.pronouns,
        title: p.title,
        time_zone: p.time_zone,
        status,
    }
}

/// What someone wants to say about themselves in a line of at most `most`
/// characters.
fn said(what: &str, text: &str, most: usize) -> Result<String> {
    let line = one_line(text);
    if line.chars().count() > most {
        return Err(Error::InvalidInput(format!("{what} can have up to {most} characters")));
    }
    Ok(line)
}

impl Client {
    fn change_profile(&self, parts: Vec<(Part, Message)>) -> Result<()> {
        if self.with_tx(|ctx| change(ctx, parts))? {
            self.send_unless_left();
        }
        Ok(())
    }

    /// Our own profile, if we've set one.
    pub fn profile(&self) -> Result<Option<Profile>> {
        let ours = own(&self.lock()?.conn)?;
        Ok((ours.changed_at_ms > 0).then(|| view(ours, store::now_ms())))
    }

    /// Sets how we look to others and tells every chat we're in. Names are
    /// lowercase letters, digits and dashes, up to 32 characters.
    pub fn set_profile(&self, avatar: &str, ink: &str) -> Result<()> {
        for name in [avatar, ink] {
            let valid = name.len() <= MAX_LOOK
                && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            if !valid {
                return Err(Error::InvalidInput(format!("{name:?} isn't an avatar or ink name")));
            }
        }
        self.change_profile(vec![(Part::Look, Message { avatar: avatar.into(), ink: ink.into(), ..blank() })])
    }

    /// Sets what we say about ourselves: a name, our pronouns, and what we
    /// do. Empty takes it back.
    pub fn set_about(&self, name: &str, pronouns: &str, title: &str) -> Result<()> {
        let name = said("a name", name, MAX_NAME)?;
        if name.contains('@') {
            return Err(Error::InvalidInput("a name can't have an @ in it: it would look like a username".into()));
        }
        let pronouns = said("pronouns", pronouns, MAX_PRONOUNS)?;
        let title = said("a title", title, MAX_TITLE)?;
        self.change_profile(vec![
            (Part::Name, Message { name, ..blank() }),
            (Part::Pronouns, Message { pronouns, ..blank() }),
            (Part::Title, Message { title, ..blank() }),
        ])
    }

    /// Sets our status, or clears it (None).
    pub fn set_status(&self, status: Option<&Status>) -> Result<()> {
        let mut new = None;
        if let Some(status) = status {
            let text = said("a status", &status.text, MAX_STATUS)?;
            if !status.emoji.is_empty() && !is_one_emoji(&status.emoji) {
                return Err(Error::InvalidInput("a status starts with an emoji, or with none".into()));
            }
            let until_ms = status.until_ms.map_or(0, |at| at.max(1) as u64);
            if until_ms > 0 && until_ms <= store::now_ms() as u64 {
                return Err(Error::InvalidInput("that time has passed".into()));
            }
            if !(text.is_empty() && status.emoji.is_empty()) {
                new = Some(StatusMessage { emoji: status.emoji.clone(), text, until_ms });
            }
        }
        self.change_profile(vec![(Part::Status, Message { status: new, ..blank() })])
    }

    /// Shows others where our clock is, or no longer (None). `zone` is this
    /// device's, by its IANA name.
    pub fn share_time_zone(&self, zone: Option<&str>) -> Result<()> {
        let zone = zone.unwrap_or_default();
        if !zone.is_empty() {
            if !is_zone(zone) {
                return Err(Error::InvalidInput(format!("{zone:?} isn't a time zone")));
            }
            store::meta_set(&self.lock()?.conn, meta_key::DEVICE_TIME_ZONE, zone.as_bytes())?;
        }
        self.change_profile(vec![(Part::TimeZone, Message { time_zone: zone.into(), ..blank() })])
    }

    /// Where this device's clock is now. Call it when the app opens and when
    /// that changes: if we share our time zone, the others hear that it's
    /// another one. A device that stayed where it was says nothing, so the
    /// Mac at home doesn't undo what the phone said on the road.
    pub fn note_time_zone(&self, zone: &str) -> Result<()> {
        if !is_zone(zone) {
            return Ok(());
        }
        let told = self.with_tx(|ctx| {
            let last = store::meta_get_string(ctx.conn, meta_key::DEVICE_TIME_ZONE)?;
            if last.as_deref() == Some(zone) {
                return Ok(false);
            }
            store::meta_set(ctx.conn, meta_key::DEVICE_TIME_ZONE, zone.as_bytes())?;
            if last.is_none() || own(ctx.conn)?.time_zone.is_empty() {
                return Ok(false);
            }
            change(ctx, vec![(Part::TimeZone, Message { time_zone: zone.into(), ..blank() })])
        })?;
        if told {
            self.send_unless_left();
        }
        Ok(())
    }

    /// Everyone's profile we know of, ours included, by username.
    pub fn profiles(&self) -> Result<Vec<PersonProfile>> {
        let (everyone, names) = {
            let state = self.lock()?;
            (everyone(&state.conn)?, Names::of(&state.conn)?)
        };
        let (dir, now) = (self.media_dir()?, store::now_ms());
        let here = |p: &Person| {
            let path = dir.join(photo_file(&p.account_id, p.profile.photo.as_ref()?));
            path.exists().then(|| path.to_string_lossy().into_owned())
        };
        Ok(everyone
            .into_iter()
            .map(|p| PersonProfile {
                shown: names.show(&p.username).to_string(),
                has_photo: p.profile.photo.is_some(),
                photo_path: here(&p),
                username: p.username,
                profile: view(p.profile, now),
            })
            .collect())
    }

    // ---- photos ----

    /// Sets our profile photo from a JPEG at `path` (at most 1 MB; the app
    /// crops and shrinks it), or removes it (None), and shares that with
    /// every chat. Uploads first, so it needs the network.
    pub fn set_profile_photo(&self, path: Option<&str>) -> Result<()> {
        let photo = path.map(|path| self.upload_profile_photo(Path::new(path))).transpose()?;
        self.change_profile(vec![(Part::Photo, Message { photo, ..blank() })])?;
        self.tidy_photos();
        Ok(())
    }

    /// Uploads our photo again if it's been up for two weeks, so it never
    /// expires on the server; and the photos of our groups, where that's up
    /// to this device. Call it now and then; it's cheap otherwise.
    pub fn refresh_profile_photo(&self) -> Result<()> {
        if let Err(e) = self.refresh_group_photos() {
            log::warn!("looking after the groups' photos: {e}");
        }
        self.tidy_photos();
        let (photo, at, username) = {
            let state = self.lock()?;
            let at = settings::changed_at(&state.conn, Kind::Profile, &Part::Photo.item())?;
            (own(&state.conn)?.photo, at, state.account.as_ref().map(|a| a.username.clone()))
        };
        let (Some(_), Some(username)) = (photo, username) else { return Ok(()) };
        if store::now_ms() - at < PHOTO_REFRESH_MS {
            return Ok(());
        }
        // The one it was set on has it; another of our devices fetches it.
        let Some(path) = self.profile_photo(&username)? else { return Ok(()) };
        self.set_profile_photo(Some(&path))
    }

    /// Where someone's profile photo is on this device, fetching it first if
    /// needed. None: they have no photo.
    pub fn profile_photo(&self, username: &str) -> Result<Option<String>> {
        let Some((account_id, photo)) = self.photo_of(username)? else { return Ok(None) };
        let path = self.media_dir()?.join(photo_file(&account_id, &photo));
        if !path.exists() {
            self.fetch_and_open(&photo.blob_id, &photo.key, &photo.digest, photo.size, &path)?;
            // A newer photo may have come while this one was on its way.
            if self.photo_of(username)?.is_none_or(|(_, now)| now.digest != photo.digest) {
                let _ = std::fs::remove_file(&path);
                return self.profile_photo(username);
            }
        }
        Ok(Some(path.to_string_lossy().into_owned()))
    }

    fn photo_of(&self, username: &str) -> Result<Option<(Vec<u8>, Attachment)>> {
        let state = self.lock()?;
        if let Some(account) = state.account.as_ref().filter(|a| a.username == username) {
            return Ok(own(&state.conn)?.photo.map(|photo| (account.account_id.clone(), photo)));
        }
        Ok(person(&state.conn, username)?.and_then(|p| Some((p.account_id, p.profile.photo?))))
    }

    /// Seals and uploads our photo, keeping a plain copy.
    fn upload_profile_photo(&self, source: &Path) -> Result<Attachment> {
        let account_id = self.lock()?.account.as_ref().ok_or(Error::NotRegistered)?.account_id.clone();
        let photo = self.upload_photo(source, "profile")?;
        std::fs::copy(source, self.media_dir()?.join(photo_file(&account_id, &photo)))
            .map_err(|e| Error::InvalidInput(format!("can't keep the photo: {e}")))?;
        Ok(photo)
    }

    /// Seals and uploads a photo that is `what`'s: "profile" or "group".
    pub(crate) fn upload_photo(&self, source: &Path, what: &str) -> Result<Attachment> {
        let size =
            std::fs::metadata(source).map_err(|e| Error::InvalidInput(format!("can't read the photo: {e}")))?.len();
        if size == 0 || size > MAX_PROFILE_PHOTO_BYTES {
            return Err(Error::InvalidInput("the photo should be a JPEG of at most 1 MB".into()));
        }
        let key = crate::media::new_file_key()?;
        let sealed = self.transit_dir()?.join(format!("out-{what}-photo"));
        let uploaded = self.seal_and_upload(&key, source, size, &sealed);
        let _ = std::fs::remove_file(&sealed);
        let (blob_id, digest) = uploaded?;
        Ok(Attachment {
            kind: FileKind::Photo as i32,
            blob_id,
            key,
            digest: digest.to_vec(),
            size,
            content_type: "image/jpeg".into(),
            file_name: format!("{what}.jpg"),
            ..Default::default()
        })
    }

    /// Deletes the copies of photos that aren't anyone's any more.
    fn tidy_photos(&self) {
        let tidy = || -> Result<()> {
            let dir = self.media_dir()?;
            let state = self.lock()?;
            let current: Vec<String> = everyone(&state.conn)?
                .iter()
                .filter_map(|p| Some(photo_file(&p.account_id, p.profile.photo.as_ref()?)))
                .collect();
            keep_only(&dir, PHOTO_FILE, &current);
            Ok(())
        };
        if let Err(e) = tidy() {
            log::warn!("tidying up profile photos: {e}");
        }
    }
}

/// Deletes the files in `dir` whose names begin with `start`, but `current`.
pub(crate) fn keep_only(dir: &Path, start: &str, current: &[String]) {
    for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if name.starts_with(start) && !current.contains(&name) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

const PHOTO_FILE: &str = "profile-";

/// What the plain copy of a photo is called on this device.
fn photo_file(account_id: &[u8], photo: &Attachment) -> String {
    let start = |bytes: &[u8], most: usize| hex::encode(&bytes[..bytes.len().min(most)]);
    format!("{PHOTO_FILE}{}-{}.jpg", start(account_id, 8), start(&photo.digest, 6))
}

// ---- from before names ----

/// Moves profiles from where versions before names kept them, `profiles`: the
/// others' to `people`, and our own to the settings. When the app opens, and
/// after history came from an older app.
pub(crate) fn adopt_old(conn: &Connection, dir: &Path) -> Result<()> {
    let old = {
        let mut stmt = conn.prepare("SELECT account_id, username, avatar, ink, photo, sent_at FROM profiles")?;
        let rows = stmt.query_map([], |r| {
            let photo: Option<Vec<u8>> = r.get(4)?;
            let photo = photo.and_then(|p| Attachment::decode(p.as_slice()).ok());
            Ok(Person {
                account_id: r.get(0)?,
                username: r.get(1)?,
                account_key: Vec::new(),
                profile: Message { avatar: r.get(2)?, ink: r.get(3)?, photo, ..blank() },
                sent_at: r.get(5)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    if old.is_empty() {
        return Ok(());
    }
    let ours = store::meta_get(conn, meta_key::ACCOUNT_ID)?;
    for p in old {
        if ours.as_ref() != Some(&p.account_id) {
            if person(conn, &p.username)?.is_none() {
                keep(conn, &p)?;
            }
            continue;
        }
        // The photo may have been set on another device since this one last
        // set one: then this one's copy is of an older photo.
        let set_here = store::meta_get(conn, "profile_photo")?.and_then(|p| Attachment::decode(p.as_slice()).ok());
        let set_here = p.profile.photo.is_some() && set_here == p.profile.photo;
        let went_up = store::meta_get_string(conn, "profile_photo_at")?.and_then(|at| at.parse().ok());
        let set = |part: Part, value: Message, at: i64| {
            let setting = Setting {
                kind: Kind::Profile.into(),
                item: part.item(),
                value: value.encode_to_vec(),
                changed_at_ms: at.max(1),
            };
            settings::keep(conn, &setting)
        };
        if let Some(photo) = p.profile.photo.as_ref().filter(|_| set_here) {
            let media = dir.join(MEDIA_DIR);
            let _ = std::fs::rename(media.join("profile-me.jpg"), media.join(photo_file(&p.account_id, photo)));
        }
        let Message { avatar, ink, photo, .. } = p.profile;
        set(Part::Look, Message { avatar, ink, ..blank() }, p.sent_at)?;
        // One that came with history has no photo, whether we have one or not.
        if photo.is_some() {
            // Where it isn't known when it went up, it goes up again.
            let at = went_up.filter(|_| set_here).unwrap_or(p.sent_at - PHOTO_REFRESH_MS);
            set(Part::Photo, Message { photo, ..blank() }, at)?;
        }
        store::meta_set_bool(conn, meta_key::PROFILE_UNTOLD, true)?;
    }
    conn.execute("DELETE FROM profiles", [])?;
    conn.execute(
        "DELETE FROM meta WHERE key IN ('profile', 'profile_photo', 'profile_photo_path', 'profile_photo_at')",
        [],
    )?;
    Ok(())
}

/// [`adopt_old`] when the app opens: all of it, or nothing until next time.
pub(crate) fn adopt_old_profiles(conn: &mut Connection, dir: &Path) -> Result<()> {
    let tx = conn.transaction()?;
    adopt_old(&tx, dir)?;
    Ok(tx.commit()?)
}

/// Tells our other devices what [`adopt_old`] found here, and the chats: from
/// this version on they go by when we changed something, which an older app
/// didn't say.
pub(crate) fn tell_adopted(ctx: &Ctx<'_>) -> Result<()> {
    if store::meta_get_bool(ctx.conn, meta_key::PROFILE_UNTOLD, false)? {
        store::meta_delete(ctx.conn, meta_key::PROFILE_UNTOLD)?;
        settings::tell(ctx, Kind::Profile)?;
        share_everywhere(ctx)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_others_say_is_checked() {
        let photo = |size: u64| Attachment {
            blob_id: vec![1; BLOB_ID_LEN],
            key: vec![2; 32],
            digest: vec![3; 32],
            size,
            thumbnail: vec![4; 100],
            ..Default::default()
        };
        let said = Message {
            avatar: "Fox!../".into(),
            ink: "teal".into(),
            photo: Some(photo(1000)),
            name: "  Maya\n\u{202E}Rao @vimu ".into(),
            title: "D".repeat(1000),
            time_zone: "Asia/Kolkata\n".into(),
            status: Some(StatusMessage { emoji: "words".into(), text: "On\nleave".into(), until_ms: 5 }),
            pronouns: "they/them".into(),
            changed_at_ms: -4,
        };
        let kept = checked(&said);
        assert_eq!((kept.avatar.as_str(), kept.ink.as_str()), ("ox", "teal"));
        assert_eq!((kept.name.as_str(), kept.pronouns.as_str()), ("Maya Rao vimu", "they/them"));
        assert_eq!((kept.title.len(), kept.time_zone.as_str(), kept.changed_at_ms), (MAX_TITLE, "", 0));
        assert_eq!(kept.status, Some(StatusMessage { emoji: String::new(), text: "On leave".into(), until_ms: 5 }));
        assert!(kept.photo.unwrap().thumbnail.is_empty());
        let nothing = Message {
            photo: Some(photo(MAX_PROFILE_PHOTO_BYTES + 1)),
            status: Some(StatusMessage { emoji: String::new(), text: "\u{200B}".into(), until_ms: 0 }),
            ..blank()
        };
        assert_eq!(checked(&nothing), blank());
    }

    #[test]
    fn time_zones_by_name() {
        for zone in ["Asia/Kolkata", "America/Argentina/Buenos_Aires", "Etc/GMT+5", "UTC", "GMT+05:30"] {
            assert!(is_zone(zone), "{zone}");
        }
        for zone in ["", "/", "Asia/", "Asia Kolkata", "Asia/Kolkata\n", "<b>", &"x".repeat(65)] {
            assert!(!is_zone(zone), "{zone}");
        }
    }
}
