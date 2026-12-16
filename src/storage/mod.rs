//! SQLite storage: opening, migrations and transactions.
//! Only the UI loop (or CLI) calls in; never HTTP or rendering. Every [`Store`] call is
//! synchronous and must run on the thread that owns the store, never in an async task.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;
use thiserror::Error;

pub mod chats;
pub mod exchanges;
pub mod export;
pub mod messages;
pub mod schema;

// Masking lives in `wire` so previews, logs and exports agree. Re-exported
// here because storage is where the masking is applied to stored data.
pub(crate) use crate::wire::{is_secret_header, mask_secret};

// Re-exported so the engine, generations, CLI and TUI use one path.
pub use chats::{Chat, ChatId, ChatSummary, NewChat};
pub use exchanges::{Exchange, ExchangeId, ExchangeSummary, ExchangeUpdate, NewExchange, Outcome};
pub use messages::{
    Attachment, Message, MessageAttachment, MessageId, MessageStatus, NewMessage, Role,
};

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("attachment file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("stored {column} value `{value}` is not recognised")]
    InvalidValue {
        /// The column that held the unexpected value.
        column: &'static str,
        value: String,
    },
    #[error("database schema version {found} is newer than this build supports ({supported})")]
    SchemaTooNew {
        /// The version recorded in the database.
        found: i64,
        supported: i64,
    },
    #[error("path `{}` is not valid UTF-8", path.display())]
    InvalidPath {
        /// The rejected path.
        path: PathBuf,
    },
    #[error("chat {id} does not exist")]
    UnknownChat {
        /// The missing chat ID.
        id: chats::ChatId,
    },
    #[error("message {id} does not exist")]
    UnknownMessage {
        /// The missing message ID.
        id: messages::MessageId,
    },
    #[error("attachment {sha256} is not recorded")]
    UnknownAttachment {
        /// The missing SHA-256.
        sha256: String,
    },
    #[error("attachment file `{}` is missing", path.display())]
    MissingAttachmentFile {
        /// The SHA-256 the metadata refers to.
        sha256: String,
        path: PathBuf,
    },
    #[error("message {message_id} already has an image at ordinal {ordinal}")]
    DuplicateOrdinal {
        message_id: messages::MessageId,
        ordinal: u32,
    },
    #[error("chat {chat_id} has non-contiguous message positions")]
    NonContiguousPositions {
        /// The chat that failed the check.
        chat_id: chats::ChatId,
    },
    #[error("chat header `{name}` looks like a credential; put keys in the provider config")]
    SecretHeader {
        /// The rejected header name.
        name: String,
    },
}

pub type Result<T> = std::result::Result<T, StorageError>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VacuumReport {
    pub removed_rows: usize,
    pub removed_files: usize,
    pub failed_files: usize,
}

// Keep the database path absolute so attachment paths never depend on CWD.
fn absolute_database_path(database: &Path) -> Result<PathBuf> {
    if database.is_absolute() {
        Ok(database.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(database))
    }
}

/// Methods touching attachment files ([`Store::vacuum_attachments`],
/// [`Store::link_attachment`]) do file I/O on top of SQLite work.
pub struct Store {
    conn: Connection,
    attachments_dir: Option<PathBuf>,
}

