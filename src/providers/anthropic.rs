//! Anthropic Messages API adapter.
//! Builds request JSON and accumulates SSE events; no I/O.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::config::ProviderConfig;
use crate::sse::SseEvent;
use crate::wire::ATTACHMENT_PREFIX;

use super::{
    Accumulator, Adapter, BuildInput, BuiltRequest, Finished, Part, Role, StreamEvent, Turn, Usage,
    join_url,
};

const MESSAGES_PATH: &str = "v1/messages";
/// Includes the page size from docs/PROVIDERS.md.
const MODELS_PATH: &str = "v1/models?limit=1000";
/// `max_tokens` is absent on purpose: the API requires it, but it is a chat param
/// whose default comes from `default_params` (ARCHITECTURE §6).
const RESERVED_BODY_KEYS: &[&str] = &["model", "messages", "system", "stream"];

#[derive(Debug, Clone, Copy)]
pub struct AnthropicAdapter;

impl Adapter for AnthropicAdapter {
    fn reserved_body_keys(&self) -> &'static [&'static str] {
        RESERVED_BODY_KEYS
    }

    fn build(&self, provider: &ProviderConfig, input: &BuildInput) -> BuiltRequest {
        let mut body = Map::new();
        body.insert("model".to_string(), Value::String(input.model.clone()));
        // The API omits the field entirely when the chat has no prompt.
        if let Some(system) = &input.system {
            body.insert("system".to_string(), Value::String(system.clone()));
        }
        body.insert(
            "messages".to_string(),
            Value::Array(input.turns.iter().map(message_for).collect()),
        );
        // v1 only streams (PRODUCT_SPEC F3), so a chat param may not replace `stream`.
        body.insert("stream".to_string(), Value::Bool(true));

        BuiltRequest {
            url: join_url(&provider.base_url, MESSAGES_PATH),
            // The engine adds common, provider and auth headers in preview order.
            headers: Vec::new(),
            body: Value::Object(body),
        }
    }

    fn auth_headers(&self, api_key: &str) -> Vec<(String, String)> {
        vec![("x-api-key".to_string(), api_key.to_string())]
    }

    fn new_accumulator(&self) -> Accumulator {
        Accumulator::Anthropic(AnthropicAccumulator::default())
    }

    fn models_url(&self, provider: &ProviderConfig) -> String {
        join_url(&provider.base_url, MODELS_PATH)
    }

    fn parse_models(&self, json: &Value) -> Vec<String> {
        let Some(items) = json.get("data").and_then(Value::as_array) else {
            return Vec::new();
        };
        items
            .iter()
            .filter_map(|item| item.get("id").and_then(Value::as_str))
            .map(str::to_string)
            .collect()
    }
}

