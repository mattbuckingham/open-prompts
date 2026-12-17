//! Chat queries: create, rename, pin, duplicate, delete, list and search.
//! Never performs HTTP or renders anything.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Map, Value};

use super::{Result, StorageError, Store, is_secret_header, now_millis};

pub type ChatId = i64;

#[derive(Debug, Clone)]
pub struct NewChat {
    pub title: String,
    pub provider: String,
    pub model: String,
    pub prompt_path: Option<PathBuf>,
    /// Provider-native body fields copied into new requests.
    pub params: Map<String, Value>,
    /// Extra headers sent with every request; credentials belong in the provider config.
    pub headers: BTreeMap<String, String>,
    /// A chat-level override for the global preview setting.
    pub preview_before_send: Option<bool>,
    pub pinned: bool,
}

impl Default for NewChat {
    fn default() -> NewChat {
        NewChat {
            title: "New chat".to_string(),
            provider: String::new(),
            model: String::new(),
            prompt_path: None,
            params: Map::new(),
            headers: BTreeMap::new(),
            preview_before_send: None,
            pinned: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chat {
    pub id: ChatId,
    pub title: String,
    pub provider: String,
    pub model: String,
    pub prompt_path: Option<PathBuf>,
    pub params: Map<String, Value>,
    /// Extra headers sent with every request; credentials belong in the provider config.
    pub headers: BTreeMap<String, String>,
    /// A chat-level override for the global preview setting.
    pub preview_before_send: Option<bool>,
    pub pinned: bool,
    /// Unix milliseconds.
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSummary {
    pub id: ChatId,
    pub title: String,
    pub provider: String,
    pub model: String,
    pub pinned: bool,
    /// Unix milliseconds.
    pub updated_at: i64,
}

impl Store {
    pub fn create_chat(&mut self, new: &NewChat) -> Result<ChatId> {
        insert_chat(&self.conn, new, now_millis())
    }

    pub fn chat(&self, id: ChatId) -> Result<Option<Chat>> {
        load_chat(&self.conn, id)
    }

    /// Pinned first, then most recently updated.
    pub fn list_chats(&self) -> Result<Vec<ChatSummary>> {
        let mut statement = self.conn.prepare(
            "SELECT id, title, provider, model, pinned, updated_at
             FROM chats
             ORDER BY pinned DESC, updated_at DESC, id DESC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ChatSummary {
                id: row.get(0)?,
                title: row.get(1)?,
                provider: row.get(2)?,
                model: row.get(3)?,
                pinned: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })?;
        let mut chats = Vec::new();
        for row in rows {
            chats.push(row?);
        }
        Ok(chats)
    }

    /// The most recently updated distinct `provider:model` targets, newest first.
    pub fn recent_targets(&self, limit: usize) -> Result<Vec<String>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut statement = self.conn.prepare(
            "SELECT provider, model
             FROM chats
             GROUP BY provider, model
             ORDER BY MAX(updated_at) DESC, MAX(id) DESC
             LIMIT ?1",
        )?;
        let rows = statement.query_map([limit], |row| {
            let provider: String = row.get(0)?;
            let model: String = row.get(1)?;
            Ok(format!("{provider}:{model}"))
        })?;
        let mut targets = Vec::new();
        for row in rows {
            targets.push(row?);
        }
        Ok(targets)
    }

    /// Marks the chat updated; returns `false` when it is gone.
    pub fn rename_chat(&mut self, id: ChatId, title: &str) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE chats SET title = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, title, now_millis()],
        )?;
        Ok(changed > 0)
    }

