//! Tests for `App`: shared helpers and input routing.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::config::{Config, ProviderType};
use crate::storage::{NewChat, Store};
use crate::tui::effects::{self, Effect};

use super::{App, Conversation, Focus, PromptState, Screen};

mod chat_list;
mod effects_tests;
mod history;
mod images;
mod params;
mod preview;
mod prompt_file;
mod scroll;
mod send;
mod startup;

impl App {
    pub(crate) fn test_app() -> App {
        App::test_app_with(
            crate::test_support::test_config("anthropic"),
            Store::open_in_memory()
                .unwrap_or_else(|error| panic!("failed to open the test store: {error}")),
            PathBuf::from("/nonexistent"),
        )
    }

    pub(crate) fn test_app_with(config: Config, store: Store, data_dir: PathBuf) -> App {
        App::new(data_dir, config, store)
    }

    pub(crate) fn with_conversation(messages: Vec<crate::storage::Message>) -> App {
        let mut app = App::test_app();
        app.view.conversation = Some(Conversation {
            chat: test_chat(),
            messages,
            prompt: PromptState::None,
            spent_usd: None,
        });
        app
    }

    pub(crate) fn set_spent_for_test(&mut self, spent: Option<f64>) {
        if let Some(conversation) = &mut self.view.conversation {
            conversation.spent_usd = spent;
        }
    }

    /// Scenario snapshots use a stable duration instead of real wall-clock timings.
    pub(crate) fn freeze_reply_timings_for_test(&mut self) {
        if let Some(conversation) = &mut self.view.conversation {
            for message in &mut conversation.messages {
                if message.started_at.is_some()
                    || message.finished_at.is_some()
                    || message.first_token_at.is_some()
                {
                    message.started_at = Some(0);
                    message.finished_at = Some(0);
                    message.first_token_at = None;
                }
            }
        }
    }

    pub(crate) fn set_reply_timing_for_test(
        &mut self,
        started_at: i64,
        finished_at: i64,
        first_token_at: i64,
    ) {
        if let Some(conversation) = &mut self.view.conversation
            && let Some(message) = conversation
                .messages
                .iter_mut()
                .rev()
                .find(|message| message.role == crate::storage::Role::Assistant)
        {
            message.started_at = Some(started_at);
            message.finished_at = Some(finished_at);
            message.first_token_at = Some(first_token_at);
        }
        self.needs_redraw = true;
    }

    pub(crate) fn cached_entries(&self) -> usize {
        self.view.render_cache.borrow().len()
    }

    pub(crate) fn set_chats_for_test(&mut self, chats: Vec<crate::storage::ChatSummary>) {
        self.list.chats = chats;
        self.list.selected = 0;
        self.list.list_top = 0;
    }

    pub(crate) fn set_unread_for_test(&mut self, chat_id: crate::storage::ChatId) {
        self.list.unread.insert(chat_id);
    }

    pub(crate) fn screen_mut_for_test(&mut self) -> Option<&mut Screen> {
        self.screen.as_mut()
    }

    pub(crate) fn select_message_for_test(&mut self, id: Option<crate::storage::MessageId>) {
        self.view.selected_message = id;
    }

    pub(crate) fn add_pending_image_for_test(
        &mut self,
        image: crate::tui::app::images::PendingImage,
    ) {
        self.composer.pending_images.push(image);
    }

    pub(crate) fn seed_messages_for_test(
        &mut self,
        chat_id: crate::storage::ChatId,
        contents: &[&str],
    ) {
        for content in contents {
            self.store
                .append_message(
                    chat_id,
                    &crate::storage::NewMessage::user((*content).to_string()),
                    &[],
                )
                .unwrap_or_else(|error| panic!("failed to seed a message: {error}"));
        }
        self.open_chat(chat_id);
    }

    pub(crate) fn seed_conversation_for_test(
        &mut self,
        chat_id: crate::storage::ChatId,
        messages: &[crate::storage::NewMessage],
    ) {
        for message in messages {
            self.store
                .append_message(chat_id, message, &[])
                .unwrap_or_else(|error| panic!("failed to seed a message: {error}"));
        }
        self.open_chat(chat_id);
    }

