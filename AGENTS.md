# AGENTS.md — open-prompts

You are building **open-prompts**: a fast, keyboard-driven terminal (TUI) app, written in
**Rust**, for highly technical users who want **full control over what is sent to LLM APIs**.
Users run many chats at once, each on its own provider and model (Anthropic, OpenAI, Google
Gemini, DeepSeek, Ollama and any OpenAI-compatible endpoint). Each chat has a system prompt that lives
in a plain file the user edits in their own editor. Users can attach images, preview and edit
the exact HTTP request before it is sent, read the raw log of every request and response, and
rewind a chat to any earlier message to edit it and get a new reply.

**Out of scope:** tool calling, function calling, MCP, agents, and comparing models side by side.

## Read before you work

| Doc | Read it when |
|---|---|
| `docs/PRODUCT_SPEC.md` | Always, before starting a task. It defines what "done" means. |
| `docs/ARCHITECTURE.md` | Before touching any module. It is loaded automatically via `opencode.json`. |
| `docs/PROVIDERS.md` | Before writing or changing anything that builds requests or parses responses. |
| `docs/TASKS.md` | To pick the next task. Work one task at a time, in order, except where its dependency list allows parallel work. |

If these docs conflict, the order of authority is: the user's message > `AGENTS.md` >
`PRODUCT_SPEC.md` > `ARCHITECTURE.md` > `PROVIDERS.md` > `TASKS.md`.

## Product principle: the user controls the wire

This principle overrides convenience everywhere in the code:

1. **Nothing hidden.** The app sends only what the preview shows: the model, the message
   history, the system prompt from the chat's file, the chat's own params and headers, and
   the few app-owned fields listed in `ARCHITECTURE.md` § Request assembly. No injected
   instructions, no silent defaults, no automatic retries, no "helpful" rewriting of history,
   no automatic image resizing.
2. **What you preview is what you send.** The preview is built by the same code path that
   sends. An edited preview is sent exactly as edited (after attachment placeholders are expanded).
3. **Everything is logged.** Every request (keys masked) and every raw response is stored.
4. **Errors are shown, not hidden.** If the API rejects a request, show the provider's own
   error body. Never retry or "fix" the request silently.

## Stack (final — the user chose Rust on 2026-12-09; do not change without their approval)

The user's criteria: **human-readable code, installable by others, fast startup.** Build
time does not matter. An earlier Python + Textual plan is **superseded**; ignore any trace of it.

| Concern | Choice (versions current as of 2026-12-09) |
|---|---|
| Language | Rust **stable**, edition **2024**. `rust-toolchain.toml` pins `channel = "stable"` with `rustfmt` and `clippy`. |
| TUI | **ratatui 0.30** (use its re-exported `ratatui::crossterm`; add `crossterm 0.29` directly only to enable the `event-stream` feature, same version) |
| Text input | **ratatui-textarea 0.9** for the prompt box and JSON editors |
| Async runtime | **tokio 1** (`rt-multi-thread`, `macros`, `sync`, `time`, `fs`) + **tokio-util 0.7** (`CancellationToken`) + **futures-util 0.3** |
| HTTP | **reqwest 0.13** with `default-features = false`, features `rustls`, `stream`, `http2`, `charset`. Our own small SSE parser. **No vendor SDKs or LLM wrapper crates**: they add headers, fields and retries the user can't see. |
| Storage | **rusqlite 0.43** with the `bundled` feature (SQLite compiled in; nothing to install) |
| Serialization / config | **serde 1** (+ derive), **serde_json 1** with `preserve_order` (previews keep key order), **toml 1** |
| Markdown | **pulldown-cmark 0.13**, rendered to ratatui `Text` by our own `tui/markdown/` |
| Syntax highlighting | **syntect 5.3** with `default-features = false`, features `default-syntaxes`, `default-themes`, `plist-load`, `regex-fancy` (pure Rust). `plist-load` reads the vendored `.tmTheme` files in `src/tui/themes/` (T33). Loaded lazily, off the startup path. |
| CLI | **clap 4** (derive) |
| Images | **sha2 0.11**, **base64 0.23**, **imagesize 0.15** (dimensions from headers), **open 5** (system viewer) |
| Errors | **thiserror 2** for module error enums; **anyhow 1** only in `main.rs` and `cli/` |
| Paths | **directories 6** for the home directory; XDG rules implemented in `paths.rs` |
| Tests | `cargo test`; **wiremock 0.6** mock HTTP server; ratatui `TestBackend` + **insta 1** snapshots; **tempfile 3** |
| Lint / format | `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check` |
| Distribution | **cargo-dist 0.34** (`dist`): GitHub Releases with prebuilt binaries and shell / PowerShell installers; also `cargo install --locked` |

