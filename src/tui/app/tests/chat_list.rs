//! Chat-list tests: picker flows, list commands, search, targets and export.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ratatui::crossterm::event::KeyCode;

use crate::storage::{NewExchange, NewMessage, Store};
use crate::tui::screens::model_picker::PickerPurpose;
use crate::tui::screens::text_input::TextPurpose;

use super::super::{App, Focus, Screen};
use super::{app_with_titles, config_in, create_chat, ctrl, key, run_search, select_title};

#[test]
fn new_chat_uses_the_default_params_and_creates_a_prompt_file() {
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
    let config = config_in(directory.path());
    let defaults = config
        .providers
        .get("anthropic")
        .map(|provider| provider.default_params.clone())
        .unwrap_or_default();
    let store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let mut app = App::test_app_with(config, store, directory.path().to_path_buf());

    app.choose_target(PickerPurpose::NewChat, "anthropic:claude-opus-5-5");

    assert_eq!(app.list.chats.len(), 1);
    let conversation = app
        .conversation()
        .unwrap_or_else(|| panic!("the new chat should be open"));
    assert_eq!(conversation.chat.provider, "anthropic");
    assert_eq!(conversation.chat.model, "claude-opus-5-5");
    assert_eq!(conversation.chat.params, defaults);

    let prompt_path = conversation
        .chat
        .prompt_path
        .clone()
        .unwrap_or_else(|| panic!("a new chat should have a prompt file"));
    assert!(prompt_path.exists(), "missing {}", prompt_path.display());
    assert!(matches!(
        conversation.prompt,
        super::super::PromptState::Present(_)
    ));
}

#[test]
fn new_chat_through_the_picker_creates_and_opens_it() {
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
    let config = config_in(directory.path());
    let store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let mut app = App::test_app_with(config, store, directory.path().to_path_buf());

    app.update(ctrl('n'));
    assert!(matches!(app.screen, Some(Screen::Picker(_))));
    for character in "anthropic:claude-opus-5-5".chars() {
        app.update(key(KeyCode::Char(character)));
    }
    app.update(key(KeyCode::Enter));

    assert!(app.screen.is_none());
    assert_eq!(app.list.chats.len(), 1);
    assert_eq!(
        app.conversation()
            .map(|conversation| conversation.chat.model.as_str()),
        Some("claude-opus-5-5")
    );
}

#[test]
fn picker_keys_filter_and_recover_after_backspace() {
    let mut app = App::test_app();
    app.update(ctrl('n'));

    // No entry matches, so Enter keeps the picker open with an explanation.
    for character in "zzz".chars() {
        app.update(key(KeyCode::Char(character)));
    }
    app.update(key(KeyCode::Enter));
    assert!(matches!(app.screen(), Some(Screen::Picker(_))));

    // Backspace widens the filter again; the arrows stay inside the list.
    for _ in 0..3 {
        app.update(key(KeyCode::Backspace));
    }
    app.update(key(KeyCode::Down));
    app.update(key(KeyCode::Up));
    app.update(key(KeyCode::Enter));

    assert!(app.screen.is_none());
    assert_eq!(app.list.chats.len(), 1);
    assert_eq!(
        app.conversation()
            .map(|conversation| conversation.chat.model.as_str()),
        Some("claude-opus-5-5")
    );
}

#[test]
fn escape_closes_the_picker_without_creating_a_chat() {
    let mut app = App::test_app();
    app.update(ctrl('n'));
    assert!(matches!(app.screen, Some(Screen::Picker(_))));

    app.update(key(KeyCode::Esc));

    assert!(app.screen.is_none());
    assert!(app.list.chats.is_empty());
}

#[test]
fn next_unread_chat_opens_below_the_open_one_and_wraps() {
    let mut app = app_with_titles(&["First", "Second", "Third"]);
    let top = app.list.chats[0].id;
    let middle = app.list.chats[1].id;
    let bottom = app.list.chats[2].id;
    app.open_chat(middle);
    app.set_unread_for_test(bottom);
    app.set_unread_for_test(top);

    app.next_unread_chat();
    assert_eq!(
        app.conversation().map(|conversation| conversation.chat.id),
        Some(bottom)
    );
    assert!(!app.is_unread(bottom));

    app.next_unread_chat();
    assert_eq!(
        app.conversation().map(|conversation| conversation.chat.id),
        Some(top)
    );
    assert!(!app.is_unread(top));
}

