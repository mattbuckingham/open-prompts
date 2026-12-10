# Task plan (Rust)

Work through tasks **in order, one per session and one PR each**, except where the dependency
list below allows parallel work. Feature IDs (F1.1 …) refer
to `PRODUCT_SPEC.md`. Follow "How to work" in `AGENTS.md` (branch `agent/t<n>-…`, PR to
`main`, checks = `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked`).
Agents do **not** edit this file; boxes and the Done log are updated after merge.

Prompt to give OpenCode for each task:

> Read AGENTS.md and docs/TASKS.md. Do task **T<n>** only, on a new `agent/` branch, following
> its steps and checks. Open a draft PR to main when the checks pass, then stop.

**Dependencies.** A task can start once everything it needs has merged. Tasks on the same line
can run in parallel; each still starts from the latest `main`.

- T2, T3, T4, T5 and T12 need T1.
- T6 needs T5. T7, T8 and T8a need T6 and can run together; **T8 merges after T7** (it adds
  `adapter_for`, which needs both adapters), so pull `main` and rebase T8 once T7 has merged.
- T9 needs T4, T7, T8 and T8a. Then T10 and T11 in order.
- T13 onwards needs T9, T10 and T12, and runs in order.

---

## Milestone 1 — Core library (no UI)

### [x] T1. Project skeleton
- `cargo init --name open-prompts`; `rust-toolchain.toml` (stable + rustfmt + clippy);
  `Cargo.toml` per ARCHITECTURE §11 (edition 2024, release profile, `[lints]`); add every
  dependency from the AGENTS.md stack table with the listed features; dev-deps wiremock,
  insta, tempfile, tokio (test macros). `.gitignore` (`/target`). Commit `Cargo.lock`.
- `main.rs` with `#![forbid(unsafe_code)]`, clap with `--version`, empty module files from the
  ARCHITECTURE §2 map, each with its `//!` doc comment.
- **Checks:** CI checks pass; `cargo run -- --version` prints the version.

### [x] T2. Paths, targets, config
- `paths.rs`, `target.rs`, `config.rs` per ARCHITECTURE §3 with defaults from PROVIDERS.md;
  `write_sample_config` (mode 0600 on Unix, creates `prompts/default.md`).
- **Tests:** F1.1–F1.7; `Target::parse("ollama:qwen3:8b")`; dict fields merge one level deep;
  `OPEN_PROMPTS_CONFIG` override.

### [x] T3. Storage
- `storage/` per ARCHITECTURE §4: migrations, chats, messages (positions, truncate, delete with
  renumbering, edit_assistant), exchanges, search, export (Markdown + JSON), vacuum.
- **Tests:** F2.1–F2.4; positions contiguous after truncate and single delete; cascades.

### [x] T4. Attachments and prompt files
- `attachments.rs` (signature sniffing, `imagesize`, sha256, copy into data dir, load bytes) and
  `prompts.rs` (create chat prompt file from default, read on demand, file info).
- **Tests:** F9.2, F9.3; F4.2–F4.4 at module level; missing file → error.

### [x] T5. Wire and SSE
- `wire.rs` (`WireRequest`, `masked()`, `body_for_sending()`, `to_curl()`) and `sse.rs`.
- **Tests:** F6.5, F6.6; SSE parser handles multi-line `data:`, comments, `[DONE]`, CRLF,
  an event split across network chunks.

### [x] T6. Provider trait + Anthropic
- `providers/mod.rs` (neutral types, `Adapter`, `Accumulator`; `adapter_for` moved to T8) and
  `providers/anthropic.rs`. Hand-write fixtures `anthropic_text.txt`, `anthropic_thinking.txt`,
  `anthropic_error.txt` from PROVIDERS.md.
- **Tests:** image + text body (F9.1); system omitted when `None`; `native` block list
  (text, thinking + signature, unknown block types kept); usage and stop reason; error event.

### [ ] T7. OpenAI-compatible adapter
- `providers/openai.rs`: `system_role`, string vs array content, data-URL images, reasoning
  delta keys, usage chunk, `[DONE]`. Fixtures `openai_text.txt`, `openai_usage.txt`.
