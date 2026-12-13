//! Sending, streaming and chat switching through the app's real effects.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;
use tokio::sync::mpsc::{self, UnboundedReceiver};
use wiremock::matchers::{method, path as request_path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::engine::{self, AppEvent};
use crate::providers::StreamEvent;
use crate::storage::{ChatId, MessageStatus, Outcome, Store};
use crate::test_support::{chat_for, config_for};
use crate::tui::effects::{self, Context, Effect};
use crate::tui::view;

use super::super::{App, Focus, Screen};
use super::{key, test_context};

pub(super) const TEXT_FIXTURE: &str =
    include_str!("../../../../tests/fixtures/sse/anthropic_text.txt");

/// The beginning of an Anthropic text stream, ending with "Hello".
const STREAM_HEAD: &str = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg\",\"model\":\"claude-opus-5-5\",\"usage\":{\"input_tokens\":5,\"output_tokens\":1}}}\n\nevent: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}\n\n";

/// The rest of the same stream.
const STREAM_TAIL: &str = "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\", world\"}}\n\nevent: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":12}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

/// An app, its effect context and the receiving end of its generation reports.
pub(super) struct Harness {
    pub(super) app: App,
    pub(super) context: Context,
    pub(super) generations: UnboundedReceiver<AppEvent>,
}

pub(super) fn harness(config: crate::config::Config, store: Store, chat_id: ChatId) -> Harness {
    let client = match engine::new_client() {
        Ok(client) => client,
        Err(error) => panic!("failed to build an HTTP client: {error}"),
    };
    let (generation_sender, generations) = mpsc::unbounded_channel();
    let context = Context {
        client,
        events: mpsc::unbounded_channel().0,
        generation_events: generation_sender,
    };
    let mut app = App::test_app_with(config, store, PathBuf::from("/nonexistent"));
    app.open_chat(chat_id);
    app.focus = Focus::Prompt;
    Harness {
        app,
        context,
        generations,
    }
}

fn key_with(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new(code, modifiers))
}

/// Send `text` through the prompt and start the generation effect.
pub(super) fn send(harness: &mut Harness, text: &str) {
    for character in text.chars() {
        harness.app.update(key(KeyCode::Char(character)));
    }
    let effects = harness.app.update(key(KeyCode::Enter));
    effects::perform(effects, &mut harness.app, &harness.context);
}

async fn next_event(receiver: &mut UnboundedReceiver<AppEvent>) -> AppEvent {
    match tokio::time::timeout(Duration::from_secs(5), receiver.recv()).await {
        Ok(Some(event)) => event,
        Ok(None) => panic!("the generation channel closed"),
        Err(_) => panic!("timed out waiting for a generation event"),
    }
}

pub(super) async fn drain_until_finished(harness: &mut Harness) {
    loop {
        let event = next_event(&mut harness.generations).await;
        let finished = matches!(event, AppEvent::Finished { .. });
        harness.app.handle_stream_event(event);
        if finished {
            return;
        }
    }
}

async fn wait_for_chat_text(harness: &mut Harness, chat_id: ChatId) {
    loop {
        let event = next_event(&mut harness.generations).await;
        let arrived = matches!(
            &event,
            AppEvent::Stream {
                event: StreamEvent::TextDelta(text),
                ..
            } if !text.is_empty()
        );
        harness.app.handle_stream_event(event);
        if arrived
            && harness
                .app
                .live_reply(chat_id)
                .is_some_and(|generation| !generation.text.is_empty())
        {
            return;
        }
    }
}

/// Open `chat_id` through the sidebar's Enter key.
fn switch_to(harness: &mut Harness, chat_id: ChatId) {
    let index = match harness
        .app
        .list
        .chats
        .iter()
        .position(|chat| chat.id == chat_id)
    {
        Some(index) => index,
        None => panic!("chat {chat_id} is not in the sidebar"),
    };
    harness.app.list.selected = index;
    harness.app.focus = Focus::Sidebar;
    harness.app.update(key(KeyCode::Enter));
    harness.app.focus = Focus::Prompt;
    assert_eq!(harness.app.conversation().map(|c| c.chat.id), Some(chat_id));
}

