//! Tests for request assembly and the streaming send path.

use std::collections::HashMap;
use std::error::Error;
use std::path::PathBuf;

use futures_util::stream;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{
    AppEvent, DraftImage, SendBlocked, SendOutcome, SendResult, UserDraft, assemble_request,
    read_chunks, send,
};
use crate::config::Config;
use crate::providers::StreamEvent;
use crate::storage::{Chat, ChatId, MessageStatus, NewMessage, Store};
use crate::test_support::{accumulator_for, chat_for, config_for, cut_stream_url, test_config};

fn append_assistant(
    store: &mut Store,
    chat_id: ChatId,
    text: &str,
    provider: &str,
    model: &str,
    native: Option<Value>,
    edited: bool,
) -> Result<(), Box<dyn Error>> {
    let mut message =
        NewMessage::assistant(text.to_string(), provider.to_string(), model.to_string());
    message.native = native;
    message.edited = edited;
    store.append_message(chat_id, &message, &[])?;
    Ok(())
}

async fn send_chat(
    config: &Config,
    store: &Store,
    chat: &Chat,
) -> Result<SendOutcome, Box<dyn Error>> {
    let wire = assemble_request(config, store, chat, None)?;
    let body = wire.body_for_sending(&HashMap::new())?;
    let (events, _receiver) = mpsc::unbounded_channel();
    Ok(send(
        &super::new_client()?,
        &wire,
        body,
        accumulator_for(config, &chat.provider),
        CancellationToken::new(),
        events,
        chat.id,
    )
    .await)
}

async fn sse_server(fixture: &'static str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(fixture.as_bytes(), "text/event-stream"),
        )
        .mount(&server)
        .await;
    server
}

#[test]
fn changing_the_prompt_file_changes_the_next_request() -> Result<(), Box<dyn Error>> {
    let directory = TempDir::new()?;
    let prompt_path = directory.path().join("prompt.md");
    std::fs::write(&prompt_path, "first prompt")?;

    let mut store = Store::open_in_memory()?;
    let mut chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    chat.prompt_path = Some(prompt_path.clone());
    let config = test_config("anthropic");

    let first = assemble_request(&config, &store, &chat, None)?;
    assert_eq!(first.body.get("system"), Some(&json!("first prompt")));

    std::fs::write(&prompt_path, "second prompt")?;
    let second = assemble_request(&config, &store, &chat, None)?;
    assert_eq!(second.body.get("system"), Some(&json!("second prompt")));
    Ok(())
}

#[test]
fn a_blank_prompt_file_omits_the_system_field() -> Result<(), Box<dyn Error>> {
    let directory = TempDir::new()?;
    let prompt_path = directory.path().join("prompt.md");
    std::fs::write(&prompt_path, "  \n\t")?;

    let mut store = Store::open_in_memory()?;
    let mut chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    chat.prompt_path = Some(prompt_path);

    let wire = assemble_request(&test_config("anthropic"), &store, &chat, None)?;
    assert!(wire.body.get("system").is_none());
    Ok(())
}

#[tokio::test]
async fn a_missing_prompt_file_blocks_the_send_without_http() -> Result<(), Box<dyn Error>> {
    let server = MockServer::start().await;
    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let mut chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    chat.prompt_path = Some(PathBuf::from("/nonexistent/prompt.md"));

    let error = match assemble_request(&config, &store, &chat, None) {
        Ok(_) => panic!("a missing prompt must block the send"),
        Err(error) => error,
    };
    assert!(matches!(error, SendBlocked::PromptFile { .. }));
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );
    Ok(())
}

#[test]
fn deepseek_assembles_the_documented_openai_request() -> Result<(), Box<dyn Error>> {
    let directory = TempDir::new()?;
    let prompt_path = directory.path().join("prompt.md");
    std::fs::write(&prompt_path, "You are terse.")?;

    let mut config = Config::with_defaults(directory.path());
    let deepseek = config
        .providers
        .get("deepseek")
        .ok_or("the built-in deepseek provider is missing")?;
    let params = deepseek.default_params.clone();
    let model = deepseek
        .default_model
        .clone()
        .ok_or("the built-in deepseek provider has no default_model")?;
    let provider = config
        .providers
        .get_mut("deepseek")
        .ok_or("the built-in deepseek provider is missing")?;
    provider.api_key = Some("test-deepseek-key".to_string());
    provider.api_key_env = None;

    let mut store = Store::open_in_memory()?;
    let mut chat = chat_for(&mut store, "deepseek", &model);
    chat.prompt_path = Some(prompt_path);
    chat.params = params;

    let wire = assemble_request(&config, &store, &chat, None)?;

    assert_eq!(wire.url, "https://api.deepseek.com/chat/completions");
    assert!(wire.headers.contains(&(
        "authorization".to_string(),
        "Bearer test-deepseek-key".to_string()
    )));
    assert_eq!(
        wire.body.pointer("/messages/0"),
        Some(&json!({"role": "system", "content": "You are terse."}))
    );
    assert_eq!(
        wire.body.pointer("/stream_options/include_usage"),
        Some(&json!(true))
    );
    Ok(())
}

