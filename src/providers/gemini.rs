//! Google Gemini API adapter.
//! Builds request JSON and accumulates SSE events; no I/O.

use serde_json::{Map, Value, json};

use crate::config::ProviderConfig;
use crate::sse::SseEvent;
use crate::wire::ATTACHMENT_PREFIX;

use super::{
    Accumulator, Adapter, BuildInput, BuiltRequest, Finished, Part, Role, StreamEvent, Turn, Usage,
    join_url,
};

const MODELS_PATH: &str = "v1beta/models";
/// Includes the page size from docs/PROVIDERS.md.
const MODELS_LIST_PATH: &str = "v1beta/models?pageSize=1000";
const STREAM_QUERY: &str = "alt=sse";
/// Body fields the adapter owns, including fields it may omit. The model and
/// streaming live in the URL, so the body has no `model` or `stream` key;
/// everything else (`generationConfig`, `safetySettings`, …) is a chat param.
const RESERVED_BODY_KEYS: &[&str] = &["contents", "systemInstruction"];

#[derive(Debug, Clone, Copy)]
pub struct GeminiAdapter;

impl Adapter for GeminiAdapter {
    fn reserved_body_keys(&self) -> &'static [&'static str] {
        RESERVED_BODY_KEYS
    }

    fn build(&self, provider: &ProviderConfig, input: &BuildInput) -> BuiltRequest {
        let mut body = Map::new();
        // The API omits the field entirely when the chat has no prompt.
        if let Some(system) = &input.system {
            body.insert(
                "systemInstruction".to_string(),
                json!({"parts": [{"text": system}]}),
            );
        }
        body.insert(
            "contents".to_string(),
            Value::Array(input.turns.iter().map(content_for).collect()),
        );

        BuiltRequest {
            url: stream_url(&provider.base_url, &input.model),
            // The engine adds common, provider and auth headers in preview order.
            headers: Vec::new(),
            body: Value::Object(body),
        }
    }

    fn auth_headers(&self, api_key: &str) -> Vec<(String, String)> {
        vec![("x-goog-api-key".to_string(), api_key.to_string())]
    }

    fn new_accumulator(&self) -> Accumulator {
        Accumulator::Gemini(GeminiAccumulator::default())
    }

    fn models_url(&self, provider: &ProviderConfig) -> String {
        join_url(&provider.base_url, MODELS_LIST_PATH)
    }

    fn parse_models(&self, json: &Value) -> Vec<String> {
        let Some(items) = json.get("models").and_then(Value::as_array) else {
            return Vec::new();
        };
        items
            .iter()
            .filter(|item| supports_generate_content(item))
            .filter_map(|item| item.get("name").and_then(Value::as_str))
            .map(strip_models_prefix)
            .collect()
    }
}

fn stream_url(base_url: &str, model: &str) -> String {
    let models_url = join_url(base_url, MODELS_PATH);
    format!("{models_url}/{model}:streamGenerateContent?{STREAM_QUERY}")
}

/// Native parts are replayed exactly as stored, and only for an assistant turn:
/// a user turn is built from its parts, so a `$attachment:` placeholder can never
/// enter replayed history.
fn content_for(turn: &Turn) -> Value {
    let parts = match (&turn.native, turn.role) {
        (Some(native), Role::Assistant) => native.clone(),
        _ => Value::Array(parts_for(&turn.parts)),
    };
    json!({"role": role_name(turn.role), "parts": parts})
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::User => "user",
        Role::Assistant => "model",
    }
}

/// Image parts first, then text parts, whatever order the parts are in; an empty
/// text part adds no part, so an image-only message stays valid.
fn parts_for(parts: &[Part]) -> Vec<Value> {
    let mut built = Vec::with_capacity(parts.len());
    for part in parts {
        if let Part::Image { sha256, mime } = part {
            built.push(image_part(sha256, mime));
        }
    }
    for part in parts {
        if let Part::Text(text) = part
            && !text.is_empty()
        {
            built.push(json!({"text": text}));
        }
    }
    built
}

