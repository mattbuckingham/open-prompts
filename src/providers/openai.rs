//! OpenAI-compatible Chat Completions adapter.
//!
//! Used for OpenAI and any endpoint that speaks the same API. Builds request
//! JSON and accumulates SSE events. No I/O.

use serde_json::{Map, Value, json};

use crate::config::ProviderConfig;
use crate::sse::SseEvent;
use crate::wire::ATTACHMENT_PREFIX;

use super::{
    Accumulator, Adapter, BuildInput, BuiltRequest, Finished, Part, Role, StreamEvent, Turn, Usage,
    join_url,
};

/// Path appended to the provider's base URL.
const CHAT_PATH: &str = "chat/completions";
/// Models endpoint.
const MODELS_PATH: &str = "models";
/// Body fields the adapter owns; chat params may not replace them.
///
/// There is no `system` key: this API carries the prompt as the first message,
/// and its role comes from the provider's `system_role`.
const RESERVED_BODY_KEYS: &[&str] = &["model", "messages", "stream"];

/// The Chat Completions adapter for OpenAI and compatible servers.
#[derive(Debug, Clone, Copy)]
pub struct OpenAiAdapter;

impl Adapter for OpenAiAdapter {
    fn reserved_body_keys(&self) -> &'static [&'static str] {
        RESERVED_BODY_KEYS
    }

    fn build(&self, provider: &ProviderConfig, input: &BuildInput) -> BuiltRequest {
        let mut messages = Vec::with_capacity(input.turns.len() + 1);
        if let Some(system) = &input.system {
            messages.push(json!({
                "role": provider.system_role,
                "content": system,
            }));
        }
        for turn in &input.turns {
            messages.push(message_for(turn));
        }

        let mut body = Map::new();
        body.insert("model".to_string(), Value::String(input.model.clone()));
        body.insert("messages".to_string(), Value::Array(messages));
        // v1 only streams (PRODUCT_SPEC F3), so `stream` is app-owned and a
        // chat param may not replace it.
        body.insert("stream".to_string(), Value::Bool(true));

        BuiltRequest {
            url: join_url(&provider.base_url, CHAT_PATH),
            // content-type, accept, user-agent, the provider's configured
            // headers and this auth header are added by the engine, in the
            // order the request preview shows.
            headers: Vec::new(),
            body: Value::Object(body),
        }
    }

    fn auth_headers(&self, api_key: &str) -> Vec<(String, String)> {
        vec![("authorization".to_string(), format!("Bearer {api_key}"))]
    }

    fn new_accumulator(&self) -> Accumulator {
        Accumulator::OpenAi(OpenAiAccumulator::default())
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

/// One message object.
///
/// This API type has no native replay: an assistant turn is always its text.
fn message_for(turn: &Turn) -> Value {
    json!({
        "role": role_name(turn.role),
        "content": content_for(&turn.parts),
    })
}

/// The Chat Completions role name for a neutral role.
fn role_name(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "assistant",
    }
}

/// A plain string when the turn has no images, otherwise an array with the
/// text (when non-empty) first and then one image part per image.
///
/// The docs specify that order, and an image-only message must not carry an
/// empty text part.
fn content_for(parts: &[Part]) -> Value {
    let has_image = parts.iter().any(|part| matches!(part, Part::Image { .. }));
    if !has_image {
        return Value::String(text_of(parts));
    }

    let mut content = Vec::with_capacity(parts.len());
    let text = text_of(parts);
    if !text.is_empty() {
        content.push(json!({"type": "text", "text": text}));
    }
    for part in parts {
        if let Part::Image { sha256, mime } = part {
            content.push(image_part(sha256, mime));
        }
    }
    Value::Array(content)
}

/// The turn's text parts joined in order.
fn text_of(parts: &[Part]) -> String {
    let mut text = String::new();
    for part in parts {
        if let Part::Text(piece) = part {
            text.push_str(piece);
        }
    }
    text
}

/// An `image_url` part; the placeholder is expanded by `WireRequest` on send.
fn image_part(sha256: &str, mime: &str) -> Value {
    json!({
        "type": "image_url",
        "image_url": {"url": format!("data:{mime};base64,{ATTACHMENT_PREFIX}{sha256}")},
    })
}