#[test]
fn the_system_prompt_goes_in_each_providers_native_field() -> Result<(), Box<dyn Error>> {
    let directory = TempDir::new()?;
    let prompt_path = directory.path().join("prompt.md");
    std::fs::write(&prompt_path, "be brief")?;

    let mut store = Store::open_in_memory()?;
    let cases = [
        ("anthropic", "claude-opus-5-5"),
        ("openai", "gpt-6.2-sol"),
        ("gemini", "gemini-3.8-flash"),
    ];
    for (provider, model) in cases {
        let mut chat = chat_for(&mut store, provider, model);
        chat.prompt_path = Some(prompt_path.clone());
        let wire = assemble_request(&test_config(provider), &store, &chat, None)?;
        match provider {
            "anthropic" => assert_eq!(wire.body["system"], json!("be brief")),
            "openai" => {
                let messages = wire.body["messages"]
                    .as_array()
                    .ok_or("messages must be an array")?;
                let system = messages.first().ok_or("missing system message")?;
                assert_eq!(system["role"], json!("developer"));
                assert_eq!(system["content"], json!("be brief"));
            }
            "gemini" => assert_eq!(
                wire.body["systemInstruction"]["parts"][0]["text"],
                json!("be brief")
            ),
            _ => panic!("unexpected provider `{provider}`"),
        }
    }
    Ok(())
}

#[test]
fn switching_from_anthropic_to_openai_sends_earlier_replies_as_text() -> Result<(), Box<dyn Error>>
{
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "openai", "gpt-6.2-sol");
    store.append_message(chat.id, &NewMessage::user("hello".to_string()), &[])?;
    let native = json!([{
        "type": "text",
        "text": "anthropic reply",
        "cache_control": {"type": "ephemeral"}
    }]);
    append_assistant(
        &mut store,
        chat.id,
        "anthropic reply",
        "anthropic",
        "claude-opus-5-5",
        Some(native),
        false,
    )?;

    let wire = assemble_request(&test_config("openai"), &store, &chat, None)?;
    let messages = wire.body["messages"]
        .as_array()
        .ok_or("messages must be an array")?;
    let assistant = messages.get(1).ok_or("missing assistant reply")?;
    assert_eq!(assistant["role"], json!("assistant"));
    assert_eq!(assistant["content"], json!("anthropic reply"));
    Ok(())
}

#[test]
fn native_is_replayed_only_for_the_same_provider_and_model() -> Result<(), Box<dyn Error>> {
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    store.append_message(chat.id, &NewMessage::user("hello".to_string()), &[])?;
    let native = json!([{"type": "text", "text": "native reply"}]);
    append_assistant(
        &mut store,
        chat.id,
        "same",
        "anthropic",
        "claude-opus-5-5",
        Some(native.clone()),
        false,
    )?;
    append_assistant(
        &mut store,
        chat.id,
        "edited",
        "anthropic",
        "claude-opus-5-5",
        Some(native.clone()),
        true,
    )?;
    append_assistant(
        &mut store,
        chat.id,
        "other model",
        "anthropic",
        "claude-sonnet-5-5",
        Some(native.clone()),
        false,
    )?;
    append_assistant(
        &mut store,
        chat.id,
        "other provider",
        "openai",
        "claude-opus-5-5",
        Some(native.clone()),
        false,
    )?;

    let wire = assemble_request(&test_config("anthropic"), &store, &chat, None)?;
    let messages = wire.body["messages"]
        .as_array()
        .ok_or("messages must be an array")?;
    assert_eq!(
        messages.get(1).ok_or("missing same-provider reply")?["content"],
        native
    );
    assert_eq!(
        messages.get(2).ok_or("missing edited reply")?["content"],
        json!([{"type": "text", "text": "edited"}])
    );
    assert_eq!(
        messages.get(3).ok_or("missing other-model reply")?["content"],
        json!([{"type": "text", "text": "other model"}])
    );
    assert_eq!(
        messages.get(4).ok_or("missing other-provider reply")?["content"],
        json!([{"type": "text", "text": "other provider"}])
    );
    Ok(())
}

