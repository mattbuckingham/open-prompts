# open-prompts

**A fast, keyboard-driven terminal client for LLM APIs, built for people who want to see and
control every byte they send.**

Talk to Anthropic, OpenAI, Google Gemini, DeepSeek, Ollama and any OpenAI-compatible endpoint
from one app. Run many chats at once, each with its own provider, model and system prompt file.
Preview and edit the exact HTTP request before it goes out, read the raw log of every exchange,
and rewind any conversation to edit a message and get a new reply.

![A chat with Claude in open-prompts: the chat list on the left, a streamed Markdown reply with a highlighted Rust code block on the right](docs/images/chat.png)

## Why open-prompts

- **Nothing hidden.** The app adds no system prompt, no default parameters and no retries.
  What you see in the request preview is what goes over the wire, and the raw response is
  logged as it arrived.
- **Your prompts are files.** Each chat's system prompt is a plain file on disk. Edit it in
  your own editor, keep it in git, or share one file between chats. It is re-read on every
  send.
- **Native APIs, no SDKs.** Requests are raw HTTP in each provider's own format, so
  provider-specific fields (thinking settings, safety settings, anything new) pass straight
  through from the chat's params.
- **Local and private.** History lives in one SQLite file on your machine. No telemetry, no
  account, no cloud sync. API keys come from environment variables and are masked everywhere
  they are shown.
- **Fast.** Native Rust binary with SQLite compiled in; only the chat list loads at startup.

## Features

| | |
|---|---|
| **Many providers** | Anthropic, OpenAI, Gemini, DeepSeek and Ollama built in; add any OpenAI-compatible endpoint (OpenRouter, Groq, a local server) with four lines of config |
| **Concurrent chats** | Every chat streams independently. Start a reply, switch chats, send another; a `~` in the chat list marks each chat that is still streaming |
| **Streaming Markdown** | Replies render as Markdown with syntax-highlighted code blocks. Provider reasoning shows in a collapsed *Thinking* section. Ctrl+R toggles the raw text |
| **Request preview** | F5 shows method, URL, headers (auth masked) and the JSON body. Edit the body and send it once, keep the edits as the chat's params, or copy the request as a `curl` command that reads the key from its env var |
| **Params and headers** | Ctrl+T edits each chat's provider-native request fields and extra headers as JSON |
| **Exchange log** | Ctrl+L lists every request and its raw response (SSE text included) with status, outcome and timing |
| **Rewind and edit** | Edit any earlier user message and resend, regenerate from any reply, edit a reply in place, delete or copy a message |
| **Images** | Attach PNG, JPEG, GIF or WebP (Ctrl+A). Images are sent byte-for-byte in each provider's native format, never resized or re-encoded |
| **History** | Search titles and message text, pin, rename, duplicate, delete, and export chats as Markdown or JSON |
| **Model picker** | Ctrl+O lists suggested models plus the live list from each provider; type any `provider:model` |
| **Command palette** | Ctrl+P reaches every action; F1 shows the keys; dark and light themes |
| **Scriptable CLI** | `open-prompts ask` sends one prompt from the shell, with `--dry-run` to print the exact request |

Several chats can stream at the same time:

![Two chats streaming at once, marked with ~ in the chat list, while a DeepSeek reply streams in the conversation pane](docs/images/concurrent-chats.png)

And `--dry-run` prints the exact request the app would send, with the key masked:

![The output of open-prompts ask --dry-run: the POST line, headers with the API key masked, and the JSON body with the system prompt from the file](docs/images/dry-run.png)

## Install

open-prompts is installed from source for now; prebuilt binaries are not published yet.