/// A configuration whose Anthropic provider points at `base_url`.
pub(super) fn config_at(base_url: &str) -> crate::config::Config {
    let mut config = crate::test_support::test_config("anthropic");
    if let Some(provider) = config.providers.get_mut("anthropic") {
        provider.base_url = base_url.to_string();
        provider.api_key = Some("test-key-0123456789".to_string());
        provider.api_key_env = None;
        provider.local = false;
    } else {
        panic!("the test config has no anthropic provider");
    }
    config
}

/// A configuration that opens the request preview before every send.
fn config_with_preview(base_url: &str) -> crate::config::Config {
    let mut config = config_at(base_url);
    config.settings.preview_before_send = true;
    config
}

/// The open preview's body text.
fn preview_body(app: &App) -> String {
    match app.screen() {
        Some(Screen::Preview(preview)) => preview.body_text(),
        _ => panic!("the request preview should be open"),
    }
}

/// Replace the open preview's body text.
fn replace_preview_body(app: &mut App, text: &str) {
    match app.screen_mut_for_test() {
        Some(Screen::Preview(preview)) => preview.replace_body_text(text),
        _ => panic!("the request preview should be open"),
    }
}

/// An HTTP server that sends `head`, pauses, then sends `tail` on each
/// connection, up to `connections` times.
fn slow_sse_server(
    connections: usize,
    head: &'static str,
    tail: &'static str,
    pause: Duration,
) -> String {
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(error) => panic!("failed to bind a test server: {error}"),
    };
    let address = match listener.local_addr() {
        Ok(address) => address,
        Err(error) => panic!("failed to read the test server address: {error}"),
    };
    std::thread::spawn(move || {
        for _ in 0..connections {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            std::thread::spawn(move || serve_slow_stream(stream, head, tail, pause));
        }
    });
    format!("http://{address}")
}

/// Write one slow SSE response on `stream`.
fn serve_slow_stream(
    mut stream: std::net::TcpStream,
    head: &'static str,
    tail: &'static str,
    pause: Duration,
) {
    let Ok(clone) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(clone);
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) if line == "\r\n" => break,
            Ok(_) => {}
        }
    }
    let head_ok = write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{head}"
    )
    .and_then(|()| stream.flush());
    if head_ok.is_err() {
        return;
    }
    std::thread::sleep(pause);
    // The client may have cancelled; a failed write just ends this thread.
    let _ = write!(stream, "{tail}");
    let _ = stream.flush();
}

/// Render the whole app and return the terminal's text view.
fn screen(app: &App, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = match Terminal::new(backend) {
        Ok(terminal) => terminal,
        Err(error) => panic!("failed to create the test terminal: {error}"),
    };
    if let Err(error) = terminal.draw(|frame| view::draw(frame, app)) {
        panic!("failed to draw the app: {error}");
    }
    terminal.backend().to_string()
}

