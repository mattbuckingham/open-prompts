# Task plan (Rust)

Work through tasks **in order, one per session and one PR each**, except where the dependency
list below allows parallel work. Feature IDs (F1.1 …) refer
to `PRODUCT_SPEC.md`. Follow "How to work" in `AGENTS.md` (branch `agent/t<n>-…`, PR to
`main`, checks = `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked`).
Agents tick the task and add its Done log line in the same PR that does the work.

Prompt to give OpenCode for each task:

> Read AGENTS.md and docs/TASKS.md. Do task **T<n>** only, on a new `agent/` branch, following
> its steps and checks. Tick the task and add its Done log line in that PR, open it as a draft
> to main when the checks pass, then stop.

**Dependencies.** A task can start once everything it needs has merged. Tasks on the same line
can run in parallel; each still starts from the latest `main`.

- T2, T3, T4, T5 and T12 need T1.
- T6 needs T5. T7, T8 and T8a need T6 and can run together; **T8 merges after T7** (it adds
  `adapter_for`, which needs both adapters), so pull `main` and rebase T8 once T7 has merged.
- T9 needs T4, T7, T8 and T8a. Then T10 and T11 in order.
- T13 onwards needs T9, T10 and T12, and runs in order.
- **Cleanup (from the 2026-12-10 code review):** T16b needs T16 and must merge **before T17**:
  it reshapes `tui/app/input.rs`, `tui/app/tests.rs` and the keymap, which T17–T22 all extend.
  T17 onwards needs T16b. T16a needs T16 and touches no `tui/` file, so it can run alongside
  T16b and T17–T20; T21 needs T16a (it calls `attachments::import`).
- T24's tests are merged; its manual step is Bucky's and can happen at any time.
- **Fix-ups (from the 2026-12-10 final review):** T25 and T26 need T23. Both touch
  `tui/app/`, so run them in order: T25 first (it fixes a bug), then T26.
- **Providers:** T27 (DeepSeek) needs T23. It touches no `tui/` or `storage/` file, so it can
  run alongside T25 and T26.
- **Bug fixes (from the 2026-12-12 bug hunt):** T27a (UI scenario tests) needs T27 and goes
  before all of them: T28–T31 need T27a, because each fix comes with a scenario test. T28 goes
  first after T27a: it unblocks the README's pop-up screenshots. T29 touches the same
  `tui/view/` and `tui/app/` files as T28, so it starts once T28 has merged. T30 touches only
  `cli/` and `wire.rs`, so it can run alongside T28 and T29 once T27a has merged. T31 starts
  once T29 has merged. **T26 waits for T28 and T29** (all three reshape the same TUI code).
- **Mouse support:** T32 needs T27a (its tests are scenarios) and goes **last among the TUI
  tasks**: it starts once T26, T29 and T31 have merged. It changes input routing and focus
  (T29), adds a handler beside the key handlers T26 reshapes, and adds clicks for the
  thinking key from T31.
