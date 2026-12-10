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
| ollama | openai (`local = true`) | `http://localhost:11434/v1` | none (send `Bearer ollama`) | `llama3.3` | `{"stream_options": {"include_usage": true}}` |

Provider default headers: anthropic `{"anthropic-version": "2026-10-21"}`; others none.
OpenAI `system_role`: `"developer"` for api.openai.com, `"system"` for everything else.

Model suggestions:
- anthropic: `claude-opus-5-5`, `claude-sonnet-5-5`, `claude-haiku-5-5`, `claude-fable-5-2`
- openai: `gpt-6.2-astra` (most capable), `gpt-6.2-sol` (balanced), `gpt-6-luna` (cheap)
- gemini: `gemini-4-argon`, `gemini-3.8-flash`, `gemini-3.5-flash-lite`, `gemini-3.1-pro-preview`

Sources: Anthropic models API / platform.claude.com docs;
https://developers.openai.com/api/docs/models/all ; https://ai.google.dev/gemini-api/docs/models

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