/// The placeholder is expanded by `WireRequest` on send.
fn image_part(sha256: &str, mime: &str) -> Value {
    json!({
        "inlineData": {
            "mimeType": mime,
            "data": format!("{ATTACHMENT_PREFIX}{sha256}"),
        },
    })
}

fn supports_generate_content(item: &Value) -> bool {
    item.get("supportedGenerationMethods")
        .and_then(Value::as_array)
        .map(|methods| {
            methods
                .iter()
                .any(|method| method.as_str() == Some("generateContent"))
        })
        .unwrap_or(false)
}

/// The API names models `models/<id>`; the picker uses the bare id.
fn strip_models_prefix(name: &str) -> String {
    name.strip_prefix("models/").unwrap_or(name).to_string()
}

/// Gemini 3+ models tie reasoning to the conversation with `thoughtSignature`, so
/// merged parts must keep signatures and any field this adapter does not understand.
/// Each SSE frame is a full `GenerateContentResponse` chunk whose parts are pieces
/// of the reply.
#[derive(Debug, Default)]
pub struct GeminiAccumulator {
    /// Merged parts in the order they arrived; this becomes `native`.
    parts: Vec<Value>,
    text: String,
    thinking: String,
    input_tokens: Option<u64>,
    cached_tokens: Option<u64>,
    candidates_tokens: Option<u64>,
    output_tokens: Option<u64>,
    reasoning_tokens: Option<u64>,
    /// The usage last reported, so an unchanged count is not repeated.
    reported_usage: Usage,
    /// The first finish reason; later chunks may repeat it.
    stop_reason: Option<String>,
    /// Whether `Stop` has been reported, so a repeated reason cannot emit it twice.
    stop_reported: bool,
}

impl GeminiAccumulator {
    pub fn on_sse(&mut self, event: &SseEvent) -> Vec<StreamEvent> {
        // A frame that is not JSON stays in the raw log; there is nothing to
        // accumulate.
        let Ok(data) = serde_json::from_str::<Value>(&event.data) else {
            return Vec::new();
        };
        // A blocked prompt returns no candidates; the provider's own feedback
        // is what the user needs to see.
        if let Some(feedback) = data.get("promptFeedback")
            && feedback
                .get("blockReason")
                .and_then(Value::as_str)
                .is_some()
        {
            return vec![StreamEvent::ProviderError(feedback.clone())];
        }
        // An error sent inside the stream is shown verbatim, like an HTTP
        // error body.
        if let Some(error) = data.get("error") {
            return vec![StreamEvent::ProviderError(error.clone())];
        }

        let mut events = Vec::new();
        if let Some(parts) = data
            .pointer("/candidates/0/content/parts")
            .and_then(Value::as_array)
        {
            for part in parts {
                self.add_part(part, &mut events);
            }
        }
        self.report_usage(&data, &mut events);
        self.report_stop(&data, &mut events);
        events
    }

    pub fn finish(self) -> Finished {
        let native = if self.parts.is_empty() {
            None
        } else {
            Some(Value::Array(self.parts))
        };
        Finished {
            text: self.text,
            thinking: self.thinking,
            native,
            usage: Usage {
                input_tokens: self.input_tokens,
                cached_tokens: self.cached_tokens,
                cache_write_tokens: None,
                cache_write_1h_tokens: None,
                output_tokens: self.output_tokens,
                reasoning_tokens: self.reasoning_tokens,
            },
            stop_reason: self.stop_reason,
        }
    }