/// Native content is replayed only for assistant turns; user turns are rebuilt from
/// their parts so a `$attachment:` placeholder never enters replayed history.
fn message_for(turn: &Turn) -> Value {
    let content = match (&turn.native, turn.role) {
        (Some(native), Role::Assistant) => native.clone(),
        _ => Value::Array(content_blocks(&turn.parts)),
    };
    let mut message = Map::new();
    message.insert(
        "role".to_string(),
        Value::String(role_name(turn.role).to_string()),
    );
    message.insert("content".to_string(), content);
    Value::Object(message)
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

/// Images before text; an empty text part adds no block, so an image-only message
/// stays valid.
fn content_blocks(parts: &[Part]) -> Vec<Value> {
    let mut blocks = Vec::with_capacity(parts.len());
    for part in parts {
        if let Part::Image { sha256, mime } = part {
            blocks.push(image_block(sha256, mime));
        }
    }
    for part in parts {
        if let Part::Text(text) = part
            && !text.is_empty()
        {
            blocks.push(text_block(text));
        }
    }
    blocks
}

fn image_block(sha256: &str, mime: &str) -> Value {
    json!({
        "type": "image",
        "source": {
            "type": "base64",
            "media_type": mime,
            "data": format!("{ATTACHMENT_PREFIX}{sha256}"),
        },
    })
}

fn text_block(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

/// The full block list is stored as `native` and replayed verbatim: current Claude
/// models tie thinking blocks to the conversation.
#[derive(Debug, Default)]
pub struct AnthropicAccumulator {
    blocks: BTreeMap<usize, Value>,
    text: String,
    thinking: String,
    base_input_tokens: Option<u64>,
    cached_tokens: Option<u64>,
    cache_creation_total: Option<u64>,
    cache_write_tokens: Option<u64>,
    cache_write_1h_tokens: Option<u64>,
    cache_write_reported: bool,
    cache_write_1h_reported: bool,
    output_tokens: Option<u64>,
    stop_reason: Option<String>,
    stop_details: Option<Value>,
    /// Whether `Stop` has been reported, so a repeated delta cannot emit it twice.
    stop_reported: bool,
}

impl AnthropicAccumulator {
    /// The JSON `type` decides, not the SSE `event:` name; a frame without one is ignored.
    pub fn on_sse(&mut self, event: &SseEvent) -> Vec<StreamEvent> {
        // Non-JSON frames are kept only in the raw log.
        let Ok(data) = serde_json::from_str::<Value>(&event.data) else {
            return Vec::new();
        };
        let event_type = data.get("type").and_then(Value::as_str).unwrap_or_default();
        match event_type {
            "message_start" => {
                self.start_message(&data);
                Vec::new()
            }
            "content_block_start" => {
                self.start_block(&data);
                Vec::new()
            }
            "content_block_delta" => self.apply_delta(&data),
            "message_delta" => self.finish_message(&data),
            "error" => vec![StreamEvent::ProviderError(data)],
            // Nothing here for the neutral types; the raw log still has them.
            _ => Vec::new(),
        }
    }

    pub fn finish(self) -> Finished {
        let usage = self.usage();
        let native = if self.blocks.is_empty() {
            None
        } else {
            Some(Value::Array(self.blocks.into_values().collect()))
        };
        Finished {
            text: self.text,
            thinking: self.thinking,
            native,
            usage,
            stop_reason: self.stop_reason,
        }
    }

    fn usage(&self) -> Usage {
        let cached = self.cached_tokens.unwrap_or(0);
        let creation_total = self.cache_creation_total.or_else(|| {
            if self.cache_write_reported || self.cache_write_1h_reported {
                Some(self.cache_write_tokens.unwrap_or(0) + self.cache_write_1h_tokens.unwrap_or(0))
            } else {
                None
            }
        });
        let input_tokens = if self.base_input_tokens.is_some()
            || self.cached_tokens.is_some()
            || creation_total.is_some()
        {
            Some(self.base_input_tokens.unwrap_or(0) + cached + creation_total.unwrap_or(0))
        } else {
            None
        };
        let cache_write_tokens = self.cache_write_tokens.or({
            if !self.cache_write_1h_reported {
                self.cache_creation_total
            } else {
                None
            }
        });
        Usage {
            input_tokens,
            cached_tokens: self.cached_tokens,
            cache_write_tokens,
            cache_write_1h_tokens: self.cache_write_1h_tokens,
            output_tokens: self.output_tokens,
            reasoning_tokens: None,
        }
    }

    fn apply_usage(&mut self, usage: &Value) {
        if let Some(value) = usage.get("input_tokens").and_then(Value::as_u64) {
            self.base_input_tokens = Some(value);
        }
        if let Some(value) = usage.get("cache_read_input_tokens").and_then(Value::as_u64) {
            self.cached_tokens = Some(value);
        }
        if let Some(value) = usage
            .get("cache_creation_input_tokens")
            .and_then(Value::as_u64)
        {
            self.cache_creation_total = Some(value);
        }
        if let Some(creation) = usage.get("cache_creation") {
            if let Some(value) = creation
                .get("ephemeral_5m_input_tokens")
                .and_then(Value::as_u64)
            {
                self.cache_write_tokens = Some(value);
                self.cache_write_reported = true;
            }
            if let Some(value) = creation
                .get("ephemeral_1h_input_tokens")
                .and_then(Value::as_u64)
            {
                self.cache_write_1h_tokens = Some(value);
                self.cache_write_1h_reported = true;
            }
        }
        if let Some(value) = usage.get("output_tokens").and_then(Value::as_u64) {
            self.output_tokens = Some(value);
        }
    }

    /// `message_start` also carries a placeholder output count, which the real one
    /// in `message_delta` replaces.
    fn start_message(&mut self, data: &Value) {
        if let Some(usage) = data.pointer("/message/usage") {
            self.apply_usage(usage);
        }
    }

    fn start_block(&mut self, data: &Value) {
        let Some(index) = block_index(data) else {
            return;
        };
        let Some(block) = data.get("content_block") else {
            return;
        };
        // On a repeated start for an index, the first start and its streamed text win.
        self.blocks.entry(index).or_insert_with(|| block.clone());
    }

    fn apply_delta(&mut self, data: &Value) -> Vec<StreamEvent> {
        let Some(index) = block_index(data) else {
            return Vec::new();
        };
        let Some(delta) = data.get("delta") else {
            return Vec::new();
        };
        let delta_type = delta
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match delta_type {
            "text_delta" => {
                let Some(text) = delta.get("text").and_then(Value::as_str) else {
                    return Vec::new();
                };
                // Don't show text that the replayed native blocks won't contain.
                if !append_to_block(&mut self.blocks, index, "text", text) {
                    return Vec::new();
                }
                self.text.push_str(text);
                vec![StreamEvent::TextDelta(text.to_string())]
            }
            "thinking_delta" => {
                let Some(thinking) = delta.get("thinking").and_then(Value::as_str) else {
                    return Vec::new();
                };
                if !append_to_block(&mut self.blocks, index, "thinking", thinking) {
                    return Vec::new();
                }
                self.thinking.push_str(thinking);
                vec![StreamEvent::ThinkingDelta(thinking.to_string())]
            }
            "signature_delta" => {
                // Kept with its thinking block for replay; never shown.
                if let Some(signature) = delta.get("signature").and_then(Value::as_str) {
                    append_to_block(&mut self.blocks, index, "signature", signature);
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn finish_message(&mut self, data: &Value) -> Vec<StreamEvent> {
        if let Some(reason) = data.pointer("/delta/stop_reason").and_then(Value::as_str) {
            self.stop_reason = Some(reason.to_string());
            // Details describe the reason, so they are kept only with one.
            self.stop_details = data.pointer("/delta/stop_details").cloned();
        }
        if let Some(usage) = data.get("usage") {
            self.apply_usage(usage);
        }

        let mut events = Vec::new();
        let usage = self.usage();
        // A usage object with no counts would show an empty usage line.
        if usage != Usage::default() {
            events.push(StreamEvent::Usage {
                input_tokens: usage.input_tokens,
                cached_tokens: usage.cached_tokens,
                cache_write_tokens: usage.cache_write_tokens,
                cache_write_1h_tokens: usage.cache_write_1h_tokens,
                output_tokens: usage.output_tokens,
                reasoning_tokens: usage.reasoning_tokens,
            });
        }
        // Anthropic sends one `message_delta`, but a repeated frame must not
        // report the same stop twice.
        if let Some(reason) = &self.stop_reason
            && !self.stop_reported
        {
            self.stop_reported = true;
            events.push(StreamEvent::Stop {
                reason: reason.clone(),
                details: self.stop_details.take(),
            });
        }
        events
    }
}

fn block_index(data: &Value) -> Option<usize> {
    usize::try_from(data.get("index")?.as_u64()?).ok()
}

/// False when there is no such block or string field, so the caller drops the delta
/// instead of letting shown text drift from the native blocks.
fn append_to_block(
    blocks: &mut BTreeMap<usize, Value>,
    index: usize,
    field: &str,
    text: &str,
) -> bool {
    let Some(block) = blocks.get_mut(&index) else {
        return false;
    };
    let Some(object) = block.as_object_mut() else {
        return false;
    };
    match object.get_mut(field) {
        Some(Value::String(existing)) => {
            existing.push_str(text);
            true
        }
        Some(_) => false,
        None => {
            object.insert(field.to_string(), Value::String(text.to_string()));
            true
        }
    }
}

#[cfg(test)]
mod tests;
