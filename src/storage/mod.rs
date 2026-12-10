//! SQLite storage: opening, migrations and transactions.
//!
//! Only the UI loop (or the CLI) calls into this module. It must not perform
//! HTTP or render anything. Generation tasks never hold a [`Store`]; they send
//! results back to the caller, which persists them.
//!
//! Every [`Store`] call does synchronous SQLite work (and, for
//! [`Store::vacuum_attachments`], file I/O), so it must run on the thread that
//! owns the store, never inside an async task. Consumers that are already in a
//! tokio task must move the call behind `spawn_blocking`.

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

// Re-exported so the engine, generations and TUI use one path. Nothing in the
// binary consumes them until T9, so the unused-import lint is silenced here.
#[allow(unused_imports)]
pub use chats::{Chat, ChatId, ChatSummary, NewChat};
#[allow(unused_imports)]
pub use exchanges::{Exchange, ExchangeId, ExchangeSummary, ExchangeUpdate, NewExchange, Outcome};
#[allow(unused_imports)]
pub use messages::{
    Attachment, Message, MessageAttachment, MessageId, MessageStatus, NewMessage, Role,
};

/// Errors returned by storage operations.
#[derive(Debug, Error)]
pub enum StorageError {
    /// SQLite reported an error.
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    /// Stored JSON could not be parsed, or an export could not be encoded.
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// An attachment file could not be removed.
    #[error("attachment file error: {0}")]
    Io(#[from] std::io::Error),
    /// A text column holds a value this build does not know.
    #[error("stored {column} value `{value}` is not recognised")]
    InvalidValue {
        /// The column that held the unexpected value.
        column: &'static str,
        /// The value as stored.
        value: String,
    },
    /// The database was written by a newer build.
    #[error("database schema version {found} is newer than this build supports ({supported})")]
    SchemaTooNew {
        /// The version recorded in the database.
        found: i64,
        /// The number of migrations in this build.
        supported: i64,
    },
    /// A path cannot be stored because SQLite columns are text.
    #[error("path `{}` is not valid UTF-8", path.display())]
    InvalidPath {
        /// The rejected path.
        path: PathBuf,
    },
    /// A message references a chat that does not exist.
    #[error("chat {id} does not exist")]
    UnknownChat {
        /// The missing chat ID.
        id: chats::ChatId,
    },
    /// An attachment was linked to a message that does not exist.
    #[error("message {id} does not exist")]
    UnknownMessage {
        /// The missing message ID.
        id: messages::MessageId,
    },
    /// An attachment was linked before its metadata was recorded.
    #[error("attachment {sha256} is not recorded")]
    UnknownAttachment {
        /// The missing SHA-256.
        sha256: String,
    },
    /// The attachment metadata exists but its file is gone.
    #[error("attachment file `{}` is missing", path.display())]
    MissingAttachmentFile {
        /// The SHA-256 the metadata refers to.
        sha256: String,
        /// The path that should hold the file.
        path: PathBuf,
    },
    /// A message already has an attachment at that ordinal.
    #[error("message {message_id} already has an image at ordinal {ordinal}")]
    DuplicateOrdinal {
        /// The message being linked.
        message_id: messages::MessageId,
        /// The conflicting ordinal.
        ordinal: u32,
    },
    /// Stored message positions are not the expected 0, 1, 2, … sequence.
    #[error("chat {chat_id} has non-contiguous message positions")]
    NonContiguousPositions {
        /// The chat that failed the check.
        chat_id: chats::ChatId,
    },
    /// A chat header looks like it carries a credential.
    #[error("chat header `{name}` looks like a credential; put keys in the provider config")]
    SecretHeader {
        /// The rejected header name.
        name: String,
    },
}

/// Result type used throughout storage.
pub type Result<T> = std::result::Result<T, StorageError>;

/// What [`Store::vacuum_attachments`] removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VacuumReport {
    /// Attachment rows deleted because no message references them.
    pub removed_rows: usize,
    /// Attachment files deleted from the attachments directory.
    pub removed_files: usize,
    /// Orphan files that could not be deleted after their rows were removed.
    pub failed_files: usize,
}

