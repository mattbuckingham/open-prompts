//! Tests for `App`: state, storage changes and modal routing.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::text::Text;

use crate::config::Config;
use crate::storage::{NewChat, NewMessage, Store};
use crate::tui::effects::{self, Effect};
use crate::tui::screens::model_picker::PickerPurpose;
use crate::tui::screens::text_input::TextPurpose;

use super::{App, Focus, Screen};

impl App {
    /// An app over an in-memory store with one configured provider.
    ///
    /// Tests that need different data use [`App::test_app_with`].
    pub(crate) fn test_app() -> App {
        App::test_app_with(
            crate::test_support::test_config("anthropic"),
            Store::open_in_memory()
                .unwrap_or_else(|error| panic!("failed to open the test store: {error}")),
            PathBuf::from("/nonexistent"),
        )
    }

    /// An app with explicit state.
    pub(crate) fn test_app_with(config: Config, store: Store, data_dir: PathBuf) -> App {
        App::new(data_dir, config, store)
    }

    /// An app showing `messages`, for rendering tests.
    pub(crate) fn with_conversation(messages: Vec<crate::storage::Message>) -> App {
        let mut app = App::test_app();
        app.conversation = Some(super::Conversation {
            chat: test_chat(),
            messages,
            prompt: super::PromptState::None,
        });
        app
    }

    /// The number of cached renderings.
    pub(crate) fn cached_entries(&self) -> usize {
        self.render_cache.borrow().len()
    }

    /// Replace the chat list so a view test can control it.
    pub(crate) fn set_chats_for_test(&mut self, chats: Vec<crate::storage::ChatSummary>) {
        self.chats = chats;
        self.selected = 0;
        self.list_top = 0;
    }
}

/// A chat with no stored rows, for render-only tests.
fn test_chat() -> crate::storage::Chat {
    crate::storage::Chat {
        id: 1,
        title: "Test chat".to_string(),
        provider: "anthropic".to_string(),
        model: "claude-opus-5-5".to_string(),
        prompt_path: None,
        params: serde_json::Map::new(),
        headers: std::collections::BTreeMap::new(),
        preview_before_send: None,
        pinned: false,
        created_at: 0,
        updated_at: 0,
    }
}

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn ctrl(character: char) -> Event {
    Event::Key(KeyEvent::new(
        KeyCode::Char(character),
        KeyModifiers::CONTROL,
    ))
}

fn test_context() -> effects::Context {
    effects::Context {
        client: crate::engine::new_client()
            .unwrap_or_else(|error| panic!("failed to build the test client: {error}")),
        events: tokio::sync::mpsc::unbounded_channel().0,
    }
}

fn config_in(directory: &Path) -> Config {
    let mut config = crate::test_support::test_config("anthropic");
    config.settings.prompts_dir = directory.join("prompts");
    config.settings.default_prompt_file = directory.join("default.md");
    config
}

fn app_with_titles(titles: &[&str]) -> App {
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    for title in titles {
        create_chat(&mut store, title);
    }
    App::test_app_with(
        crate::test_support::test_config("anthropic"),
        store,
        PathBuf::from("/nonexistent"),
    )
}

fn create_chat(store: &mut Store, title: &str) -> i64 {
    store
        .create_chat(&NewChat {
            title: title.to_string(),
            provider: "anthropic".to_string(),
            model: "claude-opus-5-5".to_string(),
            ..NewChat::default()
        })
        .unwrap_or_else(|error| panic!("failed to create a chat: {error}"))
}

fn select_title(app: &mut App, title: &str) {
    app.selected = app
        .chats
        .iter()
        .position(|chat| chat.title == title)
        .unwrap_or_else(|| panic!("no chat titled `{title}`"));
}

fn run_search(app: &mut App, query: &str) {
    for character in query.chars() {
        app.update(key(KeyCode::Char(character)));
    }
    app.refresh_due_search(std::time::Instant::now() + Duration::from_secs(1));
}

#[test]
fn ctrl_q_returns_quit_effect() {
    let mut app = App::test_app();
    let effects = app.update(ctrl('q'));
    assert_eq!(effects, vec![Effect::Quit]);
}

#[test]
fn quit_effect_sets_should_quit() {
    let mut app = App::test_app();
    let effects = app.update(ctrl('q'));
    effects::perform(effects, &mut app, &test_context());
    assert!(app.should_quit);
}

