//! Configuration types, built-in provider defaults and TOML loading/merging.
//!
//! This module must not perform HTTP, touch SQLite or render anything.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use reqwest::Url;
use serde_json::{Map, Value};
use thiserror::Error;

use crate::target::{Target, TargetError};

/// Built-in defaults live in `docs/PROVIDERS.md`; keep this module in step with it.
const SUGGESTED_ANTHROPIC_MODELS: &[&str] = &[
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-haiku-5-5",
    "claude-fable-5-2",
];
const SUGGESTED_OPENAI_MODELS: &[&str] = &["gpt-6.2-astra", "gpt-6.2-sol", "gpt-6-luna"];
const SUGGESTED_GEMINI_MODELS: &[&str] = &[
    "gemini-4-argon",
    "gemini-3.8-flash",
    "gemini-3.5-flash-lite",
    "gemini-3.1-pro-preview",
];

/// Provider wire dialects the app knows how to speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderType {
    /// Anthropic Messages API.
    Anthropic,
    /// OpenAI Chat Completions and every compatible server.
    OpenAi,
    /// Google Gemini API.
    Gemini,
}

impl ProviderType {
    /// Parse the TOML `type` value. `None` means no adapter exists for it.
    pub fn parse(name: &str) -> Option<ProviderType> {
        match name {
            "anthropic" => Some(ProviderType::Anthropic),
            "openai" => Some(ProviderType::OpenAi),
            "gemini" => Some(ProviderType::Gemini),
            _ => None,
        }
    }
}

/// One configured provider endpoint.
#[derive(Clone, PartialEq)]
pub struct ProviderConfig {
    /// Name used in targets and in the `[providers.<name>]` table.
    pub name: String,
    /// Which adapter speaks to this endpoint.
    pub provider_type: ProviderType,
    /// Key written in the config file; prefer [`Self::api_key_env`].
    pub api_key: Option<String>,
    /// Environment variable holding the key; wins over `api_key`.
    pub api_key_env: Option<String>,
    /// Endpoint base; each adapter appends its API path.
    pub base_url: String,
    /// Model used for new chats on this provider.
    pub default_model: Option<String>,
    /// Model suggestions for the picker; live lists are added to them.
    pub models: Vec<String>,
    /// Params copied into a new chat on this provider.
    pub default_params: Map<String, Value>,
    /// Headers sent on every request to this provider.
    pub headers: BTreeMap<String, String>,
    /// Role of the system message for OpenAI-compatible providers.
    pub system_role: String,
    /// A local endpoint counts as configured without a key.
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

/// A `Debug` view of a base URL with any embedded credentials removed.
fn masked_base_url(base_url: &str) -> String {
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

/// A `Debug` view of provider headers with every value redacted.
///
/// A provider may authenticate with any header name, so no value is safe to
/// print in a diagnostic dump.
fn masked_headers(headers: &BTreeMap<String, String>) -> BTreeMap<String, &'static str> {
    headers
        .keys()
        .map(|name| (name.clone(), "<masked>"))
        .collect()
}

/// A `Debug` view of default params with every value redacted.
///
/// Params are user-supplied body fields, and a compatible server may accept a
/// token there, so no value is safe to print either.
fn masked_params(params: &Map<String, Value>) -> BTreeMap<String, &'static str> {
    params
        .keys()
        .map(|name| (name.clone(), "<masked>"))
        .collect()
}

#[allow(dead_code)] // Wired in by T9 (engine) and T11/T12 (CLI, TUI); remove then.
impl ProviderConfig {
    /// The API key: the env var named in `api_key_env` wins over `api_key`;
    /// Gemini also accepts `GOOGLE_API_KEY` when neither is set.
    ///
    /// The process environment cannot change while the app runs (the app never
    /// calls `set_var`), and a wire request is assembled once per send, so the
    /// preview and the request always see the same key.
    pub fn resolved_api_key(&self) -> Option<String> {
        self.resolved_api_key_from(&|name| std::env::var(name).ok())
    }

    /// Whether requests can be made: enabled, and either local or keyed.
    pub fn is_configured(&self) -> bool {
        self.is_configured_from(&|name| std::env::var(name).ok())
    }

    fn resolved_api_key_from(&self, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        let from_env = self.api_key_env.as_deref().and_then(env);
        // An empty variable counts as unset, so the file key (if any) is used.
        if let Some(key) = non_empty(from_env) {
            return Some(key);
        }
        if let Some(key) = non_empty(self.api_key.clone()) {
            return Some(key);
        }
        // docs/PROVIDERS.md gives the built-in `gemini` provider two key env
        // vars: GEMINI_API_KEY and, as a fallback, GOOGLE_API_KEY. The fallback
        // belongs to that built-in only: a user-created Gemini-typed provider,
        // or one that names another variable, uses only that variable (and
        // `api_key`). Other provider types never get a second source.
        let builtin_gemini_env = self.name == "gemini"
            && self
                .api_key_env
                .as_deref()
                .map(|name| name == "GEMINI_API_KEY")
                .unwrap_or(true);
        if self.provider_type == ProviderType::Gemini
            && builtin_gemini_env
            && let Some(key) = non_empty(env("GOOGLE_API_KEY"))
        {
            return Some(key);
        }
        None
    }

    fn is_configured_from(&self, env: &dyn Fn(&str) -> Option<String>) -> bool {
        self.enabled && (self.local || self.resolved_api_key_from(env).is_some())
    }
}

/// Global settings, with path defaults derived from the config directory.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Target given to new chats when the model picker opens.
    pub default_target: String,
    /// Directory holding system prompt files.
    pub prompts_dir: PathBuf,
    /// File copied when a chat gets a new prompt file. It may live outside
    /// `prompts_dir` when the user points it elsewhere.
    pub default_prompt_file: PathBuf,
    /// Show the request preview before sending.
    pub preview_before_send: bool,
    /// Keep raw response text in the exchange log.
    pub log_bodies: bool,
    /// Warn before attaching an image larger than this.
    pub image_warn_bytes: u64,
    /// `dark` or `light`.
    pub theme: String,
}

impl Settings {
    /// Defaults for a configuration living in `config_dir`.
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
        }
    }
}

