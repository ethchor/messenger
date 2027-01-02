//! Drafts: what was being written when a chat, or a thread, was left. They stay
//! on this device until they're sent, and a chat in vanish mode has none.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};

use crate::{
    client::{parse_id, Client},
    store,
    views::{quoted, ReplyPreview},
    Error, Result,
};

/// Something typed and not sent yet.
#[derive(Debug, Clone)]
pub struct Draft {
    pub text: String,
    /// The message it answers.
    pub reply_to: Option<ReplyPreview>,
}

/// A draft of a chat that isn't in vanish mode.
const DRAFT: &str = "SELECT text, reply_to FROM drafts d WHERE conversation_id = ?1 AND thread = ?2 \
     AND NOT EXISTS (SELECT 1 FROM vanish_mode v WHERE v.conversation_id = d.conversation_id)";

fn read(conn: &Connection, conversation_id: &[u8], thread: &[u8]) -> Result<Option<(String, Option<Vec<u8>>)>> {
    Ok(conn
        .prepare_cached(DRAFT)?
        .query_row(params![conversation_id, thread], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

/// What was being written in the chats themselves, for the list.
pub(crate) fn in_list(conn: &Connection) -> Result<HashMap<Vec<u8>, String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT conversation_id, text FROM drafts WHERE thread = x'' \
         AND conversation_id NOT IN (SELECT conversation_id FROM vanish_mode)",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A message is on its way, or put aside for later: if it's what the draft
/// said, that's done with. In the same transaction, so an app that's stopped
/// right after can't offer it again.
pub(crate) fn sent(conn: &Connection, conversation_id: &[u8], thread: Option<&[u8]>, text: &str) -> Result<()> {
    let thread = thread.unwrap_or_default();
    if read(conn, conversation_id, thread)?.is_some_and(|(draft, _)| draft.trim_end() == text) {
        forget(conn, conversation_id, thread)?;
    }
    Ok(())
}

fn forget(conn: &Connection, conversation_id: &[u8], thread: &[u8]) -> Result<()> {
    conn.execute("DELETE FROM drafts WHERE conversation_id = ?1 AND thread = ?2", params![conversation_id, thread])?;
    Ok(())
}

/// Which draft: the chat's own, or the one of the thread `message` is in.
fn thread_of(conn: &Connection, conversation_id: &[u8], message: Option<&str>) -> Result<Vec<u8>> {
    let Some(message) = message.map(parse_id).transpose()? else { return Ok(Vec::new()) };
    Ok(store::thread_root_of(conn, conversation_id, &message)?.unwrap_or(message))
}

impl Client {
    /// What was being written in a chat, or in the thread under `thread`.
    pub fn draft(&self, conversation_id: &str, thread: Option<&str>) -> Result<Option<Draft>> {
        let id = self.chat_id(conversation_id)?;
        let state = self.lock()?;
        let thread = thread_of(&state.conn, &id, thread)?;
        let Some((text, reply_to)) = read(&state.conn, &id, &thread)? else { return Ok(None) };
        let reply_to = match reply_to {
            // Gone since: it answers nothing then.
            Some(message) if !store::has_message(&state.conn, &id, &message)? => None,
            Some(message) => Some(quoted(&state.conn, &id, &message)?),
            None => None,
        };
        Ok(Some(Draft { text, reply_to }))
    }

    /// Keeps what's being written in a chat, or in the thread under `thread`,
    /// in place of what was there. Nothing but spaces is no draft. Sending it
    /// clears it.
    pub fn set_draft(
        &self,
        conversation_id: &str,
        thread: Option<&str>,
        text: &str,
        reply_to: Option<&str>,
    ) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        let reply_to = reply_to.map(parse_id).transpose()?;
        let state = self.lock()?;
        let conn = &state.conn;
        store::conversation(conn, &id)?.ok_or(Error::ConversationNotFound)?;
        let thread = thread_of(conn, &id, thread)?;
        if text.trim().is_empty() || store::is_vanish(conn, &id)? {
            return forget(conn, &id, &thread);
        }
        conn.prepare_cached(
            "INSERT INTO drafts (conversation_id, thread, text, reply_to) VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (conversation_id, thread) DO UPDATE SET text = excluded.text, reply_to = excluded.reply_to",
        )?
        .execute(params![id, thread, text, reply_to])?;
        Ok(())
    }
}
