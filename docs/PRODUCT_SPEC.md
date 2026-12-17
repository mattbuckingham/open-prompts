# Product spec — open-prompts

## 1. Summary

open-prompts is a terminal app for highly technical users who talk to several LLM providers
and want to see and control every byte sent to the API. It keeps many chats in one local,
searchable history. Each chat uses one provider and model, has its own system prompt file,
and can stream at the same time as other chats.

**Primary user:** an engineer or researcher who lives in the terminal, has API keys for
several providers, writes and versions their own system prompts, and wants exact control
over request bodies, headers and history.

**Non-goals for v1:** tool/function calling, MCP, agents, side-by-side model comparison,
audio, PDF/document input, cloud sync, multi-user accounts, a web UI.

## 2. Glossary

| Term | Meaning |
|---|---|
| Provider | A configured endpoint with a `type` (`anthropic`, `openai`, `gemini`). `deepseek`, `ollama`, `openrouter`, `groq` are providers of type `openai`. |
| Target | `provider:model`, e.g. `anthropic:claude-opus-5-5`, `ollama:qwen3:8b` (split on the **first** colon). |
| Chat | A saved conversation with exactly one target, one optional system prompt file, its own params and headers. |
| Params | The chat's provider-native request body fields (JSON object), e.g. `{"max_tokens": 16000}`. Merged into the body as-is. |
| Wire request | Method, URL, headers and JSON body, exactly as sent. |
| Exchange | One logged request + its raw response, linked to the reply it produced. |

## 3. Features and acceptance criteria

IDs are referenced from `TASKS.md`. Each "AC" must be covered by an automated test unless
marked *(manual)*.

### F1. Configuration and API keys

- Config file at `$XDG_CONFIG_HOME/open-prompts/config.toml` (default `~/.config/...`),
  overridable with env var `OPEN_PROMPTS_CONFIG`.
- Built-in provider defaults for `anthropic`, `openai`, `gemini`, `deepseek`, `ollama` (see PROVIDERS.md),
  so the app works with no config file once an env var key is set.
- Each provider: `type`, `api_key` or `api_key_env`, `base_url`, `default_model`, `models`
  (suggestions), `default_params` (copied into new chats), `headers` (sent on every request),
  `system_role` (OpenAI type only: `"system"` or `"developer"`), `enabled`, `local`.
- Global settings: `default_target`, `prompts_dir`, `default_prompt_file`, `theme` (see F10),
  `preview_before_send` (default false), `log_bodies` (default true), `image_warn_bytes`,
  `mouse` (default true; see F10), `clipboard` (default `"auto"`) and `clipboard_command`
  (see F8, Copying).
- Model facts, per target: `[models."provider:model"]` with `context_window` (tokens) and
  prices in US dollars per million tokens: `input`, `output`, `cache_read`, `cache_write`,
  `cache_write_1h` (Anthropic's one-hour cache), and an optional `long_prompt` table (`over` =
  prompt tokens, plus the same price keys) for models that charge more for long prompts. Every
  key is optional. Built-in values for the suggested models (PROVIDERS.md § Usage and cost)
  merge key by key under the user's table, as providers do. The app never fetches prices.
- `open-prompts init` writes a commented starter config (mode `0600`) and creates
  `prompts_dir` with a `default.md`.

**AC**
- F1.1 With no config file and `ANTHROPIC_API_KEY` set, Anthropic is "ready", Gemini is "no key".
- F1.2 A user file overrides single fields of a built-in provider without losing the others.
- F1.3 A new OpenAI-compatible provider works with only `type`, `base_url`, key and `default_model`.
- F1.4 The env var named in `api_key_env` takes precedence over `api_key` in the file.
- F1.5 An unknown `type` fails at startup with a message naming the provider.
- F1.6 `init` refuses to overwrite an existing file unless `--force`.
- F1.7 Local providers (`local = true`) count as configured with no key.
- F1.8 With no config file and `DEEPSEEK_API_KEY` set, `deepseek` is "ready" and a send goes to
  `https://api.deepseek.com/chat/completions` with the prompt file as a `system` message.
