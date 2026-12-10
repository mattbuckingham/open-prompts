//! Message writes: appending, editing, attachments and history copying.
//!
//! Every write keeps positions contiguous. This module must not read provider
//! JSON or render anything.

use rusqlite::{Connection, OptionalExtension, params};

use super::{Attachment, MessageId, NewMessage};
use crate::storage::{ChatId, Result, StorageError, Store, now_millis};

/// Insert one message at the end of its chat, updating the chat's timestamp.
///
/// The caller owns the transaction so a message and its exchange can be written
/// together.
pub(crate) fn insert_message(
    conn: &Connection,
    chat_id: ChatId,
    new: &NewMessage,
) -> Result<MessageId> {
    let native = match &new.native {
        Some(value) => Some(serde_json::to_string(value)?),
        None => None,
    };
    let now = now_millis();
    let position: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), -1) + 1 FROM messages WHERE chat_id = ?1",
        [chat_id],
        |row| row.get(0),
    )?;
    conn.execute(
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
    let id = conn.last_insert_rowid();
    conn.execute(
        "UPDATE chats SET updated_at = ?2 WHERE id = ?1",
        params![chat_id, now],
    )?;
    Ok(id)
}

impl Store {
    /// Refuse a write to a chat that does not exist.
    fn ensure_chat_exists(&self, chat_id: ChatId) -> Result<()> {
        let exists: Option<i64> = self
            .conn
            .query_row("SELECT 1 FROM chats WHERE id = ?1", [chat_id], |row| {
                row.get(0)
            })
            .optional()?;
        match exists {
            Some(_) => Ok(()),
            None => Err(StorageError::UnknownChat { id: chat_id }),
        }
    }

    /// Append a message to the end of `chat_id` and return its ID.
    ///
    /// The chat is also marked as updated so it moves to the top of the list.
    pub fn append_message(&mut self, chat_id: ChatId, new: &NewMessage) -> Result<MessageId> {
        self.ensure_chat_exists(chat_id)?;
        let tx = self.conn.transaction()?;
        let id = insert_message(&tx, chat_id, new)?;
        tx.commit()?;
        Ok(id)
    }

    /// Append a message and link its images in one transaction.
    ///
    /// The attachment files must already be in the store. A missing file is
    /// reported before anything is written, so a failed link never leaves a
    /// message without the images it was meant to carry.
    pub fn append_message_with_attachments(
        &mut self,
        chat_id: ChatId,
        new: &NewMessage,
        attachments: &[(Attachment, String)],
    ) -> Result<MessageId> {
        self.ensure_chat_exists(chat_id)?;
        self.ensure_attachment_files(attachments)?;

        let tx = self.conn.transaction()?;
        let id = insert_message(&tx, chat_id, new)?;
        link_attachments(&tx, id, attachments)?;
        tx.commit()?;
        Ok(id)
    }

    /// Refuse attachments whose stored file is missing.
    ///
    /// Shared by the append and rewind paths so both check the same things
    /// before opening a write transaction.
    pub(super) fn ensure_attachment_files(
        &self,
        attachments: &[(Attachment, String)],
    ) -> Result<()> {
        for (attachment, _) in attachments {
            if let Some(path) = self.attachment_path(&attachment.sha256, &attachment.ext)
                && !path.exists()
            {
                return Err(StorageError::MissingAttachmentFile {
                    sha256: attachment.sha256.clone(),
                    path,
                });
            }
        }
        Ok(())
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
        record_attachment_row(&self.conn, attachment)
    }

    /// The extension recorded for an attachment, or a typed error when it is unknown.
    fn attachment_ext(&self, sha256: &str) -> Result<String> {
        let ext: Option<String> = self
            .conn
            .query_row(
                "SELECT ext FROM attachments WHERE sha256 = ?1",
                [sha256],
                |row| row.get(0),
            )
            .optional()?;
        match ext {
            Some(ext) => Ok(ext),
            None => Err(StorageError::UnknownAttachment {
                sha256: sha256.to_string(),
            }),
        }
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
        let ext = self.attachment_ext(sha256)?;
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
}

/// Insert each attachment row and link it to `message_id` at its ordinal.
pub(super) fn link_attachments(
    conn: &Connection,
    message_id: MessageId,
    attachments: &[(Attachment, String)],
) -> Result<()> {
    for (index, (attachment, filename)) in attachments.iter().enumerate() {
        let ordinal = u32::try_from(index).map_err(|_| StorageError::InvalidValue {
            column: "ordinal",
            value: index.to_string(),
        })?;
        record_attachment_row(conn, attachment)?;
        conn.execute(
            "INSERT INTO message_attachments (message_id, sha256, ordinal, filename)
             VALUES (?1, ?2, ?3, ?4)",
            params![message_id, attachment.sha256, ordinal, filename],
        )?;
    }
    Ok(())
}

/// Insert or update one attachment's metadata row.
pub(super) fn record_attachment_row(conn: &Connection, attachment: &Attachment) -> Result<()> {
    conn.execute(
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

/// Copy every message and attachment link from `from` into `to`.
///
/// The caller owns the transaction and must have inserted the destination chat.
pub(crate) fn copy_history(tx: &rusqlite::Transaction<'_>, from: ChatId, to: ChatId) -> Result<()> {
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

    use crate::storage::messages::test_support::new_chat;

    use super::*;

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
    fn a_missing_attachment_file_blocks_the_whole_append() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut store = Store::open(&temp.path().join("chats.db"))?;
        let chat = new_chat(&mut store, "Missing image")?;
        let attachment = Attachment {
            sha256: "a".repeat(64),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 1,
            width: None,
            height: None,
        };

        let error = match store.append_message_with_attachments(
            chat,
            &NewMessage::user("hi".to_string()),
            &[(attachment, "gone.png".to_string())],
        ) {
            Ok(_) => panic!("a missing file should be refused"),
            Err(error) => error,
        };

        assert!(
            matches!(error, StorageError::MissingAttachmentFile { .. }),
            "unexpected error: {error}"
        );
        assert!(store.messages(chat)?.is_empty());
        Ok(())
    }
}
