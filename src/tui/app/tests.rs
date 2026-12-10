//! Tests for `App`: state, storage changes and modal routing.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::text::Text;

use crate::config::Config;
use crate::storage::{NewChat, NewMessage, Store};
use crate::test_support::chat_for;
use crate::tui::action::Action;
use crate::tui::effects::{self, Effect};
use crate::tui::screens::model_picker::PickerPurpose;
use crate::tui::screens::text_input::TextPurpose;

use super::{App, Focus, PromptState, Screen};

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

    /// The open modal screen, for tests that type into it.
    pub(crate) fn screen_mut_for_test(&mut self) -> Option<&mut Screen> {
        self.screen.as_mut()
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
        generation_events: tokio::sync::mpsc::unbounded_channel().0,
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
        generation_events: tokio::sync::mpsc::unbounded_channel().0,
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
    if let Some(conversation) = &mut app.conversation {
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
    if let Some(conversation) = &mut app.conversation {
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
fn choosing_and_clearing_a_prompt_file_updates_the_chat() {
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

    app.set_prompt_file(&path.display().to_string());
    assert_eq!(
        app.conversation()
            .unwrap_or_else(|| panic!("the chat should be open"))
            .chat
            .prompt_path
            .as_deref(),
        Some(path.as_path())
    );
    let stored = match app.store.chat(chat.id) {
        Ok(Some(chat)) => chat,
        Ok(None) => panic!("the chat disappeared"),
        Err(error) => panic!("failed to load the chat: {error}"),
    };
    assert_eq!(stored.prompt_path.as_deref(), Some(path.as_path()));
    assert!(matches!(
        app.conversation()
            .unwrap_or_else(|| panic!("the chat should be open"))
            .prompt,
        PromptState::Present(_)
    ));

    app.clear_prompt_file();
    assert!(
        app.conversation()
            .unwrap_or_else(|| panic!("the chat should be open"))
            .chat
            .prompt_path
            .is_none()
    );
    let stored = match app.store.chat(chat.id) {
        Ok(Some(chat)) => chat,
        Ok(None) => panic!("the chat disappeared"),
        Err(error) => panic!("failed to load the chat: {error}"),
    };
    assert!(stored.prompt_path.is_none());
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

#[test]
fn f5_previews_the_request_without_sending() {
    let mut app = App::with_conversation(Vec::new());
    app.update(key(KeyCode::F(5)));

    assert!(matches!(app.screen(), Some(Screen::Preview(_))));
    assert!(app.update(key(KeyCode::Esc)).is_empty());
    assert!(app.screen().is_none());
}

/// Sending, streaming and chat switching through the app's real effects.
mod sending {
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

    use super::{App, Focus, Screen, key};

    const TEXT_FIXTURE: &str = include_str!("../../../tests/fixtures/sse/anthropic_text.txt");

    /// The beginning of an Anthropic text stream, ending with "Hello".
    const STREAM_HEAD: &str = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg\",\"model\":\"claude-opus-5-5\",\"usage\":{\"input_tokens\":5,\"output_tokens\":1}}}\n\nevent: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hello\"}}\n\n";

    /// The rest of the same stream.
    const STREAM_TAIL: &str = "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\", world\"}}\n\nevent: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":12}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

    /// An app, its effect context and the receiving end of its generation
    /// reports.
    struct Harness {
        app: App,
        context: Context,
        generations: UnboundedReceiver<AppEvent>,
    }

    fn harness(config: crate::config::Config, store: Store, chat_id: ChatId) -> Harness {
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
    fn send(harness: &mut Harness, text: &str) {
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

    async fn drain_until_finished(harness: &mut Harness) {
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
        let index = match harness.app.chats.iter().position(|chat| chat.id == chat_id) {
            Some(index) => index,
            None => panic!("chat {chat_id} is not in the sidebar"),
        };
        harness.app.selected = index;
        harness.app.focus = Focus::Sidebar;
        harness.app.update(key(KeyCode::Enter));
        harness.app.focus = Focus::Prompt;
        assert_eq!(harness.app.conversation().map(|c| c.chat.id), Some(chat_id));
    }

    /// A configuration whose Anthropic provider points at `base_url`.
    fn config_at(base_url: &str) -> crate::config::Config {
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

        match harness.app.store.list_exchanges(chat.id) {
            Ok(exchanges) => {
                assert_eq!(exchanges.len(), 1);
                assert_eq!(exchanges[0].status_code, Some(200));
                assert_eq!(exchanges[0].outcome, Some(Outcome::Ok));
                match harness.app.store.exchange(exchanges[0].id) {
                    Ok(Some(exchange)) => {
                        assert!(!exchange.request.contains("test-key-0123456789"));
                        assert!(exchange.request.contains('…'));
                    }
                    Ok(None) => panic!("the exchange row disappeared"),
                    Err(error) => panic!("failed to load the exchange: {error}"),
                }
            }
            Err(error) => panic!("failed to list exchanges: {error}"),
        }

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
        effects::perform(effects, &mut app, &super::test_context());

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
    fn tab_visits_the_prompt_and_typing_there_edits_it() {
        let mut app = App::test_app();
        app.update(key(KeyCode::Tab));
        assert_eq!(app.focus, Focus::Conversation);
        app.update(key(KeyCode::Tab));
        assert_eq!(app.focus, Focus::Prompt);

        app.update(key(KeyCode::Char('a')));
        assert_eq!(app.prompt_text(), "a");

        app.update(key(KeyCode::Tab));
        assert_eq!(app.focus, Focus::Sidebar);
        app.update(key(KeyCode::Char('b')));
        assert_eq!(app.prompt_text(), "a");
        assert_eq!(app.search(), "b");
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
        let mut edited: serde_json::Value = match serde_json::from_str(&preview_body(&harness.app))
        {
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
}
