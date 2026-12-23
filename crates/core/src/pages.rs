//! Reads the page behind a link, for its preview: a title, a line or two and
//! a picture.
//!
//! Only with previews on (see `previews.rs`), and as a rule only the device
//! of whoever writes the link does this. For a link in a message that came
//! without a preview, the reader's device does it too, but then it reaches
//! nothing but the sites in `sites.rs`. People pass on links from anywhere,
//! so what one can make this device do is narrow: it's https, to addresses on
//! the public internet and never the network the device is on, a few
//! redirects, a little data, and nothing in it says who is asking.

use std::{io::Read, time::Duration};

use messenger_protocol::net::is_public;
use ureq::{
    config::Config,
    http::Uri,
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
    ResponseExt,
};

use crate::{
    error::{Error, Result},
    sites::{Address, Site},
};

/// How much of a page is read, once unpacked. What's wanted is in its head,
/// which on the heaviest, Google Play's, takes most of this.
const MAX_PAGE_BYTES: u64 = 1536 * 1024;
const MAX_ANSWER_BYTES: u64 = 64 * 1024;
/// The largest picture fetched, to make a small one of.
const MAX_PICTURE_BYTES: u64 = 4 * 1024 * 1024;
/// Longest title and description kept, in characters.
pub(crate) const MAX_TITLE: usize = 200;
pub(crate) const MAX_DESCRIPTION: usize = 300;

/// What a page says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Page {
    pub title: String,
    pub description: String,
    /// The picture as the site has it: any size, any format.
    pub picture: Option<Vec<u8>>,
}

/// What's being fetched, and so how much of it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Want {
    /// As far as the end of its head, or further if that has no title.
    Page,
    /// A site's answer about one of its pages (oEmbed).
    Answer,
    Picture,
}

pub(crate) struct Fetched {
    /// Where it came from in the end, after any redirects.
    pub address: String,
    pub body: Vec<u8>,
}

/// Fetches an address. Tests answer from made-up sites.
pub(crate) type Get<'a> = &'a dyn Fn(&str, Want) -> Result<Fetched>;

/// Fetches from the web, within the limits above.
pub(crate) struct Web(ureq::Agent);

impl Web {
    pub fn new() -> Self {
        Self(ureq::Agent::with_parts(settings().https_only(true).build(), DefaultConnector::default(), PublicOnly))
    }

    /// Reaches only the sites in `sites.rs`, and where they keep pictures.
    pub fn known_sites() -> Self {
        Self(ureq::Agent::with_parts(settings().https_only(true).build(), DefaultConnector::default(), KnownOnly))
    }

    pub fn get(&self, address: &str, want: Want) -> Result<Fetched> {
        let mut response = self.0.get(address).call().map_err(|e| Error::Network(e.to_string()))?;
        let address = response.get_uri().to_string();
        let limit = match want {
            Want::Page => MAX_PAGE_BYTES,
            Want::Answer => MAX_ANSWER_BYTES,
            Want::Picture => MAX_PICTURE_BYTES,
        };
        let mut body = Vec::new();
        let mut reader = response.body_mut().as_reader().take(limit);
        let mut chunk = [0; 16 * 1024];
        let mut past_its_head = false;
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => {
                    // The end of the head may lie across two chunks.
                    let seen = body.len().saturating_sub(8);
                    body.extend_from_slice(&chunk[..count]);
                    let ends =
                        want == Want::Page && !past_its_head && find_ignoring_case(&body[seen..], b"</head").is_some();
                    if ends {
                        past_its_head = Head::of(&decoded(&body)).title.is_empty();
                        if !past_its_head {
                            break;
                        }
                    }
                }
                // Half a page may say enough; half a picture doesn't.
                Err(_) if want == Want::Page && !body.is_empty() => break,
                Err(e) => return Err(Error::Network(e.to_string())),
            }
        }
        if want == Want::Picture && body.len() as u64 >= limit {
            return Err(Error::Network("the picture is too big".into()));
        }
        Ok(Fetched { address, body })
    }
}

fn settings() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(6)))
        .timeout_send_request(Some(Duration::from_secs(6)))
        .timeout_recv_response(Some(Duration::from_secs(8)))
        .timeout_recv_body(Some(Duration::from_secs(10)))
        .max_redirects(5)
        .proxy(None)
        // Some sites give nothing to a client without one. It says neither
        // whose this is nor which app asks.
        .user_agent("Mozilla/5.0 (compatible; LinkPreview/1.0)")
}

/// Looks names up, and keeps the addresses that are on the public internet.
/// It's asked before every connection, also for a redirect and for a site
/// written as a number, so nothing gets around it.
#[derive(Debug)]
struct PublicOnly;

impl Resolver for PublicOnly {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let mut public = self.empty();
        for address in DefaultResolver::default().resolve(uri, config, timeout)?.iter() {
            if is_public(address.ip()) {
                public.push(*address);
            }
        }
        if public.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(public)
    }
}

/// Like `PublicOnly`, and only for the sites in `sites.rs`, without those of
/// their short addresses that are counted. On a site of their own, whoever
/// sends a link could see when it's read and from which address. Being asked
/// before every connection, it also stops a redirect to such a site, and a
/// picture that is on one.
#[derive(Debug)]
struct KnownOnly;

impl Resolver for KnownOnly {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        if !uri.host().is_some_and(of_a_known_site) {
            return Err(ureq::Error::HostNotFound);
        }
        PublicOnly.resolve(uri, config, timeout)
    }
}

