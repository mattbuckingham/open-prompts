//! Image chips, the attach dialog and the paste offer.

use std::path::{Path, PathBuf};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event, KeyCode};
use tempfile::{TempDir, tempdir};

use crate::storage::{ChatId, MessageId, NewMessage, Store};
use crate::tui::effects::Effect;
use crate::tui::view;

use super::super::{App, Focus, Screen};
use super::{create_chat, ctrl, key};

/// A fixture image from `tests/fixtures/images`.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("images")
        .join(name)
}

/// An app over a file-backed store, with one open chat and a configurable warning limit.
fn image_app(directory: &TempDir, warn_bytes: u64) -> App {
    let mut store = Store::open(&directory.path().join("chats.db"))
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat_id = create_chat(&mut store, "Images");
    let mut config = crate::test_support::test_config("anthropic");
    config.settings.image_warn_bytes = warn_bytes;
    let mut app = App::test_app_with(config, store, directory.path().to_path_buf());
    app.open_chat(chat_id);
    app.focus = Focus::Prompt;
    app
}

/// Attach `path` through Ctrl+A, a pasted path and Enter.
fn attach_via_dialog(app: &mut App, path: &Path) {
    app.update(ctrl('a'));
    assert!(matches!(app.screen(), Some(Screen::AttachPath(_))));
    app.update(Event::Paste(path.display().to_string()));
    app.update(key(KeyCode::Enter));
}

/// Store one user message, reopen the chat and select it for editing.
fn open_user_message(app: &mut App, text: &str) -> (ChatId, MessageId) {
    let chat_id = app
        .conversation()
        .unwrap_or_else(|| panic!("the test chat should be open"))
        .chat
        .id;
    let id = app
        .store
        .append_message(chat_id, &NewMessage::user(text.to_string()))
        .unwrap_or_else(|error| panic!("failed to append a message: {error}"));
    app.open_chat(chat_id);
    (chat_id, id)
}

/// Render the whole app and return the terminal's text view.
fn render(app: &App) -> String {
    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend)
        .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
    terminal
        .draw(|frame| view::draw(frame, app))
        .unwrap_or_else(|error| panic!("failed to draw the app: {error}"));
    terminal.backend().to_string()
}

#[test]
fn attaching_an_image_adds_a_chip_and_delete_removes_it() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let mut app = image_app(&directory, 5_000_000);

    attach_via_dialog(&mut app, &fixture("tiny.png"));

    assert_eq!(app.pending_images().len(), 1);
    assert!(
        app.status().unwrap_or_default().contains("Attached"),
        "status: {:?}",
        app.status()
    );
    let screen = render(&app);
    assert!(screen.contains("tiny.png"), "screen:\n{screen}");
    assert!(screen.contains("2×3"), "screen:\n{screen}");

    app.update(key(KeyCode::Tab));
    assert_eq!(app.focus(), Focus::Attachments);
    app.update(key(KeyCode::Delete));

    assert!(app.pending_images().is_empty());
    assert_eq!(app.focus(), Focus::Prompt);
    assert!(app.status().unwrap_or_default().contains("Removed"));
}

#[test]
fn switching_chats_drops_the_pending_chips() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let mut app = image_app(&directory, 5_000_000);
    attach_via_dialog(&mut app, &fixture("tiny.png"));
    let second = create_chat(&mut app.store, "Second");

    app.open_chat(second);

    assert!(app.pending_images().is_empty());
}

#[test]
fn entering_edit_mode_drops_pending_chips() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let mut app = image_app(&directory, 5_000_000);
    let (_chat_id, id) = open_user_message(&mut app, "original");
    attach_via_dialog(&mut app, &fixture("tiny.png"));
    assert_eq!(app.pending_images().len(), 1);

    app.select_message_for_test(Some(id));
    app.update(key(KeyCode::Char('e')));

    assert!(app.editing_role().is_some());
    assert!(app.pending_images().is_empty());
}

#[test]
fn a_user_message_edit_carries_its_attached_image() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let mut app = image_app(&directory, 5_000_000);
    let (chat_id, id) = open_user_message(&mut app, "original");
    app.select_message_for_test(Some(id));
    app.update(key(KeyCode::Char('e')));
    assert!(app.editing_role().is_some());

    attach_via_dialog(&mut app, &fixture("tiny.png"));
    app.set_prompt("changed");
    assert!(app.update(key(KeyCode::Enter)).is_empty());
    assert!(matches!(app.screen(), Some(Screen::Confirm(_))));

    assert_eq!(app.update(key(KeyCode::Char('y'))), vec![Effect::Send]);

    let messages = app
        .store
        .messages(chat_id)
        .unwrap_or_else(|error| panic!("failed to load the messages: {error}"));
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].content, "changed");
    assert_eq!(messages[0].attachments.len(), 1);
    assert_eq!(messages[0].attachments[0].filename, "tiny.png");
}

#[test]
fn attaching_a_non_image_reports_the_error_and_adds_no_chip() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let notes = directory.path().join("notes.txt");
    if let Err(error) = std::fs::write(&notes, "not an image") {
        panic!("failed to write the test file: {error}");
    }
    let mut app = image_app(&directory, 5_000_000);

    attach_via_dialog(&mut app, &notes);

    assert!(app.pending_images().is_empty());
    assert!(
        app.status().unwrap_or_default().contains("not a readable"),
        "status: {:?}",
        app.status()
    );
}

#[test]
fn pasting_an_image_path_offers_to_attach_it() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let mut app = image_app(&directory, 5_000_000);

    app.update(Event::Paste(fixture("tiny.png").display().to_string()));
    assert!(matches!(app.screen(), Some(Screen::Confirm(_))));

    app.update(key(KeyCode::Char('y')));

    assert_eq!(app.pending_images().len(), 1);
    assert!(app.screen().is_none());
}

#[test]
fn cancelling_the_paste_offer_leaves_the_path_in_the_prompt() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let mut app = image_app(&directory, 5_000_000);
    let path = fixture("tiny.png").display().to_string();

    app.update(Event::Paste(path.clone()));
    app.update(key(KeyCode::Esc));

    assert!(app.pending_images().is_empty());
    assert_eq!(app.prompt_text(), path);
}

#[test]
fn a_large_image_asks_before_it_is_sent() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let mut app = image_app(&directory, 1);
    attach_via_dialog(&mut app, &fixture("tiny.png"));

    for character in "hello".chars() {
        app.update(key(KeyCode::Char(character)));
    }
    let effects = app.update(key(KeyCode::Enter));

    assert!(effects.is_empty());
    assert!(matches!(app.screen(), Some(Screen::Confirm(_))));
    assert_eq!(app.update(key(KeyCode::Char('y'))), vec![Effect::Send]);
}
