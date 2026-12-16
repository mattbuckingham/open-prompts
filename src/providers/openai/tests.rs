//! Tests for the OpenAI-compatible Chat Completions adapter.

use std::path::Path;

use serde_json::json;

use super::{OpenAiAccumulator, OpenAiAdapter};
use crate::config::{Config, ProviderConfig};
use crate::providers::test_support::{events_in, text_turn};
use crate::providers::{
    Adapter, BuildInput, BuiltRequest, Finished, Part, Role, StreamEvent, Turn, Usage,
};
use crate::sse::SseEvent;

const TEXT_STREAM: &str = include_str!("../../../tests/fixtures/sse/openai_text.txt");
const USAGE_STREAM: &str = include_str!("../../../tests/fixtures/sse/openai_usage.txt");
const DEEPSEEK_STREAM: &str = include_str!("../../../tests/fixtures/sse/deepseek_reasoning.txt");

fn openai_provider() -> ProviderConfig {
    let config = Config::with_defaults(Path::new("/config/open-prompts"));
    match config.providers.get("openai") {
        Some(provider) => provider.clone(),
        None => panic!("the built-in openai provider is missing"),
    }
}

fn deepseek_provider() -> ProviderConfig {
    let config = Config::with_defaults(Path::new("/config/open-prompts"));
    match config.providers.get("deepseek") {
        Some(provider) => provider.clone(),
        None => panic!("the built-in deepseek provider is missing"),
    }
}

fn build(input: &BuildInput) -> BuiltRequest {
    OpenAiAdapter.build(&openai_provider(), input)
}

fn run(fixture: &str) -> (Vec<StreamEvent>, Finished) {
    let mut accumulator = OpenAiAccumulator::default();
    let mut streamed = Vec::new();
    for event in events_in(fixture) {
        streamed.extend(accumulator.on_sse(&event));
    }
    (streamed, accumulator.finish())
}

#[test]
fn a_text_turn_is_a_plain_string_message() {
    let input = BuildInput {
        model: "gpt-6.2-sol".to_string(),
        system: None,
        turns: vec![text_turn(Role::User, "hi")],
    };

    let request = build(&input);

    assert_eq!(request.url, "https://api.openai.com/v1/chat/completions");
    assert!(request.headers.is_empty());
    assert_eq!(
        request.body,
        json!({
            "model": "gpt-6.2-sol",
            "messages": [{"role": "user", "content": "hi"}],
            "stream": true,
        })
    );
}

#[test]
fn an_image_and_text_turn_is_text_then_a_data_url_image() {
    let sha256 = "ab".repeat(32);
    let input = BuildInput {
        model: "gpt-6.2-sol".to_string(),
        system: None,
        turns: vec![Turn {
            role: Role::User,
            // Text comes first in the content array even when the image part
            // is stored first.
            parts: vec![
                Part::Image {
                    sha256: sha256.clone(),
                    mime: "image/png".to_string(),
                },
                Part::Text("What is in this image?".to_string()),
            ],
            native: None,
        }],
    };

    let body = build(&input).body;

    assert_eq!(
        body.get("messages"),
        Some(&json!([{
            "role": "user",
            "content": [
                {"type": "text", "text": "What is in this image?"},
                {
                    "type": "image_url",
                    "image_url": {
                        "url": format!("data:image/png;base64,$attachment:{sha256}"),
                    },
                },
            ],
        }]))
    );
}

#[test]
fn an_image_only_turn_has_no_empty_text_part() {
    let sha256 = "cd".repeat(32);
    let input = BuildInput {
        model: "gpt-6.2-sol".to_string(),
        system: None,
        turns: vec![Turn {
            role: Role::User,
            parts: vec![
                Part::Image {
                    sha256: sha256.clone(),
                    mime: "image/jpeg".to_string(),
                },
                Part::Text(String::new()),
            ],
            native: None,
        }],
    };

    let body = build(&input).body;

    assert_eq!(
        body.pointer("/messages/0/content"),
        Some(&json!([{
            "type": "image_url",
            "image_url": {"url": format!("data:image/jpeg;base64,$attachment:{sha256}")},
        }]))
    );
}

#[test]
fn deepseek_image_turns_build_the_openai_data_url_part() {
    let sha256 = "ef".repeat(32);
    let input = BuildInput {
        model: "deepseek-flash".to_string(),
        system: None,
        turns: vec![Turn {
            role: Role::User,
            parts: vec![
                Part::Image {
                    sha256: sha256.clone(),
                    mime: "image/png".to_string(),
                },
                Part::Text("What is in this image?".to_string()),
            ],
            native: None,
        }],
    };

    let body = OpenAiAdapter.build(&deepseek_provider(), &input).body;

    assert_eq!(
        body.pointer("/messages/0/content"),
        Some(&json!([
            {"type": "text", "text": "What is in this image?"},
            {
                "type": "image_url",
                "image_url": {
                    "url": format!("data:image/png;base64,$attachment:{sha256}"),
                },
            },
        ]))
    );
}

