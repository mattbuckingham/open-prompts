//! Built-in provider defaults from `docs/PROVIDERS.md`.
//!
//! This module only describes the providers the app ships with. It must not
//! read the user's config file or perform I/O.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{ProviderConfig, ProviderType};

/// Built-in defaults live in `docs/PROVIDERS.md`; keep this module in step with it.
pub(super) const SUGGESTED_ANTHROPIC_MODELS: &[&str] = &[
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-haiku-5-5",
    "claude-fable-5-2",
];
pub(super) const SUGGESTED_OPENAI_MODELS: &[&str] = &["gpt-6.2-astra", "gpt-6.2-sol", "gpt-6-luna"];
pub(super) const SUGGESTED_GEMINI_MODELS: &[&str] = &[
    "gemini-4-argon",
    "gemini-3.8-flash",
    "gemini-3.5-flash-lite",
    "gemini-3.1-pro-preview",
];
pub(super) const SUGGESTED_DEEPSEEK_MODELS: &[&str] = &["deepseek-flash", "deepseek-v4-pro"];

/// The built-in providers from `docs/PROVIDERS.md`.
pub(super) fn builtin_providers() -> BTreeMap<String, ProviderConfig> {
    let mut providers = BTreeMap::new();
    providers.insert("anthropic".to_string(), anthropic_provider());
    providers.insert("openai".to_string(), openai_provider());
    providers.insert("gemini".to_string(), gemini_provider());
    providers.insert("deepseek".to_string(), deepseek_provider());
    providers.insert("ollama".to_string(), ollama_provider());
    providers
}

fn anthropic_provider() -> ProviderConfig {
    ProviderConfig {
        name: "anthropic".to_string(),
        provider_type: ProviderType::Anthropic,
        api_key: None,
        api_key_env: Some("ANTHROPIC_API_KEY".to_string()),
        base_url: "https://api.anthropic.com".to_string(),
        default_model: Some("claude-opus-5-5".to_string()),
        models: strings(SUGGESTED_ANTHROPIC_MODELS),
        default_params: params(&[("max_tokens", Value::from(16000))]),
        headers: header_map(&[("anthropic-version", "2026-10-21")]),
        system_role: "system".to_string(),
        local: false,
        enabled: true,
    }
}

fn openai_provider() -> ProviderConfig {
    ProviderConfig {
        name: "openai".to_string(),
        provider_type: ProviderType::OpenAi,
        api_key: None,
        api_key_env: Some("OPENAI_API_KEY".to_string()),
        base_url: "https://api.openai.com/v1".to_string(),
        default_model: Some("gpt-6.2-sol".to_string()),
        models: strings(SUGGESTED_OPENAI_MODELS),
        default_params: usage_params(),
        headers: BTreeMap::new(),
        system_role: "developer".to_string(),
        local: false,
        enabled: true,
    }
}

fn gemini_provider() -> ProviderConfig {
    ProviderConfig {
        name: "gemini".to_string(),
        provider_type: ProviderType::Gemini,
        api_key: None,
        api_key_env: Some("GEMINI_API_KEY".to_string()),
        base_url: "https://generativelanguage.googleapis.com".to_string(),
        default_model: Some("gemini-3.8-flash".to_string()),
        models: strings(SUGGESTED_GEMINI_MODELS),
        default_params: Map::new(),
        headers: BTreeMap::new(),
        system_role: "system".to_string(),
        local: false,
        enabled: true,
    }
}

fn deepseek_provider() -> ProviderConfig {
    ProviderConfig {
        name: "deepseek".to_string(),
        // DeepSeek speaks the OpenAI Chat Completions API, so it uses the same
        // adapter as `openai` (docs/PROVIDERS.md, "DeepSeek").
        provider_type: ProviderType::OpenAi,
        api_key: None,
        api_key_env: Some("DEEPSEEK_API_KEY".to_string()),
        // No `/v1`: the documented paths are /chat/completions and /models.
        base_url: "https://api.deepseek.com".to_string(),
        default_model: Some("deepseek-flash".to_string()),
        models: strings(SUGGESTED_DEEPSEEK_MODELS),
        default_params: usage_params(),
        headers: BTreeMap::new(),
        system_role: "system".to_string(),
        local: false,
        enabled: true,
    }
}

