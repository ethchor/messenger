//! Web addresses in a message's text, for the apps to open when tapped.
//!
//! They're found each time a message is read and nothing about them is kept,
//! so older messages have them too. Nothing is fetched.
//!
//! A link goes where its text says it goes, to http or https and nothing
//! else. It stays plain text if it could pass for another address: with a
//! name before an "@" ("https://bank.com@evil.com"), letters of another
//! alphabet in the site's name, or characters that hide or turn text around.

use std::fmt::Write;

use crate::mentions::unspaced;

/// Most links found in one message.
const MAX_LINKS: usize = 100;
/// The longest address that's a link, in bytes.
const MAX_LENGTH: usize = 4096;

/// Endings that make "example.com" a link on its own. With another one it
/// takes "https://", "www." or a page behind it ("youtu.be/…"), because a
/// file's name or two words run together look the same: "setup.sh", "call.me".
const COMMON: &[&str] = &[
    "com", "org", "net", "edu", "gov", "io", "dev", "app", "ai", "info", "biz", "tv", "xyz", "in", "uk", "eu", "de",
    "fr", "jp", "cn", "br", "au", "ca", "nl", "ch", "ru", "kr", "sg", "ae", "nz", "za", "pk", "bd", "lk", "np", "hk",
    "tw",
];
/// Longer endings that are one with a page behind them. So is any country's.
const WITH_A_PAGE: &[&str] = &[
    "page", "gle", "watch", "link", "online", "store", "shop", "site", "tech", "live", "news", "blog", "cloud",
    "space", "club", "world", "life", "email", "group", "team", "work", "chat", "fun", "pro", "art", "design",
    "studio", "media", "video", "social", "run", "codes", "tools", "wiki", "guide", "help", "support", "events", "top",
    "vip", "fyi",
];
/// What comes before a country's ending, as in "co.in".
pub(crate) const BEFORE_A_COUNTRY: &[&str] = &["co", "com", "org", "net", "gov", "edu", "ac", "nic", "res"];

/// An address at its place in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Link {
    pub start: usize,
    pub end: usize,
    /// The whole address, the way a browser takes it.
    pub address: String,
}

/// The addresses in `text`, in order.
pub(crate) fn find(text: &str) -> Vec<Link> {
    let mut found = Vec::new();
    // Every address has one of these, and most messages have neither. The
    // other two turn text around, to show one address and go to another.
    if !(text.contains('.') || text.contains("://")) || text.contains(['\u{202D}', '\u{202E}']) {
        return found;
    }
    let mut before = None;
    let mut next = 0;
    // The marks for bold and the like that this line has had so far (see
    // formatting.rs).
    let mut marks = Vec::new();
    for (at, c) in text.char_indices() {
        let prior = before.replace(c);
        if at < next {
            continue;
        }
        match c {
            '\n' => marks.clear(),
            '*' | '_' | '~' if !prior.is_some_and(char::is_alphanumeric) && !marks.contains(&c) => marks.push(c),
            _ => {}
        }
        if !c.is_ascii_alphanumeric() {
            continue;
        }
        let (length, address) = address_at(&text[at..], prior, &marks);
        next = at + length;
        if let Some(address) = address {
            found.push(Link { start: at, end: next, address });
            if found.len() == MAX_LINKS {
                break;
            }
        }
    }
    found
}

/// The address `text` starts with, if it does, and how much of the text it
/// is, or how much to skip. `before` is the character in front of it, and
/// `marks` those for bold and the like that may end behind it.
fn address_at(text: &str, before: Option<char>, marks: &[char]) -> (usize, Option<String>) {
    const NOT_ONE: (usize, Option<String>) = (0, None);
    let scheme = ["https://", "http://"].into_iter().find(|s| {
        // "xhttps://" isn't one.
        !before.is_some_and(|c| c.is_ascii_alphanumeric())
            && text.get(..s.len()).is_some_and(|start| start.eq_ignore_ascii_case(s))
    });
    if scheme.is_none() && before.is_some_and(joined) {
        return NOT_ONE;
    }

    // The site's name.
    let (_, rest) = text.split_at(scheme.map_or(0, str::len));
    let named = rest.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))).unwrap_or(rest.len());
    let host = rest[..named].trim_end_matches(['.', '-', '_']);
    // A name that goes on in another alphabet isn't what it looks like. Text
    // written without spaces may follow a whole one.
    let goes_on = |c: char| c.is_alphanumeric() && (host.len() < named || !unspaced(c));
    if !valid(host) || rest[named..].starts_with(goes_on) || hides_more(&rest[named..]) {
        return NOT_ONE;
    }
    let mut end = text.len() - rest.len() + host.len();

    // "example.com:8080", but not "example.com: yes".
    let digits = text[end..].strip_prefix(':').map_or(0, |port| port.bytes().take_while(u8::is_ascii_digit).count());
    if (1..=5).contains(&digits) && text[end + 1..end + 1 + digits].parse::<u16>().is_ok() {
        end += 1 + digits;
    }
    let mut after = text[end..].chars();
    let page = matches!(after.next(), Some('/' | '?' | '#'));
    let meant = match scheme {
        Some(_) => stands_alone(host),
        None => looks_like_a_site(host, page && after.next().is_some_and(|c| !ends_it(c))),
    };
    if !meant {
        return NOT_ONE;
    }
    // What's in front of an "@" is a name to sign in with, or an email
    // address's.
    if text[end..].chars().take(256).take_while(|&c| !matches!(c, '/' | '?' | '#') && !ends_it(c)).any(|c| c == '@') {
        return NOT_ONE;
    }

    let site = end;
    if page {
        end += text[end..].find(ends_it).unwrap_or(text.len() - end);
        if hides_more(&text[end..]) {
            return (end, None);
        }
        end = site + trimmed(&text[site..end], marks).len();
    }
    if end > MAX_LENGTH {
        return (end, None);
    }
    let (scheme, start) = scheme.map_or(("https://", 0), |s| (s, s.len()));
    let address = format!("{scheme}{}{}", text[start..site].to_ascii_lowercase(), encoded(&text[site..end]));
    (end, Some(address))
}