#[test]
fn enter_opens_the_selected_chat_and_loads_its_messages() {
    let mut app = app_with_titles(&["First", "Second"]);
    let chat_id = app.list.chats[0].id;
    app.store
        .append_message(chat_id, &NewMessage::user("hello".to_string()), &[])
        .unwrap_or_else(|error| panic!("failed to append a message: {error}"));

    app.update(key(KeyCode::Enter));

    let conversation = app
        .conversation()
        .unwrap_or_else(|| panic!("the chat should be open"));
    assert_eq!(conversation.chat.id, chat_id);
    assert_eq!(conversation.messages.len(), 1);
    assert_eq!(conversation.messages[0].content, "hello");
    assert_eq!(app.focus, Focus::Conversation);
}

#[test]
fn rename_changes_the_store_and_the_open_chat() {
    let mut app = app_with_titles(&["Old"]);
    select_title(&mut app, "Old");
    app.open_chat(app.list.chats[0].id);

    app.open_rename();
    assert!(matches!(app.screen, Some(Screen::Text(_))));
    app.apply_text(TextPurpose::RenameChat, "New name");

    assert_eq!(app.list.chats[0].title, "New name");
    assert_eq!(
        app.conversation()
            .map(|conversation| conversation.chat.title.as_str()),
        Some("New name")
    );
}

#[test]
fn rename_dialog_keys_edit_at_the_cursor_through_update() {
    let mut app = app_with_titles(&["Old"]);
    select_title(&mut app, "Old");
    app.update(key(KeyCode::Char('r')));
    assert!(matches!(app.screen(), Some(Screen::Text(_))));

    app.update(key(KeyCode::Home));
    app.update(key(KeyCode::Delete));
    app.update(key(KeyCode::End));
    app.update(key(KeyCode::Backspace));
    app.update(key(KeyCode::Char('X')));
    app.update(key(KeyCode::Enter));

    assert!(app.screen().is_none());
    assert_eq!(app.list.chats[0].title, "lX");
}

#[test]
fn escape_cancels_the_rename_dialog_through_update() {
    let mut app = app_with_titles(&["Old"]);
    select_title(&mut app, "Old");
    app.update(key(KeyCode::Char('r')));
    app.update(key(KeyCode::Char('X')));
    app.update(key(KeyCode::Esc));

    assert!(app.screen().is_none());
    assert_eq!(app.list.chats[0].title, "Old");
}

#[test]
fn pinning_puts_the_chat_first() {
    let mut app = app_with_titles(&["First", "Second"]);
    select_title(&mut app, "First");

    app.update(key(KeyCode::Char('p')));

    assert_eq!(app.list.chats[0].title, "First");
    assert!(app.list.chats[0].pinned);
}

#[test]
fn duplicate_asks_and_can_copy_settings_without_history() {
    let mut app = app_with_titles(&["Original"]);
    let original = app.list.chats[0].id;
    app.store
        .append_message(original, &NewMessage::user("hello".to_string()), &[])
        .unwrap_or_else(|error| panic!("failed to append a message: {error}"));

    app.update(key(KeyCode::Char('c')));
    // The dialog opens first; `n` chooses settings only.
    app.update(key(KeyCode::Char('n')));

    assert_eq!(app.list.chats.len(), 2);
    let copy = app
        .list
        .chats
        .iter()
        .find(|chat| chat.title == "Original (copy)")
        .unwrap_or_else(|| panic!("the copy should be listed"));
    let messages = app
        .store
        .messages(copy.id)
        .unwrap_or_else(|error| panic!("failed to load messages: {error}"));
    assert!(messages.is_empty());
    assert_eq!(
        app.conversation().map(|conversation| conversation.chat.id),
        Some(copy.id)
    );
}