#[test]
fn f1_toggles_the_help_overlay() {
    let mut app = App::test_app();
    assert!(!app.help_visible());

    app.update(key(KeyCode::F(1)));
    assert!(app.help_visible());

    app.update(key(KeyCode::F(1)));
    assert!(!app.help_visible());
}

#[test]
fn ctrl_r_toggles_raw_view_and_clears_the_cache() {
    let mut app = App::test_app();
    app.cache_markdown(1, 80, Text::raw("rendered"));
    assert!(!app.raw_view());
    assert_eq!(app.cached_entries(), 1);

    app.update(ctrl('r'));
    assert!(app.raw_view());
    assert_eq!(app.cached_entries(), 0);

    app.update(ctrl('R'));
    assert!(!app.raw_view());
}

#[test]
fn scrolling_clamps_to_the_content() {
    let mut app = App::test_app();
    app.focus = Focus::Conversation;
    app.set_max_scroll_back(50);

    app.update(key(KeyCode::Down));
    assert_eq!(app.scroll_back(), 0);

    app.update(key(KeyCode::Up));
    assert_eq!(app.scroll_back(), 1);

    app.update(key(KeyCode::PageUp));
    assert_eq!(app.scroll_back(), 17);

    app.update(key(KeyCode::PageDown));
    assert_eq!(app.scroll_back(), 1);

    // A page is the visible conversation height, not a fixed count.
    app.update(Event::Resize(80, 40));
    app.update(key(KeyCode::PageUp));
    assert_eq!(app.scroll_back(), 33);

    app.update(key(KeyCode::Home));
    assert_eq!(app.scroll_back(), 50);

    app.update(key(KeyCode::End));
    assert_eq!(app.scroll_back(), 0);
}

#[test]
fn key_releases_are_ignored() {
    let mut app = App::test_app();
    let release = Event::Key(KeyEvent::new_with_kind(
        KeyCode::Char('q'),
        KeyModifiers::CONTROL,
        KeyEventKind::Release,
    ));

    assert_eq!(app.update(release), Vec::new());
    assert!(!app.should_quit);
}

#[test]
fn resize_requests_a_redraw_and_drops_cached_renderings() {
    let mut app = App::test_app();
    app.cache_markdown(1, 80, Text::raw("rendered"));
    app.needs_redraw = false;

    assert_eq!(app.update(Event::Resize(80, 24)), Vec::new());
    assert!(app.needs_redraw);
    assert_eq!(app.cached_entries(), 0);
}

#[test]
fn unmapped_key_presses_do_nothing() {
    let mut app = App::test_app();
    app.focus = Focus::Conversation;
    assert_eq!(app.update(key(KeyCode::Char('x'))), Vec::new());
    assert!(!app.should_quit);
    assert!(!app.help_visible());
}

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

    assert_eq!(app.chats.len(), 1);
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
        super::PromptState::Present(_)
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
    assert_eq!(app.chats.len(), 1);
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
    assert!(app.chats.is_empty());
}

#[test]
fn enter_opens_the_selected_chat_and_loads_its_messages() {
    let mut app = app_with_titles(&["First", "Second"]);
    let chat_id = app.chats[0].id;
    app.store
        .append_message(chat_id, &NewMessage::user("hello".to_string()))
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
    app.open_chat(app.chats[0].id);

    app.open_rename();
    assert!(matches!(app.screen, Some(Screen::Text(_))));
    app.apply_text(TextPurpose::RenameChat, "New name");

    assert_eq!(app.chats[0].title, "New name");
    assert_eq!(
        app.conversation()
            .map(|conversation| conversation.chat.title.as_str()),
        Some("New name")
    );
}

#[test]
fn pinning_puts_the_chat_first() {
    let mut app = app_with_titles(&["First", "Second"]);
    select_title(&mut app, "First");

    app.toggle_pin();

    assert_eq!(app.chats[0].title, "First");
    assert!(app.chats[0].pinned);
}