You need **Rust 1.85 or newer** (install with [rustup](https://rustup.rs)) and a **C compiler
plus CMake**, which the TLS library needs to build:

- Linux: `build-essential` and `cmake` (or your distro's equivalents)
- macOS: the Xcode command line tools and `brew install cmake`
- Windows: the MSVC build tools and CMake

SQLite does not need to be installed: it is compiled into the binary.

```bash
cargo install --locked --git https://github.com/mattbuckingham/open-prompts
```

This puts `open-prompts` in `~/.cargo/bin`. To build from a checkout instead:

```bash
git clone https://github.com/mattbuckingham/open-prompts
cd open-prompts
cargo install --locked --path .        # or: cargo build --release --locked
```

## Quick start

```bash
export ANTHROPIC_API_KEY=sk-ant-...   # or OPENAI_API_KEY, GEMINI_API_KEY, DEEPSEEK_API_KEY
open-prompts providers                # shows which providers are ready
open-prompts                          # open the app
```

No config file is needed: every provider has built-in defaults. In the app, press **Ctrl+N**
for a new chat and pick a model, press **Tab** to move to the prompt box, then type and press
**Enter**. **F1** shows every key.

To customise providers and defaults, write a starter config:

```bash
open-prompts init       # writes config.toml and prompts/default.md
```

## Keys

| Key | Action |
|---|---|
| Enter · Shift+Enter (or Alt+Enter, Ctrl+J) | Send · new line |
| Ctrl+N · Ctrl+O | New chat · change the chat's model |
| Ctrl+E | Edit the chat's system prompt file in `$VISUAL` / `$EDITOR` |
| Ctrl+T | Edit the chat's params and headers |
| F5 | Preview (and optionally edit) the request, then send |
| F4 | Write the prompt in `$EDITOR` |
| Ctrl+A | Attach an image |
| Esc | Stop the reply that is streaming |
| Ctrl+Up · Ctrl+Down | Select the previous · next message |
| e · r · d · y · l · o | On the selected message: edit · regenerate · delete · copy · open its log entry · open its image |
| Ctrl+L | Exchange log |
| Ctrl+R | Toggle raw text |
| Ctrl+B · Ctrl+F | Toggle the sidebar · search chats |
| r · p · c · d · x | In the chat list: rename · pin · duplicate · delete · export |
| Tab | Move focus between the chat list, conversation and prompt |
| Ctrl+P · F1 | Command palette · help |
| Ctrl+Q | Quit |

## Configuration

| | Linux and macOS | Windows |
|---|---|---|
| Config file | `$XDG_CONFIG_HOME/open-prompts/config.toml` (default `~/.config/open-prompts/config.toml`) | `%APPDATA%\open-prompts\config.toml` |
| System prompts | `prompts/` next to the config file | same |
| Chat history (`chats.db`) and attachments | `$XDG_DATA_HOME/open-prompts/` (default `~/.local/share/open-prompts/`) | `%LOCALAPPDATA%\open-prompts\` |

Set `OPEN_PROMPTS_CONFIG` to an absolute path to use a different config file. macOS uses the
same `~/.config` and `~/.local/share` paths as Linux.

### Providers and API keys

| Provider | Key variable | Default model |
|---|---|---|
| `anthropic` | `ANTHROPIC_API_KEY` | `claude-opus-5-5` |
| `openai` | `OPENAI_API_KEY` | `gpt-6.2-sol` |
| `gemini` | `GEMINI_API_KEY` (falls back to `GOOGLE_API_KEY`) | `gemini-3.8-flash` |
| `deepseek` | `DEEPSEEK_API_KEY` | `deepseek-flash` |
| `ollama` | none (local, `http://localhost:11434/v1`) | `llama3.3` |

To read a key from another variable, set `api_key_env = "MY_VAR"` in that provider's table. A
plain `api_key = "..."` also works but is stored unencrypted; the environment variable wins
when both are set. Any other OpenAI-compatible endpoint is a new table:

```toml
[providers.openrouter]
type = "openai"              # anthropic, openai or gemini
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"
default_model = "openrouter/auto"
```

Other provider fields: `models`, `default_params`, `headers`, `system_role`, `local`,
`enabled`. `[settings]` takes `default_target`, `prompts_dir`, `default_prompt_file`,
`preview_before_send`, `log_bodies`, `image_warn_bytes` and `theme` (`dark` or `light`).
Unknown fields are an error, so typos fail at startup. [`docs/PROVIDERS.md`](docs/PROVIDERS.md)
lists every default.

## Command line

| Command | What it does |
|---|---|
| `open-prompts` | Open the app |
| `open-prompts init [--force]` | Write the starter config and prompts directory |
| `open-prompts providers` | List providers and whether each can authenticate (keys are never printed) |
| `open-prompts models [PROVIDER]` | List models from the providers' list endpoints |
| `open-prompts ask -m PROVIDER:MODEL [PROMPT]` | Send one prompt and print the reply; reads stdin when `PROMPT` is omitted |
| `open-prompts chats [QUERY]` | List saved chats, optionally searching titles and messages |
| `open-prompts export ID [FILE] [--json]` | Export a chat as Markdown (or JSON) |
| `open-prompts log [CHAT_ID] [--exchange ID] [--raw]` | Show the exchange log, or one exchange in full |

`ask` takes `-s/--system FILE` (system prompt), `-p/--params JSON` (provider-native body
fields), `-i/--image FILE` (repeatable), `--dry-run` (print the masked request without
sending) and `--save` (store the chat in the history so it shows up in the app):

```bash
echo "Explain SSE in one line" | open-prompts ask -m anthropic:claude-opus-5-5 --dry-run
open-prompts ask -m ollama:llama3.3 -p '{"temperature":0.2}' "hello"
git diff | open-prompts ask -m deepseek:deepseek-flash -s prompts/review.md --save
```

## Development

```bash
cargo test --locked                                    # full offline suite; no network or keys
cargo fmt --all --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --release --locked -- --ignored startup     # startup-time budget (Linux, needs `script`)
OPEN_PROMPTS_LIVE=1 cargo test --locked --test live -- --ignored --nocapture   # real API calls
```

Provider tests run against a local mock HTTP server, so the suite needs no keys. The live tests
send one text and one image request to each provider that has a key, cost a little money, and
print the masked request and raw response. `open-prompts --bench-startup` prints the time to
the first drawn frame.

Design docs:

| File | Contents |
|---|---|
| [`docs/PRODUCT_SPEC.md`](docs/PRODUCT_SPEC.md) | Features and acceptance criteria |
| [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) | Modules, database schema, request assembly, streaming, event loop, testing |
| [`docs/PROVIDERS.md`](docs/PROVIDERS.md) | Wire formats, SSE shapes, image formats and model IDs for each provider |
| [`docs/TASKS.md`](docs/TASKS.md) | The build plan and its progress |
| [`AGENTS.md`](AGENTS.md) | Rules for the AI coding agents that build the app, and the branch and PR workflow |

The screenshots in this README are the real app, captured in a terminal against a local mock
server instead of live APIs.

## License

Licensed under either of

- Apache License, Version 2.0 ([`LICENSE-APACHE`](LICENSE-APACHE))
- MIT license ([`LICENSE-MIT`](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution you intentionally submit for inclusion
in this project, as defined in the Apache-2.0 license, is dual licensed as above, without any
additional terms or conditions.

Contributing: see [`CONTRIBUTING.md`](CONTRIBUTING.md). Security issues: see [`SECURITY.md`](SECURITY.md).
