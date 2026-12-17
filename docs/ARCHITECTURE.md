# Architecture — open-prompts (Rust)

## 1. Shape of the system

```
 terminal ─▶ tui::run()  (one tokio task: the UI loop)
               │  owns: App state, Store (SQLite), Terminal
               │  select! { key/mouse/resize events, AppEvent channel, redraw tick }
               │
               ├─ engine::assemble_request()  ← the ONLY request builder (pure + file reads)
               ├─ generation::spawn()  ──▶ tokio task per streaming chat
               │                            reqwest stream → sse → adapter accumulator
               │                            sends AppEvent::Stream{chat_id, ..} back
               └─ view::draw(frame, &app)     pure rendering from state

 cli::run() ── uses the same engine, store and providers without the TUI
```

Rules:
- `providers/` are **pure**: they turn neutral data into URL/headers/JSON body, and SSE
  events into neutral events. No I/O.
- `engine::send()` is the only code that performs HTTP, with one shared `reqwest::Client`.
- **Single writer:** only the UI loop (or the CLI) touches SQLite. Generation tasks never
  hold a `Store`; they send results back as `AppEvent`s and the loop persists them.
- Rendering (`view/`) only reads `App`; all state changes happen in `App::update()`.

## 2. Module map

```
Cargo.toml  Cargo.lock  rust-toolchain.toml  dist-workspace.toml (cargo-dist, T23)
src/
  main.rs              //! parse CLI, build tokio runtime, dispatch; #![forbid(unsafe_code)]
  lib.rs               module tree; shared by the binary and tests/ (no startup code)
  paths.rs             config/data dirs (XDG on Unix, known folders on Windows)
  target.rs            Target { provider, model } parse/format ("ollama:qwen3:8b")
  config/
    mod.rs             Config, ProviderConfig, Settings, ConfigError; key resolution
    providers.rs       built-in provider defaults (the only place model IDs live)
    load.rs            parse the user TOML and merge it over the defaults
    sample.rs          write_sample_config (`open-prompts init`)
  storage/
    mod.rs             Store: open, migrate, transactions, vacuum_attachments
    schema.rs          SQL text + migrations keyed on PRAGMA user_version
    chats.rs           chat queries and search
    messages/          mod.rs (types), reads.rs, writes.rs, positions.rs (truncate, renumber)
    exchanges.rs       exchange log queries; masks secrets before they are stored
    export.rs          Markdown and JSON export
  attachments.rs       import image (sniff, sha256, dimensions, copy), load bytes
  prompts.rs           create/read system prompt files, file info
  wire.rs              WireRequest, masking, placeholder expansion, to_curl()
  sse.rs               line-based SSE parser (event/data/comment/blank line)
  engine/
    mod.rs             re-exports
    assemble.rs        assemble_request(), UserDraft, SendBlocked
    send.rs            new_client(), send(), AppEvent, SendOutcome
    models.rs          list_models()
    secrets.rs         the key and secret header values to redact from stored text
  generation/
    mod.rs             Generation registry, start/spawn per-chat tasks, persist on finish
  providers/
    mod.rs             Adapter trait, neutral types, Accumulator, adapter_for()
    anthropic.rs  openai.rs  gemini.rs   (each with a tests.rs beside it)
  cli/
    mod.rs             clap definitions and dispatch
    ask.rs  request.rs  send.rs          `ask` (dry run, unsaved and saved sends)
    report.rs          providers, models, chats, export, log
  test_support.rs      #[cfg(test)] helpers: test configs, stored chats
  tui/
    mod.rs             run(): terminal setup/restore, panic hook, event loop
    app.rs             App state; update(AppEvent | key) -> Vec<Effect>
    app/               input.rs (key → Action → state), mouse.rs (click/wheel → same
                       methods, T32), chat_list.rs, target.rs, send.rs, prompt_file.rs,
                       export.rs, params.rs, preview.rs, exchange_log.rs,
                       history.rs (message selection, edit mode), rewind.rs (rewind and
                       regenerate), images.rs (pending image chips), tests/ (one file per
                       submodule, shared helpers in tests/mod.rs)
    action.rs          Action enum (every user command), used by keymap and palette
    keymap.rs          key → Action per focus/screen
    effects.rs         Effect enum and perform(): send, list models, export, editor
    editor.rs          suspend terminal, run $VISUAL/$EDITOR, resume
    scenario.rs        #[cfg(test)] scenario harness: App + TestBackend + wiremock, key
                       sequences, screen snapshots with cursor/focus/status (T27a)
    clipboard.rs       copy routes: native tool (wl-copy/xclip/xsel/pbcopy), OSC 52, tmux (T45)
    markdown/          mod.rs, render.rs (pulldown-cmark → ratatui Text), wrap.rs
    highlight.rs       lazy syntect (OnceLock) for fenced code blocks; one syntect theme
                       per app theme (bundled, or vendored from themes/, T33)
    theme.rs           Theme enum + one const Palette per theme (dark, light,
                       gruvbox-dark, catppuccin-mocha, solarized-light), from `Settings::theme`
    themes/            vendored .tmTheme files (MIT, notice in each file), include_bytes!
    view/
      mod.rs           layout() -> PaneAreas (shared with mouse hit-testing), draw()
      sidebar.rs  header.rs  conversation.rs  prompt.rs  attachments.rs  footer.rs
    screens/           modal screens, each: state struct + handle_key + draw
      model_picker.rs  text_input.rs  confirm.rs  help.rs
      params_editor.rs  request_preview.rs  exchange_log.rs  attach_path.rs  palette.rs
                       (request_preview/ and exchange_log/ hold their tests.rs)
tests/
  fixtures/sse/        anthropic_text.txt, anthropic_thinking.txt, anthropic_error.txt,
                       openai_text.txt, openai_usage.txt, deepseek_reasoning.txt,
                       gemini_text.txt
  fixtures/images/     tiny.png, tiny.jpg, jpeg_named.png
  cli.rs               runs the built binary against wiremock (F11)
  live.rs              #[ignore] live provider tests (T24)
  startup.rs           `--bench-startup` and the first-frame budget (T23)
  tmux.rs              #[ignore] real-terminal smoke tests in tmux against wiremock (T27a)
```