/// The whole loaded configuration: providers by name plus global settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Providers keyed by the name used in targets.
    pub providers: BTreeMap<String, ProviderConfig>,
    /// Global settings.
    pub settings: Settings,
}

impl Config {
    /// Built-in defaults: the four providers from PRODUCT_SPEC §F1 and no user file.
    pub fn with_defaults(config_dir: &Path) -> Config {
        Config {
            providers: builtin_providers(),
            settings: Settings::with_defaults(config_dir),
        }
    }

    /// Read `config_file`. A missing file means built-in defaults, never an error.
    ///
    /// Prompt-file defaults come from `config_dir`, not from the file's
    /// directory, so `OPEN_PROMPTS_CONFIG` can point at a shared file without
    /// moving the prompts the user edits.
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

    /// Merge a TOML document over the built-in defaults.
    ///
    /// Built-in providers keep every field the document omits; providers the
    /// document adds need `type` and `base_url`. `default_params` and `headers`
    /// merge one level deep; every other field replaces its default.
    pub fn from_toml(text: &str, config_dir: &Path) -> Result<Config, ConfigError> {
        let document = text.parse::<toml::Table>().map_err(ConfigError::Toml)?;
        let mut config = Config::with_defaults(config_dir);

        // A typo in a section name must not silently do nothing.
        for field in document.keys() {
            if field != "settings" && field != "providers" {
                return Err(unknown_field("configuration", field));
            }
        }

        if let Some(settings) = document.get("settings") {
            let table = settings.as_table().ok_or(ConfigError::SettingsNotTable)?;
            config.settings = settings_with(&config.settings, table)?;
        }

        if let Some(providers) = document.get("providers") {
            let table = providers.as_table().ok_or(ConfigError::ProvidersNotTable)?;
            for (name, value) in table {
                let fields = value
                    .as_table()
                    .ok_or_else(|| ConfigError::ProviderNotTable {
                        provider: name.clone(),
                    })?;
                let provider = provider_from(name, fields, config.providers.get(name))?;
                config.providers.insert(name.clone(), provider);
            }
        }

        let target = Target::parse(&config.settings.default_target)
            .map_err(ConfigError::InvalidDefaultTarget)?;
        // A disabled provider still exists here; whether it is offered is the
        // picker's concern.
        if !config.providers.contains_key(&target.provider) {
            return Err(ConfigError::UnknownDefaultProvider {
                provider: target.provider,
            });
        }

        Ok(config)
    }
}

/// Why a configuration file could not be loaded or written.
#[derive(Debug, Error)]
pub enum ConfigError {
    /// A provider names a `type` the app has no adapter for.
    #[error("provider `{provider}` has unknown type `{type_name}`")]
    UnknownType {
        /// The provider being configured.
        provider: String,
        /// The unsupported type value.
        type_name: String,
    },
    /// A provider the document adds does not say which adapter to use.
    #[error("provider `{provider}` has no `type`")]
    MissingType {
        /// The provider being configured.
        provider: String,
    },
    /// A provider the document adds has no endpoint.
    #[error("provider `{provider}` has no `base_url`")]
    MissingBaseUrl {
        /// The provider being configured.
        provider: String,
    },
    /// A field holds a value of the wrong TOML type.
    #[error("{context}: {problem}")]
    InvalidField {
        /// Where the field lives, e.g. ``provider `anthropic`, field `models` ``.
        context: String,
        /// What the value should have been.
        problem: String,
    },
    /// The `settings` key is not a table.
    #[error("`settings` must be a table")]
    SettingsNotTable,
    /// The `providers` key is not a table.
    #[error("`providers` must be a table")]
    ProvidersNotTable,
    /// One entry under `providers` is not a table.
    #[error("provider `{provider}` must be a table")]
    ProviderNotTable {
        /// The provider whose entry is malformed.
        provider: String,
    },
    /// `settings.default_target` is not `provider:model`.
    #[error("`default_target` is not a valid target: {0}")]
    InvalidDefaultTarget(TargetError),
    /// `settings.default_target` names a provider that is not configured.
    #[error("`default_target` names unknown provider `{provider}`")]
    UnknownDefaultProvider {
        /// The provider name from `default_target`.
        provider: String,
    },
    /// The document is not valid TOML.
    #[error("invalid TOML: {0}")]
    Toml(toml::de::Error),
    /// The file could not be read.
    #[error("failed to read {path}: {source}")]
    Read {
        /// The file being read.
        path: PathBuf,
        /// The underlying I/O error.
        source: io::Error,
    },
    /// `init` found an existing config file and was not forced to replace it.
    #[error("{path} already exists (use --force to overwrite)")]
    Exists {
        /// The config file that was left alone.
        path: PathBuf,
    },
    /// A file could not be written.
    #[error("failed to write {path}: {source}")]
    Write {
        /// The file being written.
        path: PathBuf,
        /// The underlying I/O error.
        source: io::Error,
    },
}

/// The built-in providers from `docs/PROVIDERS.md`.
fn builtin_providers() -> BTreeMap<String, ProviderConfig> {
    let mut providers = BTreeMap::new();

    providers.insert(
        "anthropic".to_string(),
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
        },
    );

    providers.insert(
        "openai".to_string(),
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
        },
    );

    providers.insert(
        "gemini".to_string(),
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
        },
    );

    providers.insert(
        "ollama".to_string(),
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
        },
    );

    providers
}