/// Whether what follows this character is part of something longer: a word,
/// an email address, the rest of an address.
fn joined(before: char) -> bool {
    (before.is_alphanumeric() && !unspaced(before))
        || hidden(before)
        || matches!(before, '@' | '/' | '\\' | '.' | '-' | '_' | '=' | '&' | '?' | '#' | '%' | '+' | '$')
}

/// Characters that don't show: joiners, marks of direction, soft hyphens,
/// and accents that sit on the letter before.
fn hidden(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{300}'..='\u{36F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}'
        | '\u{E0000}'..='\u{E007F}')
}

/// Whether hidden characters come next and the address seems to go on after
/// them. (Alone they do no harm: some apps leave one behind a link.)
fn hides_more(rest: &str) -> bool {
    let shown = rest.trim_start_matches(hidden);
    shown.len() < rest.len() && shown.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '/' | '@'))
}

/// Whether this can't be in an address, so that's where it ends.
fn ends_it(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || hidden(c)
        || matches!(c, '<' | '>' | '"' | '`' | '\\' | '“' | '”' | '„' | '‘' | '’' | '«' | '»' | '…')
        || matches!(
            c,
            '。' | '，'
                | '、'
                | '！'
                | '？'
                | '；'
                | '：'
                | '（'
                | '）'
                | '「'
                | '」'
                | '『'
                | '』'
                | '【'
                | '】'
                | '《'
                | '》'
        )
}

/// A site's name as DNS has it.
fn valid(host: &str) -> bool {
    let label = |l: &str| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-');
    host.len() <= 253 && host.split('.').all(label)
}

/// Whether "https://" in front of this is enough: a name with a dot in it, an
/// IPv4 address, or this device.
fn stands_alone(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let last = labels[labels.len() - 1];
    if last.bytes().all(|b| b.is_ascii_digit()) {
        return labels.len() == 4 && labels.iter().all(|l| l.parse::<u8>().is_ok());
    }
    labels.len() > 1 || host.eq_ignore_ascii_case("localhost")
}

/// Whether a name without "https://" is meant as a site's.
fn looks_like_a_site(host: &str, with_page: bool) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    let [.., name, ending] = labels[..] else { return false };
    let lower = |c: char| c.is_ascii_lowercase();
    // "That's done.In the evening": two sentences, not a site.
    if ending.len() < 2
        || !ending.chars().all(|c| c.is_ascii_alphabetic())
        || (!ending.chars().all(lower) && host.contains(lower))
    {
        return false;
    }
    let ending = ending.to_ascii_lowercase();
    let country = ending.len() == 2;
    let before_country = country && BEFORE_A_COUNTRY.iter().any(|b| name.eq_ignore_ascii_case(b));
    if labels.len() > 2 && (labels[0].eq_ignore_ascii_case("www") || before_country) {
        return true;
    }
    // "3.5.in" has a number in it, "163.com" is a site.
    if ending != "com" && !name.contains(|c: char| c.is_ascii_alphabetic()) {
        return false;
    }
    if with_page {
        return country || COMMON.contains(&&*ending) || WITH_A_PAGE.contains(&&*ending);
    }
    COMMON.contains(&&*ending) && (!country || name.len() > 2)
}

