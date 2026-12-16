//! Tests for the generation registry, the send tasks and persistence.

use std::collections::HashMap;
use std::error::Error;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{Generation, GenerationTask, Generations, persist_finished, start};
use crate::config::Config;
use crate::engine::{AppEvent, SendOutcome, SendResult, assemble_request, new_client};
use crate::providers::{Finished, StreamEvent, Usage};
use crate::storage::{Chat, ChatId, ExchangeId, MessageStatus, NewExchange, Outcome, Role, Store};
use crate::test_support::{accumulator_for, chat_for, config_for, cut_stream_url, test_config};

fn task_for(
    config: &Config,
    store: &mut Store,
    chat: &Chat,
    events: &mpsc::UnboundedSender<AppEvent>,
) -> Result<GenerationTask, Box<dyn Error>> {
    let wire = assemble_request(config, store, chat, None)?;
    let request = wire.to_log_json()?;
    let body = wire.body_for_sending(&HashMap::new())?;
    let exchange_id = store.start_exchange(&NewExchange {
        chat_id: chat.id,
        message_id: None,
        request,
        edited: false,
    })?;
    Ok(GenerationTask {
        client: new_client()?,
        wire,
        body,
        accumulator: accumulator_for(config, &chat.provider),
        chat_id: chat.id,
        exchange_id,
        events: events.clone(),
    })
}

async fn next_finished(
    receiver: &mut mpsc::UnboundedReceiver<AppEvent>,
) -> Result<(ChatId, ExchangeId, SendOutcome), Box<dyn Error>> {
    loop {
        let event = receiver
            .recv()
            .await
            .ok_or("the generation sent no event")?;
        if let AppEvent::Finished {
            chat_id,
            exchange_id,
            outcome,
        } = event
        {
            return Ok((chat_id, exchange_id, *outcome));
        }
    }
}

async fn delayed_sse_server(fixture: &'static str, delay: Duration) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(delay)
                .set_body_raw(fixture.as_bytes(), "text/event-stream"),
        )
        .mount(&server)
        .await;
    server
}