Unit tests live next to the code: in `#[cfg(test)] mod tests` for a small file, or in a
`tests.rs` beside a module directory (`engine/tests.rs`, `providers/anthropic/tests.rs`) when
the tests would push the file past ~400 lines. Integration tests in `tests/` go through
`lib.rs` or the built binary.

## 3. Config (`config/`)

```rust
pub enum ProviderType { Anthropic, OpenAi, Gemini }   // serde: "anthropic" | "openai" | "gemini"

pub struct ProviderConfig {
    pub name: String,
    pub provider_type: ProviderType,           // TOML key: type
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
    pub base_url: String,                      // default per type (PROVIDERS.md)
    pub default_model: Option<String>,
    pub models: Vec<String>,                   // picker suggestions
    pub default_params: serde_json::Map<String, Value>,  // copied into new chats
    pub headers: BTreeMap<String, String>,     // sent on every request
    pub system_role: String,                   // OpenAI type: "system" | "developer"
    pub local: bool,
    pub enabled: bool,
}
// fn resolved_api_key(&self) -> Option<String>  (env var wins over file)
// fn is_configured(&self) -> bool               (enabled && (local || key present))

pub struct Settings {
    pub default_target: String,                // "anthropic:claude-opus-5-5"
    pub prompts_dir: PathBuf,                  // <config_dir>/prompts
    pub default_prompt_file: PathBuf,          // <prompts_dir>/default.md
    pub preview_before_send: bool,             // false
    pub log_bodies: bool,                      // true
    pub image_warn_bytes: u64,                 // 5_000_000
    pub theme: String,                         // "dark" | "light" | "gruvbox-dark" | … (F10)
    pub clipboard: ClipboardMode,              // Auto | Osc52 | Command (T45)
    pub clipboard_command: Option<Vec<String>>,// argv, text on stdin
}
```

`config/models.rs` (T41) adds `Config.models: BTreeMap<String, ModelInfo>`, keyed by target
string, from `[models."provider:model"]`: `context_window: Option<u64>` and a `Prices` struct
(`input`, `output`, `cache_read`, `cache_write`, `cache_write_1h`, all `Option<f64>` USD per
million tokens) plus `long_prompt: Option<LongPrompt { over: u64, prices: Prices }>`. Built-in
values (PROVIDERS.md § Usage and cost) merge key by key under the user's table, like providers.

Loading: parse the user TOML into a loose `toml::Table`, then for each provider merge field
by field over the built-in default of the same name (`default_params` and `headers` merge one
level deep), then convert to the structs. Unknown `type` → error naming the provider.
Unknown fields and sections are errors too. `base_url` must be an absolute http(s) URL with no
credentials in it. An OpenAI-type provider with no `system_role` gets `developer` when its host
is `api.openai.com`, otherwise `system`.

