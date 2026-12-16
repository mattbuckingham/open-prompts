//! Provider adapters and the neutral request/response types they share.
//! Pure: build URL, headers and body and translate SSE; never I/O, config or UI.

pub mod anthropic;
pub mod gemini;
pub mod openai;

#[cfg(test)]
mod test_support;

use serde_json::Value;

use crate::config::{ProviderConfig, ProviderType};
use crate::sse::SseEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Image {
        /// Lowercase hex SHA-256 of the stored bytes.
        sha256: String,
        /// Media type of stored bytes; the importer only stores types providers accept.
        mime: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    pub role: Role,
    pub parts: Vec<Part>,
    /// Provider-native content to replay verbatim. The engine sets this only for an
    /// assistant turn from the same provider and model that the user has not edited;
    /// adapters ignore it on a user turn.
    pub native: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuildInput {
    pub model: String,
    /// `None` omits the provider's system field.
    pub system: Option<String>,
    /// Oldest first.
    pub turns: Vec<Turn>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BuiltRequest {
    pub url: String,
    /// Headers this adapter adds; the engine wraps them with the common, provider,
    /// chat and auth headers in the order the preview shows.
    pub headers: Vec<(String, String)>,
    /// JSON body with attachment placeholders still in place.
    pub body: Value,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// The whole prompt, including cached tokens and cache writes.
    pub input_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    /// Five-minute cache writes (or the total when no breakdown is given).
    pub cache_write_tokens: Option<u64>,
    pub cache_write_1h_tokens: Option<u64>,
    /// Everything billed as output, including reasoning.
    pub output_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    TextDelta(String),
    ThinkingDelta(String),
    Usage {
        input_tokens: Option<u64>,
        cached_tokens: Option<u64>,
        cache_write_tokens: Option<u64>,
        cache_write_1h_tokens: Option<u64>,
        output_tokens: Option<u64>,
        reasoning_tokens: Option<u64>,
    },
    Stop {
        reason: String,
        /// Extra stop information, such as Anthropic's `stop_details`.
        details: Option<Value>,
    },
    /// An error the provider sent inside the stream, verbatim.
    ProviderError(Value),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    pub text: String,
    /// Empty when the provider sent none or omitted it.
    pub thinking: String,
    pub native: Option<Value>,
    pub usage: Usage,
    pub stop_reason: Option<String>,
}

pub trait Adapter: Sync {
    /// Body keys this adapter owns, including fields it may omit such as `system`;
    /// a chat param may not override them.
    fn reserved_body_keys(&self) -> &'static [&'static str];

    /// Builds URL, adapter headers and body; auth headers are separate.
    fn build(&self, provider: &ProviderConfig, input: &BuildInput) -> BuiltRequest;

    /// The auth header or headers carrying `api_key`, sent last.
    fn auth_headers(&self, api_key: &str) -> Vec<(String, String)>;

    fn new_accumulator(&self) -> Accumulator;

    fn models_url(&self, provider: &ProviderConfig) -> String;

    fn parse_models(&self, json: &Value) -> Vec<String>;
}

/// One variant per provider type and [`adapter_for`] returns the matching adapter.
#[derive(Debug)]
pub enum Accumulator {
    Anthropic(anthropic::AnthropicAccumulator),
    OpenAi(openai::OpenAiAccumulator),
    Gemini(gemini::GeminiAccumulator),
}

impl Accumulator {
    pub fn on_sse(&mut self, event: &SseEvent) -> Vec<StreamEvent> {
        match self {
            Accumulator::Anthropic(accumulator) => accumulator.on_sse(event),
            Accumulator::OpenAi(accumulator) => accumulator.on_sse(event),
            Accumulator::Gemini(accumulator) => accumulator.on_sse(event),
        }
    }

    pub fn finish(self) -> Finished {
        match self {
            Accumulator::Anthropic(accumulator) => accumulator.finish(),
            Accumulator::OpenAi(accumulator) => accumulator.finish(),
            Accumulator::Gemini(accumulator) => accumulator.finish(),
        }
    }
}

/// One arm per type and no fallback, so adding a provider type without its adapter
/// is a compile error rather than a request sent through the wrong API.
pub fn adapter_for(provider_type: ProviderType) -> &'static dyn Adapter {
    match provider_type {
        ProviderType::Anthropic => &anthropic::AnthropicAdapter,
        ProviderType::OpenAi => &openai::OpenAiAdapter,
        ProviderType::Gemini => &gemini::GeminiAdapter,
    }
}