fn anthropic_chat(store: &mut Store) -> Chat {
    chat_for(store, "anthropic", "claude-opus-5-5")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_chats_stream_at_the_same_time() -> Result<(), Box<dyn Error>> {
    let fixture = include_str!("../../tests/fixtures/sse/anthropic_text.txt");
    let server = delayed_sse_server(fixture, Duration::from_millis(400)).await;
    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let first = anthropic_chat(&mut store);
    let second = anthropic_chat(&mut store);
    let (events, mut receiver) = mpsc::unbounded_channel();
    let mut generations = Generations::new();

    let began = Instant::now();
    for chat in [&first, &second] {
        let task = task_for(&config, &mut store, chat, &events)?;
        start(task, &mut generations)?;
    }
    assert!(generations.is_streaming(first.id));
    assert!(generations.is_streaming(second.id));

    let mut exchange_ids = Vec::new();
    for _ in 0..2 {
        let (chat_id, exchange_id, outcome) = next_finished(&mut receiver).await?;
        let chat = if chat_id == first.id { &first } else { &second };
        generations.finish(&mut store, chat, exchange_id, outcome, &[], None)?;
        exchange_ids.push(exchange_id);
    }

    // The two 400 ms responses overlap; one after the other would take 800 ms.
    assert!(
        began.elapsed() < Duration::from_millis(700),
        "the sends did not overlap: {:?}",
        began.elapsed()
    );
    assert!(!generations.is_streaming(first.id));
    assert!(!generations.is_streaming(second.id));

    for chat in [&first, &second] {
        let messages = store.messages(chat.id)?;
        let reply = messages.last().ok_or("the chat has no reply")?;
        assert_eq!(reply.role, Role::Assistant);
        assert_eq!(reply.content, "Hello, world");
        assert_eq!(reply.status, MessageStatus::Ok);
    }
    for id in exchange_ids {
        let exchange = store.exchange(id)?.ok_or("the exchange is missing")?;
        assert_eq!(exchange.outcome, Some(Outcome::Ok));
    }
    Ok(())
}

#[tokio::test]
async fn a_cancelled_send_is_saved_as_stopped() -> Result<(), Box<dyn Error>> {
    let fixture = include_str!("../../tests/fixtures/sse/anthropic_text.txt");
    let server = delayed_sse_server(fixture, Duration::from_secs(30)).await;
    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let chat = anthropic_chat(&mut store);
    let (events, mut receiver) = mpsc::unbounded_channel();
    let mut generations = Generations::new();

    let task = task_for(&config, &mut store, &chat, &events)?;
    let exchange_id = task.exchange_id;
    start(task, &mut generations)?;
    generations.cancel(chat.id);

    let (_, event_exchange, outcome) =
        tokio::time::timeout(Duration::from_secs(2), next_finished(&mut receiver)).await??;
    assert_eq!(event_exchange, exchange_id);
    assert_eq!(outcome.result, SendResult::Stopped);
    assert!(
        generations
            .get(chat.id)
            .map(|generation| generation.has_ended())
            .unwrap_or(false)
    );

    let message_id = generations.finish(&mut store, &chat, exchange_id, outcome, &[], None)?;
    let message = store
        .message(message_id)?
        .ok_or("the reply was not saved")?;
    assert_eq!(message.status, MessageStatus::Stopped);
    assert_eq!(message.content, "");

    let exchange = store
        .exchange(exchange_id)?
        .ok_or("the exchange is missing")?;
    assert_eq!(exchange.outcome, Some(Outcome::Stopped));
    assert_eq!(exchange.message_id, Some(message_id));
    Ok(())
}

#[test]
fn a_partial_reply_is_saved_as_stopped() -> Result<(), Box<dyn Error>> {
    let mut store = Store::open_in_memory()?;
    let chat = anthropic_chat(&mut store);
    let exchange_id = store.start_exchange(&NewExchange {
        chat_id: chat.id,
        message_id: None,
        request: "{}".to_string(),
        edited: false,
    })?;
    let outcome = SendOutcome {
        finished: Finished {
            text: "partial".to_string(),
            thinking: "a thought".to_string(),
            native: None,
            usage: Usage::default(),
            stop_reason: None,
        },
        status_code: Some(200),
        response_headers: None,
        response_raw: "event: content_block_delta\n\n".to_string(),
        result: SendResult::Stopped,
    };

    let message_id = persist_finished(&mut store, &chat, exchange_id, outcome, &[], None, None)?;
    let message = store
        .message(message_id)?
        .ok_or("the reply was not saved")?;
    assert_eq!(message.content, "partial");
    assert_eq!(message.status, MessageStatus::Stopped);
    assert_eq!(message.thinking.as_deref(), Some("a thought"));

    let exchange = store
        .exchange(exchange_id)?
        .ok_or("the exchange is missing")?;
    assert_eq!(exchange.outcome, Some(Outcome::Stopped));
    assert_eq!(exchange.message_id, Some(message_id));
    assert_eq!(
        exchange.response_raw.as_deref(),
        Some("event: content_block_delta\n\n")
    );
    Ok(())
}

#[tokio::test]
async fn the_exchange_keeps_the_masked_request_and_the_raw_stream() -> Result<(), Box<dyn Error>> {
    let fixture = include_str!("../../tests/fixtures/sse/anthropic_text.txt");
    let server = delayed_sse_server(fixture, Duration::ZERO).await;
    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let chat = anthropic_chat(&mut store);
    let (events, mut receiver) = mpsc::unbounded_channel();
    let mut generations = Generations::new();

    let task = task_for(&config, &mut store, &chat, &events)?;
    let exchange_id = task.exchange_id;
    start(task, &mut generations)?;
    let (_, _, outcome) = next_finished(&mut receiver).await?;
    persist_finished(&mut store, &chat, exchange_id, outcome, &[], None, None)?;

    let exchange = store
        .exchange(exchange_id)?
        .ok_or("the exchange is missing")?;
    assert_eq!(exchange.response_raw.as_deref(), Some(fixture));
    assert_eq!(exchange.outcome, Some(Outcome::Ok));

    let request: Value = serde_json::from_str(&exchange.request)?;
    assert_eq!(request["method"], Value::String("POST".to_string()));
    assert!(
        request["url"]
            .as_str()
            .ok_or("the logged URL is not a string")?
            .ends_with("/v1/messages")
    );
    let headers = serde_json::to_string(&request["headers"])?;
    assert!(!headers.contains("test-key-0123456789"));
    assert!(headers.contains("test-k…6789"));
    assert_eq!(request["body"]["stream"], Value::Bool(true));
    Ok(())
}

#[tokio::test]
async fn an_http_error_is_saved_with_the_provider_body() -> Result<(), Box<dyn Error>> {
    let server = MockServer::start().await;
    let body = "bad request for test-key-0123456789";
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(400).set_body_string(body))
        .mount(&server)
        .await;
    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let chat = anthropic_chat(&mut store);
    let (events, mut receiver) = mpsc::unbounded_channel();
    let mut generations = Generations::new();

    let task = task_for(&config, &mut store, &chat, &events)?;
    let exchange_id = task.exchange_id;
    start(task, &mut generations)?;
    let (_, _, outcome) = next_finished(&mut receiver).await?;
    assert_eq!(
        outcome.result,
        SendResult::Error {
            message: "HTTP 400: bad request for test-key-0123456789".to_string()
        }
    );

    let secrets = ["test-key-0123456789".to_string()];
    let message_id = generations.finish(&mut store, &chat, exchange_id, outcome, &secrets, None)?;
    let message = store
        .message(message_id)?
        .ok_or("the error reply was not saved")?;
    assert_eq!(message.content, "HTTP 400: bad request for test-k…6789");
    assert!(!message.content.contains("test-key-0123456789"));
    assert_eq!(message.status, MessageStatus::Error);
    assert!(message.native.is_none());

    let exchange = store
        .exchange(exchange_id)?
        .ok_or("the exchange is missing")?;
    assert_eq!(exchange.status_code, Some(400));
    assert_eq!(exchange.outcome, Some(Outcome::Error));
    assert_eq!(
        exchange.response_raw.as_deref(),
        Some("bad request for test-k…6789")
    );
    assert_eq!(exchange.message_id, Some(message_id));
    Ok(())
}

