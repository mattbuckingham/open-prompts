//! SQL text and migrations keyed on `PRAGMA user_version`.
//! Only describes the schema; queries belong in the sibling modules.

/// Migrations are applied in order; entry `n` upgrades `user_version` from `n` to `n + 1`.
pub const MIGRATIONS: &[&str] = &[
    // 1: the initial schema from ARCHITECTURE §4.
    r#"
    CREATE TABLE chats (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      title TEXT NOT NULL,
      provider TEXT NOT NULL,
      model TEXT NOT NULL,
      prompt_path TEXT,
      params TEXT NOT NULL DEFAULT '{}',
      headers TEXT NOT NULL DEFAULT '{}',
      preview_before_send INTEGER,
      pinned INTEGER NOT NULL DEFAULT 0,
      created_at INTEGER NOT NULL,
      updated_at INTEGER NOT NULL
    );
    -- list_chats adds id DESC as a tiebreaker; the index itself matches
    -- ARCHITECTURE §4.
    CREATE INDEX idx_chats_order ON chats(pinned DESC, updated_at DESC);

    CREATE TABLE messages (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      chat_id INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
      position INTEGER NOT NULL,
      role TEXT NOT NULL,
      content TEXT NOT NULL,
      provider TEXT, model TEXT,
      native TEXT,
      thinking TEXT,
      status TEXT NOT NULL DEFAULT 'ok',
      stop_reason TEXT,
      input_tokens INTEGER, output_tokens INTEGER,
      edited INTEGER NOT NULL DEFAULT 0,
      created_at INTEGER NOT NULL,
      UNIQUE (chat_id, position)
    );

    CREATE TABLE attachments (
      sha256 TEXT PRIMARY KEY, mime TEXT NOT NULL, ext TEXT NOT NULL,
      bytes INTEGER NOT NULL, width INTEGER, height INTEGER
    );

    CREATE TABLE message_attachments (
      message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
      sha256 TEXT NOT NULL REFERENCES attachments(sha256) ON DELETE CASCADE,
      ordinal INTEGER NOT NULL,
      filename TEXT NOT NULL,
      PRIMARY KEY (message_id, ordinal)
    );

    CREATE TABLE exchanges (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      chat_id INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
      message_id INTEGER REFERENCES messages(id) ON DELETE SET NULL,
      started_at INTEGER NOT NULL, finished_at INTEGER,
      request TEXT NOT NULL,
      edited INTEGER NOT NULL DEFAULT 0,
      status_code INTEGER,
      response_headers TEXT,
      response_raw TEXT,
      outcome TEXT
    );
    CREATE INDEX idx_exchanges_chat ON exchanges(chat_id, id);
    "#,
    // 2: token usage details, cost estimates and first-token timing (T41).
    r#"
    ALTER TABLE messages ADD COLUMN cached_tokens INTEGER;
    ALTER TABLE messages ADD COLUMN cache_write_tokens INTEGER;
    ALTER TABLE messages ADD COLUMN cache_write_1h_tokens INTEGER;
    ALTER TABLE messages ADD COLUMN reasoning_tokens INTEGER;
    ALTER TABLE messages ADD COLUMN cost_usd REAL;
    ALTER TABLE exchanges ADD COLUMN first_token_at INTEGER;
    ALTER TABLE exchanges ADD COLUMN cost_usd REAL;
    "#,
];