/// Where the sites in `sites.rs` keep their pictures and answer questions.
/// Only names that are all the company's: nobody else can put a server there.
const THEIR_OWN: &[&str] = &[
    "cdninstagram.com",
    "discordapp.com",
    "discordapp.net",
    "fbcdn.net",
    "flixcart.com",
    "githubassets.com",
    "gstatic.com",
    "hotstarext.com",
    "jtvnw.net",
    "licdn.com",
    "media-amazon.com",
    "mzstatic.com",
    "nflximg.net",
    "nflxso.net",
    "pinimg.com",
    "redditmedia.com",
    "scdn.co",
    "sndcdn.com",
    "spotifycdn.com",
    "ssl-images-amazon.com",
    "telegram-cdn.org",
    "telesco.pe",
    "twimg.com",
    "wikimedia.org",
    "ytimg.com",
];

/// The same, for hosts under a name that also has other people's pages or
/// machines, and where the short addresses of Google's maps lead.
const THEIR_HOSTS: &[&str] = &[
    "avatars.githubusercontent.com",
    "google.co.in",
    "google.com",
    "lh3.googleusercontent.com",
    "lh4.googleusercontent.com",
    "lh5.googleusercontent.com",
    "lh6.googleusercontent.com",
    "lh7-rt.googleusercontent.com",
    "lh7-us.googleusercontent.com",
    "play-lh.googleusercontent.com",
    "pps.whatsapp.net",
    "publish.x.com",
    "repository-images.githubusercontent.com",
    "www.google.co.in",
    "www.google.com",
];