/// A provider with no built-in defaults, before the document is merged in.
fn blank_provider(name: &str) -> ProviderConfig {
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

/// Merge one `[providers.<name>]` table over its built-in default.
fn provider_from(
    name: &str,
    fields: &toml::Table,
    builtin: Option<&ProviderConfig>,
) -> Result<ProviderConfig, ConfigError> {
    // A built-in already supplies its type; a new provider must name one. The
    // system role is only meaningful for OpenAI-compatible providers.
    let (mut provider, mut type_seen) = match builtin {
        Some(builtin) => (builtin.clone(), true),
        None => (blank_provider(name), false),
    };
    let context = format!("provider `{name}`");
    let mut document_system_role = false;

    for (field, value) in fields {
        match field.as_str() {
            "type" => {
                let type_name = value
                    .as_str()
                    .ok_or_else(|| invalid(&context, field, "must be a string"))?;
                provider.provider_type =
                    ProviderType::parse(type_name).ok_or_else(|| ConfigError::UnknownType {
                        provider: name.to_string(),
                        type_name: type_name.to_string(),
                    })?;
                type_seen = true;
            }
            "api_key" => provider.api_key = Some(key_field(&context, field, value)?),
            "api_key_env" => provider.api_key_env = Some(key_field(&context, field, value)?),
            "base_url" => provider.base_url = string_field(&context, field, value)?,
            "default_model" => {
                provider.default_model = Some(string_field(&context, field, value)?);
            }
            "models" => provider.models = models_field(&context, field, value)?,
            "default_params" => merge_params(&mut provider, &context, field, value)?,
            "headers" => merge_headers(&mut provider, &context, field, value)?,
            "system_role" => {
                provider.system_role = string_field(&context, field, value)?;
                document_system_role = true;
            }
            "local" => provider.local = bool_field(&context, field, value)?,
            "enabled" => provider.enabled = bool_field(&context, field, value)?,
            // Reject unknown fields: `defualt_model` should be an error, not a
            // setting that silently changes nothing.
            other => return Err(unknown_field(&context, other)),
        }
    }

    finish_provider(name, &mut provider, type_seen, document_system_role)?;
    Ok(provider)
}

/// Reject a provider with no adapter, endpoint or applicable role, and fill the
/// OpenAI role default.
fn finish_provider(
    name: &str,
    provider: &mut ProviderConfig,
    type_known: bool,
    document_system_role: bool,
) -> Result<(), ConfigError> {
    if !type_known {
        return Err(ConfigError::MissingType {
            provider: name.to_string(),
        });
    }
    if provider.base_url.is_empty() {
        return Err(ConfigError::MissingBaseUrl {
            provider: name.to_string(),
        });
    }
    if !valid_base_url(&provider.base_url) {
        return Err(ConfigError::InvalidField {
            context: format!("provider `{name}`"),
            problem: "`base_url` must be an absolute http(s) URL with a host and no credentials"
                .to_string(),
        });
    }
    // Every `ProviderConfig` carries a role because the struct is uniform, but
    // only OpenAI-compatible providers read it. Setting it on another type is a
    // mistake; leaving it at the built-in `system` value is not.
    if document_system_role && provider.provider_type != ProviderType::OpenAi {
        return Err(ConfigError::InvalidField {
            context: format!("provider `{name}`"),
            problem: "`system_role` only applies to OpenAI-compatible providers".to_string(),
        });
    }
    if !document_system_role && provider.provider_type == ProviderType::OpenAi {
        provider.system_role = if is_openai_cloud(&provider.base_url) {
            "developer".to_string()
        } else {
            "system".to_string()
        };
    }
    Ok(())
}

/// Whether the base URL points at the OpenAI API host itself.
///
/// A prefix check would also match lookalike hosts such as
/// `api.openai.com.example`, which speak a different API.
fn is_openai_cloud(base_url: &str) -> bool {
    match Url::parse(base_url) {
        Ok(url) => url
            .host_str()
            .map(|host| host.eq_ignore_ascii_case("api.openai.com"))
            .unwrap_or(false),
        Err(_) => false,
    }
}

/// Whether `base_url` is an absolute http(s) URL with a host and no credentials.
///
/// Keys belong in `api_key`; a credential embedded in the URL would be sent to
/// every proxy that logs it, so it is rejected rather than silently accepted.
fn valid_base_url(base_url: &str) -> bool {
    match Url::parse(base_url) {
        Ok(url) => {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
        }
        Err(_) => false,
    }
}

/// Merge the `[settings]` table over the defaults. Paths are taken literally;
/// the app does not expand `~` or environment variables.
fn settings_with(defaults: &Settings, table: &toml::Table) -> Result<Settings, ConfigError> {
    let context = "settings";
    let mut settings = defaults.clone();
    let mut prompts_dir = defaults.prompts_dir.clone();
    let mut default_prompt_file = None;

    for (field, value) in table {
        match field.as_str() {
            "prompts_dir" => prompts_dir = PathBuf::from(string_field(context, field, value)?),
            "default_prompt_file" => {
                default_prompt_file = Some(PathBuf::from(string_field(context, field, value)?));
            }
            "default_target" => settings.default_target = string_field(context, field, value)?,
            "preview_before_send" => {
                settings.preview_before_send = bool_field(context, field, value)?;
            }
            "log_bodies" => settings.log_bodies = bool_field(context, field, value)?,
            "image_warn_bytes" => settings.image_warn_bytes = u64_field(context, field, value)?,
            "theme" => settings.theme = string_field(context, field, value)?,
            other => return Err(unknown_field(context, other)),
        }
    }

    // A changed `prompts_dir` moves the default prompt file with it, unless the
    // user named a file explicitly.
    settings.prompts_dir = prompts_dir;
    settings.default_prompt_file =
        default_prompt_file.unwrap_or_else(|| settings.prompts_dir.join("default.md"));
    Ok(settings)
}

/// Build the error for a field with the wrong TOML type.
fn invalid(context: &str, field: &str, problem: &str) -> ConfigError {
    ConfigError::InvalidField {
        context: format!("{context}, field `{field}`"),
        problem: problem.to_string(),
    }
}

/// Build the error for a field the app does not know.
fn unknown_field(context: &str, field: &str) -> ConfigError {
    ConfigError::InvalidField {
        context: context.to_string(),
        problem: format!("unknown field `{field}`"),
    }
}

fn string_field(context: &str, field: &str, value: &toml::Value) -> Result<String, ConfigError> {
    value
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| invalid(context, field, "must be a string"))
}

/// A key or key-variable name: an empty string is a mistake, not "unset".
fn key_field(context: &str, field: &str, value: &toml::Value) -> Result<String, ConfigError> {
    let text = string_field(context, field, value)?;
    if text.is_empty() {
        return Err(invalid(context, field, "must not be empty"));
    }
    Ok(text)
}