#[test]
fn duplicate_copies_settings_without_history() {
    let mut app = app_with_titles(&["Original"]);
    let original = app.chats[0].id;
    app.store
        .append_message(original, &NewMessage::user("hello".to_string()))
        .unwrap_or_else(|error| panic!("failed to append a message: {error}"));

    app.duplicate_selected();

    assert_eq!(app.chats.len(), 2);
    let copy = app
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
fn deleting_needs_confirmation_and_removes_the_chat() {
    let mut app = app_with_titles(&["Delete me"]);
    select_title(&mut app, "Delete me");

    app.update(key(KeyCode::Delete));
    assert!(matches!(app.screen, Some(Screen::Confirm(_))));
    assert_eq!(app.chats.len(), 1);

    app.update(key(KeyCode::Char('y')));

    assert!(app.screen.is_none());
    assert!(app.chats.is_empty());
    assert!(app.store.list_chats().unwrap_or_default().is_empty());
}

#[test]
fn search_filters_titles_and_message_bodies() {
    let mut app = app_with_titles(&["Alpha", "Beta"]);
    let beta = app
        .chats
        .iter()
        .find(|chat| chat.title == "Beta")
        .map(|chat| chat.id)
        .unwrap_or_else(|| panic!("Beta should exist"));
    app.store
        .append_message(beta, &NewMessage::user("the needle is here".to_string()))
        .unwrap_or_else(|error| panic!("failed to append a message: {error}"));

    run_search(&mut app, "needle");

    assert_eq!(app.chats.len(), 1);
    assert_eq!(app.chats[0].title, "Beta");
}

#[test]
fn search_waits_for_the_debounce_before_querying() {
    let mut app = app_with_titles(&["Alpha"]);
    app.update(key(KeyCode::Char('a')));
    // The list is unchanged until the deadline passes.
    assert_eq!(app.chats.len(), 1);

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
        .append_message(chat_id, &NewMessage::user("hello".to_string()))
        .unwrap_or_else(|error| panic!("failed to append a message: {error}"));
    let app = App::test_app_with(
        crate::test_support::test_config("anthropic"),
        store,
        directory.path().to_path_buf(),
    );

    let payload = app
        .export_payload(chat_id)
        .unwrap_or_else(|error| panic!("failed to build the export: {error}"));
    let (markdown, json) = super::export::write(payload, directory.path())
        .unwrap_or_else(|error| panic!("failed to write the export: {error}"));
    let markdown_text = std::fs::read_to_string(&markdown)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", markdown.display()));
    let json_text = std::fs::read_to_string(&json)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", json.display()));
    assert!(markdown_text.contains("My Chat"));
    assert!(markdown_text.contains("hello"));
    assert!(json_text.contains("\"title\": \"My Chat\""));
}

#[tokio::test]
async fn the_export_effect_writes_files_and_reports_back() {
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let chat_id = create_chat(&mut store, "Effect export");
    let mut app = App::test_app_with(
        crate::test_support::test_config("anthropic"),
        store,
        directory.path().to_path_buf(),
    );
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let context = effects::Context {
        client: crate::engine::new_client()
            .unwrap_or_else(|error| panic!("failed to build the test client: {error}")),
        events: sender,
    };

    effects::perform(vec![Effect::ExportChat { chat_id }], &mut app, &context);

    let event = tokio::time::timeout(Duration::from_secs(5), receiver.recv())
        .await
        .unwrap_or_else(|_| panic!("the export task did not report back"))
        .unwrap_or_else(|| panic!("the export channel closed"));
    match event {
        effects::UiEvent::Exported { result } => {
            result.unwrap_or_else(|error| panic!("the export failed: {error}"));
        }
        effects::UiEvent::Models { .. } => panic!("the export task sent the wrong event"),
    }
    assert!(
        directory
            .path()
            .join("exports")
            .join("1-effect-export.md")
            .exists()
    );
}

#[test]
fn the_first_run_notice_names_the_environment_variables() {
    let mut config = Config::with_defaults(Path::new("/nonexistent"));
    for provider in config.providers.values_mut() {
        provider.api_key = None;
        provider.local = false;
        provider.enabled = true;
    }
    let store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    let app = App::test_app_with(config, store, PathBuf::from("/nonexistent"));

    let status = app.status().unwrap_or_default();
    assert!(status.contains("ANTHROPIC_API_KEY"), "status: {status}");
    assert!(status.contains("OPENAI_API_KEY"), "status: {status}");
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
