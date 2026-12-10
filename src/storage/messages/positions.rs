//! Message positions: counting, truncating and renumbering.
//!
//! A chat's positions must stay the contiguous 0, 1, 2, … sequence. This module
//! owns the checks and the renumbering that keep that true.

use rusqlite::{OptionalExtension, named_params, params};

use super::writes::{insert_message, link_attachments};
use super::{Attachment, MessageId};
use crate::storage::{ChatId, NewMessage, Result, StorageError, Store, now_millis};

impl Store {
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

    /// Delete the message at `position` and every later message, then append
    /// `replacement` at that position when one is given.
    ///
    /// Used by rewind and regenerate. It runs in one transaction so a failure
    /// cannot leave the chat with the tail deleted but no replacement.
    pub fn rewind_from(
        &mut self,
        chat_id: ChatId,
        position: i64,
        replacement: Option<&NewMessage>,
    ) -> Result<usize> {
        self.rewrite_from(chat_id, position, replacement, &[])
    }

    /// Like [`Self::rewind_from`], but the replacement carries images.
    ///
    /// The attachment rows and links are inserted in the same transaction as
    /// the replacement message. A missing file is refused before anything is
    /// deleted, so a failed rewind leaves the history untouched.
    pub fn rewind_from_with_attachments(
        &mut self,
        chat_id: ChatId,
        position: i64,
        replacement: Option<&NewMessage>,
        attachments: &[(Attachment, String)],
    ) -> Result<usize> {
        self.rewrite_from(chat_id, position, replacement, attachments)
    }

    /// The transaction shared by the two `rewind_from` forms.
    fn rewrite_from(
        &mut self,
        chat_id: ChatId,
        position: i64,
        replacement: Option<&NewMessage>,
        attachments: &[(Attachment, String)],
    ) -> Result<usize> {
        self.ensure_attachment_files(attachments)?;

        let tx = self.conn.transaction()?;
        let removed = tx.execute(
            "DELETE FROM messages WHERE chat_id = ?1 AND position >= ?2",
            params![chat_id, position],
        )?;
        if let Some(new) = replacement {
            let id = insert_message(&tx, chat_id, new)?;
            link_attachments(&tx, id, attachments)?;
        } else if removed > 0 {
            tx.execute(
                "UPDATE chats SET updated_at = ?2 WHERE id = ?1",
                params![chat_id, now_millis()],
            )?;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// The next free position in `chat_id`, after checking that its positions
    /// are the contiguous 0, 1, 2, … sequence. `None` means the chat is empty.
    fn contiguous_offset(&self, chat_id: ChatId) -> Result<Option<i64>> {
        let stats: (i64, Option<i64>) = self.conn.query_row(
            "SELECT COUNT(*), MAX(position) FROM messages WHERE chat_id = ?1",
            [chat_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let Some(maximum) = stats.1 else {
            return Ok(None);
        };
        let expected = match maximum.checked_add(1) {
            Some(expected) => expected,
            None => return Err(StorageError::NonContiguousPositions { chat_id }),
        };
        if maximum < 0 || stats.0 != expected {
            return Err(StorageError::NonContiguousPositions { chat_id });
        }
        Ok(Some(expected))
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
        let Some(offset) = self.contiguous_offset(chat_id)? else {
            return Ok(false);
        };
        let maximum = offset - 1;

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
}

#[cfg(test)]
mod tests {
    use crate::storage::NewMessage;
    use crate::storage::messages::test_support::new_chat;

    use super::*;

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
    fn rewind_cuts_the_tail_and_keeps_positions_contiguous() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = new_chat(&mut store, "Rewind")?;
        for text in ["one", "two", "three", "four"] {
            store.append_message(chat, &NewMessage::user(text.to_string()))?;
        }

        assert_eq!(store.rewind_from(chat, 1, None)?, 3);
        let messages = store.messages(chat)?;
        assert_eq!(
            messages
                .iter()
                .map(|message| message.content.as_str())
                .collect::<Vec<_>>(),
            vec!["one"]
        );

        let replacement = NewMessage::user("edited two".to_string());
        assert_eq!(store.rewind_from(chat, 1, Some(&replacement))?, 0);
        let messages = store.messages(chat)?;
        assert_eq!(
            messages
                .iter()
                .map(|message| (message.position, message.content.as_str()))
                .collect::<Vec<_>>(),
            vec![(0, "one"), (1, "edited two")]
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
    fn a_rewound_replacement_links_its_image() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut store = Store::open(&temp.path().join("chats.db"))?;
        let chat = new_chat(&mut store, "Rewind image")?;
        for text in ["one", "two", "three"] {
            store.append_message(chat, &NewMessage::user(text.to_string()))?;
        }
        let sha256 = "b".repeat(64);
        let Some(attachments) = store.attachments_dir() else {
            panic!("the file store should have an attachment directory");
        };
        std::fs::write(attachments.join(format!("{sha256}.png")), b"image")?;
        let attachment = Attachment {
            sha256: sha256.clone(),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 5,
            width: Some(1),
            height: Some(1),
        };

        let removed = store.rewind_from_with_attachments(
            chat,
            1,
            Some(&NewMessage::user("replacement".to_string())),
            &[(attachment, "image.png".to_string())],
        )?;

        assert_eq!(removed, 2);
        let messages = store.messages(chat)?;
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].content, "replacement");
        assert_eq!(messages[1].attachments.len(), 1);
        assert_eq!(messages[1].attachments[0].filename, "image.png");
        Ok(())
    }
}