#[test]
fn the_system_message_uses_the_configured_role() {
    let input = BuildInput {
        model: "gpt-6.2-sol".to_string(),
        system: Some("You are terse.".to_string()),
        turns: vec![text_turn(Role::User, "hi")],
    };

    let mut provider = openai_provider();
    let developer = OpenAiAdapter.build(&provider, &input);
    assert_eq!(
        developer.body.pointer("/messages/0"),
        Some(&json!({"role": "developer", "content": "You are terse."}))
    );

    provider.system_role = "system".to_string();
    let system = OpenAiAdapter.build(&provider, &input);
    assert_eq!(
        system.body.pointer("/messages/0"),
        Some(&json!({"role": "system", "content": "You are terse."}))
    );
}

#[test]
fn the_system_message_is_omitted_when_there_is_no_prompt() {
    let input = BuildInput {
        model: "gpt-6.2-sol".to_string(),
        system: None,
        turns: vec![text_turn(Role::User, "hi")],
    };

    let body = build(&input).body;

    assert_eq!(
        body.get("messages"),
        Some(&json!([{"role": "user", "content": "hi"}]))
    );
}

#[test]
fn native_content_is_never_replayed() {
    let input = BuildInput {
        model: "gpt-6.2-sol".to_string(),
        system: None,
        turns: vec![Turn {
            role: Role::Assistant,
            parts: vec![Part::Text("Earlier reply".to_string())],
            // This API type has no native blocks; the text is what gets sent.
            native: Some(json!({"role": "assistant", "content": "stale"})),
        }],
    };

    let body = build(&input).body;

    assert_eq!(
        body.get("messages"),
        Some(&json!([{"role": "assistant", "content": "Earlier reply"}]))
    );
}

#[test]
fn a_text_stream_sets_text_and_stop_reason() {
    let (events, finished) = run(TEXT_STREAM);

    assert_eq!(
        events,
        vec![
            StreamEvent::TextDelta("Hello".to_string()),
            StreamEvent::TextDelta(", world".to_string()),
            StreamEvent::Stop {
                reason: "stop".to_string(),
                details: None,
            },
        ]
    );
    assert_eq!(finished.text, "Hello, world");
    assert_eq!(finished.thinking, "");
    assert_eq!(finished.usage, Usage::default());
    assert_eq!(finished.stop_reason.as_deref(), Some("stop"));
    assert_eq!(finished.native, None);
}

#[test]
fn a_stream_with_reasoning_and_usage_keeps_both() {
    let (events, finished) = run(USAGE_STREAM);

    assert_eq!(
        events,
        vec![
            StreamEvent::ThinkingDelta("Let me ".to_string()),
            StreamEvent::ThinkingDelta("think.".to_string()),
            StreamEvent::TextDelta("The answer is 4.".to_string()),
            StreamEvent::Stop {
                reason: "length".to_string(),
                details: None,
            },
            StreamEvent::Usage {
                input_tokens: Some(25),
                cached_tokens: Some(8),
                cache_write_tokens: None,
                cache_write_1h_tokens: None,
                output_tokens: Some(12),
                reasoning_tokens: Some(5),
            },
        ]
    );
    assert_eq!(finished.text, "The answer is 4.");
    assert_eq!(finished.thinking, "Let me think.");
    assert_eq!(
        finished.usage,
        Usage {
            input_tokens: Some(25),
            cached_tokens: Some(8),
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens: Some(12),
            reasoning_tokens: Some(5),
        }
    );
    assert_eq!(finished.stop_reason.as_deref(), Some("length"));
    assert_eq!(finished.native, None);
}

#[test]
fn a_deepseek_stream_keeps_thinking_and_text_apart() {
    let (events, finished) = run(DEEPSEEK_STREAM);

    assert_eq!(
        events,
        vec![
            StreamEvent::ThinkingDelta("Let me think.".to_string()),
            StreamEvent::TextDelta("Hello".to_string()),
            StreamEvent::Stop {
                reason: "stop".to_string(),
                details: None,
            },
            StreamEvent::Usage {
                input_tokens: Some(25),
                cached_tokens: Some(4),
                cache_write_tokens: None,
                cache_write_1h_tokens: None,
                output_tokens: Some(40),
                reasoning_tokens: Some(28),
            },
        ]
    );
    assert_eq!(finished.text, "Hello");
    assert_eq!(finished.thinking, "Let me think.");
    assert_eq!(
        finished.usage,
        Usage {
            input_tokens: Some(25),
            cached_tokens: Some(4),
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens: Some(40),
            reasoning_tokens: Some(28),
        }
    );
    assert_eq!(finished.stop_reason.as_deref(), Some("stop"));
    assert_eq!(finished.native, None);
}

