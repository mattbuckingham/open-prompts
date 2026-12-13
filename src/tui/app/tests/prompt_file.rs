//! System prompt file tests: the header's metadata and choosing a file.

use std::fs;
use std::path::{Path, PathBuf};

use ratatui::crossterm::event::KeyCode;

use crate::storage::Store;
use crate::test_support::chat_for;
use crate::tui::action::Action;
use crate::tui::effects::Effect;

use super::super::{App, PromptState, Screen};
use super::{ctrl, key};

#[test]
fn ctrl_e_edits_the_chat_prompt_file() {
    let mut app = App::test_app();
    assert!(app.update(ctrl('e')).is_empty());
    assert!(
        app.status()
            .is_some_and(|status| status.contains("No chat open"))
    );

    let mut app = App::with_conversation(Vec::new());
    assert!(app.update(ctrl('e')).is_empty());
    assert!(
        app.status()
            .is_some_and(|status| status.contains("no system prompt file"))
    );

    let path = PathBuf::from("/prompts/shared.md");
    if let Some(conversation) = &mut app.view.conversation {
        conversation.chat.prompt_path = Some(path.clone());
    }
    assert_eq!(
        app.update(ctrl('e')),
        vec![Effect::EditPromptFile { path: path.clone() }]
    );
}

#[test]
fn the_prompt_header_refreshes_after_the_file_changes() {
    let directory = match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp dir: {error}"),
    };
    let path = directory.path().join("prompt.md");
    if let Err(error) = fs::write(&path, "first") {
        panic!("failed to write the prompt file: {error}");
    }
    let mut app = App::with_conversation(Vec::new());
    if let Some(conversation) = &mut app.view.conversation {
        conversation.chat.prompt_path = Some(path.clone());
    }
    app.refresh_prompt_state();
    assert_eq!(prompt_bytes(&app), 5);

    if let Err(error) = fs::write(&path, "a longer prompt") {
        panic!("failed to rewrite the prompt file: {error}");
    }
    app.refresh_prompt_state();
    assert_eq!(prompt_bytes(&app), 15);
}

#[test]
fn choosing_a_prompt_file_updates_the_chat_and_the_store() {
    let (mut app, chat_id, path, _directory) = app_with_shared_prompt();

    app.set_prompt_file(&path.display().to_string());

    assert_eq!(prompt_path(&app), Some(path.as_path()));
    assert_eq!(stored_prompt_path(&app, chat_id), Some(path));
    assert!(matches!(
        app.conversation()
            .unwrap_or_else(|| panic!("the chat should be open"))
            .prompt,
        PromptState::Present(_)
    ));
}

#[test]
fn clearing_a_prompt_file_updates_the_chat_and_the_store() {
    let (mut app, chat_id, path, _directory) = app_with_shared_prompt();
    app.set_prompt_file(&path.display().to_string());

    app.clear_prompt_file();

    assert!(prompt_path(&app).is_none());
    assert!(stored_prompt_path(&app, chat_id).is_none());
    assert!(matches!(
        app.conversation()
            .unwrap_or_else(|| panic!("the chat should be open"))
            .prompt,
        PromptState::None
    ));
}

#[test]
fn a_missing_prompt_file_is_not_linked() {
    let mut app = App::with_conversation(Vec::new());
    app.set_prompt_file("/nonexistent/open-prompts/prompt.md");

    assert!(
        app.status()
            .is_some_and(|status| status.contains("Cannot use system prompt")),
        "status: {:?}",
        app.status()
    );
    assert!(
        app.conversation()
            .unwrap_or_else(|| panic!("the chat should be open"))
            .chat
            .prompt_path
            .is_none()
    );
}

#[test]
fn choose_prompt_file_opens_the_path_dialog() {
    let mut app = App::with_conversation(Vec::new());
    app.apply(Action::ChoosePromptFile);

    assert!(matches!(app.screen, Some(Screen::Text(_))));
}

#[test]
fn escape_closes_the_prompt_file_dialog() {
    let mut app = App::with_conversation(Vec::new());
    app.apply(Action::ChoosePromptFile);
    assert!(matches!(app.screen, Some(Screen::Text(_))));

    app.update(key(KeyCode::Esc));

    assert!(app.screen.is_none());
}

/// The byte count shown for a present prompt file.
fn prompt_bytes(app: &App) -> u64 {
    match &app
        .conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .prompt
    {
        PromptState::Present(info) => info.bytes,
        other => panic!("expected a present prompt file, got {other:?}"),
    }
}

/// An app with one open chat and a shared prompt file on disk.
///
/// The returned directory keeps the file alive for the test.
fn app_with_shared_prompt() -> (App, i64, PathBuf, tempfile::TempDir) {
    let directory = match tempfile::tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp dir: {error}"),
    };
    let path = directory.path().join("shared.md");
    if let Err(error) = fs::write(&path, "shared") {
        panic!("failed to write the prompt file: {error}");
    }
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
    let mut app = App::test_app_with(
        crate::test_support::test_config("anthropic"),
        store,
        PathBuf::from("/nonexistent"),
    );
    app.open_chat(chat.id);
    (app, chat.id, path, directory)
}

/// The open chat's prompt path.
fn prompt_path(app: &App) -> Option<&Path> {
    app.conversation()
        .unwrap_or_else(|| panic!("the chat should be open"))
        .chat
        .prompt_path
        .as_deref()
}

/// The stored chat's prompt path.
fn stored_prompt_path(app: &App, chat_id: i64) -> Option<PathBuf> {
    match app.store.chat(chat_id) {
        Ok(Some(chat)) => chat.prompt_path,
        Ok(None) => panic!("the chat disappeared"),
        Err(error) => panic!("failed to load the chat: {error}"),
    }
}
