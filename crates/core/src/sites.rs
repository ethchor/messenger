//! What a web address tells by itself: which site it's on, and what's there.
//!
//! "wa.me/919876543210" is a chat with +91 9876543210, and "x.com/jack/…" a
//! post by @jack. The apps draw the sites people share most in their own
//! colours. Nothing is fetched to know any of this.

/// A site the apps know how to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Site {
    /// Any other site: a globe and its address.
    Web,
    YouTube,
    X,
    WhatsApp,
    Instagram,
    Facebook,
    TikTok,
    Spotify,
    GitHub,
    Reddit,
    LinkedIn,
    Telegram,
    Maps,
    Discord,
    Threads,
    Snapchat,
    Pinterest,
    Twitch,
    Netflix,
    PrimeVideo,
    Hotstar,
    Imdb,
    Amazon,
    Flipkart,
    Zomato,
    Swiggy,
    Wikipedia,
    /// Docs, Sheets, Slides and Forms too.
    GoogleDrive,
    GoogleMeet,
    Zoom,
    Teams,
    GooglePlay,
    AppStore,
    AppleMusic,
    SoundCloud,
    Medium,
    Quora,
    StackOverflow,
}

impl Site {
    /// Nothing for any other site: it goes by its address.
    pub(crate) fn called(self) -> &'static str {
        match self {
            Site::Web => "",
            Site::YouTube => "YouTube",
            Site::X => "X",
            Site::WhatsApp => "WhatsApp",
            Site::Instagram => "Instagram",
            Site::Facebook => "Facebook",
            Site::TikTok => "TikTok",
            Site::Spotify => "Spotify",
            Site::GitHub => "GitHub",
            Site::Reddit => "Reddit",
            Site::LinkedIn => "LinkedIn",
            Site::Telegram => "Telegram",
            Site::Maps => "Google Maps",
            Site::Discord => "Discord",
            Site::Threads => "Threads",
            Site::Snapchat => "Snapchat",
            Site::Pinterest => "Pinterest",
            Site::Twitch => "Twitch",
            Site::Netflix => "Netflix",
            Site::PrimeVideo => "Prime Video",
            Site::Hotstar => "JioHotstar",
            Site::Imdb => "IMDb",
            Site::Amazon => "Amazon",
            Site::Flipkart => "Flipkart",
            Site::Zomato => "Zomato",
            Site::Swiggy => "Swiggy",
            Site::Wikipedia => "Wikipedia",
            Site::GoogleDrive => "Google Drive",
            Site::GoogleMeet => "Google Meet",
            Site::Zoom => "Zoom",
            Site::Teams => "Microsoft Teams",
            Site::GooglePlay => "Google Play",
            Site::AppStore => "App Store",
            Site::AppleMusic => "Apple Music",
            Site::SoundCloud => "SoundCloud",
            Site::Medium => "Medium",
            Site::Quora => "Quora",
            Site::StackOverflow => "Stack Overflow",
        }
    }
}

/// Where Amazon has a shop.
const AMAZON: &[&str] = &[
    "com", "in", "co.uk", "de", "fr", "it", "es", "nl", "se", "pl", "ie", "com.be", "ca", "com.mx", "com.br", "co.jp",
    "ae", "sa", "eg", "sg", "com.au", "com.tr", "co.za",
];

/// An address, taken apart. They come from `links::find`, so they're whole
/// and in plain ASCII.
pub(crate) struct Address<'a> {
    /// In lower case, without "www.".
    pub host: &'a str,
    /// The parts of the path, still percent-encoded.
    pub path: Vec<&'a str>,
    pub query: &'a str,
}

impl<'a> Address<'a> {
    pub fn new(address: &'a str) -> Self {
        let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (host, page) = rest.split_at(end);
        let host = host.split_once(':').map_or(host, |(name, _)| name);
        let page = page.split_once('#').map_or(page, |(page, _)| page);
        let (path, query) = page.split_once('?').unwrap_or((page, ""));
        Self {
            host: host.strip_prefix("www.").filter(|h| h.contains('.')).unwrap_or(host),
            path: path.split('/').filter(|p| !p.is_empty()).collect(),
            query,
        }
    }

