//! Message types and the message-query modules.
//!
//! Positions stay contiguous within a chat. Reads live in `reads`, writes in
//! `writes` and position/renumbering operations in `positions`. This module must
//! not call a provider or build requests.

use serde_json::Value;

use crate::storage::{ChatId, Result, StorageError};

mod positions;
mod reads;
mod writes;

pub(crate) use writes::{copy_history, insert_message};

/// The database ID of a message.
pub type MessageId = i64;

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// The user.
    User,
    /// The assistant (or a provider error reply).
    Assistant,
}

impl Role {
    /// The value stored in the `role` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }

    /// Parse the `role` column.
    fn parse(value: &str) -> Result<Role> {
        match value {
            "user" => Ok(Role::User),
            "assistant" => Ok(Role::Assistant),
            other => Err(StorageError::InvalidValue {
                column: "role",
                value: other.to_string(),
            }),
        }
    }
}

/// How a message finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageStatus {
    /// The reply completed normally.
    Ok,
    /// The reply failed or is a provider error body.
    Error,
    /// The user stopped the reply.
    Stopped,
}

impl MessageStatus {
    /// The value stored in the `status` column.
    pub fn as_str(self) -> &'static str {
        match self {
            MessageStatus::Ok => "ok",
            MessageStatus::Error => "error",
            MessageStatus::Stopped => "stopped",
        }
    }

    /// Parse the `status` column.
    fn parse(value: &str) -> Result<MessageStatus> {
        match value {
            "ok" => Ok(MessageStatus::Ok),
            "error" => Ok(MessageStatus::Error),
            "stopped" => Ok(MessageStatus::Stopped),
            other => Err(StorageError::InvalidValue {
                column: "status",
                value: other.to_string(),
            }),
        }
    }
}

/// A message to insert. Fields that do not apply stay `None`.
#[derive(Debug, Clone)]
pub struct NewMessage {
    /// Who wrote the message.
    pub role: Role,
    /// Display text.
    pub content: String,
    /// Assistant only: the provider that produced it.
    pub provider: Option<String>,
    /// Assistant only: the model that produced it.
    pub model: Option<String>,
    /// Assistant only: provider-native content replayed verbatim.
    pub native: Option<Value>,
    /// Assistant only: visible reasoning text.
    pub thinking: Option<String>,
    /// How the message finished.
    pub status: MessageStatus,
    /// The provider's stop reason.
    pub stop_reason: Option<String>,
    /// Input tokens reported by the provider.
    pub input_tokens: Option<u32>,
    /// Output tokens reported by the provider.
    pub output_tokens: Option<u32>,
    /// Whether the text was edited by the user.
    pub edited: bool,
}

impl NewMessage {
    /// Start a user message.
    pub fn user(content: String) -> NewMessage {
        NewMessage {
            role: Role::User,
            content,
            provider: None,
            model: None,
            native: None,
            thinking: None,
            status: MessageStatus::Ok,
            stop_reason: None,
            input_tokens: None,
            output_tokens: None,
            edited: false,
        }
    }

    /// Start a successful assistant message from `provider` and `model`.
    pub fn assistant(content: String, provider: String, model: String) -> NewMessage {
        NewMessage {
            role: Role::Assistant,
            content,
            provider: Some(provider),
            model: Some(model),
            native: None,
            thinking: None,
            status: MessageStatus::Ok,
            stop_reason: None,
            input_tokens: None,
            output_tokens: None,
            edited: false,
        }
    }
}

/// A stored message, with the images attached to it.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Message {
    /// The database ID.
    pub id: MessageId,
    /// The chat this message belongs to.
    pub chat_id: ChatId,
    /// Zero-based position within the chat; positions are contiguous.
    pub position: i64,
    /// Who wrote the message.
    pub role: Role,
    /// Display text.
    pub content: String,
    /// Assistant only: the provider that produced it.
    pub provider: Option<String>,
    /// Assistant only: the model that produced it.
    pub model: Option<String>,
    /// Assistant only: provider-native content replayed verbatim.
    ///
    /// Kept out of exported JSON: it is provider-internal replay data and can
    /// contain signed reasoning the user did not write.
    #[serde(skip_serializing)]
    pub native: Option<Value>,
    /// Assistant only: visible reasoning text.
    pub thinking: Option<String>,
    /// How the message finished.
    pub status: MessageStatus,
    /// The provider's stop reason.
    pub stop_reason: Option<String>,
    /// Input tokens reported by the provider.
    pub input_tokens: Option<u32>,
    /// Output tokens reported by the provider.
    pub output_tokens: Option<u32>,
    /// Whether the text was edited by the user.
    pub edited: bool,
    /// Creation time in unix milliseconds.
    pub created_at: i64,
    /// Images attached to this message, ordered by ordinal.
    pub attachments: Vec<MessageAttachment>,
}

/// Image metadata safe to duplicate across messages.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Attachment {
    /// Lowercase hex SHA-256 of the file contents.
    pub sha256: String,
    /// Sniffed MIME type.
    pub mime: String,
    /// File extension without the dot.
    pub ext: String,
    /// File size in bytes.
    pub bytes: u32,
    /// Image width in pixels, when known.
    pub width: Option<u32>,
    /// Image height in pixels, when known.
    pub height: Option<u32>,
}

/// An image attached to one message.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MessageAttachment {
    /// SHA-256 of the file contents.
    pub sha256: String,
    /// The filename the user attached.
    pub filename: String,
    /// Position within the message, starting at zero.
    pub ordinal: u32,
    /// Sniffed MIME type.
    pub mime: String,
    /// File extension without the dot.
    pub ext: String,
    /// File size in bytes.
    pub bytes: u32,
    /// Image width in pixels, when known.
    pub width: Option<u32>,
    /// Image height in pixels, when known.
    pub height: Option<u32>,
}

#[cfg(test)]
pub(crate) mod test_support {
    use crate::storage::{ChatId, NewChat, Result, Store};

    pub(crate) fn new_chat(store: &mut Store, title: &str) -> Result<ChatId> {
        let new = NewChat {
            title: title.to_string(),
            ..NewChat::default()
        };
        store.create_chat(&new)
    }
}
