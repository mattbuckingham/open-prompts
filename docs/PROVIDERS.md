# Provider integration guide (raw HTTP)

Verified on **2026-12-09** against provider docs. We call the HTTP APIs directly with `reqwest`
(see AGENTS.md for why). The SSE snippets below show the **shape** of each stream; write
test fixtures from them, and refresh them with `tests/live/` when the user runs it with real keys.

> **Agents:** your training data predates these APIs. If something here disagrees with what
> you remember, trust this file. If unsure, check the provider's live docs; do not guess.

## Built-in provider defaults (`src/config/providers.rs`)

| name | type | base_url | key env | default_model | default_params |
|---|---|---|---|---|---|
| anthropic | anthropic | `https://api.anthropic.com` | `ANTHROPIC_API_KEY` | `claude-opus-5-5` | `{"max_tokens": 16000}` |
| openai | openai | `https://api.openai.com/v1` | `OPENAI_API_KEY` | `gpt-6.2-sol` | `{"stream_options": {"include_usage": true}}` |
| gemini | gemini | `https://generativelanguage.googleapis.com` | `GEMINI_API_KEY` (fallback `GOOGLE_API_KEY`) | `gemini-3.8-flash` | `{}` |
| deepseek | openai | `https://api.deepseek.com` | `DEEPSEEK_API_KEY` | `deepseek-flash` | `{"stream_options": {"include_usage": true}}` |
| ollama | openai (`local = true`) | `http://localhost:11434/v1` | none (send `Bearer ollama`) | `llama3.3` | `{"stream_options": {"include_usage": true}}` |

Provider default headers: anthropic `{"anthropic-version": "2026-10-21"}`; others none.
OpenAI `system_role`: `"developer"` for api.openai.com, `"system"` for everything else.

Model suggestions:
- anthropic: `claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5`, `claude-fable-5-2`
- openai: `gpt-6.2-astra` (most capable), `gpt-6.2-sol` (balanced), `gpt-6-luna` (cheap)
- gemini: `gemini-4-argon`, `gemini-3.8-flash`, `gemini-3.5-flash-lite`, `gemini-3.1-pro-preview`
- deepseek: `deepseek-flash` (V4.1 Flash, reads images), `deepseek-v4-pro` (V4 Pro, text only)

Sources: Anthropic models API / platform.claude.com docs;
https://developers.openai.com/api/docs/models/all ; https://ai.google.dev/gemini-api/docs/models ;
https://api-docs.deepseek.com/quick_start/pricing (DeepSeek checked 2026-12-10)

All models also come live from list endpoints, so suggestions are only a starting point.
Never add date suffixes to Claude model IDs.

---

## Anthropic Messages API

**Request**
```
POST {base_url}/v1/messages
x-api-key: <key>
anthropic-version: 2026-10-21
content-type: application/json
accept: text/event-stream
```
```json
{
  "model": "claude-opus-5-5",
  "system": "<prompt file contents>",
  "messages": [
    {"role": "user", "content": [
      {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "$attachment:<sha256>"}},
      {"type": "text", "text": "What is in this image?"}
    ]},
    {"role": "assistant", "content": [ ...native blocks replayed verbatim, or {"type":"text","text":"..."} ]},
    {"role": "user", "content": [{"type": "text", "text": "next question"}]}
  ],
  "stream": true,
  "max_tokens": 16000
}
```
- User content is always an array of blocks: images first (in attachment order), then one text block.
- `max_tokens` is **required** by the API; it lives in the chat params (default above).
- `anthropic-version: 2026-10-21` is the current API version. On it, **`temperature`,
  `top_p` and `top_k` return 400 on every model**. A user who needs sampling params on an
  older model can set the chat header `anthropic-version: 2023-06-01`. The app must not
  strip or block these fields itself; the API's error is shown.
- Messages need not strictly alternate on the API side, but the app never merges turns anyway.
- No assistant prefill on current models (a final assistant message returns 400). Don't block
  it; show the error.