Paths (`paths.rs`): config `$XDG_CONFIG_HOME/open-prompts` (default `~/.config/open-prompts`),
data `$XDG_DATA_HOME/open-prompts` (default `~/.local/share/open-prompts`). On macOS use the
same XDG-style paths (power users expect `~/.config`). On Windows use `%APPDATA%\open-prompts`.
`OPEN_PROMPTS_CONFIG` overrides the config file path.

## 4. Storage (`storage/`)

Same schema on every platform; `rusqlite` with `bundled`. `PRAGMA foreign_keys = ON` and
`PRAGMA journal_mode = WAL` on open. Migrations are a `const MIGRATIONS: &[&str]` applied in
order based on `PRAGMA user_version`.

```sql
CREATE TABLE chats (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  title TEXT NOT NULL,
  provider TEXT NOT NULL,
  model TEXT NOT NULL,
  prompt_path TEXT,                  -- NULL = no system prompt
  params TEXT NOT NULL DEFAULT '{}', -- JSON object, provider-native body fields
  headers TEXT NOT NULL DEFAULT '{}',
  preview_before_send INTEGER,       -- NULL = use global setting
  pinned INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,       -- unix millis
  updated_at INTEGER NOT NULL
);
CREATE INDEX idx_chats_order ON chats(pinned DESC, updated_at DESC);

CREATE TABLE messages (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  chat_id INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,         -- 0,1,2… contiguous within a chat
  role TEXT NOT NULL,                -- 'user' | 'assistant'
  content TEXT NOT NULL,             -- display text
  provider TEXT, model TEXT,         -- assistant: who produced it (model as reported)
  native TEXT,                       -- assistant: JSON of provider-native content to replay
  thinking TEXT,                     -- assistant: visible reasoning text, if any
  status TEXT NOT NULL DEFAULT 'ok', -- ok | error | stopped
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
  sha256 TEXT NOT NULL REFERENCES attachments(sha256),
  ordinal INTEGER NOT NULL,
  filename TEXT NOT NULL,
  PRIMARY KEY (message_id, ordinal)
);

CREATE TABLE exchanges (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  chat_id INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  message_id INTEGER REFERENCES messages(id) ON DELETE SET NULL,
  started_at INTEGER NOT NULL, finished_at INTEGER,
  request TEXT NOT NULL,             -- JSON {method,url,headers(masked),body(placeholders)}
  edited INTEGER NOT NULL DEFAULT 0,
  status_code INTEGER,
  response_headers TEXT,
  response_raw TEXT,                 -- raw SSE text / error body (NULL if log_bodies=false)
  outcome TEXT                       -- ok | error | stopped
);
CREATE INDEX idx_exchanges_chat ON exchanges(chat_id, id);
```

Migration 2 (T41) adds usage and cost columns. `messages`: `cached_tokens`,
`cache_write_tokens`, `cache_write_1h_tokens`, `reasoning_tokens` (INTEGER) and `cost_usd`
(REAL, NULL when unpriced). `exchanges`: `first_token_at` (INTEGER, unix millis of the first
text or thinking delta) and `cost_usd` (REAL). The reply shows its message's figures; the
chat's "spent" is `SUM(exchanges.cost_usd)`, so rewound and regenerated replies still count.

Key operations (all in one transaction where they touch several rows):
- `truncate_after(chat, position)` / `count_after(chat, position)` — rewind.
- `delete_message(id)` renumbers later positions to keep them contiguous.
- `edit_assistant(id, text)` sets `edited = 1, native = NULL`.
- `search_chats(query)`: `LEFT JOIN messages`, `LIKE` on title and content, `DISTINCT`, pinned first.
- `vacuum_attachments()` removes attachment rows/files no message references.
- `Store::open_in_memory()` for tests.
- Chat headers whose name looks like a credential (`wire::is_secret_header`) are refused
  (`StorageError::SecretHeader`); keys belong in the provider config.
- `record_generation` stores the reply and finishes the exchange in one transaction. It masks
  the provider's key and secret header values (from `engine::secrets_for`) wherever they
  appear in the stored message text, response headers and raw response.

Startup: load only `id, title, provider, model, pinned, updated_at` for the chat list.
Load a chat's messages when it is opened.

