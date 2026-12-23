//! What to say before a link opens.
//!
//! A link leaves the app, for a site that could be anyone's. So the apps ask
//! first: they show the whole address, say that it could be unsafe, and what
//! is odd about it. That's worked out from the address alone: nothing is
//! fetched and nobody is asked. So an address with nothing odd about it can
//! still be a bad one, and the apps never call one safe.
//!
//! Someone can choose not to be asked about a site again. It's kept on this
//! device, and doesn't count for an address with something odd about it.

use std::net::Ipv4Addr;

use messenger_protocol::net::is_public;
use rusqlite::Connection;

use crate::{
    client::{meta_key, Client},
    error::{Error, Result},
    links::{self, BEFORE_A_COUNTRY},
    pages::unquoted,
    sites::{Address, Site},
    store,
};

/// What to show before a link opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkCheck {
    pub url: String,
    /// The address in three parts, so its site stands out: "https://",
    /// "www.youtube.com" and "/watch?v=…".
    pub scheme: String,
    pub host: String,
    pub page: String,
    pub site: Site,
    /// "YouTube", or the site's address: "en.wikipedia.org".
    pub site_name: String,
    /// What's odd about it, in whole sentences. Without any it can still be
    /// unsafe.
    pub warnings: Vec<String>,
    /// Whether not opening it is the better choice.
    pub risky: bool,
    /// Whether to ask before opening it.
    pub ask: bool,
}

impl Client {
    /// What to say before opening a link from a message, and whether to ask
    /// at all.
    pub fn check_link(&self, url: &str) -> Result<LinkCheck> {
        check(url, &trusted(&self.lock()?.conn)?)
    }

    /// Opens this link's site without asking from now on.
    pub fn trust_site(&self, url: &str) -> Result<()> {
        let state = self.lock()?;
        let mut sites = trusted(&state.conn)?;
        let check = check(url, &sites)?;
        if !check.warnings.is_empty() {
            return Err(Error::InvalidInput("there's something odd about this link".into()));
        }
        if check.ask {
            sites.push(known_as(&Address::new(url)));
            store::meta_set(&state.conn, meta_key::TRUSTED_SITES, sites.join("\n").as_bytes())?;
        }
        Ok(())
    }

    /// The sites that open without asking: "YouTube", "example.com".
    pub fn trusted_sites(&self) -> Result<Vec<String>> {
        trusted(&self.lock()?.conn)
    }

    /// Asks about every site again.
    pub fn ask_about_all_sites(&self) -> Result<()> {
        store::meta_delete(&self.lock()?.conn, meta_key::TRUSTED_SITES)
    }
}

fn trusted(conn: &Connection) -> Result<Vec<String>> {
    let sites = store::meta_get_string(conn, meta_key::TRUSTED_SITES)?.unwrap_or_default();
    Ok(sites.lines().map(str::to_string).collect())
}

/// What stands for a link's site among the trusted ones: all of YouTube's
/// addresses are YouTube, and "a.example.com" isn't "b.example.com".
fn known_as(at: &Address<'_>) -> String {
    match at.site() {
        Site::Web => at.host.to_string(),
        site => site.called().to_string(),
    }
}

fn check(url: &str, trusted: &[String]) -> Result<LinkCheck> {
    let scheme = ["https://", "http://"].into_iter().find(|s| url.starts_with(s));
    let scheme = scheme.ok_or_else(|| Error::InvalidInput("not a web address".into()))?;
    let rest = &url[scheme.len()..];
    let (host, page) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let at = Address::new(url);
    let odd = odd(url, page);
    Ok(LinkCheck {
        url: url.to_string(),
        scheme: scheme.to_string(),
        host: host.to_string(),
        page: page.to_string(),
        site: at.site(),
        site_name: at.name(),
        ask: !odd.is_empty() || !trusted.contains(&known_as(&at)),
        risky: odd.iter().any(|odd| odd.risky),
        warnings: odd.into_iter().map(|odd| odd.what).collect(),
    })
}

/// Something about an address that people should know.
struct Odd {
    what: String,
    /// Reason enough to leave the link alone.
    risky: bool,
}