/// Assert the send logged one masked exchange with a 200 outcome.
fn assert_exchange_recorded(app: &App, chat_id: ChatId) {
    let exchanges = match app.store.list_exchanges(chat_id) {
        Ok(exchanges) => exchanges,
        Err(error) => panic!("failed to list exchanges: {error}"),
    };
    assert_eq!(exchanges.len(), 1);
    assert_eq!(exchanges[0].status_code, Some(200));
    assert_eq!(exchanges[0].outcome, Some(Outcome::Ok));
    match app.store.exchange(exchanges[0].id) {
        Ok(Some(exchange)) => {
            assert!(!exchange.request.contains("test-key-0123456789"));
            assert!(exchange.request.contains('…'));
        }
        Ok(None) => panic!("the exchange row disappeared"),
        Err(error) => panic!("failed to load the exchange: {error}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sent_prompt_is_saved_and_the_reply_is_saved_with_usage() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(request_path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(TEXT_FIXTURE),
        )
        .mount(&server)
        .await;

    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_for(&server, "anthropic"), store, chat.id);

    send(&mut harness, "hello");
    drain_until_finished(&mut harness).await;

    let messages = &harness
        .app
        .conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .messages;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].content, "hello");
    let reply = &messages[1];
    assert_eq!(reply.content, "Hello, world");
    assert_eq!(reply.stop_reason.as_deref(), Some("end_turn"));
    assert_eq!(reply.input_tokens, Some(25));
    assert_eq!(reply.output_tokens, Some(12));
    assert_eq!(reply.status, MessageStatus::Ok);

    assert_exchange_recorded(&harness.app, chat.id);

    let requests = match server.received_requests().await {
        Some(requests) => requests,
        None => panic!("the mock server recorded no requests"),
    };
    assert_eq!(requests.len(), 1, "the request must not be retried");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_live_reply_renders_while_streaming() {
    let url = slow_sse_server(1, STREAM_HEAD, STREAM_TAIL, Duration::from_millis(500));
    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_at(&url), store, chat.id);

    send(&mut harness, "hi");
    wait_for_chat_text(&mut harness, chat.id).await;

    let screen = screen(&harness.app, 80, 24);
    assert!(screen.contains("Hello"), "screen:\n{screen}");
    assert!(
        screen.contains("streaming — Esc stops"),
        "screen:\n{screen}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn esc_saves_the_partial_reply_as_stopped() {
    let url = slow_sse_server(1, STREAM_HEAD, STREAM_TAIL, Duration::from_millis(500));
    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_at(&url), store, chat.id);

    send(&mut harness, "hi");
    wait_for_chat_text(&mut harness, chat.id).await;
    assert!(
        harness
            .app
            .live_reply(chat.id)
            .is_some_and(|generation| generation.text == "Hello")
    );

    assert_eq!(harness.app.update(key(KeyCode::Esc)), Vec::new());
    drain_until_finished(&mut harness).await;

    let messages = &harness
        .app
        .conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .messages;
    assert_eq!(messages[1].status, MessageStatus::Stopped);
    assert_eq!(messages[1].content, "Hello");
    assert!(harness.app.live_reply(chat.id).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switching_chats_keeps_a_streaming_reply_and_shows_it_afterwards() {
    let url = slow_sse_server(1, STREAM_HEAD, STREAM_TAIL, Duration::from_millis(800));
    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let first = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let second = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_at(&url), store, first.id);

    send(&mut harness, "hi");
    wait_for_chat_text(&mut harness, first.id).await;

    switch_to(&mut harness, second.id);
    assert!(
        harness
            .app
            .live_reply(first.id)
            .is_some_and(|generation| generation.text == "Hello"),
        "the buffer must survive leaving the chat"
    );

    switch_to(&mut harness, first.id);
    let partial = screen(&harness.app, 80, 24);
    assert!(partial.contains("Hello"), "screen:\n{partial}");
    assert!(
        partial.contains("streaming — Esc stops"),
        "screen:\n{partial}"
    );

    switch_to(&mut harness, second.id);
    drain_until_finished(&mut harness).await;

    switch_to(&mut harness, first.id);
    let messages = &harness
        .app
        .conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .messages;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].content, "Hello, world");
    assert!(harness.app.live_reply(first.id).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_chats_stream_at_once_through_the_app() {
    let url = slow_sse_server(2, STREAM_HEAD, STREAM_TAIL, Duration::from_millis(600));
    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let first = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let second = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_at(&url), store, first.id);

    send(&mut harness, "one");
    wait_for_chat_text(&mut harness, first.id).await;
    switch_to(&mut harness, second.id);

    send(&mut harness, "two");
    wait_for_chat_text(&mut harness, second.id).await;
    assert!(harness.app.live_reply(first.id).is_some());
    assert!(harness.app.live_reply(second.id).is_some());

    drain_until_finished(&mut harness).await;
    drain_until_finished(&mut harness).await;

    let second_messages = &harness
        .app
        .conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .messages;
    assert_eq!(second_messages[0].content, "two");
    assert_eq!(second_messages[1].content, "Hello, world");

    switch_to(&mut harness, first.id);
    let first_messages = &harness
        .app
        .conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .messages;
    assert_eq!(first_messages[0].content, "one");
    assert_eq!(first_messages[1].content, "Hello, world");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http_error_is_saved_as_an_error_reply_and_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(request_path("/v1/messages"))
        .respond_with(ResponseTemplate::new(400).set_body_string("{\"error\":\"bad request\"}"))
        .mount(&server)
        .await;

    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_for(&server, "anthropic"), store, chat.id);

    send(&mut harness, "hello");
    drain_until_finished(&mut harness).await;

    let messages = &harness
        .app
        .conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .messages;
    assert_eq!(messages[1].status, MessageStatus::Error);
    assert!(
        messages[1]
            .content
            .contains("HTTP 400: {\"error\":\"bad request\"}"),
        "content: {}",
        messages[1].content
    );
    let screen = screen(&harness.app, 80, 24);
    assert!(screen.contains("HTTP 400"), "screen:\n{screen}");
    assert!(screen.contains("error"), "screen:\n{screen}");

    let requests = match server.received_requests().await {
        Some(requests) => requests,
        None => panic!("the mock server recorded no requests"),
    };
    assert_eq!(requests.len(), 1, "an error must not be retried");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn f5_refuses_to_preview_a_streaming_chat() {
    let url = slow_sse_server(1, STREAM_HEAD, STREAM_TAIL, Duration::from_millis(500));
    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_at(&url), store, chat.id);

    send(&mut harness, "hi");
    wait_for_chat_text(&mut harness, chat.id).await;

    assert!(harness.app.update(key(KeyCode::F(5))).is_empty());
    assert!(harness.app.screen().is_none());
    let status = harness.app.status().unwrap_or_default();
    assert!(status.contains("already replying"), "status: {status}");

    harness.app.update(key(KeyCode::Esc));
    drain_until_finished(&mut harness).await;
}