fn of_a_known_site(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let address = format!("https://{host}/");
    let at = Address::new(&address);
    (at.site() != Site::Web && !at.is_counted())
        || THEIR_HOSTS.contains(&&*host)
        || THEIR_OWN.iter().any(|own| host.strip_suffix(own).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')))
}

/// Reads what's at `address`, or `None` if it says nothing its address
/// doesn't say already.
pub(crate) fn read(address: &str, get: Get<'_>) -> Result<Option<Page>> {
    let at = Address::new(address);
    if !address.starts_with("https://") {
        return Ok(None);
    }
    let (mut page, picture) = match at.site() {
        // The number is in the address, and the page only says "WhatsApp".
        Site::WhatsApp if !matches!(at.host, "chat.whatsapp.com" | "whatsapp.com") => return Ok(None),
        // These tell nothing to anyone who isn't signed in.
        Site::TikTok | Site::Reddit => return Ok(None),
        // These only talk about themselves, and would see who may be joining.
        Site::GoogleMeet | Site::Zoom | Site::Teams => return Ok(None),
        // These turn away whatever isn't a browser.
        Site::Imdb | Site::Medium | Site::Quora | Site::StackOverflow | Site::Swiggy | Site::Zomato => return Ok(None),
        Site::YouTube | Site::YouTubeMusic
            if matches!(at.what().as_str(), "Video" | "Short" | "Live" | "Playlist" | "Song") =>
        {
            video(address, get)?
        }
        Site::X if at.path.contains(&"status") => post(address, get)?,
        Site::X => return Ok(None),
        Site::Spotify if !at.what().is_empty() => song(address, &at, get)?,
        // Its picture is a map of where the address isn't about, but where
        // whoever asks seems to be.
        Site::GoogleMaps | Site::AppleMaps => (place(address, get)?, None),
        Site::Wikipedia if at.what() == "Article" => article(&at, get)?,
        Site::Pinterest if at.path.contains(&"pin") => pin(address, get)?,
        Site::SoundCloud if matches!(at.what().as_str(), "Track" | "Playlist") => track(address, get)?,
        _ => any(address, &at, get)?,
    };
    page.title = words(&page.title, MAX_TITLE);
    page.description = words(&page.description, MAX_DESCRIPTION);
    if page.description == page.title {
        page.description.clear();
    }
    // Without its picture a page still has its words.
    page.picture =
        picture.and_then(|picture| get(&picture, Want::Picture).ok()).map(|p| p.body).filter(|p| drawable(p));
    Ok((!page.title.is_empty()).then_some(page))
}

/// A page, and where its picture is.
type Described = (Page, Option<String>);

/// Sites with many pages answer questions about them (oEmbed), in a few
/// hundred bytes rather than a page of a megabyte.
fn answer(question: &str, address: &str, rest: &str, get: Get<'_>) -> Result<serde_json::Value> {
    let body = get(&format!("{question}?url={}{rest}", quoted(address)), Want::Answer)?.body;
    serde_json::from_slice(&body).map_err(|e| Error::Network(format!("not an answer: {e}")))
}

fn text_of(answer: &serde_json::Value, name: &str) -> String {
    answer[name].as_str().unwrap_or_default().to_string()
}

fn video(address: &str, get: Get<'_>) -> Result<Described> {
    let answer = answer("https://www.youtube.com/oembed", address, "&format=json", get)?;
    let page = Page { title: text_of(&answer, "title"), description: text_of(&answer, "author_name"), picture: None };
    Ok((page, secure(&text_of(&answer, "thumbnail_url"), address)))
}

/// Whoever wrote it, and what it says.
fn post(address: &str, get: Get<'_>) -> Result<Described> {
    let answer = answer("https://publish.x.com/oembed", address, "&omit_script=1&dnt=true", get)?;
    let author = text_of(&answer, "author_name");
    let author_url = text_of(&answer, "author_url");
    let title = match Address::new(&author_url).what() {
        name if name.starts_with('@') && !author.is_empty() => format!("{author} ({name})"),
        name if name.starts_with('@') => name,
        _ => author,
    };
    let html = text_of(&answer, "html");
    let said = html.find("<p").and_then(|at| html[at..].split_once('>')).map_or("", |(_, rest)| rest);
    let said = without_tags(said.split_once("</p>").map_or(said, |(said, _)| said));
    // A photo or a video in it is a short link at the end.
    let said = said.trim_end();
    let last = said.rsplit(char::is_whitespace).next().unwrap_or_default();
    let said = if ["pic.twitter.com/", "pic.x.com/", "https://t.co/"].iter().any(|p| last.starts_with(p)) {
        &said[..said.len() - last.len()]
    } else {
        said
    };
    Ok((Page { title, description: said.to_string(), picture: None }, None))
}

fn song(address: &str, at: &Address<'_>, get: Get<'_>) -> Result<Described> {
    let answer = answer("https://open.spotify.com/oembed", address, "", get)?;
    let page = Page { title: text_of(&answer, "title"), description: at.what(), picture: None };
    Ok((page, secure(&text_of(&answer, "thumbnail_url"), address)))
}

/// Its name, and its first lines.
fn article(at: &Address<'_>, get: Get<'_>) -> Result<Described> {
    // "hi.m.wikipedia.org" has the same ones, for phones.
    let host = at.host.replace(".m.wikipedia.org", ".wikipedia.org");
    let name = at.path[1..].join("%2F");
    let body = get(&format!("https://{host}/api/rest_v1/page/summary/{name}"), Want::Answer)?.body;
    let answer: serde_json::Value =
        serde_json::from_slice(&body).map_err(|e| Error::Network(format!("not an answer: {e}")))?;
    let page = Page { title: text_of(&answer, "title"), description: text_of(&answer, "extract"), picture: None };
    // As it was uploaded can be larger than any phone needs.
    let whole = &answer["originalimage"];
    let small = whole["width"].as_u64().is_some_and(|width| width <= 2000);
    let picture = text_of(if small { whole } else { &answer["thumbnail"] }, "source");
    Ok((page, secure(&picture, "")))
}

fn pin(address: &str, get: Get<'_>) -> Result<Described> {
    let answer = answer("https://www.pinterest.com/oembed.json", address, "", get)?;
    let page = Page { title: text_of(&answer, "title"), description: text_of(&answer, "author_name"), picture: None };
    // The same picture, in the size its page has.
    let picture = text_of(&answer, "thumbnail_url").replacen("/236x/", "/736x/", 1);
    Ok((page, secure(&picture, address)))
}

/// "Flickermood by Forss" is Flickermood, and under it Forss.
fn track(address: &str, get: Get<'_>) -> Result<Described> {
    let answer = answer("https://soundcloud.com/oembed", address, "&format=json", get)?;
    let author = text_of(&answer, "author_name");
    let title = text_of(&answer, "title");
    let title = title.strip_suffix(&format!(" by {author}")).unwrap_or(&title).to_string();
    Ok((Page { title, description: author, picture: None }, secure(&text_of(&answer, "thumbnail_url"), address)))
}

/// A place's name is in the address its short one leads to.
fn place(address: &str, get: Get<'_>) -> Result<Page> {
    let name = |address: &str| {
        let at = Address::new(address);
        let mut parts = at.path.iter().skip_while(|p| **p != "place").skip(1);
        parts
            .next()
            .filter(|p| at.site() == Site::GoogleMaps && !p.starts_with('@'))
            .map(|p| unquoted(&p.replace('+', " ")))
    };
    let title = match name(address) {
        Some(name) => Some(name),
        None if Address::new(address).host == "maps.app.goo.gl" => name(&get(address, Want::Page)?.address),
        None => None,
    };
    Ok(Page { title: title.unwrap_or_default(), ..Page::default() })
}

/// Any other site: what its page has for the previews of other apps.
fn any(address: &str, at: &Address<'_>, get: Get<'_>) -> Result<Described> {
    let fetched = get(address, Want::Page)?;
    if asks_to_sign_in(&Address::new(&fetched.address)) && !asks_to_sign_in(at) {
        return Ok(Described::default());
    }
    let head = Head::of(&decoded(&fetched.body));
    let site = at.name();
    let title = words(&head.title, usize::MAX);
    let title = without_the_site(without_the_usual(&title, at.site()), &site, at.host, &head.site_name);
    let mut picture = head.picture.and_then(|p| secure(&p, &fetched.address));
    let mut page = Page { title, description: head.description, picture: None };
    if at.site() == Site::GitHub {
        // A repository's name and what it's about are its title in one, and
        // then its description again.
        let (name, about) = page.title.split_once(": ").unwrap_or((&page.title, ""));
        if name.eq_ignore_ascii_case(&at.what()) {
            (page.title, page.description) = (name.to_string(), about.to_string());
        }
    }
    if at.site() == Site::WhatsApp {
        // An invite or a channel that's gone only has WhatsApp's own words
        // and logo.
        if ["WhatsApp Channel", "WhatsApp Group Invite", "Share on WhatsApp"].contains(&&*page.title) {
            page.title.clear();
        }
        page.description = at.what();
        picture = picture.filter(|p| Address::new(p).host != "static.whatsapp.net");
    }
    Ok((page, picture))
}

/// Whether it's where sites send those they don't know, which says nothing of
/// the page behind it.
fn asks_to_sign_in(at: &Address<'_>) -> bool {
    matches!(at.host, "accounts.google.com" | "login.microsoftonline.com" | "login.live.com")
        || at.path.first().is_some_and(|first| matches!(*first, "login" | "login.php" | "signin" | "authwall"))
}

/// What some sites have around every title.
fn without_the_usual(title: &str, site: Site) -> &str {
    let (before, after) = match site {
        Site::Netflix => ("Watch ", " | Netflix Official Site"),
        Site::GooglePlay => ("", " - Apps on Google Play"),
        Site::AppleMusic => ("", " on Apple Music"),
        Site::Snapchat => ("", " on Snapchat"),
        _ => return title,
    };
    let title = title.strip_suffix(after).unwrap_or(title);
    title.strip_prefix(before).unwrap_or(title)
}

/// What the head of a page says it is.
#[derive(Debug, Default, PartialEq, Eq)]
struct Head {
    title: String,
    description: String,
    picture: Option<String>,
    site_name: String,
}

impl Head {
    fn of(html: &str) -> Self {
        // What's meant for previews comes first, then what every page has.
        let mut titles: [String; 3] = Default::default();
        let mut descriptions: [String; 3] = Default::default();
        let mut pictures: [String; 3] = Default::default();
        let mut site_name = String::new();
        let set = |place: &mut String, value: String| {
            if place.is_empty() {
                *place = value;
            }
        };
        let mut rest = html;
        while let Some(at) = rest.find('<') {
            rest = &rest[at + 1..];
            if let Some(comment) = rest.strip_prefix("!--") {
                rest = comment.split_once("-->").map_or("", |(_, rest)| rest);
                continue;
            }
            let name = &rest[..rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '/')).unwrap_or(rest.len())];
            let name = name.to_ascii_lowercase();
            // Some pages only say it further on.
            if matches!(&*name, "/head" | "body") && titles.iter().any(|title| !title.trim().is_empty()) {
                break;
            }
            let (attributes, after) = attributes(&rest[name.len()..]);
            rest = after;
            match &*name {
                "title" => {
                    let end = find_ignoring_case(rest.as_bytes(), b"</title").unwrap_or(rest.len());
                    set(&mut titles[2], unescaped(&rest[..end]));
                    rest = &rest[end..];
                }
                // What's in these isn't the page's.
                "script" | "style" | "svg" | "noscript" | "template" => {
                    let end = format!("</{name}");
                    let end = find_ignoring_case(rest.as_bytes(), end.as_bytes()).unwrap_or(rest.len());
                    rest = &rest[end..];
                }
                "meta" => {
                    let value = |names: &[&str]| {
                        attributes.iter().find(|(n, _)| names.contains(&&**n)).map(|(_, v)| v.trim().to_string())
                    };
                    let (Some(what), Some(content)) = (value(&["property", "name", "itemprop"]), value(&["content"]))
                    else {
                        continue;
                    };
                    match &*what.to_ascii_lowercase() {
                        "og:title" => set(&mut titles[0], content),
                        "twitter:title" => set(&mut titles[1], content),
                        "og:description" => set(&mut descriptions[0], content),
                        "twitter:description" => set(&mut descriptions[1], content),
                        "description" => set(&mut descriptions[2], content),
                        "og:image:secure_url" => set(&mut pictures[0], content),
                        "og:image" | "og:image:url" => set(&mut pictures[1], content),
                        "twitter:image" | "twitter:image:src" => set(&mut pictures[2], content),
                        "og:site_name" => set(&mut site_name, content),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        let first = |of: [String; 3]| of.into_iter().find(|s| !s.trim().is_empty());
        Self {
            title: first(titles).unwrap_or_default(),
            description: first(descriptions).unwrap_or_default(),
            picture: first(pictures),
            site_name,
        }
    }
}

/// A tag's attributes, names in lower case, and what follows the tag.
fn attributes(tag: &str) -> (Vec<(String, String)>, &str) {
    let mut found = Vec::new();
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            return (found, rest);
        }
        if let Some(after) = rest.strip_prefix('>') {
            return (found, after);
        }
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/')).unwrap_or(rest.len());
        // A stray "=" has no name in front: past it, so this always ends.
        let end = if end == 0 { 1 } else { end };
        let name = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let Some(value) = rest.strip_prefix('=').map(str::trim_start) else {
            continue;
        };
        let (value, after) = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split_once(quote).unwrap_or((&value[1..], "")),
            _ => value.split_at(value.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(value.len())),
        };
        rest = after;
        // No page needs more, and a made-up one could have millions.
        if found.len() < 32 {
            found.push((name, unescaped(value)));
        }
    }
}