/// Collects one Chat Completions stream into events and a [`Finished`] value.
///
/// There is no native content to store: assistant turns are replayed as text.
#[derive(Debug, Default)]
pub struct OpenAiAccumulator {
    /// Visible text received so far.
    text: String,
    /// Reasoning text received so far.
    thinking: String,
    /// Prompt tokens from the final usage chunk.
    input_tokens: Option<u64>,
    /// Reply tokens from the final usage chunk.
    output_tokens: Option<u64>,
    /// The finish reason from `choices[0]`.
    stop_reason: Option<String>,
    /// Whether `Stop` has been reported, so a repeated frame cannot emit it twice.
    stop_reported: bool,
}

impl OpenAiAccumulator {
    /// Feed one complete SSE frame and return what it produced.
    ///
    /// OpenAI frames carry no SSE event name, so the JSON decides everything.
    /// `[DONE]`, non-JSON frames and unknown chunks are ignored here; stopping
    /// on `[DONE]` is the engine's job.
    pub fn on_sse(&mut self, event: &SseEvent) -> Vec<StreamEvent> {
        if event.is_done() {
            return Vec::new();
        }
        // A frame that is not JSON stays in the raw log; there is nothing to
        // accumulate.
        let Ok(data) = serde_json::from_str::<Value>(&event.data) else {
            return Vec::new();
        };

        let mut events = Vec::new();
        if let Some(delta) = data.pointer("/choices/0/delta") {
            self.apply_delta(delta, &mut events);
        }
        self.read_finish_reason(&data, &mut events);
        self.read_usage(&data, &mut events);
        events
    }

    /// Finish the stream and return everything accumulated.
    pub fn finish(self) -> Finished {
        Finished {
            text: self.text,
            thinking: self.thinking,
            native: None,
            usage: Usage {
                input_tokens: self.input_tokens,
                output_tokens: self.output_tokens,
            },
            stop_reason: self.stop_reason,
        }
    }

    /// Report the visible text and reasoning in one delta.
    ///
    /// An empty `content` string (the opening role chunk) produces no event.
    fn apply_delta(&mut self, delta: &Value, events: &mut Vec<StreamEvent>) {
        if let Some(content) = delta.get("content").and_then(Value::as_str)
            && !content.is_empty()
        {
            self.text.push_str(content);
            events.push(StreamEvent::TextDelta(content.to_string()));
        }
        if let Some(reasoning) = reasoning_of(delta) {
            self.thinking.push_str(reasoning);
            events.push(StreamEvent::ThinkingDelta(reasoning.to_string()));
        }
    }

    /// Record the finish reason and report it once.
    fn read_finish_reason(&mut self, data: &Value, events: &mut Vec<StreamEvent>) {
        let Some(reason) = data
            .pointer("/choices/0/finish_reason")
            .and_then(Value::as_str)
        else {
            return;
        };
        self.stop_reason = Some(reason.to_string());
        // Compatible servers may repeat a frame; the stop is still one stop.
        if !self.stop_reported {
            self.stop_reported = true;
            events.push(StreamEvent::Stop {
                reason: reason.to_string(),
                details: None,
            });
        }
    }

    /// Record the final usage chunk and report counts that were sent.
    ///
    /// The usage chunk has empty `choices` and arrives only when the chat's
    /// params include `stream_options.include_usage`.
    fn read_usage(&mut self, data: &Value, events: &mut Vec<StreamEvent>) {
        let Some(usage) = data.get("usage").and_then(Value::as_object) else {
            return;
        };
        let input_tokens = usage.get("prompt_tokens").and_then(Value::as_u64);
        let output_tokens = usage.get("completion_tokens").and_then(Value::as_u64);
        if input_tokens.is_some() {
            self.input_tokens = input_tokens;
        }
        if output_tokens.is_some() {
            self.output_tokens = output_tokens;
        }
        // A usage object with no counts would show an empty usage line.
        if input_tokens.is_some() || output_tokens.is_some() {
            events.push(StreamEvent::Usage {
                input_tokens: self.input_tokens,
                output_tokens: self.output_tokens,
            });
        }
    }
}

/// The reasoning text in a delta, under either key compatible servers use.
///
/// `reasoning_content` wins when a server sends both, since they are aliases
/// for the same text and showing it twice would duplicate the thinking.
fn reasoning_of(delta: &Value) -> Option<&str> {
    for key in ["reasoning_content", "reasoning"] {
        if let Some(text) = delta.get(key).and_then(Value::as_str)
            && !text.is_empty()
        {
            return Some(text);
        }
    }
    None
}

#[cfg(test)]
mod tests;
