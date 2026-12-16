//! Tests for the Google Gemini API adapter.

use std::path::Path;

use serde_json::{Value, json};

use super::{GeminiAccumulator, GeminiAdapter};
use crate::config::{Config, ProviderConfig};
use crate::providers::test_support::{events_in, text_turn};
use crate::providers::{
    Adapter, BuildInput, BuiltRequest, Finished, Part, Role, StreamEvent, Turn, Usage,
};
use crate::sse::SseEvent;

const TEXT_STREAM: &str = include_str!("../../../tests/fixtures/sse/gemini_text.txt");

fn gemini_provider() -> ProviderConfig {
    let config = Config::with_defaults(Path::new("/config/open-prompts"));
    match config.providers.get("gemini") {
        Some(provider) => provider.clone(),
        None => panic!("the built-in gemini provider is missing"),
    }
}

fn build(input: &BuildInput) -> BuiltRequest {
    GeminiAdapter.build(&gemini_provider(), input)
}

fn run(fixture: &str) -> (Vec<StreamEvent>, Finished) {
    let mut accumulator = GeminiAccumulator::default();
    let mut streamed = Vec::new();
    for event in events_in(fixture) {
        streamed.extend(accumulator.on_sse(&event));
    }
    (streamed, accumulator.finish())
}