    /// One value from the query, still percent-encoded.
    pub fn value(&self, name: &str) -> Option<&'a str> {
        self.query.split('&').filter_map(|pair| pair.split_once('=')).find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    pub fn site(&self) -> Site {
        let first = self.path.first().copied().unwrap_or_default();
        match self.host {
            "youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtu.be" | "youtube-nocookie.com" => {
                Site::YouTube
            }
            "x.com" | "mobile.x.com" | "twitter.com" | "mobile.twitter.com" => Site::X,
            "wa.me" | "whatsapp.com" | "chat.whatsapp.com" | "api.whatsapp.com" | "web.whatsapp.com" => Site::WhatsApp,
            "instagram.com" | "m.instagram.com" | "instagr.am" | "ig.me" => Site::Instagram,
            "facebook.com" | "m.facebook.com" | "web.facebook.com" | "fb.com" | "fb.watch" | "fb.me" => Site::Facebook,
            "tiktok.com" | "m.tiktok.com" | "vm.tiktok.com" | "vt.tiktok.com" => Site::TikTok,
            "spotify.com" | "open.spotify.com" | "spotify.link" | "spotify.app.link" => Site::Spotify,
            "github.com" | "gist.github.com" => Site::GitHub,
            "reddit.com" | "old.reddit.com" | "new.reddit.com" | "m.reddit.com" | "redd.it" => Site::Reddit,
            "linkedin.com" | "in.linkedin.com" | "lnkd.in" => Site::LinkedIn,
            "t.me" | "telegram.me" => Site::Telegram,
            "maps.apple.com" | "maps.google.com" | "maps.google.co.in" | "maps.app.goo.gl" => Site::Maps,
            "google.com" | "google.co.in" | "goo.gl" if first == "maps" => Site::Maps,
            // What people upload is under others of its names, and is anyone's.
            "discord.com" | "discord.gg" | "discord.gift" | "discordapp.com" | "ptb.discord.com"
            | "canary.discord.com" => Site::Discord,
            "threads.com" | "threads.net" => Site::Threads,
            "snapchat.com" | "t.snapchat.com" | "story.snapchat.com" | "web.snapchat.com" => Site::Snapchat,
            "pin.it" | "pinterest.com" | "pinterest.co.uk" | "pinterest.de" | "pinterest.fr" | "pinterest.ca" => {
                Site::Pinterest
            }
            "twitch.tv" | "m.twitch.tv" | "clips.twitch.tv" => Site::Twitch,
            "netflix.com" => Site::Netflix,
            "primevideo.com" | "app.primevideo.com" => Site::PrimeVideo,
            "hotstar.com" | "jiohotstar.com" => Site::Hotstar,
            "imdb.com" | "m.imdb.com" => Site::Imdb,
            "amzn.in" | "amzn.to" | "amzn.eu" | "a.co" => Site::Amazon,
            "flipkart.com" | "dl.flipkart.com" => Site::Flipkart,
            "zomato.com" | "link.zomato.com" | "zoma.to" => Site::Zomato,
            "swiggy.com" => Site::Swiggy,
            "wikipedia.org" => Site::Wikipedia,
            "drive.google.com" | "docs.google.com" | "forms.gle" => Site::GoogleDrive,
            "meet.google.com" => Site::GoogleMeet,
            "zoom.us" | "zoom.com" => Site::Zoom,
            "teams.microsoft.com" | "teams.live.com" => Site::Teams,
            "play.google.com" => Site::GooglePlay,
            "apps.apple.com" => Site::AppStore,
            "music.apple.com" => Site::AppleMusic,
            "soundcloud.com" | "m.soundcloud.com" | "on.soundcloud.com" => Site::SoundCloud,
            "medium.com" => Site::Medium,
            "quora.com" => Site::Quora,
            "stackoverflow.com" => Site::StackOverflow,
            host => match host.split_once('.') {
                // A country or a language in front, or a meeting's own.
                Some((_, "pinterest.com")) => Site::Pinterest,
                Some((_, "wikipedia.org" | "m.wikipedia.org")) => Site::Wikipedia,
                Some((_, "zoom.us")) => Site::Zoom,
                Some((_, "quora.com")) => Site::Quora,
                Some(("amazon", ending)) if AMAZON.contains(&ending) => {
                    if self.path.starts_with(&["gp", "video"]) {
                        Site::PrimeVideo
                    } else {
                        Site::Amazon
                    }
                }
                _ => Site::Web,
            },
        }
    }

