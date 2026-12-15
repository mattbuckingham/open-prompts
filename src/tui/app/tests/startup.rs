//! Startup tests: the app loads the chat list and nothing else.
//!
//! The release-mode budget for a large list lives in `tests/startup.rs`, which
//! drives the built binary.

use std::path::PathBuf;

use crate::storage::{NewChat, NewMessage, Store};
use crate::tui::app::App;

/// Seed `count` chats with a few messages each.
fn seed_chats(store: &mut Store, count: usize) {
    for index in 0..count {
        let chat = store
            .create_chat(&NewChat {
                title: format!("Chat {index}"),
                provider: "anthropic".to_string(),
                model: "claude-opus-5-5".to_string(),
                ..NewChat::default()
            })
            .unwrap_or_else(|error| panic!("failed to create a chat: {error}"));
        for turn in 0..3 {
            store
                .append_message(chat, &NewMessage::user(format!("message {turn}")), &[])
                .unwrap_or_else(|error| panic!("failed to add a message: {error}"));
        }
    }
}

#[test]
fn startup_loads_the_chat_list_without_opening_a_chat() {
    let mut store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
    seed_chats(&mut store, 25);

    let app = App::new(
        PathBuf::from("/nonexistent"),
        crate::test_support::test_config("anthropic"),
        store,
    );

    assert_eq!(app.chats().len(), 25);
    assert!(app.conversation().is_none());
    assert_eq!(app.cached_entries(), 0);
    assert_eq!(app.status(), None, "a keyed provider needs no notice");
}

#[test]
fn the_first_run_notice_ignores_a_local_provider_and_names_ollama() {
    let mut config = crate::config::Config::with_defaults(std::path::Path::new("/nonexistent"));
    for provider in config.providers.values_mut() {
        provider.api_key = None;
        provider.api_key_env = None;
    }
    let store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));

    let app = App::new(PathBuf::from("/nonexistent"), config, store);

    let status = app
        .status()
        .unwrap_or_else(|| panic!("no notice was shown"));
    assert!(status.contains("ollama"), "status:\n{status}");
    assert!(
        status.contains("http://localhost:11434/v1"),
        "status:\n{status}"
    );
}

#[test]
fn an_unknown_theme_falls_back_to_dark_and_names_every_theme() {
    let mut config = crate::test_support::test_config("anthropic");
    config.settings.theme = "sunset".to_string();
    let store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));

    let app = App::new(PathBuf::from("/nonexistent"), config, store);

    assert_eq!(app.theme(), crate::tui::theme::Theme::Dark);
    let status = app
        .status()
        .unwrap_or_else(|| panic!("no notice was shown"));
    assert!(
        status.contains("Unknown theme \"sunset\"; using dark."),
        "status:\n{status}"
    );
    for theme in crate::tui::theme::Theme::ALL {
        assert!(status.contains(theme.name()), "status:\n{status}");
    }
}

#[test]
fn the_first_run_notice_and_unknown_theme_notice_are_both_shown() {
    let mut config = crate::config::Config::with_defaults(std::path::Path::new("/nonexistent"));
    for provider in config.providers.values_mut() {
        provider.api_key = None;
        provider.api_key_env = None;
    }
    config.settings.theme = "sunset".to_string();
    let store = Store::open_in_memory()
        .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));

    let app = App::new(PathBuf::from("/nonexistent"), config, store);

    let status = app
        .status()
        .unwrap_or_else(|| panic!("no notice was shown"));
    assert!(status.contains("ollama"), "status:\n{status}");
    assert!(
        status.contains("Unknown theme \"sunset\"; using dark."),
        "status:\n{status}"
    );
}
