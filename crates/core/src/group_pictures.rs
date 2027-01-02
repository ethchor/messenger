//! Group pictures: what a group shows for a face, the same to everyone in it.
//! One of the apps' avatars, one of their small drawings or an emoji, or a
//! photo; or none, and its initials show.
//!
//! It's among the details all members agree on (`GroupMeta`), next to the
//! name and the colour, and changes by a commit as they do. So whoever joins
//! later has it from the start.
//!
//! **Older apps** don't know it. When one renames the group, it puts the
//! details together again without it. We go on with the one there was, and it
//! goes back in with the next change someone makes here. Taking a picture
//! away is something else, and says so (see the protocol).
//!
//! **A photo** is a small JPEG, sealed and uploaded like a profile photo (see
//! profile.rs). The details only say where it is: they're written anew with
//! every message. The server lets go of files after 30 days by default, so
//! the group's devices take turns in uploading it again: the first after two
//! weeks, and as long as nobody has, the next one half a day later.

use std::{collections::HashMap, path::Path};

use messenger_protocol::v1::{group_picture::What, GroupMeta, GroupPicture as Message};
use prost::Message as _;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::{
    chats::MAX_PICK_BYTES,
    client::{check_group_colour, is_one_emoji, Client, Ctx, Op},
    mls::{self as group_ops, MemberInfo},
    profile::{can_be_fetched, keep_only, PHOTO_REFRESH_MS},
    rules::{self, Act},
    store::{self, conversation_kind},
    Error, Result,
};

/// How much longer each device waits than the one before it.
const TURN_MS: i64 = 12 * 60 * 60 * 1000;
/// The last turn there is, still well inside the server's retention.
const LAST_TURN: usize = 24;

/// What a group shows for a face.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupPicture {
    /// One of the apps' avatars, by name.
    Avatar(String),
    /// One of the apps' small drawings, by name, or an emoji.
    Icon(String),
    /// A photo, by an id that changes with it: `group_photo` fetches it.
    Photo(String),
}

/// What to make a group's picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewGroupPicture {
    /// The one it has.
    Same,
    /// None: its initials show.
    Initials,
    /// One of the apps' avatars, by name.
    Avatar(String),
    /// One of the apps' small drawings, by name, or an emoji.
    Icon(String),
    /// The JPEG at this path, at most 1 MB; the app crops and shrinks it.
    Photo(String),
}