Commit `Cargo.lock`. No other dependencies without asking the user. Prefer the standard
library when it is just as clear.

## Readability rules (the user must be able to read and change this code)

- **Plain, boring Rust.** Concrete types, `match`, `for` loops, early returns. A slightly
  longer obvious version beats a short clever one.
- **No clever generics.** Generic parameters only where a std or crate API demands them.
  Use an `enum` for fixed sets (providers, events, screens) instead of trait objects or
  type-level tricks. The one trait in the design is `providers::Adapter`.
- **No macros of our own** (`macro_rules!` or proc macros). Derive macros from serde, clap
  and thiserror are fine.
- **No `unsafe`.** `#![forbid(unsafe_code)]` at the crate root.
- **No `unwrap()` / `expect()` outside tests**, except where the value is provably valid at
  that line, with a comment saying why. Use `?` and typed errors.
- **Avoid explicit lifetimes** in our own types; clone small data (strings, ids) instead of
  borrowing across structs.
- **Short module docs.** Every file starts with one to three `//!` lines: what the file is
  for and any rule it must keep ("never performs HTTP"). Don't list its submodules, types or
  functions; the code shows those, and a list goes stale.
- **Small files and functions.** Aim for files under ~400 lines and functions under ~50.
  Split by responsibility, following the module map in ARCHITECTURE.md.
- **Names say what things are:** `assemble_request`, `ChatId`, `StreamEvent::TextDelta`.
  No abbreviations except `id`, `url`, `json`, `http`, `sse`, `db`.