#[test]
fn enter_without_a_chat_reports_it_and_writes_nothing() {
    let mut app = App::test_app();
    app.focus = Focus::Prompt;
    for character in "hello".chars() {
        app.update(key(KeyCode::Char(character)));
    }
    let effects = app.update(key(KeyCode::Enter));
    effects::perform(effects, &mut app, &test_context());

    assert!(
        app.status()
            .is_some_and(|status| status.contains("No chat open"))
    );
    match app.store.list_chats() {
        Ok(chats) => assert!(chats.is_empty()),
        Err(error) => panic!("failed to list chats: {error}"),
    }
}

#[test]
fn shift_enter_and_ctrl_j_insert_newlines() {
    let mut app = App::with_conversation(Vec::new());
    app.focus = Focus::Prompt;
    app.set_prompt("first");

    assert_eq!(
        app.update(key_with(KeyCode::Enter, KeyModifiers::SHIFT)),
        Vec::new()
    );
    app.update(key(KeyCode::Char('s')));
    app.update(key(KeyCode::Char('e')));
    app.update(key(KeyCode::Char('c')));
    app.update(key(KeyCode::Char('o')));
    app.update(key(KeyCode::Char('n')));
    app.update(key(KeyCode::Char('d')));
    assert_eq!(app.prompt_text(), "first\nsecond");

    assert_eq!(
        app.update(key_with(KeyCode::Char('j'), KeyModifiers::CONTROL)),
        Vec::new()
    );
    app.update(key(KeyCode::Char('t')));
    app.update(key(KeyCode::Char('h')));
    app.update(key(KeyCode::Char('i')));
    app.update(key(KeyCode::Char('r')));
    app.update(key(KeyCode::Char('d')));
    assert_eq!(app.prompt_text(), "first\nsecond\nthird");

    assert_eq!(app.update(key(KeyCode::Enter)), vec![Effect::Send]);
}