fn bool_field(context: &str, field: &str, value: &toml::Value) -> Result<bool, ConfigError> {
    value
        .as_bool()
        .ok_or_else(|| invalid(context, field, "must be a boolean"))
}

fn u64_field(context: &str, field: &str, value: &toml::Value) -> Result<u64, ConfigError> {
    let number = value.as_integer().ok_or_else(|| {
        invalid(
            context,
            field,
            "must be a non-negative integer (a TOML integer, not a string or float)",
        )
    })?;
    u64::try_from(number).map_err(|_| invalid(context, field, "must be a non-negative integer"))
}

fn models_field(
    context: &str,
    field: &str,
    value: &toml::Value,
) -> Result<Vec<String>, ConfigError> {
    let items = value
        .as_array()
        .ok_or_else(|| invalid(context, field, "must be an array of strings"))?;
    let mut models = Vec::with_capacity(items.len());
    for item in items {
        let model = item
            .as_str()
            .ok_or_else(|| invalid(context, field, "must be an array of strings"))?;
        models.push(model.to_string());
    }
    Ok(models)
}

/// Merge `default_params` one level deep: user keys replace defaults, the rest remain.
fn merge_params(
    provider: &mut ProviderConfig,
    context: &str,
    field: &str,
    value: &toml::Value,
) -> Result<(), ConfigError> {
    let table = value
        .as_table()
        .ok_or_else(|| invalid(context, field, "must be a table"))?;
    for (name, item) in table {
        let json = toml_to_json(item).ok_or_else(|| ConfigError::InvalidField {
            // Name the offending value so a user can find it in the file.
            context: format!("{context}, field `{field}.{name}`"),
            problem: "must be a string, number, boolean, array or table".to_string(),
        })?;
        provider.default_params.insert(name.clone(), json);
    }
    Ok(())
}

/// Merge `headers` one level deep: user keys replace defaults, the rest remain.
fn merge_headers(
    provider: &mut ProviderConfig,
    context: &str,
    field: &str,
    value: &toml::Value,
) -> Result<(), ConfigError> {
    let table = value
        .as_table()
        .ok_or_else(|| invalid(context, field, "must be a table of strings"))?;
    for (name, header) in table {
        let text = header
            .as_str()
            .ok_or_else(|| invalid(context, field, "must be a table of strings"))?;
        provider.headers.insert(name.clone(), text.to_string());
    }
    Ok(())
}

/// Convert a TOML value to JSON. TOML dates have no JSON form, so they fail.
fn toml_to_json(value: &toml::Value) -> Option<Value> {
    match value {
        toml::Value::String(text) => Some(Value::String(text.clone())),
        toml::Value::Integer(number) => Some(Value::from(*number)),
        toml::Value::Float(number) => serde_json::Number::from_f64(*number).map(Value::Number),
        toml::Value::Boolean(flag) => Some(Value::Bool(*flag)),
        toml::Value::Array(items) => items
            .iter()
            .map(toml_to_json)
            .collect::<Option<Vec<Value>>>()
            .map(Value::Array),
        toml::Value::Table(table) => {
            let mut object = Map::new();
            for (key, item) in table {
                object.insert(key.clone(), toml_to_json(item)?);
            }
            Some(Value::Object(object))
        }
        toml::Value::Datetime(_) => None,
    }
}

fn non_empty(key: Option<String>) -> Option<String> {
    key.filter(|key| !key.is_empty())
}

fn strings(items: &[&str]) -> Vec<String> {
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

/// The `open-prompts init` starter file. Keys come from environment variables,
/// so the file never contains a secret.
const SAMPLE_CONFIG: &str = r#"# open-prompts configuration.
#
# Every field you leave out keeps its built-in default (see docs/PROVIDERS.md),
# so this file only needs the values you want to change. Prefer api_key_env:
# a plain `api_key` here is stored unencrypted.

[settings]
default_target = "anthropic:claude-opus-5-5"
# preview_before_send = false
# log_bodies = true
# image_warn_bytes = 5000000
# theme = "dark"

[providers.anthropic]
api_key_env = "ANTHROPIC_API_KEY"
default_params = { max_tokens = 16000 }

[providers.openai]
api_key_env = "OPENAI_API_KEY"
system_role = "developer"

[providers.gemini]
api_key_env = "GEMINI_API_KEY"

[providers.ollama]
base_url = "http://localhost:11434/v1"
local = true
default_model = "llama3.3"

# Any other OpenAI-compatible endpoint only needs type, base_url, a key and a model.
# It uses the `system` role unless its base_url is api.openai.com (`developer`).
# [providers.openrouter]
# type = "openai"
# base_url = "https://openrouter.ai/api/v1"
# api_key_env = "OPENROUTER_API_KEY"
# default_model = "openrouter/auto"
"#;

/// The starter system prompt copied next to the sample config.
const DEFAULT_PROMPT: &str = "You are a helpful assistant.\n";

/// Write the commented starter config and a `default.md` system prompt.
///
/// This performs blocking file I/O, so callers on the async runtime (the CLI's
/// `init` in T11) must run it under `spawn_blocking`.
///
/// The config file is created with mode 0600 on Unix and is never replaced
/// unless `force` is set. `default.md` is created only when missing, so `init`
/// cannot throw away a prompt the user has edited.
#[allow(dead_code)] // Wired to `open-prompts init` in T11.
pub fn write_sample_config(
    config_file: &Path,
    prompts_dir: &Path,
    force: bool,
) -> Result<(), ConfigError> {
    // Refuse before touching the filesystem: a failed init must not leave a
    // prompt directory behind. `create_config_file` still checks again to cover
    // a file that appears between this check and its `create_new`.
    if !force && config_file.exists() {
        return Err(ConfigError::Exists {
            path: config_file.to_path_buf(),
        });
    }
    // `default.md` is safe to repeat, so create it first; a failed config write
    // must not leave the user without a prompt file.
    write_default_prompt(prompts_dir)?;
    write_config_file(config_file, force)
}

/// Create the config file (mode 0600 on Unix), refusing to replace it unless forced.
fn write_config_file(config_file: &Path, force: bool) -> Result<(), ConfigError> {
    create_parent(config_file)?;
    if force {
        replace_config_file(config_file)
    } else {
        create_config_file(config_file)
    }
}

/// Create a config file that must not exist yet.
fn create_config_file(config_file: &Path) -> Result<(), ConfigError> {
    let mut file = match create_private_file(config_file) {
        Ok(file) => file,
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
            return Err(ConfigError::Exists {
                path: config_file.to_path_buf(),
            });
        }
        Err(source) => {
            return Err(ConfigError::Write {
                path: config_file.to_path_buf(),
                source,
            });
        }
    };
    file.write_all(SAMPLE_CONFIG.as_bytes())
        .map_err(|source| ConfigError::Write {
            path: config_file.to_path_buf(),
            source,
        })
}

