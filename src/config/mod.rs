//! Configuration types, global settings and the config entry points.
//! Loading, defaults and the starter live in sibling modules; no HTTP, SQLite or rendering.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use reqwest::Url;
use serde_json::{Map, Value};
use thiserror::Error;

use crate::target::TargetError;

mod load;
mod models;
mod providers;
mod sample;

// Re-exported so callers keep using `config::write_sample_config`.
pub use models::{LongPrompt, ModelInfo, Prices};
pub use sample::write_sample_config;

use models::builtin_models;
use providers::builtin_providers;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderType {
    Anthropic,
    OpenAi,
    Gemini,
}

impl ProviderType {
    /// Returns `None` when no adapter exists for the TOML `type` value.
    pub fn parse(name: &str) -> Option<ProviderType> {
        match name {
            "anthropic" => Some(ProviderType::Anthropic),
            "openai" => Some(ProviderType::OpenAi),
            "gemini" => Some(ProviderType::Gemini),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct ProviderConfig {
    pub name: String,
    pub provider_type: ProviderType,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
    /// Endpoint base; each adapter appends its API path.
    pub base_url: String,
    pub default_model: Option<String>,
    /// Suggestions for the picker; live lists are added to them.
    pub models: Vec<String>,
    pub default_params: Map<String, Value>,
    pub headers: BTreeMap<String, String>,
    /// Role of the system message for OpenAI-compatible providers.
    pub system_role: String,
    /// Local endpoints count as configured without a key (F1.7).
    pub local: bool,
    /// Disabled providers are hidden from the picker and never ready.
    pub enabled: bool,
}

impl fmt::Debug for ProviderConfig {
    /// Never print the key: `Debug` output tends to end up in error reports.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProviderConfig")
            .field("name", &self.name)
            .field("provider_type", &self.provider_type)
            .field("api_key", &self.api_key.as_ref().map(|_| "<masked>"))
            .field("api_key_env", &self.api_key_env)
            .field("base_url", &masked_base_url(&self.base_url))
            .field("default_model", &self.default_model)
            .field("models", &self.models)
            .field("default_params", &masked_params(&self.default_params))
            .field("headers", &masked_headers(&self.headers))
            .field("system_role", &self.system_role)
            .field("local", &self.local)
            .field("enabled", &self.enabled)
            .finish()
    }
}

/// Removes any embedded credentials from a base URL.
pub(crate) fn masked_base_url(base_url: &str) -> String {
    match Url::parse(base_url) {
        Ok(mut url) => {
            if !url.username().is_empty() || url.password().is_some() {
                let _ = url.set_username("");
                let _ = url.set_password(None);
            }
            url.to_string()
        }
        Err(_) => String::from("<invalid URL>"),
    }
}

// A provider may authenticate with any header name, so no value is safe to print.
fn masked_headers(headers: &BTreeMap<String, String>) -> BTreeMap<String, &'static str> {
    headers
        .keys()
        .map(|name| (name.clone(), "<masked>"))
        .collect()
}

// Params are user-supplied fields and may hold a token, so no value is safe to print.
fn masked_params(params: &Map<String, Value>) -> BTreeMap<String, &'static str> {
    params
        .keys()
        .map(|name| (name.clone(), "<masked>"))
        .collect()
}

impl ProviderConfig {
    /// The env var named in `api_key_env` wins over `api_key`; the built-in
    /// Gemini also accepts `GOOGLE_API_KEY` when neither is set.
    ///
    /// The app never calls `set_var`, so the preview and the request see the same key.
    pub fn resolved_api_key(&self) -> Option<String> {
        self.resolved_api_key_from(&|name| std::env::var(name).ok())
    }

    /// Whether requests can be made: enabled, and either local or keyed.
    pub fn is_configured(&self) -> bool {
        self.is_configured_from(&|name| std::env::var(name).ok())
    }

    fn resolved_api_key_from(&self, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        match self.api_key_source_from(env) {
            KeySource::EnvVar(name) => non_empty(env(&name)),
            KeySource::ConfigFile => non_empty(self.api_key.clone()),
            KeySource::GoogleApiKey => non_empty(env("GOOGLE_API_KEY")),
            KeySource::None => None,
        }
    }

    /// Uses the same order as [`Self::resolved_api_key_from`] so the two cannot drift.
    pub(crate) fn api_key_source_from(&self, env: &dyn Fn(&str) -> Option<String>) -> KeySource {
        if let Some(name) = self.api_key_env.as_deref()
            && non_empty(env(name)).is_some()
        {
            return KeySource::EnvVar(name.to_string());
        }
        // An empty variable counts as unset, so the file key (if any) is used.
        if non_empty(self.api_key.clone()).is_some() {
            return KeySource::ConfigFile;
        }
        if self.has_google_api_key_fallback() && non_empty(env("GOOGLE_API_KEY")).is_some() {
            return KeySource::GoogleApiKey;
        }
        KeySource::None
    }