#[test]
fn an_image_and_text_turn_becomes_inline_data_then_text() {
    let sha256 = "ab".repeat(32);
    let input = BuildInput {
        model: "gemini-3.8-flash".to_string(),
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

    assert_eq!(
        request.url,
        "https://generativelanguage.googleapis.com/v1beta/models/\
         gemini-3.8-flash:streamGenerateContent?alt=sse"
    );
    assert!(request.headers.is_empty());
    assert_eq!(
        request.body,
        json!({
            "systemInstruction": {"parts": [{"text": "You are terse."}]},
            "contents": [{
                "role": "user",
                "parts": [
                    {
                        "inlineData": {
                            "mimeType": "image/png",
                            "data": format!("$attachment:{sha256}"),
                        },
                    },
                    {"text": "What is in this image?"},
                ],
            }],
        })
    );
}

#[test]
fn the_system_instruction_is_omitted_when_there_is_no_prompt() {
    let input = BuildInput {
        model: "gemini-3.8-flash".to_string(),
        system: None,
        turns: vec![text_turn(Role::User, "hi")],
    };

    let body = build(&input).body;

    assert!(body.get("systemInstruction").is_none());
}

#[test]
fn native_assistant_parts_are_replayed_verbatim() {
    let native = json!([
        {"text": "Weigh the options.", "thoughtSignature": "sig"},
        {"text": "Use the second one."}
    ]);
    let input = BuildInput {
        model: "gemini-3.8-flash".to_string(),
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
        body.pointer("/contents/1"),
        Some(&json!({"role": "model", "parts": native}))
    );
}

#[test]
fn native_on_a_user_turn_is_ignored() {
    let sha256 = "ef".repeat(32);
    let input = BuildInput {
        model: "gemini-3.8-flash".to_string(),
        system: None,
        turns: vec![Turn {
            role: Role::User,
            parts: vec![Part::Text("hi".to_string())],
            // A caller must never be able to replay user-native content, so the
            // adapter builds a user turn from its parts instead.
            native: Some(json!([{
                "inlineData": {
                    "mimeType": "image/png",
                    "data": format!("$attachment:{sha256}"),
                },
            }])),
        }],
    };

    let body = build(&input).body;

    assert_eq!(
        body.get("contents"),
        Some(&json!([{
            "role": "user",
            "parts": [{"text": "hi"}],
        }]))
    );
    assert!(!body.to_string().contains("$attachment:"));
}

#[test]
fn an_assistant_turn_without_native_is_sent_as_text() {
    let input = BuildInput {
        model: "gemini-3.8-flash".to_string(),
        system: None,
        turns: vec![text_turn(Role::Assistant, "Earlier reply")],
    };

    let body = build(&input).body;

    assert_eq!(
        body.get("contents"),
        Some(&json!([{
            "role": "model",
            "parts": [{"text": "Earlier reply"}],
        }]))
    );
}

#[test]
fn an_image_only_turn_has_no_empty_text_part() {
    let sha256 = "cd".repeat(32);
    let input = BuildInput {
        model: "gemini-3.8-flash".to_string(),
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
        body.pointer("/contents/0/parts/0/inlineData/mimeType")
            .and_then(Value::as_str),
        Some("image/jpeg")
    );
    assert_eq!(body.pointer("/contents/0/parts/1"), None);
}

#[test]
fn the_stream_url_keeps_one_slash_and_the_model_in_the_path() {
    let mut provider = gemini_provider();
    provider.base_url = "https://proxy.example/gemini/".to_string();
    let input = BuildInput {
        model: "gemini-4-argon".to_string(),
        system: None,
        turns: vec![text_turn(Role::User, "hi")],
    };

    let request = GeminiAdapter.build(&provider, &input);

    assert_eq!(
        request.url,
        "https://proxy.example/gemini/v1beta/models/\
         gemini-4-argon:streamGenerateContent?alt=sse"
    );
}

#[test]
fn a_text_stream_merges_parts_and_keeps_the_signature() {
    let (events, finished) = run(TEXT_STREAM);

    assert_eq!(
        events,
        vec![
            StreamEvent::TextDelta("Hel".to_string()),
            StreamEvent::TextDelta("lo".to_string()),
            StreamEvent::Usage {
                input_tokens: Some(25),
                cached_tokens: Some(10),
                cache_write_tokens: None,
                cache_write_1h_tokens: None,
                output_tokens: Some(12),
                reasoning_tokens: Some(5),
            },
            StreamEvent::Stop {
                reason: "STOP".to_string(),
                details: None,
            },
        ]
    );
    assert_eq!(finished.text, "Hello");
    assert_eq!(finished.thinking, "");
    assert_eq!(
        finished.usage,
        Usage {
            input_tokens: Some(25),
            cached_tokens: Some(10),
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens: Some(12),
            reasoning_tokens: Some(5),
        }
    );
    assert_eq!(finished.stop_reason.as_deref(), Some("STOP"));
    assert_eq!(
        finished.native,
        Some(json!([{"text": "Hello", "thoughtSignature": "CqExampleSig"}]))
    );
}

#[test]
fn thought_parts_become_thinking_and_stay_in_native() {
    let stream = concat!(
        "data: {\"candidates\":[{\"content\":{\"parts\":[",
        "{\"text\":\"Think\",\"thought\":true}]}}]}\n",
        "\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[",
        "{\"text\":\"ing...\",\"thought\":true,\"thoughtSignature\":\"sig\"},",
        "{\"text\":\"Done\"}]}}]}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert_eq!(
        events,
        vec![
            StreamEvent::ThinkingDelta("Think".to_string()),
            StreamEvent::ThinkingDelta("ing...".to_string()),
            StreamEvent::TextDelta("Done".to_string()),
        ]
    );
    assert_eq!(finished.thinking, "Thinking...");
    assert_eq!(finished.text, "Done");
    assert_eq!(
        finished.native,
        Some(json!([
            {"text": "Thinking...", "thought": true, "thoughtSignature": "sig"},
            {"text": "Done"},
        ]))
    );
}

#[test]
fn text_after_a_signature_starts_a_new_part() {
    let stream = concat!(
        "data: {\"candidates\":[{\"content\":{\"parts\":[",
        "{\"text\":\"A\",\"thoughtSignature\":\"sig\"}]}}]}\n",
        "\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"B\"}]}}]}\n",
        "\n",
    );

    let (_, finished) = run(stream);

    assert_eq!(finished.text, "AB");
    assert_eq!(
        finished.native,
        Some(json!([
            {"text": "A", "thoughtSignature": "sig"},
            {"text": "B"},
        ]))
    );
}

#[test]
fn a_text_part_with_an_unknown_key_is_not_merged() {
    let stream = concat!(
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"A\"}]}}]}\n",
        "\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[",
        "{\"text\":\"B\",\"partMetadata\":{\"name\":\"x\"}}]}}]}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert_eq!(
        events,
        vec![
            StreamEvent::TextDelta("A".to_string()),
            StreamEvent::TextDelta("B".to_string()),
        ]
    );
    assert_eq!(
        finished.native,
        Some(json!([
            {"text": "A"},
            {"text": "B", "partMetadata": {"name": "x"}},
        ]))
    );
}

#[test]
fn a_part_with_unknown_keys_is_kept_whole() {
    let stream = concat!(
        "data: {\"candidates\":[{\"content\":{\"parts\":[",
        "{\"functionCall\":{\"name\":\"lookup\",\"args\":{\"q\":\"x\"}}},",
        "{\"text\":\"Done\"}]}}]}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert_eq!(events, vec![StreamEvent::TextDelta("Done".to_string())]);
    assert_eq!(
        finished.native,
        Some(json!([
            {"functionCall": {"name": "lookup", "args": {"q": "x"}}},
            {"text": "Done"},
        ]))
    );
}

#[test]
fn a_blocked_prompt_reports_the_provider_feedback() {
    let feedback = json!({
        "blockReason": "SAFETY",
        "safetyRatings": [
            {"category": "HARM_CATEGORY_HARASSMENT", "probability": "HIGH"},
        ],
    });
    let stream = format!("data: {}\n\n", json!({"promptFeedback": feedback}));

    let (events, finished) = run(&stream);

    assert_eq!(events, vec![StreamEvent::ProviderError(feedback)]);
    assert_eq!(finished.native, None);
    assert_eq!(finished.stop_reason, None);
}

#[test]
fn an_error_frame_is_returned_verbatim() {
    let error = json!({"code": 400, "message": "bad request", "status": "INVALID_ARGUMENT"});
    let stream = format!("data: {}\n\n", json!({"error": error}));

    let (events, _) = run(&stream);

    assert_eq!(events, vec![StreamEvent::ProviderError(error)]);
}

#[test]
fn the_first_finish_reason_is_reported_once() {
    let stream = concat!(
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"a\"}]},",
        "\"finishReason\":\"STOP\"}]}\n",
        "\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"b\"}]},",
        "\"finishReason\":\"SAFETY\"}]}\n",
        "\n",
    );

    let (events, finished) = run(stream);

    assert_eq!(
        events,
        vec![
            StreamEvent::TextDelta("a".to_string()),
            StreamEvent::Stop {
                reason: "STOP".to_string(),
                details: None,
            },
            StreamEvent::TextDelta("b".to_string()),
        ]
    );
    assert_eq!(finished.stop_reason.as_deref(), Some("STOP"));
}

#[test]
fn an_unchanged_usage_count_is_not_reported_twice() {
    let usage = json!({"promptTokenCount": 10, "candidatesTokenCount": 2});
    let stream = format!(
        "data: {}\n\ndata: {}\n\n",
        json!({"usageMetadata": usage}),
        json!({"usageMetadata": usage}),
    );

    let (events, finished) = run(&stream);

    assert_eq!(
        events,
        vec![StreamEvent::Usage {
            input_tokens: Some(10),
            cached_tokens: None,
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens: Some(2),
            reasoning_tokens: None,
        }]
    );
    assert_eq!(
        finished.usage,
        Usage {
            input_tokens: Some(10),
            cached_tokens: None,
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens: Some(2),
            reasoning_tokens: None,
        }
    );
}

#[test]
fn usage_without_token_counts_is_not_reported() {
    let stream = "data: {\"usageMetadata\":{\"totalTokenCount\":37}}\n\n";

    let (events, finished) = run(stream);

    assert!(events.is_empty());
    assert_eq!(finished.usage, Usage::default());
}

#[test]
fn a_frame_that_is_not_json_is_ignored() {
    let mut accumulator = GeminiAccumulator::default();
    let event = SseEvent {
        event: None,
        data: "not json".to_string(),
        id: None,
    };

    assert!(accumulator.on_sse(&event).is_empty());
    assert_eq!(accumulator.finish().native, None);
}

#[test]
fn the_models_url_appends_the_documented_path() {
    let mut provider = gemini_provider();

    assert_eq!(
        GeminiAdapter.models_url(&provider),
        "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000"
    );

    provider.base_url = "https://proxy.example/gemini/".to_string();
    assert_eq!(
        GeminiAdapter.models_url(&provider),
        "https://proxy.example/gemini/v1beta/models?pageSize=1000"
    );
}

#[test]
fn parse_models_keeps_generate_content_models_and_strips_the_prefix() {
    let response = json!({
        "models": [
            {
                "name": "models/gemini-3.8-flash",
                "supportedGenerationMethods": ["generateContent", "countTokens"],
            },
            {
                "name": "models/text-embedding-004",
                "supportedGenerationMethods": ["embedContent"],
            },
            // A name without the prefix is left alone rather than mangled.
            {
                "name": "gemini-4-argon",
                "supportedGenerationMethods": ["generateContent"],
            },
            {"name": "models/no-methods"},
            {"supportedGenerationMethods": ["generateContent"]},
        ],
        "nextPageToken": "next",
    });

    assert_eq!(
        GeminiAdapter.parse_models(&response),
        vec!["gemini-3.8-flash".to_string(), "gemini-4-argon".to_string()]
    );
    assert!(
        GeminiAdapter
            .parse_models(&json!({"models": "nope"}))
            .is_empty()
    );
    assert!(GeminiAdapter.parse_models(&json!({})).is_empty());
}

#[test]
fn auth_headers_carry_the_key_in_x_goog_api_key() {
    assert_eq!(
        GeminiAdapter.auth_headers("test-key"),
        vec![("x-goog-api-key".to_string(), "test-key".to_string())]
    );
}

#[test]
fn the_app_owns_the_gemini_body_keys() {
    assert_eq!(
        GeminiAdapter.reserved_body_keys(),
        &["contents", "systemInstruction"]
    );
}