#[test]
fn f4_asks_for_the_external_editor() {
    let mut app = App::test_app();
    assert_eq!(app.update(key(KeyCode::F(4))), vec![Effect::EditPrompt]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changing_the_prompt_file_between_sends_changes_the_request() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(request_path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(TEXT_FIXTURE),
        )
        .mount(&server)
        .await;

    let directory = match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp dir: {error}"),
    };
    let prompt = directory.path().join("prompt.md");
    if let Err(error) = std::fs::write(&prompt, "first prompt") {
        panic!("failed to write the prompt file: {error}");
    }

    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    if let Err(error) = store.set_chat_prompt_path(chat.id, Some(&prompt)) {
        panic!("failed to set the prompt path: {error}");
    }
    let mut harness = harness(config_for(&server, "anthropic"), store, chat.id);

    send(&mut harness, "one");
    drain_until_finished(&mut harness).await;

    if let Err(error) = std::fs::write(&prompt, "second prompt") {
        panic!("failed to rewrite the prompt file: {error}");
    }
    send(&mut harness, "two");
    drain_until_finished(&mut harness).await;

    let requests = match server.received_requests().await {
        Some(requests) => requests,
        None => panic!("the mock server recorded no requests"),
    };
    assert_eq!(requests.len(), 2);
    let mut systems = Vec::new();
    for request in &requests {
        let body: serde_json::Value = match serde_json::from_slice(&request.body) {
            Ok(body) => body,
            Err(error) => panic!("the request body is not JSON: {error}"),
        };
        systems.push(body["system"].clone());
    }
    assert_eq!(systems, vec![json!("first prompt"), json!("second prompt")]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_prompt_file_blocks_the_send_and_shows_the_error() {
    let server = MockServer::start().await;

    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let missing = Path::new("/nonexistent/open-prompts/prompt.md");
    if let Err(error) = store.set_chat_prompt_path(chat.id, Some(missing)) {
        panic!("failed to set the prompt path: {error}");
    }
    let mut harness = harness(config_for(&server, "anthropic"), store, chat.id);

    send(&mut harness, "hello");

    let status = harness.app.status().unwrap_or_default();
    assert!(status.contains("system prompt file"), "status: {status}");
    assert!(status.contains("cannot be read"), "status: {status}");
    assert!(
        harness
            .app
            .conversation()
            .unwrap_or_else(|| panic!("the chat should be open"))
            .messages
            .is_empty(),
        "a blocked send must not save the user message"
    );
    let screen = screen(&harness.app, 80, 24);
    assert!(screen.contains("system prompt file"), "screen:\n{screen}");
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty(),
        "a blocked send must not reach the provider"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_preview_opens_first_and_escape_writes_nothing() {
    let server = MockServer::start().await;

    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_with_preview(&server.uri()), store, chat.id);

    send(&mut harness, "hello");

    assert!(matches!(harness.app.screen(), Some(Screen::Preview(_))));
    assert_eq!(harness.app.prompt_text(), "hello");
    assert!(
        harness
            .app
            .conversation()
            .unwrap_or_else(|| panic!("the chat should be open"))
            .messages
            .is_empty(),
        "the user turn is saved only when the preview is sent"
    );

    harness.app.update(key(KeyCode::Esc));

    assert!(harness.app.screen().is_none());
    assert_eq!(harness.app.prompt_text(), "hello");
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty(),
        "cancelling the preview must not reach the provider"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_previewed_body_is_sent_and_the_exchange_is_edited() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(request_path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(TEXT_FIXTURE),
        )
        .mount(&server)
        .await;

    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_with_preview(&server.uri()), store, chat.id);

    send(&mut harness, "hello");
    let previewed: serde_json::Value = match serde_json::from_str(&preview_body(&harness.app)) {
        Ok(body) => body,
        Err(error) => panic!("the preview body is not JSON: {error}"),
    };

    let effects = harness
        .app
        .update(key_with(KeyCode::Char('s'), KeyModifiers::CONTROL));
    assert_eq!(effects, vec![Effect::Send]);
    effects::perform(effects, &mut harness.app, &harness.context);
    drain_until_finished(&mut harness).await;

    let requests = match server.received_requests().await {
        Some(requests) => requests,
        None => panic!("the mock server recorded no requests"),
    };
    assert_eq!(requests.len(), 1);
    let sent: serde_json::Value = match serde_json::from_slice(&requests[0].body) {
        Ok(body) => body,
        Err(error) => panic!("the sent body is not JSON: {error}"),
    };
    // F6.1: the body the preview showed is the body that was sent.
    assert_eq!(sent, previewed);

    let exchanges = match harness.app.store.list_exchanges(chat.id) {
        Ok(exchanges) => exchanges,
        Err(error) => panic!("failed to list exchanges: {error}"),
    };
    assert_eq!(exchanges.len(), 1);
    assert!(exchanges[0].edited, "a previewed send is logged as edited");

    let messages = &harness
        .app
        .conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .messages;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].content, "hello");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_edited_preview_body_is_sent_as_edited() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(request_path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(TEXT_FIXTURE),
        )
        .mount(&server)
        .await;

    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_with_preview(&server.uri()), store, chat.id);

    send(&mut harness, "hello");
    replace_preview_body(
        &mut harness.app,
        r#"{"model": "claude-opus-5-5", "max_tokens": 77,
            "messages": [{"role": "user", "content": "edited"}], "stream": true}"#,
    );

    let effects = harness
        .app
        .update(key_with(KeyCode::Char('s'), KeyModifiers::CONTROL));
    effects::perform(effects, &mut harness.app, &harness.context);
    drain_until_finished(&mut harness).await;

    let requests = match server.received_requests().await {
        Some(requests) => requests,
        None => panic!("the mock server recorded no requests"),
    };
    assert_eq!(requests.len(), 1);
    let sent: serde_json::Value = match serde_json::from_slice(&requests[0].body) {
        Ok(body) => body,
        Err(error) => panic!("the sent body is not JSON: {error}"),
    };
    // F6.2: an edited body is sent exactly as edited.
    assert_eq!(sent["max_tokens"], json!(77));
    assert_eq!(sent["messages"][0]["content"], json!("edited"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ctrl_k_keeps_the_preview_body_as_params() {
    let server = MockServer::start().await;

    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_with_preview(&server.uri()), store, chat.id);

    send(&mut harness, "hello");
    let mut edited: serde_json::Value = match serde_json::from_str(&preview_body(&harness.app)) {
        Ok(body) => body,
        Err(error) => panic!("the preview body is not JSON: {error}"),
    };
    edited["custom_flag"] = json!(true);
    let text = match serde_json::to_string_pretty(&edited) {
        Ok(text) => text,
        Err(error) => panic!("failed to render the body: {error}"),
    };
    replace_preview_body(&mut harness.app, &text);

    let effects = harness
        .app
        .update(key_with(KeyCode::Char('k'), KeyModifiers::CONTROL));
    assert!(effects.is_empty());
    assert!(harness.app.screen().is_none());
    assert_eq!(harness.app.status(), Some("Params saved"));
    assert!(
        harness
            .app
            .conversation()
            .unwrap_or_else(|| panic!("the chat should be open"))
            .messages
            .is_empty(),
        "keeping params must not send"
    );

    let stored = match harness.app.store.chat(chat.id) {
        Ok(Some(chat)) => chat,
        Ok(None) => panic!("the chat disappeared"),
        Err(error) => panic!("failed to load the chat: {error}"),
    };
    assert_eq!(stored.params.get("custom_flag"), Some(&json!(true)));
    for reserved in ["model", "messages", "system", "stream"] {
        assert!(
            !stored.params.contains_key(reserved),
            "kept the reserved key `{reserved}`"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ctrl_y_copies_a_curl_command_without_the_key() {
    let server = MockServer::start().await;
    let mut config = config_with_preview(&server.uri());
    if let Some(provider) = config.providers.get_mut("anthropic") {
        provider.api_key_env = Some("ANTHROPIC_API_KEY".to_string());
    }
    let mut store = match Store::open_in_memory() {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config, store, chat.id);

    send(&mut harness, "hello");

    let effects = harness
        .app
        .update(key_with(KeyCode::Char('y'), KeyModifiers::CONTROL));
    match effects.as_slice() {
        [Effect::CopyToClipboard { text }] => {
            assert!(text.contains("$ANTHROPIC_API_KEY"), "command: {text}");
            assert!(!text.contains("test-key-0123456789"), "leaked the key");
        }
        other => panic!("expected a clipboard effect, got {other:?}"),
    }
    assert!(matches!(harness.app.screen(), Some(Screen::Preview(_))));
}

/// A fixture image from `tests/fixtures/images`.
fn image_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("images")
        .join(name)
}

/// Attach `path` through the real Ctrl+A dialog.
fn attach_image(harness: &mut Harness, path: &Path) {
    let effects = harness
        .app
        .update(key_with(KeyCode::Char('a'), KeyModifiers::CONTROL));
    assert!(effects.is_empty());
    harness.app.update(Event::Paste(path.display().to_string()));
    harness.app.update(key(KeyCode::Enter));
    assert_eq!(harness.app.pending_images().len(), 1);
}

/// The base64 payload the provider should receive for `path`.
fn expected_image_data(path: &Path) -> String {
    use base64::Engine as _;

    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => panic!("failed to read the fixture: {error}"),
    };
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_attached_image_is_stored_and_sent_as_base64() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(request_path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(TEXT_FIXTURE),
        )
        .mount(&server)
        .await;

    let directory = match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let mut store = match Store::open(&directory.path().join("chats.db")) {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_at(&server.uri()), store, chat.id);
    let path = image_fixture("tiny.png");

    attach_image(&mut harness, &path);
    send(&mut harness, "describe this");
    drain_until_finished(&mut harness).await;

    let requests = match server.received_requests().await {
        Some(requests) => requests,
        None => panic!("the mock server recorded no requests"),
    };
    assert_eq!(requests.len(), 1);
    let sent: serde_json::Value = match serde_json::from_slice(&requests[0].body) {
        Ok(body) => body,
        Err(error) => panic!("the sent body is not JSON: {error}"),
    };
    let data = sent["messages"][0]["content"][0]["source"]["data"]
        .as_str()
        .unwrap_or_else(|| panic!("the first content block is not an image: {sent}"));
    assert_eq!(data, expected_image_data(&path));
    assert!(!sent.to_string().contains("$attachment:"));

    let messages = &harness
        .app
        .conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .messages;
    assert_eq!(messages[0].attachments.len(), 1);
    assert_eq!(messages[0].attachments[0].filename, "tiny.png");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_preview_shows_a_placeholder_and_the_sent_body_has_the_image() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(request_path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(TEXT_FIXTURE),
        )
        .mount(&server)
        .await;

    let directory = match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let mut store = match Store::open(&directory.path().join("chats.db")) {
        Ok(store) => store,
        Err(error) => panic!("failed to open the store: {error}"),
    };
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut harness = harness(config_with_preview(&server.uri()), store, chat.id);
    let path = image_fixture("tiny.png");

    attach_image(&mut harness, &path);
    send(&mut harness, "what is this");

    let previewed = preview_body(&harness.app);
    assert!(previewed.contains("$attachment:"), "preview:\n{previewed}");

    let effects = harness
        .app
        .update(key_with(KeyCode::Char('s'), KeyModifiers::CONTROL));
    assert_eq!(effects, vec![Effect::Send]);
    effects::perform(effects, &mut harness.app, &harness.context);
    drain_until_finished(&mut harness).await;

    let requests = match server.received_requests().await {
        Some(requests) => requests,
        None => panic!("the mock server recorded no requests"),
    };
    let sent: serde_json::Value = match serde_json::from_slice(&requests[0].body) {
        Ok(body) => body,
        Err(error) => panic!("the sent body is not JSON: {error}"),
    };
    assert!(!sent.to_string().contains("$attachment:"));
    assert_eq!(
        sent["messages"][0]["content"][0]["source"]["data"]
            .as_str()
            .unwrap_or_default(),
        expected_image_data(&path)
    );
}