/// Replace an existing config file atomically.
///
/// The new contents go to a private temporary file that is renamed over the old
/// one, so a failed write cannot leave a truncated `config.toml`, and the result
/// is 0600 even when the old file was not.
fn replace_config_file(config_file: &Path) -> Result<(), ConfigError> {
    let temp_file = temporary_sibling(config_file)?;
    if let Err(error) = write_temp_config(&temp_file) {
        let _ = fs::remove_file(&temp_file);
        return Err(error);
    }
    fs::rename(&temp_file, config_file).map_err(|source| {
        let _ = fs::remove_file(&temp_file);
        ConfigError::Write {
            path: config_file.to_path_buf(),
            source,
        }
    })?;
    // Make the rename itself durable. Opening a directory is not supported on
    // every platform, so this stays best-effort.
    if let Some(parent) = config_file.parent() {
        let _ = fs::File::open(parent).and_then(|directory| directory.sync_all());
    }
    Ok(())
}

fn write_temp_config(temp_file: &Path) -> Result<(), ConfigError> {
    let mut file = create_private_file(temp_file).map_err(|source| ConfigError::Write {
        path: temp_file.to_path_buf(),
        source,
    })?;
    file.write_all(SAMPLE_CONFIG.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|source| ConfigError::Write {
            path: temp_file.to_path_buf(),
            source,
        })
}

/// Open a new file that no one else can read, on every platform.
fn create_private_file(path: &Path) -> Result<fs::File, io::Error> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// A unique sibling path for the atomic replacement.
fn temporary_sibling(path: &Path) -> Result<PathBuf, ConfigError> {
    let Some(file_name) = path.file_name() else {
        return Err(ConfigError::Write {
            path: path.to_path_buf(),
            source: io::Error::new(
                io::ErrorKind::InvalidInput,
                "the config path has no file name to replace",
            ),
        });
    };
    // The process id separates concurrent processes; the counter separates
    // concurrent calls inside one process (and repeated tests).
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let mut name = file_name.to_os_string();
    name.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    Ok(path.with_file_name(name))
}

/// Create `prompts_dir/default.md`, leaving an existing file untouched.
fn write_default_prompt(prompts_dir: &Path) -> Result<(), ConfigError> {
    let prompt_file = prompts_dir.join("default.md");
    create_parent(&prompt_file)?;
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&prompt_file)
    {
        Ok(mut file) => {
            file.write_all(DEFAULT_PROMPT.as_bytes())
                .map_err(|source| ConfigError::Write {
                    path: prompt_file,
                    source,
                })
        }
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(source) => Err(ConfigError::Write {
            path: prompt_file,
            source,
        }),
    }
}

