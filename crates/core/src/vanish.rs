//! Vanish mode, as on Instagram: in a 1:1 chat either person turns it on,
//! and messages sent while it's on go once they've been seen: each side
//! deletes them when it closes the chat, and both delete all of them when
//! it's turned off. Screenshots taken in vanish mode are announced.

use messenger_protocol::{
    v1::{content::Body, Content, Screenshot, VanishMode},
    CONTENT_ID_LEN,
};

use crate::{
    client::{queue_content, Client, Ctx},
    engine::system_message,
    keys,
    store::{self, conversation_kind, ConversationRow},
    Error, Result,
};

/// Says in a 1:1 chat once more whether it's in vanish mode, for a device that
/// can't have heard. Where it's so already, nothing happens.
pub(crate) fn say_again(ctx: &Ctx<'_>, conv: &ConversationRow) -> Result<()> {
    let on = store::is_vanish(ctx.conn, &conv.id)?;
    let content = Content {
        id: keys::random_bytes::<CONTENT_ID_LEN>()?.to_vec(),
        sent_at_ms: store::now_ms() as u64,
        body: Some(Body::VanishMode(VanishMode { on })),
    };
    queue_content(ctx, conv, &content, false).map(|_| ())
}

impl Client {
    /// Turns vanish mode on or off in a 1:1 chat, for both people.
    pub fn set_vanish_mode(&self, conversation_id: &str, on: bool) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        {
            let state = self.lock()?;
            let conv = store::conversation(&state.conn, &id)?.ok_or(Error::ConversationNotFound)?;
            if conv.kind != conversation_kind::DIRECT {
                return Err(Error::InvalidInput("vanish mode is for 1:1 chats".into()));
            }
            if store::is_vanish(&state.conn, &id)? == on {
                return Ok(());
            }
        }
        let mut files = Vec::new();
        self.send_control(conversation_id, Body::VanishMode(VanishMode { on }), |ctx, conv| {
            store::set_vanish(ctx.conn, &conv.id, on)?;
            if !on {
                files = store::delete_vanished(ctx.conn, &conv.id, false)?;
            }
            let verb = if on { "turned on" } else { "turned off" };
            system_message(ctx, &conv.id, None, &format!("You {verb} vanish mode"), None)?;
            store::touch_conversation(ctx.conn, &conv.id, 0)
        })?;
        crate::media::remove_files(&files);
        Ok(())
    }

    /// The app closed the chat: messages sent in vanish mode that have been
    /// seen go (everything that came in, and ours once the other person has
    /// read them).
    pub fn close_conversation(&self, conversation_id: &str) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        let files = self.with_tx(|ctx| store::delete_vanished(ctx.conn, &id, true))?;
        crate::media::remove_files(&files);
        Ok(())
    }

    /// Tells the other person we took a screenshot, if the chat is in vanish
    /// mode. Does nothing otherwise.
    pub fn report_screenshot(&self, conversation_id: &str) -> Result<()> {
        let id = self.chat_id(conversation_id)?;
        if !store::is_vanish(&self.lock()?.conn, &id)? {
            return Ok(());
        }
        self.send_control(conversation_id, Body::Screenshot(Screenshot {}), |ctx, conv| {
            system_message(ctx, &conv.id, None, "You took a screenshot", None)?;
            store::touch_conversation(ctx.conn, &conv.id, 0)
        })
    }
}
