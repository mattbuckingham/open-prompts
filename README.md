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

## Installing (once released)

```bash
# prebuilt binary (Linux/macOS)
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/mattbuckingham/open-prompts/releases/latest/download/open-prompts-installer.sh | sh
# or from source
cargo install --locked --git https://github.com/mattbuckingham/open-prompts
```