#[test]
fn error_turns_are_skipped_and_stopped_turns_are_kept() -> Result<(), Box<dyn Error>> {
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    store.append_message(chat.id, &NewMessage::user("first".to_string()), &[])?;

    let mut failed = NewMessage::assistant(
        "failed".to_string(),
        "anthropic".to_string(),
        "claude-opus-5-5".to_string(),
    );
    failed.status = MessageStatus::Error;
    store.append_message(chat.id, &failed, &[])?;

    let mut stopped = NewMessage::assistant(
        "partial".to_string(),
        "anthropic".to_string(),
        "claude-opus-5-5".to_string(),
    );
    stopped.status = MessageStatus::Stopped;
    store.append_message(chat.id, &stopped, &[])?;
    store.append_message(chat.id, &NewMessage::user("next".to_string()), &[])?;

    let wire = assemble_request(&test_config("anthropic"), &store, &chat, None)?;
    let messages = wire.body["messages"]
        .as_array()
        .ok_or("messages must be an array")?;
    assert_eq!(messages.len(), 3);
    assert_eq!(
        messages.get(1).ok_or("missing stopped reply")?["content"],
        json!([{"type": "text", "text": "partial"}])
    );
    assert_eq!(
        messages.get(2).ok_or("missing next turn")?["content"],
        json!([{"type": "text", "text": "next"}])
    );
    Ok(())
}

#[test]
fn unknown_params_pass_through_unchanged() -> Result<(), Box<dyn Error>> {
    let mut store = Store::open_in_memory()?;
    let mut chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    chat.params = serde_json::from_value(json!({
        "temperature": 0.3,
        "custom": {"nested": true}
    }))?;

    let wire = assemble_request(&test_config("anthropic"), &store, &chat, None)?;
    assert_eq!(wire.body["temperature"], json!(0.3));
    assert_eq!(wire.body["custom"]["nested"], json!(true));
    Ok(())
}

#[test]
fn a_reserved_param_is_refused() -> Result<(), Box<dyn Error>> {
    let mut store = Store::open_in_memory()?;
    let mut chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    chat.params.insert("stream".to_string(), json!(false));

    let error = match assemble_request(&test_config("anthropic"), &store, &chat, None) {
        Ok(_) => panic!("a reserved key must block the request"),
        Err(error) => error,
    };
    assert!(matches!(error, SendBlocked::ReservedKey { key } if key == "stream"));
    Ok(())
}

#[test]
fn an_unknown_provider_blocks_the_request() -> Result<(), Box<dyn Error>> {
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "missing", "some-model");

    let error = match assemble_request(&test_config("anthropic"), &store, &chat, None) {
        Ok(_) => panic!("an unknown provider must block the request"),
        Err(error) => error,
    };
    assert!(matches!(error, SendBlocked::UnknownProvider { provider } if provider == "missing"));
    Ok(())
}

#[test]
fn headers_follow_the_documented_order() -> Result<(), Box<dyn Error>> {
    let mut store = Store::open_in_memory()?;
    let mut chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    chat.headers
        .insert("x-chat".to_string(), "chat-value".to_string());

    let wire = assemble_request(&test_config("anthropic"), &store, &chat, None)?;
    let names = wire
        .headers
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "content-type",
            "accept",
            "user-agent",
            "anthropic-version",
            "x-chat",
            "x-api-key",
        ]
    );
    let user_agent = wire
        .headers
        .iter()
        .find(|(name, _)| name == "user-agent")
        .map(|(_, value)| value.as_str());
    assert_eq!(
        user_agent,
        Some(concat!("open-prompts/", env!("CARGO_PKG_VERSION")))
    );
    Ok(())
}

#[test]
fn a_draft_is_sent_as_the_final_user_turn() -> Result<(), Box<dyn Error>> {
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let draft = UserDraft {
        text: "what is this?".to_string(),
        images: vec![DraftImage {
            sha256: "a".repeat(64),
            mime: "image/png".to_string(),
        }],
    };

    let wire = assemble_request(&test_config("anthropic"), &store, &chat, Some(&draft))?;
    let messages = wire.body["messages"]
        .as_array()
        .ok_or("messages must be an array")?;
    let turn = messages.last().ok_or("missing draft turn")?;
    assert_eq!(turn["role"], json!("user"));
    let content = turn["content"]
        .as_array()
        .ok_or("content must be an array")?;
    let image = content.first().ok_or("missing image part")?;
    assert_eq!(image["type"], json!("image"));
    assert_eq!(image["source"]["media_type"], json!("image/png"));
    assert_eq!(
        content.get(1).ok_or("missing text part")?["text"],
        json!("what is this?")
    );
    Ok(())
}

