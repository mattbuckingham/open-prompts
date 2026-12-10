//! Params editor tests: opening, validation and saving.

use std::path::PathBuf;

use ratatui::crossterm::event::KeyCode;

use crate::storage::Store;
use crate::test_support::chat_for;

use super::super::{App, Screen};
use super::{ctrl, key};

/// An app with one stored chat open, and that chat's id.
fn app_with_open_chat() -> (App, i64) {
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut app = App::test_app_with(
        crate::test_support::test_config("anthropic"),
        store,
        PathBuf::from("/nonexistent"),
    );
    app.open_chat(chat.id);
    (app, chat.id)
}

/// Load one chat from the app's store.
fn stored_chat(app: &App, id: i64) -> crate::storage::Chat {
    match app.store.chat(id) {
        Ok(Some(chat)) => chat,
        Ok(None) => panic!("the chat disappeared"),
        Err(error) => panic!("failed to load the chat: {error}"),
    }
}

/// Replace the open params editor's document.
fn replace_editor_text(app: &mut App, text: &str) {
    match app.screen_mut_for_test() {
        Some(Screen::Params(editor)) => editor.replace_text(text),
        _ => panic!("the params editor should be open"),
    }
}

#[test]
fn ctrl_t_opens_the_params_editor() {
    let mut app = App::test_app();
    assert!(app.update(ctrl('t')).is_empty());
    assert!(
        app.status()
            .is_some_and(|status| status.contains("No chat open"))
    );

    let (mut app, _) = app_with_open_chat();
    assert!(app.update(ctrl('t')).is_empty());
    assert!(matches!(app.screen(), Some(Screen::Params(_))));

    assert!(app.update(key(KeyCode::Esc)).is_empty());
    assert!(app.screen().is_none());
}

#[test]
fn saving_params_keeps_unknown_fields() {
    let (mut app, chat_id) = app_with_open_chat();
    app.update(ctrl('t'));
    replace_editor_text(
        &mut app,
        r#"{"params": {"max_tokens": 123, "custom_flag": {"on": true}},
            "headers": {"x-chat": "yes"}}"#,
    );

    assert!(app.update(ctrl('s')).is_empty());
    assert!(app.screen().is_none());
    assert_eq!(app.status(), Some("Params saved"));

    let stored = stored_chat(&app, chat_id);
    assert_eq!(
        stored.params.get("max_tokens"),
        Some(&serde_json::json!(123))
    );
    assert_eq!(
        stored.params.get("custom_flag"),
        Some(&serde_json::json!({"on": true}))
    );
    assert_eq!(stored.headers.get("x-chat"), Some(&"yes".to_string()));

    // F6.3: request assembly passes the unknown field through unchanged.
    let wire = crate::engine::assemble_request(&app.config, &app.store, &stored, None)
        .unwrap_or_else(|error| panic!("the request should assemble: {error}"));
    assert_eq!(wire.body["custom_flag"], serde_json::json!({"on": true}));
}

#[test]
fn reserved_params_are_refused_with_a_message() {
    let (mut app, chat_id) = app_with_open_chat();
    app.update(ctrl('t'));
    replace_editor_text(&mut app, r#"{"params": {"system": "injected"}}"#);

    assert!(app.update(ctrl('s')).is_empty());
    match app.screen() {
        Some(Screen::Params(editor)) => assert!(
            editor
                .error()
                .is_some_and(|error| error.contains("may not set `system`")),
            "error: {:?}",
            editor.error()
        ),
        _ => panic!("the editor should stay open"),
    }
    assert!(stored_chat(&app, chat_id).params.is_empty());
}

#[test]
fn invalid_json_is_refused_with_a_message() {
    let (mut app, chat_id) = app_with_open_chat();
    app.update(ctrl('t'));
    replace_editor_text(&mut app, "{broken");

    assert!(app.update(ctrl('s')).is_empty());
    match app.screen() {
        Some(Screen::Params(editor)) => assert!(
            editor
                .error()
                .is_some_and(|error| error.contains("Invalid JSON")),
            "error: {:?}",
            editor.error()
        ),
        _ => panic!("the editor should stay open"),
    }
    assert!(stored_chat(&app, chat_id).params.is_empty());
}

#[test]
fn the_preview_toggle_is_saved_for_this_chat_only() {
    let (mut app, chat_id) = app_with_open_chat();
    let other_id = chat_for(&mut app.store, "anthropic", "claude-opus-5-5").id;
    app.update(ctrl('t'));

    app.update(ctrl('p'));
    assert_eq!(app.update(ctrl('s')), Vec::new());
    assert_eq!(stored_chat(&app, chat_id).preview_before_send, Some(true));
    assert_eq!(stored_chat(&app, other_id).preview_before_send, None);
}