/// What's odd about an address, the worst first. `page` is what comes behind
/// the site.
fn odd(url: &str, page: &str) -> Vec<Odd> {
    let at = Address::new(url);
    let mut found = about_the_name(at.host);
    let mut add = |risky, what: String| found.push(Odd { what, risky });

    match passes_on_to(&at, page) {
        Some(To::Site(inner)) => {
            let to = Address::new(&inner);
            let risky = about_the_name(to.host).iter().any(|odd| odd.risky);
            add(risky, format!("There’s another address inside it, {}, and it may take you there.", to.host));
        }
        Some(To::Unclear) => add(true, "There’s another address hidden inside it, and it may take you there.".into()),
        None => {}
    }
    match file(&at) {
        Some(File::Program(name)) => add(
            true,
            format!("It looks like it downloads an app or a program{name}. One from a stranger can harm your device."),
        ),
        Some(File::Packed(name)) => add(false, format!("It looks like it downloads a file{name}.")),
        None => {}
    }
    let short = SHORT.contains(&at.host) || within(at.host, SHORT_UNDER);
    if short && !matches!(at.site(), Site::Maps | Site::Spotify) {
        add(false, "It’s a short link, which doesn’t show where it leads.".into());
    }
    if url.starts_with("http://") {
        add(false, "It isn’t encrypted: others on the same network could see or change what you do there.".into());
    }
    found
}

/// What's odd about a site's name.
fn about_the_name(host: &str) -> Vec<Odd> {
    let mut found = Vec::new();
    if let Some(known) = looks_like(host) {
        let what = format!("Its name looks like {}’s, but it isn’t {}.", known.called, known.real);
        found.push(Odd { what, risky: true });
    }
    if host.split('.').any(|label| label.starts_with("xn--")) {
        let what = "Its name has unusual letters in it, which can make one site look like another.".into();
        found.push(Odd { what, risky: true });
    }
    let number = host.parse::<Ipv4Addr>().ok();
    if host == "localhost" || number.is_some_and(|n| !is_public(n.into())) {
        let what = "It leads to this device or one near it, not to a site on the internet.".into();
        found.push(Odd { what, risky: false });
    } else if number.is_some() {
        found.push(Odd { what: "It has a number instead of a name, which real sites rarely do.".into(), risky: true });
    }
    found
}

/// Whether a host is one of these or under one.
fn within(host: &str, sites: &[&str]) -> bool {
    sites.iter().any(|site| host.strip_suffix(site).is_some_and(|rest| rest.is_empty() || rest.ends_with('.')))
}

// ---- another address inside ----

/// Where an address may take people on to.
enum To {
    Site(String),
    /// It can't be read, which no honest one needs.
    Unclear,
}

/// Sites pass people on to other ones: "google.com/url?q=https://…". Then
/// the name that's seen isn't where they end up.
fn passes_on_to(at: &Address<'_>, page: &str) -> Option<To> {
    // Written once more, "%" and all, in some.
    let page = unquoted(&unquoted(page));
    let start = ["https://", "http://"].iter().filter_map(|scheme| page.find(scheme)).min()?;
    // Pages to share or look something up only mention the address.
    let first = at.path.first().copied().unwrap_or_default();
    let mentions = ["share", "sharer", "sharer.php", "share.php", "sharing", "shareArticle", "intent", "submit"];
    let known = at.site() != Site::Web;
    if at.site() == Site::WhatsApp
        || (known && (mentions.contains(&first) || at.path.contains(&"create")))
        || (within(at.host, &["google.com", "google.co.in", "bing.com", "duckduckgo.com"]) && first == "search")
    {
        return None;
    }
    let link = links::find(&page[start..]).into_iter().next().filter(|link| link.start == 0);
    let Some(link) = link else { return Some(To::Unclear) };
    let to = Address::new(&link.address);
    let same = owner(at.host) == owner(to.host) || (known && at.site() == to.site());
    (!same).then_some(To::Site(link.address))
}

/// The part of a site's name that somebody registered: "example.co.in".
fn owner(host: &str) -> &str {
    let mut dots = host.rmatch_indices('.').map(|(at, _)| at);
    let (Some(last), second) = (dots.next(), dots.next()) else { return host };
    let ending_has_two =
        host.len() - last == 3 && second.is_some_and(|second| BEFORE_A_COUNTRY.contains(&&host[second + 1..last]));
    let start = if ending_has_two { dots.next() } else { second };
    start.map_or(host, |start| &host[start + 1..])
}

// ---- files ----

enum File {
    Program(String),
    Packed(String),
}