#[test]
fn the_short_reasoning_key_is_thinking_too() {
    let stream = concat!(
        "data: {\"choices\":[{\"index\":0,",
        "\"delta\":{\"reasoning\":\"Checking.\"},\"finish_reason\":null}]}\n",
        "\n",
        "data: {\"choices\":[{\"index\":0,",
        "\"delta\":{\"content\":\"Answer.\"},\"finish_reason\":null}]}\n",
        "\n",
        "data: [DONE]\n",
    );

    let (events, finished) = run(stream);

    assert_eq!(
        events,
        vec![
            StreamEvent::ThinkingDelta("Checking.".to_string()),
            StreamEvent::TextDelta("Answer.".to_string()),
        ]
    );
    assert_eq!(finished.thinking, "Checking.");
    assert_eq!(finished.text, "Answer.");
}

#[test]
fn done_is_not_an_event() {
    let mut accumulator = OpenAiAccumulator::default();
    let done = SseEvent {
        event: None,
        data: "[DONE]".to_string(),
        id: None,
    };

    assert!(accumulator.on_sse(&done).is_empty());
    assert_eq!(accumulator.finish().text, "");
}

#[test]
fn a_frame_that_is_not_json_is_ignored() {
    let mut accumulator = OpenAiAccumulator::default();
    let event = SseEvent {
        event: None,
        data: "not json".to_string(),
        id: None,
    };

    assert!(accumulator.on_sse(&event).is_empty());
    assert_eq!(accumulator.finish().text, "");
}

#[test]
fn empty_choices_and_empty_content_are_ignored() {
    let stream = concat!(
        "data: {\"choices\":[]}\n",
        "\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":null},",
        "\"finish_reason\":null}]}\n",
        "\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"\"},",
        "\"finish_reason\":null}]}\n",
        "\n",
        "data: [DONE]\n",
    );

    let (events, finished) = run(stream);

    assert!(events.is_empty());
    assert_eq!(finished.text, "");
}

#[test]
fn a_repeated_finish_reason_is_reported_once() {
    let stream = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n",
        "\n",
        "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n",
        "\n",
    );

    let (events, _) = run(stream);

    assert_eq!(
        events,
        vec![StreamEvent::Stop {
            reason: "stop".to_string(),
            details: None,
        }]
    );
}

#[test]
fn usage_without_token_counts_is_not_reported() {
    let stream = concat!("data: {\"choices\":[],\"usage\":{}}\n", "\n",);

    let (events, finished) = run(stream);

    assert!(events.is_empty());
    assert_eq!(finished.usage, Usage::default());
}

#[test]
fn the_models_url_appends_the_documented_path() {
    let mut provider = openai_provider();

    assert_eq!(
        OpenAiAdapter.models_url(&provider),
        "https://api.openai.com/v1/models"
    );

    provider.base_url = "http://localhost:11434/v1/".to_string();
    assert_eq!(
        OpenAiAdapter.models_url(&provider),
        "http://localhost:11434/v1/models"
    );
}

#[test]
fn parse_models_reads_ids_and_skips_malformed_entries() {
    let response = json!({
        "data": [
            {"id": "gpt-6.2-sol"},
            {"id": 7},
            {},
            {"id": "gpt-6.2-astra"},
        ],
    });

    assert_eq!(
        OpenAiAdapter.parse_models(&response),
        vec!["gpt-6.2-sol".to_string(), "gpt-6.2-astra".to_string()]
    );
    assert!(
        OpenAiAdapter
            .parse_models(&json!({"data": "nope"}))
            .is_empty()
    );
}

#[test]
fn auth_headers_carry_the_key_as_a_bearer_token() {
    assert_eq!(
        OpenAiAdapter.auth_headers("test-key"),
        vec![("authorization".to_string(), "Bearer test-key".to_string())]
    );
}

#[test]
fn the_app_owns_the_openai_body_keys() {
    assert_eq!(
        OpenAiAdapter.reserved_body_keys(),
        &["model", "messages", "stream"]
    );
}

#[test]
fn an_error_chunk_is_returned_as_a_provider_error() {
    let error = json!({"message": "bad things", "type": "server_error"});
    let mut accumulator = OpenAiAccumulator::default();
    let frame = SseEvent {
        event: None,
        data: json!({"error": error}).to_string(),
        id: None,
    };

    assert_eq!(
        accumulator.on_sse(&frame),
        vec![StreamEvent::ProviderError(error)]
    );
}