- F1.9 A `[models."anthropic:claude-opus-5-5"]` table in the user file overrides one price and
  keeps the built-in values for the rest; an unknown key in it is an error naming the table.

### F2. Chats and history

- SQLite database at `$XDG_DATA_HOME/open-prompts/chats.db`. Chat history lives only there.
- A chat has: title, provider, model, system prompt file path (or none), params (JSON),
  extra headers (JSON), `preview_before_send` override, pinned flag, timestamps.
- Chat list sorted pinned first, then most recently updated. Shows model, and a live
  indicator while the chat is streaming.
- Search matches titles **and** message content.
- New chat (**Ctrl+N**) asks for a target (picker, F5) and starts with the provider's
  `default_params`. Title "New chat", auto-titled from the first user message
  (≤ 48 chars, cut at a word, "…"); rename any time.
- Duplicate chat (copies settings and, optionally, history).
- **Unread replies.** A reply that finishes (ok, error or stopped) while its chat is not the
  open one marks the chat unread: a dot before its title in the chat list. Opening the chat
  clears it. "Next unread chat" (**u** in the chat list, and in the palette) opens the next
  unread chat below the current one, wrapping round. The mark lasts until the app quits.

**AC**
- F2.1 Create, rename, pin/unpin, duplicate, delete a chat. Deleting removes its messages,
  attachments links and exchanges (attachment files are kept if other messages use them).
- F2.2 Search for a word that only appears in a message body finds the chat.
- F2.3 After restart, all chats, messages, attachments and exchanges are intact and ordered.
- F2.4 Export a chat to Markdown (title, target, system prompt file path and its current
  contents, messages, image filenames) and to JSON (full fidelity, including params).
- F2.5 A reply finishing in a background chat marks it unread; opening it clears the mark; **u**
  opens the next unread chat and does nothing (with a status) when none is unread.

### F3. Many concurrent chats with streaming

- Each chat streams independently. The user can start a reply in chat A, switch to chat B
  and send there while A is still streaming. Any number of chats may stream at once.
- Switching back to a streaming chat shows the text received so far and keeps streaming.
- Prompt box: **Enter** sends; **Shift+Enter**, **Alt+Enter** or **Ctrl+J** adds a newline;
  **F4** edits the prompt in `$VISUAL`/`$EDITOR`.
- Replies stream token by token and render as Markdown with highlighted code blocks.
  **Ctrl+R** toggles raw (unrendered) view of the conversation.
- Thinking/reasoning text returned by a provider (e.g. Anthropic `thinking` with summarized
  display) is shown in a collapsed "Thinking" section above the reply. **t** on a selected
  reply expands or collapses it; the raw view (Ctrl+R) shows it expanded.
- **Esc** stops the current chat's stream; the partial reply is kept and marked stopped.
- Errors (HTTP status + the provider's error body verbatim, or the network error) appear
  inline as an error reply, are saved with the error flag, and never crash the app.
  **No automatic retries.**
- A stream that fails part-way (an error event from the provider, or a dropped connection)
  keeps the text received so far, followed by the error, saved with the error flag.
- **Ctrl+Q** while a reply is streaming asks first; quitting stops each stream and saves its
  partial text as stopped. Deleting a chat stops its stream first.
- Each reply shows its stop reason and the provider's token counts: input (with how many
  were cached), output (with how many were reasoning), then how long the reply took, its
  output speed in tokens per second, and its estimated cost. Input always means the whole
  prompt, cached tokens included, for every provider.
- **Estimated cost.** When the reply's target has prices (F1), the app works out the reply's
  cost from its token counts when the reply is saved and stores it, so a later price change
  doesn't rewrite history. Cached prompt tokens use `cache_read`, cache writes use
  `cache_write` (or `cache_write_1h`), and a missing cache price falls back to `input`. A
  prompt longer than `long_prompt.over` uses the `long_prompt` prices. With no `input` or
  `output` price, the reply shows tokens only, never a guessed cost. Costs are labelled
  estimates: they are the app's arithmetic, not the provider's bill (batch, priority and
  off-peak rates, cache storage and taxes are not modelled).