#[tokio::test]
async fn a_400_response_is_returned_verbatim_and_not_retried() -> Result<(), Box<dyn Error>> {
    let server = MockServer::start().await;
    let error_body = r#"{"error":{"message":"bad request","type":"invalid_request_error"}}"#;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(400).set_body_string(error_body))
        .mount(&server)
        .await;

    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let outcome = send_chat(&config, &store, &chat).await?;

    assert_eq!(outcome.status_code, Some(400));
    assert_eq!(outcome.response_raw, error_body);
    match &outcome.result {
        SendResult::Error { message } => {
            assert!(
                message.contains("HTTP 400"),
                "unexpected message: {message}"
            );
            assert!(
                message.contains("bad request"),
                "unexpected message: {message}"
            );
        }
        other => panic!("unexpected result: {other:?}"),
    }
    assert_eq!(
        server.received_requests().await.unwrap_or_default().len(),
        1
    );
    Ok(())
}

#[tokio::test]
async fn a_streamed_reply_reports_text_usage_and_stop_reason() -> Result<(), Box<dyn Error>> {
    let fixture = include_str!("../../tests/fixtures/sse/anthropic_text.txt");
    let server = sse_server(fixture).await;
    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");

    let wire = assemble_request(&config, &store, &chat, None)?;
    let body = wire.body_for_sending(&HashMap::new())?;
    let (events, mut receiver) = mpsc::unbounded_channel();
    let outcome = send(
        &super::new_client()?,
        &wire,
        body,
        accumulator_for(&config, "anthropic"),
        CancellationToken::new(),
        events,
        chat.id,
    )
    .await;

    assert_eq!(outcome.result, SendResult::Completed);
    assert_eq!(outcome.finished.text, "Hello, world");
    assert_eq!(outcome.finished.usage.input_tokens, Some(25));
    assert_eq!(outcome.finished.usage.output_tokens, Some(12));
    assert_eq!(outcome.finished.stop_reason.as_deref(), Some("end_turn"));
    assert!(outcome.response_raw.contains("message_start"));
    let headers = outcome.response_headers.clone().unwrap_or_default();
    assert!(headers.contains("text/event-stream"), "headers: {headers}");

    let mut deltas = String::new();
    while let Ok(event) = receiver.try_recv() {
        if let AppEvent::Stream {
            event: StreamEvent::TextDelta(text),
            ..
        } = event
        {
            deltas.push_str(&text);
        }
    }
    assert_eq!(deltas, "Hello, world");
    Ok(())
}

#[tokio::test]
async fn the_preview_body_is_the_body_sent() -> Result<(), Box<dyn Error>> {
    let fixture = include_str!("../../tests/fixtures/sse/anthropic_text.txt");
    let server = sse_server(fixture).await;
    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");

    let wire = assemble_request(&config, &store, &chat, None)?;
    let preview = wire.masked();
    let body = wire.body_for_sending(&HashMap::new())?;
    let (events, _receiver) = mpsc::unbounded_channel();
    send(
        &super::new_client()?,
        &wire,
        body,
        accumulator_for(&config, "anthropic"),
        CancellationToken::new(),
        events,
        chat.id,
    )
    .await;

    let requests = server.received_requests().await.unwrap_or_default();
    let request = requests.first().ok_or("the server received no request")?;
    let sent: Value = serde_json::from_slice(&request.body)?;
    assert_eq!(sent, preview.body);
    Ok(())
}

#[tokio::test]
async fn an_edited_body_is_sent_as_edited() -> Result<(), Box<dyn Error>> {
    let fixture = include_str!("../../tests/fixtures/sse/anthropic_text.txt");
    let server = sse_server(fixture).await;
    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let wire = assemble_request(&config, &store, &chat, None)?;

    let edited = serde_json::to_string(&json!({
        "model": "claude-opus-5-5",
        "messages": [{"role": "user", "content": [{"type": "text", "text": "edited"}]}],
        "stream": true,
        "temperature": 0.7
    }))?;
    let (events, _receiver) = mpsc::unbounded_channel();
    send(
        &super::new_client()?,
        &wire,
        edited.clone(),
        accumulator_for(&config, "anthropic"),
        CancellationToken::new(),
        events,
        chat.id,
    )
    .await;

    let requests = server.received_requests().await.unwrap_or_default();
    let request = requests.first().ok_or("the server received no request")?;
    assert_eq!(
        String::from_utf8_lossy(&request.body).as_ref(),
        edited.as_str()
    );
    Ok(())
}