/// Joins with one slash; `base_url` has no query string, since joining one would
/// need a URL-aware join rather than string trimming.
pub(crate) fn join_url(base_url: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base_url.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::anthropic::AnthropicAdapter;
    use super::gemini::GeminiAdapter;
    use super::openai::OpenAiAdapter;
    use super::{Adapter, StreamEvent, adapter_for, join_url};
    use crate::config::ProviderType;
    use crate::sse::SseEvent;

    fn frame(event: &str, data: Value) -> SseEvent {
        SseEvent {
            event: Some(event.to_string()),
            data: data.to_string(),
            id: None,
        }
    }

    #[test]
    fn a_url_join_keeps_exactly_one_slash() {
        assert_eq!(
            join_url("https://api.anthropic.com", "v1/messages"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            join_url("https://api.anthropic.com/", "/v1/messages"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            join_url("http://localhost:11434/v1", "chat/completions"),
            "http://localhost:11434/v1/chat/completions"
        );
    }

    #[test]
    fn the_accumulator_delegates_to_the_anthropic_accumulator() {
        let mut accumulator = AnthropicAdapter.new_accumulator();
        let start = frame(
            "content_block_start",
            json!({
                "type": "content_block_start",
                "index": 0,
                "content_block": {"type": "text", "text": ""},
            }),
        );
        assert!(accumulator.on_sse(&start).is_empty());

        let delta = frame(
            "content_block_delta",
            json!({
                "type": "content_block_delta",
                "index": 0,
                "delta": {"type": "text_delta", "text": "hi"},
            }),
        );
        assert_eq!(
            accumulator.on_sse(&delta),
            vec![StreamEvent::TextDelta("hi".to_string())]
        );

        let finished = accumulator.finish();
        assert_eq!(finished.text, "hi");
        assert_eq!(
            finished.native,
            Some(json!([{"type": "text", "text": "hi"}]))
        );
    }

    #[test]
    fn the_accumulator_delegates_to_the_openai_accumulator() {
        let mut accumulator = OpenAiAdapter.new_accumulator();
        let delta = SseEvent {
            event: None,
            data: json!({
                "choices": [{"index": 0, "delta": {"content": "hi"}, "finish_reason": null}],
            })
            .to_string(),
            id: None,
        };
        assert_eq!(
            accumulator.on_sse(&delta),
            vec![StreamEvent::TextDelta("hi".to_string())]
        );

        let finished = accumulator.finish();
        assert_eq!(finished.text, "hi");
        assert_eq!(finished.native, None);
    }

    #[test]
    fn the_accumulator_delegates_to_the_gemini_accumulator() {
        let mut accumulator = GeminiAdapter.new_accumulator();
        let delta = frame(
            "message",
            json!({"candidates": [{"content": {"parts": [{"text": "hi"}]}}]}),
        );
        assert_eq!(
            accumulator.on_sse(&delta),
            vec![StreamEvent::TextDelta("hi".to_string())]
        );

        let finished = accumulator.finish();
        assert_eq!(finished.text, "hi");
        assert_eq!(finished.native, Some(json!([{"text": "hi"}])));
    }

    #[test]
    fn adapter_for_returns_the_matching_adapter_for_every_provider_type() {
        // Each adapter has its own reserved keys, so the distinct sets prove
        // the mapping without needing to compare trait objects.
        assert_eq!(
            adapter_for(ProviderType::Anthropic).reserved_body_keys(),
            &["model", "messages", "system", "stream"]
        );
        assert_eq!(
            adapter_for(ProviderType::OpenAi).reserved_body_keys(),
            &["model", "messages", "stream"]
        );
        assert_eq!(
            adapter_for(ProviderType::Gemini).reserved_body_keys(),
            &["contents", "systemInstruction"]
        );
    }
}
