//! Telling whoever looks after the server about someone who breaks its terms.
//! The server can't read chats, so a report is a message like any other,
//! encrypted end to end, to the account the server names for it
//! (`ServerInfo::reports_to`): whom it's about, why, what the reporter adds,
//! and what the message in question said, if they send it along. Photos,
//! videos and files never go along.

use messenger_protocol::normalize_username;

use crate::{Client, Error, Result};

/// Why someone is reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportReason {
    Spam,
    Abuse,
    Sexual,
    Child,
    Violence,
    Other,
}

impl ReportReason {
    /// In the order the apps show them.
    pub const ALL: [Self; 6] = [Self::Spam, Self::Abuse, Self::Sexual, Self::Child, Self::Violence, Self::Other];

    /// As people read it, in the app and in the report.
    pub fn label(self) -> &'static str {
        match self {
            Self::Spam => "Spam or a scam",
            Self::Abuse => "Threats, bullying or hate",
            Self::Sexual => "Unwanted sexual content",
            Self::Child => "Harm to a child",
            Self::Violence => "Violence, terrorism or self-harm",
            Self::Other => "Something else",
        }
    }
}

impl Client {
    /// Reports `username`, with what the reporter adds in `note`. `message` is
    /// the chat and id of one of their messages, whose words go along. Returns
    /// the chat the report went to.
    pub fn report(
        &self,
        username: &str,
        reason: ReportReason,
        note: &str,
        message: Option<(&str, &str)>,
    ) -> Result<String> {
        let username = normalize_username(username).map_err(|e| Error::InvalidInput(e.to_string()))?;
        let mut text = format!("Report about {username}\nReason: {}", reason.label());
        if !note.trim().is_empty() {
            text += &format!("\n\n{}", note.trim());
        }
        if let Some((conversation_id, message_id)) = message {
            text += &self.quoted_for_report(&username, conversation_id, message_id)?;
        }
        let Some(to) = self.server_info()?.reports_to else {
            return Err(Error::InvalidInput("this server takes no reports".into()));
        };
        let chat = self.start_direct_chat(&to)?;
        self.send_text(&chat, &text, None)?;
        Ok(chat)
    }

    /// What one of their messages said and when, as the end of a report.
    fn quoted_for_report(&self, username: &str, conversation_id: &str, message_id: &str) -> Result<String> {
        let message = self
            .message(conversation_id, message_id)?
            .filter(|m| m.sender == username && !m.system)
            .ok_or_else(|| Error::InvalidInput("that isn't a message of theirs".into()))?;
        let when: String = self.lock()?.conn.query_row(
            "SELECT strftime('%Y-%m-%d %H:%M', ?1 / 1000, 'unixepoch')",
            [message.sent_at_ms],
            |r| r.get(0),
        )?;
        let mut out = format!("\n\nTheir message of {when} UTC:");
        if !message.attachments.is_empty() {
            out += "\n(with photos, videos or files, which don't go along)";
        }
        for line in message.text.lines() {
            out += &format!("\n> {line}");
        }
        Ok(out)
    }
}