- **Comments say why, never what.** Code should explain itself through names and types;
  this is a binary, so nobody reads rustdoc and `///` is never required. Write a comment
  (`///` or `//`) only for something a reader can't get from the code:
  - **why** it is this way: a provider quirk, a spec rule (cite the F-number or the
    SSE/HTTP spec), a bug or race it avoids, a choice that looks wrong but isn't;
  - **a constraint the code can't show:** a security or data-loss rule ("never logs the
    key"), the invariant behind an `expect` or a cast, a unit that no name or type can carry.

  Everything else goes, however short: comments that restate the name or type
  (`/// The chat's id.`, `/// Lowercase hex.`, `/// In bytes.`), say what a function
  returns in a case the signature or body already shows (``/// `—` while running.``),
  label struct fields, enum variants or the key that triggers them, narrate the next
  line, or describe what a test checks. If a comment is needed to say *what* something is
  or does, rename it or change its type instead. When you change code, fix or delete the
  comments on it: a wrong comment is worse than none. Don't add comments to code your
  task doesn't touch.

## How to work (git, branches and PRs)

The repo is `mattbuckingham/open-prompts` (public). A CI path guard enforces branch prefixes:

| Branch prefix | Who | May change |
|---|---|---|
| `agent/` | coding agents (you) | code: `src/`, `tests/`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `dist-workspace.toml`, plus `docs/TASKS.md` to record the task. **Not** other `*.md`, other `docs/` or `.github/`. |
| `docs/` | Claude (docs) | Markdown and `docs/` only |
| `human/` | Bucky | anything |

Per task:
1. Pick the first unchecked task in `docs/TASKS.md` (or the one the user names). Do only that task.
2. `git switch main && git pull`, then `git switch -c agent/t<n>-<short-name>`
   (e.g. `agent/t03-storage`).
3. Read the files the task touches before editing. Keep changes inside the task's scope.
4. Write or update tests in the same change. Every task lists the tests it needs.
5. Run the same checks as CI, and make them all pass:
   `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --locked`
6. Commit with a message starting `T<n>: `. Push and open a PR to `main` titled
   `T<n>: <task name>`. Open it as a **draft** first (cheap automated review), fix findings,
   then mark it ready (full review). The PR body lists the task's acceptance criteria and
   which test covers each.
   Pushes to a draft are not reviewed again, so fix the draft review's findings in as few
   pushes as you like, then mark it ready.
   **Review findings:** fix every `blocker`. Fix a `should-fix` when it is inside the task's
   scope; if you disagree, or it is outside the scope, reply with why and list it under
   "Open review findings". Leave `nit`s; they never fail the check. Stop after
   **3 review rounds on the ready PR**: if blockers or should-fix items remain, list them in
   the PR description under "Open review findings" and stop. Don't add defensive edge cases
   the task doesn't ask for to satisfy the reviewer; plain code that meets the task's checks
   is the goal.
7. **Record the task in the same PR.** After `gh pr create`, tick the task in
   `docs/TASKS.md` and add its Done log line
   `T<n> — <YYYY-MM-DD> — PR #<n> — <what changed>`, then commit (`T<n>: Record the task`)
   and push. This is the one `docs/` path an `agent/` branch may change, and the path guard
   enforces that. If the PR is closed without merging, untick the task on the same branch. If
   another doc is wrong or unclear, say so in the PR description instead of changing it.
8. Stop and summarise. Do not start the next task unless asked.

The AI reviewer checks PRs against `.github/review/standards.md`; follow it as well as this file.

## Hard rules

- **TUI changes are tested through scenarios.** A change to what the screen shows or where
  keys go comes with a scenario test (`tui/scenario.rs`, see ARCHITECTURE §10) that snapshots
  the screen, cursor and focus after the key presses a user would make. A bug fix's scenario
  must fail before the fix.
- **Never make real network calls in tests.** Use `wiremock` with SSE fixtures from
  `tests/fixtures/sse/`. No test may need an API key.
- **Never reveal an API key.** Keys come from env vars or the config file only. Mask them
  (first 6 + `…` + last 4 characters) in previews, logs, errors and exports. `Copy as curl`
  uses `$ENV_VAR` references instead of the key. Never store an unmasked key in SQLite.
- **One path for building requests.** `engine::assemble_request()` is the only code that
  produces a `WireRequest`. The preview, the sender, the CLI `--dry-run` and the logs all use it.
- **Provider JSON shapes stay in `src/providers/`.** UI, storage and engine never build or
  parse provider-specific JSON.
- **The UI loop never waits on the network.** HTTP runs in tokio tasks that report back
  through a channel. SQLite is used only from the UI loop, with small indexed queries.
- **Restore the terminal on every exit path**, including panics (a panic hook leaves raw mode
  and the alternate screen before the message prints).
- **Model IDs and default params live in config defaults only** (`src/config/providers.rs`). Verify any
  model ID or API field against the provider's live docs before adding it; your training data
  is out of date (see `docs/PROVIDERS.md`).
- **Destructive history edits need confirmation** that states how many messages will be deleted.
- **Ask, don't guess,** when a requirement is ambiguous or a task needs a new dependency.

## Commands

```bash
cargo build                                     # debug build
cargo test --locked                             # all tests (as CI runs them)
cargo test --locked --test tmux -- --ignored    # real-terminal smoke tests (needs tmux)
cargo fmt && cargo clippy --all-targets -- -D warnings
cargo run --                                    # launch the TUI
cargo run -- ask -m anthropic:claude-opus-5-5 --dry-run "hello"   # print the exact request
cargo build --release                           # optimized binary: target/release/open-prompts
cargo install --path . --locked                 # install locally
dist plan                                       # preview release artifacts (cargo-dist)
cargo llvm-cov --summary-only                   # optional: line coverage per file (cargo install cargo-llvm-cov)
```

`tests/cli.rs` runs the built binary with a cleared environment (which drops `LLVM_PROFILE_FILE`), so `cargo llvm-cov` reports `src/cli/` as
0 % even though those tests cover it.