/// Make a database path absolute so attachment paths never depend on CWD.
fn absolute_database_path(database: &Path) -> Result<PathBuf> {
    if database.is_absolute() {
        Ok(database.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(database))
    }
}

/// An open SQLite database and the location of its attachment files.
///
/// Every method here is synchronous. Call it from the thread that owns the
/// store, never from inside a tokio task; if a caller is in an async task, move
/// the call to `spawn_blocking`. Methods that touch attachment files
/// ([`Store::vacuum_attachments`], [`Store::link_attachment`]) do file I/O on
/// top of SQLite work.
pub struct Store {
    conn: Connection,
    attachments_dir: Option<PathBuf>,
}

impl Store {
    /// Open the database at `database`, creating it and applying migrations.
    ///
    /// A relative path is resolved against the current directory. Attachment
    /// files live in an `attachments` directory next to the database file; both
    /// directories are created here if missing.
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

    /// Open a private in-memory database, used by tests.
    ///
    /// In-memory stores have no attachment directory; vacuum only removes rows.
    pub fn open_in_memory() -> Result<Store> {
        Store::prepare(Connection::open_in_memory()?, None)
    }

    /// Apply connection pragmas and run any pending migrations.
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

    /// Bring `PRAGMA user_version` up to [`schema::MIGRATIONS`].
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

    /// The directory holding attachment files, if this store has one.
    pub fn attachments_dir(&self) -> Option<&Path> {
        self.attachments_dir.as_deref()
    }

    /// The path an attachment file is stored at: `<attachments>/<sha256>.<ext>`.
    pub fn attachment_path(&self, sha256: &str, ext: &str) -> Option<PathBuf> {
        self.attachments_dir
            .as_ref()
            .map(|dir| dir.join(format!("{sha256}.{ext}")))
    }

    /// Delete attachment rows and files that no message references.
    ///
    /// Unreferenced rows are deleted first, then the attachments directory is
    /// reconciled: any `<64 hex>.<ext>` file that no remaining row names is
    /// removed. Reconcile-by-scan means a crash between the two steps leaves
    /// files that the next vacuum still finds, not unrecoverable garbage.
    /// Files that another message uses are kept. A file that cannot be removed
    /// is counted in [`VacuumReport::failed_files`]; a file that is already
    /// missing is not an error.
    ///
    /// This method does blocking file I/O on top of SQLite work, so callers must
    /// run it outside the async runtime (or behind `spawn_blocking`). The store
    /// is single-writer: finish recording and linking a new attachment before
    /// vacuuming, or its unlinked row and file are treated as garbage. Only
    /// regular files are reconciled; a directory with an attachment-like name
    /// is left untouched.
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

    /// The `<sha256>.<ext>` names that attachment rows still reference.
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

    /// Attachment `(sha256, ext)` pairs that no message references.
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

/// Whether a header name usually carries a credential.
pub(crate) fn is_secret_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "authorization"
        || name == "proxy-authorization"
        || name == "cookie"
        || name == "set-cookie"
        || name.contains("api-key")
        || name.contains("apikey")
        || name.contains("token")
        || name.contains("secret")
        || name.contains("password")
        || name.ends_with("-key")
}

/// Whether a chat header must be refused because it names a credential.
pub(crate) fn is_credential_header(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "authorization"
        || name == "proxy-authorization"
        || name == "cookie"
        || name == "set-cookie"
        || name == "x-api-key"
        || name == "x-goog-api-key"
        || name.contains("api-key")
        || name.contains("apikey")
        || name.contains("token")
        || name.contains("secret")
        || name.contains("password")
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
                "created_at"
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
                "outcome"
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

    /// The column names of a table, in declaration order.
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
        let message = store.append_message(chat, &NewMessage::user("hello".to_string()))?;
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
