//! Image chips, the attach dialog and the paste offer.

use std::path::{Path, PathBuf};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event, KeyCode};
use tempfile::{TempDir, tempdir};
use wiremock::matchers::{method, path as request_path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::storage::{Attachment, ChatId, MessageId, NewMessage, Store};
use crate::tui::effects::{self, Effect};
use crate::tui::view;

use super::super::{App, Focus, Screen};
use super::send::{TEXT_FIXTURE, config_at, drain_until_finished, harness};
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
        .append_message(chat_id, &NewMessage::user(text.to_string()), &[])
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
fn the_chip_row_and_the_conversation_show_the_same_image_size() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let path = directory.path().join("photo.png");
    let mut bytes = match std::fs::read(fixture("tiny.png")) {
        Ok(bytes) => bytes,
        Err(error) => panic!("failed to read the fixture image: {error}"),
    };
    bytes.resize(4_182, 0);
    if let Err(error) = std::fs::write(&path, &bytes) {
        panic!("failed to write the padded image: {error}");
    }

    let mut store = match Store::open(&directory.path().join("chats.db")) {
        Ok(store) => store,
        Err(error) => panic!("failed to open the test store: {error}"),
    };
    let chat_id = create_chat(&mut store, "Sizes");
    let attachments_dir = store
        .attachments_dir()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| panic!("the file store should have an attachment directory"));
    let image = crate::attachments::import(&path, &attachments_dir)
        .unwrap_or_else(|error| panic!("failed to import the padded image: {error}"));
    let attachment = Attachment {
        sha256: image.sha256,
        mime: image.format.mime().to_string(),
        ext: image.format.ext().to_string(),
        bytes: image.bytes,
        width: Some(image.width),
        height: Some(image.height),
    };
    if let Err(error) = store.append_message(
        chat_id,
        &NewMessage::user("look".to_string()),
        &[(attachment, "photo.png".to_string())],
    ) {
        panic!("failed to append the image message: {error}");
    }

    let mut app = App::test_app_with(
        crate::test_support::test_config("anthropic"),
        store,
        directory.path().to_path_buf(),
    );
    app.open_chat(chat_id);
    app.focus = Focus::Prompt;
    attach_via_dialog(&mut app, &path);

    // One "4 KB" in the sent message's image line and one in the chip.
    let screen = render(&app);
    assert_eq!(screen.matches("4 KB").count(), 2, "screen:\n{screen}");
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

/// A file-backed store with one user message that carries the fixture image.
fn store_with_attached_message(directory: &TempDir) -> (Store, ChatId, MessageId, Attachment) {
    let mut store = Store::open(&directory.path().join("chats.db"))
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat_id = create_chat(&mut store, "Images");
    let attachments_dir = store
        .attachments_dir()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| panic!("the file store should have an attachment directory"));
    let image = crate::attachments::import(&fixture("tiny.png"), &attachments_dir)
        .unwrap_or_else(|error| panic!("failed to import the fixture: {error}"));
    let attachment = Attachment {
        sha256: image.sha256,
        mime: image.format.mime().to_string(),
        ext: image.format.ext().to_string(),
        bytes: image.bytes,
        width: Some(image.width),
        height: Some(image.height),
    };
    let id = store
        .append_message(
            chat_id,
            &NewMessage::user("original".to_string()),
            &[(attachment.clone(), "tiny.png".to_string())],
        )
        .unwrap_or_else(|error| panic!("failed to append the image message: {error}"));
    (store, chat_id, id, attachment)
}

fn test_app_with(directory: &TempDir, warn_bytes: u64, store: Store, chat_id: ChatId) -> App {
    let mut config = crate::test_support::test_config("anthropic");
    config.settings.image_warn_bytes = warn_bytes;
    let mut app = App::test_app_with(config, store, directory.path().to_path_buf());
    app.open_chat(chat_id);
    app
}

fn confirm_text(app: &App) -> String {
    match app.screen() {
        Some(Screen::Confirm(confirm)) => confirm.message().to_string(),
        _ => panic!("a confirmation should be open"),
    }
}

#[test]
fn editing_a_user_message_restores_its_images() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let (store, chat_id, id, attachment) = store_with_attached_message(&directory);
    let mut app = test_app_with(&directory, 5_000_000, store, chat_id);
    app.select_message_for_test(Some(id));

    app.update(key(KeyCode::Char('e')));

    assert_eq!(app.prompt_text(), "original");
    assert_eq!(app.pending_images().len(), 1);
    assert_eq!(app.pending_images()[0].sha256, attachment.sha256);

    // Removing the restored chip before sending drops the image again.
    app.update(key(KeyCode::Tab));
    assert_eq!(app.focus(), Focus::Attachments);
    app.update(key(KeyCode::Delete));
    assert!(app.pending_images().is_empty());
}

