//! Previews of the links in messages: a title, a few words and a picture.
//!
//! Off until they're turned on, on each device. Whoever writes a link makes
//! its preview: their device reads the page (`pages.rs`) and sends what it
//! says along in the message, encrypted like the rest. So the site sees
//! their internet address, and not that of the people who get the message.
//!
//! When a message comes without one, the reader's device makes it, if
//! previews are on there: only for the sites in `sites.rs`, and it contacts
//! nothing else for it. On a site of their own, whoever sends a link could
//! see when it's read and from which address; YouTube doesn't tell them.
//!
//! What arrives is the sender's word for what's behind a link. It's shown
//! only for a link that's in the text and always with the site's address,
//! which this device works out itself. A preview that isn't right is left
//! out; the message stays. Without one there's still what the address tells
//! by itself (`sites.rs`).

use std::collections::HashMap;

use messenger_protocol::v1;
use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    client::{meta_key, parse_id, Client},
    error::{Error, Result},
    formatting,
    links::{self, Link},
    pages::{self, words, Web, MAX_DESCRIPTION, MAX_TITLE},
    sites::{for_a_reader, Address, Site},
    store,
};

/// The largest picture that goes in a message, in bytes. The apps make one
/// this small out of the site's own.
pub const MAX_PREVIEW_PICTURE: usize = 48 * 1024;
/// What's taken from others, should a later app send larger ones.
const MAX_PICTURE_TAKEN: usize = 96 * 1024;
/// A small file can hold a picture that fills a phone's memory once opened.
const MAX_PICTURE_SIDE: u32 = 2048;

/// What's shown with a link in a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkPreview {
    /// Where it goes: always a link in the message's text.
    pub url: String,
    pub site: Site,
    /// "YouTube", or the site's address: "en.wikipedia.org".
    pub site_name: String,
    /// What the page is called. When nobody read the page, what the address
    /// tells: "Video", "Chat with +91 98765 43210", or nothing.
    pub title: String,
    /// A line or two about it: the channel, the post, the summary. Maybe
    /// empty.
    pub description: String,
    /// The size of its picture (see `preview_picture`); 0 without one.
    pub width: u32,
    pub height: u32,
    /// Whether someone's device read the page. If not, it's a chip rather
    /// than a card.
    pub from_page: bool,
}

/// What reading a link found, for whoever is writing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkDraft {
    /// As it'll be shown, but for its picture.
    pub preview: LinkPreview,
    /// The site's picture, as it is there: any size, any format.
    pub picture: Option<Vec<u8>>,
}

/// A preview to send with a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPreview {
    pub url: String,
    pub title: String,
    pub description: String,
    /// A JPEG of at most `MAX_PREVIEW_PICTURE` bytes.
    pub picture: Option<Vec<u8>>,
}

/// The link in a draft that gets the preview: the first, but none in code.
pub fn link_to_preview(text: &str) -> Option<String> {
    links_in(text).into_iter().next().map(|link| link.address)
}

impl Client {
    /// Whether this device shows and makes previews of links. Off at first.
    pub fn link_previews(&self) -> Result<bool> {
        on(&self.lock()?.conn)
    }

    pub fn set_link_previews(&self, on: bool) -> Result<()> {
        store::meta_set_bool(&self.lock()?.conn, meta_key::LINK_PREVIEWS, on)
    }

    /// Reads the page behind a link someone is writing. It takes as long as
    /// the site does, so never wait for it to send. A site that can't be
    /// reached, or says nothing, leaves what the address tells.
    pub fn read_link(&self, url: &str) -> Result<LinkDraft> {
        if !self.link_previews()? {
            return Err(Error::InvalidInput("link previews are off".into()));
        }
        // Only what would be a link in the message.
        if link_to_preview(url).as_deref() != Some(url) {
            return Err(Error::InvalidInput("not a link".into()));
        }
        Ok(draft(url, read(url, &Web::new())))
    }

    /// Reads the page behind the link in a message that came without a
    /// preview: whoever wrote it has them off, or it wasn't read in time.
    /// Only for the sites in `sites.rs`, and nothing else is contacted for it
    /// (see `for_a_reader` there, and `Web::known_sites`), so that nobody can
    /// send a link to learn when it's read, or where. Not for a message that
    /// vanishes. `None` when there's nothing to read, or nothing was found.
    pub fn read_link_of(&self, conversation_id: &str, message_id: &str) -> Result<Option<LinkDraft>> {
        let conversation = self.chat_id(conversation_id)?;
        let content_id = parse_id(message_id)?;
        let text = {
            let state = self.lock()?;
            if !on(&state.conn)? || of_message(&state.conn, &conversation, &content_id)?.is_some() {
                return Ok(None);
            }
            store::forwardable_text(&state.conn, &conversation, &content_id)?
        };
        // The one the message shows (see `shown`).
        let link = text.and_then(|text| links_in(&text).into_iter().next()).map(|link| link.address);
        let Some((url, address)) = link.and_then(|url| for_a_reader(&url).map(|address| (url, address))) else {
            return Ok(None);
        };
        let found = draft(&url, read(&address, &Web::known_sites()));
        Ok(Some(found).filter(|draft| draft.preview.from_page))
    }