/// Text from a page with `&amp;` and the like turned back.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        match end.and_then(|end| Some((end, entity(&rest[1..end])?))) {
            Some((end, c)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "middot" => '·',
        "bull" => '•',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "euro" => '€',
        "pound" => '£',
        "deg" => '°',
        "times" => '×',
        "eacute" => 'é',
        "egrave" => 'è',
        "agrave" => 'à',
        "ccedil" => 'ç',
        "ouml" => 'ö',
        "uuml" => 'ü',
        "auml" => 'ä',
        "szlig" => 'ß',
        "ntilde" => 'ñ',
        _ => return None,
    })
}

/// The text of a piece of a page: a line break is a space, and other tags
/// are left out.
fn without_tags(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some((text, tag)) = rest.split_once('<') {
        out.push_str(text);
        if tag.starts_with("br") {
            out.push(' ');
        }
        rest = tag.split_once('>').map_or("", |(_, rest)| rest);
    }
    out.push_str(rest);
    unescaped(&out)
}

/// "Bengaluru - Wikipedia" on Wikipedia is "Bengaluru": the preview says
/// which site it is anyway.
fn without_the_site(title: &str, site: &str, host: &str, site_name: &str) -> String {
    let plain =
        |name: &str| -> String { name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() };
    let same = |part: &str| {
        let part = plain(part);
        !part.is_empty()
            && (part == plain(site_name)
                || part == plain(site)
                || host.split('.').any(|label| label.len() > 2 && plain(label) == part))
    };
    if same(title) {
        return String::new();
    }
    for mark in [" | ", " - ", " – ", " — ", " • ", " · ", ": "] {
        if let Some((rest, last)) = title.rsplit_once(mark) {
            // "NASA (@nasa) • Instagram photos and videos"
            if same(last) || (mark == " • " && last.starts_with(site)) {
                return without_the_site(rest, site, host, site_name);
            }
        }
        if let Some((first, rest)) = title.split_once(mark) {
            if same(first) {
                return without_the_site(rest, site, host, site_name);
            }
        }
    }
    title.trim().to_string()
}