fn generation(chat_id: ChatId) -> Generation {
    Generation {
        chat_id,
        exchange_id: chat_id,
        cancel: CancellationToken::new(),
        text: String::new(),
        thinking: String::new(),
        first_token_at: None,
        task: tokio::spawn(async {}),
    }
}

#[tokio::test]
async fn a_chat_cannot_stream_twice() {
    let mut generations = Generations::new();
    assert!(generations.insert(generation(1)));
    assert!(!generations.insert(generation(1)));
    assert!(generations.insert(generation(2)));
    assert!(generations.is_streaming(1));
    assert!(generations.is_streaming(2));
}

#[tokio::test]
async fn streamed_text_accumulates_in_the_live_buffers() {
    let mut generations = Generations::new();
    assert!(generations.insert(generation(1)));
    generations.apply(1, &StreamEvent::TextDelta("Hello".to_string()));
    generations.apply(1, &StreamEvent::TextDelta(", world".to_string()));
    generations.apply(1, &StreamEvent::ThinkingDelta("hmm".to_string()));
    generations.apply(
        1,
        &StreamEvent::Usage {
            input_tokens: Some(1),
            cached_tokens: None,
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens: Some(2),
            reasoning_tokens: None,
        },
    );

    let live = generations.get(1);
    let live = match live {
        Some(generation) => generation,
        None => panic!("the generation is missing"),
    };
    assert_eq!(live.text, "Hello, world");
    assert_eq!(live.thinking, "hmm");
}

#[tokio::test]
async fn cancelling_and_removing_a_generation_keeps_its_buffers() {
    let mut generations = Generations::new();
    let cancel = CancellationToken::new();
    let mut live = generation(7);
    live.cancel = cancel.clone();
    live.text = "partial".to_string();
    assert!(generations.insert(live));

    generations.cancel(7);
    assert!(cancel.is_cancelled());
    let removed = match generations.remove(7) {
        Some(generation) => generation,
        None => panic!("the generation is missing"),
    };
    assert_eq!(removed.text, "partial");
    assert!(!generations.is_streaming(7));
}