    /// Keeps what `read_link_of` found with its message, on this device only.
    /// The picture is a small JPEG by now.
    pub fn keep_preview(&self, conversation_id: &str, message_id: &str, preview: NewPreview) -> Result<()> {
        let conversation = self.chat_id(conversation_id)?;
        let content_id = parse_id(message_id)?;
        let state = self.lock()?;
        // It may have been edited or deleted in the meantime.
        let Some(text) = store::forwardable_text(&state.conn, &conversation, &content_id)? else {
            return Ok(());
        };
        if let Some(preview) = to_send(&state.conn, &text, Some(preview))? {
            keep(&state.conn, &conversation, &content_id, &text, Some(&preview))?;
        }
        Ok(())
    }

    /// The picture of a message's preview, a small JPEG.
    pub fn preview_picture(&self, conversation_id: &str, message_id: &str) -> Result<Option<Vec<u8>>> {
        let conversation = self.chat_id(conversation_id)?;
        let content_id = parse_id(message_id)?;
        let state = self.lock()?;
        let picture = state.conn.query_row(
            "SELECT picture FROM link_previews WHERE conversation_id = ?1 AND content_id = ?2",
            params![conversation, content_id],
            |r| r.get(0),
        );
        Ok(picture.optional()?.flatten())
    }
}

fn read(address: &str, web: &Web) -> Option<pages::Page> {
    pages::read(address, &|address, want| web.get(address, want)).unwrap_or_else(|e| {
        log::info!("no preview: {e}");
        None
    })
}

/// What was found behind `url`, or what its address tells if that's nothing.
fn draft(url: &str, page: Option<pages::Page>) -> LinkDraft {
    let mut preview = link_from_address(url);
    let Some(page) = page else {
        return LinkDraft { preview, picture: None };
    };
    preview.title = page.title;
    preview.description = page.description;
    preview.from_page = true;
    LinkDraft { preview, picture: page.picture }
}

pub(crate) fn on(conn: &Connection) -> Result<bool> {
    store::meta_get_bool(conn, meta_key::LINK_PREVIEWS, false)
}

/// A message's preview as it's kept, all of it checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Kept {
    url: String,
    title: String,
    description: String,
    /// Left out where it isn't needed.
    picture: Option<Vec<u8>>,
    width: u32,
    height: u32,
}

/// Takes a preview that came with `text`, or is about to go with it. `None`
/// if it isn't for a link in there, or says nothing.
fn checked(text: &str, preview: &v1::LinkPreview) -> Option<Kept> {
    let title = words(&preview.title, MAX_TITLE);
    if title.is_empty() || !links_in(text).iter().any(|link| link.address == preview.url) {
        return None;
    }
    let size = jpeg_size(&preview.picture)
        .filter(|(w, h)| (1..=MAX_PICTURE_SIDE).contains(w) && (1..=MAX_PICTURE_SIDE).contains(h))
        .filter(|_| preview.picture.len() <= MAX_PICTURE_TAKEN);
    let (width, height) = size.unwrap_or_default();
    Some(Kept {
        url: preview.url.clone(),
        title,
        description: words(&preview.description, MAX_DESCRIPTION),
        picture: size.map(|_| preview.picture.clone()),
        width,
        height,
    })
}

/// What goes into a message of ours: nothing while previews are off.
pub(crate) fn to_send(conn: &Connection, text: &str, preview: Option<NewPreview>) -> Result<Option<v1::LinkPreview>> {
    let Some(preview) = preview.filter(|_| on(conn).unwrap_or(false)) else {
        return Ok(None);
    };
    let picture = preview.picture.filter(|p| p.len() <= MAX_PREVIEW_PICTURE).unwrap_or_default();
    let preview = v1::LinkPreview { url: preview.url, title: preview.title, description: preview.description, picture };
    Ok(fit(text, &preview))
}

/// A preview we made before, if it's still for a link in `text`.
pub(crate) fn fit(text: &str, preview: &v1::LinkPreview) -> Option<v1::LinkPreview> {
    checked(text, preview).map(|kept| v1::LinkPreview {
        url: kept.url,
        title: kept.title,
        description: kept.description,
        picture: kept.picture.unwrap_or_default(),
    })
}