    /// What it's called: "YouTube", or for any other site its address.
    pub fn name(&self) -> String {
        let first = self.path.first().copied().unwrap_or_default();
        let name = match self.site() {
            Site::Web => self.host,
            Site::YouTube if self.host == "music.youtube.com" => "YouTube Music",
            Site::Maps if self.host.ends_with("apple.com") => "Apple Maps",
            Site::GoogleDrive => match first {
                "document" => "Google Docs",
                "spreadsheets" => "Google Sheets",
                "presentation" => "Google Slides",
                "forms" => "Google Forms",
                _ if self.host == "forms.gle" => "Google Forms",
                _ => Site::GoogleDrive.called(),
            },
            site => site.called(),
        };
        name.to_string()
    }

    /// What's there, as far as the address tells: "Video", "Post by @jack".
    /// Empty when it doesn't.
    pub fn what(&self) -> String {
        let path = &self.path[..];
        let first = path.first().copied().unwrap_or_default();
        match self.site() {
            Site::Web => String::new(),
            Site::YouTube => match path {
                [_] if self.host == "youtu.be" => "Video".into(),
                ["watch"] if self.value("v").is_some() => "Video".into(),
                ["live", _] => "Live".into(),
                ["shorts", _] => "Short".into(),
                ["playlist"] => "Playlist".into(),
                ["channel" | "c" | "user", ..] => "Channel".into(),
                [name, ..] if name.starts_with('@') => handle(&name[1..]).unwrap_or_default(),
                _ => String::new(),
            },
            Site::X => match path {
                ["i", "web", "status", _] | ["i", "status", _] => "Post".into(),
                [name, "status", ..] => handle(name).map_or("Post".into(), |name| format!("Post by {name}")),
                ["hashtag", tag] => plain(tag).map(|tag| format!("#{tag}")).unwrap_or_default(),
                ["home" | "explore" | "search" | "i" | "intent" | "share" | "settings" | "messages", ..] => {
                    String::new()
                }
                [name] => handle(name).unwrap_or_default(),
                _ => String::new(),
            },
            Site::WhatsApp => match path {
                [_] if self.host == "chat.whatsapp.com" => "Group invite".into(),
                ["invite", _] if self.host == "chat.whatsapp.com" => "Group invite".into(),
                ["channel", ..] => "Channel".into(),
                ["c", _] | ["catalog", _] => "Catalogue".into(),
                ["p", ..] | ["product", ..] => "Product".into(),
                ["message", _] | ["qr", _] => "Chat".into(),
                [number] if self.host == "wa.me" => chat_with(number),
                ["send"] => self.value("phone").map(chat_with).unwrap_or_default(),
                _ => String::new(),
            },
            Site::Instagram => match path {
                ["p", _] | [_, "p", _] => "Post".into(),
                ["reel" | "reels", _] | [_, "reel", _] => "Reel".into(),
                ["stories", name, ..] => {
                    handle(name).map(|name| format!("Story by {name}")).unwrap_or_else(|| "Story".into())
                }
                ["explore" | "accounts" | "direct" | "share", ..] => String::new(),
                [name] => handle(name).unwrap_or_default(),
                _ => String::new(),
            },
            Site::Facebook => match path {
                _ if self.host == "fb.watch" => "Video".into(),
                ["watch", ..] | [_, "videos", ..] | ["share", "v", ..] => "Video".into(),
                ["reel", ..] | ["share", "r", ..] => "Reel".into(),
                ["groups", ..] => "Group".into(),
                ["events", ..] => "Event".into(),
                ["marketplace", ..] => "Marketplace".into(),
                [_, "posts", ..] | ["share", "p", ..] => "Post".into(),
                _ => String::new(),
            },
            Site::TikTok => match path {
                [name, "video" | "photo", _] => {
                    handle(name.trim_start_matches('@')).map_or("Video".into(), |name| format!("Video by {name}"))
                }
                [name] if name.starts_with('@') => handle(&name[1..]).unwrap_or_default(),
                [_] if self.host != "tiktok.com" => "Video".into(),
                ["t", _] => "Video".into(),
                _ => String::new(),
            },
            Site::Spotify => {
                // Some have a language in front: "/intl-de/track/…".
                let path = if first.starts_with("intl-") { &path[1..] } else { path };
                match path {
                    ["track", _] => "Song".into(),
                    ["album", _] => "Album".into(),
                    ["playlist", _] => "Playlist".into(),
                    ["artist", _] => "Artist".into(),
                    ["show", _] => "Podcast".into(),
                    ["episode", _] => "Episode".into(),
                    _ => String::new(),
                }
            }
            Site::GitHub if self.host == "gist.github.com" => "Gist".into(),
            Site::GitHub => match path {
                ["features" | "topics" | "orgs" | "search" | "settings" | "marketplace" | "sponsors", ..] => {
                    String::new()
                }
                [owner] => handle(owner).unwrap_or_default(),
                [owner, repository, rest @ ..] => {
                    let (Some(owner), Some(repository)) = (plain(owner), plain(repository)) else {
                        return String::new();
                    };
                    let number = |n: &str| n.bytes().all(|b| b.is_ascii_digit());
                    match rest {
                        ["pull", n, ..] if number(n) => format!("{owner}/{repository}: pull request {n}"),
                        ["issues", n, ..] if number(n) => format!("{owner}/{repository}: issue {n}"),
                        _ => format!("{owner}/{repository}"),
                    }
                }
                _ => String::new(),
            },
            Site::Reddit => match path {
                ["r", name, ..] => plain(name).map(|name| format!("r/{name}")).unwrap_or_default(),
                ["user" | "u", name, ..] => plain(name).map(|name| format!("u/{name}")).unwrap_or_default(),
                [_] if self.host == "redd.it" => "Post".into(),
                _ => String::new(),
            },
            Site::LinkedIn => match path {
                ["in", ..] => "Profile".into(),
                ["company", ..] => "Company".into(),
                ["jobs", ..] => "Job".into(),
                ["posts", ..] | ["feed", "update", ..] => "Post".into(),
                ["pulse", ..] => "Article".into(),
                _ => String::new(),
            },
            Site::Telegram => match path {
                ["joinchat" | "addlist", _] => "Group invite".into(),
                [code] if code.starts_with('+') => "Group invite".into(),
                ["s", name, ..] | [name] => handle(name).unwrap_or_default(),
                [name, post] if post.bytes().all(|b| b.is_ascii_digit()) => {
                    handle(name).map_or("Post".into(), |name| format!("Post in {name}"))
                }
                _ => String::new(),
            },
            Site::Maps => {
                let path = if first == "maps" { &path[1..] } else { path };
                match path {
                    ["dir", ..] => "Directions".into(),
                    ["place", ..] => "Place".into(),
                    _ if self.value("daddr").is_some() => "Directions".into(),
                    _ => "Map".into(),
                }
            }
            Site::Discord => match path {
                [_] if self.host == "discord.gg" => "Server invite".into(),
                ["invite", _] => "Server invite".into(),
                [_] if self.host == "discord.gift" => "Gift".into(),
                ["gifts", _] => "Gift".into(),
                ["events", ..] => "Event".into(),
                ["channels", _, _, _] => "Message".into(),
                ["users", _] => "Profile".into(),
                _ => String::new(),
            },
            Site::Threads => match path {
                [name, "post", _] => {
                    handle(name.trim_start_matches('@')).map_or("Post".into(), |name| format!("Post by {name}"))
                }
                ["t", _] => "Post".into(),
                [name] if name.starts_with('@') => handle(&name[1..]).unwrap_or_default(),
                _ => String::new(),
            },
            Site::Snapchat => match path {
                ["add", name, ..] => handle(name).unwrap_or_default(),
                [_, "spotlight", ..] | ["spotlight", ..] => "Spotlight".into(),
                ["lens", ..] | ["unlock", ..] => "Lens".into(),
                [name, ..] if name.starts_with('@') => handle(&name[1..]).unwrap_or_default(),
                _ => String::new(),
            },
            Site::Pinterest => match path {
                [_] if self.host == "pin.it" => "Pin".into(),
                ["pin", _, ..] => "Pin".into(),
                ["ideas" | "search" | "today" | "business", ..] => String::new(),
                [name] => handle(name).unwrap_or_default(),
                [_, _] => "Board".into(),
                _ => String::new(),
            },
            Site::Twitch => match path {
                [_] if self.host == "clips.twitch.tv" => "Clip".into(),
                [_, "clip", _] => "Clip".into(),
                ["videos", _] => "Video".into(),
                ["directory" | "downloads" | "search" | "settings" | "p", ..] => String::new(),
                [name] => handle(name).unwrap_or_default(),
                _ => String::new(),
            },
            // Some have a country in front: "/in/title/…".
            Site::Netflix if path.contains(&"title") || first == "watch" => "Film or series".into(),
            Site::PrimeVideo if path.contains(&"detail") => "Film or series".into(),
            Site::Hotstar if path.contains(&"movies") => "Film".into(),
            Site::Hotstar if path.contains(&"shows") || path.contains(&"tv") => "Series".into(),
            Site::Hotstar if path.contains(&"sports") => "Sport".into(),
            Site::Imdb if path.contains(&"title") => "Film or series".into(),
            Site::Imdb if path.contains(&"name") => "Person".into(),
            Site::Amazon if path.contains(&"dp") || path.contains(&"product") || first == "d" => "Product".into(),
            Site::Amazon if path.contains(&"wishlist") => "Wish list".into(),
            Site::Flipkart if path.contains(&"p") || (first == "s" && self.host == "dl.flipkart.com") => {
                "Product".into()
            }
            Site::Zomato => match path {
                ["r", _] if self.host == "zoma.to" => "Restaurant".into(),
                [_, _, "info" | "order" | "menu" | "reviews" | "photos" | "book", ..] => "Restaurant".into(),
                _ => String::new(),
            },
            Site::Swiggy => match path {
                ["restaurants", _, ..] | ["city", _, _, ..] => "Restaurant".into(),
                ["instamart", ..] => "Instamart".into(),
                _ => String::new(),
            },
            Site::Wikipedia if first == "wiki" => "Article".into(),
            Site::GoogleDrive => match self.name().as_str() {
                "Google Docs" => "Document".into(),
                "Google Sheets" => "Spreadsheet".into(),
                "Google Slides" => "Presentation".into(),
                "Google Forms" => "Form".into(),
                _ if path.contains(&"folders") => "Folder".into(),
                _ if matches!(first, "file" | "open") => "File".into(),
                _ => String::new(),
            },
            Site::GoogleMeet => match path {
                [code] if code.len() == 12 && code.matches('-').count() == 2 => "Meeting".into(),
                ["lookup", _] => "Meeting".into(),
                _ => String::new(),
            },
            Site::Zoom => match path {
                ["j" | "my" | "wc" | "s", _, ..] => "Meeting".into(),
                ["w" | "webinar", _, ..] => "Webinar".into(),
                ["rec", ..] => "Recording".into(),
                _ => String::new(),
            },
            Site::Teams => match path {
                ["meet", _, ..] | ["l", "meetup-join" | "meeting", ..] => "Meeting".into(),
                ["l", "channel", ..] => "Channel".into(),
                ["l", "chat" | "message", ..] => "Chat".into(),
                ["l", "team", ..] => "Team".into(),
                _ => String::new(),
            },
            Site::GooglePlay => match path {
                ["store", "apps", "details"] | ["apps", _, _] => "App".into(),
                ["store", "books", ..] => "Book".into(),
                _ => String::new(),
            },
            Site::AppStore if path.contains(&"app") => "App".into(),
            Site::AppleMusic => {
                // The country is in front.
                let kind = if first.len() == 2 { path.get(1).copied().unwrap_or_default() } else { first };
                match kind {
                    "album" if self.value("i").is_some() => "Song".into(),
                    "album" => "Album".into(),
                    "song" => "Song".into(),
                    "playlist" => "Playlist".into(),
                    "artist" => "Artist".into(),
                    "music-video" => "Music video".into(),
                    "station" => "Station".into(),
                    _ => String::new(),
                }
            }
            Site::SoundCloud => match path {
                [_, "sets", _] => "Playlist".into(),
                ["discover" | "charts" | "search" | "stream" | "you", ..] => String::new(),
                [_] if self.host == "on.soundcloud.com" => String::new(),
                [name] => handle(name).unwrap_or_default(),
                [_, "tracks" | "albums" | "sets" | "reposts" | "likes" | "followers" | "following"] => String::new(),
                [_, _] => "Track".into(),
                _ => String::new(),
            },
            Site::Medium => match path {
                [name, _] if name.starts_with('@') => {
                    handle(&name[1..]).map_or("Article".into(), |name| format!("Article by {name}"))
                }
                [name] if name.starts_with('@') => handle(&name[1..]).unwrap_or_default(),
                ["tag" | "m" | "me" | "search", ..] => String::new(),
                [_, _] => "Article".into(),
                _ => String::new(),
            },
            Site::Quora => match path {
                ["profile", ..] => "Profile".into(),
                ["topic" | "spaces" | "search" | "about" | "contact" | "answer" | "following", ..] => String::new(),
                [_, "answer", _] => "Answer".into(),
                [_] => "Question".into(),
                _ => String::new(),
            },
            Site::StackOverflow => match path {
                ["questions" | "q", number, ..] if number.bytes().all(|b| b.is_ascii_digit()) => "Question".into(),
                ["a", _, ..] => "Answer".into(),
                ["users", _, ..] => "Profile".into(),
                _ => String::new(),
            },
            Site::Netflix
            | Site::PrimeVideo
            | Site::Hotstar
            | Site::Imdb
            | Site::Amazon
            | Site::Flipkart
            | Site::Wikipedia
            | Site::AppStore => String::new(),
        }
    }
}