**AC**
- F3.1 A sent message is saved, the reply streams into the UI, and is saved with usage and stop reason.
- F3.2 Two chats stream at the same time; both replies are saved correctly.
- F3.3 Switching away from and back to a streaming chat shows the partial text and the final text.
- F3.4 Esc mid-stream saves the partial text with `stopped` status.
- F3.5 An HTTP 400 produces a saved error reply whose text includes the status and body.
- F3.6 A failed request is not retried (the mock HTTP server receives exactly one request).
- F3.7 **t** on a reply with thinking text shows the full text; **t** again collapses it.
- F3.8 An error event inside a 200 stream, or a connection dropped mid-reply, saves the partial
  text and the error with `error` status, and the exchange outcome is `error`.
- F3.9 Ctrl+Q while streaming asks first; confirming saves each partial reply as `stopped`, and
  no exchange is left `running`.
- F3.10 Deleting a streaming chat cancels its request.
- F3.11 For each provider type, a mock stream with cached and reasoning tokens saves the input,
  cached, output and reasoning counts the provider reported, with input including cached
  tokens, and Gemini's thinking tokens counted as output.
- F3.12 A priced reply stores the cost from the prices in force when it finished; changing the
  config afterwards doesn't change it. An unpriced reply stores no cost and shows none.
- F3.13 A Haiku 5.5 reply whose prompt is over 100,000 tokens is priced at the `long_prompt`
  rates.

### F4. System prompt files

- Each chat has zero or one system prompt file. New chats get a new file
  `<prompts_dir>/<chat-id>-<slug>.md`, created as a copy of `default_prompt_file`.
  If `default_prompt_file` is missing, the new file is created empty; an empty file
  means no system field (F4.2). The user can instead point the chat at **any** existing
  file (shared prompts are allowed) or set none.
- The file is **re-read from disk on every send** and sent verbatim through the provider's
  native system field (Anthropic `system`, OpenAI first message with `system_role`, Gemini
  `systemInstruction`). If the file is empty or whitespace-only, the system field is omitted.
- **Ctrl+E** opens the chat's prompt file in `$VISUAL`/`$EDITOR` (the app suspends). Editing
  it outside the app is equally supported; nothing is cached.
- The chat header shows the prompt file path, its size and when it last changed.
- If the file is missing or unreadable, sending is blocked with an error naming the path.
- The exact system prompt sent is recorded in the exchange log, so prompt history is auditable.

**AC**
- F4.1 Changing the file on disk between two sends changes the second request's system field.
- F4.2 An empty file produces a request with no system field.
- F4.3 A missing file blocks the send and produces no HTTP call.
- F4.4 Two chats can share one prompt file.
- F4.5 System text is placed in the correct native field for each provider type.

### F5. Providers and models

