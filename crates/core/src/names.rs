//! What people are called on screen.
//!
//! A username belongs to one account; a name is only what someone calls
//! themselves, and two people can go by the same one. So where a name could
//! mean someone else we know of, it's shown with the username behind it:
//! "Maya Rao (@maya)".

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use crate::{
    client::meta_key,
    profile,
    store::{self},
    Result,
};

/// Around a username in a notice ("maya added bob"), so the name can be put
/// in when it's shown. It doesn't show itself.
const MARK: char = '\u{2063}';

/// A username, for a notice.
pub(crate) fn mark(username: &str) -> String {
    format!("{MARK}{username}{MARK}")
}

/// Several, one after the other.
pub(crate) fn mark_all(usernames: &[String]) -> String {
    usernames.iter().map(|u| mark(u)).collect::<Vec<_>>().join(", ")
}

/// `text` without the characters that don't show: Unicode's tags and spare
/// variation selectors, invisible operators, and what turns text around.
/// Joiners stay, since emoji and several scripts need them.
pub(crate) fn visible(text: &str) -> String {
    let hidden = |c: char| {
        matches!(c as u32,
            0x200B | 0x200E | 0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB | 0xE0000..=0xE0FFF)
            || (c.is_control() && c != '\n' && c != '\t')
    };
    text.chars().filter(|c| !hidden(*c)).collect()
}

/// `text` as one line of what shows, with single spaces. Empty if nothing in
/// it would.
pub(crate) fn one_line(text: &str) -> String {
    // Letters that are drawn as a space.
    let blank = |c: char| matches!(c as u32, 0xAD | 0x115F | 0x1160 | 0x2800 | 0x3164 | 0xFFA0);
    let spaced: String = text.chars().map(|c| if c.is_control() || blank(c) { ' ' } else { c }).collect();
    let line = visible(&spaced).split_whitespace().collect::<Vec<_>>().join(" ");
    // Joiners and the like, with nothing to join.
    let shows =
        |c: char| !matches!(c as u32, 0x20 | 0x34F | 0x61C | 0x180B..=0x180F | 0x200C | 0x200D | 0xFE00..=0xFE0F);
    if line.chars().any(shows) {
        line
    } else {
        String::new()
    }
}

/// What the app itself calls people. Nobody else goes by these alone.
const OURS: [&str; 4] = ["you", "me", "someone", "everyone"];

/// What to show for the people we know of who gave themselves a name, by
/// username.
#[derive(Debug, Default)]
pub(crate) struct Names(HashMap<String, String>);

impl Names {
    pub fn of(conn: &Connection) -> Result<Self> {
        let named: Vec<(String, String)> =
            profile::everyone(conn)?.into_iter().map(|p| (p.username, p.profile.name)).collect();
        if named.iter().all(|(_, name)| name.is_empty()) {
            return Ok(Self::default());
        }
        // Everyone we share a chat with, as far as this device knows, and us.
        let mut stmt = conn.prepare_cached(
            "SELECT peer_username FROM conversations WHERE peer_username IS NOT NULL \
             UNION SELECT username FROM wake_tokens",
        )?;
        let mut others = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
        others.extend(store::meta_get_string(conn, meta_key::USERNAME)?);
        Ok(Self::from(&named, &others))
    }

    /// From usernames with their names (empty for none), and other usernames.
    fn from(named: &[(String, String)], others: &[String]) -> Self {
        let mut going_by: HashMap<String, u32> = HashMap::new();
        for (_, name) in named.iter().filter(|(_, name)| !name.is_empty()) {
            *going_by.entry(name.to_lowercase()).or_default() += 1;
        }
        let usernames: HashSet<&str> = named.iter().map(|(u, _)| u).chain(others).map(String::as_str).collect();
        let shown = named.iter().filter(|(_, name)| !name.is_empty()).map(|(username, name)| {
            let same = name.to_lowercase();
            let taken = going_by[&same] > 1
                || OURS.contains(&same.as_str())
                || (same != *username && usernames.contains(same.as_str()));
            (username.clone(), if taken { format!("{name} (@{username})") } else { name.clone() })
        });
        Self(shown.collect())
    }

    pub fn show<'a>(&'a self, username: &'a str) -> &'a str {
        self.0.get(username).map_or(username, String::as_str)
    }

    /// A notice as it's shown, with names where usernames were marked.
    pub fn fill(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for (i, piece) in text.split(MARK).enumerate() {
            out.push_str(if i % 2 == 1 { self.show(piece) } else { piece });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(named: &[(&str, &str)], others: &[&str]) -> Names {
        let named: Vec<_> = named.iter().map(|(u, n)| (u.to_string(), n.to_string())).collect();
        Names::from(&named, &others.iter().map(|u| u.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_name_that_could_be_someone_else_comes_with_the_username() {
        let known = names(
            &[
                ("maya", "Maya Rao"),
                ("mallory", "maya rao"),
                ("bob", "Bob"),
                ("carol", "Dave"),
                ("erin", "Alice"),
                ("frank", ""),
                ("grace", "Frank"),
                ("heidi", "You"),
            ],
            &["dave"],
        );
        assert_eq!(known.show("maya"), "Maya Rao (@maya)");
        assert_eq!(known.show("mallory"), "maya rao (@mallory)");
        // Their own username isn't someone else.
        assert_eq!(known.show("bob"), "Bob");
        // Someone else's username is, with or without a profile.
        assert_eq!(known.show("carol"), "Dave (@carol)");
        assert_eq!(known.show("grace"), "Frank (@grace)");
        assert_eq!(known.show("erin"), "Alice");
        assert_eq!(known.show("frank"), "frank");
        assert_eq!(known.show("nobody"), "nobody");
        assert_eq!(known.show("heidi"), "You (@heidi)");
    }

    #[test]
    fn notices_say_names() {
        let known = names(&[("maya", "Maya Rao"), ("bob", "")], &[]);
        let text = format!("{} added {}", mark("maya"), mark_all(&["bob".into(), "maya".into()]));
        assert_eq!(known.fill(&text), "Maya Rao added bob, Maya Rao");
        // From before they were marked, and what only looks like a username.
        assert_eq!(known.fill("maya added bob"), "maya added bob");
        assert_eq!(
            known.fill(&format!("{} renamed the group “maya”", mark("maya"))),
            "Maya Rao renamed the group “maya”"
        );
        // A mark in a group's name changes nothing before it.
        assert_eq!(
            known.fill(&format!("{} renamed the group “x\u{2063}y”", mark("bob"))),
            "bob renamed the group “xy”"
        );
    }

    #[test]
    fn one_line_of_what_shows() {
        assert_eq!(one_line("  Maya\n\tRao\u{202E} \u{200B} "), "Maya Rao");
        assert_eq!(one_line("👩\u{200D}💻"), "👩\u{200D}💻");
        for nothing in ["\u{2063}\n", "\u{3164}\u{2800}", "\u{200D}", " \u{FE0F}\u{200C} "] {
            assert_eq!(one_line(nothing), "", "{nothing:?}");
        }
    }
}
