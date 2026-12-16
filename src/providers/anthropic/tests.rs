//! Tests for the Anthropic Messages API adapter.

use std::path::Path;

use serde_json::{Value, json};

use super::{AnthropicAccumulator, AnthropicAdapter};
use crate::config::{Config, ProviderConfig};
use crate::providers::test_support::{events_in, text_turn};
use crate::providers::{
    Adapter, BuildInput, BuiltRequest, Finished, Part, Role, StreamEvent, Turn, Usage,
};
use crate::sse::SseEvent;

const TEXT_STREAM: &str = include_str!("../../../tests/fixtures/sse/anthropic_text.txt");
const THINKING_STREAM: &str = include_str!("../../../tests/fixtures/sse/anthropic_thinking.txt");
const ERROR_STREAM: &str = include_str!("../../../tests/fixtures/sse/anthropic_error.txt");

fn anthropic_provider() -> ProviderConfig {
    let config = Config::with_defaults(Path::new("/config/open-prompts"));
    match config.providers.get("anthropic") {
        Some(provider) => provider.clone(),
        None => panic!("the built-in anthropic provider is missing"),
    }
}

fn build(input: &BuildInput) -> BuiltRequest {
    AnthropicAdapter.build(&anthropic_provider(), input)
}

fn run(fixture: &str) -> (Vec<StreamEvent>, Finished) {
    let mut accumulator = AnthropicAccumulator::default();
    let mut streamed = Vec::new();
    for event in events_in(fixture) {
        streamed.extend(accumulator.on_sse(&event));
    }
    (streamed, accumulator.finish())
}

#[test]
fn an_image_and_text_turn_becomes_an_image_block_then_text() {
    let sha256 = "ab".repeat(32);
    let input = BuildInput {
        model: "claude-opus-5-5".to_string(),
        system: Some("You are terse.".to_string()),
        turns: vec![Turn {
            role: Role::User,
            // Images come first even when the text part is stored first.
            parts: vec![
                Part::Text("What is in this image?".to_string()),
                Part::Image {
                    sha256: sha256.clone(),
                    mime: "image/png".to_string(),
                },
            ],
            native: None,
        }],
    };

    let request = build(&input);

    assert_eq!(request.url, "https://api.anthropic.com/v1/messages");
    assert!(request.headers.is_empty());
    assert_eq!(
        request.body,
        json!({
            "model": "claude-opus-5-5",
            "system": "You are terse.",
            "messages": [{
                "role": "user",
                "content": [
                    {
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": "image/png",
                            "data": format!("$attachment:{sha256}"),
                        },
                    },
                    {"type": "text", "text": "What is in this image?"},
                ],
            }],
            "stream": true,
        })
    );
}

#[test]
fn the_system_field_is_omitted_when_there_is_no_prompt() {
    let input = BuildInput {
        model: "claude-opus-5-5".to_string(),
        system: None,
        turns: vec![text_turn(Role::User, "hi")],
    };

    let body = build(&input).body;

    assert!(body.get("system").is_none());
}

#[test]
fn native_assistant_blocks_are_replayed_verbatim() {
    let native = json!([
        {"type": "thinking", "thinking": "Weigh the options.", "signature": "sig"},
        {"type": "text", "text": "Use the second one."}
    ]);
    let input = BuildInput {
        model: "claude-opus-5-5".to_string(),
        system: None,
        turns: vec![
            text_turn(Role::User, "Which one?"),
            Turn {
                role: Role::Assistant,
                parts: Vec::new(),
                native: Some(native.clone()),
            },
            text_turn(Role::User, "Why?"),
        ],
    };

    let body = build(&input).body;

    assert_eq!(
        body.get("messages")
            .and_then(Value::as_array)
            .and_then(|messages| messages.get(1)),
        Some(&json!({"role": "assistant", "content": native}))
    );
}

#[test]
fn native_on_a_user_turn_is_ignored() {
    let sha256 = "ef".repeat(32);
    let input = BuildInput {
        model: "claude-opus-5-5".to_string(),
        system: None,
        turns: vec![Turn {
            role: Role::User,
            parts: vec![Part::Text("hi".to_string())],
            // A caller must never be able to replay user-native content, so the
            // adapter builds a user turn from its parts instead.
            native: Some(json!([{
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": "image/png",
                    "data": format!("$attachment:{sha256}"),
                },
            }])),
        }],
    };

    let body = build(&input).body;

    assert_eq!(
        body.get("messages"),
        Some(&json!([{
            "role": "user",
            "content": [{"type": "text", "text": "hi"}],
        }]))
    );
    assert!(!body.to_string().contains("$attachment:"));
}

#[test]
fn an_assistant_turn_without_native_is_sent_as_text() {
    let input = BuildInput {
        model: "claude-opus-5-5".to_string(),
        system: None,
        turns: vec![text_turn(Role::Assistant, "Earlier reply")],
    };

    let body = build(&input).body;

    assert_eq!(
        body.get("messages"),
        Some(&json!([{
            "role": "assistant",
            "content": [{"type": "text", "text": "Earlier reply"}],
        }]))
    );
}

