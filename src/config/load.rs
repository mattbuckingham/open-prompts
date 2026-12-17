//! TOML parsing and merging of a user config file over the built-in defaults.
//! Every unknown field is rejected and every value checked; no file writes or HTTP.

use std::path::{Path, PathBuf};

use reqwest::Url;
use serde_json::{Map, Value};

use crate::target::Target;

use super::models::model_from;
use super::providers::blank_provider;
use super::{ClipboardMode, Config, ConfigError, ProviderConfig, ProviderType, Settings};

impl Config {
    /// Built-in providers keep omitted fields; new ones need `type` and `base_url`.
    /// `default_params` and `headers` merge one level deep; other fields replace defaults.
    pub fn from_toml(text: &str, config_dir: &Path) -> Result<Config, ConfigError> {
        let document = text.parse::<toml::Table>().map_err(ConfigError::Toml)?;
        let mut config = Config::with_defaults(config_dir);

        // A typo in a section name must not silently do nothing.
        for field in document.keys() {
            if field != "settings" && field != "providers" && field != "models" {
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

        if let Some(models) = document.get("models") {
            let table = models.as_table().ok_or_else(|| ConfigError::InvalidField {
                context: "models".to_string(),
                problem: "must be a table".to_string(),
            })?;
            for (name, value) in table {
                let fields = value.as_table().ok_or_else(|| ConfigError::InvalidField {
                    context: "configuration".to_string(),
                    problem: format!("model `{name}` must be a table"),
                })?;
                let model = model_from(name, fields, config.models.get(name))?;
                config.models.insert(name.clone(), model);
            }
        }

        let target = Target::parse(&config.settings.default_target)
            .map_err(ConfigError::InvalidDefaultTarget)?;
        // A disabled provider still exists here; the picker decides whether to offer it.
        if !config.providers.contains_key(&target.provider) {
            return Err(ConfigError::UnknownDefaultProvider {
                provider: target.provider,
            });
        }

        Ok(config)
    }
}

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
            // A typo such as `defualt_model` should be an error, not silently ignored.
            other => return Err(unknown_field(&context, other)),
        }
    }

    finish_provider(name, &mut provider, type_seen, document_system_role)?;
    Ok(provider)
}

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

/// Compares the exact host: a prefix check would match lookalike hosts such as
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

/// Paths are taken literally; the app does not expand `~` or environment variables.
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
            "mouse" => settings.mouse = bool_field(context, field, value)?,
            "clipboard" => {
                let name = string_field(context, field, value)?;
                settings.clipboard = ClipboardMode::parse(&name).ok_or_else(|| {
                    invalid(context, field, "must be one of auto, osc52 or command")
                })?;
            }
            "clipboard_command" => {
                settings.clipboard_command = Some(command_field(context, field, value)?);
            }
            other => return Err(unknown_field(context, other)),
        }
    }

    if settings.clipboard == ClipboardMode::Command && settings.clipboard_command.is_none() {
        return Err(ConfigError::InvalidField {
            context: context.to_string(),
            problem:
                "`clipboard = \"command\"` needs `clipboard_command` (an argv list, text on stdin)"
                    .to_string(),
        });
    }

    // A changed `prompts_dir` moves the default prompt file with it, unless the
    // user named a file explicitly.
    settings.prompts_dir = prompts_dir;
    settings.default_prompt_file =
        default_prompt_file.unwrap_or_else(|| settings.prompts_dir.join("default.md"));
    Ok(settings)
}

fn invalid(context: &str, field: &str, problem: &str) -> ConfigError {
    ConfigError::InvalidField {
        context: format!("{context}, field `{field}`"),
        problem: problem.to_string(),
    }
}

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