- Add the `Accumulator::OpenAi` variant and its match arms in `providers/mod.rs`. Do **not**
  add `adapter_for`; T8 does.
- **Tests:** F9.1; developer vs system role; models parsing.

### [ ] T8. Gemini adapter
- `providers/gemini.rs`: URL with model and `alt=sse`, `x-goog-api-key`, `systemInstruction`,
  `inlineData`, parts accumulator keeping `thoughtSignature`, `promptFeedback`. Fixture `gemini_text.txt`.
- Add the `Accumulator::Gemini` variant, then `providers::adapter_for(ProviderType)` (ARCHITECTURE
  §5) with one arm per provider type and no fallback or panicking arm. **Merge after T7:** if
  T7 is still open, finish the adapter, then wait for T7 to merge and rebase before adding
  `adapter_for`.
- **Tests:** F9.1; native replay; models filtering and `models/` prefix stripping;
  `adapter_for` returns the matching adapter for every `ProviderType`.

### [ ] T8a. Size cleanup (no behaviour change)
- Split `config.rs` (about 1,000 non-test lines; `from_toml` about 120) and `storage/messages.rs`
  (about 710) by responsibility so each file is under ~400 non-test lines and each function under
  ~50 (AGENTS.md readability rules). For example: `config/` with `providers.rs` (built-in
  defaults), `load.rs` (parsing and merging) and `sample.rs` (`write_sample_config`); messages
  split into reads, writes and position/renumbering helpers. Keep the public API and the tests'
  behaviour the same; move tests next to the code they cover.
- `paths.rs` (and any other `#[allow(dead_code)]`): remove each allow that is no longer needed,
  and update the comment on any that remains to name the task that will use the item.