fn create_parent(path: &Path) -> Result<(), ConfigError> {
    // Only a root or empty path has no parent; the write itself then reports
    // the problem.
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
        path: parent.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;

    fn config_dir() -> PathBuf {
        PathBuf::from("/home/matt/.config/open-prompts")
    }

    fn provider<'a>(config: &'a Config, name: &str) -> &'a ProviderConfig {
        config
            .providers
            .get(name)
            .unwrap_or_else(|| panic!("missing provider `{name}`"))
    }

    /// Parse a document that must fail, returning its error.
    fn from_toml_error(text: &str) -> ConfigError {
        match Config::from_toml(text, &config_dir()) {
            Ok(_) => panic!("expected `{text}` to fail"),
            Err(error) => error,
        }
    }

    fn fake_env(pairs: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        }
    }

    #[test]
    fn builtin_providers_match_the_providers_doc() {
        let config = Config::with_defaults(&config_dir());
        assert_eq!(config.providers.len(), 4);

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

        let ollama = provider(&config, "ollama");
        assert_eq!(ollama.provider_type, ProviderType::OpenAi);
        assert_eq!(ollama.base_url, "http://localhost:11434/v1");
        assert_eq!(ollama.default_model.as_deref(), Some("llama3.3"));
        assert!(ollama.local);
        assert_eq!(ollama.api_key_env, None);
    }

    #[test]
    fn a_key_from_the_environment_makes_a_provider_ready() -> Result<(), Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let config = Config::load(&directory.path().join("config.toml"), directory.path())?;

        let env = fake_env(&[("ANTHROPIC_API_KEY", "test-anthropic-key")]);
        assert!(provider(&config, "anthropic").is_configured_from(&env));
        assert!(!provider(&config, "gemini").is_configured_from(&env));
        assert!(!provider(&config, "openai").is_configured_from(&env));

        assert_eq!(
            config.settings.prompts_dir,
            directory.path().join("prompts")
        );
        assert_eq!(
            config.settings.default_prompt_file,
            directory.path().join("prompts").join("default.md")
        );
        Ok(())
    }

    #[test]
    fn a_user_file_overrides_single_fields() -> Result<(), Box<dyn Error>> {
        let text = "[providers.anthropic]\ndefault_model = \"claude-sonnet-5-5\"\n";
        let config = Config::from_toml(text, &config_dir())?;
        let anthropic = provider(&config, "anthropic");

        assert_eq!(
            anthropic.default_model.as_deref(),
            Some("claude-sonnet-5-5")
        );
        assert_eq!(anthropic.base_url, "https://api.anthropic.com");
        assert_eq!(
            anthropic.default_params.get("max_tokens"),
            Some(&Value::from(16000))
        );
        assert_eq!(anthropic.headers.len(), 1);
        assert_eq!(anthropic.models, strings(SUGGESTED_ANTHROPIC_MODELS));
        Ok(())
    }

    #[test]
    fn a_new_openai_compatible_provider_needs_only_the_basics() -> Result<(), Box<dyn Error>> {
        let text = r#"
[providers.work]
type = "openai"
base_url = "https://llm.example.test/v1"
api_key = "test-work-key"
default_model = "work-model"
"#;
        let config = Config::from_toml(text, &config_dir())?;
        let work = provider(&config, "work");

        assert_eq!(work.provider_type, ProviderType::OpenAi);
        assert_eq!(work.base_url, "https://llm.example.test/v1");
        assert_eq!(work.default_model.as_deref(), Some("work-model"));
        assert_eq!(work.system_role, "system");
        assert!(work.enabled);
        assert!(!work.local);
        assert!(work.models.is_empty());
        assert!(work.default_params.is_empty());
        assert!(work.is_configured_from(&fake_env(&[])));
        Ok(())
    }

    #[test]
    fn a_new_provider_for_the_openai_api_defaults_to_the_developer_role()
    -> Result<(), Box<dyn Error>> {
        let text = r#"
[providers.openai_work]
type = "openai"
base_url = "https://api.openai.com/v1"
default_model = "gpt-6.2-sol"
"#;
        let config = Config::from_toml(text, &config_dir())?;
        assert_eq!(provider(&config, "openai_work").system_role, "developer");
        Ok(())
    }

    #[test]
    fn a_lookalike_openai_host_gets_the_system_role() -> Result<(), Box<dyn Error>> {
        let text = r#"
[providers.lookalike]
type = "openai"
base_url = "https://api.openai.com.example/v1"
default_model = "gpt-6.2-sol"
"#;
        let config = Config::from_toml(text, &config_dir())?;
        assert_eq!(provider(&config, "lookalike").system_role, "system");
        Ok(())
    }

    #[test]
    fn the_openai_host_check_ignores_ports() {
        assert!(is_openai_cloud("https://api.openai.com/v1"));
        assert!(is_openai_cloud("https://api.openai.com:443/v1"));
        assert!(is_openai_cloud("https://API.OPENAI.COM/v1"));
        assert!(!is_openai_cloud("https://api.openai.com.example/v1"));
        assert!(!is_openai_cloud("https://example.test/v1"));
        assert!(!is_openai_cloud("api.openai.com"));
        assert!(!is_openai_cloud("https://"));
        assert!(!is_openai_cloud("https://[::1]:443/v1"));
    }

    #[test]
    fn a_builtin_openai_base_url_override_gets_the_system_role() -> Result<(), Box<dyn Error>> {
        let config = Config::from_toml(
            "[providers.openai]\nbase_url = \"https://proxy.example/v1\"\n",
            &config_dir(),
        )?;
        assert_eq!(provider(&config, "openai").system_role, "system");
        Ok(())
    }

    #[test]
    fn a_builtin_openai_role_override_is_kept() -> Result<(), Box<dyn Error>> {
        let config = Config::from_toml(
            "[providers.openai]\nsystem_role = \"system\"\n",
            &config_dir(),
        )?;
        assert_eq!(provider(&config, "openai").system_role, "system");
        Ok(())
    }

    #[test]
    fn a_new_provider_needs_a_type() {
        let error = from_toml_error("[providers.work]\nbase_url = \"https://x\"\n");
        match error {
            ConfigError::MissingType { provider } => assert_eq!(provider, "work"),
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn a_new_provider_needs_a_base_url() {
        let error = from_toml_error("[providers.work]\ntype = \"openai\"\n");
        assert!(
            matches!(error, ConfigError::MissingBaseUrl { .. }),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn a_base_url_needs_a_valid_http_url() {
        let error = from_toml_error(
            "[providers.work]\ntype = \"openai\"\nbase_url = \"api.openai.com/v1\"\n",
        );
        assert!(
            error.to_string().contains("base_url"),
            "unexpected error: {error}"
        );

        let error =
            from_toml_error("[providers.work]\ntype = \"openai\"\nbase_url = \"http://[::1\"\n");
        assert!(
            error.to_string().contains("base_url"),
            "unexpected error: {error}"
        );

        let error = from_toml_error(
            "[providers.work]\ntype = \"openai\"\nbase_url = \"https://user:key@example.test/v1\"\n",
        );
        assert!(
            error.to_string().contains("base_url"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn the_named_environment_variable_beats_the_file_key() -> Result<(), Box<dyn Error>> {
        let text = r#"
[providers.anthropic]
api_key = "test-file-key"
api_key_env = "MY_ANTHROPIC_KEY"
"#;
        let config = Config::from_toml(text, &config_dir())?;
        let anthropic = provider(&config, "anthropic");

        let env = fake_env(&[("MY_ANTHROPIC_KEY", "test-environment-key")]);
        assert_eq!(
            anthropic.resolved_api_key_from(&env).as_deref(),
            Some("test-environment-key")
        );
        assert_eq!(
            anthropic.resolved_api_key_from(&fake_env(&[])).as_deref(),
            Some("test-file-key")
        );
        Ok(())
    }

    #[test]
    fn an_empty_environment_value_falls_through_to_the_file_key() -> Result<(), Box<dyn Error>> {
        let config = Config::from_toml(
            "[providers.anthropic]\napi_key = \"test-file-key\"\napi_key_env = \"MY_KEY\"\n",
            &config_dir(),
        )?;
        let anthropic = provider(&config, "anthropic");

        let env = fake_env(&[("MY_KEY", "")]);
        assert_eq!(
            anthropic.resolved_api_key_from(&env).as_deref(),
            Some("test-file-key")
        );
        Ok(())
    }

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
    fn gemini_falls_back_to_google_api_key() {
        let config = Config::with_defaults(&config_dir());
        let gemini = provider(&config, "gemini");

        let google = fake_env(&[("GOOGLE_API_KEY", "test-google-key")]);
        assert_eq!(
            gemini.resolved_api_key_from(&google).as_deref(),
            Some("test-google-key")
        );

        let both = fake_env(&[
            ("GEMINI_API_KEY", "test-gemini-key"),
            ("GOOGLE_API_KEY", "test-google-key"),
        ]);
        assert_eq!(
            gemini.resolved_api_key_from(&both).as_deref(),
            Some("test-gemini-key")
        );
    }

    #[test]
    fn a_named_gemini_env_replaces_the_google_fallback() -> Result<(), Box<dyn Error>> {
        let config = Config::from_toml(
            "[providers.gemini]\napi_key_env = \"MY_GEMINI_KEY\"\n",
            &config_dir(),
        )?;
        let gemini = provider(&config, "gemini");

        let google = fake_env(&[("GOOGLE_API_KEY", "test-google-key")]);
        assert_eq!(gemini.resolved_api_key_from(&google), None);

        let named = fake_env(&[
            ("MY_GEMINI_KEY", "test-custom-key"),
            ("GOOGLE_API_KEY", "test-google-key"),
        ]);
        assert_eq!(
            gemini.resolved_api_key_from(&named).as_deref(),
            Some("test-custom-key")
        );
        Ok(())
    }

    #[test]
    fn a_user_gemini_provider_does_not_get_the_google_fallback() -> Result<(), Box<dyn Error>> {
        let config = Config::from_toml(
            "[providers.my_gemini]\ntype = \"gemini\"\nbase_url = \"https://generativelanguage.googleapis.com\"\n",
            &config_dir(),
        )?;
        let my_gemini = provider(&config, "my_gemini");

        let google = fake_env(&[("GOOGLE_API_KEY", "test-google-key")]);
        assert_eq!(my_gemini.resolved_api_key_from(&google), None);
        Ok(())
    }

    #[test]
    fn an_unknown_type_names_the_provider() {
        let error = from_toml_error("[providers.anthropic]\ntype = \"bogus\"\n");
        match error {
            ConfigError::UnknownType {
                provider,
                type_name,
            } => {
                assert_eq!(provider, "anthropic");
                assert_eq!(type_name, "bogus");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn local_providers_are_configured_without_a_key() {
        let config = Config::with_defaults(&config_dir());
        let ollama = provider(&config, "ollama");

        assert!(ollama.local);
        assert_eq!(ollama.resolved_api_key_from(&fake_env(&[])), None);
        assert!(ollama.is_configured_from(&fake_env(&[])));
    }

    #[test]
    fn a_disabled_provider_is_not_configured() -> Result<(), Box<dyn Error>> {
        let config = Config::from_toml("[providers.anthropic]\nenabled = false\n", &config_dir())?;
        let env = fake_env(&[("ANTHROPIC_API_KEY", "test-anthropic-key")]);

        assert!(
            provider(&config, "anthropic")
                .resolved_api_key_from(&env)
                .is_some()
        );
        assert!(!provider(&config, "anthropic").is_configured_from(&env));
        Ok(())
    }

    #[test]
    fn provider_dicts_merge_one_level_deep() -> Result<(), Box<dyn Error>> {
        let text = r#"
[providers.anthropic]
default_params = { max_tokens = 4000, top_k = 5 }

[providers.anthropic.headers]
x-mode = "fast"
"#;
        let config = Config::from_toml(text, &config_dir())?;
        let anthropic = provider(&config, "anthropic");

        assert_eq!(
            anthropic.default_params.get("max_tokens"),
            Some(&Value::from(4000))
        );
        assert_eq!(anthropic.default_params.get("top_k"), Some(&Value::from(5)));
        assert_eq!(
            anthropic
                .headers
                .get("anthropic-version")
                .map(String::as_str),
            Some("2026-10-21")
        );
        assert_eq!(
            anthropic.headers.get("x-mode").map(String::as_str),
            Some("fast")
        );
        Ok(())
    }

    #[test]
    fn settings_override_defaults_and_follow_a_new_prompts_dir() -> Result<(), Box<dyn Error>> {
        let text = r#"
[settings]
default_target = "openai:gpt-6.2-sol"
preview_before_send = true
log_bodies = false
image_warn_bytes = 1024
theme = "light"
prompts_dir = "/prompts"
"#;
        let config = Config::from_toml(text, Path::new("/cfg"))?;

        assert_eq!(config.settings.default_target, "openai:gpt-6.2-sol");
        assert!(config.settings.preview_before_send);
        assert!(!config.settings.log_bodies);
        assert_eq!(config.settings.image_warn_bytes, 1024);
        assert_eq!(config.settings.theme, "light");
        assert_eq!(config.settings.prompts_dir, PathBuf::from("/prompts"));
        assert_eq!(
            config.settings.default_prompt_file,
            PathBuf::from("/prompts/default.md")
        );
        Ok(())
    }

    #[test]
    fn a_malformed_default_target_is_an_error() {
        let error = from_toml_error("[settings]\ndefault_target = \"nocolon\"\n");
        assert!(
            error.to_string().contains("default_target"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn invalid_toml_is_reported() {
        let error = from_toml_error("this is not toml");
        assert!(matches!(error, ConfigError::Toml(_)));
    }

    #[test]
    fn sections_must_be_tables() {
        let error = from_toml_error("providers = 1");
        assert!(matches!(error, ConfigError::ProvidersNotTable));

        let error = from_toml_error("[providers]\nanthropic = 1");
        assert!(matches!(error, ConfigError::ProviderNotTable { .. }));

        let error = from_toml_error("settings = 1");
        assert!(matches!(error, ConfigError::SettingsNotTable));
    }

    #[test]
    fn wrong_field_types_name_the_field() {
        let error = from_toml_error("[providers.anthropic]\nmodels = \"x\"\n");
        assert!(
            error.to_string().contains("models"),
            "unexpected error: {error}"
        );

        let error = from_toml_error("[settings]\nimage_warn_bytes = -1\n");
        assert!(
            error.to_string().contains("image_warn_bytes"),
            "unexpected error: {error}"
        );

        let error =
            from_toml_error("[providers.anthropic]\ndefault_params = { when = 2026-12-10 }\n");
        assert!(
            error.to_string().contains("default_params.when"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn an_empty_key_is_rejected() {
        let error = from_toml_error("[providers.anthropic]\napi_key = \"\"\n");
        assert!(
            error.to_string().contains("api_key"),
            "unexpected error: {error}"
        );
        assert!(
            error.to_string().contains("must not be empty"),
            "unexpected error: {error}"
        );

        let error = from_toml_error("[providers.anthropic]\napi_key_env = \"\"\n");
        assert!(
            error.to_string().contains("api_key_env"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn an_explicit_default_prompt_file_is_kept_beside_a_new_prompts_dir()
    -> Result<(), Box<dyn Error>> {
        let text = r#"
[settings]
prompts_dir = "/prompts"
default_prompt_file = "/shared/base.md"
"#;
        let config = Config::from_toml(text, Path::new("/cfg"))?;

        assert_eq!(config.settings.prompts_dir, PathBuf::from("/prompts"));
        assert_eq!(
            config.settings.default_prompt_file,
            PathBuf::from("/shared/base.md")
        );
        Ok(())
    }

    #[test]
    fn the_default_target_must_name_a_configured_provider() {
        let error = from_toml_error("[settings]\ndefault_target = \"nope:model\"\n");
        assert!(
            error.to_string().contains("unknown provider `nope`"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn unknown_provider_fields_are_rejected() {
        let error = from_toml_error("[providers.anthropic]\ndefualt_model = \"x\"\n");
        assert!(
            error.to_string().contains("unknown field `defualt_model`"),
            "unexpected error: {error}"
        );
        assert!(
            error.to_string().contains("anthropic"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn unknown_settings_are_rejected() {
        let error = from_toml_error("[settings]\npreview_before_sends = true\n");
        assert!(
            error
                .to_string()
                .contains("unknown field `preview_before_sends`"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn unknown_sections_are_rejected() {
        let error = from_toml_error("[provider.anthropic]\ntype = \"anthropic\"\n");
        assert!(
            error.to_string().contains("unknown field `provider`"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn system_role_only_applies_to_openai_compatible_providers() {
        let error = from_toml_error("[providers.gemini]\nsystem_role = \"system\"\n");
        assert!(
            error.to_string().contains("system_role"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn a_refused_init_leaves_the_filesystem_alone() -> Result<(), Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let config_file = directory.path().join("config.toml");
        let prompts_dir = directory.path().join("prompts");
        fs::write(&config_file, "existing config")?;

        let error = match write_sample_config(&config_file, &prompts_dir, false) {
            Ok(()) => panic!("init should refuse an existing config"),
            Err(error) => error,
        };
        assert!(
            matches!(error, ConfigError::Exists { .. }),
            "unexpected error: {error}"
        );
        assert!(
            !prompts_dir.exists(),
            "a refused init created the prompts directory"
        );
        Ok(())
    }

    #[test]
    fn init_creates_the_sample_and_keeps_existing_files() -> Result<(), Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let config_file = directory.path().join("config.toml");
        let prompts_dir = directory.path().join("prompts");

        write_sample_config(&config_file, &prompts_dir, false)?;
        assert!(config_file.exists());
        let prompt_file = prompts_dir.join("default.md");
        assert!(prompt_file.exists());

        // A second init refuses the config file but never touches the prompt.
        fs::write(&prompt_file, "my own prompt")?;
        let error = match write_sample_config(&config_file, &prompts_dir, false) {
            Ok(()) => panic!("a second init should refuse to overwrite"),
            Err(error) => error,
        };
        assert!(
            matches!(error, ConfigError::Exists { .. }),
            "unexpected error: {error}"
        );

        write_sample_config(&config_file, &prompts_dir, true)?;
        assert_eq!(fs::read_to_string(&prompt_file)?, "my own prompt");
        Ok(())
    }

    #[test]
    fn the_sample_config_parses_with_the_builtin_defaults() -> Result<(), Box<dyn Error>> {
        let config = Config::from_toml(SAMPLE_CONFIG, &config_dir())?;

        assert_eq!(config.providers.len(), 4);
        assert_eq!(
            provider(&config, "anthropic")
                .default_params
                .get("max_tokens"),
            Some(&Value::from(16000))
        );
        assert!(provider(&config, "ollama").local);
        Ok(())
    }

    #[test]
    fn paths_are_taken_literally() -> Result<(), Box<dyn Error>> {
        let config = Config::from_toml("[settings]\nprompts_dir = \"~/prompts\"\n", &config_dir())?;
        assert_eq!(config.settings.prompts_dir, PathBuf::from("~/prompts"));
        assert_eq!(
            config.settings.default_prompt_file,
            PathBuf::from("~/prompts").join("default.md")
        );
        Ok(())
    }

    #[test]
    fn an_overridden_config_file_keeps_prompts_in_the_config_directory()
    -> Result<(), Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let config_file = directory.path().join("shared-settings.toml");
        let config_dir = directory.path().join("config");
        fs::write(
            &config_file,
            "[settings]\ndefault_target = \"anthropic:claude-opus-5-5\"\n",
        )?;

        let config = Config::load(&config_file, &config_dir)?;
        assert_eq!(config.settings.prompts_dir, config_dir.join("prompts"));
        assert_eq!(
            config.settings.default_prompt_file,
            config_dir.join("prompts").join("default.md")
        );
        Ok(())
    }

    #[test]
    fn a_config_path_without_a_file_name_is_an_error() {
        let error = match temporary_sibling(Path::new("/")) {
            Ok(path) => panic!("unexpected temp path: {}", path.display()),
            Err(error) => error,
        };
        assert!(
            matches!(error, ConfigError::Write { .. }),
            "unexpected error: {error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_sample_config_is_private_on_unix() -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir()?;
        let config_file = directory.path().join("config.toml");
        write_sample_config(&config_file, &directory.path().join("prompts"), false)?;

        let mode = fs::metadata(&config_file)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn init_force_tightens_permissions_and_replaces_the_file() -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir()?;
        let config_file = directory.path().join("config.toml");
        fs::write(&config_file, "old contents")?;
        fs::set_permissions(&config_file, fs::Permissions::from_mode(0o644))?;

        write_sample_config(&config_file, &directory.path().join("prompts"), true)?;

        let mode = fs::metadata(&config_file)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(
            fs::read_to_string(&config_file)?.contains("open-prompts configuration"),
            "force did not replace the file"
        );
        Ok(())
    }
}