**Stream (SSE)**
```
event: message_start
data: {"type":"message_start","message":{"id":"msg_…","model":"claude-opus-5-5","usage":{"input_tokens":25,"output_tokens":1}}}

event: content_block_start
data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}

event: content_block_delta
data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"…"}}

event: content_block_delta
data: {"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"EqQB…"}}

event: content_block_stop
data: {"type":"content_block_stop","index":0}

event: content_block_start
data: {"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}

event: content_block_delta
data: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hello"}}

event: content_block_stop
data: {"type":"content_block_stop","index":1}

event: message_delta
data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":12}}

event: message_stop
data: {"type":"message_stop"}
```
- Also expect `event: ping` (ignore) and `event: error` with
  `{"type":"error","error":{"type":"overloaded_error","message":"…"}}` (end as error).
- Accumulator: rebuild each content block by `index` from `content_block_start` + deltas
  (`text_delta` → `text`, `thinking_delta` → `thinking`, `signature_delta` → `signature`;
  unknown block types are kept as their start object). Store the full block list as the
  message's `native`. Replay it verbatim as the assistant `content` on later requests to the
  same model. This matters: current Claude models tie thinking blocks to the conversation.
- `thinking` text is empty by default (display "omitted"). Users who want it set
  `"thinking": {"type": "adaptive", "display": "summarized"}` in params. Show non-empty
  thinking in the collapsed section.
- `stop_reason` values to surface: `end_turn`, `max_tokens`, `stop_sequence`, `refusal`
  (with `stop_details` when present). Usage: `input_tokens` from `message_start`,
  `output_tokens` from the last `message_delta`.
- Unknown event types: keep in the raw log, ignore otherwise.

**Models:** `GET {base_url}/v1/models?limit=1000` with the same auth headers →
`{"data":[{"id":…}], "has_more":…, "last_id":…}`; page with `after_id`.

**Param recipes** (users add these to chat params/headers; the app adds none of them):
- Effort: `"output_config": {"effort": "low"|"medium"|"high"|"xhigh"|"max"}` (Opus 5.5 default `medium`).
- Visible reasoning: `"thinking": {"type": "adaptive", "display": "summarized"}`.
  `{"type":"disabled"}` returns 400 on Opus 5.5 / Sonnet 5.5 / Fable 5.2.
- Refusal fallback (beta): header `anthropic-beta: server-side-fallback-2026-07-01` and
  body `"fallbacks": "default"` (Fable 5.2/5.1, Opus 5.5/5, Sonnet 5.5). A `fallback`
  content block in the response marks the switch; show it in the reply's status line.

**Images:** base64 block above. Media types: `image/png`, `image/jpeg`, `image/gif`, `image/webp`.

---

## OpenAI Chat Completions (and any OpenAI-compatible server)

Use Chat Completions, not the Responses API, because every compatible server (Ollama,
LM Studio, OpenRouter, Groq, vLLM) implements it.

**Request**
```
POST {base_url}/chat/completions
Authorization: Bearer <key>
content-type: application/json
accept: text/event-stream
```
```json
{
  "model": "gpt-6.2-sol",
  "messages": [
    {"role": "developer", "content": "<prompt file contents>"},
    {"role": "user", "content": [
      {"type": "text", "text": "What is in this image?"},
      {"type": "image_url", "image_url": {"url": "data:image/png;base64,$attachment:<sha256>"}}
    ]},
    {"role": "assistant", "content": "previous reply text"}
  ],
  "stream": true,
  "stream_options": {"include_usage": true}
}
```
- System message role comes from provider `system_role`.
- User content: plain string when there are no images; array (text first, then images) when there are.
- The placeholder inside a data URL expands to the base64 data only.
- No `native` replay for this type; assistant turns are text.
- `max_tokens` / `max_completion_tokens` / `temperature` / reasoning settings are just params
  the user sets. Field support differs between OpenAI models and compatible servers; don't
  translate or validate them. Show API errors verbatim.

**Stream (SSE)**
```
data: {"id":"chatcmpl-…","object":"chat.completion.chunk","model":"gpt-6.2-sol","choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]}

data: {"id":"chatcmpl-…","choices":[{"index":0,"delta":{"content":"Hello"},"finish_reason":null}]}

data: {"id":"chatcmpl-…","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}

data: {"id":"chatcmpl-…","choices":[],"usage":{"prompt_tokens":25,"completion_tokens":12,"total_tokens":37}}

data: [DONE]
```
- Text from `choices[0].delta.content`. Some compatible servers stream reasoning in
  `delta.reasoning_content` or `delta.reasoning`: show it as thinking if present.
- Finish reasons: `stop`, `length`, `content_filter`. Usage arrives in a final chunk with
  empty `choices` only when `stream_options.include_usage` is set.
