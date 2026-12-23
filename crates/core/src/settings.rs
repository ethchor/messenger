//! Our own settings that all our devices share: what each group notifies
//! for, our keywords, and what later versions add.
//!
//! Each has a kind, what it's about (a chat, a word), a value, and when it
//! was changed. The one changed last wins, so all our devices end up with
//! the same in whatever order they hear of changes: two can change things at
//! once, and one that was off for a week can't undo what came since. Kinds
//! this version doesn't know are kept too, for when the app is updated.

use messenger_protocol::v1::{setting::Kind, DeviceSync, Setting};
use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    client::{meta_key, Client, Ctx},
    connector, profile, store, sync, Result,
};

/// Most settings told in one message.
const BATCH: usize = 500;
/// The longest one kept, in bytes.
const MAX_BYTES: usize = 16 * 1024;

/// A setting's value; empty when it isn't set.
pub(crate) fn get(conn: &Connection, kind: Kind, item: &[u8]) -> Result<Vec<u8>> {
    Ok(conn
        .prepare_cached("SELECT value FROM settings WHERE kind = ?1 AND item = ?2")?
        .query_row(params![kind as i32, item], |r| r.get(0))
        .optional()?
        .unwrap_or_default())
}

/// When a setting was last changed; 0 if it never was.
pub(crate) fn changed_at(conn: &Connection, kind: Kind, item: &[u8]) -> Result<i64> {
    Ok(conn
        .prepare_cached("SELECT changed_at FROM settings WHERE kind = ?1 AND item = ?2")?
        .query_row(params![kind as i32, item], |r| r.get(0))
        .optional()?
        .unwrap_or(0))
}

/// Whether a setting is, or ever was, set.
pub(crate) fn known(conn: &Connection, kind: Kind, item: &[u8]) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM settings WHERE kind = ?1 AND item = ?2)",
        params![kind as i32, item],
        |r| r.get(0),
    )?)
}

/// What's set of a kind.
pub(crate) fn items(conn: &Connection, kind: Kind) -> Result<Vec<Vec<u8>>> {
    let mut stmt = conn.prepare_cached("SELECT item FROM settings WHERE kind = ?1 AND value != x'' ORDER BY item")?;
    let rows = stmt.query_map(params![kind as i32], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Changes a setting, here and on our other devices; an empty value unsets
/// it. Returns whether there's something to send them.
pub(crate) fn set(ctx: &Ctx<'_>, kind: Kind, item: &[u8], value: &[u8]) -> Result<bool> {
    set_all(ctx, &[(kind, item.to_vec(), value.to_vec())])
}

/// [`set`] for several at once: our other devices hear of them together.
pub(crate) fn set_all(ctx: &Ctx<'_>, changes: &[(Kind, Vec<u8>, Vec<u8>)]) -> Result<bool> {
    let mut settings = Vec::new();
    for (kind, item, value) in changes {
        if &get(ctx.conn, *kind, item)? == value {
            continue;
        }
        // Later than the change it replaces, whatever our clocks say.
        let last = changed_at(ctx.conn, *kind, item)?;
        let setting = Setting {
            kind: (*kind).into(),
            item: item.clone(),
            value: value.clone(),
            changed_at_ms: ctx.now.max(last.saturating_add(1)),
        };
        keep(ctx.conn, &setting)?;
        settings.push(setting);
    }
    let mut queued = false;
    for batch in settings.chunks(BATCH) {
        queued |= sync::queue_sync(ctx, DeviceSync { settings: batch.to_vec(), ..Default::default() })?;
    }
    Ok(queued)
}

/// Keeps a setting, unless we have a later one. Two changed in the same
/// moment go by their values, so every device picks the same one.
pub(crate) fn keep(conn: &Connection, s: &Setting) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO settings (kind, item, value, changed_at) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT (kind, item) DO UPDATE SET value = excluded.value, changed_at = excluded.changed_at \
         WHERE (excluded.changed_at, excluded.value) > (settings.changed_at, settings.value)",
    )?
    .execute(params![s.kind, s.item, s.value, s.changed_at_ms])?;
    Ok(())
}