/// Words fit to show: on one line, without characters that hide or turn text
/// around, and at most `max` characters, cut between two words.
pub(crate) fn words(text: &str, max: usize) -> String {
    let odd = |c: char| {
        matches!(c, '\u{AD}' | '\u{61C}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF0}'..='\u{FFFB}')
    };
    let mut out = String::new();
    let mut count = 0;
    let mut cut = None;
    for word in text.split(|c: char| c.is_whitespace() || c.is_control()) {
        let word: String = word.chars().filter(|&c| !odd(c)).collect();
        if word.is_empty() {
            continue;
        }
        let gap = usize::from(!out.is_empty());
        let length = word.chars().count();
        if count + gap + length > max {
            // The first word may be longer than there's room for.
            let room = if out.is_empty() { max.saturating_sub(1) } else { 0 };
            cut = Some(word.chars().take(room).collect::<String>());
            break;
        }
        if gap == 1 {
            out.push(' ');
        }
        out.push_str(&word);
        count += gap + length;
    }
    if let Some(piece) = cut {
        out.push_str(&piece);
        while out.chars().count() >= max && out.pop().is_some() {}
        out.push('…');
    }
    out
}

/// A page's text. Nearly all are UTF-8; what isn't is read as the old
/// Western letters, where the ones that matter are the same.
fn decoded(body: &[u8]) -> String {
    match std::str::from_utf8(body) {
        Ok(text) => text.to_string(),
        // Cut off in the middle of a letter.
        Err(e) if e.error_len().is_none() => String::from_utf8_lossy(&body[..e.valid_up_to()]).into_owned(),
        Err(_) => {
            let start = &body[..body.len().min(4096)];
            let western = ["iso-8859-1", "windows-1252", "latin1"];
            if western.iter().any(|c| find_ignoring_case(start, c.as_bytes()).is_some()) {
                body.iter().map(|&b| b as char).collect()
            } else {
                String::from_utf8_lossy(body).into_owned()
            }
        }
    }
}

fn find_ignoring_case(text: &[u8], what: &[u8]) -> Option<usize> {
    text.windows(what.len()).position(|w| w.eq_ignore_ascii_case(what))
}

/// The address of something on the page at `page`, over https.
fn secure(address: &str, page: &str) -> Option<String> {
    let address = address.trim();
    if address.is_empty() || address.len() > 4096 || address.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let lower = address.get(..8).unwrap_or(address).to_ascii_lowercase();
    if lower.starts_with("https://") {
        return Some(address.to_string());
    }
    if lower.starts_with("http://") {
        return Some(format!("https://{}", &address[7..]));
    }
    if let Some(rest) = address.strip_prefix("//") {
        return Some(format!("https://{rest}"));
    }
    let rest = page.strip_prefix("https://")?;
    let site = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    if address.starts_with('/') {
        return Some(format!("https://{site}{address}"));
    }
    // "data:…" is the picture itself, and others aren't the web's.
    if address.split(['/', '?', '#']).next().is_some_and(|start| start.contains(':')) {
        return None;
    }
    let path = &rest[site.len()..rest.find(['?', '#']).unwrap_or(rest.len())];
    let folder = path.rfind('/').map_or("/", |at| &path[..=at]);
    Some(format!("https://{site}{folder}{address}"))
}

/// Whether these bytes start like a photo or drawing the phones can open.
fn drawable(picture: &[u8]) -> bool {
    picture.starts_with(&[0xFF, 0xD8, 0xFF])
        || picture.starts_with(b"\x89PNG\r\n\x1a\n")
        || picture.starts_with(b"GIF8")
        || (picture.starts_with(b"RIFF") && picture.get(8..12) == Some(b"WEBP"))
        || picture.get(4..12).is_some_and(|t| t == b"ftypavif" || t == b"ftypavis")
}