impl Client {
    /// Changes what a group looks like to everyone in it: its colour (one of
    /// [`GROUP_COLOURS`](crate::client::GROUP_COLOURS), or none) and its
    /// picture, if its rules let us. A photo is uploaded first, so that needs
    /// the network.
    pub fn set_group_look(&self, conversation_id: &str, colour: &str, picture: NewGroupPicture) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        let colour = check_group_colour(colour)?.to_string();
        let can_change = |ctx: &Ctx<'_>| -> Result<()> {
            let conv = store::conversation(ctx.conn, &id)?.ok_or(Error::ConversationNotFound)?;
            if !conv.active {
                return Err(Error::NotAMember);
            }
            if conv.kind != conversation_kind::GROUP {
                return Err(Error::InvalidInput("only groups have pictures".into()));
            }
            rules::check(ctx, &id, Act::Edit)
        };
        self.with_tx(can_change)?;
        let picture = match picture {
            NewGroupPicture::Same => None,
            // One that says nothing: there is none any more.
            new => Some(self.new_group_picture(&new)?.unwrap_or_default().encode_to_vec()),
        };
        self.with_tx(|ctx| {
            can_change(ctx)?;
            store::insert_op(ctx.conn, &id, &serde_json::to_string(&Op::Look { colour, picture })?)
        })?;
        self.settle();
        Ok(())
    }

    /// A picture as the group's details have it, its photo uploaded. None for
    /// a group without one.
    pub(crate) fn new_group_picture(&self, picture: &NewGroupPicture) -> Result<Option<Message>> {
        let what = match picture {
            NewGroupPicture::Same | NewGroupPicture::Initials => return Ok(None),
            NewGroupPicture::Avatar(name) => What::Avatar(name.trim().to_string()),
            NewGroupPicture::Icon(name) => What::Icon(name.trim().to_string()),
            NewGroupPicture::Photo(path) => return self.upload_group_photo(Path::new(path)).map(Some),
        };
        let picture = Message { what: Some(what), ..Message::default() };
        if shown(&picture).is_none() {
            return Err(Error::InvalidInput("that's neither one of the apps' drawings nor an emoji".into()));
        }
        Ok(Some(picture))
    }

    /// Where a group's photo is on this device, fetching it first if needed.
    /// None: it has no photo.
    pub fn group_photo(&self, conversation_id: &str) -> Result<Option<String>> {
        let id = self.chat_id(conversation_id)?;
        let Some(picture) = kept(&self.lock()?.conn, &id)?.filter(|p| matches!(shown(p), Some(GroupPicture::Photo(_))))
        else {
            return Ok(None);
        };
        let Some(What::Photo(photo)) = &picture.what else { return Ok(None) };
        let name = photo_file(&picture.photo_digest);
        let path = self.media_dir()?.join(&name);
        if !path.exists() {
            let fetched = self.transit_dir()?.join(format!("in-{name}"));
            self.fetch_and_open(&photo.blob_id, &photo.key, &photo.digest, photo.size, &fetched)?;
            // The name stands for what's in it, in whichever group it is.
            if digest_of(&fetched)? != picture.photo_digest {
                let _ = std::fs::remove_file(&fetched);
                return Err(Error::InvalidInput("that isn't the photo the group picked".into()));
            }
            std::fs::rename(&fetched, &path).map_err(cant_keep)?;
        }
        Ok(Some(path.to_string_lossy().into_owned()))
    }

    /// Seals and uploads a photo for a group, keeping a plain copy.
    fn upload_group_photo(&self, source: &Path) -> Result<Message> {
        let photo = self.upload_photo(source, "group")?;
        let photo_digest = digest_of(source)?;
        let copy = self.media_dir()?.join(photo_file(&photo_digest));
        if copy != source {
            std::fs::copy(source, copy).map_err(cant_keep)?;
        }
        Ok(Message { what: Some(What::Photo(photo)), photo_digest, uploaded_at_ms: store::now_ms() })
    }

    /// Uploads our groups' photos again where it's time, and our turn.
    pub(crate) fn refresh_group_photos(&self) -> Result<()> {
        let current: Vec<String> =
            everyones(&self.lock()?.conn)?.iter().map(|k| photo_file(&k.1.photo_digest)).collect();
        keep_only(&self.media_dir()?, PHOTO_FILE, &current);
        for id in self.with_tx(our_turn)? {
            let renewed = || -> Result<()> {
                let Some(path) = self.group_photo(&hex::encode(&id))? else { return Ok(()) };
                let picture = self.upload_group_photo(Path::new(&path))?.encode_to_vec();
                self.with_tx(|ctx| {
                    store::insert_op(ctx.conn, &id, &serde_json::to_string(&Op::RenewPhoto { picture })?)
                })?;
                Ok(())
            };
            // The others have their turns too.
            if let Err(e) = renewed() {
                log::warn!("uploading a group's photo again: {e}");
            }
        }
        self.settle();
        Ok(())
    }
}

/// The groups with a photo whose turn it is for us to upload it again.
fn our_turn(ctx: &Ctx<'_>) -> Result<Vec<Vec<u8>>> {
    let mut ours = Vec::new();
    for (id, picture, since) in everyones(ctx.conn)? {
        // Whichever clock is behind: too early does no harm.
        let up_for = store::now_ms() - picture.uploaded_at_ms.min(since);
        if up_for < PHOTO_REFRESH_MS {
            continue;
        }
        let group = group_ops::load_group(ctx.provider, &id)?;
        let members = group_ops::members(&group);
        let rules = rules::of(ctx.conn, &id)?;
        let may = |m: &&MemberInfo| !m.is_connector() && rules.allow(rules.known.edit, &m.identity.account_id);
        let turn = members.iter().filter(may).position(|m| m.index == group.own_leaf_index());
        if turn.is_some_and(|turn| up_for >= PHOTO_REFRESH_MS + TURN_MS * turn.min(LAST_TURN) as i64) {
            ours.push(id);
        }
    }
    Ok(ours)
}