/// Keeps the preview that is in a message, ours or theirs. It's kept with
/// previews off too, for when they're turned on; nothing shows it until then.
pub(crate) fn keep(
    conn: &Connection,
    conversation_id: &[u8],
    content_id: &[u8],
    text: &str,
    preview: Option<&v1::LinkPreview>,
) -> Result<()> {
    let Some(kept) = preview.and_then(|preview| checked(text, preview)) else {
        return Ok(());
    };
    conn.execute(
        "INSERT OR REPLACE INTO link_previews \
         (conversation_id, content_id, url, title, description, picture, width, height) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            conversation_id,
            content_id,
            kept.url,
            kept.title,
            kept.description,
            kept.picture,
            kept.width,
            kept.height
        ],
    )?;
    Ok(())
}

/// A message was edited: its preview goes if the link did.
pub(crate) fn edited(conn: &Connection, conversation_id: &[u8], content_id: &[u8], text: &str) -> Result<()> {
    let url: Option<String> = conn
        .query_row(
            "SELECT url FROM link_previews WHERE conversation_id = ?1 AND content_id = ?2",
            params![conversation_id, content_id],
            |r| r.get(0),
        )
        .optional()?;
    if url.is_some_and(|url| !links_in(text).iter().any(|link| link.address == url)) {
        forget(conn, conversation_id, content_id)?;
    }
    Ok(())
}

pub(crate) fn forget(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<()> {
    conn.execute(
        "DELETE FROM link_previews WHERE conversation_id = ?1 AND content_id = ?2",
        params![conversation_id, content_id],
    )?;
    Ok(())
}

/// A message's preview, to send with a copy of it.
pub(crate) fn of_message(conn: &Connection, conversation_id: &[u8], content_id: &[u8]) -> Result<Option<NewPreview>> {
    let found = conn.query_row(
        "SELECT url, title, description, picture FROM link_previews WHERE conversation_id = ?1 AND content_id = ?2",
        params![conversation_id, content_id],
        |r| Ok(NewPreview { url: r.get(0)?, title: r.get(1)?, description: r.get(2)?, picture: r.get(3)? }),
    );
    Ok(found.optional()?)
}

/// The previews of a page's messages (see [`store::page_of`]), without the
/// pictures; nothing while previews are off.
pub(crate) fn on_page(conn: &Connection, conversation_id: &[u8], page: &str) -> Result<Option<HashMap<Vec<u8>, Kept>>> {
    if !on(conn)? {
        return Ok(None);
    }
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT content_id, url, title, description, width, height FROM link_previews \
         WHERE conversation_id = ?1 AND content_id IN {}",
        store::ON_PAGE
    ))?;
    let rows = stmt.query_map(params![conversation_id, page], |r| {
        let kept = Kept {
            url: r.get(1)?,
            title: r.get(2)?,
            description: r.get(3)?,
            picture: None,
            width: r.get(4)?,
            height: r.get(5)?,
        };
        Ok((r.get(0)?, kept))
    })?;
    Ok(Some(rows.collect::<rusqlite::Result<_>>()?))
}

/// The links in a text that a preview can be about. Not the ones in code:
/// those are there to be copied, and only reading one could set something off.
pub(crate) fn links_in(text: &str) -> Vec<Link> {
    let code = formatting::code(text);
    links::find(text).into_iter().filter(|link| !code.iter().any(|c| c.contains(&link.start))).collect()
}

/// What to show with a message that has these links in its text.
pub(crate) fn shown(links: &[Link], kept: Option<&Kept>) -> Option<LinkPreview> {
    let Some(kept) = kept.filter(|kept| links.iter().any(|link| link.address == kept.url)) else {
        return links.first().map(|link| link_from_address(&link.address));
    };
    Some(LinkPreview {
        title: kept.title.clone(),
        description: kept.description.clone(),
        width: kept.width,
        height: kept.height,
        from_page: true,
        ..link_from_address(&kept.url)
    })
}

/// What an address tells by itself. Also for while its page is being read.
pub fn link_from_address(url: &str) -> LinkPreview {
    let at = Address::new(url);
    LinkPreview {
        url: url.to_string(),
        site: at.site(),
        site_name: at.name(),
        title: at.what(),
        description: String::new(),
        width: 0,
        height: 0,
        from_page: false,
    }
}