/// Endings of files that run, or change how a device works.
const PROGRAMS: &[&str] = &[
    "apk",
    "apks",
    "xapk",
    "apkm",
    "aab",
    "ipa",
    "mobileconfig",
    "exe",
    "msi",
    "msix",
    "appx",
    "bat",
    "cmd",
    "scr",
    "pif",
    "ps1",
    "vbs",
    "hta",
    "lnk",
    "jar",
    "dmg",
    "pkg",
    "deb",
    "rpm",
    "appimage",
];
/// Endings of files with any others in them.
const PACKED: &[&str] = &["zip", "rar", "7z", "tar", "gz", "tgz", "xz", "bz2", "iso", "img"];

/// The file an address leads to, if its name says so.
fn file(at: &Address<'_>) -> Option<File> {
    let values = at.query.split('&').filter_map(|pair| pair.split_once('=')).map(|(_, value)| value);
    let mut packed = None;
    for name in at.path.last().copied().into_iter().chain(values) {
        let name = unquoted(name);
        let name = name.rsplit('/').next().unwrap_or_default();
        let Some((_, ending)) = name.rsplit_once('.') else { continue };
        let ending = ending.to_ascii_lowercase();
        let plain = name.len() <= 60 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+() ".contains(&b));
        let shown = if plain { format!(", {name}") } else { String::new() };
        if PROGRAMS.contains(&&*ending) {
            return Some(File::Program(shown));
        }
        if PACKED.contains(&&*ending) {
            packed.get_or_insert(File::Packed(shown));
        }
    }
    packed
}

// ---- short links ----

/// Sites whose links lead anywhere. Not those that only lead to their own
/// pages, like "youtu.be" and "amzn.in".
const SHORT: &[&str] = &[
    "bit.ly",
    "bitly.ws",
    "tinyurl.com",
    "t.co",
    "goo.gl",
    "is.gd",
    "v.gd",
    "ow.ly",
    "buff.ly",
    "rb.gy",
    "cutt.ly",
    "shorturl.at",
    "tiny.cc",
    "t.ly",
    "lnkd.in",
    "rebrand.ly",
    "dub.sh",
    "short.gy",
    "s.id",
    "ift.tt",
    "dlvr.it",
    "trib.al",
    "tr.ee",
    "adf.ly",
    "gg.gg",
    "u.to",
    "clck.ru",
    "soo.gd",
    "b.link",
    "bl.ink",
    "x.gd",
    "da.gd",
    "kutt.it",
    "smarturl.it",
    "l.ead.me",
];
/// Here every app has a name of its own in front.
const SHORT_UNDER: &[&str] = &["app.link", "onelink.me", "page.link"];

// ---- names that look like others ----

/// A name people trust, and those who pretend to be it like to use.
struct Known {
    /// As it is in an address.
    name: &'static str,
    called: &'static str,
    /// The address to compare with.
    real: &'static str,
    /// Its other addresses with the name in them, or its owner's.
    own: &'static [&'static str],
    /// Short, or a word of its own: only counts between dots and dashes.
    /// "apple-id.com", but not "pineapple.com".
    word: bool,
}