## 5. Providers (`providers/`)

```rust
/// Neutral message parts. Image bytes are loaded only when a request is rendered for sending.
pub enum Part { Text(String), Image { sha256: String, mime: String } }

pub struct Turn {
    pub role: Role,                    // User | Assistant
    pub parts: Vec<Part>,
    pub native: Option<serde_json::Value>, // provider-native content to replay verbatim
}

pub struct BuildInput {
    pub model: String,
    pub system: Option<String>,        // None → omit system field
    pub turns: Vec<Turn>,
}

pub struct BuiltRequest { pub url: String, pub headers: Vec<(String, String)>, pub body: Value }

pub enum StreamEvent {
    TextDelta(String),
    ThinkingDelta(String),
    Usage { input_tokens: Option<u64>, output_tokens: Option<u64> },
    Stop { reason: String, details: Option<Value> },
    ProviderError(Value),              // in-stream error JSON, verbatim
}

pub trait Adapter {
    fn reserved_body_keys(&self) -> &'static [&'static str];
    fn build(&self, provider: &ProviderConfig, input: &BuildInput) -> BuiltRequest; // no auth
    fn auth_headers(&self, api_key: &str) -> Vec<(String, String)>;
    fn new_accumulator(&self) -> Accumulator;      // enum, one variant per provider
    fn models_url(&self, provider: &ProviderConfig) -> String;
    fn parse_models(&self, json: &Value) -> Vec<String>;
}

/// Collects SSE events into StreamEvents and, at the end, the `native` JSON to store.
pub enum Accumulator { Anthropic(AnthropicAcc), OpenAi(OpenAiAcc), Gemini(GeminiAcc) }
// fn on_sse(&mut self, event: &SseEvent) -> Vec<StreamEvent>
// fn finish(self) -> Finished { text, thinking, native: Option<Value>, usage, stop_reason }

pub fn adapter_for(t: ProviderType) -> &'static dyn Adapter   // the only dyn in the codebase
```

## 6. Request assembly (`engine::assemble_request`) — the single source of truth

```rust
pub fn assemble_request(config: &Config, store: &Store, chat: &Chat,
                        draft: Option<&UserDraft>) -> Result<WireRequest, SendBlocked>
```

1. **System prompt:** if `chat.prompt_path` is set, read the file now (UTF-8, no cache).
   Missing/unreadable → `SendBlocked::PromptFile { path, reason }`. Whitespace-only → `None`.
2. **Turns:** all messages by `position` (+ the draft). Skip `status = error`. Keep `stopped`.
   Attach an assistant message's `native` **only if** its provider and model equal the chat's
   and it is not `edited`; otherwise send its text. Never merge, reorder or rewrite turns.
3. **Body:** `adapter.build()` writes the app-owned fields; then the chat's `params` object is
   **deep-merged on top** (raw passthrough; objects merge recursively, other values replace).
   Params containing a reserved key → `SendBlocked::ReservedKey`. A chat whose provider is not
   in the config → `SendBlocked::UnknownProvider`.

   | type | reserved body keys |
   |---|---|
   | anthropic | `model`, `messages`, `system`, `stream` |
   | openai | `model`, `messages`, `stream` |
   | gemini | `contents`, `systemInstruction` (model and streaming are in the URL) |

4. **Headers**, in this order: `content-type: application/json`, `accept: text/event-stream`,
   `user-agent: open-prompts/<version>`, provider `headers`, chat `headers`, auth headers.
   The shared `reqwest::Client` is built with **no default headers**, no gzip/brotli features,
   `redirect::Policy::none()`, no proxy auto-detection unless `HTTPS_PROXY` is set. The preview
   lists these headers plus a note that `host` and `content-length` are added by the HTTP layer.
5. Result: `WireRequest { method, url, headers, body }` where image data is a placeholder
   string `$attachment:<64 hex sha256>` inside string values (for OpenAI it sits inside a
   `data:` URL).
   - `WireRequest::masked()` → copy with credential-looking header values masked. One
     predicate, `wire::is_secret_header`, decides which headers count: `authorization`,
     `proxy-authorization`, cookies, and any name containing `api-key`, `auth`, `token`,
     `secret`, `credential` or `password`, or ending in `-key` (so `x-api-key` and
     `x-goog-api-key` are covered). There is no per-provider list. The body is not masked:
     the preview must equal what is sent.
   - `WireRequest::body_for_sending(&attachments)` → `String` with every placeholder replaced
     by base64 (standard alphabet, no line breaks).
   - `wire.to_curl(key_env, key)` → runnable command using `"$ENV_VAR"`. `key` is the resolved
     key, used only to find the header that carries it (it never appears in the output); other
     secret headers are masked. It refuses a body that still has placeholders (use
     `to_curl_with_body(key_env, key, &body_for_sending(..))` for images) and refuses when the
     key appears in the URL, the body or a non-secret header.