#[test]
fn an_image_only_turn_has_no_empty_text_block() {
    let sha256 = "cd".repeat(32);
    let input = BuildInput {
        model: "claude-opus-5-5".to_string(),
        system: None,
        turns: vec![Turn {
            role: Role::User,
            parts: vec![
                Part::Image {
                    sha256,
                    mime: "image/jpeg".to_string(),
                },
                Part::Text(String::new()),
            ],
            native: None,
        }],
    };

    let body = build(&input).body;

    assert_eq!(
        body.pointer("/messages/0/content/0/type")
            .and_then(Value::as_str),
        Some("image")
    );
    assert_eq!(body.pointer("/messages/0/content/1"), None);
}

#[test]
fn a_text_stream_sets_text_native_usage_and_stop_reason() {
    let (events, finished) = run(TEXT_STREAM);

    assert_eq!(
        events,
        vec![
            StreamEvent::TextDelta("Hello".to_string()),
            StreamEvent::TextDelta(", world".to_string()),
            StreamEvent::Usage {
                input_tokens: Some(25),
                cached_tokens: Some(10),
                cache_write_tokens: Some(3),
                cache_write_1h_tokens: Some(2),
                output_tokens: Some(12),
                reasoning_tokens: None,
            },
            StreamEvent::Stop {
                reason: "end_turn".to_string(),
                details: None,
            },
        ]
    );
    assert_eq!(finished.text, "Hello, world");
    assert_eq!(finished.thinking, "");
    assert_eq!(
        finished.usage,
        Usage {
            input_tokens: Some(25),
            cached_tokens: Some(10),
            cache_write_tokens: Some(3),
            cache_write_1h_tokens: Some(2),
            output_tokens: Some(12),
            reasoning_tokens: None,
        }
    );
    assert_eq!(finished.stop_reason.as_deref(), Some("end_turn"));
    assert_eq!(
        finished.native,
        Some(json!([{"type": "text", "text": "Hello, world"}]))
    );
}

#[test]
fn a_thinking_stream_keeps_the_block_and_its_signature() {
    let (events, finished) = run(THINKING_STREAM);

    assert_eq!(
        events,
        vec![
            StreamEvent::ThinkingDelta("Let me ".to_string()),
            StreamEvent::ThinkingDelta("think.".to_string()),
            StreamEvent::TextDelta("The answer is 4.".to_string()),
            StreamEvent::Usage {
                input_tokens: Some(30),
                cached_tokens: Some(6),
                cache_write_tokens: Some(4),
                cache_write_1h_tokens: None,
                output_tokens: Some(20),
                reasoning_tokens: None,
            },
            StreamEvent::Stop {
                reason: "end_turn".to_string(),
                details: None,
            },
        ]
    );
    assert_eq!(finished.thinking, "Let me think.");
    assert_eq!(finished.text, "The answer is 4.");
    assert_eq!(
        finished.native,
        Some(json!([
            {"type": "thinking", "thinking": "Let me think.", "signature": "EqQBsig"},
            {"type": "text", "text": "The answer is 4."},
        ]))
    );
}