impl Store {
    /// A relative path resolves against the current directory; attachment files live
    /// in an `attachments` directory next to the database, and both dirs are created.
    pub fn open(database: &Path) -> Result<Store> {
        let database = absolute_database_path(database)?;
        if let Some(parent) = database.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&database)?;
        let attachments_dir = database.parent().map(|parent| parent.join("attachments"));
        if let Some(dir) = &attachments_dir {
            std::fs::create_dir_all(dir)?;
        }
        Store::prepare(conn, attachments_dir)
    }

    /// In-memory stores have no attachment directory; vacuum only removes rows.
    pub fn open_in_memory() -> Result<Store> {
        Store::prepare(Connection::open_in_memory()?, None)
    }

    fn prepare(conn: Connection, attachments_dir: Option<PathBuf>) -> Result<Store> {
        // WAL is a no-op for in-memory databases; `execute_batch` ignores the
        // row that PRAGMA journal_mode returns.
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA busy_timeout = 5000;",
        )?;
        let mut store = Store {
            conn,
            attachments_dir,
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&mut self) -> Result<()> {
        let found: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        let supported = schema::MIGRATIONS.len() as i64;
        if found > supported {
            return Err(StorageError::SchemaTooNew { found, supported });
        }
        if found < 0 {
            return Err(StorageError::InvalidValue {
                column: "user_version",
                value: found.to_string(),
            });
        }
        for (index, sql) in schema::MIGRATIONS.iter().enumerate().skip(found as usize) {
            let version = index as i64;
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            // PRAGMA does not accept bound parameters; the version comes from
            // the index of a migration in this build.
            tx.execute_batch(&format!("PRAGMA user_version = {};", version + 1))?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn attachments_dir(&self) -> Option<&Path> {
        self.attachments_dir.as_deref()
    }

    /// `<attachments>/<sha256>.<ext>`, or `None` for an in-memory store.
    pub fn attachment_path(&self, sha256: &str, ext: &str) -> Option<PathBuf> {
        self.attachments_dir
            .as_ref()
            .map(|dir| dir.join(format!("{sha256}.{ext}")))
    }

    /// Deletes unreferenced rows, then removes any `<64 hex>.<ext>` file no remaining
    /// row names; reconcile-by-scan means a crash still leaves findable garbage on the
    /// next vacuum, not unrecoverable data. A missing file is not an error.
    ///
    /// Blocking file I/O: run outside the async runtime. The store is single-writer:
    /// finish recording and linking a new attachment before vacuuming, or its
    /// unlinked row and file are treated as garbage. Only regular files are removed.
    pub fn vacuum_attachments(&mut self) -> Result<VacuumReport> {
        let orphans = self.unreferenced_attachments()?;
        let mut report = VacuumReport::default();
        if !orphans.is_empty() {
            let tx = self.conn.transaction()?;
            for (sha256, _) in &orphans {
                tx.execute("DELETE FROM attachments WHERE sha256 = ?1", [sha256])?;
            }
            tx.commit()?;
            report.removed_rows = orphans.len();
        }

        if let Some(dir) = &self.attachments_dir {
            let known = self.attachment_file_names()?;
            let entries = match std::fs::read_dir(dir) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(report),
                Err(error) => return Err(StorageError::Io(error)),
            };
            for entry in entries {
                let entry = entry?;
                if !entry.file_type()?.is_file() {
                    continue;
                }
                let name = match entry.file_name().to_str() {
                    Some(name) => name.to_string(),
                    None => continue,
                };
                if !is_attachment_file(&name) || known.contains(&name) {
                    continue;
                }
                match std::fs::remove_file(entry.path()) {
                    Ok(()) => report.removed_files += 1,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => report.failed_files += 1,
                }
            }
        }
        Ok(report)
    }

    fn attachment_file_names(&self) -> Result<HashSet<String>> {
        let mut statement = self.conn.prepare("SELECT sha256, ext FROM attachments")?;
        let rows = statement.query_map([], |row| {
            Ok(format!(
                "{}.{}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?
            ))
        })?;
        let mut names = HashSet::new();
        for row in rows {
            names.insert(row?);
        }
        Ok(names)
    }

    fn unreferenced_attachments(&self) -> Result<Vec<(String, String)>> {
        let mut statement = self.conn.prepare(
            "SELECT sha256, ext FROM attachments
             WHERE sha256 NOT IN (SELECT sha256 FROM message_attachments)
             ORDER BY sha256",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut attachments = Vec::new();
        for row in rows {
            attachments.push(row?);
        }
        Ok(attachments)
    }
}

/// Whether a filename is an app-owned `<64 lowercase hex>.<ext>` attachment.
fn is_attachment_file(name: &str) -> bool {
    match name.split_once('.') {
        Some((sha256, ext)) => {
            sha256.len() == 64
                && !ext.is_empty()
                && sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        }
        None => false,
    }
}

/// The current time in unix milliseconds.
pub(crate) fn now_millis() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        // The clock is far enough in the future that ordering by this value no
        // longer matters; saturate instead of wrapping negative.
        Ok(elapsed) => i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX),
        // The clock is before 1970; ordering still works, so use the epoch.
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::storage::chats::NewChat;

    #[test]
    fn opening_a_newer_schema_is_refused() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let database = temp.path().join("chats.db");
        drop(Store::open(&database)?);

        let conn = Connection::open(&database)?;
        conn.execute_batch("PRAGMA user_version = 99;")?;
        drop(conn);

        let error = match Store::open(&database) {
            Ok(_) => panic!("a newer schema should be refused"),
            Err(error) => error,
        };
        assert!(
            matches!(
                error,
                StorageError::SchemaTooNew {
                    found: 99,
                    supported,
                } if supported == schema::MIGRATIONS.len() as i64
            ),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn migrations_are_idempotent() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let database = temp.path().join("chats.db");
        let mut store = Store::open(&database)?;
        let id = store.create_chat(&NewChat::default())?;
        drop(store);

        let store = Store::open(&database)?;
        assert!(store.chat(id)?.is_some());
        Ok(())
    }

    #[test]
    fn schema_has_the_architecture_columns_and_indexes() -> Result<()> {
        let store = Store::open_in_memory()?;
        assert_eq!(
            columns(&store, "chats")?,
            [
                "id",
                "title",
                "provider",
                "model",
                "prompt_path",
                "params",
                "headers",
                "preview_before_send",
                "pinned",
                "created_at",
                "updated_at"
            ]
        );
        assert_eq!(
            columns(&store, "messages")?,
            [
                "id",
                "chat_id",
                "position",
                "role",
                "content",
                "provider",
                "model",
                "native",
                "thinking",
                "status",
                "stop_reason",
                "input_tokens",
                "output_tokens",
                "edited",
                "created_at",
                "cached_tokens",
                "cache_write_tokens",
                "cache_write_1h_tokens",
                "reasoning_tokens",
                "cost_usd"
            ]
        );
        assert_eq!(
            columns(&store, "attachments")?,
            ["sha256", "mime", "ext", "bytes", "width", "height"]
        );
        assert_eq!(
            columns(&store, "message_attachments")?,
            ["message_id", "sha256", "ordinal", "filename"]
        );
        assert_eq!(
            columns(&store, "exchanges")?,
            [
                "id",
                "chat_id",
                "message_id",
                "started_at",
                "finished_at",
                "request",
                "edited",
                "status_code",
                "response_headers",
                "response_raw",
                "outcome",
                "first_token_at",
                "cost_usd"
            ]
        );

        let mut statement = store.conn.prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'index' AND name IN ('idx_chats_order', 'idx_exchanges_chat')
             ORDER BY name",
        )?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        let mut indexes = Vec::new();
        for row in rows {
            indexes.push(row?);
        }
        assert_eq!(indexes, ["idx_chats_order", "idx_exchanges_chat"]);
        Ok(())
    }

    fn columns(store: &Store, table: &str) -> Result<Vec<String>> {
        let mut statement = store
            .conn
            .prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?;
        let rows = statement.query_map([table], |row| row.get(0))?;
        let mut names = Vec::new();
        for row in rows {
            names.push(row?);
        }
        Ok(names)
    }

    #[test]
    fn migration_one_to_two_keeps_existing_rows() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let database = temp.path().join("chats.db");
        {
            let conn = Connection::open(&database)?;
            conn.execute_batch(schema::MIGRATIONS[0])?;
            conn.execute_batch(
                "INSERT INTO chats (title, provider, model, created_at, updated_at)
                 VALUES ('Old chat', 'anthropic', 'claude-opus-5-5', 1, 1);
                 INSERT INTO messages
                   (chat_id, position, role, content, status, input_tokens,
                    output_tokens, created_at)
                 VALUES (1, 0, 'assistant', 'old reply', 'ok', 12, 34, 1);
                 INSERT INTO exchanges
                   (chat_id, message_id, started_at, request, outcome)
                 VALUES (1, 1, 1, '{}', 'ok');
                 PRAGMA user_version = 1;",
            )?;
        }
        let store = Store::open(&database)?;
        let message = store
            .message(1)?
            .unwrap_or_else(|| panic!("the old message should survive"));
        assert_eq!(message.content, "old reply");
        assert_eq!(message.input_tokens, Some(12));
        assert_eq!(message.cached_tokens, None);
        assert_eq!(message.cost_usd, None);
        let exchange = store
            .exchange(1)?
            .unwrap_or_else(|| panic!("the old exchange should survive"));
        assert_eq!(exchange.outcome, Some(Outcome::Ok));
        assert_eq!(exchange.first_token_at, None);
        assert_eq!(exchange.cost_usd, None);
        assert_eq!(store.chat_spent_usd(1)?, None);
        Ok(())
    }

    #[test]
    fn usage_cost_and_spent_round_trip_and_survive_rewind() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let chat = store.create_chat(&NewChat::default())?;
        let mut costs: Vec<f64> = Vec::new();
        for index in 0u32..2 {
            let exchange = store.start_exchange(&crate::storage::NewExchange {
                chat_id: chat,
                message_id: None,
                request: "{}".to_string(),
                edited: false,
            })?;
            let mut message = NewMessage::assistant(
                format!("reply {index}"),
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            );
            message.input_tokens = Some(100 + index);
            message.cached_tokens = Some(20);
            message.cache_write_tokens = Some(5);
            message.cache_write_1h_tokens = Some(2);
            message.output_tokens = Some(50);
            message.reasoning_tokens = Some(10);
            message.cost_usd = Some(0.0125);
            let update = crate::storage::ExchangeUpdate {
                status_code: Some(200),
                response_headers: None,
                response_raw: Some(String::new()),
                outcome: Outcome::Ok,
                first_token_at: Some(i64::from(2_000 + index)),
                cost_usd: Some(0.0125),
            };
            let id = store.record_generation(chat, &message, exchange, &update, &[])?;
            let loaded = store
                .message(id)?
                .unwrap_or_else(|| panic!("the message should exist"));
            assert_eq!(loaded.input_tokens, Some(100 + index));
            assert_eq!(loaded.cached_tokens, Some(20));
            assert_eq!(loaded.cache_write_tokens, Some(5));
            assert_eq!(loaded.cache_write_1h_tokens, Some(2));
            assert_eq!(loaded.output_tokens, Some(50));
            assert_eq!(loaded.reasoning_tokens, Some(10));
            assert_eq!(loaded.cost_usd, Some(0.0125));
            let loaded_exchange = store
                .exchange(exchange)?
                .unwrap_or_else(|| panic!("exchange should exist"));
            assert_eq!(
                loaded_exchange.first_token_at,
                Some(i64::from(2_000 + index))
            );
            assert_eq!(loaded_exchange.cost_usd, Some(0.0125));
            costs.push(loaded.cost_usd.unwrap_or_default());
        }
        let spent = store.chat_spent_usd(chat)?.unwrap_or_default();
        assert!((spent - costs.iter().sum::<f64>()).abs() < 1e-12);
        assert_eq!(store.rewind_from(chat, 0, None, &[])?, 2);
        assert!(store.messages(chat)?.is_empty());
        let spent_after = store.chat_spent_usd(chat)?.unwrap_or_default();
        assert!((spent_after - spent).abs() < 1e-12);
        Ok(())
    }

    #[test]
    fn a_relative_database_path_becomes_absolute() -> Result<()> {
        assert!(absolute_database_path(Path::new("chats.db"))?.is_absolute());
        Ok(())
    }

    #[test]
    fn attachment_filenames_follow_the_store_pattern() {
        assert!(is_attachment_file(&format!("{}.png", "a".repeat(64))));
        assert!(!is_attachment_file("notes.png"));
        assert!(!is_attachment_file(&format!("{}.png", "A".repeat(64))));
        assert!(!is_attachment_file(&format!("{}.", "a".repeat(64))));
        assert!(!is_attachment_file(&format!("{}.png", "a".repeat(63))));
    }

    #[test]
    fn vacuum_works_without_an_attachments_directory() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut store = Store::open(&temp.path().join("chats.db"))?;
        fs::remove_dir_all(temp.path().join("attachments"))?;
        let report = store.vacuum_attachments()?;
        assert_eq!(report, VacuumReport::default());
        Ok(())
    }

    #[test]
    fn vacuum_removes_unreferenced_rows_and_files() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut store = Store::open(&temp.path().join("chats.db"))?;
        let chat = store.create_chat(&NewChat::default())?;
        let message = store.append_message(chat, &NewMessage::user("hello".to_string()), &[])?;
        store.record_attachment(&crate::storage::Attachment {
            sha256: "a".repeat(64),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 3,
            width: Some(1),
            height: Some(1),
        })?;
        store.record_attachment(&crate::storage::Attachment {
            sha256: "b".repeat(64),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 3,
            width: Some(1),
            height: Some(1),
        })?;
        store.record_attachment(&crate::storage::Attachment {
            sha256: "c".repeat(64),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 3,
            width: Some(1),
            height: Some(1),
        })?;
        let attachments = temp.path().join("attachments");
        fs::create_dir_all(&attachments)?;
        fs::write(attachments.join(format!("{}.png", "a".repeat(64))), b"one")?;
        fs::write(attachments.join(format!("{}.png", "b".repeat(64))), b"two")?;
        fs::write(attachments.join(format!("{}.png", "d".repeat(64))), b"lost")?;
        store.link_attachment(message, 0, &"a".repeat(64), "kept.png")?;

        let report = store.vacuum_attachments()?;
        assert_eq!(
            report,
            VacuumReport {
                removed_rows: 2,
                removed_files: 2,
                failed_files: 0
            }
        );
        assert!(attachments.join(format!("{}.png", "a".repeat(64))).exists());
        assert!(!attachments.join(format!("{}.png", "b".repeat(64))).exists());
        assert!(!attachments.join(format!("{}.png", "d".repeat(64))).exists());
        let rows: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM attachments", [], |row| row.get(0))?;
        assert_eq!(rows, 1);
        Ok(())
    }
}
