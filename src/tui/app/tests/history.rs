//! Message selection, editing, regeneration and deletion through `update()`.

use std::path::PathBuf;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use wiremock::matchers::{method, path as request_path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::storage::{ChatId, MessageId, NewExchange, NewMessage, Store};
use crate::test_support::{chat_for, test_config};
use crate::tui::effects::{self, Effect};
use crate::tui::view;

use super::super::{App, Focus, Screen};
use super::send::{TEXT_FIXTURE, config_at, drain_until_finished, harness};

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ctrl(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::CONTROL))
}

fn append_user(store: &mut Store, chat: ChatId, text: &str) -> MessageId {
    store
        .append_message(chat, &NewMessage::user(text.to_string()), &[])
        .unwrap_or_else(|error| panic!("failed to append a user message: {error}"))
}

fn append_reply(store: &mut Store, chat: ChatId, text: &str) -> MessageId {
    store
        .append_message(
            chat,
            &NewMessage::assistant(
                text.to_string(),
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
            &[],
        )
        .unwrap_or_else(|error| panic!("failed to append a reply: {error}"))
}

fn app_over(store: Store, chat: ChatId) -> App {
    let mut app = App::test_app_with(
        test_config("anthropic"),
        store,
        PathBuf::from("/nonexistent"),
    );
    app.open_chat(chat);
    app.focus = Focus::Conversation;
    app
}

fn confirm_message(app: &App) -> String {
    match app.screen() {
        Some(Screen::Confirm(confirm)) => confirm.message().to_string(),
        _ => panic!("the confirmation should be open"),
    }
}

fn history_store() -> (Store, ChatId, [MessageId; 4]) {
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let first = append_user(&mut store, chat.id, "first");
    let first_reply = append_reply(&mut store, chat.id, "old reply");
    let second = append_user(&mut store, chat.id, "second");
    let second_reply = append_reply(&mut store, chat.id, "old second");
    (store, chat.id, [first, first_reply, second, second_reply])
}

fn conversation_messages(app: &App) -> Vec<(String, i64)> {
    app.conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .messages
        .iter()
        .map(|message| (message.content.clone(), message.position))
        .collect()
}

#[test]
fn ctrl_up_and_down_move_the_message_selection() {
    let (store, chat_id, [first, first_reply, second, _]) = history_store();
    let mut app = app_over(store, chat_id);

    app.update(ctrl(KeyCode::Down));
    assert_eq!(app.selected_message_id(), Some(first));

    app.update(ctrl(KeyCode::Down));
    assert_eq!(app.selected_message_id(), Some(first_reply));

    app.update(ctrl(KeyCode::Up));
    assert_eq!(app.selected_message_id(), Some(first));

    // The prompt keeps typing, but Ctrl+Up/Down still selects.
    app.focus = Focus::Prompt;
    app.update(ctrl(KeyCode::Down));
    assert_eq!(app.selected_message_id(), Some(first_reply));
    app.update(ctrl(KeyCode::Down));
    assert_eq!(app.selected_message_id(), Some(second));
}

#[test]
fn editing_a_user_message_asks_with_the_right_later_count() {
    let (store, chat_id, [_, _, second, _]) = history_store();
    let mut app = app_over(store, chat_id);
    app.view.selected_message = Some(second);

    app.update(key(KeyCode::Char('e')));
    assert_eq!(app.focus, Focus::Prompt);
    assert_eq!(app.prompt_text(), "second");

    app.update(key(KeyCode::Enter));
    let message = confirm_message(&app);
    assert!(
        message.contains("1 later message"),
        "confirmation:\n{message}"
    );

    // Cancelling leaves the edit loaded and the store untouched.
    app.update(key(KeyCode::Esc));
    assert!(app.screen().is_none());
    assert_eq!(app.prompt_text(), "second");
    assert_eq!(conversation_messages(&app).len(), 4);
}

#[test]
fn regenerating_asks_for_the_reply_and_every_later_message() {
    let (store, chat_id, [_, reply, _, _]) = history_store();
    let mut app = app_over(store, chat_id);
    app.view.selected_message = Some(reply);

    app.update(key(KeyCode::Char('r')));
    let message = confirm_message(&app);
    assert!(message.contains("3 messages"), "confirmation:\n{message}");

    app.update(key(KeyCode::Esc));
    assert!(app.screen().is_none());
    assert_eq!(conversation_messages(&app).len(), 4);
}

#[test]
fn editing_a_reply_changes_the_next_request_and_only_its_cache() {
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let user_id = append_user(&mut store, chat.id, "question");
    let reply_id = append_reply(&mut store, chat.id, "old answer");
    let mut app = app_over(store, chat.id);
    app.view.selected_message = Some(reply_id);
    app.cache_markdown(user_id, 80, crate::tui::markdown::Rendered::plain("user"));
    app.cache_markdown(reply_id, 80, crate::tui::markdown::Rendered::plain("reply"));
    app.cache_markdown(reply_id, 40, crate::tui::markdown::Rendered::plain("reply"));
    assert_eq!(app.cached_entries(), 3);

    app.update(key(KeyCode::Char('e')));
    assert_eq!(app.prompt_text(), "old answer");
    app.set_prompt("new answer");
    assert_eq!(app.update(key(KeyCode::Enter)), Vec::new());

    assert!(app.screen().is_none());
    let messages = match app.conversation() {
        Some(conversation) => &conversation.messages,
        None => panic!("the chat should be open"),
    };
    assert_eq!(messages[1].content, "new answer");
    assert!(messages[1].edited);
    assert!(messages[1].native.is_none());
    assert_eq!(
        app.cached_entries(),
        1,
        "only the edited reply is invalidated"
    );
    assert!(app.cached_markdown(user_id, 80).is_some());

    let wire = crate::engine::assemble_request(app.config(), &app.store, &chat, None)
        .unwrap_or_else(|error| panic!("failed to assemble the request: {error}"));
    let body = wire.body.to_string();
    assert!(body.contains("new answer"), "body:\n{body}");
    assert!(!body.contains("old answer"), "body:\n{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacing_a_user_message_sends_the_edited_history() {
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

    let (store, chat_id, [_, _, second, _]) = history_store();
    let mut harness = harness(config_at(&server.uri()), store, chat_id);
    harness.app.focus = Focus::Conversation;
    harness.app.view.selected_message = Some(second);

    harness.app.update(key(KeyCode::Char('e')));
    harness.app.set_prompt("edited second");
    assert!(harness.app.update(key(KeyCode::Enter)).is_empty());
    assert!(confirm_message(&harness.app).contains("1 later message"));

    let effects = harness.app.update(key(KeyCode::Enter));
    effects::perform(effects, &mut harness.app, &harness.context);
    drain_until_finished(&mut harness).await;

    assert_eq!(
        conversation_messages(&harness.app),
        vec![
            ("first".to_string(), 0),
            ("old reply".to_string(), 1),
            ("edited second".to_string(), 2),
            ("Hello, world".to_string(), 3),
        ]
    );

    let requests = server
        .received_requests()
        .await
        .unwrap_or_else(|| panic!("the mock server recorded no requests"));
    let body = String::from_utf8(requests[0].body.clone())
        .unwrap_or_else(|error| panic!("the request body was not UTF-8: {error}"));
    assert!(body.contains("edited second"), "body:\n{body}");
    assert!(!body.contains("old second"), "body:\n{body}");
    assert!(body.contains("old reply"), "body:\n{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_previewed_user_edit_still_confirms_before_sending() {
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

    let (store, chat_id, [_, _, second, _]) = history_store();
    let mut config = config_at(&server.uri());
    config.settings.preview_before_send = true;
    let mut harness = harness(config, store, chat_id);
    harness.app.focus = Focus::Conversation;
    harness.app.view.selected_message = Some(second);

    harness.app.update(key(KeyCode::Char('e')));
    harness.app.set_prompt("edited second");
    assert!(harness.app.update(key(KeyCode::Enter)).is_empty());
    assert!(matches!(harness.app.screen(), Some(Screen::Preview(_))));

    // Ctrl+S sends the preview, which must still ask before deleting.
    harness.app.update(ctrl(KeyCode::Char('s')));
    assert!(confirm_message(&harness.app).contains("1 later message"));

    let effects = harness.app.update(key(KeyCode::Enter));
    effects::perform(effects, &mut harness.app, &harness.context);
    drain_until_finished(&mut harness).await;

    assert_eq!(
        conversation_messages(&harness.app),
        vec![
            ("first".to_string(), 0),
            ("old reply".to_string(), 1),
            ("edited second".to_string(), 2),
            ("Hello, world".to_string(), 3),
        ]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn regenerating_a_reply_keeps_only_the_history_before_it() {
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

    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    append_user(&mut store, chat.id, "question");
    let reply = append_reply(&mut store, chat.id, "old answer");
    append_user(&mut store, chat.id, "follow-up");
    let mut harness = harness(config_at(&server.uri()), store, chat.id);
    harness.app.focus = Focus::Conversation;
    harness.app.view.selected_message = Some(reply);

    harness.app.update(key(KeyCode::Char('r')));
    assert!(confirm_message(&harness.app).contains("2 messages"));
    let effects = harness.app.update(key(KeyCode::Enter));
    effects::perform(effects, &mut harness.app, &harness.context);
    drain_until_finished(&mut harness).await;

    assert_eq!(
        conversation_messages(&harness.app),
        vec![("question".to_string(), 0), ("Hello, world".to_string(), 1),]
    );

    let requests = server
        .received_requests()
        .await
        .unwrap_or_else(|| panic!("the mock server recorded no requests"));
    let body = String::from_utf8(requests[0].body.clone())
        .unwrap_or_else(|error| panic!("the request body was not UTF-8: {error}"));
    assert!(body.contains("question"), "body:\n{body}");
    assert!(!body.contains("old answer"), "body:\n{body}");
    assert!(!body.contains("follow-up"), "body:\n{body}");
}

#[test]
fn deleting_a_message_renumbers_and_copying_returns_its_text() {
    let (store, chat_id, [_, reply, third, _]) = history_store();
    let mut app = app_over(store, chat_id);
    app.view.selected_message = Some(reply);

    app.update(key(KeyCode::Char('d')));
    assert!(confirm_message(&app).contains("2 later messages"));
    assert_eq!(app.update(key(KeyCode::Enter)), Vec::new());
    assert_eq!(
        conversation_messages(&app),
        vec![
            ("first".to_string(), 0),
            ("second".to_string(), 1),
            ("old second".to_string(), 2),
        ]
    );

    app.view.selected_message = Some(third);
    assert_eq!(
        app.update(key(KeyCode::Char('y'))),
        vec![Effect::CopyToClipboard {
            text: "second".to_string(),
            selection: false,
        }]
    );
}

#[test]
fn l_opens_the_selected_reply_exchange() {
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    append_user(&mut store, chat.id, "question");
    let reply = append_reply(&mut store, chat.id, "answer");
    let exchange = store
        .start_exchange(&NewExchange {
            chat_id: chat.id,
            message_id: Some(reply),
            request:
                "{\"method\":\"POST\",\"url\":\"https://example.test\",\"headers\":[],\"body\":{}}"
                    .to_string(),
            edited: false,
        })
        .unwrap_or_else(|error| panic!("failed to start an exchange: {error}"));
    let mut app = app_over(store, chat.id);
    app.view.selected_message = Some(reply);

    assert_eq!(app.update(key(KeyCode::Char('l'))), Vec::new());
    assert!(matches!(app.screen(), Some(Screen::ExchangeLog(_))));

    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend)
        .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
    terminal
        .draw(|frame| view::draw(frame, &app))
        .unwrap_or_else(|error| panic!("failed to draw the app: {error}"));
    let screen = terminal.backend().to_string();
    assert!(screen.contains("Response"), "screen:\n{screen}");
    assert!(
        screen.contains(&exchange.to_string()),
        "the detail should show exchange {exchange}:\n{screen}"
    );
}