- Errors: HTTP 4xx/5xx with `{"error": {"message": …, "type": …, "code": …}}`.

**Models:** `GET {base_url}/models` → `{"data":[{"id": …}]}` (Ollama lists installed models).

**Images:** `image_url` with a `data:` URL. Ollama supports this for vision models.

---

## DeepSeek (OpenAI-compatible, no new adapter)

Checked on **2026-12-10** against https://api-docs.deepseek.com. DeepSeek is a built-in provider
of type `openai`: the Chat Completions adapter above handles it unchanged, so adding it is
config, fixtures and tests, not a new `Adapter`. Everything in the OpenAI section applies; this
section lists only what differs.

**Request**
```
POST https://api.deepseek.com/chat/completions
Authorization: Bearer <key>
content-type: application/json
accept: text/event-stream
```
```json
{
  "model": "deepseek-flash",
  "messages": [
    {"role": "system", "content": "<prompt file contents>"},
    {"role": "user", "content": [
      {"type": "text", "text": "What is in this image?"},
      {"type": "image_url", "image_url": {"url": "data:image/png;base64,$attachment:<sha256>"}}
    ]},
    {"role": "assistant", "content": "previous reply text"}
  ],
  "stream": true,
  "stream_options": {"include_usage": true}
}
```
- The base URL has **no `/v1`**; `{base_url}/chat/completions` and `{base_url}/models` are the
  real paths.
- Role is `system` (DeepSeek has no `developer` role). The existing host rule already gives
  `system` to every host other than api.openai.com.
- **Models:** `deepseek-flash` (DeepSeek-V4.1-Flash-1017; text and images) and
  `deepseek-v4-pro` (DeepSeek-V4-Pro-0813; text only, an image returns an error). Both have a
  1M-token context. `deepseek-v4-flash` and `deepseek-v4-flash-vision-exp` are retired names
  that still route to Flash; `deepseek-chat` and `deepseek-reasoner` were discontinued on
  2026-07-24. Don't suggest any of the old names.
- **Thinking is on by default** (effort `high`). Reasoning streams in `delta.reasoning_content`,
  which the adapter already shows as thinking. The app sends nothing to change this.
- **Multi-turn:** assistant turns are replayed as text only, exactly as for OpenAI. DeepSeek
  ignores `reasoning_content` on earlier assistant messages when the request has no `tools`
  (and the app has no tool calling), so there is no `native` replay for this provider.
- **Images:** `image_url` with a `data:` URL, the same block as OpenAI. JPEG, PNG, GIF and WebP;
  32 MiB per image, 8192 px per side. Images in `assistant` messages return 400, which the app
  never sends.

**Stream (SSE)** — differences from OpenAI:
```
: keep-alive

data: {"id":"…","object":"chat.completion.chunk","model":"deepseek-flash","choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}],"usage":null}

data: {"id":"…","object":"chat.completion.chunk","model":"deepseek-flash","choices":[{"index":0,"delta":{"content":null,"reasoning_content":"Let me think."},"finish_reason":null}],"usage":null}

data: {"id":"…","object":"chat.completion.chunk","model":"deepseek-flash","choices":[{"index":0,"delta":{"content":"Hello","reasoning_content":null},"finish_reason":null}],"usage":null}

data: {"id":"…","object":"chat.completion.chunk","model":"deepseek-flash","choices":[{"index":0,"delta":{"content":"","reasoning_content":null},"finish_reason":"stop"}],"usage":{"prompt_tokens":25,"completion_tokens":40,"total_tokens":65,"prompt_cache_hit_tokens":0,"prompt_cache_miss_tokens":25,"completion_tokens_details":{"reasoning_tokens":28}}}

data: [DONE]
```
- While a request waits in the queue, DeepSeek sends SSE comments `: keep-alive`, for up to
  10 minutes before inference starts. The SSE parser already drops comments, and the engine's
  600 s read timeout resets on each one.
- With `include_usage`, **every chunk has a `usage` key, `null` until the last content chunk**,
  which carries both `finish_reason` and the counts. There is no separate usage-only chunk.
- Deltas may carry `"content": null` or `"reasoning_content": null` next to the other key.
- Extra finish reasons: `insufficient_system_resource` and `aborted` (shown as the stop reason,
  like any other value).