    /// Marks the chat updated; returns `false` when it is gone.
    pub fn set_chat_pinned(&mut self, id: ChatId, pinned: bool) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE chats SET pinned = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, pinned, now_millis()],
        )?;
        Ok(changed > 0)
    }

    /// Keeps history; request assembly sends earlier replies as text when the target
    /// changes (F5.3). Returns `false` when the chat is gone.
    pub fn set_chat_target(&mut self, id: ChatId, provider: &str, model: &str) -> Result<bool> {
        let changed = self.conn.execute(
            "UPDATE chats SET provider = ?2, model = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, provider, model, now_millis()],
        )?;
        Ok(changed > 0)
    }

    /// The file itself is not created here; returns `false` when the chat is gone.
    pub fn set_chat_prompt_path(&mut self, id: ChatId, prompt_path: Option<&Path>) -> Result<bool> {
        let path = match prompt_path {
            Some(path) => Some(path_to_string(path)?),
            None => None,
        };
        let changed = self.conn.execute(
            "UPDATE chats SET prompt_path = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, path, now_millis()],
        )?;
        Ok(changed > 0)
    }

    /// Params are stored verbatim so unknown provider fields survive; credential-looking
    /// headers are refused before writing. Returns `false` when the chat is gone.
    pub fn set_chat_request_settings(
        &mut self,
        id: ChatId,
        params: &Map<String, Value>,
        headers: &BTreeMap<String, String>,
        preview_before_send: Option<bool>,
    ) -> Result<bool> {
        for name in headers.keys() {
            if is_secret_header(name) {
                return Err(StorageError::SecretHeader { name: name.clone() });
            }
        }
        let params = serde_json::to_string(params)?;
        let headers = serde_json::to_string(headers)?;
        let changed = self.conn.execute(
            "UPDATE chats
             SET params = ?2, headers = ?3, preview_before_send = ?4, updated_at = ?5
             WHERE id = ?1",
            params![id, params, headers, preview_before_send, now_millis()],
        )?;
        Ok(changed > 0)
    }

    /// Shares the original prompt file and attachment files; the exchange log is not
    /// copied. Reads and writes in one transaction; `None` when the original is gone.
    pub fn duplicate_chat(&mut self, id: ChatId, copy_history: bool) -> Result<Option<ChatId>> {
        let tx = self.conn.transaction()?;
        let Some(original) = load_chat(&tx, id)? else {
            return Ok(None);
        };
        let now = now_millis();
        let new = NewChat {
            title: format!("{} (copy)", original.title),
            provider: original.provider,
            model: original.model,
            prompt_path: original.prompt_path,
            params: original.params,
            headers: original.headers,
            preview_before_send: original.preview_before_send,
            pinned: original.pinned,
        };

        let copy_id = insert_chat(&tx, &new, now)?;
        if copy_history {
            super::messages::copy_history(&tx, id, copy_id)?;
        }
        tx.commit()?;
        Ok(Some(copy_id))
    }

    /// Messages, attachment links and exchanges cascade with it.
    pub fn delete_chat(&mut self, id: ChatId) -> Result<bool> {
        let changed = self.conn.execute("DELETE FROM chats WHERE id = ?1", [id])?;
        Ok(changed > 0)
    }

    /// `%` and `_` match themselves, and matching folds ASCII case only. Scans message
    /// bodies, so callers must debounce it and keep it off the async runtime.
    pub fn search_chats(&self, query: &str) -> Result<Vec<ChatSummary>> {
        let pattern = format!("%{}%", escape_like(query));
        let mut statement = self.conn.prepare(
            r"SELECT id, title, provider, model, pinned, updated_at
              FROM chats
              WHERE id IN (
                SELECT id FROM chats WHERE title LIKE ?1 ESCAPE '\'
                UNION
                SELECT chat_id FROM messages WHERE content LIKE ?1 ESCAPE '\'
              )
              ORDER BY pinned DESC, updated_at DESC, id DESC",
        )?;
        let rows = statement.query_map([pattern], |row| {
            Ok(ChatSummary {
                id: row.get(0)?,
                title: row.get(1)?,
                provider: row.get(2)?,
                model: row.get(3)?,
                pinned: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })?;
        let mut chats = Vec::new();
        for row in rows {
            chats.push(row?);
        }
        Ok(chats)
    }
}

fn load_chat(conn: &Connection, id: ChatId) -> Result<Option<Chat>> {
    let raw = conn
        .query_row(
            "SELECT id, title, provider, model, prompt_path, params, headers,
                    preview_before_send, pinned, created_at, updated_at
             FROM chats WHERE id = ?1",
            [id],
            raw_chat,
        )
        .optional()?;
    match raw {
        Some(raw) => Ok(Some(raw.into_chat()?)),
        None => Ok(None),
    }
}

fn insert_chat(conn: &Connection, new: &NewChat, now: i64) -> Result<ChatId> {
    for name in new.headers.keys() {
        if is_secret_header(name) {
            return Err(StorageError::SecretHeader { name: name.clone() });
        }
    }
    let params = serde_json::to_string(&new.params)?;
    let headers = serde_json::to_string(&new.headers)?;
    let prompt_path = match &new.prompt_path {
        Some(path) => Some(path_to_string(path)?),
        None => None,
    };
    conn.execute(
        "INSERT INTO chats
           (title, provider, model, prompt_path, params, headers,
            preview_before_send, pinned, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
        params![
            new.title,
            new.provider,
            new.model,
            prompt_path,
            params,
            headers,
            new.preview_before_send,
            new.pinned,
            now
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

struct RawChat {
    id: ChatId,
    title: String,
    provider: String,
    model: String,
    prompt_path: Option<String>,
    params: String,
    headers: String,
    preview_before_send: Option<bool>,
    pinned: bool,
    created_at: i64,
    updated_at: i64,
}

fn raw_chat(row: &Row<'_>) -> rusqlite::Result<RawChat> {
    Ok(RawChat {
        id: row.get(0)?,
        title: row.get(1)?,
        provider: row.get(2)?,
        model: row.get(3)?,
        prompt_path: row.get(4)?,
        params: row.get(5)?,
        headers: row.get(6)?,
        preview_before_send: row.get(7)?,
        pinned: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

impl RawChat {
    fn into_chat(self) -> Result<Chat> {
        Ok(Chat {
            id: self.id,
            title: self.title,
            provider: self.provider,
            model: self.model,
            prompt_path: self.prompt_path.map(PathBuf::from),
            params: serde_json::from_str(&self.params)?,
            headers: serde_json::from_str(&self.headers)?,
            preview_before_send: self.preview_before_send,
            pinned: self.pinned,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// Escape the `LIKE` wildcards so a search treats them as literal text.
fn escape_like(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        if matches!(character, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// Store a path in a text column, refusing paths SQLite cannot round-trip.
fn path_to_string(path: &Path) -> Result<String> {
    match path.to_str() {
        Some(text) => Ok(text.to_string()),
        None => Err(StorageError::InvalidPath {
            path: path.to_path_buf(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{Attachment, ExchangeUpdate, NewExchange, NewMessage, Outcome, Role};

    fn chat(title: &str) -> NewChat {
        let mut new = NewChat {
            title: title.to_string(),
            provider: "anthropic".to_string(),
            model: "claude-opus-5-5".to_string(),
            ..NewChat::default()
        };
        new.params
            .insert("temperature".to_string(), Value::from(0.5));
        new.headers
            .insert("x-chat".to_string(), "value".to_string());
        new
    }

    #[test]
    fn create_load_list_rename_and_pin() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let first = store.create_chat(&chat("First"))?;
        let second = store.create_chat(&chat("Second"))?;

        let loaded = match store.chat(first)? {
            Some(chat) => chat,
            None => panic!("the chat should exist"),
        };
        assert_eq!(loaded.title, "First");
        assert_eq!(loaded.provider, "anthropic");
        assert_eq!(loaded.params.get("temperature"), Some(&Value::from(0.5)));
        assert_eq!(loaded.headers.get("x-chat"), Some(&"value".to_string()));

        let listed = store.list_chats()?;
        assert_eq!(
            listed.iter().map(|chat| chat.id).collect::<Vec<_>>(),
            vec![second, first]
        );

        assert!(store.rename_chat(first, "Renamed")?);
        store
            .conn
            .execute("UPDATE chats SET updated_at = 1 WHERE id = ?1", [first])?;
        assert!(store.set_chat_pinned(first, true)?);
        let pinned = match store.chat(first)? {
            Some(chat) => chat,
            None => panic!("the chat should exist"),
        };
        assert!(pinned.updated_at > 1);
        let listed = store.list_chats()?;
        assert_eq!(listed[0].id, first);
        assert_eq!(listed[0].title, "Renamed");
        assert!(listed[0].pinned);

        assert!(!store.rename_chat(999, "missing")?);
        assert!(!store.set_chat_pinned(999, true)?);
        assert!(store.chat(999)?.is_none());
        Ok(())
    }

    #[test]
    fn recent_targets_are_newest_distinct_and_limited() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let targets = [
            ("openai", "gpt-6-luna"),
            ("gemini", "gemini-3.8-flash"),
            ("anthropic", "claude-opus-5-5"),
            ("deepseek", "deepseek-flash"),
            ("openai", "gpt-6.2-sol"),
            ("anthropic", "claude-sonnet-5-5"),
        ];
        for (index, (provider, model)) in targets.iter().enumerate() {
            let mut new = chat(&format!("Chat {index}"));
            new.provider = (*provider).to_string();
            new.model = (*model).to_string();
            let id = store.create_chat(&new)?;
            store.conn.execute(
                "UPDATE chats SET updated_at = ?2 WHERE id = ?1",
                params![id, (index as i64 + 1) * 10],
            )?;
        }
        let limited = store.recent_targets(5)?;
        assert_eq!(
            limited,
            vec![
                "anthropic:claude-sonnet-5-5",
                "openai:gpt-6.2-sol",
                "deepseek:deepseek-flash",
                "anthropic:claude-opus-5-5",
                "gemini:gemini-3.8-flash",
            ]
        );

        let mut newer = chat("Newer");
        newer.provider = "openai".to_string();
        newer.model = "gpt-6-luna".to_string();
        let id = store.create_chat(&newer)?;
        store
            .conn
            .execute("UPDATE chats SET updated_at = 70 WHERE id = ?1", [id])?;

        let refreshed = store.recent_targets(5)?;
        assert_eq!(
            refreshed,
            vec![
                "openai:gpt-6-luna",
                "anthropic:claude-sonnet-5-5",
                "openai:gpt-6.2-sol",
                "deepseek:deepseek-flash",
                "anthropic:claude-opus-5-5",
            ]
        );
        assert_eq!(store.recent_targets(0)?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn set_target_and_prompt_path() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let id = store.create_chat(&chat("Target"))?;
        store
            .conn
            .execute("UPDATE chats SET updated_at = 1 WHERE id = ?1", [id])?;

        assert!(store.set_chat_target(id, "openai", "gpt-6.2-sol")?);
        assert!(store.set_chat_prompt_path(id, Some(Path::new("/prompts/shared.md")))?);
        let updated = match store.chat(id)? {
            Some(chat) => chat,
            None => panic!("the chat should exist"),
        };
        assert_eq!(updated.provider, "openai");
        assert_eq!(updated.model, "gpt-6.2-sol");
        assert_eq!(
            updated.prompt_path,
            Some(PathBuf::from("/prompts/shared.md"))
        );
        assert!(updated.updated_at > 1);

        assert!(store.set_chat_prompt_path(id, None)?);
        let cleared = match store.chat(id)? {
            Some(chat) => chat,
            None => panic!("the chat should exist"),
        };
        assert!(cleared.prompt_path.is_none());

        assert!(!store.set_chat_target(999, "openai", "gpt-6.2-sol")?);
        assert!(!store.set_chat_prompt_path(999, None)?);
        Ok(())
    }

    #[test]
    fn set_request_settings_keeps_unknown_params() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let id = store.create_chat(&chat("Settings"))?;
        store
            .conn
            .execute("UPDATE chats SET updated_at = 1 WHERE id = ?1", [id])?;

        let mut params = Map::new();
        params.insert(
            "custom_field".to_string(),
            serde_json::json!({"nested": true}),
        );
        let mut headers = BTreeMap::new();
        headers.insert("x-chat".to_string(), "another".to_string());

        assert!(store.set_chat_request_settings(id, &params, &headers, Some(true))?);
        let updated = match store.chat(id)? {
            Some(chat) => chat,
            None => panic!("the chat should exist"),
        };
        assert_eq!(updated.params, params);
        assert_eq!(updated.headers, headers);
        assert_eq!(updated.preview_before_send, Some(true));
        assert!(updated.updated_at > 1);

        assert!(store.set_chat_request_settings(id, &params, &headers, None)?);
        let cleared = match store.chat(id)? {
            Some(chat) => chat,
            None => panic!("the chat should exist"),
        };
        assert_eq!(cleared.preview_before_send, None);

        let mut secret = BTreeMap::new();
        secret.insert("x-api-key".to_string(), "test-secret".to_string());
        let error = match store.set_chat_request_settings(id, &params, &secret, Some(false)) {
            Ok(_) => panic!("a credential header should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::SecretHeader { ref name } if name == "x-api-key"),
            "unexpected error: {error}"
        );
        let unchanged = match store.chat(id)? {
            Some(chat) => chat,
            None => panic!("the chat should exist"),
        };
        assert_eq!(unchanged.preview_before_send, None);

        assert!(!store.set_chat_request_settings(999, &params, &headers, Some(true))?);
        Ok(())
    }

    #[test]
    fn credential_chat_headers_are_refused() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let mut new = chat("No keys");
        new.headers.insert(
            "authorization".to_string(),
            "Bearer test-secret".to_string(),
        );
        let error = match store.create_chat(&new) {
            Ok(_) => panic!("a credential header should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::SecretHeader { ref name } if name == "authorization"),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn duplicate_copies_settings_and_optional_history() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let mut settings = chat("Original");
        settings.prompt_path = Some(PathBuf::from("/prompts/original.md"));
        settings.preview_before_send = Some(true);
        settings.pinned = true;
        let original = store.create_chat(&settings)?;
        let message = store.append_message(
            original,
            &NewMessage::assistant(
                "answer".to_string(),
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
            &[],
        )?;
        let sha256 = "c".repeat(64);
        store.record_attachment(&Attachment {
            sha256: sha256.clone(),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 4,
            width: Some(2),
            height: Some(2),
        })?;
        store.link_attachment(message, 0, &sha256, "image.png")?;
        let second = "e".repeat(64);
        store.record_attachment(&Attachment {
            sha256: second.clone(),
            mime: "image/jpeg".to_string(),
            ext: "jpg".to_string(),
            bytes: 6,
            width: Some(3),
            height: Some(3),
        })?;
        store.link_attachment(message, 1, &second, "photo.jpg")?;

        let with_history = match store.duplicate_chat(original, true)? {
            Some(id) => id,
            None => panic!("the duplicate should exist"),
        };
        let copy = match store.chat(with_history)? {
            Some(chat) => chat,
            None => panic!("the duplicate should exist"),
        };
        assert_eq!(copy.title, "Original (copy)");
        assert_eq!(copy.prompt_path, settings.prompt_path);
        assert_eq!(copy.params, settings.params);
        assert_eq!(copy.headers, settings.headers);
        assert_eq!(copy.preview_before_send, Some(true));
        assert!(copy.pinned);
        let copied_messages = store.messages(with_history)?;
        assert_eq!(copied_messages.len(), 1);
        assert_eq!(copied_messages[0].content, "answer");
        assert_eq!(copied_messages[0].role, Role::Assistant);
        assert_eq!(copied_messages[0].attachments.len(), 2);
        assert_eq!(copied_messages[0].attachments[0].filename, "image.png");
        assert_eq!(copied_messages[0].attachments[0].ordinal, 0);
        assert_eq!(copied_messages[0].attachments[1].filename, "photo.jpg");
        assert_eq!(copied_messages[0].attachments[1].ordinal, 1);

        let empty = match store.duplicate_chat(original, false)? {
            Some(id) => id,
            None => panic!("the duplicate should exist"),
        };
        assert!(store.messages(empty)?.is_empty());
        assert!(store.duplicate_chat(999, true)?.is_none());
        Ok(())
    }

    #[test]
    fn delete_cascades_messages_links_and_exchanges() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = store.create_chat(&chat("Doomed"))?;
        let message = store.append_message(chat, &NewMessage::user("hello".to_string()), &[])?;
        store.record_attachment(&Attachment {
            sha256: "d".repeat(64),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 4,
            width: None,
            height: None,
        })?;
        store.link_attachment(message, 0, &"d".repeat(64), "doomed.png")?;
        store.start_exchange(&NewExchange {
            chat_id: chat,
            message_id: Some(message),
            request: "{}".to_string(),
            edited: false,
        })?;

        assert!(store.delete_chat(chat)?);
        assert!(store.messages(chat)?.is_empty());
        assert!(store.list_exchanges(chat)?.is_empty());
        assert!(!store.delete_chat(chat)?);

        // The attachment row outlives the chat until vacuum removes it.
        let report = store.vacuum_attachments()?;
        assert_eq!(report.removed_rows, 1);
        Ok(())
    }

    #[test]
    fn search_matches_titles_and_message_bodies() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let titles = store.create_chat(&chat("Project notes"))?;
        store.append_message(titles, &NewMessage::user("project plan".to_string()), &[])?;
        let bodies = store.create_chat(&chat("Shopping"))?;
        store.append_message(
            bodies,
            &NewMessage::user("buy a pineapple".to_string()),
            &[],
        )?;
        let literal = store.create_chat(&chat("100% done"))?;
        let accented = store.create_chat(&chat("CAFÉ"))?;
        let backslash = store.create_chat(&chat(r"back\slash"))?;

        let by_title = store.search_chats("project")?;
        assert_eq!(by_title.len(), 1);
        assert_eq!(by_title[0].id, titles);

        let by_body = store.search_chats("PINEAPPLE")?;
        assert_eq!(by_body.len(), 1);
        assert_eq!(by_body[0].id, bodies);

        let wildcard = store.search_chats("%")?;
        assert_eq!(wildcard.len(), 1);
        assert_eq!(wildcard[0].id, literal);

        let underscore = store.search_chats("_")?;
        assert!(underscore.is_empty());

        let escaped = store.search_chats(r"back\slash")?;
        assert_eq!(escaped.len(), 1);
        assert_eq!(escaped[0].id, backslash);

        // SQLite's LIKE only folds ASCII case; the doc comment records this.
        assert!(store.search_chats("café")?.is_empty());
        let exact = store.search_chats("CAFÉ")?;
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].id, accented);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_prompt_paths_are_refused() -> Result<()> {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let mut store = Store::open_in_memory()?;
        let mut new = chat("Bad path");
        new.prompt_path = Some(PathBuf::from(OsString::from_vec(vec![0xff])));
        let error = match store.create_chat(&new) {
            Ok(_) => panic!("a non-UTF-8 path should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(error, StorageError::InvalidPath { .. }),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn a_file_database_survives_a_restart() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let database = temp.path().join("chats.db");
        let mut store = Store::open(&database)?;
        let chat = store.create_chat(&chat("Persistent"))?;
        let message = store.append_message(chat, &NewMessage::user("kept".to_string()), &[])?;
        let sha256 = "1".repeat(64);
        store.record_attachment(&Attachment {
            sha256: sha256.clone(),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 5,
            width: Some(2),
            height: Some(3),
        })?;
        let attachments = temp.path().join("attachments");
        std::fs::create_dir_all(&attachments)?;
        std::fs::write(attachments.join(format!("{sha256}.png")), b"image")?;
        store.link_attachment(message, 0, &sha256, "kept.png")?;
        let exchange = store.start_exchange(&NewExchange {
            chat_id: chat,
            message_id: Some(message),
            request: "{}".to_string(),
            edited: false,
        })?;
        store.finish_exchange(
            exchange,
            &ExchangeUpdate {
                status_code: Some(200),
                response_headers: None,
                response_raw: Some("data: [DONE]\n\n".to_string()),
                outcome: Outcome::Ok,
                first_token_at: None,
                cost_usd: None,
            },
            &[],
        )?;
        drop(store);

        let store = Store::open(&database)?;
        let loaded = match store.chat(chat)? {
            Some(chat) => chat,
            None => panic!("the chat should survive a restart"),
        };
        assert_eq!(loaded.title, "Persistent");
        let messages = store.messages(chat)?;
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].position, 0);
        assert_eq!(messages[0].content, "kept");
        assert_eq!(messages[0].attachments.len(), 1);
        assert_eq!(messages[0].attachments[0].filename, "kept.png");
        assert_eq!(messages[0].attachments[0].height, Some(3));
        let exchanges = store.list_exchanges(chat)?;
        assert_eq!(exchanges.len(), 1);
        assert_eq!(exchanges[0].outcome, Some(Outcome::Ok));
        Ok(())
    }
}
