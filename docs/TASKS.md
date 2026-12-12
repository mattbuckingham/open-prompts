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
- **Cleanup (from the 2026-12-10 code review):** T16b needs T16 and must merge **before T17**:
  it reshapes `tui/app/input.rs`, `tui/app/tests.rs` and the keymap, which T17–T22 all extend.
  T17 onwards needs T16b. T16a needs T16 and touches no `tui/` file, so it can run alongside
  T16b and T17–T20; T21 needs T16a (it calls `attachments::import`).
- T24's tests are merged; its manual step is Bucky's and can happen at any time.
- **Fix-ups (from the 2026-12-10 final review):** T25 and T26 need T23. Both touch
  `tui/app/`, so run them in order: T25 first (it fixes a bug), then T26.
- **Providers:** T27 (DeepSeek) needs T23. It touches no `tui/` or `storage/` file, so it can
  run alongside T25 and T26.
- **Bug fixes (from the 2026-12-12 bug hunt):** T28–T31 need T27. T28 goes first: it unblocks
  the README's pop-up screenshots. T29 touches the same `tui/view/` and `tui/app/` files as
  T28, so it starts once T28 has merged. T30 touches only `cli/` and `wire.rs`, so it can run alongside T28 and T29. T31 starts once T29 has merged.
  **T26 now waits for T28 and T29** (all three reshape the same TUI code); run it after them.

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

### [ ] T26. Tidy `App`, modal routing and storage pairs (no behaviour change)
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
provider. Each bullet names the file where the problem lives as of main 46f3656; check it is
still there before changing it. Every fix needs a test (a `TestBackend` snapshot or an
`App`-level test) that fails before the fix.

### [ ] T28. Rendering and layout (F3, F10)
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
- **Tests:** snapshot of each overlay drawn over a full conversation shows no text from behind
  it; a 3-line prompt shows 3 lines; a long word-wrapped paragraph breaks at spaces; a chat with
  a 40-character title still shows `~` while streaming; light theme uses the light syntect
  theme; a long confirm message wraps; chips and conversation show the same size for one image.

### [ ] T29. Focus and navigation (F8, F10)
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

### [ ] T30. CLI `ask` defaults, log output and wire masking (F1, F6, F11)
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

### [ ] T31. Chat behaviour (F2, F3.7, F5.4, F10.3)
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
