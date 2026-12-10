//! Credential values that must never be written to storage.
//!
//! The CLI and the TUI both hand a finished reply's text to storage; this
//! module names every secret so both callers redact the same values. It must
//! not log or print anything.

use std::collections::BTreeMap;

use crate::config::Config;
use crate::storage::Chat;
use crate::wire;

/// Every credential a stored reply must not contain.
///
/// The provider's resolved API key, any provider or chat header whose name
/// looks secret, and nothing else. Empty header values are skipped because
/// replacing an empty string would corrupt the text.
pub fn secrets_for(config: &Config, chat: &Chat) -> Vec<String> {
    let mut secrets = Vec::new();
    if let Some(provider) = config.providers.get(&chat.provider)
        && let Some(key) = provider.resolved_api_key()
    {
        secrets.push(key);
    }
    if let Some(provider) = config.providers.get(&chat.provider) {
        collect_secret_headers(&provider.headers, &mut secrets);
    }
    collect_secret_headers(&chat.headers, &mut secrets);
    secrets
}

/// Add credential-looking header values to the redaction list.
fn collect_secret_headers(headers: &BTreeMap<String, String>, secrets: &mut Vec<String>) {
    for (name, value) in headers {
        if wire::is_secret_header(name) && !value.is_empty() {
            secrets.push(value.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Store;
    use crate::test_support::{chat_for, test_config};

    #[test]
    fn collects_keys_and_secret_headers_but_not_ordinary_ones() {
        let mut config = test_config("anthropic");
        if let Some(provider) = config.providers.get_mut("anthropic") {
            provider.headers.insert(
                "x-provider-token".to_string(),
                "provider-secret".to_string(),
            );
            provider
                .headers
                .insert("x-empty-token".to_string(), String::new());
        }

        let mut store = match Store::open_in_memory() {
            Ok(store) => store,
            Err(error) => panic!("failed to open an in-memory store: {error}"),
        };
        let mut chat = chat_for(&mut store, "anthropic", "claude-opus-5-5");
        chat.headers
            .insert("x-chat-key".to_string(), "chat-secret".to_string());
        chat.headers
            .insert("x-trace".to_string(), "visible".to_string());

        let secrets = secrets_for(&config, &chat);

        assert!(secrets.contains(&"test-key-0123456789".to_string()));
        assert!(secrets.contains(&"provider-secret".to_string()));
        assert!(secrets.contains(&"chat-secret".to_string()));
        assert!(!secrets.contains(&"visible".to_string()));
        assert!(!secrets.iter().any(|secret| secret.is_empty()));
    }
}
