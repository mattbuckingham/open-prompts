//! Message types and the message-query modules.
//! Positions stay contiguous within a chat; never calls a provider or builds requests.

use serde_json::Value;

use crate::storage::{ChatId, Result, StorageError};

mod positions;
mod reads;
mod writes;

pub(crate) use writes::{copy_history, insert_message};

pub type MessageId = i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    /// The assistant, or a provider error reply.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageStatus {
    Ok,
    /// Failed, or a provider error body.
    Error,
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

#[derive(Debug, Clone)]
pub struct NewMessage {
    pub role: Role,
    pub content: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub native: Option<Value>,
    pub thinking: Option<String>,
    pub status: MessageStatus,
    pub stop_reason: Option<String>,
    pub input_tokens: Option<u32>,
    pub cached_tokens: Option<u32>,
    pub cache_write_tokens: Option<u32>,
    pub cache_write_1h_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub reasoning_tokens: Option<u32>,
    pub cost_usd: Option<f64>,
    pub edited: bool,
}

impl NewMessage {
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
            cached_tokens: None,
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens: None,
            reasoning_tokens: None,
            cost_usd: None,
            edited: false,
        }
    }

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
            cached_tokens: None,
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens: None,
            reasoning_tokens: None,
            cost_usd: None,
            edited: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Message {
    pub id: MessageId,
    pub chat_id: ChatId,
    /// Zero-based; positions are contiguous.
    pub position: i64,
    pub role: Role,
    pub content: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    /// Kept out of exported JSON: it is provider-internal replay data and can
    /// contain signed reasoning the user did not write.
    #[serde(skip_serializing)]
    pub native: Option<Value>,
    pub thinking: Option<String>,
    pub status: MessageStatus,
    pub stop_reason: Option<String>,
    pub input_tokens: Option<u32>,
    pub cached_tokens: Option<u32>,
    pub cache_write_tokens: Option<u32>,
    pub cache_write_1h_tokens: Option<u32>,
    pub output_tokens: Option<u32>,
    pub reasoning_tokens: Option<u32>,
    pub cost_usd: Option<f64>,
    pub edited: bool,
    /// Unix milliseconds.
    pub created_at: i64,
    /// Timing of the exchange that produced this reply, when it has one.
    #[serde(skip_serializing)]
    pub started_at: Option<i64>,
    #[serde(skip_serializing)]
    pub finished_at: Option<i64>,
    #[serde(skip_serializing)]
    pub first_token_at: Option<i64>,
    /// Ordered by ordinal.
    pub attachments: Vec<MessageAttachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Attachment {
    /// Lowercase hex SHA-256 of the contents.
    pub sha256: String,
    pub mime: String,
    /// Without the dot.
    pub ext: String,
    /// In bytes.
    pub bytes: u32,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MessageAttachment {
    pub sha256: String,
    pub filename: String,
    /// Zero-based.
    pub ordinal: u32,
    pub mime: String,
    /// Without the dot.
    pub ext: String,
    /// In bytes.
    pub bytes: u32,
    pub width: Option<u32>,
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