fn command_field(
    context: &str,
    field: &str,
    value: &toml::Value,
) -> Result<Vec<String>, ConfigError> {
    let items = value
        .as_array()
        .ok_or_else(|| invalid(context, field, "must be an array of strings"))?;
    if items.is_empty() {
        return Err(invalid(context, field, "must not be empty"));
    }
    let mut argv = Vec::with_capacity(items.len());
    for item in items {
        let part = item
            .as_str()
            .ok_or_else(|| invalid(context, field, "must be an array of strings"))?;
        argv.push(part.to_string());
    }
    Ok(argv)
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

/// TOML dates have no JSON form, so they fail.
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

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use crate::config::providers::{SUGGESTED_ANTHROPIC_MODELS, strings};
    use crate::config::test_support::{config_dir, fake_env, from_toml_error, provider};

    use super::*;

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
    fn a_deepseek_key_from_the_environment_makes_the_builtin_ready() -> Result<(), Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let config = Config::load(&directory.path().join("config.toml"), directory.path())?;

        let env = fake_env(&[("DEEPSEEK_API_KEY", "test-deepseek-key")]);
        assert!(provider(&config, "deepseek").is_configured_from(&env));
        assert!(!provider(&config, "anthropic").is_configured_from(&env));
        Ok(())
    }

    #[test]
    fn a_deepseek_file_keeps_the_builtin_base_url_and_key_env() -> Result<(), Box<dyn Error>> {
        let text = "[providers.deepseek]\ndefault_model = \"deepseek-v4-pro\"\n";
        let config = Config::from_toml(text, &config_dir())?;
        let deepseek = provider(&config, "deepseek");

        assert_eq!(deepseek.default_model.as_deref(), Some("deepseek-v4-pro"));
        assert_eq!(deepseek.base_url, "https://api.deepseek.com");
        assert_eq!(deepseek.api_key_env.as_deref(), Some("DEEPSEEK_API_KEY"));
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
mouse = false
prompts_dir = "/prompts"
"#;
        let config = Config::from_toml(text, Path::new("/cfg"))?;

        assert_eq!(config.settings.default_target, "openai:gpt-6.2-sol");
        assert!(config.settings.preview_before_send);
        assert!(!config.settings.log_bodies);
        assert_eq!(config.settings.image_warn_bytes, 1024);
        assert_eq!(config.settings.theme, "light");
        assert!(!config.settings.mouse);
        assert_eq!(config.settings.prompts_dir, PathBuf::from("/prompts"));
        assert_eq!(
            config.settings.default_prompt_file,
            PathBuf::from("/prompts/default.md")
        );
        Ok(())
    }

    #[test]
    fn mouse_capture_is_on_by_default() -> Result<(), Box<dyn Error>> {
        let config = Config::from_toml("[settings]\n", Path::new("/cfg"))?;
        assert!(config.settings.mouse);
        Ok(())
    }

    #[test]
    fn clipboard_settings_parse_and_default_to_auto() -> Result<(), Box<dyn Error>> {
        let defaults = Config::from_toml("[settings]\n", Path::new("/cfg"))?;
        assert_eq!(defaults.settings.clipboard, ClipboardMode::Auto);
        assert_eq!(defaults.settings.clipboard_command, None);

        let text = r#"
[settings]
clipboard = "command"
clipboard_command = ["wl-copy", "--type", "text/plain"]
"#;
        let config = Config::from_toml(text, Path::new("/cfg"))?;
        assert_eq!(config.settings.clipboard, ClipboardMode::Command);
        assert_eq!(
            config.settings.clipboard_command,
            Some(vec![
                "wl-copy".to_string(),
                "--type".to_string(),
                "text/plain".to_string(),
            ])
        );

        let osc52 = Config::from_toml("[settings]\nclipboard = \"osc52\"\n", Path::new("/cfg"))?;
        assert_eq!(osc52.settings.clipboard, ClipboardMode::Osc52);
        Ok(())
    }

    #[test]
    fn clipboard_command_mode_needs_a_command() {
        let error = from_toml_error("[settings]\nclipboard = \"command\"\n");
        let text = error.to_string();
        assert!(text.contains("clipboard_command"), "error: {text}");
        assert!(text.contains("clipboard"), "error: {text}");
    }

    #[test]
    fn an_unknown_clipboard_mode_is_rejected() {
        let error = from_toml_error("[settings]\nclipboard = \"bogus\"\n");
        assert!(error.to_string().contains("clipboard"), "error: {error}");
        assert!(
            error.to_string().contains("auto, osc52 or command"),
            "error: {error}"
        );
        let error = from_toml_error("[settings]\nclipboard_command = []\n");
        assert!(
            error.to_string().contains("clipboard_command"),
            "error: {error}"
        );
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
}