#[test]
fn duplicate_can_copy_the_history() {
    let mut app = app_with_titles(&["Original"]);
    let original = app.list.chats[0].id;
    app.store
        .append_message(original, &NewMessage::user("remember me".to_string()), &[])
        .unwrap_or_else(|error| panic!("failed to append a message: {error}"));

    app.update(key(KeyCode::Char('c')));
    app.update(key(KeyCode::Char('y')));

    let copy = app
        .list
        .chats
        .iter()
        .find(|chat| chat.title == "Original (copy)")
        .unwrap_or_else(|| panic!("the copy should be listed"));
    let messages = app
        .store
        .messages(copy.id)
        .unwrap_or_else(|error| panic!("failed to load messages: {error}"));
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].content, "remember me");
}

#[test]
fn deleting_needs_confirmation_and_removes_the_chat() {
    let mut app = app_with_titles(&["Delete me"]);
    select_title(&mut app, "Delete me");

    app.update(key(KeyCode::Char('d')));
    assert!(matches!(app.screen, Some(Screen::Confirm(_))));
    assert_eq!(app.list.chats.len(), 1);

    app.update(key(KeyCode::Char('y')));

    assert!(app.screen.is_none());
    assert!(app.list.chats.is_empty());
    assert!(app.store.list_chats().unwrap_or_default().is_empty());
}

#[test]
fn delete_chat_dialog_singularizes_one_message_and_one_exchange() {
    let mut app = app_with_titles(&["Delete me"]);
    select_title(&mut app, "Delete me");
    let chat_id = app.list.chats[0].id;
    app.store
        .append_message(chat_id, &NewMessage::user("hello".to_string()), &[])
        .unwrap_or_else(|error| panic!("failed to append a message: {error}"));
    app.store
        .start_exchange(&NewExchange {
            chat_id,
            message_id: None,
            request: "{}".to_string(),
            edited: false,
        })
        .unwrap_or_else(|error| panic!("failed to start an exchange: {error}"));

    app.update(key(KeyCode::Char('d')));
    let message = match app.screen() {
        Some(Screen::Confirm(confirm)) => confirm.message().to_string(),
        _ => panic!("expected the delete dialog"),
    };
    assert_eq!(
        message,
        "Delete \"Delete me\"?\nThis removes 1 message and 1 exchange."
    );
}

#[test]
fn delete_chat_dialog_pluralizes_multiple_messages_and_exchanges() {
    let mut app = app_with_titles(&["Delete me"]);
    select_title(&mut app, "Delete me");
    let chat_id = app.list.chats[0].id;
    for text in ["one", "two"] {
        app.store
            .append_message(chat_id, &NewMessage::user(text.to_string()), &[])
            .unwrap_or_else(|error| panic!("failed to append a message: {error}"));
    }
    for _ in 0..2 {
        app.store
            .start_exchange(&NewExchange {
                chat_id,
                message_id: None,
                request: "{}".to_string(),
                edited: false,
            })
            .unwrap_or_else(|error| panic!("failed to start an exchange: {error}"));
    }

    app.update(key(KeyCode::Char('d')));
    let message = match app.screen() {
        Some(Screen::Confirm(confirm)) => confirm.message().to_string(),
        _ => panic!("expected the delete dialog"),
    };
    assert_eq!(
        message,
        "Delete \"Delete me\"?\nThis removes 2 messages and 2 exchanges."
    );
}

#[test]
fn search_filters_titles_and_message_bodies() {
    let mut app = app_with_titles(&["Alpha", "Beta"]);
    let beta = app
        .list
        .chats
        .iter()
        .find(|chat| chat.title == "Beta")
        .map(|chat| chat.id)
        .unwrap_or_else(|| panic!("Beta should exist"));
    app.store
        .append_message(
            beta,
            &NewMessage::user("the needle is here".to_string()),
            &[],
        )
        .unwrap_or_else(|error| panic!("failed to append a message: {error}"));

    run_search(&mut app, "needle");

    assert_eq!(app.list.chats.len(), 1);
    assert_eq!(app.list.chats[0].title, "Beta");
}

#[test]
fn search_waits_for_the_debounce_before_querying() {
    let mut app = app_with_titles(&["Alpha"]);
    app.update(ctrl('f'));
    app.update(key(KeyCode::Char('a')));
    assert_eq!(app.list.chats.len(), 1);

    app.refresh_due_search(std::time::Instant::now() + Duration::from_secs(1));
    assert_eq!(app.search(), "a");
}

