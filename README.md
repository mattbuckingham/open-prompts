# open-prompts

A fast, keyboard-driven terminal app for technical users who want full control over what they
send to LLM APIs. Run many chats at once across Anthropic, OpenAI, Google Gemini, DeepSeek, Ollama and any
OpenAI-compatible endpoint. Each chat has a system prompt file you edit in your own editor, and
you can attach images. You can preview and edit the exact HTTP request, read the raw log of every
exchange, and rewind to any message to edit it and get a new reply.

> Stack: **Rust** · ratatui · tokio · reqwest (rustls) · SQLite (bundled) · released with cargo-dist.
> (An earlier Python + Textual plan is superseded.)
>
> Status: in development. Tasks T1–T23 are merged: the core library, CLI and the full TUI
> (request control, history editing, images, palette, themes and release config). Open:
> T24's manual live run, the release workflow, and fix-up tasks T25–T26, and T27 (DeepSeek as a built-in provider). The app is built task
> by task by AI coding agents (OpenCode) following the docs below.

## Docs for agents

| File | Purpose |
|---|---|
| [`AGENTS.md`](AGENTS.md) | Rules, stack, readability rules, branch/PR workflow; OpenCode loads it automatically |
| [`opencode.json`](opencode.json) | Also loads `docs/ARCHITECTURE.md` into every session |
| [`docs/PRODUCT_SPEC.md`](docs/PRODUCT_SPEC.md) | Features F1–F11 with acceptance criteria |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Modules, schema, request assembly, streaming, event loop, testing, release |
| [`docs/PROVIDERS.md`](docs/PROVIDERS.md) | Raw HTTP formats, SSE shapes, image formats, model IDs (verified 2026-12-09; DeepSeek 2026-12-10) |
| [`docs/TASKS.md`](docs/TASKS.md) | Ordered tasks in 5 milestones plus cleanup tasks, one PR each, with a Done log |

## Using these docs with OpenCode

1. Start `opencode` in the repo. It reads `AGENTS.md` and `opencode.json` on its own.
2. For each task, prompt:
   *"Read AGENTS.md and docs/TASKS.md. Do task T1 only, on a new agent/ branch. Open a draft PR to main when the checks pass, then stop."*
3. Review the PR, mark it ready for the full review, merge, then tick the task on a `human/` or `docs/` branch.

## Building and running

### Prerequisites