    fn is_configured_from(&self, env: &dyn Fn(&str) -> Option<String>) -> bool {
        self.enabled && (self.local || self.resolved_api_key_from(env).is_some())
    }

    /// Only the built-in `gemini` gets the `GOOGLE_API_KEY` fallback (PROVIDERS.md):
    /// a user-created provider or another variable name uses only that variable.
    pub(crate) fn has_google_api_key_fallback(&self) -> bool {
        self.provider_type == ProviderType::Gemini
            && self.name == "gemini"
            && self
                .api_key_env
                .as_deref()
                .map(|name| name == "GEMINI_API_KEY")
                .unwrap_or(true)
    }
}

/// Which source supplied the key; never holds the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeySource {
    EnvVar(String),
    ConfigFile,
    GoogleApiKey,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardMode {
    Auto,
    Osc52,
    Command,
}

impl ClipboardMode {
    pub fn parse(name: &str) -> Option<ClipboardMode> {
        match name {
            "auto" => Some(ClipboardMode::Auto),
            "osc52" => Some(ClipboardMode::Osc52),
            "command" => Some(ClipboardMode::Command),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub default_target: String,
    pub prompts_dir: PathBuf,
    /// May live outside `prompts_dir` when the user points it elsewhere.
    pub default_prompt_file: PathBuf,
    pub preview_before_send: bool,
    pub log_bodies: bool,
    pub image_warn_bytes: u64,
    pub theme: String,
    /// Capture hides the terminal's text selection; hold Shift (Option on macOS
    /// terminals) to select text, or turn this off.
    pub mouse: bool,
    pub clipboard: ClipboardMode,
    /// Argv run with `clipboard = "command"`; the text goes to its stdin.
    pub clipboard_command: Option<Vec<String>>,
}

impl Settings {
    pub fn with_defaults(config_dir: &Path) -> Settings {
        let prompts_dir = config_dir.join("prompts");
        Settings {
            default_target: "anthropic:claude-opus-5-5".to_string(),
            default_prompt_file: prompts_dir.join("default.md"),
            prompts_dir,
            preview_before_send: false,
            log_bodies: true,
            image_warn_bytes: 5_000_000,
            theme: "dark".to_string(),
            mouse: true,
            clipboard: ClipboardMode::Auto,
            clipboard_command: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub providers: BTreeMap<String, ProviderConfig>,
    pub models: BTreeMap<String, ModelInfo>,
    pub settings: Settings,
}

impl Config {
    pub fn with_defaults(config_dir: &Path) -> Config {
        Config {
            providers: builtin_providers(),
            models: builtin_models(),
            settings: Settings::with_defaults(config_dir),
        }
    }

    /// Reads `config_file`; a missing file means built-in defaults, never an error.
    ///
    /// Prompt-file defaults come from `config_dir` so `OPEN_PROMPTS_CONFIG` can
    /// point at a shared file without moving the prompts the user edits.
    pub fn load(config_file: &Path, config_dir: &Path) -> Result<Config, ConfigError> {
        match fs::read_to_string(config_file) {
            Ok(text) => Config::from_toml(&text, config_dir),
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                Ok(Config::with_defaults(config_dir))
            }
            Err(source) => Err(ConfigError::Read {
                path: config_file.to_path_buf(),
                source,
            }),
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("provider `{provider}` has unknown type `{type_name}`")]
    UnknownType {
        /// The provider being configured.
        provider: String,
        type_name: String,
    },
    #[error("provider `{provider}` has no `type`")]
    MissingType {
        /// The provider being configured.
        provider: String,
    },
    #[error("provider `{provider}` has no `base_url`")]
    MissingBaseUrl {
        /// The provider being configured.
        provider: String,
    },
    #[error("{context}: {problem}")]
    InvalidField {
        /// Where the field lives, e.g. ``provider `anthropic`, field `models` ``.
        context: String,
        problem: String,
    },
    #[error("`settings` must be a table")]
    SettingsNotTable,
    #[error("`providers` must be a table")]
    ProvidersNotTable,
    #[error("provider `{provider}` must be a table")]
    ProviderNotTable {
        /// The provider whose entry is malformed.
        provider: String,
    },
    #[error("`default_target` is not a valid target: {0}")]
    InvalidDefaultTarget(TargetError),
    #[error("`default_target` names unknown provider `{provider}`")]
    UnknownDefaultProvider {
        /// The provider name from `default_target`.
        provider: String,
    },
    #[error("invalid TOML: {0}")]
    Toml(toml::de::Error),
    #[error("failed to read {path}: {source}")]
    Read {
        /// The file being read.
        path: PathBuf,
        source: io::Error,
    },
    #[error("{path} already exists (use --force to overwrite)")]
    Exists {
        /// The config file that was left alone.
        path: PathBuf,
    },
    #[error("failed to write {path}: {source}")]
    Write {
        /// The file being written.
        path: PathBuf,
        source: io::Error,
    },
}

fn non_empty(key: Option<String>) -> Option<String> {
    key.filter(|key| !key.is_empty())
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::PathBuf;

    use super::{Config, ConfigError, ProviderConfig};

    pub(crate) fn config_dir() -> PathBuf {
        PathBuf::from("/home/matt/.config/open-prompts")
    }

    pub(crate) fn provider<'a>(config: &'a Config, name: &str) -> &'a ProviderConfig {
        config
            .providers
            .get(name)
            .unwrap_or_else(|| panic!("missing provider `{name}`"))
    }

    pub(crate) fn from_toml_error(text: &str) -> ConfigError {
        match Config::from_toml(text, &config_dir()) {
            Ok(_) => panic!("expected `{text}` to fail"),
            Err(error) => error,
        }
    }

    pub(crate) fn fake_env(
        pairs: &[(&'static str, &'static str)],
    ) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use crate::config::test_support::{config_dir, provider};

    use super::*;

    #[test]
    fn debug_output_does_not_reveal_keys() -> Result<(), Box<dyn Error>> {
        let text = r#"
[providers.anthropic]
api_key = "test-secret-value"
default_params = { token = "test-param-secret" }

[providers.anthropic.headers]
authorization = "Bearer test-header-secret"
x-mode = "fast"
"#;
        let config = Config::from_toml(text, &config_dir())?;

        let debug = format!("{:?}", provider(&config, "anthropic"));
        assert!(
            !debug.contains("test-secret-value"),
            "leaked the key: {debug}"
        );
        assert!(
            !debug.contains("test-header-secret"),
            "leaked a header value: {debug}"
        );
        assert!(
            !debug.contains("test-param-secret"),
            "leaked a param value: {debug}"
        );
        assert!(
            debug.contains("<masked>"),
            "values were not masked: {debug}"
        );
        Ok(())
    }

    #[test]
    fn the_debug_url_hides_credentials() {
        let url = masked_base_url("https://user:test-url-secret@example.test/v1");
        assert!(
            !url.contains("test-url-secret"),
            "leaked URL credentials: {url}"
        );
        assert!(url.contains("example.test"), "unexpected URL: {url}");
    }

    #[test]
    fn the_key_source_agrees_with_configured_and_finds_the_key() -> Result<(), Box<dyn Error>> {
        use crate::config::test_support::fake_env;

        let config = Config::from_toml(
            r#"
[providers.anthropic]
api_key = "test-file-key"
api_key_env = "MY_ANTHROPIC_KEY"
"#,
            &config_dir(),
        )?;
        let anthropic = provider(&config, "anthropic");
        let env = fake_env(&[("MY_ANTHROPIC_KEY", "test-env-key")]);
        assert_eq!(
            anthropic.api_key_source_from(&env),
            KeySource::EnvVar("MY_ANTHROPIC_KEY".to_string())
        );
        assert!(anthropic.is_configured_from(&env));
        let empty = fake_env(&[("MY_ANTHROPIC_KEY", "")]);
        assert_eq!(anthropic.api_key_source_from(&empty), KeySource::ConfigFile);
        assert_eq!(
            anthropic.resolved_api_key_from(&empty).as_deref(),
            Some("test-file-key")
        );
        assert!(anthropic.is_configured_from(&empty));

        let defaults = Config::with_defaults(&config_dir());
        let gemini = provider(&defaults, "gemini");
        let google = fake_env(&[("GOOGLE_API_KEY", "test-google-key")]);
        assert_eq!(gemini.api_key_source_from(&google), KeySource::GoogleApiKey);
        assert_eq!(
            gemini.resolved_api_key_from(&google).as_deref(),
            Some("test-google-key")
        );
        assert!(gemini.is_configured_from(&google));
        let none = fake_env(&[]);
        assert_eq!(gemini.api_key_source_from(&none), KeySource::None);
        assert!(!gemini.is_configured_from(&none));

        let openai = provider(&defaults, "openai");
        assert_eq!(openai.api_key_source_from(&none), KeySource::None);
        assert!(!openai.is_configured_from(&none));
        let openai_env = fake_env(&[("OPENAI_API_KEY", "test-key")]);
        assert_eq!(
            openai.api_key_source_from(&openai_env),
            KeySource::EnvVar("OPENAI_API_KEY".to_string())
        );
        assert!(openai.is_configured_from(&openai_env));

        let ollama = provider(&defaults, "ollama");
        assert_eq!(ollama.api_key_source_from(&none), KeySource::None);
        assert!(ollama.is_configured_from(&none));
        Ok(())
    }
}