- **Checks:** CI checks pass with no test removed or weakened; `git diff --stat` shows moves and
  splits, not new logic. Can run in parallel with T7 and T8 (it doesn't touch `providers/`).

### [ ] T9. Engine
- `engine::assemble_request()` (ARCHITECTURE §6) and `engine::send()` (§7) with the shared
  client settings.
- **Tests (wiremock):** F4.1, F4.3, F4.5, F5.3, F6.1–F6.4, F3.5, F3.6; native replayed only
  for same provider+model and unedited messages; error turns skipped; cancel → `Stopped`
  with partial text.

### [ ] T10. Generations
- `generation.rs` (ARCHITECTURE §8): spawn, buffers, cancellation, `Finished` handoff, and the
  persistence function the UI loop calls (message + exchange in one transaction).
- **Tests:** F3.2 (two chats, slow wiremock streams); F3.4; F7.1, F7.2.

### [ ] T11. CLI
- Subcommands per F11 on top of the engine (`ask` with `-s`, `-p`, `-i`, `--dry-run`, `--save`).
- **Tests:** F11.1–F11.3; `ask` reads stdin; `log` prints a masked exchange.

## Milestone 2 — TUI foundation

### [x] T12. Terminal, event loop, App skeleton
- `tui/mod.rs` (raw mode, alternate screen, bracketed paste, kitty keyboard flags when
  supported, panic hook, redraw coalescing), `app.rs`, `action.rs`, `keymap.rs`, `effects.rs`,
  empty layout, Ctrl+Q quits, F1 help placeholder.
- **Tests:** `App::update` maps keys to actions; quitting sets `should_quit`; TestBackend
  snapshot of the empty layout at 120×40 and 80×24.

### [ ] T13. Chat list, header, model picker
- Sidebar (search, list, streaming indicator), header (title · target · prompt file info),
  first-run notice, new chat with model picker (suggestions + live lists via an effect),
  rename / pin / duplicate / delete / export from the list.
- **Tests:** F5.1, F5.2; list actions change the store; search filters; snapshots.

### [ ] T14. Conversation rendering
- `markdown.rs`, `highlight.rs` (lazy), `view/conversation.rs` (role line, collapsed thinking,
  status, image chips), scrolling, raw view toggle (Ctrl+R), render cache by `(id, width)`.
- **Tests:** markdown → Text unit tests (headings, lists, code, inline code, links); snapshots.

### [ ] T15. Prompt input, sending, streaming
- `ratatui-textarea` prompt (Enter / newline keys, F4 external editor), send → assemble →
  start generation, live message from the buffer, Esc stops, many chats streaming at once.
- **Tests:** F3.1, F3.3, F3.4 via `App::update` + wiremock; error reply rendered.

## Milestone 3 — Control

### [ ] T16. System prompt file workflow
- Ctrl+E opens the chat's prompt file in `$EDITOR`; header refreshes; palette actions to pick
  another file or none.
- **Tests:** file changed on disk between sends changes the request; missing file blocks send
  with a visible error and no HTTP request.

### [ ] T17. Params and headers editor
- `screens/params_editor.rs` (JSON in a textarea, validation, reserved keys), Ctrl+T;
  per-chat preview-before-send toggle.
- **Tests:** F6.3, F6.4 through `update()`; invalid JSON refused with a message.

### [ ] T18. Request preview and edit
- `screens/request_preview.rs` (F5): read-only URL and headers, editable body, Ctrl+S send
  edited, Ctrl+K keep as params, copy as curl; opens automatically when preview-before-send is on.
- **Tests:** F6.1, F6.2; exchange marked `edited`; Ctrl+K updates params.

### [ ] T19. Exchange log viewer
- `screens/exchange_log.rs` (Ctrl+L, and `l` on a reply): list + detail with raw response.
- **Tests:** lists exchanges in order with outcome; masked headers in detail; snapshot.

## Milestone 4 — History editing and images

### [ ] T20. Rewind and edit
- Message selection (Ctrl+Up/Down), `e` / `r` / `d` / `y` on user and assistant messages, edit
  mode in the prompt, confirmation dialog with counts.
- **Tests:** F8.1–F8.4.

### [ ] T21. Images in the TUI
- Ctrl+A path input with completion, bracketed-paste path detection, chips with remove, size
  warning, `o` opens an image, images restored when editing a user message.
- **Tests:** attach → send → native image block in the request; remove chip; F9.4.

## Milestone 5 — Polish and release

### [ ] T22. Palette, help, themes
- `screens/palette.rs` listing every `Action` (F10.1, test iterates `Action::all()`), full help
  screen, dark/light theme from config, chat export from the UI.
- **Tests:** every action has a palette entry and a help line; theme switch snapshot.

### [ ] T23. Startup speed and release config
- Add `--bench-startup` (time from process start to first frame, printed to stderr), make the
  startup path load only the chat list, confirm syntect loads lazily. Run `dist init` and commit
  `dist-workspace.toml` and Cargo metadata. **The generated `.github/workflows/release.yml` must
  go in a separate `human/` or `docs/` PR** (agents can't touch `.github/`); put its content in
  the PR description for Bucky.
- **Checks:** release build first frame < 100 ms with 1,000 chats (seed with a test helper);
  `dist plan` lists the five targets.

### [ ] T24. Live tests (user-run)
- `tests/live.rs` with `#[ignore]` tests: one text and one image request per provider.
- **Manual:** Bucky runs `OPEN_PROMPTS_LIVE=1 cargo test -- --ignored` with real keys, checks
  F10.2 at 100×30 and 80×24, and compares a preview with its logged exchange.

---

## Done log

<!-- One line per merged task: "T<n> — <date> — PR #<n> — <what changed>" -->
- T1 — 2026-12-10 — PR #2 — Cargo skeleton, module map with `//!` docs, `--version`.
- T2 — 2026-12-10 — PR #3 — `paths.rs`, `target.rs`, `config.rs` with provider defaults and `write_sample_config`.
- T3 — 2026-12-10 — PR #4 — SQLite storage: migrations, chats, messages, exchanges, search, export.
- T4 — 2026-12-10 — PR #5 — Attachment store and per-chat prompt files (blank default fallback in PR #6).
- T5 — 2026-12-10 — PR #7 — `WireRequest` (masking, placeholder expansion, curl export) and the SSE parser.
- T6 — 2026-12-10 — PR #10 — `Adapter` trait, neutral types and the Anthropic adapter; `adapter_for` deferred to T8.
- T12 — 2026-12-10 — PR #9 — Terminal setup and restore, event loop, `App` skeleton, empty layout snapshots (done before T7–T11).