/// Each group we're in that has a photo, with it and since when we know it.
fn everyones(conn: &Connection) -> Result<Vec<(Vec<u8>, Message, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT p.conversation_id, p.picture, p.since FROM group_pictures p \
         JOIN conversations c ON c.id = p.conversation_id WHERE c.active = 1 AND c.kind = ?1",
    )?;
    let rows = stmt.query_map([conversation_kind::GROUP], |r| Ok((r.get(0)?, r.get::<_, Vec<u8>>(1)?, r.get(2)?)))?;
    let all = rows.collect::<rusqlite::Result<Vec<_>>>()?.into_iter();
    Ok(all
        .filter_map(|(id, picture, since)| Some((id, Message::decode(picture.as_slice()).ok()?, since)))
        .filter(|(_, picture, _)| matches!(shown(picture), Some(GroupPicture::Photo(_))))
        .collect())
}

/// What a group's details say of its picture, if it's well formed: anyone in
/// the group can write anything there.
fn shown(picture: &Message) -> Option<GroupPicture> {
    let is_name = |name: &str| {
        !name.is_empty() && name.len() <= MAX_PICK_BYTES && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    match picture.what.as_ref()? {
        What::Avatar(name) if is_name(name) => Some(GroupPicture::Avatar(name.clone())),
        What::Icon(name) if is_name(name) || is_one_emoji(name) => Some(GroupPicture::Icon(name.clone())),
        What::Photo(photo) if can_be_fetched(photo) && picture.photo_digest.len() == 32 => {
            Some(GroupPicture::Photo(hex::encode(&picture.photo_digest)))
        }
        _ => None,
    }
}

/// A group's picture as this device last heard of it.
pub(crate) fn kept(conn: &Connection, conversation_id: &[u8]) -> Result<Option<Message>> {
    let picture: Option<Vec<u8>> = conn
        .query_row("SELECT picture FROM group_pictures WHERE conversation_id = ?1", [conversation_id], |r| r.get(0))
        .optional()?;
    Ok(picture.and_then(|p| Message::decode(p.as_slice()).ok()))
}

/// The same of every group that has one, for the screens.
pub(crate) fn all(conn: &Connection) -> Result<HashMap<Vec<u8>, GroupPicture>> {
    let mut pictures = HashMap::new();
    let mut stmt = conn.prepare_cached("SELECT conversation_id, picture FROM group_pictures")?;
    for row in stmt.query_map([], |r| Ok((r.get(0)?, r.get::<_, Vec<u8>>(1)?)))? {
        let (chat, picture) = row?;
        if let Some(picture) = Message::decode(picture.as_slice()).ok().as_ref().and_then(shown) {
            pictures.insert(chat, picture);
        }
    }
    Ok(pictures)
}

/// Keeps what a group's details say of its picture. Returns what whoever
/// wrote them did to it, if anything.
pub(crate) fn keep(conn: &Connection, conversation_id: &[u8], meta: &GroupMeta) -> Result<Option<&'static str>> {
    // There never was one, or an older app dropped it.
    let Some(new) = &meta.picture else { return Ok(None) };
    let old = kept(conn, conversation_id)?;
    if old.as_ref() == Some(new) {
        return Ok(None);
    }
    conn.execute(
        "INSERT OR REPLACE INTO group_pictures (conversation_id, picture, since) VALUES (?1, ?2, ?3)",
        params![conversation_id, new.encode_to_vec(), store::now_ms()],
    )?;
    // A photo that went up again is still the same.
    let (old, new) = (old.as_ref().and_then(shown), shown(new));
    Ok(match new {
        _ if new == old => None,
        Some(_) => Some("changed the group’s picture"),
        None => Some("removed the group’s picture"),
    })
}

/// Whether two are of the same photo, wherever it was uploaded.
pub(crate) fn same_photo(a: &Message, b: &Message) -> bool {
    matches!((shown(a), shown(b)), (Some(GroupPicture::Photo(a)), Some(GroupPicture::Photo(b))) if a == b)
}

const PHOTO_FILE: &str = "group-";

/// What the plain copy of a photo is called on this device.
fn photo_file(photo_digest: &[u8]) -> String {
    format!("{PHOTO_FILE}{}.jpg", hex::encode(&photo_digest[..photo_digest.len().min(16)]))
}

fn digest_of(photo: &Path) -> Result<Vec<u8>> {
    let bytes = std::fs::read(photo).map_err(|e| Error::InvalidInput(format!("can't read the photo: {e}")))?;
    Ok(Sha256::digest(bytes).to_vec())
}

fn cant_keep(e: std::io::Error) -> Error {
    Error::InvalidInput(format!("can't keep the photo: {e}"))
}