#[tokio::test]
async fn cancellation_keeps_the_partial_reply() -> Result<(), Box<dyn Error>> {
    let cancel = CancellationToken::new();
    let (events, mut receiver) = mpsc::unbounded_channel();
    let chunk = b"event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"partial\"}}\n\n".to_vec();
    let chunks = stream::unfold(
        (cancel.clone(), false, chunk),
        |(cancel, done, chunk)| async move {
            if done {
                cancel.cancel();
                std::future::pending::<()>().await;
            }
            Some((
                Ok::<Vec<u8>, reqwest::Error>(chunk),
                (cancel, true, Vec::new()),
            ))
        },
    );
    let chunks = Box::pin(chunks);

    let outcome = read_chunks(
        chunks,
        accumulator_for(&test_config("anthropic"), "anthropic"),
        &cancel,
        &events,
        1,
        200,
        None,
    )
    .await;

    assert_eq!(outcome.result, SendResult::Stopped);
    assert_eq!(outcome.finished.text, "partial");
    let event = receiver
        .recv()
        .await
        .ok_or("no stream event was forwarded")?;
    match event {
        AppEvent::Stream {
            event: StreamEvent::TextDelta(text),
            ..
        } => assert_eq!(text, "partial"),
        other => panic!("unexpected event: {other:?}"),
    }
    Ok(())
}

#[tokio::test]
async fn an_error_event_in_a_stream_ends_as_an_error_with_the_partial_text()
-> Result<(), Box<dyn Error>> {
    let server = MockServer::start().await;
    let body = concat!(
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"partial\"}}\n\n",
        "event: error\n",
        "data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "text/event-stream"))
        .mount(&server)
        .await;
    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");

    let outcome = send_chat(&config, &store, &chat).await?;

    assert_eq!(outcome.finished.text, "partial");
    match outcome.result {
        SendResult::Error { message } => assert_eq!(
            message,
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#
        ),
        other => panic!("unexpected result: {other:?}"),
    }
    Ok(())
}

#[tokio::test]
async fn an_openai_error_chunk_ends_as_an_error_with_the_partial_text() -> Result<(), Box<dyn Error>>
{
    let server = MockServer::start().await;
    let body = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"}}]}\n\n",
        "data: {\"error\":{\"message\":\"bad things\",\"type\":\"server_error\"}}\n\n",
    );
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "text/event-stream"))
        .mount(&server)
        .await;
    let config = config_for(&server, "openai");
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "openai", "gpt-6.2-sol");

    let outcome = send_chat(&config, &store, &chat).await?;

    assert_eq!(outcome.finished.text, "partial");
    match outcome.result {
        SendResult::Error { message } => {
            assert_eq!(message, r#"{"message":"bad things","type":"server_error"}"#)
        }
        other => panic!("unexpected result: {other:?}"),
    }
    Ok(())
}

#[tokio::test]
async fn a_refused_connection_reports_the_refusal() -> Result<(), Box<dyn Error>> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    drop(listener);
    let mut config = test_config("anthropic");
    let provider = config
        .providers
        .get_mut("anthropic")
        .ok_or("missing anthropic")?;
    provider.base_url = format!("http://{address}");
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");

    let outcome = send_chat(&config, &store, &chat).await?;

    match &outcome.result {
        SendResult::Error { message } => {
            assert!(
                message.to_lowercase().contains("refused"),
                "unexpected message: {message}"
            );
            assert_eq!(&outcome.response_raw, message);
        }
        other => panic!("unexpected result: {other:?}"),
    }
    Ok(())
}

#[tokio::test]
async fn a_cut_stream_keeps_the_partial_text() -> Result<(), Box<dyn Error>> {
    let body = concat!(
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"partial\"}}\n\n",
    );
    let mut config = test_config("anthropic");
    let provider = config
        .providers
        .get_mut("anthropic")
        .ok_or("missing anthropic")?;
    provider.base_url = cut_stream_url(body);
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");

    let outcome = send_chat(&config, &store, &chat).await?;

    assert_eq!(outcome.finished.text, "partial");
    assert!(
        matches!(outcome.result, SendResult::Error { .. }),
        "unexpected result: {:?}",
        outcome.result
    );
    assert!(outcome.response_raw.contains("partial"));
    assert!(
        outcome.response_raw.len() > body.len(),
        "the error text should be appended to the raw stream: {}",
        outcome.response_raw
    );
    Ok(())
}