/// A page without the punctuation that belongs to the sentence around it.
fn trimmed<'a>(page: &'a str, marks: &[char]) -> &'a str {
    let count = |c: char| page.chars().filter(|&p| p == c).count();
    // Closing brackets without an opening one: "(see example.com/a)".
    let mut spare =
        [('(', ')'), ('[', ']'), ('{', '}')].map(|(open, close)| (close, count(close).saturating_sub(count(open))));
    let mut page = page;
    while let Some(last) = page.chars().next_back() {
        let bracket = spare.iter_mut().find(|(close, spare)| *close == last && *spare > 0);
        let mark = matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '\'')
            // "*see example.com/a*" is bold.
            || marks.contains(&last);
        match bracket {
            Some((_, spare)) => *spare -= 1,
            None if mark => {}
            None => break,
        }
        page = &page[..page.len() - last.len_utf8()];
    }
    page
}

/// A page's address in the characters addresses are made of.
fn encoded(page: &str) -> String {
    let bytes = page.as_bytes();
    let mut out = String::with_capacity(page.len());
    let mut in_fragment = false;
    for (i, &b) in bytes.iter().enumerate() {
        let fits = match b {
            b'%' => bytes.get(i + 1..i + 3).is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)),
            b'#' => !std::mem::replace(&mut in_fragment, true),
            _ => b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?".contains(&b),
        };
        if fits {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What's found, as "the text > where it goes".
    fn found(text: &str) -> Vec<String> {
        find(text).iter().map(|l| format!("{} > {}", &text[l.start..l.end], l.address)).collect()
    }

    /// The text that's a link, when it goes to just that.
    fn plain(text: &str) -> Vec<&str> {
        let links = find(text);
        for link in &links {
            assert_eq!(link.address, text[link.start..link.end], "{text}");
        }
        links.iter().map(|l| &text[l.start..l.end]).collect()
    }

    #[test]
    fn addresses_are_found_where_a_person_would_see_one() {
        for address in [
            "https://example.com",
            "http://example.com/",
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s",
            "https://youtu.be/dQw4w9WgXcQ?si=AbC-1_2",
            "https://x.com/jack/status/20",
            "https://wa.me/919876543210?text=Hi%20there",
            "https://chat.whatsapp.com/AbCdEf123",
            "https://en.wikipedia.org/wiki/Rust_(programming_language)",
            "https://example.com:8443/a/b.html#part-2",
            "https://example.com/a,b;c=1/!$&'()*+,;=:@x",
            "http://192.168.1.10:3000/",
            "http://localhost:8080/v1/health",
            "https://sub.domain.example.museum/~me/",
            "https://example.com?q=1",
            "https://my_shop.example.com",
        ] {
            assert_eq!(plain(address), [address]);
            assert_eq!(plain(&format!("see {address} please")), [address]);
            assert_eq!(plain(&format!("({address})")), [address]);
            assert_eq!(plain(&format!("\n{address}\n{address}")), [address, address]);
        }
    }

    #[test]
    fn the_sentence_around_an_address_isnt_part_of_it() {
        for (text, address) in [
            ("Look: https://example.com/a.", "https://example.com/a"),
            ("Is it https://example.com/a?", "https://example.com/a"),
            ("https://example.com/a, https", "https://example.com/a"),
            ("https://example.com...", "https://example.com"),
            ("https://example.com!!", "https://example.com"),
            ("(as in https://example.com/a_(b))", "https://example.com/a_(b)"),
            ("[https://example.com/a]", "https://example.com/a"),
            ("\"https://example.com/a\"", "https://example.com/a"),
            ("“https://example.com/a”", "https://example.com/a"),
            ("<https://example.com/a>", "https://example.com/a"),
            ("*https://example.com/a*", "https://example.com/a"),
            ("_at last: https://example.com/a_b_, and more", "https://example.com/a_b"),
            ("snake_case https://example.com/a_", "https://example.com/a_"),
            ("_https://example.com/a_", "https://example.com/a"),
            ("https://example.com/a_", "https://example.com/a_"),
            ("https://example.com: a site", "https://example.com"),
            ("url=https://example.com/a", "https://example.com/a"),
            // Written without spaces.
            ("请看https://example.com，谢谢", "https://example.com"),
            ("请看https://example.com谢谢", "https://example.com"),
            ("请看https://example.com/a。", "https://example.com/a"),
            // Some apps leave one of these behind a link.
            ("https://example.com/a\u{200B}", "https://example.com/a"),
            ("https://example.com\u{200B} and", "https://example.com"),
        ] {
            assert_eq!(plain(text), [address], "{text}");
        }
    }

    #[test]
    fn sites_without_https_are_found_too() {
        for (text, site) in [
            ("example.com", "example.com"),
            ("Try example.com.", "example.com"),
            ("www.example.museum", "www.example.museum"),
            ("youtu.be/dQw4w9WgXcQ", "youtu.be/dQw4w9WgXcQ"),
            ("wa.me/919876543210", "wa.me/919876543210"),
            ("t.me/durov", "t.me/durov"),
            ("bit.ly/3xYz", "bit.ly/3xYz"),
            ("forms.gle/abc", "forms.gle/abc"),
            ("docs.rs/tokio", "docs.rs/tokio"),
            ("x.com", "x.com"),
            ("amazon.in", "amazon.in"),
            ("irctc.co.in", "irctc.co.in"),
            ("bbc.co.uk/news", "bbc.co.uk/news"),
            ("site:example.com", "example.com"),
            ("example.com:8080/a", "example.com:8080/a"),
            ("163.com", "163.com"),
            ("看example.com吧", "example.com"),
        ] {
            assert_eq!(found(text), [format!("{site} > https://{site}")], "{text}");
        }
        assert_eq!(found("Example.com/About"), ["Example.com/About > https://example.com/About"]);
        assert_eq!(found("EXAMPLE.COM"), ["EXAMPLE.COM > https://example.com"]);
        assert_eq!(found("HTTPS://Example.COM/Path"), ["HTTPS://Example.COM/Path > https://example.com/Path"]);
    }

    #[test]
    fn other_things_with_dots_are_left_alone() {
        for text in [
            "",
            "Hello. How are you?",
            "ok.in a minute",
            "Done.In the evening",
            "call.me later",
            "setup.sh, main.rs and README.md",
            "index.js index.ts notes.txt photo.jpg",
            "3.14 and 1.2.3.4 and 10.30.in",
            "e.g. this, i.e. that, at 5 p.m.",
            "maya@example.com",
            "maya.app@example.com",
            "me@mail.example.com",
            "and/or, yes/no, 24/7",
            "...",
            "a..com",
            "-.com",
            "example.",
            ".com",
            "http://",
            "https://.",
            "https:// example",
            "https://word",
            "http://1.2.3",
            "http://1.2.3.400",
            "xhttps://example",
            "ftp://example.net",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "mailto:me@example.com",
        ] {
            assert_eq!(found(text), Vec::<String>::new(), "{text}");
        }
    }

    #[test]
    fn an_address_that_could_pass_for_another_isnt_a_link() {
        for text in [
            // It goes to evil.example.
            "https://bank.com@evil.example",
            "https://bank.com:pass@evil.example/a",
            "https://bank.com:443@evil.example",
            "bank.com@evil.example/a",
            // A Cyrillic "а", at the start, inside, and at the end.
            "https://\u{430}pple.com",
            "https://p\u{430}ypal.com",
            "https://google.co\u{43C}",
            "p\u{430}ypal.com",
            "https://example.\u{43C}",
            "https://例え.jp",
            "https://example.例え",
            // Characters nobody sees.
            "https://bank.com\u{200B}.evil.example",
            "https://ba\u{200B}nk.com",
            "https://bank.com\u{2060}/a",
            "https://bank.com/a\u{200B}b",
            "bank\u{AD}er.com",
            "https://bank.com\u{338}.evil.example",
            // Text turned around.
            "\u{202E}https://moc.example.com",
            "https://example.com/\u{202E}gpj.exe",
        ] {
            assert_eq!(found(text), Vec::<String>::new(), "{text:?}");
        }
    }

    #[test]
    fn a_page_is_written_the_way_browsers_take_it() {
        for (text, address) in [
            ("https://ja.wikipedia.org/wiki/日本", "https://ja.wikipedia.org/wiki/%E6%97%A5%E6%9C%AC"),
            ("https://example.com/é?a[]=1", "https://example.com/%C3%A9?a%5B%5D=1"),
            ("https://example.com/100%", "https://example.com/100%25"),
            ("https://example.com/a%20b%zz", "https://example.com/a%20b%25zz"),
            ("https://example.com/#/a#b", "https://example.com/#/a%23b"),
            ("https://example.com/a|b{c}^d", "https://example.com/a%7Cb%7Bc%7D%5Ed"),
        ] {
            assert_eq!(found(text), [format!("{text} > {address}")]);
        }
    }

    #[test]
    fn a_long_or_crafted_text_is_no_trouble() {
        assert_eq!(find(&"https://example.com ".repeat(500)).len(), MAX_LINKS);
        let page = |length: usize| format!("https://example.com/{}", "a".repeat(length - 20));
        assert_eq!(find(&page(MAX_LENGTH)).len(), 1);
        assert_eq!(find(&page(MAX_LENGTH + 1)), []);
        // Each of these made every address read the rest of the text again.
        let started = std::time::Instant::now();
        for piece in [
            "a.com,",
            "a.com/,",
            "a.qqq/,",
            "a.",
            "a-",
            "http://a,",
            "https://a.b\u{200B}c ",
            "((((",
            "https://",
            "é.com/",
        ] {
            let text = piece.repeat(messenger_protocol::MAX_TEXT_BYTES / piece.len());
            find(&text);
            find(&format!("https://example.com/{text}"));
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    }
}