- Model picker (**Ctrl+O** changes the current chat's target; also used by Ctrl+N): lists
  `provider:model` for every configured provider: config suggestions first, then models
  fetched live from each provider's list-models endpoint (failures shown, not fatal). Filter
  box and free-text entry for any `provider:model`. Above them, a **Recent** group lists the
  last five targets used by any chat (most recent first, from the chats' targets and update
  times; no new storage); with a filter typed, recent matches still come first.
- Changing a chat's target mid-conversation is allowed. History is sent as text; provider-
  specific stored blocks (e.g. Anthropic thinking signatures) are only replayed to the same
  provider and model (see ARCHITECTURE § Request assembly).
- Params are not changed silently on a target change. When the new target is a **different
  provider** and the chat's params differ from that provider's `default_params`, the app asks
  first: keep the current params, replace them with the new provider's defaults, or cancel the
  change. Changing only the model within the same provider never asks.

**AC**
- F5.1 Live-listed models merge with suggestions without duplicates.
- F5.2 A free-text target with an unknown provider is rejected.
- F5.3 Switching an Anthropic chat to OpenAI sends earlier Anthropic replies as plain text.
- F5.4 Switching to another provider with params that differ from its defaults asks first;
  "replace" sets the new provider's `default_params`, "keep" leaves them, "cancel" keeps the old target.
- F5.5 After chats on `openai:gpt-6-luna` and then `gemini:gemini-3.8-flash`, the picker's
  first two rows are those two targets, Gemini first, and they are not listed twice.

### F6. Full control over the request

- **Params editor** (**Ctrl+T**): edit the chat's params and extra headers as JSON in a
  TextArea (or in `$EDITOR` with F4). Validation: must be a JSON object; reserved keys
  (see ARCHITECTURE § Request assembly) are rejected with an explanation.
- No hidden defaults: whatever the provider requires (e.g. Anthropic `max_tokens`) comes
  from the chat's params, which start as the provider's `default_params` and are visible.
- **Preview** (**F5**, or automatically when the chat or global `preview_before_send` is on):
  shows method, URL, all headers (auth masked) and the JSON body exactly as it will be sent.
  Image data is shown as placeholders `"$attachment:<sha256>"` that expand at send time.
  The body is editable; **Ctrl+S** sends the edited request once (chat params unchanged),
  **Ctrl+K** keeps the edited body fields as the chat params (non-reserved keys only), **Esc** cancels.
  **Copy as curl** (**Ctrl+Y**) copies a runnable command that reads the key from its env var.
- The app never alters the response or retries. Anything the API returns is logged raw.

**AC**
- F6.1 The preview body equals the body sent when not edited (same function, compared in test).
- F6.2 An edited preview body is sent as edited (the mock HTTP server receives the edited body).
- F6.3 Unknown extra fields in params pass through unchanged (raw passthrough).
- F6.4 Reserved keys in params are rejected with a message.
- F6.5 Auth header values are masked in preview, logs and curl output.
- F6.6 `copy as curl` output contains `$ANTHROPIC_API_KEY` (or the provider's env var), never the key.

### F7. Raw request/response log

- Every send creates an exchange: timestamp, chat, reply message, masked request (method,
  URL, headers, body with attachment placeholders), response status, response headers,
  the raw response body / SSE stream text, outcome (`ok`, `error`, `stopped`), duration.
- **Ctrl+L** opens the log viewer for the current chat (list of exchanges → detail with
  request and response panes, raw text). From a reply, **l** jumps to its exchange.
- CLI: `open-prompts log [CHAT_ID] [--exchange ID] [--raw]`.
- Setting `log_bodies = false` keeps the metadata and request but drops raw response text.

**AC**
- F7.1 After a send, the exchange holds the masked request and the full raw SSE text.
- F7.2 Stopped and errored sends are logged with the right outcome.

### F8. Rewind and edit history

- Navigate messages: **↑** in an empty prompt selects the last message and moves focus to the
  conversation; there **↑/↓** select the previous / next message and **Esc** returns to the
  prompt. **Alt+Up/Down** and **Ctrl+Up/Down** select from anywhere, in terminals and desktops
  that pass them through (macOS uses Ctrl+Up/Down for Mission Control; Windows Terminal uses
  Alt+arrows to move between split panes).
- Scrolling: **PgUp/PgDn** scroll the conversation by a page from the prompt or the
  conversation; **Home/End** jump to the start / end with the conversation focused. When the
  selected message is taller than the pane, **↑/↓** first scroll through it (a few lines at a
  time) and only move to the neighbouring message once its edge is in view, so every line of
  a long reply can be read with the arrows alone, the last reply included. Selecting a message
  never moves the view while any of it is on screen; going up, a long reply is read from its
  end, so ↑ from the bottom of a chat scrolls up through the last reply rather than jumping to
  its top.
- On a **user** message: **e** edit. The text (and its attachments) load into the prompt
  box in edit mode. Sending replaces that message, **deletes every later message**, and
  requests a new reply. A confirm dialog states how many messages will be deleted.
- On an **assistant** message: **r** regenerate from here (deletes it and everything after,
  then requests a new reply, with confirmation); **e** edit its text in place without
  regenerating (marked "edited"; provider-specific stored blocks for that message are
  dropped so the edited text is what gets sent).
- On any message: **d** delete just that message (confirm); **y** copy its text.
- **Copying** (T45, T46). Copying must land on the system clipboard on a plain Linux desktop,
  in tmux and over SSH, and the app must say honestly where the text went.
  - **y** copies the selected message's text (the stored Markdown). **c** copies a code block
    from it: the only one at once, or, with several, a small list (language and first line)
    to pick from with ↑/↓ and Enter or 1–9. A code block's label line shows `copy`; clicking
    it copies that block. Copied code has no fences.
  - Dragging with the left button inside the conversation pane selects text there only, never
    the sidebar or other panes; releasing copies it. Lines the app wrapped are joined back, the
    `▌` mark and padding are left out. A plain click still just selects a message.
  - Where the text goes, with `clipboard = "auto"` (default): to a native clipboard tool when
    one is found (`wl-copy` on Wayland, `xclip` or `xsel` on X11, `pbcopy` on macOS), **and**
    to the terminal by OSC 52 (inside tmux, through `tmux load-buffer -w -`, so tmux's own
    paste buffer gets it too). `"osc52"` uses only OSC 52; `"command"` runs only
    `clipboard_command` (an argv list, text on stdin), for example `["wl-copy"]`.
  - The status line names the route and size: `Copied 1,234 characters (wl-copy + OSC 52)`.
    When only OSC 52 was possible it says the terminal may ignore it
    (`Sent to the terminal (OSC 52), which may ignore it: F1 › Copying`), because the app
    can't confirm it. A failed tool is named with its exit status.
  - Help has a **Copying** section that shows the route found at start-up and the common
    fixes: install `wl-clipboard` or `xclip`; in tmux, `set -g set-clipboard on`; VTE
    terminals (GNOME Terminal, Ptyxis, Tilix) ignore OSC 52; Ctrl+B hides the sidebar for a
    cleaner terminal (Shift+drag) selection.
- The user is never prevented from creating unusual histories (e.g. two user messages in a
  row); if the provider rejects them, the API error is shown.
- **Decision for v1: rewinding discards later messages.** Alternative noted for later:
  keep them as branches (`parent_id` tree with a branch switcher). The schema keeps
  messages ordered by an explicit `position` so branching can be added without migration pain.

**AC**
- F8.1 Editing message k (user) and sending leaves messages 1..k-1, the edited k, and the new reply.
- F8.2 Regenerate from assistant message k leaves messages 1..k-1 plus the new reply.
- F8.3 Editing an assistant message in place changes what the next request sends for it.
- F8.4 The confirm dialog reports the correct number of messages to be deleted.
- F8.5 With a native clipboard tool on PATH and its display variable set, **y** puts the
  message's exact text on the clipboard (the tool receives it byte for byte on stdin), and the
  status names the tool and the character count.
- F8.6 With no native tool (or `clipboard = "osc52"`), **y** writes one OSC 52 sequence; inside
  tmux it runs `tmux load-buffer -w -` instead, and `tmux show-buffer` then prints the text. The
  status says the terminal may ignore it, never that the copy succeeded.
- F8.7 A failing tool (non-zero exit, not found, over 2 s) gives a status that names it and the
  reason, and the OSC 52 route still runs in `auto`; the app never hangs or crashes on copy.
- F8.8 **c** on a message with one fenced code block copies its body without fences; with
  several it opens the pick list; with none it says so. Clicking a block's `copy` label copies
  that block.
- F8.9 Dragging across a wrapped paragraph in the conversation copies it as one line, with no
  `▌`, sidebar or border characters; the highlight stays inside the conversation pane.

### F9. Images

- Attach images to a user message: **Ctrl+A** opens a path input with tab completion;
  pasting or drag-dropping a file path of an image into the prompt offers to attach it.
  Attached images show as chips above the prompt (`name.png · 1024×768 · 340 KB`);
  select a chip and press Delete to remove it.
- Supported: PNG, JPEG, GIF, WebP, detected by file signature (not extension).
- Images are copied into `$XDG_DATA_HOME/open-prompts/attachments/<sha256>.<ext>` so history
  stays valid if the original moves. Messages reference attachments by hash.
- Images are sent in the provider's native format (PROVIDERS.md § Images), base64 encoded,
  **never resized or re-encoded**. If an image exceeds `image_warn_bytes`, the user is warned
  before sending; they can still send.
- In the conversation, an image shows as a chip; **o** on it opens it with the system viewer
  (`xdg-open`/`open`).
- Images in history are re-sent with their message on every request (that is how the APIs work).
- Image-capable models are not pre-checked; a provider error is shown if a model can't take images.

**AC**
- F9.1 A message with one image produces the correct native block for each provider type.
- F9.2 A non-image file is rejected; a `.png` that is really a JPEG is sent as `image/jpeg`.
- F9.3 Deleting the original file after attaching does not break a later send.
- F9.4 Preview shows a placeholder; the sent body contains the base64 data.

### F10. Navigation and layout

- Layout: header (chat title · target · prompt file) · left sidebar (search + chat list +
  context panel) · conversation · attachment chips · prompt box · footer (key hints).
- **Context panel** (bottom of the sidebar, for the open chat): tokens in the context now (the
  last reply's input plus output), the share of the model's `context_window` used, and the
  estimated amount spent in the chat so far. Spent counts every request the chat sent,
  including replies since rewound, deleted or regenerated; it says "est.". Lines whose figure
  is unknown are left out (no `context_window`: no percentage; no prices: "no prices for
  <target>"). When the sidebar is hidden, the header ends with the same figures in short form
  (`41.2k · 4% · $0.05`).

| Key | Action |
|---|---|
| Enter / Shift+Enter (or Alt+Enter, Ctrl+J) | Send / newline |
| Tab / Shift+Tab | Next pane |
| Ctrl+N | New chat |
| Ctrl+O | Change model |
| Ctrl+E | Edit system prompt file in `$EDITOR` |
| Ctrl+T | Edit params and headers |
| F5 | Preview (and optionally edit) the request, then send |
| Ctrl+A | Attach image |
| Esc | Stop streaming (or leave edit mode / focus prompt) |
| ↑ (empty prompt), then ↑ / ↓ | Select the last message, then previous / next (F8) |
| Alt+Up / Alt+Down (or Ctrl+Up / Ctrl+Down) | Select previous / next message from anywhere |
| PgUp / PgDn · Home / End | Scroll the conversation by a page · to the start / end |
| e · r · d · y · c · l · o · t | Edit · regenerate · delete · copy · copy code block · open log · open image · expand thinking (on the selected message) |
| Ctrl+L | Exchange log |
| Ctrl+R | Toggle raw text view |
| Ctrl+B | Toggle sidebar |
| Ctrl+F | Search chats |
| F4 | Edit prompt in `$EDITOR` |
| F1 (or **?** outside the prompt and search box) | Help |
| Ctrl+P | Command palette (every action) |
| Ctrl+Q | Quit |

- In the chat list: **r** rename, **p** pin, **c** duplicate, **d** delete, **x** export,
  **u** next unread chat (F2).
- **Key hints.** The footer shows the essential keys for the focused pane and state, and
  always ends with Ctrl+N (new chat), Ctrl+P (palette) and F1 (all keys); when the line is too
  narrow, the less common hints drop first. Empty states say what to press: with no chat open,
  the conversation pane, the prompt placeholder and the "No chat open" status name Ctrl+N, and
  an empty chat list does too. F1 lists every key: each command with all its keys, and the
  keys each pane and pop-up handles itself (chat list, search, chips, palette, picker, request
  preview, params editor, exchange log, dialogs). It scrolls, and Esc or F1 closes it. It
  notes the known clashes: inside tmux, Ctrl+B reaches the app only when pressed twice (Ctrl+A
  in GNU screen); some terminals (GNOME Terminal, Xfce Terminal) keep F1 for their own help,
  so **?** opens help too; macOS keyboards need Fn for F-keys. The
  footer, empty states and help take key names from the keymap that handles the keys, so they
  can't disagree with it.
- First run with no usable provider shows a notice naming the env vars to set. For this notice,
  a local provider (`local = true`, such as the built-in Ollama) does not count as usable,
  because the app can't know a local server is running; the notice says Ollama is assumed at
  its base URL. (F1.7 still treats local providers as configured for sending.)
- **Mouse** (when the `mouse` setting is on, the default). Every mouse action is a shortcut for
  something the keyboard does; nothing needs the mouse.
  - Click a pane to focus it. Click a chat in the list to open it, or the search line to search.
  - Click **+ New** to start a new chat (same as Ctrl+N). It sits in the Chats pane's top
    border, at the right of the header while the sidebar is hidden, and in the conversation
    pane while no chat is open.
  - Click a message to select it (then `e r d y l o t` act on it). Click a reply's thinking line
    to expand or collapse it. The selected message is marked on every line it shows, so a
    reply whose header is scrolled off still looks selected.
  - Click in the prompt, the request preview or the params editor to put the cursor there.
    Click an attachment chip to select it. Click the target in the header to change it (same
    as Ctrl+O).
  - Every click shows its result at once: focus, borders, selection and footer hints update
    on the click itself, and a click clears a status message as a key press does.
  - The scroll wheel scrolls the pane or pop-up under the pointer without moving focus. Over a
    list (chat list, palette, model picker, exchange log) it scrolls the rows and leaves the
    highlight where it is; the open chat stays highlighted.
  - In a pop-up list (palette, model picker, exchange log), click a row to highlight it and
    click it again to choose it (same as Enter, which may close the pop-up). In the exchange
    log's detail view, click the Request or Response pane to make it the active one.
  - Click a key in the footer to run it, exactly as pressing it would (`Ctrl+N new`, `e edit`,
    `F1 all keys`, …). In a paired hint such as `↑/↓ select`, each arrow is its own button.
  - A click outside the palette, the model picker, the help or the exchange log closes it (same
    as Esc). Pop-ups that hold an edit (request preview, params editor, text inputs) and
    confirm dialogs ignore clicks outside them, and no click ever confirms a dialog.
  - Drag in the conversation to select and copy text there (see F8, Copying).
  - Mouse capture hides the terminal's own text selection; most terminals still select text
    with Shift (Option on macOS) held. `mouse = false` turns capture off. The terminal's mouse
    mode is switched off on exit, on a crash, and while `$EDITOR` runs.
- **Themes.** `theme` in `[settings]` picks one of `dark` (default), `light`, `gruvbox-dark`,
  `catppuccin-mocha` and `solarized-light`. The app paints its own background, so a theme looks
  the same in any terminal. Each theme colours the whole UI: panes, pop-ups, Markdown (headings,
  inline code, links, quotes) and fenced code blocks, which use a matching syntax-highlighting
  theme. An unknown name falls back to `dark` with a status message that lists the names. Help
  shows the current theme.

**AC**
- F10.1 Every action in the table is reachable from the command palette.
- F10.2 *(manual)* Usable at 100×30, and at 80×24 with the sidebar hidden.
- F10.3 With no API keys set and only the built-in providers, the first-run notice is shown.
- F10.4 Clicking a pane focuses it; clicking a chat opens it; clicking a message selects it;
  clicking **+ New** opens the new-chat picker, with the sidebar shown or hidden.
- F10.5 Clicking in the prompt moves the cursor to that position (clamped to the text).
- F10.6 The wheel scrolls the pane or pop-up under the pointer and does not change focus.
- F10.7 On exit (normal or panic) and while `$EDITOR` runs, mouse capture is off; with
  `mouse = false` it is never on.
- F10.8 Each of the five themes colours the panes, Markdown and code blocks from its own
  palette: no text is drawn in the terminal's own ANSI colours.
- F10.9 Every theme's text has a contrast ratio of at least 4.5:1 against its background, and
  hints, statuses and Markdown colours at least 3:1.
- F10.10 An unknown `theme` value starts the app in `dark` and the status names every theme.
- F10.11 On a fresh start with no chats, Ctrl+N is shown in the footer, the chat list and the
  conversation pane.
- F10.12 In every pane and pop-up, the footer or hint line shows the keys that act there; the
  main footer always shows Ctrl+N, Ctrl+P and F1, at 80 columns too.
- F10.13 Every key the app handles is listed in the F1 help, and every key the help lists does
  what it says.
- F10.14 In a chat whose last reply is taller than the pane, ↓ (with the reply selected) and
  PgDn both reach the reply's last line; ↑ in an empty prompt selects that reply.
- F10.15 After two priced replies, the context panel shows the second reply's input plus
  output tokens, its percentage of the window, and the sum of both costs; after rewinding past
  the second reply, the spent figure is unchanged.
- F10.16 Each click that changes focus, selection, a chip or the prompt cursor changes the
  drawn screen on that click, with no other event after it.
- F10.17 The wheel over the chat list or a pop-up list scrolls the rows without moving the
  highlight; over the chat list it neither opens a chat nor moves the open chat's highlight.
- F10.18 A click outside the palette, model picker, help or exchange log closes it; a click
  outside the request preview, params editor, a text input or a dialog changes nothing.
- F10.19 Clicking any key shown in the footer has the same result as pressing that key in the
  same focus; a hint that was dropped to fit, or the footer while a pop-up is open, does nothing.
- F10.20 In a chat of replies taller than the pane, pressing ↑ from the bottom (starting in an
  empty prompt) until the first message is selected shows every line of every reply on the way,
  and so does ↓ back down; the wheel over the conversation scrolls by lines without changing the
  selection.

### F11. Command-line interface

```
open-prompts                                 launch the TUI
open-prompts init [--force]                  starter config + prompts dir
open-prompts providers                       providers and key status (keys never printed)
open-prompts models [PROVIDER]               list models live
open-prompts ask -m TARGET [-s FILE] [-p JSON] [-i IMAGE]... [--dry-run] [--save] PROMPT
open-prompts chats [QUERY]                   list chats
open-prompts export ID [--json] [FILE]       export a chat
open-prompts log [CHAT_ID] [--exchange ID] [--raw]
```

- `ask` reads the prompt from stdin if none is given; `-s` is a system prompt file;
  `-p` is a params JSON object; `--dry-run` prints the masked wire request and exits.

**AC**
- F11.1 `ask --dry-run` prints the same request the TUI preview would show.
- F11.2 `ask --save` creates a chat visible in the TUI, with its exchange.
- F11.3 `providers` output never contains a key value.
- F11.4 `providers` prints a labelled, aligned table (provider, API, status) and, when a key
  is missing, says which variable to set and where the config file is.
- F11.5 `ask` exits non-zero when the reply ends in an error, and `models` exits non-zero when
  any provider's list request fails (after printing the others).

## 4. Non-functional requirements

- **Responsiveness:** the UI stays interactive while many chats stream.
- **Startup speed is a priority:** first frame in < 100 ms with 1,000 chats on a typical laptop
  (release build). Load only the chat list at startup; load messages when a chat opens; load
  syntax-highlighting data lazily. Measured by T23 *(manual + `--bench-startup` flag)*.
- **Privacy:** all data local; no telemetry; keys never stored unmasked outside the config file.
- **Transparency:** no request is sent that the user could not have previewed.
- **Installable by others:** prebuilt binaries for Linux (x86_64, aarch64), macOS (x86_64,
  aarch64) and Windows (x86_64) on GitHub Releases with shell/PowerShell installers, plus
  `cargo install --locked`. No runtime dependencies (SQLite and TLS are compiled in).
- **Readable code:** see the readability rules in AGENTS.md.
- **Portability:** Linux and macOS terminals; Windows Terminal best-effort.

## 5. Future (post-v1, do not build now)

Branching history · PDFs/documents · prompt caching controls UI · per-image
`detail` options · import from ChatGPT/Claude exports · OS keyring for keys · inline image
rendering (sixel/kitty) · request templates.