- **Themes:** T33 needs T28 (it extends T28's light syntect fix) and T27a (its tests are
  scenarios). It touches `tui/theme.rs`, `tui/highlight.rs`, `tui/markdown/render.rs`, the
  config sample and `Cargo.toml`, so it can run alongside T29–T32. If another open task adds a
  colour to `tui/theme.rs` (T29's focused border, for example), whichever merges second adds
  that colour to every palette.
- **Comment cleanup:** T34a (everything outside `tui/`, `cli/`, `wire.rs`,
  `storage/messages/` and `config/sample.rs`) needs nothing and can run alongside any task
  above, because no open task touches those files; if one in flight does, leave that file for
  T34b. T34b (the rest) goes **after every other open task has merged** (T26, T28–T32, T33,
  T35, T36, T37 and any later TUI task), since those all rewrite the same files.
  The matching `.github/review/standards.md` change is already merged (PR #46).
- **CLI output:** T35 needs nothing open and can run alongside T32 and T33. It touches
  `cli/report.rs`, `cli/mod.rs`, `config/mod.rs` and `tests/cli.rs`. `config/mod.rs` is also
  in T34a's scope: if both are in flight, whichever merges second rebases.
- **Scrolling:** T37 needs T32 (PR #54), because both change `tui/app.rs` and the
  conversation view. It goes **before T36**, which documents T37's keys in the footer and help.
- **Key discoverability:** T36 needs T32 (PR #54) and T37: T32 makes the help screen scroll, adds its
  Mouse note and draws the "+ New chat" labels that T36's empty-state text sits beside. T36
  touches `tui/keymap.rs`, `tui/action.rs`, `tui/view/`, `tui/screens/` and `tui/app/`, so it
  runs after T32 but alongside T33 (theme files) and T35 (CLI files).
- **Ideas from OpenCode:** T41 needs T38 (both change how `generation/` saves a reply). It
  touches `providers/`, `config/`, `storage/`, `generation/` and the sidebar, header and
  conversation views, so it can run alongside T40 but shares `tui/view/` with T39: whichever
  merges second rebases. T42 needs T41 (both draw in the sidebar and the chat list).
- **Mouse fixes:** T43 needs nothing open and should go **before T41 and T42**: it fixes clicks
  that look like they do nothing, and it touches `tui/app/mouse.rs`, `tui/app/chat_list.rs`,
  `tui/view/sidebar.rs`, `tui/view/conversation.rs`, `tui/view/header.rs` and the list pop-ups
  in `tui/screens/`, which T41 and T42 also change. If they are already in flight, whichever
  merges second rebases. It can run alongside T40 (CLI files and `tests/tmux.rs`; if both add
  tmux tests, the second rebases).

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

### [x] T7. OpenAI-compatible adapter
- `providers/openai.rs`: `system_role`, string vs array content, data-URL images, reasoning
  delta keys, usage chunk, `[DONE]`. Fixtures `openai_text.txt`, `openai_usage.txt`.
- Add the `Accumulator::OpenAi` variant and its match arms in `providers/mod.rs`. Do **not**
  add `adapter_for`; T8 does.
- **Tests:** F9.1; developer vs system role; models parsing.

### [x] T8. Gemini adapter
- `providers/gemini.rs`: URL with model and `alt=sse`, `x-goog-api-key`, `systemInstruction`,
  `inlineData`, parts accumulator keeping `thoughtSignature`, `promptFeedback`. Fixture `gemini_text.txt`.
- Add the `Accumulator::Gemini` variant, then `providers::adapter_for(ProviderType)` (ARCHITECTURE
  §5) with one arm per provider type and no fallback or panicking arm. **Merge after T7:** if
  T7 is still open, finish the adapter, then wait for T7 to merge and rebase before adding
  `adapter_for`.
- **Tests:** F9.1; native replay; models filtering and `models/` prefix stripping;
  `adapter_for` returns the matching adapter for every `ProviderType`.

### [x] T8a. Size cleanup (no behaviour change)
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

### [x] T9. Engine
- `engine::assemble_request()` (ARCHITECTURE §6) and `engine::send()` (§7) with the shared
  client settings.
- **Tests (wiremock):** F4.1, F4.3, F4.5, F5.3, F6.1–F6.4, F3.5, F3.6; native replayed only
  for same provider+model and unedited messages; error turns skipped; cancel → `Stopped`
  with partial text.

### [x] T10. Generations
- `generation.rs` (ARCHITECTURE §8): spawn, buffers, cancellation, `Finished` handoff, and the
  persistence function the UI loop calls (message + exchange in one transaction).
- **Tests:** F3.2 (two chats, slow wiremock streams); F3.4; F7.1, F7.2.

### [x] T11. CLI
- Subcommands per F11 on top of the engine (`ask` with `-s`, `-p`, `-i`, `--dry-run`, `--save`).
- **Tests:** F11.1–F11.3; `ask` reads stdin; `log` prints a masked exchange.

## Milestone 2 — TUI foundation

### [x] T12. Terminal, event loop, App skeleton
- `tui/mod.rs` (raw mode, alternate screen, bracketed paste, kitty keyboard flags when
  supported, panic hook, redraw coalescing), `app.rs`, `action.rs`, `keymap.rs`, `effects.rs`,
  empty layout, Ctrl+Q quits, F1 help placeholder.
- **Tests:** `App::update` maps keys to actions; quitting sets `should_quit`; TestBackend
  snapshot of the empty layout at 120×40 and 80×24.

### [x] T13. Chat list, header, model picker
- Sidebar (search, list, streaming indicator), header (title · target · prompt file info),
  first-run notice, new chat with model picker (suggestions + live lists via an effect),
  rename / pin / duplicate / delete / export from the list.
- **Tests:** F5.1, F5.2; list actions change the store; search filters; snapshots.

### [x] T14. Conversation rendering
- `markdown.rs`, `highlight.rs` (lazy), `view/conversation.rs` (role line, collapsed thinking,
  status, image chips), scrolling, raw view toggle (Ctrl+R), render cache by `(id, width)`.
- **Tests:** markdown → Text unit tests (headings, lists, code, inline code, links); snapshots.

### [x] T15. Prompt input, sending, streaming
- `ratatui-textarea` prompt (Enter / newline keys, F4 external editor), send → assemble →
  start generation, live message from the buffer, Esc stops, many chats streaming at once.
- **Tests:** F3.1, F3.3, F3.4 via `App::update` + wiremock; error reply rendered.

## Cleanup (from the 2026-12-10 code review)

No new features. Keep every acceptance test passing; a test may be deleted only when the code
it covers is deliberately removed, and the PR lists each deleted test with the reason.

### [x] T16a. Simplify file handling and small leftovers (no `tui/` changes)
- `attachments.rs` (about 360 non-test lines, 14 error variants, `import` about 66 lines):
  rewrite `import` as one plain pass. Check the size from metadata, read the file into memory
  once (images are small; the size warning is F9.4), hash it, `sniff` the header, get the
  dimensions with `imagesize::blob_size`, then write `<sha256>.<ext>` with `create_new`. If the
  file already exists, read it and compare its hash: same → no-op, different → `Conflict`.
  Remove the second hash pass and the `SourceChanged` check, `compare_entry` /
  `files_equal` / `recovery_after_create`, the `checked_add` byte counter, the separate
  `u32` dimension overflow errors and the `NotRegularFile` case (`create_new` already refuses
  to follow an existing symlink). Keep: signature sniffing, never re-encoding, content
  addressing, `load` verifying the hash, and refusing a path that is not a valid reference.
  Aim for about 6 error variants and under 200 non-test lines.
- `config/sample.rs`: `init --force` writes the file in place (truncate, mode 0600 on Unix).
  Remove the temp-sibling name, the process-id counter and the directory `fsync`.
- `paths.rs`: remove `state_dir` and its `#[allow(dead_code)]`. No feature reads it, and
  PRODUCT_SPEC names no state directory. Update ARCHITECTURE §3 if the wording changes.
- Provider tests: move the copies of `text_turn` and `events_in` from the three
  `providers/*/tests.rs` into `test_support.rs`.
- **Checks:** CI checks pass. F9.2, F9.3 and the importer's own tests for sniffing,
  JPEG-named-PNG, non-images, re-import and conflicting bytes still pass. `wc -l` shows
  `attachments.rs` and `config/sample.rs` smaller. No behaviour visible in the TUI or CLI changes.

### [x] T16b. TUI tidy-up and chat-list keys from the spec
- **Keys (Bucky chose the spec on 2026-12-10):** bind the chat list as PRODUCT_SPEC §F10 says.
  **Ctrl+F** focuses the sidebar search box. In the list, when the search box is not focused,
  **r** renames, **p** pins, **c** duplicates, **d** deletes and **x** exports. Typing filters
  only while the search box is focused, and Esc leaves it. Remove the global F2, Ctrl+P,
  Ctrl+D and Ctrl+X bindings and Delete in the conversation pane (T20 gives `d` on a selected
  message its own meaning). This leaves **Ctrl+P** free for the palette in T22. Update the
  footer hints and help text to match.
- Split `App::apply` (`tui/app/input.rs`, about 104 lines) so each arm is one call or a
  one-line state change: move the six scroll arms into `fn scroll(&mut self, action)` and keep
  the chat-list arms calling the helpers in `chat_list.rs`. T17–T22 add arms here, so the
  pattern needs to be in place first. Also split `handle_key` (about 60 lines) and
  `view::sidebar::draw` (about 77) under ~50 lines each.
- Split `tui/app/tests.rs` (about 1,360 lines) into files that match `tui/app/`'s submodules
  (for example `tests/chat_list.rs`, `tests/send.rs`, `tests/prompt_file.rs`,
  `tests/scroll.rs`), with the shared helpers in `tests/mod.rs`.
- Remove the duplicates: one `push_unique` (it is in both `app/target.rs` and
  `screens/model_picker.rs`), and call `markdown::wrap_text` directly instead of the
  pass-through `wrap_line` in `view/conversation.rs`.
- Coverage (measured with `cargo llvm-cov`): `tui/effects.rs` 51 %, `tui/screens/text_input.rs`
  57 % and `tui/screens/model_picker.rs` 70 % of lines. Add `update()`-level tests for the
  picker's and the text input's keys, and `effects::perform` tests for `ExportChat` and
  `ListModels` (success and failure, against wiremock and a temp dir).
- **Checks:** CI checks pass. New keymap tests for Ctrl+F and each list letter, plus a test
  that typing a letter in the focused search box filters instead of acting. Snapshots change
  only in the footer and help text. No function in `tui/app/` or `tui/view/` over ~50 lines
  (`clippy::too_many_lines` with threshold 50 reports nothing there).

## Milestone 3 — Control

### [x] T16. System prompt file workflow
- Ctrl+E opens the chat's prompt file in `$EDITOR`; header refreshes; palette actions to pick
  another file or none.
- **Tests:** file changed on disk between sends changes the request; missing file blocks send
  with a visible error and no HTTP request.

### [x] T17. Params and headers editor
- `screens/params_editor.rs` (JSON in a textarea, validation, reserved keys), Ctrl+T;
  per-chat preview-before-send toggle.
- **Tests:** F6.3, F6.4 through `update()`; invalid JSON refused with a message.

### [x] T18. Request preview and edit
- `screens/request_preview.rs` (F5): read-only URL and headers, editable body, Ctrl+S send
  edited, Ctrl+K keep as params, copy as curl; opens automatically when preview-before-send is on.
- **Tests:** F6.1, F6.2; exchange marked `edited`; Ctrl+K updates params.

### [x] T19. Exchange log viewer
- `screens/exchange_log.rs` (Ctrl+L, and `l` on a reply): list + detail with raw response.
- **Tests:** lists exchanges in order with outcome; masked headers in detail; snapshot.

## Milestone 4 — History editing and images

### [x] T20. Rewind and edit
- Message selection (Ctrl+Up/Down), `e` / `r` / `d` / `y` on user and assistant messages, edit
  mode in the prompt, confirmation dialog with counts.
- Clear the open chat's render cache entry when a message's text changes (the cache is keyed
  by message id and width, so an edited reply would otherwise show its old rendering).
- **Tests:** F8.1–F8.4.

### [x] T21. Images in the TUI
- Ctrl+A path input with completion, bracketed-paste path detection, chips with remove, size
  warning, `o` opens an image, images restored when editing a user message.
  (`o` and the restore were deferred in PR #32 and moved to T25.)
- **Tests:** attach → send → native image block in the request; remove chip; F9.4.

## Milestone 5 — Polish and release

### [x] T22. Palette, help, themes
- `screens/palette.rs` listing every `Action` (F10.1, test iterates `Action::all()`), full help
  screen, dark/light theme from config, chat export from the UI. Palette key: **Ctrl+P**
  (freed by T16b).
- Wrap by display width, not character count: `tui/markdown/wrap.rs` counts `chars()`, so
  CJK and emoji overflow the pane. Use ratatui's `Span::width()` (no new dependency).
- **Ctrl+B** toggles the sidebar (F10; no task had it, and F10.2 needs it at 80×24).
- Duplicate (`c`) asks whether to copy the history; `Store::duplicate_chat` already supports
  it and F2 says "optionally history".
- **Tests:** every action has a palette entry and a help line; theme switch snapshot.

### [x] T23. Startup speed and release config
- Add `--bench-startup` (time from process start to first frame, printed to stderr), make the
  startup path load only the chat list, confirm syntect loads lazily. Run `dist init` and commit
  `dist-workspace.toml` and Cargo metadata. **The generated `.github/workflows/release.yml` must
  go in a separate `human/` or `docs/` PR** (agents can't touch `.github/`); put its content in
  the PR description for Bucky.
- **Checks:** release build first frame < 100 ms with 1,000 chats (seed with a test helper);
  `dist plan` lists the five targets.

### [ ] T24. Live tests (user-run) — tests merged in PR #19; manual run outstanding
- `tests/live.rs` with `#[ignore]` tests: one text and one image request per provider.
- **Manual:** Bucky runs `OPEN_PROMPTS_LIVE=1 cargo test -- --ignored` with real keys, checks
  F10.2 at 100×30 and 80×24, and compares a preview with its logged exchange.

## Fix-ups (from the 2026-12-10 final review)

### [x] T25. Finish the deferred image work (F8, F9)
PR #32 (T21) deferred three things the spec asks for. Today, editing a user message that had
images clears the chips (`tui/app/history.rs`, `clear_pending_images` in the edit setup), so
the rewound replacement is saved **without** its images and nothing tells the user.
- **Restore images on edit:** when `e` loads a user message, load its attachments
  (`Store` already links them) back as `PendingImage` chips, so the replacement keeps them
  unless the user removes a chip. Editing an assistant reply still shows no chips.
- **`o` opens an image** (F9): on a selected message with images, `o` opens the first image
  (or the highlighted chip) with the system viewer through `Effect::OpenImage` (named in ARCHITECTURE §9), using the
  `open` crate already in `Cargo.toml` (it is unused today, and cargo warns about it). A
  failure shows in the status line; the app never blocks on the viewer.
- **Large-image warning on rewind sends:** the F9.4 size confirmation covers plain sends
  only; apply the same check when a rewind/edit send carries a large image.
- **Tests:** edit a user message with one image → the chip is shown → send → the replacement
  row links the same sha256 and the request has the native image block; removing the chip
  before sending drops it; `o` returns `Effect::OpenImage` with the stored path (and nothing on
  a message without images); F9.4 on a rewind send. `cargo build` prints no unused-dependency
  warning.

### [x] T26. Tidy `App`, modal routing and storage pairs (no behaviour change)
- **Group `App`'s fields** (`tui/app.rs`, 32 fields, 17 of them `Option`) into small structs,
  for example `Composer { prompt, pending_images, selected_image, edit, pending_rewind }`,
  `ChatList { chats, selected, list_top, search, search_due, search_focused }` and
  `ConversationView { conversation, selected_message, raw_view, scroll_back, max_scroll_back,
  render_cache }`. Methods that only touch one group move onto it, so rules such as "leaving
  edit mode clears the chips" live in one place. Plain structs, no traits or generics.
- **One step for modal keys** (`tui/app/input.rs`, `handle_screen_key` + `apply_outcome`):
  each screen's event is translated into a `ScreenOutcome` and matched again. Drop the
  intermediate layer: either each screen's `handle_key` returns `ScreenOutcome` directly, or
  `handle_screen_key` calls the `App` handler from each arm. Adding a screen should then touch
  one match, not two. `input.rs` should end under ~450 lines.
- **Merge the storage pairs:** `rewind_from` / `rewind_from_with_attachments`
  (`storage/messages/positions.rs`) and `append_message` / `append_message_with_attachments`
  (`storage/messages/writes.rs`) each become one function taking `&[(Attachment, String)]`
  (callers without images pass `&[]`).
- **Long functions:** re-run `clippy::too_many_lines` (threshold 50) after T25, since this
  list will drift. At review time it named: `tui/screens/attach_path.rs:164` (71),
  `tui/app/input.rs` `handle_screen_key` (58) and `apply_outcome` (51),
  `tui/app/send.rs:37` (56), `tui/screens/model_picker.rs:178` (56),
  `tui/markdown/render.rs:117` (55), `tui/screens/palette.rs:95` (54),
  `storage/export.rs:50` (54), `tui/mod.rs:143` (53), `prompts.rs:99` (53),
  `tui/screens/exchange_log.rs:220` (52).
- **Checks:** CI checks pass with no test deleted (tests may move or change only where a
  function they call was renamed or merged). No snapshot changes. `clippy::too_many_lines`
  with threshold 50 reports nothing in `src/` outside tests. If a file is added, list it in the
  PR description; the ARCHITECTURE module map is updated afterwards on a `docs/` branch
  (agent/ PRs can't change docs).

## Providers

### [x] T27. DeepSeek as a built-in provider (F1, F9)
DeepSeek speaks OpenAI Chat Completions, so this is **config, fixtures and tests only**: no new
`Adapter`, no new `ProviderType`, no change to `providers/openai.rs` unless a test below fails
(if one does, stop and say why in the PR instead of special-casing DeepSeek). Everything you
need is in PROVIDERS.md, "DeepSeek"; trust it over what you remember (`deepseek-chat` and
`deepseek-reasoner` no longer exist).
- **Built-in provider** (`config/providers.rs`): add `deepseek` exactly as the PROVIDERS.md
  table says: type `openai`, base URL `https://api.deepseek.com` (no `/v1`), key env
  `DEEPSEEK_API_KEY`, default model `deepseek-flash`, suggestions
  `SUGGESTED_DEEPSEEK_MODELS = ["deepseek-flash", "deepseek-v4-pro"]`, default params
  `usage_params()`, no headers, `system_role` `"system"`, not local.
- **Starter config** (`config/sample.rs`): add a `[providers.deepseek]` block with
  `api_key_env = "DEEPSEEK_API_KEY"`, between gemini and ollama.
- **Other lists of built-ins:** grep `src/` and `tests/` for places that enumerate the built-in
  providers (for example the count in `builtin_providers_match_the_providers_doc`) and add
  `deepseek` where a list is meant to be complete. Code that loops over `config.providers`
  needs no change.
- **Fixture** `tests/fixtures/sse/deepseek_reasoning.txt`, copied from the PROVIDERS.md DeepSeek
  stream: a `: keep-alive` comment first, `"usage": null` on every chunk but the last, deltas
  with `"content": null` beside `reasoning_content` and the other way round, and the usage on
  the same chunk as `finish_reason`.
- **Live tests** (`tests/live.rs`): add `deepseek_text` and `deepseek_image` like the others
  (the default model reads images). Update the module doc if it lists providers.
- **Tests:**
  - Built-in defaults: five providers; every `deepseek` field above.
  - F1.8: no config file plus `DEEPSEEK_API_KEY` → `deepseek` is ready; `assemble_request` for
    `deepseek:deepseek-flash` gives URL `https://api.deepseek.com/chat/completions`,
    `authorization: Bearer …`, a first message with role `system`, and
    `stream_options.include_usage` from the default params.
  - F1.2: a user file that sets only `[providers.deepseek] default_model = "deepseek-v4-pro"`
    keeps the built-in base URL and key env.
  - Accumulator with the fixture (in `providers/openai/tests.rs`): thinking and text arrive as
    separate events and are not mixed up by the `null` keys; exactly one `Stop`; usage read
    from the finish chunk (`input_tokens` 25, `output_tokens` 40); the keep-alive comment
    produces no event.
  - F9.1 for DeepSeek: a user turn with one image builds the `image_url` data-URL part.
  - `models` against wiremock: `GET {base_url}/models` (no `/v1`) returns both IDs.
- **Checks:** CI checks pass. `open-prompts providers` lists `deepseek`. After merge, Bucky adds
  DeepSeek to the T24 manual live run (`DEEPSEEK_API_KEY` is the key the AI review already
  uses).


## Bug fixes (from the 2026-12-12 bug hunt)

Found by running the release build in a terminal against a local mock server for every
provider. 510 unit tests passed, because nothing checked what the screen shows after a series
of key presses. Each bullet names the file where the problem lives as of main 46f3656; check it
is still there before changing it.

**Every fix in T28–T31 comes with a scenario test (T27a) that fails before the fix and passes
after it.** Say in the PR which scenario covers which bullet. Use a tmux smoke test only for
what a `TestBackend` can't show (for example the redraw after `$EDITOR`).

### [x] T27a. UI scenario tests and tmux smoke tests (test-only)
No behaviour change. This builds the harness T28–T31 use, plus a few scenarios for flows that
work today, so later fixes can't break them.

- **Scenario harness** (`src/tui/scenario.rs`, `#[cfg(test)]`, declared in `tui/mod.rs`; tests
  in `src/tui/scenario/tests.rs`). A `Scenario` owns the real `App` (built with
  `App::test_app_with` over a temp data dir and `Store::open_in_memory()`), a ratatui
  `Terminal<TestBackend>` (120×40 by default, `Scenario::with_size` for 80×24), and a
  `wiremock::MockServer` set as the `base_url` of every built-in provider in the test config
  (keys are fake strings). Plain struct and methods, no traits, no macros:
  - `keys("ctrl+n enter")`: parses space-separated key names (`enter`, `esc`, `tab`, `up`,
    `pgup`, `f5`, `ctrl+n`, `shift+enter`, single characters) into `KeyEvent`s and feeds each
    through the same path the event loop uses, then draws a frame.
  - `type_text("hi there")`: one key event per character (spaces included).
  - `run_effects()`: performs the returned `Effect`s the way `tui/effects.rs` does where that
    works in a test (send, list models, export, copy), and **records** the ones that need a real
    terminal or the OS (`EditPrompt`, `EditPromptFile`, `OpenImage`) so a test can assert on
    them and optionally write a file as the editor would. Reuse `effects::perform` rather than
    copying it; if it can't be called as is, add the smallest seam (a parameter or a split
    function), not a mock framework.
  - `wait_until(|app| …)`: pumps `AppEvent`s from the generation channel into the app (with a
    timeout of a few seconds) until the condition holds, for streaming. `wait_idle()` waits
    until no chat is streaming.
  - `screen()`: the `TestBackend` buffer as text, followed by three lines:
    `cursor: (x, y)` (or `cursor: hidden`), `focus: <Focus>` and `status: <text or none>`.
    Snapshot it with `insta::assert_snapshot!`. The cursor and focus lines are the point:
    most bugs in T28–T29 are about where input goes.
  - `cell_style(x, y)` and `row(y)` for the few assertions a text snapshot can't make (border
    colour of the focused pane, light-theme colours).
  - Mock helpers: `mock_stream(provider_type, fixture)` mounts an SSE response from
    `tests/fixtures/sse/`; `mock_slow_stream` streams a long reply with a delay between
    chunks so a test can act mid-stream; `mock_error(status, body)`; `requests()` returns
    what the server received, for asserting on bodies.
- **Starter scenarios** (snapshots of today's behaviour that is right; don't snapshot the known
  bugs as correct, leave those to T28–T31):
  - open the first chat from the list, type a prompt, Enter: the reply streams in and the
    request body has the prompt;
  - Esc mid-stream keeps the partial reply marked stopped (F3.4);
  - an HTTP 400 shows the provider's error body inline and the server got one request (F3.5,
    F3.6);
  - two chats streaming at once, switching between them (F3.2, F3.3);
  - edit a user message: the confirm dialog's count and the new reply (F8.1);
  - F5 preview then Ctrl+S sends the body shown (F6.1).
- **tmux smoke tests** (`tests/tmux.rs`, Linux only, `#[ignore]` like `tests/startup.rs`). Each
  test starts a wiremock server, writes a config with the providers' `base_url` pointing at it
  into a temp `XDG_CONFIG_HOME` and an empty `XDG_DATA_HOME`, runs the built binary
  (`env!("CARGO_BIN_EXE_open-prompts")`) in a detached `tmux new-session -x 120 -y 40`, sends
  keys with `tmux send-keys`, and reads the screen with `tmux capture-pane -p` (add `-e` when a
  test needs colours). Poll the capture until expected text appears (with a timeout) rather
  than sleeping fixed times. Skip with a printed message when `tmux` isn't installed. Kill the
  session in a guard so a failed test doesn't leave it running. Run the binary as
  `sh -c '<binary>; echo EXITED $?; sleep 60'` so the pane survives its exit. Cover:
  - startup: the chat list and the footer hints appear, and Ctrl+Q exits with status 0 and
    restores the terminal (the capture shows `EXITED 0` and none of the app's borders);
  - a send against the mock server streams a reply into the conversation pane.
  (The `$EDITOR` redraw test belongs to T28, which fixes that bug.)
  Run them with `cargo test --locked --test tmux -- --ignored`. CI doesn't run them yet (adding
  tmux to `ci.yml` is a `human/` change); put the suggested CI step in the PR description.
- **Checks:** CI checks pass. `cargo test` runs the scenario tests without network access or
  keys (wiremock only) and without a terminal. The tmux tests pass locally with tmux installed
  and are skipped cleanly without it. Document the harness in a `//!` comment at the top of
  `scenario.rs` with a five-line example.

### [x] T28. Rendering and layout (F3, F10)
- **Pop-ups don't clear the screen behind them.** Nothing in `src/tui` renders
  `ratatui::widgets::Clear`, so every overlay in `tui/screens/` (request preview, exchange log
  list and detail, model picker, help, palette, params editor, text input, confirm, attach
  path) shows text and borders from the panes behind it. Render `Clear` over each overlay's
  area before drawing it. One shared helper is fine; no new trait.
- **Blank screen after `$EDITOR`.** After Ctrl+E or F4 the edit is applied but the screen stays
  blank until the next key press (`tui/editor.rs`, `tui/effects.rs`). Force a full redraw
  (`terminal.clear()` and set `needs_redraw`) when the editor returns.
- **The prompt box is always one line tall** (`tui/view/mod.rs`, `Constraint::Length(3)`), so
  a multi-line prompt shows only the cursor's line. Grow it with its line count, up to about a
  third of the screen, then scroll inside it.
- **Conversation text wraps mid-word** (`tui/markdown/wrap.rs`): "…only after b│uffering".
  Break at spaces; split a word only when it is longer than the line. Keep display-width
  counting (T22).
- **The `~` streaming marker is cut off** for titles longer than the sidebar
  (`tui/view/sidebar.rs`, `chat_item`: the marker comes after the title). Show it where it is
  always visible, for example before the title or on the model line.
- **Light theme keeps dark code colours** (`tui/highlight.rs`, `THEME_NAME =
  "base16-ocean.dark"`): code is pale grey on white. Pick the syntect theme from the app theme
  (for example `InspiredGitHub` or `base16-ocean.light` for light), and check inline-code and
  bold colours in `tui/theme.rs` read on a light background.
- **Confirm dialogs cut long text off** ("…no later messages foll") in `tui/screens/confirm.rs`.
  Wrap the message.
- **Long status messages are cut off** at the screen edge (export paths, "Cannot open the image:
  …"). Shorten them (for example only the file name and directory once) or wrap the status line.
- **Image sizes disagree:** the chip row (`tui/app/images.rs`, decimal KB rounded) and the
  conversation (`tui/view/conversation.rs`, KiB rounded up) show 4 KB and 5 KB for the same
  4,182-byte file. Use one function for both.
- **tmux test** (`tests/tmux.rs`): set `EDITOR` to a small script written by the test that
  appends a line to the file it is given, press F4, and check the prompt shows the text
  **without another key press**.
- **Tests:** snapshot of each overlay drawn over a full conversation shows no text from behind
  it; a 3-line prompt shows 3 lines; a long word-wrapped paragraph breaks at spaces; a chat with
  a 40-character title still shows `~` while streaming; light theme uses the light syntect
  theme; a long confirm message wraps; chips and conversation show the same size for one image.

### [x] T29. Focus and navigation (F8, F10)
- **No visible focus.** Pane borders look the same whatever has focus; only the footer hints
  change (`tui/view/`). Draw the focused pane's border in the accent colour (and bold title).
  This matters because letters typed in the conversation pane are commands (`e`, `r`, `d`).
- **Status messages never clear** (`tui/app.rs` `set_status`; `status` is only reset when a
  chat opens), so the footer keeps "Reply edited" etc. and hides the key hints. Clear the status
  on the next key press (or after a few seconds), so the hints come back.
- **Esc doesn't focus the prompt** from the conversation pane or the chat list (F10: "Esc stops
  streaming, or leaves edit mode / focuses the prompt"). Order: stop a stream if the current
  chat is streaming, else leave edit mode, else focus the prompt.
- **Ctrl+N leaves focus off the prompt.** After the target is picked, focus the prompt so the
  user can type straight away. Same after duplicating a chat (today focus moves to the
  conversation). Once this is done, drop the "press Tab" step from the README quick start (on a
  docs/ branch).
- **Selecting a message doesn't scroll it into view** (`tui/view/conversation.rs` and the
  selection actions): Ctrl+Up/Down and ↑/↓ move the ▌ marker off-screen. Scroll so the selected
  message's header line is visible.
- **Model picker: Enter takes the typed text, not the highlighted match**
  (`tui/screens/model_picker.rs`). Typing `anthropic:claude-son` and pressing Enter set the
  chat to `anthropic:claude-son`. Highlight the first match while filtering and let Enter choose
  it; free text is used only when nothing matches (or with a separate key the footer names).
- **The system prompt file input doesn't expand `~`** and has no Tab completion
  (`tui/screens/text_input.rs` for "Choose system prompt file"). Reuse the attach-path
  completion and `expand_home` from `tui/screens/attach_path.rs`.
- **Tests:** focused border style per pane (snapshot); a status set by an action is gone after
  the next key; Esc from the conversation focuses the prompt (and still stops a stream first);
  Ctrl+N then picking a target leaves focus on the prompt; selecting the first message of a long
  chat scrolls it into view; picker Enter with a filter returns the highlighted target;
  `~/x.md` resolves to the home directory.

### [x] T30. CLI `ask` defaults, log output and wire masking (F1, F6, F11)
- **`ask` ignores the provider's `default_params`** (`cli/ask.rs`): chats it creates (and its
  `--save` chats) start with `{}`, so `ask -m anthropic:…` sends no `max_tokens` and the real
  API rejects it, and OpenAI-type providers lose `stream_options.include_usage`. Start from the
  provider's `default_params` and merge `-p` on top (same keys as the TUI's Ctrl+N,
  `tui/app/target.rs`). `--dry-run` shows the result.
- **`log --exchange N` prints Rust debug output** (`cli/report.rs`, `exchange_detail`):
  `message: Some(8)`, `finished: Some(…)` and raw epoch milliseconds. Print plain values
  (`message: 8`, `—` when missing) and local times. `log` lists `chat 4`: show the chat title and
  start time.
- **Bearer keys are masked as `Bearer…-key`** (`wire.rs`, `mask_secret`): the mask takes the
  first 6 characters of the header value, which is the word "Bearer". Mask the token after the
  scheme (`Bearer sk-dem…-key`).
- **Copy as curl has no `-N`** (`wire.rs`, `to_curl`), so curl buffers the streamed reply. Add
  `-N` (`--no-buffer`).
- **Tests:** `ask --dry-run -m anthropic:…` without `-p` has `max_tokens` from the defaults, and
  `-p '{"max_tokens":5}'` overrides it; `log --exchange` output has no `Some(`; bearer
  masking keeps the scheme; curl output contains `-N`.

### [x] T31. Chat behaviour (F2, F3.7, F5.4, F10.3)
- **New chats are never auto-titled** in the TUI (F2): they stay "New chat". After the first
  user message is saved, set the title from it (≤ 48 characters, cut at a word, "…"), unless
  the user has renamed the chat. `ask` has its own `title_for` (`cli/ask.rs`, 60 characters, no
  word cut): move one function to a shared place and use it for both.
- **Thinking can't be expanded** (`tui/view/conversation.rs`, "Thinking · N lines (collapsed)"):
  no key shows the text. Add **t** on the selected reply (F3, AC F3.7; listed in help and
  the palette) that expands and collapses it; raw view (Ctrl+R) shows it expanded.
- **No first-run notice by default** (`tui/app/target.rs`, `no_provider_notice`, and
  `App::new`): the built-in `ollama` is `local = true`, so it always counts as configured and
  the notice never appears, even with no keys and no Ollama running. Show the notice when no
  non-local provider has a key, and say Ollama is assumed at its base URL (F10, AC F10.3).
- **"Copied to the clipboard" is shown even when nothing reached it** (`tui/clipboard.rs` uses
  OSC 52 only, which many terminals and tmux's default ignore). Say "Sent to the terminal
  clipboard (OSC 52)" and mention in help that the terminal must allow OSC 52.
- **Warn about params when switching provider** (F5, new AC F5.4; `tui/app/target.rs`, the
  Ctrl+O path). Today a chat keeps its params when its target moves to another provider, so a
  DeepSeek chat switched to Claude still sends `stream_options` (Anthropic rejects it) and has
  no `max_tokens`. When the provider changes and the chat's params differ from the new
  provider's `default_params`, show a confirm dialog (`tui/screens/confirm.rs`) that lists the
  current params and the new defaults, with **k** keep current params, **r** replace with the
  new provider's defaults, **Esc** cancel the target change. Changing only the model within a
  provider, or params already equal to the new defaults, changes the target with no dialog.
  Headers are left alone either way.
- **Tests:** first message sets the title, and a renamed chat keeps its name; the shared title
  function cuts at a word; the thinking key toggles the expanded text (snapshot); the notice
  shows with no keys and the built-in Ollama; the copy status text; F5.4: a provider switch with
  differing params opens the dialog, `r` sets the new defaults, `k` keeps the params, Esc keeps
  the old target, and a model-only switch opens no dialog.


## Mouse support

### [x] T32. Mouse: click to focus and select, wheel to scroll (F10.4–F10.7)
Today `App::update` (`tui/app/input.rs`) ignores every `Event::Mouse` and `tui/mod.rs` never
enables mouse capture. Add the mouse actions in PRODUCT_SPEC F10 ("Mouse"). Every mouse action
does something the keyboard can already do, through the same code path; no new behaviour is
reachable only by mouse. Check file names against `main` first: T26 and T28–T31 move code.

- **Setting.** Add `mouse` to `[settings]` (bool, default `true`) in `config/`, with a
  commented line in the starter config (`config/sample.rs`) that says what turning it off is
  for (the terminal's own text selection without holding Shift).
- **Terminal modes** (`tui/mod.rs`). When `mouse` is on, enable `EnableMouseCapture` in
  `enable_terminal_modes` with its own restore flag (like `BRACKETED_PASTE`), and disable it
  in `restore_modes`, on panic, and in `editor.rs` while `$EDITOR` runs (re-enable after). A
  terminal left in mouse mode prints escape codes into the shell on every click, so the
  restore paths matter more than the clicks.
- **Where things are.** Hit-testing needs the same rectangles `view::draw` uses. Move the
  layout into one function, `view::layout(area, &App) -> PaneAreas` (a plain struct of
  `Rect`s: header, sidebar (`Option`), conversation, chips, prompt, footer), and use it in
  both `draw` and the mouse handler, so the two can't disagree. `App` already records the
  terminal height on `Event::Resize`; record the width too. For the rows inside a pane, have
  the views record what they drew the same way `conversation.rs` records
  `max_scroll_back` (a `Cell`/`RefCell` on `App`): the conversation records the first line of
  each message after scrolling, the sidebar records its list offset, and the chips record each
  chip's columns. No hit-testing from guessed sizes.
- **Mouse handler** (`tui/app/mouse.rs`, called from `update` for `Event::Mouse`). Act on
  `Down(Left)`, `ScrollUp` and `ScrollDown`; ignore drags, releases, moves, right and middle
  buttons. Map each to an existing `Action` or method where one exists:
  - click in a pane focuses it (sidebar, conversation, chips, prompt);
  - click on a chat in the list opens it (same as Enter there); click on the search line
    starts search (same as Ctrl+F);
  - click on a message in the conversation selects it (same as Ctrl+Up/Down, so `e r d y l o t`
    then act on it); click on a reply's "Thinking · N lines" line toggles it (same as **t**);
  - click in the prompt focuses it and moves the cursor to the clicked cell, clamped to the
    text (ratatui-textarea's `move_cursor(CursorMove::Jump(row, col))`, allowing for the
    box's border and the textarea's own scroll); click on a chip selects it;
  - the wheel scrolls the pane **under the pointer** by 3 lines (chat list: 3 rows) and does
    **not** move focus or the selected message;
  - while a pop-up is open, mouse events go only to it: the wheel scrolls it (request
    preview, exchange log, help, params editor, palette, picker lists), a click on a list row
    highlights it, and a click on the row that is already highlighted chooses it (same as
    Enter, so choosing a palette or picker row closes the pop-up as Enter does). Clicks outside
    the pop-up and clicks in confirm dialogs do nothing: no click confirms a dialog or
    dismisses a pop-up, so a stray click can't lose an edit or delete a chat.
  Add a `handle_mouse` method beside `handle_key` on the screens that take it; screens that
  don't use the mouse need no change.
- **Help** (F1): add a short "Mouse" section, including "hold Shift (Option on macOS
  terminals) to select text with the terminal" and the `mouse = false` setting.
- **New chat by mouse** (added 2026-12-15 while PR #54 was open: add it to that PR and
  mention it in T32's Done log line). Starting a chat is
  the first thing a new user does, so it needs a visible target. Draw a **+ New** label and
  make one click on it run `Action::NewChat` (the target picker, exactly as Ctrl+N). It is a
  button, not a list row, so one click is enough (the two-click rule is for pop-up rows only).
  - Right-aligned in the Chats pane's top border, beside "Chats":
    `Block::title_top(Line::from(" + New ").right_aligned())`. The sidebar is 26 columns, so
    keep it short.
  - At the right end of the header row while the sidebar is hidden (Ctrl+B, or 80×24 per
    F10.2). The header's own text is cut first so the label always fits.
  - In the conversation pane while no chat is open, under "No chat open":
    `+ New chat (Ctrl+N)`.
  Each view records the label's rectangle when it draws it (like the chips' columns) and the
  mouse handler hit-tests that; no guessed positions. The labels are drawn with `mouse =
  false` too (they still tell keyboard users that new chats exist); only the click needs the
  mouse. Style: `theme.accent()`, no new colour.
  - Scenario tests: on a fresh start with no chats, `click_text("+ New")` in the Chats border
    opens the model picker, and Enter in the picker creates the chat (same end state as Ctrl+N
    then Enter); with the sidebar hidden, clicking the header's "+ New" does the same; clicking
    "+ New chat" in the empty conversation pane does the same; with `mouse = false` the labels
    are shown and a click on them changes nothing.
  - tmux smoke test: an SGR click on "+ New" (coordinates from `capture-pane`) shows the
    picker.
- **Scenario harness** (`tui/scenario.rs`, extends T27a): `click(col, row)` (sends `Down(Left)`
  then `Up(Left)`), `wheel_up(col, row)` and `wheel_down(col, row)`, each fed through
  `App::update` and followed by a draw, like `keys`. Add `click_text("Second chat")`, which
  finds the text on the current screen and clicks its first cell (panics with the screen if
  it isn't there), so tests don't hard-code coordinates that change with the layout. Use
  `Scenario::with_settings` (or the smallest seam that sets `mouse = false`) for the
  disabled case.
- **Scenario tests** (`src/tui/scenario/tests.rs`, snapshots with the cursor/focus/status
  lines):
  - clicking each pane moves `focus:` to it, and the focused border follows (T29);
  - clicking the second chat in the list opens it; clicking the search line starts search;
  - clicking a message selects it, then **e** edits that message (the effect is recorded);
  - clicking the middle of the second line of a multi-line prompt puts the cursor there, and
    typing inserts at that point; a click past the end of a line puts it at the line's end;
  - the wheel over the conversation scrolls it while focus stays on the prompt, and the wheel
    over the chat list scrolls the list without opening a chat;
  - wheel over a long request preview scrolls it; a click on a palette row highlights it and
    a second click runs it; a click outside a pop-up and a click in a confirm dialog change
    nothing (the screen snapshot is unchanged);
  - with `mouse = false`, `App::update` still ignores mouse events (a click changes nothing);
  - one at 80×24 with the sidebar hidden (F10.2): clicks land on the right panes.
  Plus unit tests for `view::layout` (sidebar shown and hidden) and the prompt click-to-cursor
  arithmetic with a scrolled textarea.
- **tmux smoke tests** (`tests/tmux.rs`, extends T27a). tmux passes escape sequences typed with
  `send-keys -l` to the app, and reports the pane's mouse modes as format variables, so:
  - after startup, `tmux display -p -t <pane> '#{mouse_sgr_flag}'` prints `1`; after Ctrl+Q
    exits it prints `0` (capture restored); with `mouse = false` in the config it prints `0`;
  - send an SGR click on the second chat in the list (`send-keys -l $'\e[<0;COL;ROWM'` then
    `$'\e[<0;COL;ROWm'`, 1-based, coordinates found from `capture-pane`) and see its title in
    the header; send SGR wheel-ups (`\e[<64;…M`) over the conversation of a long chat and see
    earlier text appear;
  - with `EDITOR` set to the T28 script, press F4: `#{mouse_sgr_flag}` is `0` while the editor
    runs (the script can wait on a file the test creates) and `1` again after.
- **Checks:** CI checks pass. No `unsafe`, no new crate (crossterm already has the mouse
  events). Every mouse path ends in a method the keyboard path also calls; the PR says which
  scenario covers which bullet of F10 "Mouse".

## Themes

### [x] T33. More colour themes: Gruvbox Dark, Catppuccin Mocha, Solarized Light (F1, F10)
Today `tui/theme.rs` has two themes, `dark` and `light`, each colour a `match` arm, and an
unknown `theme` value silently falls back to dark. Code blocks use one syntect theme
(`tui/highlight.rs`; T28 makes it follow dark/light), and the Markdown renderer
(`tui/markdown/render.rs`) uses the terminal's named ANSI colours (`Color::Cyan`, `Yellow`,
`Blue`, `DarkGray`, `White`) for headings, inline code, links and quotes, so those ignore the
theme (an H4 in `Color::White` is unreadable on the light theme). Add three themes from
PRODUCT_SPEC F10 "Themes", give every theme its own code-block colours, and move the Markdown
colours into the theme. Check file names against `main` first: T26 and T28–T31 move code.

- **One palette per theme** (`tui/theme.rs`). Replace the per-colour `match` arms with a plain
  `struct Palette` of `Color` fields (background, foreground, muted, accent, error, warning,
  success, heading, inline_code, link, quote) and one `const` palette per theme;
  `Theme::palette(self) -> &'static Palette` is the only `match`. Keep the existing style
  methods (`base`, `muted`, `accent`, …) and add `heading`, `inline_code`, `link` and `quote`.
  Keep `dark` and `light` looking as they do today (their T22 snapshots change only where the
  Markdown colours move into the theme). New variants and colours:

  | Setting | Variant | Background | Foreground | Muted | Accent | Error | Warning | Success |
  |---|---|---|---|---|---|---|---|---|
  | `gruvbox-dark` | `GruvboxDark` | `#282828` bg0 | `#ebdbb2` fg1 | `#a89984` fg4 | `#83a598` blue | `#fb4934` red | `#fabd2f` yellow | `#b8bb26` green |
  | `catppuccin-mocha` | `CatppuccinMocha` | `#1e1e2e` base | `#cdd6f4` text | `#9399b2` overlay2 | `#89b4fa` blue | `#f38ba8` red | `#f9e2af` yellow | `#a6e3a1` green |
  | `solarized-light` | `SolarizedLight` | `#fdf6e3` base3 | `#586e75` base01 | `#657b83` base00 | `#268bd2` blue | `#dc322f` red | `#cb4b16` orange | `#859900` green |

  Markdown colours, from the same palettes: headings H1/H2/H3 use accent, success and warning
  (as today's cyan, green, yellow), H4+ use the foreground; inline code uses warning for
  `dark`/`light` (today's yellow) and Gruvbox orange `#fe8019`, Catppuccin peach `#fab387`,
  Solarized yellow `#b58900` for the new ones; links use accent; quotes and rules use muted.
  Solarized Light deliberately uses base01/base00 for text and hints rather than the canonical
  base00/base1, because base1 on base3 is too faint for hints (contrast 2.5:1).
- **Choosing a theme** (`Theme::from_setting`, `tui/app.rs`). Accept the five names, trimmed
  and case-insensitive. An unknown name falls back to `dark` and sets the startup status to
  `Unknown theme "<value>"; using dark. Themes: dark, light, gruvbox-dark, catppuccin-mocha,
  solarized-light` (if T31's first-run notice also applies, show both: join them, or show the
  notice first, whichever the status line can hold). Add `Theme::ALL` and `Theme::name(self)`
  and build that list from them, so a new theme can't be left out. The config loader still
  stores the string (no config error: a typo in a colour name shouldn't stop the app). Update
  the commented line in `config/sample.rs` to list the names.
- **Code-block themes** (`tui/highlight.rs`). Load every syntect theme the app needs in the
  one background load, and pick by app theme at highlight time (`highlight_code(language,
  code, theme)` or whatever seam T28 added). Mapping:

  | App theme | syntect theme | Source |
  |---|---|---|
  | `dark` | `base16-ocean.dark` | bundled |
  | `light` | whatever T28 chose | bundled |
  | `gruvbox-dark` | `gruvbox` | vendored `src/tui/themes/gruvbox-dark.tmTheme`, from [peaceant/gruvbox](https://github.com/peaceant/gruvbox) `gruvbox.tmTheme` (MIT) |
  | `catppuccin-mocha` | `Catppuccin Mocha` | vendored `src/tui/themes/catppuccin-mocha.tmTheme`, from [catppuccin/bat](https://github.com/catppuccin/bat) `themes/Catppuccin Mocha.tmTheme` (MIT) |
  | `solarized-light` | `Solarized (light)` | bundled |

  Vendored files are embedded with `include_bytes!` and parsed with
  `ThemeSet::load_from_reader`, which needs syntect's **`plist-load`** feature. That adds the
  `plist` and `quick-xml` crates (and `time-macros`; `time` is already in the tree). Bucky
  approved this feature on 2026-12-12 (PR #44); it is listed in AGENTS.md's stack table.
  Put each upstream MIT licence and the upstream commit it was copied from in an XML comment at
  the top of its `.tmTheme`, so the embedded copy carries its notice; change nothing else in
  the files. Parsing stays on the background thread, off the startup path. If a vendored file
  fails to parse, fall back to `base16-ocean.dark` rather than panic, and test that both parse
  so that never ships. The Gruvbox file's default foreground has an alpha channel
  (`#fdf4c1aa`): in `style_for`, blend a colour whose alpha is below 255 over the app
  background (one small function, per channel `fg * a + bg * (1 - a)`), instead of dropping
  the alpha as today.
- **Help** (F1) shows the current theme's name and the setting that changes it, on one line.
- **Scenario harness** (`tui/scenario.rs`, extends T27a): a way to start with a given theme.
  If `Scenario::with_settings` exists (T32), use it; otherwise add it as the smallest seam
  that edits `Config::settings` before `App` is built.
- **Tests:**
  - one scenario per theme (all five) with the same chat: a reply holding an H1, an H2, an H4,
    a paragraph with inline code and a link, a quote, a fenced Rust block, a pinned chat in the
    list, a selected message and an error reply. Snapshot the screen text once and, per theme,
    the cell-colour summary (reuse `style_summary` from `tui/view/mod.rs`, moved where the
    scenario tests can call it). Assert with `cell_style` that a code keyword's colour differs
    between every pair of themes and that the code block's background is the theme's;
  - contrast: a unit test computes the WCAG contrast ratio (one small function, no crate) of
    every palette colour against its theme background, and asserts foreground ≥ 4.5 and every
    other colour ≥ 3.0, for all of `Theme::ALL`;
  - `from_setting`: each name, ` Gruvbox-Dark ` (trim and case), and an unknown name → dark;
    the unknown-name status lists every theme in `Theme::ALL`;
  - both vendored `.tmTheme` files parse and their names match the table;
  - `style_for` blends a half-transparent colour over the background.
- **tmux smoke test** (`tests/tmux.rs`): start with `theme = "gruvbox-dark"`, capture with
  `capture-pane -e`, and check the background escape is `48;2;40;40;40` (`#282828`).
- **Checks:** CI checks pass. `cargo tree -i plist` shows it only under `syntect`. No crate
  besides what `plist-load` brings. After merge, the README's settings line and feature table
  list the new themes (a `docs/` change).

---

## CLI output

### [x] T35. Readable `providers` output (F11)
`open-prompts providers` (`cli/report.rs`, `providers`) prints one tab-separated line per
provider with no header (`deepseek`, tab, `openai`, tab, `ready`). A reader can't tell that the second column
is the API type, so `deepseek … openai` looks like DeepSeek is routed through OpenAI; `local`
doesn't say that no key is needed or whether anything was checked; `ready` doesn't say where
the key came from; and a missing key names the variable but not how to set it. Make it a
labelled, aligned table with plain wording and a hint for missing keys. Output only: no
change to what counts as configured (`ProviderConfig::is_configured`).

- **Table.** A header row and space-aligned columns: `PROVIDER`, `API`, `STATUS`. Pad each
  column to its widest cell (header included) with two spaces between columns; no tabs, no
  trailing spaces, no colour. Rows stay in config order (alphabetical, as today). Build the
  table as a `String` in a pure function (for example `providers_table(config, env, config_file)
  -> String`, with `env` the same `&dyn Fn(&str) -> Option<String>` seam `config/mod.rs`
  already uses) and have `providers` print it, so tests don't touch the real environment.
  `providers` gets `&Paths` from `cli::run` for the config file path.
- **API column** says which wire protocol the adapter speaks, not a company:

  | `ProviderType` | Shown as |
  |---|---|
  | `Anthropic` | `Anthropic Messages` |
  | `OpenAi` | `OpenAI-compatible` |
  | `Gemini` | `Gemini` |

  Keep `provider_type_name` for anything else that uses the config spelling; add a separate
  label function for this column.
- **STATUS column**, first match wins. `<VAR>` is the provider's `api_key_env`.

  | Situation | Status |
  |---|---|
  | `enabled = false` | `disabled (enabled = false in config)` |
  | `local = true` | `no key needed (local server at <base_url>, not checked)` |
  | key from `<VAR>` | `ready (key from <VAR>)` |
  | key from `GOOGLE_API_KEY` (built-in `gemini` fallback) | `ready (key from GOOGLE_API_KEY)` |
  | key from `api_key` in the config file | `ready (key in config file)` |
  | no key, built-in `gemini` | `no key: set GEMINI_API_KEY or GOOGLE_API_KEY` |
  | no key, has `<VAR>` | `no key: set <VAR>` |
  | no key, no `api_key_env` | `no key: add api_key_env to [providers.<name>]` |

  Where the key came from needs one small method beside `resolved_api_key_from` in
  `config/mod.rs` that returns the source (an enum: env var name, `GOOGLE_API_KEY`
  fallback, config file, none) using the same order and the same empty-means-unset rule, and
  `resolved_api_key_from` should use it so the two can't drift. It never returns the key.
  Print `base_url` through the existing `masked_base_url`.
- **Hint.** When any enabled, non-local provider has no key, print after the table:

  ```
  To use a provider, set its key in your shell, for example:
    export ANTHROPIC_API_KEY=...
  or set api_key_env (or api_key) under [providers.<name>] in <config file>.
  ```

  The example variable is the first missing provider's `<VAR>` (fall back to the generic
  line alone if none has one). If `<config file>` doesn't exist, add
  `Run open-prompts init to create it.` Print nothing after the table when every provider is
  ready, local or disabled.
- **Same wording in `models`.** `models` without a provider prints `<name>: not configured;
  set <VAR>` from `key_hint` (`cli/mod.rs`). Make it `<name>: no key: set <VAR>` using the
  same status text as the table, and drop `key_hint` if nothing else needs it.
- With today's built-ins and only `DEEPSEEK_API_KEY` set, the output is:

  ```
  PROVIDER   API                 STATUS
  anthropic  Anthropic Messages  no key: set ANTHROPIC_API_KEY
  deepseek   OpenAI-compatible   ready (key from DEEPSEEK_API_KEY)
  gemini     Gemini              no key: set GEMINI_API_KEY or GOOGLE_API_KEY
  ollama     OpenAI-compatible   no key needed (local server at http://localhost:11434/v1, not checked)
  openai     OpenAI-compatible   no key: set OPENAI_API_KEY

  To use a provider, set its key in your shell, for example:
    export ANTHROPIC_API_KEY=...
  or set api_key_env (or api_key) under [providers.<name>] in /home/you/.config/open-prompts/config.toml.
  Run open-prompts init to create it.
  ```

  (`masked_base_url` may print a trailing `/` on some URLs; that's fine.)
- **Tests:**
  - insta snapshot of `providers_table` for the example above (fake env with only
    `DEEPSEEK_API_KEY`, a temp config path that doesn't exist);
  - one row per status in the STATUS table, including the `GOOGLE_API_KEY` fallback, an
    empty `<VAR>` with `api_key` set (→ `ready (key in config file)`), and a disabled
    provider;
  - no hint when every provider is ready, local or disabled; no `init` line when the config
    file exists;
  - every line has no tab and no trailing space, and the `API` and `STATUS` columns start at
    the same character offset on every row;
  - the key-source method agrees with `is_configured_from` for every case above;
  - `tests/cli.rs`: keep `providers_never_prints_a_key_value` (it still finds `ready`), and
    add that the output starts with `PROVIDER`.
- **Checks:** CI checks pass. After merge, the README's quick start shows the example
  output (a `docs/` change).

---

## Scrolling

### [x] T37. Reach the end of a long reply; arrows scroll through tall messages (F8, F10.14)
**Bug (Bucky, 2026-12-15):** scrolling up works, but scrolling down stops at the top of the
latest reply, so the end of a long reply can't be read. Cause: in the conversation, ↑/↓ don't
scroll, they move the message selection (`keymap::scrolling_action` →
`SelectPreviousMessage`/`SelectNextMessage`), and `App::scroll_selected_into_view`
(`tui/app/history.rs`) only brings the selected message's **first line** into view (`desired =
start + 1 - height` puts the header on the bottom row). Once the last message is selected, ↓
has nowhere to go, so the window never moves past that reply's top. The mouse wheel hits the
same path: with no mouse capture on `main`, most terminals turn the wheel into ↑/↓ key presses
in the alternate screen. Only PgDn and End reach the bottom today, and only with the
conversation focused. Fix the arrows, make paging work from the prompt, and move selection to
the keys Bucky chose. Start from `main` after T32 (PR #54); with mouse capture on, the wheel
sends real scroll events, so check that T32's wheel scrolling doesn't touch the selection.

- **Arrows scroll through tall messages** (`tui/app/history.rs`, `App::move_message_selection`
  or its caller). With a message selected, ↓: if the selected message's last line is below the
  pane, scroll down 3 lines (not past that last line) and keep the selection; otherwise select
  the next message as today. When the last message is selected and its end is visible, ↓
  does nothing. ↑ mirrors it: scroll up within the selected message until its first line is
  visible, then select the previous one. The view already records each message's first line
  (`message_starts`); record each message's line count too (or the next start, with the
  total for the last one) so this needs no guessed heights.
- **New selection keys** (keymap, `tui/keymap.rs`):
  - ↑ in the prompt when the prompt is **empty** selects the last message and moves focus to
    the conversation (with text in the prompt, ↑ still moves the cursor);
  - Alt+↑/↓ select previous/next from any pane (global), same as Ctrl+↑/↓, which stay;
  - Esc in the conversation still returns to the prompt (T29).
- **Paging from the prompt**: PgUp/PgDn in the prompt scroll the conversation by a page (the
  prompt never pages; ratatui-textarea's own PgUp/PgDn handling is not used). Home/End keep
  moving the cursor in the prompt and scroll to start/end only with the conversation focused.
- **Keep scroll and selection independent**: PgUp/PgDn, Home/End and the wheel move the window
  without changing the selection; the next ↑/↓ first scrolls the selected message back into
  view (today's `scroll_selected_into_view`) before stepping.
- **Tests** (scenario snapshots, failing first per AGENTS.md):
  - a chat whose last reply is three panes tall: select it, press ↓ repeatedly, and the last
    line of the reply appears (this test fails on today's `main`);
  - the same with PgDn from the prompt, without moving focus;
  - ↑ in an empty prompt selects the last message and focuses the conversation; ↑ with text
    in the prompt moves the cursor instead;
  - Alt+↓ from the prompt selects the next message;
  - ↑ through a tall middle message scrolls it, then selects the message above.
  Unit tests for the new step-or-scroll arithmetic (message shorter than the pane, taller,
  last message, first message).
- **Checks:** CI checks pass. No new crate. The keymap table T36 builds will pick these
  bindings up; until then, update `Action::keys()` and the footer strings for the new keys.

---

## Key discoverability

### [x] T36. Show the essential keys: footer hints, empty states and a complete F1 help (F10.11–F10.13)
On a fresh start with no chats there is no visible way to start one: the conversation pane
says only "No chat open", the chat-list footer lists `Enter open · r rename · p pin · c dup ·
d delete · x export · Ctrl+P palette · F1 help` but not Ctrl+N, and the prompt placeholder says
"Enter sends" although with no chat Enter only sets the status "No chat open". Key names are
also written in four places that can disagree: `tui/keymap.rs` (what a key does),
`Action::keys()` in `tui/action.rs` (help and palette labels), the hand-written strings in
`tui/view/footer.rs`, and each pop-up's own hint line. They already disagree: `Action::keys()`
has one label per action, so help leaves out Alt+Enter and Ctrl+J (new line), Shift+Tab, and
plain ↑/↓ for selecting messages; and the keys that panes and pop-ups handle themselves
(chat list ↑/↓ Enter Esc, search box, chips ←/→ Delete o, request preview Ctrl+S Ctrl+K
Ctrl+Y, params editor Ctrl+S, exchange log j/k/h/l Tab, picker and palette typing) are not in
help at all. Make the keymap the one source, show the essential keys in the footer of every
pane, name Ctrl+N wherever the screen is empty, and make F1 list every key. No key changes
what it does. Start from `main` after T32 (PR #54): it makes help scroll, adds the Mouse note
and the "+ New chat" labels; check file names against `main` first.

- **One keymap table** (`tui/keymap.rs`). Replace the `match` chains with one table,
  `BINDINGS: &[Binding]`, where `Binding` is a plain struct: `scope` (an enum: `Global`,
  `Prompt`, `Conversation`, `Sidebar`, `Attachments`), `code`, `modifiers`, `action` and
  `label` (`"Ctrl+N"`, `"Shift+Enter"`, `"↑"`). `action_for_key` walks the table with exactly
  today's rules (letters match either case; a Ctrl binding matches whatever else is held;
  single letters in the sidebar, chips and conversation don't match with Ctrl or Alt; global
  bindings win). Every existing keymap test passes unchanged. Add `keymap::labels(action)`,
  which joins every label bound to the action with " / " (`Shift+Enter / Alt+Enter / Ctrl+J`),
  and `keymap::first_label(action)` for the footer. Delete `Action::keys()`; the palette and
  help call `keymap::labels`. Actions with no binding (`ChoosePromptFile`, `ClearPromptFile`)
  show "palette".
- **Keys a pane or pop-up handles itself.** Each module that handles keys before the keymap
  (the sidebar and search box in `tui/app/keys.rs`, the chips, and every file in
  `tui/screens/`) gets one `KEYS: &[(&str, &str)]` const of (label, what it does) beside the
  `match` that handles them, for example `("Ctrl+S", "send this body once")`. That module's
  hint line (the request preview already has one at the bottom; add one where a pop-up has
  none) and the help screen both read it. A unit test per module presses each listed key and
  checks it is handled, so a list entry can't outlive its key.
- **Footer** (`tui/view/footer.rs`). Build the hints from the table and the `KEYS` consts,
  never from string literals. Per state, in this order:
  - chat list, no chats: `Ctrl+F search · Ctrl+N new chat · Ctrl+P palette · F1 all keys`
  - chat list: `Enter open · r rename · p pin · c dup · d delete · x export · Ctrl+N new ·
    Ctrl+P palette · F1 all keys`
  - search box: as today, ending in `Ctrl+N new · Ctrl+P palette · F1 all keys`
  - prompt, no chat open: `Tab focus · Ctrl+N new chat · Ctrl+P palette · F1 all keys`
  - prompt, chat open: `Enter send · Shift+Enter newline · Ctrl+O model · Ctrl+A attach ·
    F5 preview · Ctrl+N new · Ctrl+P palette · F1 all keys`; while a reply streams, `Esc stop`
    comes first
  - prompt, chat open and empty: also `↑ select message`, before `Ctrl+O model`
  - conversation, nothing selected: `↑/↓ select · PgUp/PgDn scroll · Ctrl+L log · Ctrl+N new ·
    Ctrl+P palette · F1 all keys`
  - conversation, a message selected: `e edit · r regen · d delete · y copy · l log · Esc
    prompt · Ctrl+N new · Ctrl+P palette · F1 all keys`, plus `t thinking` on a reply with thinking and
    `o image` on a message with an image
  - chips: as today, ending in `Ctrl+N new · Ctrl+P palette · F1 all keys`

  Every line ends with the same three hints, `Ctrl+N new` (or `new chat`), `Ctrl+P palette`
  and `F1 all keys`. When the line is wider than the terminal, drop hints from the right of the list, but keep
  `Ctrl+N`, `Ctrl+P palette` and `F1 all keys` (in that order, at the end). Never cut a hint
  in half. A status message still replaces the hints, as today.
- **Empty states**, key names from `keymap::first_label`, not literals:
  - conversation pane, no chat open: "No chat open." then T32's `+ New chat (Ctrl+N)` line,
    then `Ctrl+B shows the chat list` while the sidebar is hidden, or `or pick one from the
    chat list (Tab, then Enter)` while it is shown and has chats;
  - chat list with no chats: `No chats yet` then `Ctrl+N to start one`;
  - prompt placeholder while no chat is open: `No chat open: press Ctrl+N to start one.`
    (today's placeholder once a chat is open);
  - the status "No chat open", set in nine places (`tui/app/send.rs`, `history.rs`,
    `preview.rs`, `rewind.rs`, `exchange_log.rs`), becomes one function that returns
    `No chat open: press Ctrl+N to start one`.
- **Help** (F1, `tui/screens/help.rs`). List every key:
  - each command with all its labels (`keymap::labels`), in today's sections;
  - new sections "Chat list", "Search box", "Attachment chips" and one per pop-up (palette,
    model picker, request preview, params editor, exchange log list and detail, text input
    for rename and attach, confirm dialogs), each from that module's `KEYS`;
  - a first line: `The footer shows the keys for where you are. Ctrl+P runs any command by
    name.`, and T32's Mouse note kept;
  - help opens scrolled to the top each time; Esc closes it as well as F1 (add Esc if T32
    didn't). The title says how to scroll and close;
  - **?** also opens help whenever the prompt and the search box don't have focus (the chat
    list, the conversation, the chips), because GNOME Terminal and Xfce Terminal keep F1 for
    their own help and Mac keyboards need Fn for F-keys. Add it as a binding, so it shows in
    the table and the help;
  - a short "Key clashes" note: inside tmux press Ctrl+B twice (Ctrl+A twice in GNU screen);
    some terminals keep F1, so use ?; on macOS Ctrl+↑/↓ belong to Mission Control and in
    Windows Terminal Alt+arrows move between split panes, so use ↑ from an empty prompt; every
    command is also in the palette (Ctrl+P).
- **Spec:** PRODUCT_SPEC F10 "Key hints" and F10.11–F10.13 are already written (docs PR).
- **Tests**:
  - keymap unit tests: every `Action::all()` entry has a binding or is in the palette-only
    list; every binding, turned back into a `KeyEvent` and passed to `action_for_key` with its
    scope, gives its own action (no label without a key); no two bindings in one scope, or a
    scope and `Global`, share a key;
  - footer unit tests: for every state above, at 120 and 80 columns, the line ends with
    the `Ctrl+N`, `Ctrl+P`, `F1` hints in that order, fits the width, and doesn't end in a cut hint;
  - help unit test: at 80×24, scrolling from top to bottom shows every binding label, every
    `KEYS` entry and every action title;
  - scenario snapshots: a fresh start with no chats (Bucky's case) shows Ctrl+N in the
    conversation pane, the chat-list footer and the sidebar; Tab to the prompt, type, Enter
    shows the `No chat open: press Ctrl+N…` status; F1, End shows the last pop-up section, Esc
    closes help; a chat with a selected reply shows the selected-message footer;
  - update the snapshots the new placeholder and footer change, and list them in the PR.
- **Checks:** CI checks pass. No new crate, no new theme colour, no key changes what it does
  (the old keymap tests pass unchanged). After merge, the README's key table can point to F1
  for the full list (a `docs/` change).

---

## Comment cleanup

### [x] T34a. Cut comments that restate the code, outside the TUI (comments only)
The readability rules used to ask for a `///` doc comment on every public item, so almost
everything has one: 622 of 663 non-test functions (94%), most struct fields and enum
variants, about 2,100 `///` lines in `src/` against 17,500 lines of code. Most of them repeat
the name (`/// The provider's stop reason.` on `stop_reason`, `/// WebP.` on `WebP`, `/// An empty registry.` on `Generations::new`). AGENTS.md "Readability rules" now asks
for comments only where names and types can't say it. Bring the existing code in line.
T34a covers every file outside `tui/`, `cli/`, `wire.rs`, `storage/messages/` and
`config/sample.rs`, in `src/` and `tests/`; T34b does the same for those (see the dependency
list for why they wait).

- **Delete** a `///` or `//` comment that a reader would get from the item's name, type and
  signature, or that narrates the next line. Most single-line `///` on fields, variants,
  getters, `new` and test helpers go.
- **Keep** comments that say why (a provider quirk, an F-number, an SSE/HTTP spec rule, a bug
  avoided), or state a contract the signature hides (units, ordering, what `None` or an error
  means, side effects, the invariant behind an `expect`). Where a multi-line doc mixes both,
  keep only the lines that say why, shortened.
- **Trim module docs** (`//!`) to one to three lines: what the file is for and any rule it
  must keep. Drop lists of submodules or functions (`tui/app.rs` lists eleven).
- **Fix, don't keep, a comment that is wrong** about the code. If you can't tell which one is
  right, keep the code, delete the comment and say so in the PR.
- **No renames and no code changes**, even where a better name would replace a comment; list
  those in the PR description as follow-ups.
- **Checks:** CI checks pass with the same tests (comments in tests are in scope). The diff removes or edits only comment
  lines: `git diff -U0 main -- src tests | grep -E '^[-+]' | grep -vE '^(\+\+\+|---)' |
  grep -vE '^[-+]\s*(//|$)'` prints nothing. No snapshot changes. The PR description gives
  the comment line counts (`//!`, `///`, `//`) in the files it covers, before and after.
  As a rough guide, expect the `///` lines in those files to fall by more than half.

### [x] T34b. Cut comments that restate the code in the TUI, CLI and wire (comments only)
T34a's steps and checks, for `tui/`, `cli/`, `wire.rs`, `storage/messages/` and
`config/sample.rs` (comments in the Rust source only; the commented lines of the starter
config the user sees stay). Start from the latest `main`: by then T26 and T28–T33 have moved
code, so recount before writing the PR's before/after numbers.

## Bug fixes (from the 2026-12-16 bug hunt)

Found on main 61b6485 by running the release build in tmux against a mock server that sends
failures (HTTP 400/429, an Anthropic `event: error` inside a 200 stream, a connection dropped
mid-reply, a slow stream). Each bullet names the file where the problem lives as of 61b6485;
check it is still there before changing it. As in T28–T31, every TUI fix comes with a scenario
test that fails before the fix, and the PR says which test covers which bullet.

**Order.** T38 first: it fixes lost and mislabelled replies. T39 touches `tui/screens/`,
`tui/view/` and the help scroll in `tui/app.rs`, while T38 works in `engine/`, `generation/`,
`providers/`, `cli/send.rs` and `tui/app/`, so T39 can run alongside T38 (whichever merges
second rebases). T40 touches `cli/`, `Cargo.toml`
and `tests/tmux.rs`; it runs alongside T39 but **after T38**, because both change what `ask`
does when a stream fails.

### [x] T38. Stream errors and interrupted replies (F3, F3.8–F3.10)
- **An error event inside a 200 stream is saved as a successful empty reply**
  (`generation/mod.rs` `Generations::apply` ignores `StreamEvent::ProviderError`;
  `engine/send.rs` `read_chunks` keeps `SendResult::Completed`). Anthropic's
  `event: error` (`overloaded_error`) and Gemini's blocked-prompt feedback end up as an empty
  reply with status `ok` and exchange outcome `ok`. End the send as `SendResult::Error` with
  the provider's error JSON verbatim (PROVIDERS.md: "end as error"). The OpenAI-compatible
  adapter should do the same for a `data: {"error": {…}}` chunk.
- **A dropped connection throws away the partial reply** (`generation/mod.rs`
  `persist_finished`: on `SendResult::Error` the content is only the error string). Keep the
  text received so far, then a blank line and the error, with status `error` (F3.8). As today,
  an error reply is not sent in later requests.
- **Network errors don't say what failed** (`engine/send.rs`: `error.to_string()` gives
  "error sending request for url (…)" and "error decoding response body"). Add the source
  chain, so the user sees "connection refused", "timed out", a DNS or TLS error, or "connection
  closed before the reply finished". Same text in the TUI, `ask` and the exchange log.
- **Ctrl+Q mid-stream loses the reply and leaves the exchange `running`**
  (`tui/app/keys.rs`, `Effect::Quit`). When any chat is streaming, Ctrl+Q opens a confirm
  dialog ("N replies are still streaming. Stop them and quit?", Enter/y quit, Esc/n cancel).
  Quitting cancels each stream and saves its partial text as `stopped`, as Esc does, before
  the terminal is restored (F3.9). With nothing streaming, Ctrl+Q quits at once as today.
- **Deleting a streaming chat doesn't stop its request** (`tui/app/chat_list.rs`
  `delete_chat`), so the reply keeps downloading (and costing tokens) and "Chat N
  disappeared" shows later. Cancel the generation first, then delete (F3.10).
- **`ask` exits 0 after a provider error event** and prints the error on the same line as the
  partial reply (`cli/send.rs` `report_event`). Exit 1, and start the error on a new line.
- **Tests:** a mock stream with `event: error` after one text delta → message status `error`,
  content has the partial text and the error JSON, exchange outcome `error`; an OpenAI
  `{"error":…}` chunk does the same; a stream cut after one delta keeps the delta; a refused
  connection's message mentions the refusal; Ctrl+Q while streaming opens the dialog, `y`
  saves the partial text as `stopped` and quits, Esc keeps streaming; deleting a streaming
  chat leaves the mock server with no open request (or the generation cancelled); `ask` exit
  code 1 on an error event.

### [x] T39. Pop-up text and help layout (F10.12, F10.13)
- **F1 help: PgDn skips lines** (`tui/screens/help.rs` draws it, `tui/app.rs` pages it):
  the page step ignores the Mouse and Theme block pinned at the bottom, so three lines per page
  are never shown (at 130×38: "Delete remove", the MODEL PICKER and PALETTE headings). Page by
  the height of the scrolling part only.
- **F1 help layout:** the KEY CLASHES paragraph has hard line breaks in the middle of
  sentences ("Windows / Terminal uses / Alt+arrows…"); wrap it to the column width instead.
  Some rows and headings start one column left of their neighbours ("Tab / Shift+Tab",
  "CONVERSATION"); align them.
- **Palette key column overflows** (`tui/screens/palette.rs`): "Tab / Shift+TabNext pane",
  "Alt+↑ / Ctrl+↑Select previous message". Size the key column to the widest key, or keep a
  two-space gap.
- **Pop-up hint lines are cut off** at any width: the model picker ends "Enter choose (or
  typed text) ·", the palette "↑/↓ move sele". Wrap the hint to two lines, or widen the pop-up
  up to the screen width before cutting.
- **Plurals in confirm dialogs:** "This removes 1 messages and 1 exchanges." Use the singular
  for 1.
- **Confirm dialog indent:** the first body line is indented one space and the rest not
  ("Regenerate from this reply?" / "This deletes 1 message: this reply."). Use one indent.
- **Tests:** help snapshot after each PgDn shows every line exactly once across the pages;
  palette snapshot has a gap after every key; model picker and palette snapshots at 80 and
  130 columns show the whole hint; delete-chat dialog text for 1 message and 1 exchange.

### [ ] T40. CLI exit codes, config key order and the tmux smoke tests (F6, F11.5)
- **`models` exits 0 when providers fail** and prints each failing provider twice
  (`anthropic:` and then `anthropic: request to … failed: …`; `cli/mod.rs` or
  `cli/report.rs`). Print one heading per provider with its error under it, and exit 1 if
  any provider failed, after printing the others (F11.5).
- **Config `default_params` lose their key order:** `thinking = { type = "enabled",
  budget_tokens = 4000 }` is sent as `{"budget_tokens":4000,"type":"enabled"}`, because the
  `toml` crate is built without `preserve_order`. Turn the feature on (`Cargo.toml`) so params
  keep the order the user wrote, in the preview and on the wire.
- **Two tmux smoke tests fail on main** (`tests/tmux.rs`:
  `startup_lists_chats_and_ctrl_q_restores_the_terminal` and
  `mouse_capture_is_on_until_the_app_exits` wait for "Enter open", which the first frame no
  longer shows since T31's first-run notice and T36's footer). Wait for something the first
  frame always draws (for example the "Chats" border and a seeded chat title), and run the
  whole `--test tmux -- --ignored` suite before opening the PR. (Adding the tmux tests to CI is
  a `human/` change for Bucky.)
- **Tests:** `models` with one provider down exits 1 and still lists the other; the failing
  provider's name appears once; a TOML `default_params` table keeps its key order in
  `ask --dry-run`; the tmux suite passes.

## Ideas from OpenCode

From comparing OpenCode's terminal UI with ours (2026-12-16). Both tasks are TUI work, so as in
T28–T31 each UI change comes with a scenario test that fails before the change.

### [ ] T41. Token usage, estimated cost and the context panel (F1, F1.9, F3, F3.11–F3.13, F10.15)
- **Model facts in config** (new `config/models.rs`): parse `[models."provider:model"]`
  (`context_window`, `input`, `output`, `cache_read`, `cache_write`, `cache_write_1h`, and a
  `long_prompt` table with `over` and the same price keys). Unknown keys are errors naming the
  table, as for providers. Built-in values come from PROVIDERS.md § Usage and cost, exactly as
  listed: leave blanks out. Merge key by key under the user's table. Add a commented example to
  the sample config (`config/sample.rs`) showing one override and the `long_prompt` table.
- **Usage from every adapter** (`providers/`): extend `Usage` and `StreamEvent::Usage` with
  `cached_tokens`, `cache_write_tokens`, `cache_write_1h_tokens` and `reasoning_tokens`, and
  read them as PROVIDERS.md § Usage and cost says. Two fixes fall out of it: Anthropic's input
  must include cache reads and writes, and Gemini's output must add `thoughtsTokenCount`.
  Update the SSE fixtures with cached and reasoning counts.
- **Storage** (`storage/schema.rs`): migration 2 as ARCHITECTURE §4 says. `record_generation`
  saves the new counts and the cost on the message and the exchange; the exchange also gets
  `first_token_at`, set by the generation on its first text or thinking delta. Add a query
  for the chat's spent total (`SUM(exchanges.cost_usd)`) and include the new fields in the
  JSON export.
- **Cost** (one plain function, for example `engine::cost(&Usage, &ModelInfo) -> Option<f64>`,
  with the formula from PROVIDERS.md): worked out once when the reply is saved, from the config
  loaded at that moment. Stopped and error replies with usage get a cost too.
- **Reply footer** (`tui/view/conversation.rs` `status_line`): `stop: end_turn · 12,345 in
  (10,000 cached) · 678 out (512 reasoning) · 3.2s · 85 tok/s · $0.0123 est.`. Leave out any
  part whose figure is missing. Time = `finished_at − started_at`; speed = output tokens ÷
  (`finished_at − first_token_at`), shown only when that span is at least 0.5 s. Costs under a
  cent show four decimals, otherwise two. Thousands get separators.
- **Context panel** (`tui/view/sidebar.rs`): three lines at the bottom of the Chats pane for
  the open chat, as PRODUCT_SPEC F10 says: "Context", `41,230 tokens · 4% of 1M`, `$0.05 spent
  (est.)` (or "no prices for <target>"). It updates when a reply finishes, and while streaming
  shows the last finished reply's figures. With no chat open, or no reply yet, it is hidden. The
  chat list keeps at least five rows: at heights where it can't, hide the panel. With the
  sidebar hidden, the header ends with `41.2k · 4% · $0.05` and drops it before the prompt path
  when the line is too narrow.
- **Help:** add a line under the theme note saying where prices come from ("estimates from
  built-in or `[models]` prices; see PROVIDERS.md").
- **Tests:** adapter tests per provider type with cached and reasoning tokens (F3.11); the cost
  function for each rule (cache read, 5-minute and 1-hour writes, missing cache price falls
  back to input, `long_prompt` over the line, no price → `None`) (F3.12, F3.13); config merge
  and unknown-key error (F1.9); storage round trip of the new columns and the spent sum after a
  rewind; footer and panel snapshots at 80 and 130 columns, sidebar shown and hidden (F10.15);
  migration 1 → 2 on a database with existing rows.

### [ ] T42. Unread chats and recent models (F2, F2.5, F5, F5.5)
- **Unread marks** (`tui/app/`, `tui/view/sidebar.rs`): when a generation finishes (ok, error
  or stopped) for a chat that isn't open, add it to an in-memory unread set on `App` and draw a
  dot before its title in the chat list, in the theme's accent colour. Opening the chat removes
  it. Deleting a chat removes it.
- **Next unread chat:** new `Action::NextUnreadChat`, bound to **u** in the chat list and
  listed in the palette and the F1 help (through the keymap table, as T36 set up). It opens the
  next unread chat below the open one in list order, wrapping round; with none, the status says
  "No unread chats". Add `u next unread` to the chat-list footer hints only while some chat is
  unread.
- **Recent targets in the model picker** (`tui/screens/model_picker.rs`): a "Recent" group at
  the top with the five most recently used distinct targets, from the chats' `provider`,
  `model` and `updated_at` (a storage query; no new table). The rest of the list keeps its
  order and doesn't repeat them. With a filter typed, recent matches still come first. Mouse
  clicks work on the new rows as on the others.
- **Tests:** scenario: start a stream in chat A, open chat B, finish A's stream → A shows the
  dot; **u** opens A and clears it; **u** with none unread shows the status; deleting an unread
  chat leaves no mark. Picker: after chats on two targets, they are the first two rows, newest
  first, not repeated below (F5.5); filtering keeps the recent match first. Palette lists "Next
  unread chat"; help lists **u**.

## Mouse fixes (from the 2026-12-16 mouse test)

Bucky found clicking in the app "does nothing" in places. A full mouse test of main (0a5f782,
write-up in the project files, `open-prompts-bugs/mouse-test-2026-12-16.md`) found T32's
handlers mostly right but three bugs and some gaps. As in T28–T31, each change comes with a
scenario test that fails before the change.

### [ ] T43. Mouse: clicks redraw at once, the wheel scrolls lists, clickable footer keys, pop-ups close on an outside click (F10, F10.4–F10.6, F10.16–F10.19)
- **Clicks that only select or focus must redraw** (`tui/app/mouse.rs`). Today
  `click_conversation`, `click_chips` and the focus-only path of `click_sidebar` (a click on the
  border or an empty row) change state but never set `needs_redraw`, so the screen keeps the
  old frame until the next key press or resize: clicking a message seems to do nothing. Set
  `needs_redraw` once at the top of `handle_mouse` for every `Down` event, rather than in each
  branch, so a new click target can't forget it. Wheel and move events keep setting it only
  when something changed. In the same place, clear `status` on a click, as `handle_key` does
  for a key press.
- **The harness must catch a missing redraw** (`tui/scenario.rs`). The scenario draws after
  every event, which hid this bug. Make `feed`'s callers draw only when `app.needs_redraw` is
  set, then clear it, as `draw_pending` in `tui/mod.rs` does; keep `redraw()` for tests that
  want a forced frame. Fix any snapshot test that relied on the forced draw by setting
  `needs_redraw` in the code it tests, not by forcing a draw in the test.
- **The wheel scrolls lists; the highlight stays** (F10.6, F10.17). Over the chat list, the
  wheel now moves the selection by 3 chats, and the list only scrolls once the highlight hits
  the edge. Change it to move `list_top` by 3 rows, clamped to the list, without changing
  `selected` (the highlight may scroll out of view). A later ↑/↓ or Enter works from the
  highlight and scrolls it back into view, as now. Do the same in the palette, model picker
  and exchange log lists: each already records its drawn offset (`list_offset`,
  `entries_offset`, `drawn_top`); add a scroll offset the wheel moves and the draw uses, and
  keep the keyboard's "keep the selection visible" rule for key moves only.
- **A selected message is always visibly selected** (`tui/view/conversation.rs`). The `▌` mark
  is only on the message's header line, so clicking the lower half of a long reply whose header
  is scrolled off selects it with no visible change. Draw the mark in the left column of every
  line of the selected message (same style). Don't scroll the view on a click.
- **Click to place the cursor in the request preview and params editor**
  (`tui/screens/request_preview.rs`, `params_editor.rs`). They scroll with the wheel but a click
  inside the text does nothing. Reuse the prompt's click-to-cell code: move `prompt_cell` out of
  `tui/app/mouse.rs` into a small shared function (for example `tui/screens/textarea_click.rs`
  or beside `centred_popup`) that takes the textarea and its inner area, and call it from both
  screens and the prompt.
- **Exchange log detail: click a pane to make it active** (`tui/screens/exchange_log.rs`). A
  click inside the Request or Response pane sets it as the active pane (the `▸` mark and where
  PgUp/PgDn go), as Tab does.
- **Click outside a list pop-up closes it** (F10.18). Today a click outside any pop-up is
  ignored. For the palette, the model picker, the F1 help and the exchange log (list and detail
  view), a left click outside the pop-up's rectangle does what Esc does there. The request
  preview, params editor, text inputs (rename, attach path) and every confirm dialog keep
  ignoring outside clicks, because closing those can lose an edit. Update the T32 help line and
  the spec text that said a click outside never closes a pop-up.
- **Click the target in the header to change it** (`tui/view/header.rs`). Record the target
  text's rectangle when the header draws it (as the "+ New" label is recorded in
  `new_chat_rects`) and make a click on it run `Action::ChangeTarget` (same as Ctrl+O). Only
  when a chat is open. Draw it in `theme.accent()` so it reads as clickable.
- **Click a footer key hint to run it** (F10.19; asked for by Bucky 2026-12-16). Every key
  shown in the footer (`tui/view/footer.rs`) is a button: a click does exactly what pressing
  that key does in the current focus, through the same path. Today `hints` returns one
  `String`, so:
  - Build the footer as spans and record, while drawing, one rectangle per clickable key with
    the `KeyEvent` it stands for (a `RefCell<Vec<(Rect, KeyEvent)>>` on `App`, like
    `new_chat_rects`). A hint's rectangle covers its key label and its word (`Ctrl+N new`), so
    the target is wide enough to hit. Only hints `fit_hints` actually drew are recorded.
  - Turn labels into key events with one function: promote `key_events_for_label` in
    `tui/screens/mod.rs` out of `#[cfg(test)]` (keep the test use), so the label shown and the
    key run can't disagree. A paired hint (`↑/↓ select`, `PgUp/PgDn scroll`) is two targets:
    `↑` runs ↑, `↓` runs ↓, and the shared word is not clickable. A hint with no key
    (`type to filter`) is not clickable.
  - In `handle_mouse`, a left click on a recorded rectangle feeds the key through
    `handle_key` and changes nothing else (focus stays where it was, so `Enter send` sends from
    the prompt and `e edit` edits the selected message). While a pop-up or help is open the
    footer isn't clickable, because mouse events go only to the pop-up.
  - Draw the key labels in `theme.accent()` and the words in the current hint style, so the
    keys read as clickable. With `mouse = false` the footer looks the same and clicks do
    nothing.
  - Pop-up hint lines and dialog hints (`k keep params · Esc cancel`) are out of scope: dialogs
    keep the rule that no click confirms them.
- **Help:** update the Mouse section: clicking outside a list pop-up closes it, and the header
  target is clickable, and so is every key in the footer.
- **Scenario tests** (with the harness change above, so each one fails on main):
  - clicking a message changes the screen on that click (the `▌` mark and the footer's
    `e edit` hints appear) with no key press after it; same for clicking a chip and clicking
    the chat list's border (F10.16);
  - after a status message, a click clears it;
  - the wheel over a 30-chat list scrolls the rows: the open chat stays highlighted and the
    header still names it; a following ↓ moves the highlight from the open chat (F10.17);
    the same over the model picker with 12 targets;
  - clicking the fifth line of a long reply whose header is off-screen selects it and the mark
    is on the visible lines;
  - clicking inside the request preview's body and typing inserts at the clicked cell; same in
    the params editor;
  - in the exchange log detail view, clicking the Response pane moves `▸` there;
  - a click outside the palette, model picker, help and exchange log closes each; a click
    outside the request preview (with an edit made) and outside a delete confirm changes
    nothing (F10.18);
  - clicking the header's target opens the change-target picker; with no chat open it does
    nothing.
  - every footer hint in each focus (chat list, search, conversation with and without a
    selected message, prompt empty and not, chips) runs its key on a click: the end state
    matches pressing that key (compare snapshots), for example clicking `Ctrl+N new` opens the
    picker, `F1 all keys` opens help, `e edit` edits the selected message and `Esc prompt`
    focuses the prompt; clicking `↓` in `↑/↓ select` selects the next message; with a pop-up
    open, a click on the footer changes nothing; at 80 columns, a hint that was dropped to fit
    isn't clickable (F10.19).
- **tmux smoke test** (`tests/tmux.rs`): an SGR click on a message line (coordinates from
  `capture-pane`) changes the captured footer to the selected-message hints within one
  capture, with no key sent after the click.
- **Checks:** CI checks pass. No new crate. The PR lists which scenario covers each of
  F10.16–F10.19.

## Done log

<!-- One line per task PR: "T<n> — <date> — PR #<n> — <what changed>" -->
- T1 — 2026-12-10 — PR #2 — Cargo skeleton, module map with `//!` docs, `--version`.
- T2 — 2026-12-10 — PR #3 — `paths.rs`, `target.rs`, `config.rs` with provider defaults and `write_sample_config`.
- T3 — 2026-12-10 — PR #4 — SQLite storage: migrations, chats, messages, exchanges, search, export.
- T4 — 2026-12-10 — PR #5 — Attachment store and per-chat prompt files (blank default fallback in PR #6).
- T5 — 2026-12-10 — PR #7 — `WireRequest` (masking, placeholder expansion, curl export) and the SSE parser.
- T6 — 2026-12-10 — PR #10 — `Adapter` trait, neutral types and the Anthropic adapter; `adapter_for` deferred to T8.
- T12 — 2026-12-10 — PR #9 — Terminal setup and restore, event loop, `App` skeleton, empty layout snapshots (done before T7–T11).
- T7 — 2026-12-10 — PR #13 — OpenAI-compatible adapter.
- T8 — 2026-12-10 — PR #14 — Gemini adapter and `adapter_for`.
- T8a — 2026-12-10 — PR #16 — Split `config/` and `storage/messages/`; removed stale allows.
- T9 — 2026-12-10 — PR #17 — `engine::assemble_request` and `engine::send` (split into `engine/`).
- T24 (tests) — 2026-12-10 — PR #19 — `#[ignore]` live tests and the `lib.rs` target they need; manual run still to do.
- T10 — 2026-12-10 — PR #18 — Generation registry, spawn, cancel, persist; secrets redacted from stored text.
- T14 — 2026-12-10 — PR #20 — Markdown rendering, lazy highlighting, conversation view, raw view, scrolling.
- T11 — 2026-12-10 — PR #21 — CLI subcommands (`init`, `providers`, `models`, `ask`, `chats`, `export`, `log`).
- T13 — 2026-12-10 — PR #22 — Chat list, search, header, target picker, list actions (keys differ from the spec; fixed by T16b).
- T15 — 2026-12-10 — PR #23 — Prompt box, sending, live streaming, Esc stops, F4 editor.
- T16 — 2026-12-10 — PR #24 — Ctrl+E prompt file editing, choose/clear prompt file actions.
- T17 — 2026-12-10 — PR #25 — Params and headers editor (Ctrl+T), reserved keys, per-chat preview-before-send toggle.
- T18 — 2026-12-10 — PR #27 — Request preview: editable body, send edited, keep as params, copy as curl.
- T16a — 2026-12-10 — PR #28 — One-pass attachment import (6 error variants), in-place `init --force`, removed `state_dir`, shared provider test helpers.
- T16b — 2026-12-10 — PR #29 — Spec chat-list keys (Ctrl+F, r/p/c/d/x), split `App::apply` and the TUI tests, removed duplicates, more coverage.
- T19 — 2026-12-10 — PR #30 — Exchange log viewer (Ctrl+L) with masked headers and raw response.
- T20 — 2026-12-10 — PR #31 — Message selection, edit, rewind, regenerate, delete and copy; `l` on a reply.
- T21 — 2026-12-10 — PR #32 — Ctrl+A attach with completion, paste detection, chips, size warning. Deferred: `o` to open, images restored on edit (→ T25).
- T22 — 2026-12-10 — PR #33 — Palette (Ctrl+P), full help, dark/light themes, Ctrl+B sidebar, display-width wrapping, duplicate with history.
- T23 — 2026-12-10 — PR #34 — `--bench-startup` (1.9 ms first frame with 1,000 chats), `dist init`, `dist-workspace.toml`. `release.yml` is in the PR description, still to add on a `human/` branch.
- T25 — 2026-12-10 — PR #38 — Images restored when editing a user message, `o` opens an image, size warning on rewind sends.
- T27 — 2026-12-10 — PR #39 — DeepSeek built-in provider, fixture, live tests.
- T26 — 2026-12-13 — PR #47 — Grouped `App` state into `Composer`, `ChatList` and `ConversationView`; collapsed modal routing; merged the storage pairs.
- T27a — 2026-12-13 — PR #48 — Scenario harness with starter scenarios, plus tmux smoke tests.
- T28 — 2026-12-13 — PR #49 — Clear overlays, grow the prompt, wrap at spaces, redraw after `$EDITOR`.
- T29 — 2026-12-13 — PR #50 — Focused borders, status clearing, Esc to the prompt, picker Enter, selection scrolling.
- T30 — 2026-12-14 — PR #51 — `ask` starts from provider defaults, plain log values, scheme-aware masking, `curl -N`.
- T31 — 2026-12-14 — PR #53 — Auto-title from the first message, `t` toggles thinking, first-run notice ignores local-only setup, OSC 52 copy text, provider-switch params warning.
- T32 — 2026-12-14 — PR #54 — `mouse` setting and capture modes, shared pane layout, click to focus/open/select, prompt click-to-cursor, wheel scrolling, pop-up row clicks, help Mouse note and scrolling.
- T33 — 2026-12-15 — PR #57 — Gruvbox Dark, Catppuccin Mocha and Solarized Light themes: palette per theme, Markdown and syntect colours, vendored theme files, unknown-theme status and help theme note.
- T35 — 2026-12-15 — PR #58 — Aligned `providers` table with API labels, key-source statuses and missing-key hints; shared wording in `models`; key-source helper in config.
- T37 — 2026-12-15 — PR #59 — Scroll arrows move through tall selected messages before stepping; PgUp/PgDn work from the prompt; Alt+Up/Down and Up in an empty prompt select messages; updated key labels and footer hints.
- T34a — 2026-12-15 — PR #60 — Cut restating comments and trimmed module docs outside the TUI (comment lines 1336 → 559); no code or snapshot changes.
- T36 — 2026-12-15 — PR #61 — Single keymap binding table and labels, footer hints from the table and `KEYS` consts, Ctrl+N empty states and shared status, complete F1 help with key-clash/mouse notes and Esc close, and missing T32 `+ New` labels with clicks.
- T34b — 2026-12-15 — PR #62 — Cut restating comments and trimmed module docs in the TUI, CLI, wire, message storage and sample config (comment lines 1983 → 886); no code or snapshot changes.
- T38 — 2026-12-16 — PR #65 — In-stream provider errors and cut streams save partial text plus the error (F3.8); network errors include their source chain; Ctrl+Q while streaming confirms and drains stopped replies before exit (F3.9); deleting a streaming chat cancels it (F3.10); `ask` exits 1 on error events on a new line.
