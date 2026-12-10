//! Helpers shared by unit tests: mock-server configuration and stored chats.
//!
//! Compiled only for tests. This module must not contain production behaviour.

use std::path::Path;

use wiremock::MockServer;

use crate::config::Config;
use crate::providers::{Accumulator, adapter_for};
use crate::storage::{Chat, NewChat, Store};

/// A configuration whose providers use a placeholder URL.
pub(crate) fn test_config(name: &str) -> Config {
    let mut config = Config::with_defaults(Path::new("/nonexistent"));
    configure_provider(&mut config, name, "https://example.test");
    config
}

/// A configuration whose named provider points at the mock server.
pub(crate) fn config_for(server: &MockServer, name: &str) -> Config {
    let mut config = Config::with_defaults(Path::new("/nonexistent"));
    configure_provider(&mut config, name, &server.uri());
    config
}

/// Give one provider a deterministic key and URL, so tests never read the
/// process environment.
fn configure_provider(config: &mut Config, name: &str, base_url: &str) {
    let provider = match config.providers.get_mut(name) {
        Some(provider) => provider,
        None => panic!("test config has no provider `{name}`"),
    };
    provider.base_url = base_url.to_string();
    provider.api_key = Some("test-key-0123456789".to_string());
    provider.api_key_env = None;
    provider.local = false;
}

/// Create a chat and load it back, so it has a real id.
pub(crate) fn chat_for(store: &mut Store, provider: &str, model: &str) -> Chat {
    let id = match store.create_chat(&NewChat {
        provider: provider.to_string(),
        model: model.to_string(),
        ..NewChat::default()
    }) {
        Ok(id) => id,
        Err(error) => panic!("failed to create a chat: {error}"),
    };
    match store.chat(id) {
        Ok(Some(chat)) => chat,
        Ok(None) => panic!("a just-created chat is missing"),
        Err(error) => panic!("failed to load the chat: {error}"),
    }
}

/// The accumulator for a named provider.
pub(crate) fn accumulator_for(config: &Config, provider: &str) -> Accumulator {
    let provider = match config.providers.get(provider) {
        Some(provider) => provider,
        None => panic!("test config has no provider `{provider}`"),
    };
    adapter_for(provider.provider_type).new_accumulator()
}
