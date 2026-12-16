//! Message reads: loading messages and their attached images.
//! Read-only; writes and renumbering live elsewhere.

use std::collections::HashMap;

use rusqlite::{OptionalExtension, Row};

use super::{Message, MessageAttachment, MessageId, MessageStatus, Role};
use crate::storage::{ChatId, Result, Store};

impl Store {
    /// A corrupt stored enum or JSON value returns an error rather than being
    /// skipped, so the caller does not silently lose a message.
    pub fn message(&self, id: MessageId) -> Result<Option<Message>> {
        let raw = self
            .conn
            .query_row(
                "SELECT m.id, m.chat_id, m.position, m.role, m.content, m.provider,
                        m.model, m.native, m.thinking, m.status, m.stop_reason,
                        m.input_tokens, m.cached_tokens, m.cache_write_tokens,
                        m.cache_write_1h_tokens, m.output_tokens, m.reasoning_tokens,
                        m.cost_usd, m.edited, m.created_at,
                        (SELECT started_at FROM exchanges WHERE message_id = m.id
                         ORDER BY id DESC LIMIT 1),
                        (SELECT finished_at FROM exchanges WHERE message_id = m.id
                         ORDER BY id DESC LIMIT 1),
                        (SELECT first_token_at FROM exchanges WHERE message_id = m.id
                         ORDER BY id DESC LIMIT 1)
                 FROM messages m WHERE m.id = ?1",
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
    /// In position order. A corrupt stored enum or JSON value returns an error rather
    /// than being skipped, so the caller does not silently lose a message.
    pub fn messages(&self, chat_id: ChatId) -> Result<Vec<Message>> {
        let mut statement = self.conn.prepare(
            "SELECT m.id, m.chat_id, m.position, m.role, m.content, m.provider,
                    m.model, m.native, m.thinking, m.status, m.stop_reason,
                    m.input_tokens, m.cached_tokens, m.cache_write_tokens,
                    m.cache_write_1h_tokens, m.output_tokens, m.reasoning_tokens,
                    m.cost_usd, m.edited, m.created_at,
                    (SELECT started_at FROM exchanges WHERE message_id = m.id
                     ORDER BY id DESC LIMIT 1),
                    (SELECT finished_at FROM exchanges WHERE message_id = m.id
                     ORDER BY id DESC LIMIT 1),
                    (SELECT first_token_at FROM exchanges WHERE message_id = m.id
                     ORDER BY id DESC LIMIT 1)
             FROM messages m WHERE m.chat_id = ?1 ORDER BY m.position",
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

    /// In ordinal order.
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
    cached_tokens: Option<u32>,
    cache_write_tokens: Option<u32>,
    cache_write_1h_tokens: Option<u32>,
    output_tokens: Option<u32>,
    reasoning_tokens: Option<u32>,
    cost_usd: Option<f64>,
    edited: bool,
    created_at: i64,
    started_at: Option<i64>,
    finished_at: Option<i64>,
    first_token_at: Option<i64>,
}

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
        cached_tokens: row.get(12)?,
        cache_write_tokens: row.get(13)?,
        cache_write_1h_tokens: row.get(14)?,
        output_tokens: row.get(15)?,
        reasoning_tokens: row.get(16)?,
        cost_usd: row.get(17)?,
        edited: row.get(18)?,
        created_at: row.get(19)?,
        started_at: row.get(20)?,
        finished_at: row.get(21)?,
        first_token_at: row.get(22)?,
    })
}

impl RawMessage {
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
            cached_tokens: self.cached_tokens,
            cache_write_tokens: self.cache_write_tokens,
            cache_write_1h_tokens: self.cache_write_1h_tokens,
            output_tokens: self.output_tokens,
            reasoning_tokens: self.reasoning_tokens,
            cost_usd: self.cost_usd,
            edited: self.edited,
            created_at: self.created_at,
            started_at: self.started_at,
            finished_at: self.finished_at,
            first_token_at: self.first_token_at,
            attachments: Vec::new(),
        })
    }
}

/// Reads columns starting at `offset`.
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

#[cfg(test)]
mod tests {
    use crate::storage::messages::test_support::new_chat;
    use crate::storage::{Attachment, NewMessage, StorageError};

    use super::*;

    #[test]
    fn an_unknown_stored_status_is_reported() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Corrupt")?;
        let message = store.append_message(chat, &NewMessage::user("hi".to_string()), &[])?;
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
    fn messages_return_attachments_in_ordinal_order() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Images")?;
        let message = store.append_message(chat, &NewMessage::user("look".to_string()), &[])?;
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