**Preview edit path:** the preview shows `masked()` with the body pretty-printed. The user
edits the body only (URL and headers are read-only in v1). On send, parse the edited text as
JSON, require an object, expand placeholders, and send with the real headers. Mark the
exchange `edited`.

## 7. Sending (`engine::send`) and SSE (`sse.rs`)

```rust
pub async fn send(client: &reqwest::Client, wire: &WireRequest, body: String,
                  accumulator: Accumulator, cancel: CancellationToken,
                  events: mpsc::UnboundedSender<AppEvent>, chat_id: ChatId) -> SendOutcome
```

- `client.post(url).headers(..).body(body).send()`; timeouts: connect 10 s, read idle 600 s.
  **No retries.**
- Status ≥ 400: read the whole body, outcome `Error { status, body }`; message shown to the
  user is `HTTP <status>: <body>`.
- Otherwise read `response.bytes_stream()`, split into lines (handle `\r\n`), feed the SSE
  parser; append every raw line to the exchange's raw buffer. For each complete SSE event,
  call `accumulator.on_sse()` and forward the resulting `StreamEvent`s as
  `AppEvent::Stream { chat_id, event }`.
- `tokio::select!` on `cancel.cancelled()` each iteration: on cancel, drop the response and
  return `Stopped` with what has been accumulated.
- SSE parser: `event:` sets the type, `data:` lines join with `\n`, `:` lines are comments,
  a blank line dispatches. OpenAI's `data: [DONE]` ends the stream.

## 8. Concurrency (`generation/`)

```rust
pub struct Generation {
    pub chat_id: ChatId,
    pub cancel: CancellationToken,
    pub text: String,          // received so far (for re-attaching the view)
    pub thinking: String,
    pub exchange_id: i64,
}
pub struct Generations { by_chat: HashMap<ChatId, Generation> }
```

- `Effect::Send`: `App::prepare_send` (UI loop) assembles the request, saves the user message
  and inserts the exchange row (masked request); then `generation::start` creates the
  `Generation` and `tokio::spawn`s the `send()` future. It refuses if the chat is already
  streaming. The `Generation` also keeps the task's `JoinHandle`, so a task that dies without
  reporting (`has_ended()`) does not lock the chat.
- The UI loop applies each `AppEvent::Stream` to `Generation.text/thinking` (so switching chats
  loses nothing) and requests a redraw. The conversation view for a chat renders the stored
  messages plus, if a generation exists, a live assistant message from the buffer.
- `AppEvent::Finished { chat_id, outcome }`: the loop inserts the assistant message (text,
  thinking, native, usage, stop reason, status) and updates the exchange (status, headers,
  raw, outcome, message_id) in one transaction (`Store::record_generation`), then removes the
  `Generation`.
- Esc → `generation.cancel.cancel()`.
- Any number of chats can stream at once; each is one lightweight task.

## 9. TUI (`tui/`)

**Event loop** (`tui::run`): enter raw mode + alternate screen; enable bracketed paste and,
when supported, the kitty keyboard protocol (`PushKeyboardEnhancementFlags`) so Shift+Enter is
detectable; enable mouse capture unless `settings.mouse` is false (F10, T32); install a panic
hook that restores the terminal. Then:

```rust
loop {
    if app.needs_redraw { terminal.draw(|f| view::draw(f, &app))?; app.needs_redraw = false; }
    let input = tokio::select! {
        Some(ev) = term_events.next() => Input::Terminal(ev?),   // crossterm EventStream
        Some(ev) = app_events.recv()  => Input::App(ev),
    };
    let effects = app.update(input);     // pure state change
    effects::perform(effects, &mut app, &ctx);   // spawns tasks; runs the editor inline
    if app.should_quit { break; }
}
```

Coalesce redraws: stream deltas set `needs_redraw`; draw at most every ~16 ms while streaming
(use a `tokio::time::interval` branch in the `select!`).