#[test]
fn an_unknown_block_type_is_kept_as_its_start_object() {
    let stream = concat!(
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,",
        "\"content_block\":{\"type\":\"redacted_thinking\",\"data\":\"opaque\"}}\n",
        "\n",
        "event: content_block_stop\n",
        "data: {\"type\":\"content_block_stop\",\"index\":0}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert!(events.is_empty());
    assert_eq!(
        finished.native,
        Some(json!([{"type": "redacted_thinking", "data": "opaque"}]))
    );
}

#[test]
fn a_signature_delta_creates_the_field_when_the_start_omits_it() {
    let stream = concat!(
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,",
        "\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n",
        "\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,",
        "\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig\"}}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert!(events.is_empty());
    assert_eq!(
        finished.native,
        Some(json!([{"type": "thinking", "thinking": "", "signature": "sig"}]))
    );
}

#[test]
fn a_signature_delta_appends_to_a_non_empty_start_value() {
    let stream = concat!(
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,",
        "\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\",",
        "\"signature\":\"prefix-\"}}\n",
        "\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,",
        "\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig\"}}\n",
        "\n",
    );

    let (_, finished) = run(stream);

    assert_eq!(
        finished.native,
        Some(json!([{
            "type": "thinking",
            "thinking": "",
            "signature": "prefix-sig",
        }]))
    );
}

#[test]
fn usage_without_token_counts_is_not_reported() {
    let stream = concat!(
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{},\"usage\":{}}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert!(events.is_empty());
    assert_eq!(finished.usage, Usage::default());
}

#[test]
fn a_repeated_stop_reason_is_reported_once() {
    let stream = concat!(
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{",
        "\"stop_reason\":\"refusal\",\"stop_details\":{\"type\":\"refusal\"}}}\n",
        "\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{",
        "\"stop_reason\":\"refusal\",\"stop_details\":{\"type\":\"other\"}}}\n",
        "\n",
    );

    let (events, _) = run(stream);

    assert_eq!(
        events,
        vec![StreamEvent::Stop {
            reason: "refusal".to_string(),
            details: Some(json!({"type": "refusal"})),
        }]
    );
}

#[test]
fn the_json_type_decides_when_the_sse_event_name_disagrees() {
    let stream = concat!(
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,",
        "\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n",
        "\n",
        "event: ping\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,",
        "\"delta\":{\"type\":\"text_delta\",\"text\":\"hi\"}}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert_eq!(events, vec![StreamEvent::TextDelta("hi".to_string())]);
    assert_eq!(finished.text, "hi");
}

#[test]
fn a_delta_without_a_block_start_is_ignored() {
    let stream = concat!(
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,",
        "\"delta\":{\"type\":\"text_delta\",\"text\":\"hi\"}}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert!(events.is_empty());
    assert_eq!(finished.text, "");
    assert_eq!(finished.native, None);
}

#[test]
fn a_repeated_block_start_keeps_the_text_already_streamed() {
    let stream = concat!(
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,",
        "\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n",
        "\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,",
        "\"delta\":{\"type\":\"text_delta\",\"text\":\"hi\"}}\n",
        "\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,",
        "\"content_block\":{\"type\":\"text\",\"text\":\"ignored\",",
        "\"id\":\"block_1\"}}\n",
        "\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,",
        "\"delta\":{\"type\":\"text_delta\",\"text\":\"!\"}}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert_eq!(
        events,
        vec![
            StreamEvent::TextDelta("hi".to_string()),
            StreamEvent::TextDelta("!".to_string()),
        ]
    );
    assert_eq!(finished.text, "hi!");
    assert_eq!(
        finished.native,
        Some(json!([{"type": "text", "text": "hi!"}]))
    );
}

#[test]
fn stop_details_without_a_reason_is_ignored() {
    let stream = concat!(
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",",
        "\"delta\":{\"stop_details\":{\"type\":\"refusal\"}}}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert!(events.is_empty());
    assert_eq!(finished.stop_reason, None);
}

#[test]
fn an_error_event_is_returned_verbatim() {
    let (events, finished) = run(ERROR_STREAM);

    assert_eq!(
        events,
        vec![StreamEvent::ProviderError(json!({
            "type": "error",
            "error": {"type": "overloaded_error", "message": "Overloaded"},
        }))]
    );
    assert_eq!(finished.text, "");
    assert_eq!(finished.usage, Usage::default());
    assert_eq!(finished.native, None);
    assert_eq!(finished.stop_reason, None);
}

#[test]
fn a_frame_that_is_not_json_is_ignored() {
    let mut accumulator = AnthropicAccumulator::default();
    let event = SseEvent {
        event: Some("message".to_string()),
        data: "not json".to_string(),
        id: None,
    };

    assert!(accumulator.on_sse(&event).is_empty());
    assert_eq!(accumulator.finish().native, None);
}

#[test]
fn the_models_url_appends_the_documented_path() {
    let mut provider = anthropic_provider();

    assert_eq!(
        AnthropicAdapter.models_url(&provider),
        "https://api.anthropic.com/v1/models?limit=1000"
    );

    provider.base_url = "https://proxy.example/anthropic/".to_string();
    assert_eq!(
        AnthropicAdapter.models_url(&provider),
        "https://proxy.example/anthropic/v1/models?limit=1000"
    );
}

#[test]
fn parse_models_reads_ids_and_skips_malformed_entries() {
    let response = json!({
        "data": [
            {"id": "claude-opus-5-5"},
            {"id": 7},
            {},
            {"id": "claude-sonnet-5-5"},
        ],
        "has_more": false,
    });

    assert_eq!(
        AnthropicAdapter.parse_models(&response),
        vec![
            "claude-opus-5-5".to_string(),
            "claude-sonnet-5-5".to_string()
        ]
    );
    assert!(
        AnthropicAdapter
            .parse_models(&json!({"data": "nope"}))
            .is_empty()
    );
}

#[test]
fn auth_headers_carry_the_key_in_x_api_key() {
    assert_eq!(
        AnthropicAdapter.auth_headers("test-key"),
        vec![("x-api-key".to_string(), "test-key".to_string())]
    );
}

#[test]
fn the_app_owns_the_anthropic_body_keys() {
    assert_eq!(
        AnthropicAdapter.reserved_body_keys(),
        &["model", "messages", "system", "stream"]
    );
}

#[test]
fn cache_creation_total_without_a_breakdown_counts_as_five_minute_writes() {
    let stream = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10,",
        "\"cache_read_input_tokens\":3,\"cache_creation_input_tokens\":4}}}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},",
        "\"usage\":{\"input_tokens\":8,\"cache_read_input_tokens\":4,",
        "\"cache_creation_input_tokens\":3,\"output_tokens\":5}}\n\n",
    );

    let (_, finished) = run(stream);

    assert_eq!(
        finished.usage,
        Usage {
            input_tokens: Some(15),
            cached_tokens: Some(4),
            cache_write_tokens: Some(3),
            cache_write_1h_tokens: None,
            output_tokens: Some(5),
            reasoning_tokens: None,
        }
    );
}
