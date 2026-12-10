//! Anthropic Messages API adapter.
//!
//! Builds request JSON and accumulates SSE events. No I/O.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::config::ProviderConfig;
use crate::sse::SseEvent;
use crate::wire::ATTACHMENT_PREFIX;

use super::{
    Accumulator, Adapter, BuildInput, BuiltRequest, Finished, Part, Role, StreamEvent, Turn, Usage,
    join_url,
};

/// Path appended to the provider's base URL.
const MESSAGES_PATH: &str = "v1/messages";
/// Models endpoint, including the page size from docs/PROVIDERS.md.
const MODELS_PATH: &str = "v1/models?limit=1000";
/// Body fields the adapter owns; chat params may not replace them, including
/// fields this adapter may omit (such as `system` when there is no prompt).
///
/// `max_tokens` is deliberately absent: the API requires it, but its value is
/// a chat param. New chats copy the provider's `default_params` (which include
/// `max_tokens`), and the engine deep-merges the chat's params over this body
/// (ARCHITECTURE §6). `temperature`, `tools`, `metadata` and every other
/// optional field are chat params too, so they stay under the user's control.
const RESERVED_BODY_KEYS: &[&str] = &["model", "messages", "system", "stream"];

/// The Anthropic Messages API adapter.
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
        // v1 only streams (PRODUCT_SPEC F3), so `stream` is app-owned and a
        // chat param may not replace it.
        body.insert("stream".to_string(), Value::Bool(true));

        BuiltRequest {
            url: join_url(&provider.base_url, MESSAGES_PATH),
            // content-type, accept, user-agent, the provider's configured
            // headers and this auth header are added by the engine, in the
            // order the request preview shows.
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

/// One message object. Native content is replayed exactly as stored, and only
/// for an assistant turn: a user turn is always built from its parts, so a
/// `$attachment:` placeholder can never enter replayed history.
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

/// The Anthropic role name for a neutral role.
fn role_name(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

/// Image blocks first, then text blocks, whatever order the parts are in.
///
/// An empty text part adds no block, so an image-only message stays valid.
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

/// An image block; the placeholder is expanded by `WireRequest` on send.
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

/// A text block.
fn text_block(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

/// Rebuilds Anthropic content blocks as their SSE events arrive.
///
/// The full block list is what the message stores as `native`, so it can be
/// replayed verbatim: current Claude models tie thinking blocks to the
/// conversation.
#[derive(Debug, Default)]
pub struct AnthropicAccumulator {
    /// Content blocks by their `index`, kept in index order for `native`.
    blocks: BTreeMap<usize, Value>,
    /// Visible text received so far.
    text: String,
    /// Thinking text received so far.
    thinking: String,
    /// Input tokens from `message_start`.
    input_tokens: Option<u64>,
    /// Output tokens from the last `message_delta`.
    output_tokens: Option<u64>,
    /// The stop reason from `message_delta`.
    stop_reason: Option<String>,
    /// The stop details sent with that reason, when there are any.
    stop_details: Option<Value>,
    /// Whether `Stop` has been reported, so a repeated delta cannot emit it twice.
    stop_reported: bool,
}

impl AnthropicAccumulator {
    /// Feed one complete SSE frame and return what it produced.
    ///
    /// The JSON `type` field is authoritative, not the SSE `event:` name: the
    /// name repeats the same value for Anthropic, and a frame with no JSON
    /// type is ignored rather than guessed at.
    pub fn on_sse(&mut self, event: &SseEvent) -> Vec<StreamEvent> {
        // A frame that is not JSON stays in the raw log; there is nothing to
        // accumulate.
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
            // `ping`, `content_block_stop`, `message_stop` and unknown event
            // types carry nothing the neutral types need. The raw log still
            // records them.
            _ => Vec::new(),
        }
    }

    /// Finish the stream and return everything accumulated.
    pub fn finish(self) -> Finished {
        let native = if self.blocks.is_empty() {
            None
        } else {
            Some(Value::Array(self.blocks.into_values().collect()))
        };
        Finished {
            text: self.text,
            thinking: self.thinking,
            native,
            usage: Usage {
                input_tokens: self.input_tokens,
                output_tokens: self.output_tokens,
            },
            stop_reason: self.stop_reason,
        }
    }

    /// Read the input count. `message_start` also carries a placeholder output
    /// count, which the real one in `message_delta` replaces.
    fn start_message(&mut self, data: &Value) {
        self.input_tokens = data
            .pointer("/message/usage/input_tokens")
            .and_then(Value::as_u64);
    }

    /// Keep the block exactly as the provider started it.
    fn start_block(&mut self, data: &Value) {
        let Some(index) = block_index(data) else {
            return;
        };
        let Some(block) = data.get("content_block") else {
            return;
        };
        // A repeated start for an index is ignored entirely: the first start
        // and the text already streamed into it win, so nothing shown is
        // dropped and the later object cannot contradict it.
        self.blocks.entry(index).or_insert_with(|| block.clone());
    }

    /// Apply a text, thinking or signature delta to its block.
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
                // A malformed delta must not put text on screen that the
                // replayed native blocks do not contain.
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
                // The signature must stay with its thinking block so the block
                // can be replayed. It is not shown to the user.
                if let Some(signature) = delta.get("signature").and_then(Value::as_str) {
                    append_to_block(&mut self.blocks, index, "signature", signature);
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Record usage and the stop reason, and report them.
    fn finish_message(&mut self, data: &Value) -> Vec<StreamEvent> {
        if let Some(reason) = data.pointer("/delta/stop_reason").and_then(Value::as_str) {
            self.stop_reason = Some(reason.to_string());
            // Details describe the reason, so they are kept only with one.
            self.stop_details = data.pointer("/delta/stop_details").cloned();
        }
        if let Some(output_tokens) = data.pointer("/usage/output_tokens").and_then(Value::as_u64) {
            self.output_tokens = Some(output_tokens);
        }

        let mut events = Vec::new();
        // A usage object with no counts would show an empty usage line.
        if self.input_tokens.is_some() || self.output_tokens.is_some() {
            events.push(StreamEvent::Usage {
                input_tokens: self.input_tokens,
                output_tokens: self.output_tokens,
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

/// The `index` of the content block an event refers to.
fn block_index(data: &Value) -> Option<usize> {
    usize::try_from(data.get("index")?.as_u64()?).ok()
}

/// Append text to a string field of the block at `index`.
///
/// Returns false when there is no block at that index or the field is not a
/// string, so the caller can drop the delta instead of letting visible text
/// drift away from the replayed native blocks.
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