- **Rust, stable channel**, installed with [rustup](https://rustup.rs). The crate uses edition
  2024, so Rust 1.85 or newer is required. `rust-toolchain.toml` pins the `stable` channel with
  `rustfmt` and `clippy`, so rustup picks the right toolchain when you run `cargo` in the repo.
- **A C compiler and CMake.** The TLS stack (rustls with aws-lc) compiles some C code. On Linux
  install `build-essential` and `cmake` (or your distro's equivalents); on macOS the Xcode
  command line tools plus `brew install cmake`; on Windows the MSVC build tools and CMake.
- SQLite does **not** need to be installed: it is bundled and compiled into the binary.

### Build

```bash
git clone https://github.com/mattbuckingham/open-prompts
cd open-prompts
cargo build --release --locked        # binary at target/release/open-prompts
```

`--locked` builds with the exact dependency versions in `Cargo.lock`, the same as CI. A plain
`cargo build` gives a faster-compiling debug build at `target/debug/open-prompts`.

### Run

```bash
cargo run --release --locked          # open the TUI
cargo run --release --locked -- --help  # pass arguments after `--`
```

Or install the binary onto your `PATH` (`~/.cargo/bin`):

```bash
cargo install --locked --path .       # from your checkout
cargo install --locked --git https://github.com/mattbuckingham/open-prompts   # without cloning
```

Running `open-prompts` with no subcommand opens the TUI. It needs an interactive terminal. Press
**F1** for the key list; **Ctrl+N** starts a new chat, **Ctrl+O** picks the provider and model,
**Enter** sends (Shift/Alt+Enter or Ctrl+J for a newline), **F5** previews the exact request,
**Ctrl+L** shows the exchange log and **Ctrl+Q** quits. System prompt files open in `$VISUAL`
or `$EDITOR` (falling back to `vi`).

### Configure

```bash
open-prompts init            # writes config.toml and prompts/default.md
open-prompts init --force    # replace an existing config.toml (prompts/default.md is kept)
```

The config file is optional: with none, every provider uses its built-in defaults. `init` writes
a commented starter file (mode 0600 on Unix) that you can trim to the values you want to change.

| | Linux and macOS | Windows |
|---|---|---|
| Config file | `$XDG_CONFIG_HOME/open-prompts/config.toml` (default `~/.config/open-prompts/config.toml`) | `%APPDATA%\open-prompts\config.toml` |
| System prompts | `prompts/` next to the config file | same |
| Chat history (`chats.db`) and attachments | `$XDG_DATA_HOME/open-prompts/` (default `~/.local/share/open-prompts/`) | `%LOCALAPPDATA%\open-prompts\` |

Set `OPEN_PROMPTS_CONFIG` to an **absolute** path to use a different config file. macOS uses
the same `~/.config` and `~/.local/share` paths as Linux, not `~/Library`.

### API keys

Keys are read from environment variables by default, so nothing secret needs to be in the
config file:

| Provider | Environment variable | Default model |
|---|---|---|
| `anthropic` | `ANTHROPIC_API_KEY` | `claude-opus-5-5` |
| `openai` | `OPENAI_API_KEY` | `gpt-6.2-sol` |
| `gemini` | `GEMINI_API_KEY` (falls back to `GOOGLE_API_KEY`) | `gemini-3.8-flash` |
| `ollama` | none needed (`local = true`, `http://localhost:11434/v1`) | `llama3.3` |

```bash
export ANTHROPIC_API_KEY=sk-ant-...
open-prompts providers       # shows "ready", "local" or "missing key (VAR)" for each provider
```

To read a key from a different variable, set `api_key_env = "MY_VAR"` in that provider's table.
A plain `api_key = "..."` also works but is stored unencrypted; the environment variable wins
when both are set. Any other OpenAI-compatible endpoint is a new table:

```toml
[providers.openrouter]
type = "openai"              # anthropic, openai or gemini
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"
default_model = "openrouter/auto"
```

Other provider fields: `models`, `default_params`, `headers`, `system_role`, `local`, `enabled`.
`[settings]` takes `default_target`, `prompts_dir`, `default_prompt_file`,
`preview_before_send`, `log_bodies`, `image_warn_bytes` and `theme` (`dark` or `light`).
Unknown fields are an error, so typos fail at startup. See [`docs/PROVIDERS.md`](docs/PROVIDERS.md)
for the defaults.

### Command line

| Command | What it does |
|---|---|
| `open-prompts` | Open the TUI |
| `open-prompts init [--force]` | Write the starter config and prompts directory |
| `open-prompts providers` | List providers and whether each can authenticate |
| `open-prompts models [PROVIDER]` | List models from the providers' list endpoints |
| `open-prompts ask -m PROVIDER:MODEL [PROMPT]` | Send one prompt and print the reply; reads stdin when `PROMPT` is omitted |
| `open-prompts chats [QUERY]` | List saved chats, optionally searching titles and messages |
| `open-prompts export ID [FILE] [--json]` | Export a chat as Markdown (or JSON) to a file or stdout |
| `open-prompts log [CHAT_ID] [--exchange ID] [--raw]` | Show the exchange log, or one exchange in full |
| `open-prompts --bench-startup` | Open the TUI, print the time to the first frame and exit |

`ask` options: `-s/--system FILE` system prompt, `-p/--params JSON` provider-native body fields,
`-i/--image FILE` (repeatable), `--dry-run` prints the masked wire request without sending, and
`--save` stores the chat in the history. For example:

```bash
echo "Explain SSE in one line" | open-prompts ask -m anthropic:claude-opus-5-5 --dry-run
open-prompts ask -m ollama:llama3.3 -p '{"temperature":0.2}' "hello"
```

`--dry-run` still needs the provider to be configured (a key, or `local = true`).

### Tests

```bash
cargo test --locked                                    # full offline suite; no network or keys needed
cargo fmt --all --check                                # formatting, as CI runs it
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --release --locked -- --ignored startup     # startup-time budget (Linux, needs `script`)
OPEN_PROMPTS_LIVE=1 cargo test --locked --test live -- --ignored --nocapture   # real API calls
```

The live tests send one text and one image request to each provider that has a key and skip the
rest. They cost a little money and print the masked request and raw response.

## Releases

Releases are built with cargo-dist (`dist-workspace.toml`) for Linux, macOS and Windows. Once the
first release is published, the prebuilt binary installs with:

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/mattbuckingham/open-prompts/releases/latest/download/open-prompts-installer.sh | sh
```
