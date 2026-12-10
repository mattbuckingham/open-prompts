//! Provider adapters and the neutral request/response types they share.
//!
//! Providers are pure: they build URL, headers and body and translate SSE
//! events. They must not perform I/O, read config files or depend on the UI.

pub mod anthropic;
pub mod gemini;
pub mod openai;

#[cfg(test)]
mod test_support;

use serde_json::Value;

use crate::config::{ProviderConfig, ProviderType};
use crate::sse::SseEvent;

/// Who wrote a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The person using the app.
    User,
    /// The model's reply.
    Assistant,
}

/// One piece of a message, in provider-neutral form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// Visible text.
    Text(String),
    /// An image, named by its stored SHA-256 and media type.
    Image {
        /// Lowercase hex SHA-256 of the stored bytes.
        sha256: String,
        /// Media type of the stored bytes, e.g. `image/png`. The attachment
        /// importer only stores types the providers accept.
        mime: String,
    },
}

/// One message to send.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// Who wrote it.
    pub role: Role,
    /// Its text and images.
    pub parts: Vec<Part>,
    /// Provider-native content to replay verbatim. The engine sets this only
    /// for an assistant turn from the same provider and model that the user has
    /// not edited; adapters ignore it on a user turn.
    pub native: Option<Value>,
}

/// The neutral data an adapter turns into a request.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildInput {
    /// Model ID exactly as the user chose it.
    pub model: String,
    /// System prompt text; `None` omits the provider's system field.
    pub system: Option<String>,
    /// Messages in order, oldest first.
    pub turns: Vec<Turn>,
}

/// A provider request without authentication.
#[derive(Debug, Clone, PartialEq)]
pub struct BuiltRequest {
    /// Full URL, including any model or `alt=sse` query part.
    pub url: String,
    /// Headers this adapter itself adds. The engine wraps them with the common,
    /// provider, chat and auth headers in the order the preview shows.
    pub headers: Vec<(String, String)>,
    /// JSON body with attachment placeholders still in place.
    pub body: Value,
}

/// Token usage as reported by the provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    /// Prompt or input tokens, when reported.
    pub input_tokens: Option<u64>,
    /// Reply or output tokens, when reported.
    pub output_tokens: Option<u64>,
}

/// What an accumulator reports while a response streams.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    /// A piece of visible reply text.
    TextDelta(String),
    /// A piece of thinking or reasoning text.
    ThinkingDelta(String),
    /// Token counts reported so far.
    Usage {
        /// Prompt or input tokens, when reported.
        input_tokens: Option<u64>,
        /// Reply or output tokens, when reported.
        output_tokens: Option<u64>,
    },
    /// The provider stopped generating, with its own reason and details.
    Stop {
        /// The provider's stop reason, verbatim.
        reason: String,
        /// Extra stop information, such as Anthropic's `stop_details`.
        details: Option<Value>,
    },
    /// An error the provider sent inside the stream, verbatim.
    ProviderError(Value),
}

/// Everything one response produced after its stream ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    /// Visible reply text.
    pub text: String,
    /// Thinking text, empty when the provider sent none or omitted it.
    pub thinking: String,
    /// Provider-native content to store and replay later.
    pub native: Option<Value>,
    /// Token usage reported during or at the end of the stream.
    pub usage: Usage,
    /// The provider's stop reason, if it sent one.
    pub stop_reason: Option<String>,
}

/// One provider dialect: request shape, auth and response parsing.
pub trait Adapter: Sync {
    /// Body keys this adapter owns; a chat param may not override them. The set
    /// includes fields the adapter may omit, such as a system prompt no chat
    /// has set, as well as fields it always writes.
    fn reserved_body_keys(&self) -> &'static [&'static str];

    /// Build the URL, adapter headers and body. Auth headers are separate.
    fn build(&self, provider: &ProviderConfig, input: &BuildInput) -> BuiltRequest;

    /// The auth header or headers carrying `api_key`, sent last.
    fn auth_headers(&self, api_key: &str) -> Vec<(String, String)>;

    /// A fresh accumulator for one response stream.
    fn new_accumulator(&self) -> Accumulator;

    /// The provider's models endpoint.
    fn models_url(&self, provider: &ProviderConfig) -> String;

    /// Model IDs from one models response page.
    fn parse_models(&self, json: &Value) -> Vec<String>;
}

/// Collects one response stream into events and a [`Finished`] value.
///
/// There is one variant per provider type, and [`adapter_for`] returns the
/// adapter that produces it.
#[derive(Debug)]
pub enum Accumulator {
    /// Anthropic Messages API.
    Anthropic(anthropic::AnthropicAccumulator),
    /// OpenAI Chat Completions and compatible servers.
    OpenAi(openai::OpenAiAccumulator),
    /// Google Gemini API.
    Gemini(gemini::GeminiAccumulator),
}

impl Accumulator {
    /// Feed one complete SSE frame and return what it produced.
    pub fn on_sse(&mut self, event: &SseEvent) -> Vec<StreamEvent> {
        match self {
            Accumulator::Anthropic(accumulator) => accumulator.on_sse(event),
            Accumulator::OpenAi(accumulator) => accumulator.on_sse(event),
            Accumulator::Gemini(accumulator) => accumulator.on_sse(event),
        }
    }

    /// Finish the stream and return everything accumulated.
    pub fn finish(self) -> Finished {
        match self {
            Accumulator::Anthropic(accumulator) => accumulator.finish(),
            Accumulator::OpenAi(accumulator) => accumulator.finish(),
            Accumulator::Gemini(accumulator) => accumulator.finish(),
        }
    }
}

/// The adapter for a provider type.
///
/// One arm per type and no fallback, so adding a provider type without its
/// adapter is a compile error rather than a request sent through the wrong
/// API.
pub fn adapter_for(provider_type: ProviderType) -> &'static dyn Adapter {
    match provider_type {
        ProviderType::Anthropic => &anthropic::AnthropicAdapter,
        ProviderType::OpenAi => &openai::OpenAiAdapter,
        ProviderType::Gemini => &gemini::GeminiAdapter,
    }
}

/// Join a base URL and a path with exactly one slash between them.
///
/// `base_url` is a provider endpoint without a query string; joining one would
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