    fn add_part(&mut self, part: &Value, events: &mut Vec<StreamEvent>) {
        let Some(text) = part.get("text").and_then(Value::as_str) else {
            // Function calls and other kinds the app does not display are kept
            // so the reply can still be replayed.
            self.parts.push(part.clone());
            return;
        };
        let thought = part
            .get("thought")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if thought {
            self.thinking.push_str(text);
            events.push(StreamEvent::ThinkingDelta(text.to_string()));
        } else {
            self.text.push_str(text);
            events.push(StreamEvent::TextDelta(text.to_string()));
        }

        if let Some(last) = self.parts.last_mut()
            && can_merge(last, part, thought)
            && let Some(object) = last.as_object_mut()
            && let Some(Value::String(existing)) = object.get_mut("text")
        {
            existing.push_str(text);
            // A signature arrives with the last piece of the text it covers.
            if let Some(signature) = part.get("thoughtSignature") {
                object.insert("thoughtSignature".to_string(), signature.clone());
            }
            return;
        }
        self.parts.push(part.clone());
    }

    fn report_usage(&mut self, data: &Value, events: &mut Vec<StreamEvent>) {
        let Some(metadata) = data.get("usageMetadata") else {
            return;
        };
        let input_tokens = metadata
            .get("promptTokenCount")
            .and_then(Value::as_u64)
            .or(self.input_tokens);
        let cached_tokens = metadata
            .get("cachedContentTokenCount")
            .and_then(Value::as_u64)
            .or(self.cached_tokens);
        let candidates = metadata
            .get("candidatesTokenCount")
            .and_then(Value::as_u64)
            .or(self.candidates_tokens);
        let thoughts = metadata
            .get("thoughtsTokenCount")
            .and_then(Value::as_u64)
            .or(self.reasoning_tokens);
        let reasoning_tokens = thoughts;
        let output_tokens = match (candidates, thoughts) {
            (None, None) => self.output_tokens,
            (candidates, thoughts) => Some(candidates.unwrap_or(0) + thoughts.unwrap_or(0)),
        };
        // A usage object with no counts would show an empty usage line.
        if input_tokens.is_none()
            && cached_tokens.is_none()
            && output_tokens.is_none()
            && reasoning_tokens.is_none()
        {
            return;
        }
        self.input_tokens = input_tokens;
        self.cached_tokens = cached_tokens;
        self.candidates_tokens = candidates;
        self.output_tokens = output_tokens;
        self.reasoning_tokens = reasoning_tokens;
        let usage = Usage {
            input_tokens,
            cached_tokens,
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens,
            reasoning_tokens,
        };
        if usage != self.reported_usage {
            self.reported_usage = usage;
            events.push(StreamEvent::Usage {
                input_tokens,
                cached_tokens,
                cache_write_tokens: None,
                cache_write_1h_tokens: None,
                output_tokens,
                reasoning_tokens,
            });
        }
    }

    fn report_stop(&mut self, data: &Value, events: &mut Vec<StreamEvent>) {
        let Some(reason) = data
            .pointer("/candidates/0/finishReason")
            .and_then(Value::as_str)
        else {
            return;
        };
        if self.stop_reported {
            return;
        }
        self.stop_reported = true;
        self.stop_reason = Some(reason.to_string());
        events.push(StreamEvent::Stop {
            reason: reason.to_string(),
            details: None,
        });
    }
}

/// Both must be text of the same kind, the earlier one must not already carry a
/// signature (appending would change the text it covers), and the incoming part
/// must hold no field besides the text it adds.
fn can_merge(previous: &Value, incoming: &Value, thought: bool) -> bool {
    let Some(previous) = previous.as_object() else {
        return false;
    };
    if !previous.get("text").is_some_and(Value::is_string) {
        return false;
    }
    let previous_thought = previous
        .get("thought")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if previous_thought != thought || previous.contains_key("thoughtSignature") {
        return false;
    }
    let Some(incoming) = incoming.as_object() else {
        return false;
    };
    incoming
        .keys()
        .all(|key| matches!(key.as_str(), "text" | "thought" | "thoughtSignature"))
}

#[cfg(test)]
mod tests;