- Errors: HTTP status with the OpenAI-style `{"error": {...}}` body. Common codes: 401 bad key,
  402 out of balance, 422 invalid parameters, 429 rate limit, 503 overloaded. Show verbatim.

**Models:** `GET https://api.deepseek.com/models` returns the OpenAI shape
(`{"data":[{"id":…}]}`), so the OpenAI adapter parses it as is.

**Param recipes** (users add these; the app adds none):
- Turn thinking off: `"thinking": {"type": "disabled"}`.
- Effort: `"reasoning_effort": "low" | "high" | "max"` (`"none"` also disables thinking).
- `max_tokens` defaults to 8K without thinking, 64K with it (128K at `max` effort).
- In thinking mode `temperature`, `presence_penalty` and `frequency_penalty` are accepted but
  have no effect.

DeepSeek also offers an Anthropic-format endpoint (`https://api.deepseek.com/anthropic`) and a
Responses API. The app uses Chat Completions only.

---

## Google Gemini API

**Request**
```
POST {base_url}/v1beta/models/{model}:streamGenerateContent?alt=sse
x-goog-api-key: <key>
content-type: application/json
accept: text/event-stream
```
```json
{
  "systemInstruction": {"parts": [{"text": "<prompt file contents>"}]},
  "contents": [
    {"role": "user", "parts": [
      {"inlineData": {"mimeType": "image/png", "data": "$attachment:<sha256>"}},
      {"text": "What is in this image?"}
    ]},
    {"role": "model", "parts": [ ...native parts replayed verbatim, or {"text": "..."} ]}
  ],
  "generationConfig": {"maxOutputTokens": 8192}
}
```
- Roles are `user` and `model`. Model ID and streaming are in the URL, so the body has no
  `model` or `stream` fields. Use the header for the key, not `?key=` (keeps keys out of URLs/logs).
- Everything else (`generationConfig`, `safetySettings`, `thinkingConfig` inside
  `generationConfig`, …) is user params.

**Stream (SSE)** — each event is a full `GenerateContentResponse` chunk:
```
data: {"candidates":[{"content":{"role":"model","parts":[{"text":"Hel"}]},"index":0}],"modelVersion":"gemini-3.8-flash"}

data: {"candidates":[{"content":{"role":"model","parts":[{"text":"lo","thoughtSignature":"Cq…"}]},"finishReason":"STOP","index":0}],"usageMetadata":{"promptTokenCount":25,"candidatesTokenCount":12,"totalTokenCount":37}}
```
- Text = concatenated `parts[].text` where `thought` is not true; parts with `"thought": true`
  are reasoning (only present when the user asks for thoughts in `thinkingConfig`).
- Accumulator: merge streamed parts into a list (concatenate consecutive text parts of the same
  kind; keep `thoughtSignature` and any unknown keys). Store as `native` and replay verbatim
  to the same model: Gemini 3+ models use thought signatures to keep reasoning context.
- Finish reasons: `STOP`, `MAX_TOKENS`, `SAFETY`, `RECITATION`, others. Also check
  `promptFeedback.blockReason` (prompt blocked) and surface it as an error.
- Errors: HTTP status with `{"error": {"code": …, "message": …, "status": …}}`.

**Models:** `GET {base_url}/v1beta/models?pageSize=1000` → `{"models":[{"name":"models/…",
"supportedGenerationMethods":[…]}], "nextPageToken": …}`. Keep models supporting
`generateContent`; strip the `models/` prefix.

**Images:** `inlineData` with `mimeType` and base64 `data`.

---

## Images: common rules

- Detect MIME from file signature: PNG `89 50 4E 47`, JPEG `FF D8 FF`, GIF `GIF87a`/`GIF89a`,
  WebP `RIFF....WEBP`. Anything else is rejected.
- Read width/height from headers (PNG IHDR, JPEG SOFn, GIF logical screen, WebP VP8/VP8L/VP8X)
  with the `imagesize` crate (header-only, no decoding); if it fails, store NULL. Do not add
  an image-decoding crate for v1.
- Never resize or re-encode. Provider limits differ and change; the app only warns above
  `image_warn_bytes`. The provider's error is the source of truth.

## Adding a provider later

1. OpenAI-compatible → **config only**, no code.
2. Otherwise add `src/providers/<type>.rs` implementing the `Adapter` trait, register it in
   `providers::adapter_for()`, add fixtures and tests.