const fn known(name: &'static str, called: &'static str, real: &'static str, own: &'static [&'static str]) -> Known {
    Known { name, called, real, own, word: false }
}

const fn word(name: &'static str, called: &'static str, real: &'static str, own: &'static [&'static str]) -> Known {
    Known { name, called, real, own, word: true }
}

const GOOGLE: &[&str] = &[
    "google",
    "youtube.com",
    "googleapis.com",
    "googleusercontent.com",
    "googlevideo.com",
    "googleblog.com",
    "googlesource.com",
    "withgoogle.com",
    "google.com",
];
const META: &[&str] = &[
    "facebook.com",
    "facebook.net",
    "fbcdn.net",
    "fbsbx.com",
    "instagram.com",
    "cdninstagram.com",
    "whatsapp.com",
    "whatsapp.net",
    "messenger.com",
    "meta.com",
];

/// Those people here know best, and those most often copied.
const KNOWN: &[Known] = &[
    known("google", "Google", "google.com", GOOGLE),
    known("gmail", "Gmail", "gmail.com", GOOGLE),
    known(
        "youtube",
        "YouTube",
        "youtube.com",
        &["youtube-nocookie.com", "youtubekids.com", "google.com", "googleapis.com"],
    ),
    known("whatsapp", "WhatsApp", "whatsapp.com", META),
    known("instagram", "Instagram", "instagram.com", META),
    known("facebook", "Facebook", "facebook.com", META),
    known("telegram", "Telegram", "telegram.org", &["telegram.me", "telegram.dog"]),
    known("twitter", "Twitter", "twitter.com", &["x.com"]),
    known(
        "discord",
        "Discord",
        "discord.com",
        &[
            "discord.gg",
            "discordapp.com",
            "discordapp.net",
            "discord.gift",
            "discord.gifts",
            "discord.media",
            "discord.new",
            "discord.dev",
            "discord.co",
            "discordstatus.com",
        ],
    ),
    known("snapchat", "Snapchat", "snapchat.com", &[]),
    known("linkedin", "LinkedIn", "linkedin.com", &[]),
    known(
        "reddit",
        "Reddit",
        "reddit.com",
        &["redditmedia.com", "redditstatic.com", "redditinc.com", "redditstatus.com"],
    ),
    known("pinterest", "Pinterest", "pinterest.com", &[]),
    known(
        "spotify",
        "Spotify",
        "spotify.com",
        &["spotify.link", "spotify.app.link", "spotifycdn.com", "byspotify.com"],
    ),
    known("netflix", "Netflix", "netflix.com", &["netflix.net", "netflix.shop", "netflixtechblog.com"]),
    known(
        "amazon",
        "Amazon",
        "amazon.in or amazon.com",
        &[
            "amazon.com",
            "amazon",
            "amazonaws.com",
            "amazonpay.in",
            "amazon.jobs",
            "amazon.science",
            "amazon.dev",
            "aboutamazon.com",
            "aboutamazon.in",
            "media-amazon.com",
            "ssl-images-amazon.com",
        ],
    ),
    known("flipkart", "Flipkart", "flipkart.com", &[]),
    known("myntra", "Myntra", "myntra.com", &[]),
    known("meesho", "Meesho", "meesho.com", &[]),
    known("swiggy", "Swiggy", "swiggy.com", &["swiggy.in"]),
    known("zomato", "Zomato", "zomato.com", &[]),
    known(
        "paytm",
        "Paytm",
        "paytm.com",
        &["paytm.in", "paytm.me", "paytmbank.com", "paytmmoney.com", "paytmmall.com", "paytminsider.com"],
    ),
    known("phonepe", "PhonePe", "phonepe.com", &[]),
    known("paypal", "PayPal", "paypal.com", &["paypal.me", "paypalobjects.com", "paypal-community.com"]),
    known("microsoft", "Microsoft", "microsoft.com", &["microsoft", "microsoftonline.com", "microsoft365.com"]),
    word("apple", "Apple", "apple.com", &["apple", "apple.co", "apple.news"]),
    word("icloud", "iCloud", "icloud.com", &["apple.com"]),
    known("chatgpt", "ChatGPT", "chatgpt.com", &["openai.com"]),
    known("hdfcbank", "HDFC Bank", "hdfcbank.com", &["hdfcbank.net", "bank.in"]),
    word("hdfc", "HDFC Bank", "hdfcbank.com", &["hdfc.com", "bank.in"]),
    known("icicibank", "ICICI Bank", "icicibank.com", &["bank.in"]),
    word("icici", "ICICI Bank", "icicibank.com", &["icici.com", "bank.in"]),
    known("axisbank", "Axis Bank", "axisbank.com", &["axisbank.co.in", "bank.in"]),
    known("onlinesbi", "SBI", "onlinesbi.sbi", &["onlinesbi.com", "sbi"]),
    word("sbi", "SBI", "sbi.co.in", &["sbi", "bank.in"]),
    word("yono", "SBI", "sbi.co.in", &["sbi", "bank.in"]),
    word("kotak", "Kotak", "kotak.com", &["bank.in"]),
    known("irctc", "IRCTC", "irctc.co.in", &["irctc.com", "irctctourism.com", "gov.in"]),
    known("aadhaar", "Aadhaar", "uidai.gov.in", &["gov.in"]),
    known("aadhar", "Aadhaar", "uidai.gov.in", &["gov.in"]),
    known("uidai", "Aadhaar", "uidai.gov.in", &["gov.in"]),
    known("parivahan", "Parivahan", "parivahan.gov.in", &["gov.in"]),
    known("incometax", "the Income Tax Department", "incometax.gov.in", &["gov.in"]),
    known("indiapost", "India Post", "indiapost.gov.in", &["gov.in"]),
    known(
        "github",
        "GitHub",
        "github.com",
        &["github.io", "github.dev", "github.blog", "githubusercontent.com", "githubassets.com", "githubstatus.com"],
    ),
    known("wikipedia", "Wikipedia", "wikipedia.org", &[]),
    known("steamcommunity", "Steam", "steamcommunity.com", &[]),
    known("steampowered", "Steam", "steampowered.com", &[]),
    known("roblox", "Roblox", "roblox.com", &[]),
    known("binance", "Binance", "binance.com", &["binance.us"]),
    known("coinbase", "Coinbase", "coinbase.com", &[]),
    known("metamask", "MetaMask", "metamask.io", &[]),
];

/// The known name in a host that isn't its owner's: "whatsapp-web.in",
/// "paypa1.com", "youtube.com.example.org".
fn looks_like(host: &str) -> Option<&'static Known> {
    // They have pages about everything, each under its name.
    if within(host, &["stackexchange.com", "fandom.com"]) {
        return None;
    }
    KNOWN.iter().find(|known| !known.owns(host) && host.split('.').any(|label| known.is_in(label)))
}

impl Known {
    fn owns(&self, host: &str) -> bool {
        // Some have an address in every country.
        let everywhere = matches!(self.name, "google" | "amazon" | "pinterest") && {
            let ending = owner(host).strip_prefix(self.name).and_then(|rest| rest.strip_prefix('.'));
            ending.is_some_and(|ending| ending.len() == 2 || ending.contains('.'))
        };
        everywhere || within(host, &[self.real]) || within(host, self.own)
    }

    /// Whether this is in one part of a host, between two dots.
    fn is_in(&self, label: &str) -> bool {
        if self.word {
            return label
                .split('-')
                .any(|word| word == self.name || (word.len() > 4 && alike(word) == alike(self.name)));
        }
        let (label, name) = (alike(&label.replace('-', "")), alike(self.name));
        // Shorter ones are one letter away from other words.
        label.contains(&name) || (name.len() >= 8 && one_letter_apart(&label, &name))
    }
}

/// With letters that pass for one another made the same.
fn alike(text: &str) -> String {
    let text = text.replace("rn", "m").replace("vv", "w").replace("cl", "d");
    text.chars()
        .map(|c| match c {
            '0' => 'o',
            '1' | 'i' => 'l',
            '3' => 'e',
            '4' => 'a',
            '5' => 's',
            '7' => 't',
            '8' => 'b',
            c => c,
        })
        .collect()
}

/// Whether one letter more, less, changed or swapped with the next makes one
/// into the other.
fn one_letter_apart(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let same = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[same..], &b[same..]);
    match (a, b) {
        ([_, a_rest @ ..], [_, b_rest @ ..]) if a_rest == b_rest => true,
        ([a1, a2, a_rest @ ..], [b1, b2, b_rest @ ..]) if (a1, a2) == (b2, b1) => a_rest == b_rest,
        ([_, a_rest @ ..], b) if a_rest == b => true,
        (a, [_, b_rest @ ..]) => a == b_rest,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warnings(url: &str) -> (Vec<String>, bool) {
        let check = check(url, &[]).unwrap();
        (check.warnings, check.risky)
    }

    /// The list that matters most: a warning on what people send every day
    /// would teach them to skip it.
    #[test]
    fn everyday_links_have_nothing_odd() {
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            "https://studio.youtube.com/",
            "https://www.youtube-nocookie.com/embed/abc",
            "https://x.com/jack/status/20",
            "https://twitter.com/jack",
            "https://wa.me/919876543210?text=See%20https%3A%2F%2Fexample.com",
            "https://chat.whatsapp.com/AbCdEf123",
            "https://web.whatsapp.com/",
            "https://www.instagram.com/reel/Cx/?igsh=abc==",
            "https://m.facebook.com/story.php?id=1",
            "https://www.facebook.com/sharer/sharer.php?u=https%3A%2F%2Fexample.com",
            "https://x.com/intent/post?url=https%3A%2F%2Fexample.com",
            "https://t.me/share/url?url=https%3A%2F%2Fexample.com",
            "https://discord.gg/abc",
            "https://cdn.discordapp.com/attachments/1/2/cat.png",
            "https://open.spotify.com/track/4u?si=1",
            "https://spotify.link/abc",
            "https://spotify.app.link/abc",
            "https://github.com/rust-lang/rust",
            "https://someone.github.io/page",
            "https://raw.githubusercontent.com/a/b/main/README.md",
            "https://old.reddit.com/r/rust/",
            "https://in.linkedin.com/in/someone",
            "https://telegram.org/apps",
            "https://maps.app.goo.gl/abc",
            "https://photos.app.goo.gl/abc",
            "https://goo.gl/maps/abc",
            "https://maps.google.co.in/?q=1,2",
            "https://www.google.co.in/search?q=https%3A%2F%2Fexample.com",
            "https://docs.google.com/document/d/abc/edit",
            "https://accounts.google.com/signin?continue=https%3A%2F%2Fmail.google.com%2F",
            "https://about.google/products/",
            "https://meet.google.com/abc-defg-hij",
            "https://us05web.zoom.us/j/123?pwd=abc",
            "https://www.amazon.in/dp/B0ABC?ref=x",
            "https://www.amazon.co.uk/dp/B0ABC",
            "https://amzn.in/d/abc",
            "https://amzn.to/abc",
            "https://s3.ap-south-1.amazonaws.com/a/b.jpg",
            "https://www.flipkart.com/a/p/itm1",
            "https://in.pinterest.com/pin/1/",
            "https://www.pinterest.co.uk/pin/1/",
            "https://pin.it/abc",
            "https://www.netflix.com/title/1",
            "https://en.wikipedia.org/wiki/Rust_(programming_language)",
            "https://wikipediaindia.fandom.com/wiki/A",
            "https://apple.stackexchange.com/q/1",
            "https://apps.apple.com/in/app/a/id1",
            "https://apple.co/abc",
            "https://www.pineapple.com/",
            "https://www.applebees.com/",
            "https://www.onlinesbi.sbi/",
            "https://hdfc.bank.in/",
            "https://netbanking.hdfcbank.com/",
            "https://www.irctc.co.in/nchild/",
            "https://myaadhaar.uidai.gov.in/",
            "https://parivahan.gov.in/",
            "https://www.thehindu.com/news/a.ece",
            "https://example.com/paper.pdf",
            "https://example.com/a.b/c",
            "https://www.twister.com/",
            "https://example.co.in/?next=https%3A%2F%2Fwww.example.co.in%2Fa",
        ] {
            assert_eq!(warnings(url), (vec![], false), "{url}");
        }
    }

    #[test]
    fn names_that_look_like_others_are_told_apart() {
        for (host, called) in [
            ("youtube.com.evil.com", "YouTube"),
            ("whatsapp-web.in", "WhatsApp"),
            ("web-whats-app.com", "WhatsApp"),
            ("whatsap.com", "WhatsApp"),
            ("faceb00k.com", "Facebook"),
            ("facebook-login.github.io", "Facebook"),
            ("paypa1.com", "PayPal"),
            ("secure.paypal.com-verify.net", "PayPal"),
            ("arnazon.in", "Amazon"),
            ("amazon.deals-today.xyz", "Amazon"),
            ("amazon.xyz", "Amazon"),
            ("google.com.evil.co", "Google"),
            ("discord-nitro.gift", "Discord"),
            ("dlscord.com", "Discord"),
            ("steamcomrnunity.com", "Steam"),
            ("lnstagram.com", "Instagram"),
            ("instagarm.com", "Instagram"),
            ("flipkrat.com", "Flipkart"),
            ("apple-id.support", "Apple"),
            ("app1e.com", "Apple"),
            ("sbi-kyc.in", "SBI"),
            ("yono-sbi.com", "SBI"),
            ("hdfcbank-kyc.com", "HDFC Bank"),
            ("parivahan-challan.in", "Parivahan"),
            ("irctc-refund.com", "IRCTC"),
            ("netfl1x.com", "Netflix"),
            ("rnicrosoft.com", "Microsoft"),
        ] {
            let (said, risky) = warnings(&format!("https://{host}/a"));
            let name = format!("Its name looks like {called}’s, but it isn’t ");
            assert!(said.first().is_some_and(|said| said.starts_with(&name)) && risky, "{host}: {said:?}");
        }
    }

    #[test]
    fn whats_odd_is_said() {
        for (url, parts, is_risky) in [
            ("http://example.com/", &["isn’t encrypted"][..], false),
            ("https://bit.ly/abc", &["short link"], false),
            ("https://lnkd.in/abc", &["short link"], false),
            ("https://goo.gl/abc", &["short link"], false),
            ("https://xyz.app.link/abc", &["short link"], false),
            ("https://xn--pple-43d.com/", &["unusual letters"], true),
            ("http://8.8.8.8/a", &["a number", "isn’t encrypted"], true),
            ("http://192.168.1.1/", &["near it", "isn’t encrypted"], false),
            ("http://localhost:3000/", &["near it", "isn’t encrypted"], false),
            ("https://example.com/files/app-release.apk", &["an app or a program, app-release.apk."], true),
            ("https://example.com/Setup.EXE?x=1", &["an app or a program, Setup.EXE."], true),
            ("https://example.com/get?file=%2Fa%2Fchallan.apk", &["an app or a program, challan.apk."], true),
            ("https://example.com/%F0%9F%98%80.apk", &["an app or a program."], true),
            ("https://example.com/photos.zip", &["downloads a file, photos.zip."], false),
            ("https://www.youtube.com/redirect?q=https%3A%2F%2Fevil.com%2Fa", &["inside it, evil.com,"], false),
            ("https://www.google.com/url?q=https://evil.com/&sa=D", &["inside it, evil.com,"], false),
            ("https://l.facebook.com/l.php?u=https%253A%252F%252Fevil.com", &["inside it, evil.com,"], false),
            ("https://www.google.com/url?q=https://paypa1.com/", &["inside it, paypa1.com,"], true),
            ("https://www.google.com/url?q=https://bank.com@evil.com/", &["hidden inside it"], true),
            ("https://web.archive.org/web/2020/http://example.com/", &["inside it, example.com,"], false),
        ] {
            let (said, risky) = warnings(url);
            let all = said.len() == parts.len() && said.iter().zip(parts).all(|(said, part)| said.contains(part));
            assert!(all && risky == is_risky, "{url}: {said:?}, risky {risky}");
        }
    }

    #[test]
    fn the_site_stands_out_in_the_address() {
        let check = check("https://www.youtube.com:443/watch?v=1#t", &[]).unwrap();
        assert_eq!((&*check.scheme, &*check.host, &*check.page), ("https://", "www.youtube.com:443", "/watch?v=1#t"));
        assert_eq!((check.site, &*check.site_name), (Site::YouTube, "YouTube"));
        for not_one in ["tel:123", "javascript:alert(1)", "intent://a#Intent;end", "file:///etc/passwd", ""] {
            assert!(super::check(not_one, &[]).is_err(), "{not_one}");
        }
    }

    #[test]
    fn a_trusted_site_isnt_asked_about_unless_theres_something_odd() {
        let trusted = ["YouTube".to_string(), "docs.example.com".to_string(), "LinkedIn".to_string()];
        for (url, ask) in [
            ("https://youtu.be/abc", false),
            ("https://music.youtube.com/watch?v=1", false),
            ("https://docs.example.com/a", false),
            ("https://www.linkedin.com/in/a", false),
            // Not the same site.
            ("https://example.com/a", true),
            ("https://evil.docs.example.com/a", true),
            ("https://x.com/jack", true),
            // The same site, but odd.
            ("https://www.youtube.com/redirect?q=https%3A%2F%2Fevil.com", true),
            ("http://docs.example.com/a", true),
            ("https://docs.example.com/a.apk", true),
            ("https://lnkd.in/abc", true),
        ] {
            assert_eq!(check(url, &trusted).unwrap().ask, ask, "{url}");
        }
    }

    #[test]
    fn owners_of_sites() {
        for (host, name) in [
            ("a.b.example.com", "example.com"),
            ("www.example.co.in", "example.co.in"),
            ("example.co.in", "example.co.in"),
            ("co.in", "co.in"),
            ("a.example.in", "example.in"),
            ("localhost", "localhost"),
        ] {
            assert_eq!(owner(host), name, "{host}");
        }
    }

    #[test]
    fn one_letter() {
        for (a, b) in [("abcd", "abce"), ("abcd", "abc"), ("abc", "xabc"), ("abcd", "abdc"), ("abc", "abbc")] {
            assert!(one_letter_apart(a, b) && one_letter_apart(b, a), "{a} {b}");
        }
        for (a, b) in [("abcd", "badc"), ("abcd", "ab"), ("abcd", "axyd"), ("", "ab")] {
            assert!(!one_letter_apart(a, b) && !one_letter_apart(b, a), "{a} {b}");
        }
    }
}