fn ollama_provider() -> ProviderConfig {
    ProviderConfig {
        name: "ollama".to_string(),
        provider_type: ProviderType::OpenAi,
        api_key: None,
        api_key_env: None,
        base_url: "http://localhost:11434/v1".to_string(),
        default_model: Some("llama3.3".to_string()),
        models: Vec::new(),
        default_params: usage_params(),
        headers: BTreeMap::new(),
        system_role: "system".to_string(),
        local: true,
        enabled: true,
    }
}

/// A provider with no built-in defaults, before the document is merged in.
pub(super) fn blank_provider(name: &str) -> ProviderConfig {
    ProviderConfig {
        name: name.to_string(),
        // Replaced by the document's `type`, or rejected as missing.
        provider_type: ProviderType::OpenAi,
        api_key: None,
        api_key_env: None,
        base_url: String::new(),
        default_model: None,
        models: Vec::new(),
        default_params: Map::new(),
        headers: BTreeMap::new(),
        system_role: "system".to_string(),
        local: false,
        enabled: true,
    }
}

pub(super) fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

fn params(entries: &[(&str, Value)]) -> Map<String, Value> {
    entries
        .iter()
        .map(|(key, value)| (key.to_string(), value.clone()))
        .collect()
}

fn usage_params() -> Map<String, Value> {
    params(&[(
        "stream_options",
        Value::Object(params(&[("include_usage", Value::Bool(true))])),
    )])
}

fn header_map(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::config::Config;
    use crate::config::test_support::{config_dir, provider};

    use super::*;

    #[test]
    fn builtin_providers_match_the_providers_doc() {
        let config = Config::with_defaults(&config_dir());
        assert_eq!(config.providers.len(), 5);

        let anthropic = provider(&config, "anthropic");
        assert_eq!(anthropic.provider_type, ProviderType::Anthropic);
        assert_eq!(anthropic.base_url, "https://api.anthropic.com");
        assert_eq!(anthropic.api_key_env.as_deref(), Some("ANTHROPIC_API_KEY"));
        assert_eq!(anthropic.default_model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(anthropic.models, strings(SUGGESTED_ANTHROPIC_MODELS));
        assert_eq!(
            anthropic.default_params.get("max_tokens"),
            Some(&Value::from(16000))
        );
        assert_eq!(
            anthropic
                .headers
                .get("anthropic-version")
                .map(String::as_str),
            Some("2026-10-21")
        );
        assert!(anthropic.enabled);
        assert!(!anthropic.local);

        let openai = provider(&config, "openai");
        assert_eq!(openai.base_url, "https://api.openai.com/v1");
        assert_eq!(openai.api_key_env.as_deref(), Some("OPENAI_API_KEY"));
        assert_eq!(openai.default_model.as_deref(), Some("gpt-6.2-sol"));
        assert_eq!(openai.system_role, "developer");
        assert_eq!(openai.default_params, usage_params());

        let gemini = provider(&config, "gemini");
        assert_eq!(gemini.base_url, "https://generativelanguage.googleapis.com");
        assert_eq!(gemini.api_key_env.as_deref(), Some("GEMINI_API_KEY"));
        assert_eq!(gemini.default_model.as_deref(), Some("gemini-3.8-flash"));

        let deepseek = provider(&config, "deepseek");
        assert_eq!(deepseek.provider_type, ProviderType::OpenAi);
        assert_eq!(deepseek.base_url, "https://api.deepseek.com");
        assert_eq!(deepseek.api_key_env.as_deref(), Some("DEEPSEEK_API_KEY"));
        assert_eq!(deepseek.default_model.as_deref(), Some("deepseek-flash"));
        assert_eq!(deepseek.models, strings(SUGGESTED_DEEPSEEK_MODELS));
        assert_eq!(deepseek.default_params, usage_params());
        assert!(deepseek.headers.is_empty());
        assert_eq!(deepseek.system_role, "system");
        assert!(!deepseek.local);
        assert!(deepseek.enabled);

        let ollama = provider(&config, "ollama");
        assert_eq!(ollama.provider_type, ProviderType::OpenAi);
        assert_eq!(ollama.base_url, "http://localhost:11434/v1");
        assert_eq!(ollama.default_model.as_deref(), Some("llama3.3"));
        assert!(ollama.local);
        assert_eq!(ollama.api_key_env, None);
    }
}