/// Takes in what another of our devices says.
pub(crate) fn apply(ctx: &Ctx<'_>, sync: &DeviceSync) -> Result<()> {
    let profile = profile::own(ctx.conn)?;
    let mut both = false;
    for setting in sync.settings.iter().filter(|s| s.item.len() + s.value.len() <= MAX_BYTES) {
        if setting.kind == Kind::Connector as i32 {
            let was = get(ctx.conn, Kind::Connector, &setting.item)?;
            keep(ctx.conn, setting)?;
            connector::changed_elsewhere(ctx, &setting.item, &was)?;
        } else {
            keep(ctx.conn, setting)?;
        }
        both |= setting.kind == Kind::Profile as i32 && setting.changed_at_ms <= profile.changed_at_ms;
    }
    // Something here is newer than what the other device changed, so it told
    // our chats without knowing of it: they hear both from us.
    if both && profile::own(ctx.conn)? != profile {
        profile::share_everywhere(ctx)?;
    }
    if sync.wants_settings {
        tell_all(ctx)?;
    }
    Ok(())
}

/// Tells our other devices every setting we have, what we unset, and who we
/// blocked.
fn tell_all(ctx: &Ctx<'_>) -> Result<()> {
    let blocked = store::blocked_users(ctx.conn)?;
    if !blocked.is_empty() {
        sync::queue_sync(ctx, DeviceSync { blocked, ..Default::default() })?;
    }
    tell_those(ctx, None)
}

/// Tells our other devices every setting of one kind.
pub(crate) fn tell(ctx: &Ctx<'_>, kind: Kind) -> Result<()> {
    tell_those(ctx, Some(kind))
}

fn tell_those(ctx: &Ctx<'_>, only: Option<Kind>) -> Result<()> {
    let mut stmt = ctx.conn.prepare(
        "SELECT kind, item, value, changed_at FROM settings WHERE ?1 IS NULL OR kind = ?1 ORDER BY kind, item",
    )?;
    let settings = stmt
        .query_map(params![only.map(|kind| kind as i32)], |r| {
            Ok(Setting { kind: r.get(0)?, item: r.get(1)?, value: r.get(2)?, changed_at_ms: r.get(3)? })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for batch in settings.chunks(BATCH) {
        sync::queue_sync(ctx, DeviceSync { settings: batch.to_vec(), ..Default::default() })?;
    }
    Ok(())
}

impl Client {
    /// A device whose app was just updated, or that was just linked, asks
    /// the others once for the settings it hasn't heard of.
    pub(crate) fn ask_for_settings(&self) -> Result<()> {
        let (asked, untold) = {
            let conn = &self.lock()?.conn;
            (
                store::meta_get_bool(conn, meta_key::SETTINGS_ASKED, false)?,
                store::meta_get_bool(conn, meta_key::PROFILE_UNTOLD, false)?,
            )
        };
        if untold {
            self.with_tx(profile::tell_adopted)?;
        }
        if asked {
            return Ok(());
        }
        self.with_tx(|ctx| {
            if sync::device_group(ctx)?.is_none() {
                return Ok(());
            }
            store::meta_set_bool(ctx.conn, meta_key::SETTINGS_ASKED, true)?;
            sync::queue_sync(ctx, DeviceSync { wants_settings: true, ..Default::default() }).map(|_| ())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings (kind INTEGER, item BLOB, value BLOB, changed_at INTEGER, PRIMARY KEY (kind, item))",
        )
        .unwrap();
        conn
    }

    fn keyword(word: &str, on: bool, changed_at_ms: i64) -> Setting {
        let value = if on { vec![1] } else { Vec::new() };
        Setting { kind: Kind::Keyword.into(), item: word.into(), value, changed_at_ms }
    }

    /// Two devices that hear of the same changes in a different order.
    #[test]
    fn the_last_change_wins_in_any_order() {
        let changes = [
            keyword("vimu", true, 10),
            keyword("vimu", false, 30),
            keyword("vimu", true, 20),
            // In the same moment.
            keyword("design", true, 40),
            keyword("design", false, 40),
            // Of a kind from a newer app.
            Setting { kind: 99, item: vec![1], value: vec![7], changed_at_ms: 5 },
        ];
        let (one, other) = (device(), device());
        for change in &changes {
            keep(&one, change).unwrap();
        }
        for change in changes.iter().rev() {
            keep(&other, change).unwrap();
        }
        for conn in [&one, &other] {
            assert_eq!(items(conn, Kind::Keyword).unwrap(), [b"design".to_vec()]);
            assert!(get(conn, Kind::Keyword, b"vimu").unwrap().is_empty());
            let newer: Vec<u8> =
                conn.query_row("SELECT value FROM settings WHERE kind = 99", [], |r| r.get(0)).unwrap();
            assert_eq!(newer, [7]);
        }
    }
}