/// The size of a JPEG, from the file itself: what a sender says it is
/// could be anything.
fn jpeg_size(file: &[u8]) -> Option<(u32, u32)> {
    let mut rest = file.strip_prefix(&[0xFF, 0xD8])?;
    loop {
        // Any number of 0xFF may come before what the piece is.
        rest = rest.strip_prefix(&[0xFF])?;
        let (&kind, after) = rest.split_first()?;
        if kind == 0xFF {
            continue;
        }
        let length = usize::from(u16::from_be_bytes([*after.first()?, *after.get(1)?]));
        let piece = after.get(2..length)?;
        match kind {
            // The frame: precision, height, width.
            0xC0..=0xCF if !matches!(kind, 0xC4 | 0xC8 | 0xCC) => {
                let number = |at: usize| Some(u32::from(u16::from_be_bytes([*piece.get(at)?, *piece.get(at + 1)?])));
                return Some((number(3)?, number(1)?));
            }
            // The picture itself, before any frame.
            0xD0..=0xDA | 0x00 | 0x01 => return None,
            _ => rest = &after[length..],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The start of a JPEG this size, as far as its frame.
    fn jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut file = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 1, 2, 0xFF, 0xFF, 0xC0, 0, 11, 8];
        file.extend(height.to_be_bytes());
        file.extend(width.to_be_bytes());
        file.extend([1, 1, 0x11, 0]);
        file
    }

    fn preview(url: &str, title: &str, picture: Vec<u8>) -> v1::LinkPreview {
        v1::LinkPreview { url: url.into(), title: title.into(), description: "about".into(), picture }
    }

    #[test]
    fn a_jpeg_says_its_own_size() {
        assert_eq!(jpeg_size(&jpeg(480, 270)), Some((480, 270)));
        for end in 0..jpeg(480, 270).len() - 5 {
            assert_eq!(jpeg_size(&jpeg(480, 270)[..end]), None, "cut at {end}");
        }
        for not_one in
            [&b""[..], b"\x89PNG\r\n\x1a\n", &[0xFF, 0xD8, 0xFF, 0xDA, 0, 2], &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]]
        {
            assert_eq!(jpeg_size(not_one), None);
        }
    }

    #[test]
    fn only_a_link_in_the_text_gets_a_preview() {
        let text = "see youtu.be/abc and https://a.com/x";
        assert!(checked(text, &preview("https://youtu.be/abc", "T", vec![])).is_some());
        assert!(checked(text, &preview("https://a.com/x", "T", vec![])).is_some());
        for (url, title) in
            [("https://a.com/", "T"), ("https://evil.com/", "T"), ("", "T"), ("https://a.com/x", " \u{202E}\n")]
        {
            assert_eq!(checked(text, &preview(url, title, vec![])), None, "{url}");
        }
    }

    /// The words stay when the picture can't.
    #[test]
    fn a_picture_that_isnt_right_is_left_out() {
        let with = |picture: Vec<u8>| checked("a.com/x", &preview("https://a.com/x", "T", picture)).unwrap();
        let good = with(jpeg(480, 270));
        assert_eq!((good.width, good.height, good.picture.is_some()), (480, 270, true));
        let mut heavy = jpeg(480, 270);
        heavy.resize(MAX_PICTURE_TAKEN + 1, 0);
        for picture in [vec![], b"<svg>".to_vec(), jpeg(0, 270), jpeg(60_000, 60_000), heavy] {
            let kept = with(picture);
            assert_eq!((kept.width, kept.height, &kept.picture, &*kept.title), (0, 0, &None, "T"));
        }
    }

    #[test]
    fn the_site_is_worked_out_here_whatever_the_preview_says() {
        let text = "https://evil.com/youtube.com";
        let kept = checked(text, &preview(text, "YouTube", vec![])).unwrap();
        let shown = shown(&links::find(text), Some(&kept)).unwrap();
        assert_eq!((shown.site, &*shown.site_name, shown.from_page), (Site::Web, "evil.com", true));
    }

    #[test]
    fn a_link_in_code_gets_no_preview() {
        let code = "Run `curl https://api.example.com/delete/1`";
        assert_eq!(link_to_preview(code), None);
        assert_eq!(shown(&links_in(code), None), None);
        assert_eq!(checked(code, &preview("https://api.example.com/delete/1", "T", vec![])), None);
        assert_eq!(link_to_preview(&format!("{code} as on x.com/jack")).as_deref(), Some("https://x.com/jack"));
        assert_eq!(link_to_preview("```\nhttps://a.example.com\n```"), None);
    }

    #[test]
    fn without_a_preview_theres_what_the_address_tells() {
        let links = links::find("wa.me/919876543210 or github.com/a/b");
        let chip = shown(&links, None).unwrap();
        assert_eq!((chip.site, &*chip.title, chip.from_page), (Site::WhatsApp, "Chat with +91 98765 43210", false));
        // One for a link that isn't in the text any more doesn't count.
        let kept = checked("x.com/jack", &preview("https://x.com/jack", "T", vec![])).unwrap();
        assert_eq!(shown(&links, Some(&kept)), Some(chip));
        assert_eq!(shown(&[], None), None);
    }
}