#[tokio::test]
async fn an_error_event_saves_the_partial_text_and_the_provider_error() -> Result<(), Box<dyn Error>>
{
    let body = concat!(
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"partial\"}}\n\n",
        "event: error\n",
        "data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n",
    );
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "text/event-stream"))
        .mount(&server)
        .await;
    let config = config_for(&server, "anthropic");
    let mut store = Store::open_in_memory()?;
    let chat = anthropic_chat(&mut store);
    let (events, mut receiver) = mpsc::unbounded_channel();
    let mut generations = Generations::new();
    let task = task_for(&config, &mut store, &chat, &events)?;
    let exchange_id = task.exchange_id;
    start(task, &mut generations)?;

    let (_, _, outcome) = next_finished(&mut receiver).await?;
    let message_id = generations.finish(&mut store, &chat, exchange_id, outcome, &[], None)?;

    let message = store
        .message(message_id)?
        .ok_or("the error reply was not saved")?;
    assert_eq!(message.status, MessageStatus::Error);
    assert!(
        message.content.starts_with("partial\n\n"),
        "content: {}",
        message.content
    );
    assert!(
        message.content.contains("overloaded_error"),
        "content: {}",
        message.content
    );
    assert!(message.native.is_none());
    let exchange = store
        .exchange(exchange_id)?
        .ok_or("the exchange is missing")?;
    assert_eq!(exchange.outcome, Some(Outcome::Error));
    Ok(())
}

#[tokio::test]
async fn an_openai_error_chunk_saves_the_partial_text_and_the_error() -> Result<(), Box<dyn Error>>
{
    let body = concat!(
        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"}}]}\n\n",
        "data: {\"error\":{\"message\":\"bad things\"}}\n\n",
    );
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "text/event-stream"))
        .mount(&server)
        .await;
    let config = config_for(&server, "openai");
    let mut store = Store::open_in_memory()?;
    let chat = chat_for(&mut store, "openai", "gpt-6.2-sol");
    let (events, mut receiver) = mpsc::unbounded_channel();
    let mut generations = Generations::new();
    let task = task_for(&config, &mut store, &chat, &events)?;
    let exchange_id = task.exchange_id;
    start(task, &mut generations)?;

    let (_, _, outcome) = next_finished(&mut receiver).await?;
    let message_id = generations.finish(&mut store, &chat, exchange_id, outcome, &[], None)?;

    let message = store
        .message(message_id)?
        .ok_or("the error reply was not saved")?;
    assert_eq!(message.status, MessageStatus::Error);
    assert!(message.content.starts_with("partial\n\n"));
    assert!(message.content.contains("bad things"));
    let exchange = store
        .exchange(exchange_id)?
        .ok_or("the exchange is missing")?;
    assert_eq!(exchange.outcome, Some(Outcome::Error));
    Ok(())
}

#[tokio::test]
async fn a_cut_stream_saves_the_partial_text_and_the_error() -> Result<(), Box<dyn Error>> {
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
    let chat = anthropic_chat(&mut store);
    let (events, mut receiver) = mpsc::unbounded_channel();
    let mut generations = Generations::new();
    let task = task_for(&config, &mut store, &chat, &events)?;
    let exchange_id = task.exchange_id;
    start(task, &mut generations)?;

    let (_, _, outcome) = next_finished(&mut receiver).await?;
    let message_id = generations.finish(&mut store, &chat, exchange_id, outcome, &[], None)?;

    let message = store
        .message(message_id)?
        .ok_or("the error reply was not saved")?;
    assert_eq!(message.status, MessageStatus::Error);
    assert!(
        message.content.starts_with("partial\n\n"),
        "content: {}",
        message.content
    );
    let exchange = store
        .exchange(exchange_id)?
        .ok_or("the exchange is missing")?;
    assert_eq!(exchange.outcome, Some(Outcome::Error));
    Ok(())
}

#[tokio::test]
async fn the_first_text_or_thinking_delta_sets_the_first_token_time() {
    let mut generations = Generations::new();
    let mut first = generation(1);
    first.first_token_at = None;
    assert!(generations.insert(first));
    generations.apply(1, &StreamEvent::TextDelta("hi".to_string()));
    assert!(
        generations
            .get(1)
            .is_some_and(|g| g.first_token_at.is_some())
    );

    let mut already_set = generation(2);
    already_set.first_token_at = Some(123);
    assert!(generations.insert(already_set));
    generations.apply(2, &StreamEvent::ThinkingDelta("hmm".to_string()));
    assert_eq!(
        generations.get(2).and_then(|g| g.first_token_at),
        Some(123),
        "later deltas must not overwrite the first token time"
    );
}