#[test]
fn changing_the_target_updates_the_store_and_keeps_the_chat() {
    let mut config = config_in(Path::new("/nonexistent"));
    if let Some(provider) = config.providers.get_mut("openai") {
        provider.api_key = Some("test-key-0123456789".to_string());
        provider.api_key_env = None;
    }
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat_id = create_chat(&mut store, "Target");
    let mut app = App::test_app_with(config, store, PathBuf::from("/nonexistent"));
    app.open_chat(chat_id);

    app.choose_target(PickerPurpose::ChangeTarget, "openai:gpt-6.2-sol");
    assert!(matches!(app.screen(), Some(Screen::Confirm(_))));
    app.update(key(KeyCode::Char('k')));

    let chat = app
        .store
        .chat(chat_id)
        .unwrap_or_else(|error| panic!("failed to load the chat: {error}"))
        .unwrap_or_else(|| panic!("the chat should exist"));
    assert_eq!(chat.provider, "openai");
    assert_eq!(chat.model, "gpt-6.2-sol");
    assert_eq!(
        app.conversation()
            .map(|conversation| conversation.chat.model.as_str()),
        Some("gpt-6.2-sol")
    );
}

#[test]
fn exporting_writes_markdown_and_json() {
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat_id = create_chat(&mut store, "My Chat");
    store
        .append_message(chat_id, &NewMessage::user("hello".to_string()), &[])
        .unwrap_or_else(|error| panic!("failed to append a message: {error}"));
    let app = App::test_app_with(
        crate::test_support::test_config("anthropic"),
        store,
        directory.path().to_path_buf(),
    );

    let payload = app
        .export_payload(chat_id)
        .unwrap_or_else(|error| panic!("failed to build the export: {error}"));
    let (markdown, json) = super::super::export::write(payload, directory.path())
        .unwrap_or_else(|error| panic!("failed to write the export: {error}"));
    let markdown_text = std::fs::read_to_string(&markdown)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", markdown.display()));
    let json_text = std::fs::read_to_string(&json)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", json.display()));
    assert!(markdown_text.contains("My Chat"));
    assert!(markdown_text.contains("hello"));
    assert!(json_text.contains("\"title\": \"My Chat\""));
}

#[test]
fn the_first_run_notice_names_the_environment_variables() {
    let mut config = crate::config::Config::with_defaults(Path::new("/nonexistent"));
    for provider in config.providers.values_mut() {
        provider.api_key = None;
        provider.local = false;
        provider.enabled = true;
        // Use names that cannot be set in the test environment: a developer's
        // real API key must not make a provider look configured here.
        provider.api_key_env = Some(format!(
            "OPEN_PROMPTS_UNSET_{}",
            provider.name.to_uppercase()
        ));
    }
    let store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let app = App::test_app_with(config, store, PathBuf::from("/nonexistent"));

    let status = app.status().unwrap_or_default();
    assert!(
        status.contains("OPEN_PROMPTS_UNSET_ANTHROPIC"),
        "status: {status}"
    );
    assert!(
        status.contains("OPEN_PROMPTS_UNSET_OPENAI"),
        "status: {status}"
    );
}

#[test]
fn models_loaded_reaches_the_open_picker() {
    let mut app = App::test_app();
    app.update(ctrl('n'));
    assert!(matches!(app.screen, Some(Screen::Picker(_))));

    app.models_loaded("anthropic".to_string(), Ok(vec!["claude-new".to_string()]));

    let Some(Screen::Picker(picker)) = &app.screen else {
        panic!("the picker should still be open");
    };
    assert!(picker.contains("anthropic:claude-new"));
}

#[test]
fn the_export_shortcut_asks_for_the_selected_chat() {
    let mut app = app_with_titles(&["Effect export"]);
    select_title(&mut app, "Effect export");
    let chat_id = app.list.chats[0].id;

    let effects = app.update(key(KeyCode::Char('x')));

    assert!(matches!(
        effects.as_slice(),
        [crate::tui::effects::Effect::ExportChat { chat_id: asked }] if *asked == chat_id
    ));
}