#[test]
fn editing_an_assistant_reply_shows_no_chips() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let (mut store, chat_id, _, _) = store_with_attached_message(&directory);
    let reply = store
        .append_message(
            chat_id,
            &NewMessage::assistant(
                "answer".to_string(),
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
            &[],
        )
        .unwrap_or_else(|error| panic!("failed to append a reply: {error}"));
    let mut app = test_app_with(&directory, 5_000_000, store, chat_id);
    app.select_message_for_test(Some(reply));

    app.update(key(KeyCode::Char('e')));

    assert_eq!(app.prompt_text(), "answer");
    assert!(app.pending_images().is_empty());
}

#[test]
fn o_opens_the_selected_messages_stored_image() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let (store, chat_id, id, attachment) = store_with_attached_message(&directory);
    let mut app = test_app_with(&directory, 5_000_000, store, chat_id);
    app.focus = Focus::Conversation;
    app.select_message_for_test(Some(id));

    let effects = app.update(key(KeyCode::Char('o')));

    let path = app
        .store
        .attachment_path(&attachment.sha256, &attachment.ext)
        .unwrap_or_else(|| panic!("the store should have the attachment path"));
    assert_eq!(effects, vec![Effect::OpenImage { path }]);
}

#[test]
fn o_opens_the_highlighted_chip() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let (store, chat_id, id, attachment) = store_with_attached_message(&directory);
    let mut app = test_app_with(&directory, 5_000_000, store, chat_id);
    app.select_message_for_test(Some(id));
    app.update(key(KeyCode::Char('e')));
    assert_eq!(app.pending_images().len(), 1);
    app.update(key(KeyCode::Tab));
    assert_eq!(app.focus(), Focus::Attachments);

    let effects = app.update(key(KeyCode::Char('o')));

    let path = app
        .store
        .attachment_path(&attachment.sha256, &attachment.ext)
        .unwrap_or_else(|| panic!("the store should have the attachment path"));
    assert_eq!(effects, vec![Effect::OpenImage { path }]);
}

#[test]
fn o_without_an_image_changes_nothing() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let mut app = image_app(&directory, 5_000_000);
    let (_, id) = open_user_message(&mut app, "no picture");
    app.focus = Focus::Conversation;
    app.select_message_for_test(Some(id));

    assert_eq!(app.update(key(KeyCode::Char('o'))), Vec::new());
    assert!(
        app.status().unwrap_or_default().contains("no images"),
        "status: {:?}",
        app.status()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rewind_send_keeps_the_restored_image() {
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

    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let (store, chat_id, id, attachment) = store_with_attached_message(&directory);
    let mut harness = harness(config_at(&server.uri()), store, chat_id);
    harness.app.focus = Focus::Conversation;
    harness.app.view.selected_message = Some(id);

    harness.app.update(key(KeyCode::Char('e')));
    assert_eq!(harness.app.pending_images().len(), 1);
    harness.app.set_prompt("changed");
    assert!(harness.app.update(key(KeyCode::Enter)).is_empty());
    assert!(confirm_text(&harness.app).contains("Replace this message"));

    let effects = harness.app.update(key(KeyCode::Enter));
    effects::perform(effects, &mut harness.app, &harness.context);
    drain_until_finished(&mut harness).await;

    let messages = harness
        .app
        .store
        .messages(chat_id)
        .unwrap_or_else(|error| panic!("failed to load the messages: {error}"));
    assert_eq!(messages[0].content, "changed");
    assert_eq!(messages[0].attachments.len(), 1);
    assert_eq!(messages[0].attachments[0].sha256, attachment.sha256);

    let requests = server
        .received_requests()
        .await
        .unwrap_or_else(|| panic!("the mock server recorded no requests"));
    let body = String::from_utf8(requests[0].body.clone())
        .unwrap_or_else(|error| panic!("the request body was not UTF-8: {error}"));
    assert!(body.contains("\"type\":\"image\""), "body:\n{body}");
}

#[test]
fn a_large_image_on_a_rewind_send_asks_first() {
    let directory = match tempdir() {
        Ok(directory) => directory,
        Err(error) => panic!("failed to create a temp directory: {error}"),
    };
    let (store, chat_id, id, _) = store_with_attached_message(&directory);
    let mut app = test_app_with(&directory, 1, store, chat_id);
    app.select_message_for_test(Some(id));

    app.update(key(KeyCode::Char('e')));
    app.set_prompt("changed");
    let effects = app.update(key(KeyCode::Enter));

    assert!(effects.is_empty());
    assert!(
        confirm_text(&app).contains("over"),
        "message: {}",
        confirm_text(&app)
    );

    // Accepting the warning moves on to the rewind confirmation.
    app.update(key(KeyCode::Char('y')));
    assert!(
        confirm_text(&app).contains("Replace this message"),
        "message: {}",
        confirm_text(&app)
    );
}