/// A name from an address, if it's made of what the sites' names are made of.
fn plain(name: &str) -> Option<&str> {
    let ok = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.');
    (!name.is_empty() && name.len() <= 100 && name.bytes().all(ok)).then_some(name)
}

fn handle(name: &str) -> Option<String> {
    plain(name).filter(|name| name.len() <= 40).map(|name| format!("@{name}"))
}

/// "wa.me/919876543210": whom the chat is with.
fn chat_with(number: &str) -> String {
    let number = number.strip_prefix("%2B").or_else(|| number.strip_prefix('+')).unwrap_or(number);
    if !(7..=15).contains(&number.len()) || !number.bytes().all(|b| b.is_ascii_digit()) {
        return "Chat".into();
    }
    format!("Chat with {}", phone(number))
}

/// A phone number as people write it where most of this app's people are, and
/// in the USA and Canada; elsewhere only the "+" is sure.
fn phone(number: &str) -> String {
    match number.len() {
        12 if number.starts_with("91") => format!("+91 {} {}", &number[2..7], &number[7..]),
        11 if number.starts_with('1') => format!("+1 {} {} {}", &number[1..4], &number[4..7], &number[7..]),
        _ => format!("+{number}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_says_which_site_and_what() {
        for (address, site, name, what) in [
            ("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42", Site::YouTube, "YouTube", "Video"),
            ("https://youtu.be/dQw4w9WgXcQ?si=abc", Site::YouTube, "YouTube", "Video"),
            ("https://m.youtube.com/shorts/abc", Site::YouTube, "YouTube", "Short"),
            ("https://www.youtube.com/@MrBeast", Site::YouTube, "YouTube", "@MrBeast"),
            ("https://music.youtube.com/watch?v=abc", Site::YouTube, "YouTube Music", "Video"),
            ("https://www.youtube.com/", Site::YouTube, "YouTube", ""),
            ("https://x.com/jack/status/20", Site::X, "X", "Post by @jack"),
            ("https://twitter.com/jack/status/20?s=20", Site::X, "X", "Post by @jack"),
            ("https://x.com/i/web/status/20", Site::X, "X", "Post"),
            ("https://x.com/jack", Site::X, "X", "@jack"),
            ("https://x.com/home", Site::X, "X", ""),
            ("https://wa.me/919876543210", Site::WhatsApp, "WhatsApp", "Chat with +91 98765 43210"),
            ("https://wa.me/14155550123?text=hi", Site::WhatsApp, "WhatsApp", "Chat with +1 415 555 0123"),
            ("https://wa.me/442071838750", Site::WhatsApp, "WhatsApp", "Chat with +442071838750"),
            ("https://wa.me/hello", Site::WhatsApp, "WhatsApp", "Chat"),
            (
                "https://api.whatsapp.com/send?phone=%2B919876543210&text=x",
                Site::WhatsApp,
                "WhatsApp",
                "Chat with +91 98765 43210",
            ),
            ("https://chat.whatsapp.com/AbCdEf123", Site::WhatsApp, "WhatsApp", "Group invite"),
            ("https://whatsapp.com/channel/0029Va", Site::WhatsApp, "WhatsApp", "Channel"),
            ("https://www.instagram.com/reel/Cx/", Site::Instagram, "Instagram", "Reel"),
            ("https://www.instagram.com/nasa/", Site::Instagram, "Instagram", "@nasa"),
            ("https://www.instagram.com/nasa/p/Cx/", Site::Instagram, "Instagram", "Post"),
            ("https://fb.watch/abc/", Site::Facebook, "Facebook", "Video"),
            ("https://www.facebook.com/groups/123", Site::Facebook, "Facebook", "Group"),
            ("https://www.tiktok.com/@khaby.lame/video/7", Site::TikTok, "TikTok", "Video by @khaby.lame"),
            ("https://vm.tiktok.com/ZM1/", Site::TikTok, "TikTok", "Video"),
            ("https://open.spotify.com/intl-de/track/4u", Site::Spotify, "Spotify", "Song"),
            ("https://github.com/rust-lang/rust", Site::GitHub, "GitHub", "rust-lang/rust"),
            ("https://github.com/a/b/pull/12/files", Site::GitHub, "GitHub", "a/b: pull request 12"),
            ("https://github.com/a/b/issues/7#c1", Site::GitHub, "GitHub", "a/b: issue 7"),
            ("https://old.reddit.com/r/rust/comments/1/x/", Site::Reddit, "Reddit", "r/rust"),
            ("https://www.linkedin.com/in/someone/", Site::LinkedIn, "LinkedIn", "Profile"),
            ("https://t.me/durov/123", Site::Telegram, "Telegram", "Post in @durov"),
            ("https://t.me/+AbC", Site::Telegram, "Telegram", "Group invite"),
            ("https://maps.app.goo.gl/abc", Site::Maps, "Google Maps", "Map"),
            ("https://www.google.com/maps/place/India+Gate/@28.6,77.2,17z", Site::Maps, "Google Maps", "Place"),
            ("https://www.google.com/maps/dir/A/B", Site::Maps, "Google Maps", "Directions"),
            ("https://maps.apple.com/?ll=1,2", Site::Maps, "Apple Maps", "Map"),
            ("https://discord.gg/python", Site::Discord, "Discord", "Server invite"),
            ("https://discord.com/invite/python", Site::Discord, "Discord", "Server invite"),
            ("https://discord.com/channels/1/2/3", Site::Discord, "Discord", "Message"),
            ("https://discord.com/channels/1/2", Site::Discord, "Discord", ""),
            ("https://discord.com/", Site::Discord, "Discord", ""),
            ("https://www.threads.net/@zuck/post/C1", Site::Threads, "Threads", "Post by @zuck"),
            ("https://www.threads.com/@zuck", Site::Threads, "Threads", "@zuck"),
            ("https://www.snapchat.com/add/nasa", Site::Snapchat, "Snapchat", "@nasa"),
            ("https://in.pinterest.com/pin/123/", Site::Pinterest, "Pinterest", "Pin"),
            ("https://pin.it/abc", Site::Pinterest, "Pinterest", "Pin"),
            ("https://www.pinterest.com/nasa/mars/", Site::Pinterest, "Pinterest", "Board"),
            ("https://www.twitch.tv/shroud", Site::Twitch, "Twitch", "@shroud"),
            ("https://clips.twitch.tv/Abc-1", Site::Twitch, "Twitch", "Clip"),
            ("https://www.netflix.com/in/title/80057281", Site::Netflix, "Netflix", "Film or series"),
            ("https://www.primevideo.com/detail/0ABC/", Site::PrimeVideo, "Prime Video", "Film or series"),
            ("https://www.amazon.in/gp/video/detail/0ABC", Site::PrimeVideo, "Prime Video", "Film or series"),
            ("https://www.hotstar.com/in/shows/a/1", Site::Hotstar, "JioHotstar", "Series"),
            ("https://m.imdb.com/title/tt0111161/", Site::Imdb, "IMDb", "Film or series"),
            ("https://www.amazon.in/Some-Thing/dp/B0ABC?ref=x", Site::Amazon, "Amazon", "Product"),
            ("https://www.amazon.co.uk/gp/product/B0ABC", Site::Amazon, "Amazon", "Product"),
            ("https://amzn.in/d/abc", Site::Amazon, "Amazon", "Product"),
            ("https://www.flipkart.com/a-phone/p/itm1?pid=2", Site::Flipkart, "Flipkart", "Product"),
            ("https://www.zomato.com/pune/a-place-baner/order", Site::Zomato, "Zomato", "Restaurant"),
            ("https://www.swiggy.com/city/pune/a-place-rest1", Site::Swiggy, "Swiggy", "Restaurant"),
            ("https://en.wikipedia.org/wiki/Rust", Site::Wikipedia, "Wikipedia", "Article"),
            ("https://hi.m.wikipedia.org/wiki/A", Site::Wikipedia, "Wikipedia", "Article"),
            ("https://docs.google.com/document/d/1/edit", Site::GoogleDrive, "Google Docs", "Document"),
            ("https://docs.google.com/spreadsheets/d/1/edit#gid=0", Site::GoogleDrive, "Google Sheets", "Spreadsheet"),
            ("https://forms.gle/abc", Site::GoogleDrive, "Google Forms", "Form"),
            ("https://drive.google.com/drive/folders/1", Site::GoogleDrive, "Google Drive", "Folder"),
            ("https://drive.google.com/file/d/1/view", Site::GoogleDrive, "Google Drive", "File"),
            ("https://meet.google.com/abc-defg-hij", Site::GoogleMeet, "Google Meet", "Meeting"),
            ("https://us05web.zoom.us/j/123?pwd=x", Site::Zoom, "Zoom", "Meeting"),
            ("https://teams.microsoft.com/l/meetup-join/19%3a", Site::Teams, "Microsoft Teams", "Meeting"),
            ("https://play.google.com/store/apps/details?id=a.b", Site::GooglePlay, "Google Play", "App"),
            ("https://apps.apple.com/in/app/a-b/id1", Site::AppStore, "App Store", "App"),
            ("https://music.apple.com/in/album/a/1?i=2", Site::AppleMusic, "Apple Music", "Song"),
            ("https://music.apple.com/in/playlist/a/pl.1", Site::AppleMusic, "Apple Music", "Playlist"),
            ("https://soundcloud.com/forss/flickermood", Site::SoundCloud, "SoundCloud", "Track"),
            ("https://medium.com/@someone/a-story-1a2b", Site::Medium, "Medium", "Article by @someone"),
            ("https://www.quora.com/What-is-Rust", Site::Quora, "Quora", "Question"),
            ("https://stackoverflow.com/questions/1/a-b", Site::StackOverflow, "Stack Overflow", "Question"),
            ("https://www.google.com/search?q=maps", Site::Web, "google.com", ""),
            ("https://goo.gl/abc", Site::Web, "goo.gl", ""),
            ("http://localhost:8080/x", Site::Web, "localhost", ""),
        ] {
            let at = Address::new(address);
            assert_eq!((at.site(), at.name().as_str(), at.what().as_str()), (site, name, what), "{address}");
        }
    }

    /// Only the site itself gets its name and colours.
    #[test]
    fn sites_that_only_sound_like_one_are_shown_by_their_address() {
        for (address, name) in [
            ("https://youtube.com.evil.com/watch?v=1", "youtube.com.evil.com"),
            ("https://notyoutube.com/watch?v=1", "notyoutube.com"),
            ("https://whatsapp.com-login.in/chat", "whatsapp.com-login.in"),
            ("https://x.com.co/jack/status/1", "x.com.co"),
            ("https://wa.me.example.org/919876543210", "wa.me.example.org"),
            ("https://evil.com/youtube.com/watch?v=1", "evil.com"),
            ("https://www.com/x", "www.com"),
            // What anyone can put there isn't theirs.
            ("https://cdn.discordapp.com/attachments/1/2/a.png", "cdn.discordapp.com"),
            ("https://someone.medium.com/a", "someone.medium.com"),
            ("https://discord.gg.evil.com/abc", "discord.gg.evil.com"),
            ("https://amazon.xyz/dp/1", "amazon.xyz"),
            ("https://netflix.com.in/title/1", "netflix.com.in"),
            ("https://evil-zoom.us/j/1", "evil-zoom.us"),
        ] {
            let at = Address::new(address);
            assert_eq!((at.site(), at.name().as_str(), at.what().as_str()), (Site::Web, name, ""), "{address}");
        }
    }

    /// What's in an address can be anything: only what looks like a name is
    /// repeated.
    #[test]
    fn odd_names_are_left_out() {
        for (address, what) in [
            ("https://x.com/%E2%80%AEkcaj/status/1", "Post"),
            ("https://github.com/a%20b/c", ""),
            ("https://t.me/%2B1", ""),
            ("https://www.reddit.com/r/%F0%9F%98%80/", ""),
        ] {
            assert_eq!(Address::new(address).what(), what, "{address}");
        }
        let long = format!("https://x.com/{}/status/1", "a".repeat(500));
        assert_eq!(Address::new(&long).what(), "Post");
    }
}