#[test]
fn a_priced_reply_stores_its_cost_usage_and_first_token_time() -> Result<(), Box<dyn Error>> {
    let mut store = Store::open_in_memory()?;
    let chat = anthropic_chat(&mut store);
    let exchange_id = store.start_exchange(&NewExchange {
        chat_id: chat.id,
        message_id: None,
        request: "{}".to_string(),
        edited: false,
    })?;
    let outcome = SendOutcome {
        finished: Finished {
            text: "priced".to_string(),
            thinking: String::new(),
            native: None,
            usage: Usage {
                input_tokens: Some(1_000_000),
                cached_tokens: Some(250_000),
                cache_write_tokens: Some(50_000),
                cache_write_1h_tokens: Some(10_000),
                output_tokens: Some(1_000_000),
                reasoning_tokens: Some(100),
            },
            stop_reason: Some("end_turn".to_string()),
        },
        status_code: Some(200),
        response_headers: None,
        response_raw: String::new(),
        result: SendResult::Completed,
    };
    let config = Config::with_defaults(std::path::Path::new("/nonexistent"));
    let model = config.models.get("anthropic:claude-opus-5-5");
    let message_id = persist_finished(
        &mut store,
        &chat,
        exchange_id,
        outcome,
        &[],
        model,
        Some(1_234),
    )?;
    let message = store
        .message(message_id)?
        .ok_or("the reply was not saved")?;
    assert_eq!(message.cached_tokens, Some(250_000));
    assert_eq!(message.cache_write_tokens, Some(50_000));
    assert_eq!(message.cache_write_1h_tokens, Some(10_000));
    assert_eq!(message.reasoning_tokens, Some(100));
    let cost = message.cost_usd.ok_or("the priced reply needs a cost")?;
    let expected =
        (690_000.0 * 4.0 + 250_000.0 * 0.20 + 50_000.0 * 5.0 + 10_000.0 * 8.0 + 1_000_000.0 * 20.0)
            / 1_000_000.0;
    assert!((cost - expected).abs() < 1e-12, "cost {cost}");
    let exchange = store
        .exchange(exchange_id)?
        .ok_or("the exchange is missing")?;
    assert_eq!(exchange.first_token_at, Some(1_234));
    assert_eq!(exchange.cost_usd, Some(cost));
    Ok(())
}

#[test]
fn a_stopped_reply_with_usage_still_stores_a_cost() -> Result<(), Box<dyn Error>> {
    let mut store = Store::open_in_memory()?;
    let chat = anthropic_chat(&mut store);
    let exchange_id = store.start_exchange(&NewExchange {
        chat_id: chat.id,
        message_id: None,
        request: "{}".to_string(),
        edited: false,
    })?;
    let outcome = SendOutcome {
        finished: Finished {
            text: "partial".to_string(),
            thinking: String::new(),
            native: None,
            usage: Usage {
                input_tokens: Some(1_000_000),
                cached_tokens: Some(0),
                cache_write_tokens: Some(0),
                cache_write_1h_tokens: Some(0),
                output_tokens: Some(1_000_000),
                reasoning_tokens: None,
            },
            stop_reason: None,
        },
        status_code: Some(200),
        response_headers: None,
        response_raw: String::new(),
        result: SendResult::Stopped,
    };
    let config = Config::with_defaults(std::path::Path::new("/nonexistent"));
    let model = config.models.get("anthropic:claude-opus-5-5");
    let message_id = persist_finished(&mut store, &chat, exchange_id, outcome, &[], model, None)?;
    let message = store
        .message(message_id)?
        .ok_or("the stopped reply was not saved")?;
    assert_eq!(message.status, MessageStatus::Stopped);
    assert_eq!(message.cost_usd, Some(24.0));
    let exchange = store
        .exchange(exchange_id)?
        .ok_or("the exchange is missing")?;
    assert_eq!(exchange.cost_usd, Some(24.0));
    Ok(())
}