**Elm-style state:** `App` holds the chat list, the open chat (messages loaded), focus, the
modal screen stack, the prompt `TextArea`, pending attachments, `Generations`, status
messages. `App::update` maps keys through `keymap` to an `Action`, then each `Action` to
state changes and `Effect`s. Today they are `Send`, `ListModels { provider }`,
`ExportChat { chat_id }`, `EditPrompt`, `EditPromptFile { path }` and `Quit`; later tasks add
`CopyToClipboard(text)` (T20) and `OpenImage(path)` (T25). Stopping a stream needs no effect:
`update` cancels the chat's `Generation` token directly. This keeps every
behaviour testable without a terminal.

**Rendering:** `view::draw` lays out header / sidebar / conversation / attachment chips /
prompt / footer. Markdown is converted once per message and cached by `(message_id, width)`
in `App`; the live message is re-rendered on redraw. Code blocks highlight through the lazy
syntect set; until it has loaded (first use spawns a blocking task), show unhighlighted code.

**Keys:** Enter sends. Newline: Shift+Enter (kitty protocol), Alt+Enter, or Ctrl+J. Terminals
without the kitty protocol report Shift+Enter as Enter, so the help screen must say so.

**External editor** (`editor.rs`): leave the alternate screen and raw mode, run
`$VISUAL` / `$EDITOR` / `vi` with `std::process::Command` (blocking is fine; the UI is
suspended), restore, force a full redraw. Streams keep running in the background meanwhile.

**Command palette:** `screens/palette.rs` lists every `Action` with a title and key, filtered
by substring as you type. Adding an `Action` variant without a palette entry is a test failure
(iterate `Action::all()`).

## 10. Testing

- **Pure logic** (config merge, target parsing, masking, placeholder expansion, SSE parser,
  adapters' `build` and accumulators, markdown rendering): unit tests next to the code.
- **Storage:** `Store::open_in_memory()`.
- **HTTP:** `wiremock::MockServer`; set the provider's `base_url` to `server.uri()`. Respond
  with `ResponseTemplate::new(200).insert_header("content-type", "text/event-stream")
  .set_body_string(fixture)`; for slow streams use `.set_delay()` or a custom responder that
  writes chunks. Assert on `server.received_requests()` (count, headers, JSON body).
- **App behaviour:** drive `App::update()` with synthetic key events and `AppEvent`s; assert
  on state and returned `Effect`s. For streaming tests, run the real `send()` against wiremock
  and feed its `AppEvent`s into `update()`.
- **Rendering:** `ratatui::backend::TestBackend` at 120×40 and 80×24, snapshot the buffer with
  `insta::assert_snapshot!`.
- **Scenarios** (`tui/scenario.rs`, T27a): the real `App` on a `TestBackend`, with wiremock as
  every provider, driven by key sequences (`keys("ctrl+n enter")`, `type_text`), then snapshot
  `screen()`: the buffer plus the cursor position, the focused pane and the status line. Use
  this for anything a user does in more than one key press. **A TUI bug fix comes with a
  scenario that fails before the fix.**
- **Real terminal** (`tests/tmux.rs`, `#[ignore]`, Linux, needs tmux): the built binary in a
  detached tmux session against wiremock, for what a `TestBackend` can't show (startup and
  restore, suspending for `$EDITOR`). Run with `cargo test --test tmux -- --ignored`.
- **Live tests:** `tests/live.rs` with `#[ignore]`, run by the user with
  `OPEN_PROMPTS_LIVE=1 cargo test -- --ignored`: one text request and one image request per
  provider. Use the output to refresh SSE fixtures if formats change.

## 11. Build and release

`Cargo.toml`:

```toml
[package]
name = "open-prompts"
edition = "2024"
license = "MIT OR Apache-2.0"

[[bin]]
name = "open-prompts"
path = "src/main.rs"

[profile.release]
lto = "thin"
codegen-units = 1
strip = true
panic = "unwind"      # keep unwind so the panic hook can restore the terminal

[lints.rust]
unsafe_code = "forbid"

[lints.clippy]
unwrap_used = "warn"
expect_used = "warn"
```

Release with **cargo-dist**: `dist init` generates `dist-workspace.toml` and a GitHub Actions
workflow; targets `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`,
`x86_64-apple-darwin`, `aarch64-apple-darwin`, `x86_64-pc-windows-msvc`; installers `shell`
and `powershell`. Pushing a `vX.Y.Z` tag builds and publishes the release. CI also runs
fmt, clippy and tests on every push.