    /// The scenario harness needs a stream that pauses mid-reply, which wiremock
    /// cannot make, so it serves that provider from its own socket.
    pub(crate) fn set_provider_base_url_for_test(
        &mut self,
        provider_type: ProviderType,
        base_url: &str,
    ) {
        for provider in self.config.providers.values_mut() {
            if provider.provider_type == provider_type {
                provider.base_url = base_url.to_string();
            }
        }
    }
}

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
    app.list.selected = app
        .list
        .chats
        .iter()
        .position(|chat| chat.title == title)
        .unwrap_or_else(|| panic!("no chat titled `{title}`"));
}

fn run_search(app: &mut App, query: &str) {
    app.update(ctrl('f'));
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
    app.cache_markdown(1, 80, crate::tui::markdown::Rendered::plain("rendered"));
    assert!(!app.raw_view());
    assert_eq!(app.cached_entries(), 1);

    app.update(ctrl('r'));
    assert!(app.raw_view());
    assert_eq!(app.cached_entries(), 0);

    app.update(ctrl('R'));
    assert!(!app.raw_view());
}

#[test]
fn ctrl_f_focuses_the_search_box() {
    let mut app = App::test_app();
    app.focus = Focus::Conversation;

    assert_eq!(app.update(ctrl('f')), Vec::new());

    assert_eq!(app.focus, Focus::Sidebar);
    assert!(app.search_focused());
}

#[test]
fn ctrl_b_hides_the_sidebar_and_skips_it_in_the_tab_cycle() {
    let mut app = App::test_app();
    assert!(app.sidebar_visible());
    assert_eq!(app.focus, Focus::Sidebar);

    app.update(ctrl('b'));

    assert!(!app.sidebar_visible());
    assert_eq!(app.focus, Focus::Conversation);
    app.update(key(KeyCode::Tab));
    assert_eq!(app.focus, Focus::Prompt);
    app.update(key(KeyCode::Tab));
    assert_eq!(app.focus, Focus::Conversation);

    app.update(ctrl('b'));
    assert!(app.sidebar_visible());
}

#[test]
fn ctrl_p_opens_the_palette_and_runs_the_chosen_command() {
    let mut app = App::test_app();
    assert_eq!(app.update(ctrl('p')), Vec::new());
    assert!(matches!(app.screen(), Some(Screen::Palette(_))));

    for character in "toggle sidebar".chars() {
        app.update(key(KeyCode::Char(character)));
    }
    app.update(key(KeyCode::Enter));

    assert!(app.screen().is_none());
    assert!(!app.sidebar_visible());
}

#[test]
fn typing_in_the_focused_search_box_filters_instead_of_acting() {
    let mut app = app_with_titles(&["Alpha", "Beta"]);
    app.update(ctrl('f'));
    assert!(app.search_focused());

    // `d` would delete the selected chat from the list, but here it types.
    app.update(key(KeyCode::Char('d')));

    assert_eq!(app.search(), "d");
    assert!(app.screen().is_none());
    assert_eq!(app.list.chats.len(), 2);
}

#[test]
fn ctrl_f_does_not_type_into_the_prompt() {
    let mut app = App::test_app();
    app.update(key(KeyCode::Tab));
    app.update(key(KeyCode::Tab));
    assert_eq!(app.focus, Focus::Prompt);

    app.update(ctrl('f'));

    assert_eq!(app.prompt_text(), "");
    assert_eq!(app.focus, Focus::Sidebar);
    assert!(app.search_focused());
}

#[test]
fn pressing_ctrl_f_again_keeps_letters_in_the_search_box() {
    let mut app = app_with_titles(&["Alpha", "Beta"]);
    app.update(ctrl('f'));
    app.update(key(KeyCode::Char('d')));
    app.update(ctrl('f'));
    app.update(key(KeyCode::Char('d')));

    assert_eq!(app.search(), "dd");
    assert!(app.screen().is_none());
    assert_eq!(app.list.chats.len(), 2);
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
    app.cache_markdown(1, 80, crate::tui::markdown::Rendered::plain("rendered"));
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
    assert!(!app.search_focused());
    // Typing no longer filters until Ctrl+F focuses the search box.
    app.update(key(KeyCode::Char('b')));
    assert_eq!(app.prompt_text(), "a");
    assert_eq!(app.search(), "");

    app.update(ctrl('f'));
    app.update(key(KeyCode::Char('c')));
    assert_eq!(app.search(), "c");
}
