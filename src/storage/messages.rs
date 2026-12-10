//! Message queries: positions, truncation, renumbering and in-place edits.
//!
//! Positions stay contiguous within a chat. This module must not call a
//! provider or build requests.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Row, named_params, params};
use serde_json::Value;

use super::{ChatId, Result, StorageError, Store, now_millis};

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

impl Store {
    /// Append a message to the end of `chat_id` and return its ID.
    ///
    /// The chat is also marked as updated so it moves to the top of the list.
    pub fn append_message(&mut self, chat_id: ChatId, new: &NewMessage) -> Result<MessageId> {
        let native = match &new.native {
            Some(value) => Some(serde_json::to_string(value)?),
            None => None,
        };
        let now = now_millis();
        let chat_exists: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM chats WHERE id = ?1", [chat_id], |row| {
                row.get(0)
            })
            .optional()?;
        if chat_exists.is_none() {
            return Err(StorageError::UnknownChat { id: chat_id });
        }
        let tx = self.conn.transaction()?;
        let position: i64 = tx.query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM messages WHERE chat_id = ?1",
            [chat_id],
            |row| row.get(0),
        )?;
        tx.execute(
            "INSERT INTO messages
               (chat_id, position, role, content, provider, model, native, thinking,
                status, stop_reason, input_tokens, output_tokens, edited, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                chat_id,
                position,
                new.role.as_str(),
                new.content,
                new.provider,
                new.model,
                native,
                new.thinking,
                new.status.as_str(),
                new.stop_reason,
                new.input_tokens,
                new.output_tokens,
                new.edited,
                now
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "UPDATE chats SET updated_at = ?2 WHERE id = ?1",
            params![chat_id, now],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Load one message with its images, or `None` when it does not exist.
    ///
    /// A corrupt stored enum or JSON value returns an error rather than being
    /// skipped, so the caller does not silently lose a message.
    pub fn message(&self, id: MessageId) -> Result<Option<Message>> {
        let raw = self
            .conn
            .query_row(
                "SELECT id, chat_id, position, role, content, provider, model, native,
                        thinking, status, stop_reason, input_tokens, output_tokens,
                        edited, created_at
                 FROM messages WHERE id = ?1",
                [id],
                raw_message,
            )
            .optional()?;
        match raw {
            Some(raw) => {
                let mut message = raw.into_message()?;
                message.attachments = self.attachments_for_message(id)?;
                Ok(Some(message))
            }
            None => Ok(None),
        }
    }
    /// Load a chat's messages in position order, with their images.
    ///
    /// A corrupt stored enum or JSON value returns an error rather than being
    /// skipped, so the caller does not silently lose a message.
    pub fn messages(&self, chat_id: ChatId) -> Result<Vec<Message>> {
        let mut statement = self.conn.prepare(
            "SELECT id, chat_id, position, role, content, provider, model, native,
                    thinking, status, stop_reason, input_tokens, output_tokens,
                    edited, created_at
             FROM messages WHERE chat_id = ?1 ORDER BY position",
        )?;
        let rows = statement.query_map([chat_id], raw_message)?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row?.into_message()?);
        }
        let mut attachments = self.attachments_for_chat(chat_id)?;
        for message in &mut messages {
            if let Some(ordered) = attachments.remove(&message.id) {
                message.attachments = ordered;
            }
        }
        Ok(messages)
    }

    /// Count the messages after `position`, used by the rewind confirmation.
    pub fn count_after(&self, chat_id: ChatId, position: i64) -> Result<usize> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE chat_id = ?1 AND position > ?2",
            params![chat_id, position],
            |row| row.get(0),
        )?;
        usize::try_from(count).map_err(|_| StorageError::InvalidValue {
            column: "count",
            value: count.to_string(),
        })
    }

    /// Delete every message after `position` and return how many were removed.
    pub fn truncate_after(&mut self, chat_id: ChatId, position: i64) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let removed = tx.execute(
            "DELETE FROM messages WHERE chat_id = ?1 AND position > ?2",
            params![chat_id, position],
        )?;
        if removed > 0 {
            tx.execute(
                "UPDATE chats SET updated_at = ?2 WHERE id = ?1",
                params![chat_id, now_millis()],
            )?;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// Delete one message and renumber the messages after it.
    ///
    /// A chat whose stored positions are negative returns
    /// [`StorageError::NonContiguousPositions`] before the transaction opens, so
    /// nothing changes in the UI's live history.
    pub fn delete_message(&mut self, id: MessageId) -> Result<bool> {
        let found: Option<(ChatId, i64)> = self
            .conn
            .query_row(
                "SELECT chat_id, position FROM messages WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((chat_id, position)) = found else {
            return Ok(false);
        };
        let stats: (i64, Option<i64>) = self.conn.query_row(
            "SELECT COUNT(*), MAX(position) FROM messages WHERE chat_id = ?1",
            [chat_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let Some(maximum) = stats.1 else {
            return Ok(false);
        };
        let expected = match maximum.checked_add(1) {
            Some(expected) => expected,
            None => return Err(StorageError::NonContiguousPositions { chat_id }),
        };
        if maximum < 0 || stats.0 != expected {
            return Err(StorageError::NonContiguousPositions { chat_id });
        }
        let offset = expected;

        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM messages WHERE id = ?1", [id])?;
        // Move the following rows above the old maximum first, then shift them
        // back. A plain `position - 1` can collide with a row that has not
        // moved yet under `UNIQUE (chat_id, position)`.
        tx.execute(
            "UPDATE messages SET position = position + :offset
             WHERE chat_id = :chat_id AND position > :position",
            named_params! {
                ":chat_id": chat_id,
                ":position": position,
                ":offset": offset,
            },
        )?;
        tx.execute(
            "UPDATE messages SET position = position - :offset - 1
             WHERE chat_id = :chat_id AND position > :maximum",
            named_params! {
                ":chat_id": chat_id,
                ":maximum": maximum,
                ":offset": offset,
            },
        )?;
        tx.execute(
            "UPDATE chats SET updated_at = ?2 WHERE id = ?1",
            params![chat_id, now_millis()],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Replace an assistant message's text and mark it edited.
    ///
    /// The native content is cleared so the edited text is sent from now on
    /// (F8.3). Returns `false` for a missing message or a user message.
    pub fn edit_assistant(&mut self, id: MessageId, text: &str) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE messages SET content = ?2, edited = 1, native = NULL
             WHERE id = ?1 AND role = 'assistant'",
            params![id, text],
        )?;
        if changed > 0 {
            tx.execute(
                "UPDATE chats SET updated_at = ?2
                 WHERE id = (SELECT chat_id FROM messages WHERE id = ?1)",
                params![id, now_millis()],
            )?;
        }
        tx.commit()?;
        Ok(changed > 0)
    }

    /// Insert or update the metadata row for an attachment.
    pub fn record_attachment(&mut self, attachment: &Attachment) -> Result<()> {
        self.conn.execute(
            "INSERT INTO attachments (sha256, mime, ext, bytes, width, height)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(sha256) DO UPDATE SET
               mime = excluded.mime,
               ext = excluded.ext,
               bytes = excluded.bytes,
               width = excluded.width,
               height = excluded.height",
            params![
                attachment.sha256,
                attachment.mime,
                attachment.ext,
                attachment.bytes,
                attachment.width,
                attachment.height
            ],
        )?;
        Ok(())
    }

    /// Attach an already recorded image to a message at `ordinal`.
    ///
    /// The metadata row and, for a file-backed store, the attachment file must
    /// already exist. Returns a typed error for an unknown message, unknown
    /// attachment, missing file or an ordinal already used by that message.
    /// An in-memory store has no attachment directory, so it skips the
    /// file-existence check; only file-backed stores enforce it.
    ///
    /// The check is one `stat` on top of SQLite work. Callers must run this on
    /// the store's thread, not inside an async task.
    pub fn link_attachment(
        &mut self,
        message_id: MessageId,
        ordinal: u32,
        sha256: &str,
        filename: &str,
    ) -> Result<()> {
        let ext: Option<String> = self
            .conn
            .query_row(
                "SELECT ext FROM attachments WHERE sha256 = ?1",
                [sha256],
                |row| row.get(0),
            )
            .optional()?;
        let Some(ext) = ext else {
            return Err(StorageError::UnknownAttachment {
                sha256: sha256.to_string(),
            });
        };
        if let Some(path) = self.attachment_path(sha256, &ext)
            && !path.exists()
        {
            return Err(StorageError::MissingAttachmentFile {
                sha256: sha256.to_string(),
                path,
            });
        }

        let tx = self.conn.transaction()?;
        let message_exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM messages WHERE id = ?1",
                [message_id],
                |row| row.get(0),
            )
            .optional()?;
        if message_exists.is_none() {
            return Err(StorageError::UnknownMessage { id: message_id });
        }
        let ordinal_taken: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM message_attachments
                 WHERE message_id = ?1 AND ordinal = ?2",
                params![message_id, ordinal],
                |row| row.get(0),
            )
            .optional()?;
        if ordinal_taken.is_some() {
            return Err(StorageError::DuplicateOrdinal {
                message_id,
                ordinal,
            });
        }
        tx.execute(
            "INSERT INTO message_attachments (message_id, sha256, ordinal, filename)
             VALUES (?1, ?2, ?3, ?4)",
            params![message_id, sha256, ordinal, filename],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Attachments for one message, in ordinal order.
    fn attachments_for_message(&self, message_id: MessageId) -> Result<Vec<MessageAttachment>> {
        let mut statement = self.conn.prepare(
            "SELECT link.sha256, link.filename, link.ordinal, a.mime, a.ext,
                    a.bytes, a.width, a.height
             FROM message_attachments link
             JOIN attachments a ON a.sha256 = link.sha256
             WHERE link.message_id = ?1
             ORDER BY link.ordinal",
        )?;
        let rows = statement.query_map([message_id], |row| attachment_from_row(row, 0))?;
        let mut attachments = Vec::new();
        for row in rows {
            attachments.push(row?);
        }
        Ok(attachments)
    }

    /// All attachments in a chat, grouped by message ID.
    fn attachments_for_chat(
        &self,
        chat_id: ChatId,
    ) -> Result<HashMap<MessageId, Vec<MessageAttachment>>> {
        let mut statement = self.conn.prepare(
            "SELECT link.message_id, link.sha256, link.filename, link.ordinal,
                    a.mime, a.ext, a.bytes, a.width, a.height
             FROM message_attachments link
             JOIN attachments a ON a.sha256 = link.sha256
             JOIN messages m ON m.id = link.message_id
             WHERE m.chat_id = ?1
             ORDER BY link.message_id, link.ordinal",
        )?;
        let rows = statement.query_map([chat_id], |row| {
            Ok((row.get::<_, MessageId>(0)?, attachment_from_row(row, 1)?))
        })?;
        let mut grouped: HashMap<MessageId, Vec<MessageAttachment>> = HashMap::new();
        for row in rows {
            let (message_id, attachment) = row?;
            grouped.entry(message_id).or_default().push(attachment);
        }
        Ok(grouped)
    }
}

/// The raw columns of a message row, before enum and JSON fields are parsed.
struct RawMessage {
    id: MessageId,
    chat_id: ChatId,
    position: i64,
    role: String,
    content: String,
    provider: Option<String>,
    model: Option<String>,
    native: Option<String>,
    thinking: Option<String>,
    status: String,
    stop_reason: Option<String>,
    input_tokens: Option<u32>,
    output_tokens: Option<u32>,
    edited: bool,
    created_at: i64,
}

/// Read one message row.
fn raw_message(row: &Row<'_>) -> rusqlite::Result<RawMessage> {
    Ok(RawMessage {
        id: row.get(0)?,
        chat_id: row.get(1)?,
        position: row.get(2)?,
        role: row.get(3)?,
        content: row.get(4)?,
        provider: row.get(5)?,
        model: row.get(6)?,
        native: row.get(7)?,
        thinking: row.get(8)?,
        status: row.get(9)?,
        stop_reason: row.get(10)?,
        input_tokens: row.get(11)?,
        output_tokens: row.get(12)?,
        edited: row.get(13)?,
        created_at: row.get(14)?,
    })
}

impl RawMessage {
    /// Parse enum and JSON columns into a [`Message`].
    fn into_message(self) -> Result<Message> {
        let native = match self.native {
            Some(text) => Some(serde_json::from_str(&text)?),
            None => None,
        };
        Ok(Message {
            id: self.id,
            chat_id: self.chat_id,
            position: self.position,
            role: Role::parse(&self.role)?,
            content: self.content,
            provider: self.provider,
            model: self.model,
            native,
            thinking: self.thinking,
            status: MessageStatus::parse(&self.status)?,
            stop_reason: self.stop_reason,
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            edited: self.edited,
            created_at: self.created_at,
            attachments: Vec::new(),
        })
    }
}

/// Read the attachment columns starting at `offset`.
fn attachment_from_row(row: &Row<'_>, offset: usize) -> rusqlite::Result<MessageAttachment> {
    Ok(MessageAttachment {
        sha256: row.get(offset)?,
        filename: row.get(offset + 1)?,
        ordinal: row.get(offset + 2)?,
        mime: row.get(offset + 3)?,
        ext: row.get(offset + 4)?,
        bytes: row.get(offset + 5)?,
        width: row.get(offset + 6)?,
        height: row.get(offset + 7)?,
    })
}

/// Copy every message and attachment link from `from` into `to`.
///
/// The caller owns the transaction and must have inserted the destination chat.
pub(super) fn copy_history(tx: &rusqlite::Transaction<'_>, from: ChatId, to: ChatId) -> Result<()> {
    let (count, maximum): (i64, Option<i64>) = tx.query_row(
        "SELECT COUNT(*), MAX(position) FROM messages WHERE chat_id = ?1",
        [from],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let expected = match maximum {
        Some(maximum) if maximum >= 0 => maximum + 1,
        _ => 0,
    };
    if count != expected {
        return Err(StorageError::NonContiguousPositions { chat_id: from });
    }
    tx.execute(
        "INSERT INTO messages
           (chat_id, position, role, content, provider, model, native, thinking,
            status, stop_reason, input_tokens, output_tokens, edited, created_at)
         SELECT ?2, position, role, content, provider, model, native, thinking,
                status, stop_reason, input_tokens, output_tokens, edited, created_at
         FROM messages WHERE chat_id = ?1 ORDER BY position",
        params![from, to],
    )?;
    // Positions are unique within a chat (`UNIQUE (chat_id, position)`), so a
    // copied message's position identifies the original message's attachments.
    tx.execute(
        "INSERT INTO message_attachments (message_id, sha256, ordinal, filename)
         SELECT copied.id, link.sha256, link.ordinal, link.filename
         FROM messages original
         JOIN message_attachments link ON link.message_id = original.id
         JOIN messages copied ON copied.chat_id = ?2 AND copied.position = original.position
         WHERE original.chat_id = ?1",
        params![from, to],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::storage::NewChat;

    fn new_chat(store: &mut Store, title: &str) -> Result<ChatId> {
        let new = NewChat {
            title: title.to_string(),
            ..NewChat::default()
        };
        store.create_chat(&new)
    }

    #[test]
    fn positions_stay_contiguous_after_truncate_and_delete() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Positions")?;
        for text in ["one", "two", "three"] {
            store.append_message(chat, &NewMessage::user(text.to_string()))?;
        }
        let messages = store.messages(chat)?;
        assert_eq!(
            messages.iter().map(|m| m.position).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );

        assert_eq!(store.count_after(chat, 0)?, 2);
        assert_eq!(store.truncate_after(chat, 0)?, 2);
        assert_eq!(store.truncate_after(chat, 0)?, 0);
        store.append_message(chat, &NewMessage::user("new".to_string()))?;
        let messages = store.messages(chat)?;
        assert_eq!(
            messages.iter().map(|m| m.position).collect::<Vec<_>>(),
            vec![0, 1]
        );

        assert!(store.delete_message(messages[0].id)?);
        assert!(!store.delete_message(messages[0].id)?);
        let messages = store.messages(chat)?;
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].position, 0);
        assert_eq!(messages[0].content, "new");
        Ok(())
    }

    #[test]
    fn deleting_a_middle_message_renumbers_without_collisions() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Middle")?;
        for text in ["a", "b", "c", "d"] {
            store.append_message(chat, &NewMessage::user(text.to_string()))?;
        }
        let messages = store.messages(chat)?;
        assert!(store.delete_message(messages[1].id)?);

        let messages = store.messages(chat)?;
        assert_eq!(
            messages
                .iter()
                .map(|m| m.content.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "c", "d"]
        );
        assert_eq!(
            messages.iter().map(|m| m.position).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        Ok(())
    }

    #[test]
    fn deleting_from_negative_positions_is_refused() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Negative")?;
        for text in ["a", "b", "c"] {
            store.append_message(chat, &NewMessage::user(text.to_string()))?;
        }
        store.conn.execute(
            "UPDATE messages SET position = position - 3 WHERE chat_id = ?1",
            [chat],
        )?;

        let messages = store.messages(chat)?;
        let error = match store.delete_message(messages[1].id) {
            Ok(_) => panic!("negative positions should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::NonContiguousPositions { chat_id } if chat_id == chat),
            "unexpected error: {error}"
        );
        assert_eq!(store.messages(chat)?.len(), 3);
        Ok(())
    }

    #[test]
    fn deleting_from_gapped_history_is_refused() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Gapped")?;
        for text in ["a", "b", "c"] {
            store.append_message(chat, &NewMessage::user(text.to_string()))?;
        }
        store.conn.execute(
            "UPDATE messages SET position = 5 WHERE chat_id = ?1 AND position = 1",
            [chat],
        )?;

        let messages = store.messages(chat)?;
        let error = match store.delete_message(messages[0].id) {
            Ok(_) => panic!("a gapped history should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::NonContiguousPositions { chat_id } if chat_id == chat),
            "unexpected error: {error}"
        );
        assert_eq!(store.messages(chat)?.len(), 3);
        Ok(())
    }

    #[test]
    fn duplicating_gapped_history_is_refused() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Gapped")?;
        for text in ["a", "b", "c"] {
            store.append_message(chat, &NewMessage::user(text.to_string()))?;
        }
        store.conn.execute(
            "UPDATE messages SET position = 5 WHERE chat_id = ?1 AND position = 1",
            [chat],
        )?;

        let error = match store.duplicate_chat(chat, true) {
            Ok(_) => panic!("a gapped history should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::NonContiguousPositions { chat_id } if chat_id == chat),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn edit_assistant_marks_edited_and_clears_native() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Edits")?;
        let mut assistant = NewMessage::assistant(
            "original".to_string(),
            "anthropic".to_string(),
            "claude-opus-5-5".to_string(),
        );
        assistant.native = Some(json!({"content": [{"type": "text", "text": "original"}]}));
        assistant.input_tokens = Some(12);
        assistant.output_tokens = Some(34);
        assistant.stop_reason = Some("end_turn".to_string());
        let id = store.append_message(chat, &assistant)?;

        assert!(store.edit_assistant(id, "rewritten")?);
        let message = match store.message(id)? {
            Some(message) => message,
            None => panic!("the message should exist"),
        };
        assert_eq!(message.content, "rewritten");
        assert!(message.edited);
        assert!(message.native.is_none());
        assert_eq!(message.input_tokens, Some(12));
        assert_eq!(message.output_tokens, Some(34));
        assert_eq!(message.stop_reason.as_deref(), Some("end_turn"));

        let user = store.append_message(chat, &NewMessage::user("hi".to_string()))?;
        assert!(!store.edit_assistant(user, "nope")?);
        assert!(!store.edit_assistant(999, "nope")?);
        Ok(())
    }

    #[test]
    fn an_unknown_stored_status_is_reported() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Corrupt")?;
        let message = store.append_message(chat, &NewMessage::user("hi".to_string()))?;
        store.conn.execute(
            "UPDATE messages SET status = 'mystery' WHERE id = ?1",
            [message],
        )?;

        let error = match store.messages(chat) {
            Ok(_) => panic!("an unknown status should be reported"),
            Err(error) => error,
        };
        assert!(
            matches!(
                error,
                StorageError::InvalidValue {
                    column: "status",
                    ..
                }
            ),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn append_to_a_missing_chat_is_a_typed_error() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let error = match store.append_message(999, &NewMessage::user("hi".to_string())) {
            Ok(_) => panic!("a missing chat should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::UnknownChat { id: 999 }),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn linking_images_reports_unknown_and_duplicate_rows() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Links")?;
        let message = store.append_message(chat, &NewMessage::user("hi".to_string()))?;
        let sha256 = "a".repeat(64);

        let error = match store.link_attachment(message, 0, &sha256, "missing.png") {
            Ok(_) => panic!("an unrecorded attachment should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::UnknownAttachment { .. }),
            "unexpected error: {error}"
        );

        store.record_attachment(&Attachment {
            sha256: sha256.clone(),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 1,
            width: None,
            height: None,
        })?;
        store.link_attachment(message, 0, &sha256, "first.png")?;
        let error = match store.link_attachment(message, 0, &sha256, "again.png") {
            Ok(_) => panic!("a duplicate ordinal should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(
                error,
                StorageError::DuplicateOrdinal {
                    message_id,
                    ordinal: 0
                } if message_id == message
            ),
            "unexpected error: {error}"
        );

        let error = match store.link_attachment(999, 1, &sha256, "orphan.png") {
            Ok(_) => panic!("a missing message should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::UnknownMessage { id: 999 }),
            "unexpected error: {error}"
        );

        // Deleting the metadata row cascades the link, so vacuum can always
        // remove an unreferenced attachment row.
        store
            .conn
            .execute("DELETE FROM attachments WHERE sha256 = ?1", [&sha256])?;
        let loaded = match store.message(message)? {
            Some(message) => message,
            None => panic!("the message should exist"),
        };
        assert!(loaded.attachments.is_empty());
        Ok(())
    }

    #[test]
    fn linking_a_missing_file_is_a_typed_error() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut store = Store::open(&temp.path().join("chats.db"))?;
        let chat = new_chat(&mut store, "Files")?;
        let message = store.append_message(chat, &NewMessage::user("hi".to_string()))?;
        let sha256 = "a".repeat(64);
        store.record_attachment(&Attachment {
            sha256: sha256.clone(),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 1,
            width: None,
            height: None,
        })?;
        let error = match store.link_attachment(message, 0, &sha256, "gone.png") {
            Ok(_) => panic!("a missing file should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::MissingAttachmentFile { .. }),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn messages_return_attachments_in_ordinal_order() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Images")?;
        let message = store.append_message(chat, &NewMessage::user("look".to_string()))?;
        for (sha, ext) in [("e".repeat(64), "png"), ("f".repeat(64), "jpg")] {
            store.record_attachment(&Attachment {
                sha256: sha,
                mime: format!("image/{ext}"),
                ext: ext.to_string(),
                bytes: 10,
                width: Some(3),
                height: Some(4),
            })?;
        }
        store.link_attachment(message, 1, &"f".repeat(64), "second.jpg")?;
        store.link_attachment(message, 0, &"e".repeat(64), "first.png")?;

        let loaded = match store.message(message)? {
            Some(message) => message,
            None => panic!("the message should exist"),
        };
        assert_eq!(loaded.attachments.len(), 2);
        assert_eq!(loaded.attachments[0].filename, "first.png");
        assert_eq!(loaded.attachments[0].width, Some(3));
        assert_eq!(loaded.attachments[1].filename, "second.jpg");
        Ok(())
    }
}