/// An address as a value in another one.
fn quoted(address: &str) -> String {
    let mut out = String::with_capacity(address.len() + 16);
    for byte in address.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) fn unquoted(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        io::Write,
        net::TcpListener,
        time::{Duration, Instant},
    };

    use super::*;

    /// A web of a few pages; anything else isn't there. Also says what was
    /// asked for.
    fn from<'a>(
        pages: &'a [(&'a str, &'a str)],
        asked: &'a RefCell<Vec<String>>,
    ) -> impl Fn(&str, Want) -> Result<Fetched> + 'a {
        move |address, _| {
            asked.borrow_mut().push(address.to_string());
            let found = pages.iter().find(|(a, _)| *a == address);
            let (_, body) = found.ok_or_else(|| Error::Network(format!("nothing at {address}")))?;
            // "-> address" leads there.
            if let Some(to) = body.strip_prefix("-> ") {
                return Ok(Fetched { address: to.to_string(), body: Vec::new() });
            }
            let body = body.strip_prefix("JPEG").map_or(body.as_bytes().to_vec(), |_| vec![0xFF, 0xD8, 0xFF, 0xE0]);
            Ok(Fetched { address: address.to_string(), body })
        }
    }

    fn reading(address: &str, pages: &[(&str, &str)]) -> Option<(String, String, bool)> {
        let asked = RefCell::default();
        let page = read(address, &from(pages, &asked)).unwrap();
        page.map(|p| (p.title, p.description, p.picture.is_some()))
    }

    fn page(title: &str, description: &str, picture: bool) -> Option<(String, String, bool)> {
        Some((title.into(), description.into(), picture))
    }

    #[test]
    fn a_video_is_its_title_channel_and_picture() {
        let answer = r#"{"title":"Rick Astley - Never Gonna Give You Up","author_name":"Rick Astley",
            "thumbnail_url":"https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"}"#;
        assert_eq!(
            reading(
                "https://youtu.be/dQw4w9WgXcQ?t=1",
                &[
                    (
                        "https://www.youtube.com/oembed?url=https%3A%2F%2Fyoutu.be%2FdQw4w9WgXcQ%3Ft%3D1&format=json",
                        answer
                    ),
                    ("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg", "JPEG"),
                ],
            ),
            page("Rick Astley - Never Gonna Give You Up", "Rick Astley", true),
        );
    }

    #[test]
    fn a_post_is_who_wrote_it_and_what_it_says() {
        let ask = "https://publish.x.com/oembed?url=https%3A%2F%2Fx.com%2Fjack%2Fstatus%2F20&omit_script=1&dnt=true";
        let post = |said: &str| {
            let html =
                format!("<blockquote class=\"t\"><p lang=\"en\" dir=\"ltr\">{said}</p>&mdash; jack</blockquote>");
            serde_json::json!({ "author_name": "jack", "author_url": "https://x.com/jack", "html": html }).to_string()
        };
        for (said, shown) in [
            ("just setting up my twttr", "just setting up my twttr"),
            ("two<br>lines &amp; <a href=\"https://x.com/hashtag/a\">#a</a>", "two lines & #a"),
            ("a photo <a href=\"https://t.co/abc\">pic.twitter.com/abc</a>", "a photo"),
            ("<a href=\"https://t.co/abc\">https://t.co/abc</a>", ""),
        ] {
            assert_eq!(
                reading("https://x.com/jack/status/20", &[(ask, &post(said))]),
                page("jack (@jack)", shown, false)
            );
        }
    }

    #[test]
    fn any_page_is_what_it_tells_other_apps() {
        let html = r#"<!doctype html><html><head><meta charset=utf-8>
            <!-- <meta property="og:title" content="not this"> -->
            <script>var a = '<meta property="og:title" content="nor this">';</script>
            <title>Bengaluru - Wikipedia</title>
            <META content='The capital of   Karnataka &amp; more' NAME='description' >
            <meta property="og:image" content="//upload.example.org/b.jpg?a=1&amp;b=2"/>
            </head><body><meta property="og:title" content="nor that"></body>"#;
        assert_eq!(
            reading(
                "https://en.wikipedia.org/w/index.php?title=Bengaluru",
                &[
                    ("https://en.wikipedia.org/w/index.php?title=Bengaluru", html),
                    ("https://upload.example.org/b.jpg?a=1&b=2", "JPEG")
                ]
            ),
            page("Bengaluru", "The capital of Karnataka & more", true),
        );
        // Its words count without its picture, and a page without a title
        // has nothing to show.
        let two = [("https://a.com/x", "<title>Hello</title><meta property=og:image content=/no.png>")];
        assert_eq!(reading("https://a.com/x", &two), page("Hello", "", false));
        assert_eq!(reading("https://a.com/x", &[("https://a.com/x", "<h1>Hello</h1>")]), None);
    }

    #[test]
    fn what_a_page_is_called_can_come_after_its_head() {
        let late = "<head><script>'</head>'</script></head><body><svg><title>Menu</title></svg>
            <meta property=og:title content='NASA on Snapchat'><meta property=og:description content=Hello></body>";
        let address = "https://www.snapchat.com/@nasa";
        assert_eq!(reading(address, &[(address, late)]), page("NASA", "Hello", false));
    }

    #[test]
    fn a_sign_in_page_says_nothing() {
        let address = "https://docs.google.com/document/d/1/edit";
        let asked = RefCell::default();
        let away = [(address, "-> https://accounts.google.com/v3/signin?continue=x")];
        assert_eq!(read(address, &from(&away, &asked)).unwrap(), None);
        assert!(!asks_to_sign_in(&Address::new("https://example.com/news/login")));
    }

    #[test]
    fn an_article_is_its_name_first_lines_and_picture() {
        let answer = |width: u32| {
            serde_json::json!({ "title": "AC/DC", "extract": "AC/DC are a rock band.",
                "thumbnail": { "source": "https://thumb.example.org/small.jpg", "width": 330 },
                "originalimage": { "source": "https://thumb.example.org/whole.jpg", "width": width } })
            .to_string()
        };
        let ask = "https://en.wikipedia.org/api/rest_v1/page/summary/AC%2FDC";
        for (width, picture) in
            [(960, "https://thumb.example.org/whole.jpg"), (6000, "https://thumb.example.org/small.jpg")]
        {
            for address in ["https://en.wikipedia.org/wiki/AC/DC", "https://en.m.wikipedia.org/wiki/AC/DC#History"] {
                assert_eq!(
                    reading(address, &[(ask, &answer(width)), (picture, "JPEG")]),
                    page("AC/DC", "AC/DC are a rock band.", true)
                );
            }
        }
    }

    #[test]
    fn a_pin_and_a_track_are_what_their_sites_answer() {
        let pin = r#"{"title":"Next stop","author_name":"Kent","thumbnail_url":"https://i.pinimg.com/236x/a.jpg"}"#;
        assert_eq!(
            reading(
                "https://in.pinterest.com/pin/12/",
                &[
                    ("https://www.pinterest.com/oembed.json?url=https%3A%2F%2Fin.pinterest.com%2Fpin%2F12%2F", pin),
                    ("https://i.pinimg.com/736x/a.jpg", "JPEG"),
                ]
            ),
            page("Next stop", "Kent", true)
        );
        let track = r#"{"title":"Flickermood by Forss","author_name":"Forss","description":"<a>x</a>"}"#;
        assert_eq!(
            reading(
                "https://soundcloud.com/forss/a",
                &[("https://soundcloud.com/oembed?url=https%3A%2F%2Fsoundcloud.com%2Fforss%2Fa&format=json", track)]
            ),
            page("Flickermood", "Forss", false)
        );
    }

    #[test]
    fn a_repository_is_its_name_and_what_its_about() {
        let html = "<title>GitHub - rust-lang/rust: Safe and fast</title><meta name=description content='Safe and fast - rust-lang/rust'>";
        let address = "https://github.com/rust-lang/rust";
        assert_eq!(reading(address, &[(address, html)]), page("rust-lang/rust", "Safe and fast", false));
    }

    #[test]
    fn what_a_site_puts_around_every_title_is_left_out() {
        for (address, title, shown) in [
            ("https://www.netflix.com/in/title/1", "Watch Stranger Things | Netflix Official Site", "Stranger Things"),
            ("https://play.google.com/store/apps/details?id=a", "WhatsApp - Apps on Google Play", "WhatsApp"),
            ("https://music.apple.com/in/album/a/1", "1989 by Taylor Swift on Apple Music", "1989 by Taylor Swift"),
            ("https://www.twitch.tv/shroud", "shroud - Twitch", "shroud"),
        ] {
            let html = format!("<title>{title}</title>");
            assert_eq!(reading(address, &[(address, &html)]), page(shown, "", false));
        }
    }

    #[test]
    fn the_sites_own_name_is_left_out_of_a_title() {
        for (title, site, host, shown) in [
            ("GitHub - rust-lang/rust: Safe and fast", "GitHub", "github.com", "rust-lang/rust: Safe and fast"),
            ("Google | LinkedIn", "LinkedIn", "linkedin.com", "Google"),
            ("NASA (@nasa) • Instagram photos and videos", "Instagram", "instagram.com", "NASA (@nasa)"),
            ("Google Maps", "Google Maps", "google.com", ""),
            ("Flipkart", "flipkart.com", "flipkart.com", ""),
            ("A - B - C", "a.com", "a.com", "A - B - C"),
            ("Spider-Man: No Way Home", "imdb.com", "imdb.com", "Spider-Man: No Way Home"),
        ] {
            assert_eq!(without_the_site(title, site, host, ""), shown, "{title}");
        }
        assert_eq!(without_the_site("News | The Daily", "daily.example", "daily.example", "The Daily"), "News");
    }

    /// A place is named by its address; the map on its page would be of
    /// where the person asking is.
    #[test]
    fn a_place_is_its_name_and_no_picture() {
        let long = "https://www.google.com/maps/place/India+Gate,+New+Delhi/@28.6,77.2,17z/data=1";
        assert_eq!(reading(long, &[]), page("India Gate, New Delhi", "", false));
        let short = "https://maps.app.goo.gl/abc";
        assert_eq!(
            reading(short, &[(short, "-> https://www.google.com/maps/place/Caf%C3%A9+Noir/@1,2")]),
            page("Café Noir", "", false)
        );
        assert_eq!(reading(short, &[(short, "-> https://www.google.com/maps/@1,2,3z")]), None);
        assert_eq!(reading(short, &[(short, "-> https://evil.example/maps/place/Bank")]), None);
    }

    #[test]
    fn whatsapp_groups_have_names_and_dead_invites_nothing() {
        let group = "https://chat.whatsapp.com/AbC";
        let html = |title: &str, picture: &str| {
            format!("<meta property=og:title content='{title}'><meta property=og:image content='{picture}'>")
        };
        let live = html("Goa trip", "https://pps.whatsapp.net/g.jpg");
        let pages = [(group, &*live), ("https://pps.whatsapp.net/g.jpg", "JPEG")];
        assert_eq!(reading(group, &pages), page("Goa trip", "Group invite", true));
        let dead = html("WhatsApp Group Invite", "https://static.whatsapp.net/logo.png");
        assert_eq!(reading(group, &[(group, &dead), ("https://static.whatsapp.net/logo.png", "JPEG")]), None);
    }

    /// Nothing is asked of a site when the answer wouldn't help.
    #[test]
    fn some_links_are_never_fetched() {
        for address in [
            "https://wa.me/919876543210",
            "https://api.whatsapp.com/send?phone=919876543210",
            "https://www.tiktok.com/@a/video/1",
            "https://www.reddit.com/r/rust/",
            "https://x.com/jack",
            "https://meet.google.com/abc-defg-hij",
            "https://us05web.zoom.us/j/1?pwd=a",
            "https://teams.microsoft.com/l/meetup-join/1",
            "https://stackoverflow.com/questions/1/a-b",
            "http://example.com/plain",
        ] {
            let asked = RefCell::default();
            assert_eq!(read(address, &from(&[], &asked)).unwrap(), None);
            assert!(asked.borrow().is_empty(), "{address}");
        }
    }

    #[test]
    fn words_are_clean_and_short() {
        assert_eq!(words("  a\n\tb\u{0}c  ", 10), "a b c");
        assert_eq!(words("\u{202E}evil\u{2066} te\u{200B}xt\u{FEFF}", 50), "evil text");
        // Joiners stay: emoji and Indic letters are made with them.
        assert_eq!(words("👩\u{200D}💻 क्\u{200D}ष", 50), "👩\u{200D}💻 क्\u{200D}ष");
        assert_eq!(words("one two three", 9), "one two…");
        assert_eq!(words("one two three", 13), "one two three");
        assert_eq!(words("aaaaaaaaaa", 5), "aaaa…");
        assert_eq!(words("", 5), "");
        for max in 1..30 {
            assert!(words("some words, longer than there is room for", max).chars().count() <= max, "{max}");
        }
    }

    #[test]
    fn pictures_are_found_from_where_the_page_is() {
        let page = "https://a.com/news/today/index.html?x=/y";
        for (address, found) in [
            ("https://b.com/p.jpg", Some("https://b.com/p.jpg")),
            ("http://b.com/p.jpg", Some("https://b.com/p.jpg")),
            ("//b.com/p.jpg", Some("https://b.com/p.jpg")),
            ("/p.jpg", Some("https://a.com/p.jpg")),
            ("p.jpg", Some("https://a.com/news/today/p.jpg")),
            ("img/p.jpg?v=a:b", Some("https://a.com/news/today/img/p.jpg?v=a:b")),
            ("data:image/png;base64,AAAA", None),
            ("file:///etc/passwd", None),
            ("javascript:alert(1)", None),
            ("", None),
        ] {
            assert_eq!(secure(address, page).as_deref(), found, "{address}");
        }
        assert_eq!(secure("p.jpg", "https://a.com").as_deref(), Some("https://a.com/p.jpg"));
    }

    #[test]
    fn odd_pages_do_no_harm_and_are_read_quickly() {
        let start = Instant::now();
        for piece in
            ["<", "<meta ", "<meta a=\"", "<!--", "<title", "<script>", "&", "&#x", "<a =", "=\"", "<meta/", "é<"]
        {
            Head::of(&piece.repeat(MAX_PAGE_BYTES as usize / piece.len()));
            Head::of(&format!("<title>T</title>{}", piece.repeat(1000)));
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
        assert_eq!(unescaped("&#x1F600; &#0; &#xD800; &nope; &amp;lt; &"), "😀 \0 &#xD800; &nope; &lt; &");
        assert_eq!(decoded(b"caf\xc3\xa9 caf\xc3"), "café caf");
        assert_eq!(decoded(b"<meta charset=iso-8859-1>caf\xe9 au lait"), "<meta charset=iso-8859-1>café au lait");
    }

    /// A little server on this computer, to be kept away from.
    fn inside(answer: &'static str) -> (u16, std::sync::mpsc::Receiver<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (reached, was_reached) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = reached.send(());
                let mut stream = stream;
                let _ = stream.read(&mut [0; 1024]);
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        (port, was_reached)
    }

    /// Nothing on the device's own network is contacted, whichever way its
    /// address is written.
    #[test]
    fn the_devices_own_network_is_out_of_reach() {
        let (port, reached) = inside("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nhi");
        // As it's used, and again without https, since the server has none.
        let secure = Web::new();
        let plain =
            Web(ureq::Agent::with_parts(settings().https_only(false).build(), DefaultConnector::default(), PublicOnly));
        for host in ["127.0.0.1", "localhost", "[::1]", "[::ffff:127.0.0.1]", "0.0.0.0", "127.1", "2130706433"] {
            assert!(secure.get(&format!("https://{host}:{port}/"), Want::Page).is_err(), "{host}");
            assert!(plain.get(&format!("http://{host}:{port}/"), Want::Page).is_err(), "{host}");
        }
        assert!(secure.get("http://example.com/", Want::Page).is_err(), "only https");
        assert!(reached.recv_timeout(Duration::from_millis(200)).is_err(), "something got through");
    }

    /// For a message that's only being read: a site of the sender's own is
    /// never contacted, however the link gets there.
    #[test]
    fn only_known_sites_are_contacted_for_the_reader() {
        for host in [
            "youtube.com",
            "www.youtube.com",
            "WWW.YouTube.com.",
            "youtu.be",
            "i.ytimg.com",
            "open.spotify.com",
            "i.scdn.co",
            "github.com",
            "opengraph.githubassets.com",
            "publish.x.com",
            "en.wikipedia.org",
            "upload.wikimedia.org",
            "m.media-amazon.com",
            "scontent-del1-1.cdninstagram.com",
            "pps.whatsapp.net",
            "maps.app.goo.gl",
            "www.google.com",
            "lh3.googleusercontent.com",
        ] {
            assert!(of_a_known_site(host), "{host}");
        }
        for host in [
            "example.com",
            "youtube.com.example.com",
            "myyoutube.com",
            "notytimg.com",
            "ytimg.com.example.com",
            "raw.githubusercontent.com",
            "someone.github.io",
            "whatsapp.net",
            "sites.google.com",
            "bit.ly",
            "t.co",
            "amzn.to",
            "lnkd.in",
            // Anyone's machine at Google has a name like this.
            "10.20.30.40.bc.googleusercontent.com",
            "127.0.0.1",
            "[::1]",
            "",
        ] {
            assert!(!of_a_known_site(host), "{host}");
        }
        // As it's used: refused before the name is even looked up.
        let (port, reached) = inside("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nhi");
        let error = Web::known_sites().get(&format!("https://localhost:{port}/"), Want::Page).err();
        assert!(matches!(error, Some(Error::Network(_))));
        assert!(Web::known_sites().get("https://example.com/", Want::Page).is_err());
        assert!(reached.recv_timeout(Duration::from_millis(200)).is_err(), "something got through");
    }

    /// A site can't send this device to its own network either.
    #[test]
    fn a_redirect_inside_leads_nowhere() {
        /// Finds the first name where the test's server is, as if it were
        /// out on the internet, and the rest the usual way.
        #[derive(Debug)]
        struct Pretend(u16);
        impl Resolver for Pretend {
            fn resolve(
                &self,
                uri: &Uri,
                config: &Config,
                timeout: NextTimeout,
            ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
                if uri.host() == Some("site.example") {
                    let mut found = self.empty();
                    found.push(([127, 0, 0, 1], self.0).into());
                    return Ok(found);
                }
                PublicOnly.resolve(uri, config, timeout)
            }
        }
        let (secret, reached) = inside("HTTP/1.1 200 OK\r\ncontent-length: 6\r\n\r\nsecret");
        let redirect =
            format!("HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:{secret}/\r\ncontent-length: 0\r\n\r\n");
        let (site, visited) = inside(redirect.leak());
        let web = |only: bool| {
            Web(ureq::Agent::with_parts(
                settings().https_only(only).build(),
                DefaultConnector::default(),
                Pretend(site),
            ))
        };
        assert!(web(false).get("http://site.example/", Want::Page).is_err());
        assert!(visited.recv_timeout(Duration::from_secs(2)).is_ok(), "the site itself was asked");
        assert!(reached.recv_timeout(Duration::from_millis(200)).is_err(), "the redirect got through");
    }
}
