//! The read-only CLI reports: providers, models, chats, exports and the log.
//!
//! These commands read stored data or a provider's model list. They must not
//! build chat requests, send prompts or print an unmasked credential.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::OnceLock;

use anyhow::{Context, bail};
use serde_json::Value;
use time::{OffsetDateTime, UtcOffset};

use super::{ExportArgs, LogArgs, require_configured};
use crate::config::{Config, KeySource, ProviderConfig, ProviderType, masked_base_url};
use crate::engine;
use crate::paths::Paths;
use crate::prompts;
use crate::storage::{self, ChatId, ExchangeId, MessageId, Outcome, Store};

/// Print each configured provider and whether it has what it needs.
pub fn providers(config: &Config, paths: &Paths) -> anyhow::Result<()> {
    let env = |name: &str| std::env::var(name).ok();
    print!("{}", providers_table(config, &env, &paths.config_file()));
    Ok(())
}

/// The `providers` report as plain aligned text, with a key hint when needed.
pub(super) fn providers_table(
    config: &Config,
    env: &dyn Fn(&str) -> Option<String>,
    config_file: &Path,
) -> String {
    let header = ("PROVIDER", "API", "STATUS");
    let rows: Vec<(String, String, String)> = config
        .providers
        .values()
        .map(|provider| {
            (
                provider.name.clone(),
                provider_api_label(provider.provider_type).to_string(),
                provider_status_text(provider, env),
            )
        })
        .collect();
    let provider_width = rows
        .iter()
        .map(|row| row.0.len())
        .chain(std::iter::once(header.0.len()))
        .max()
        .unwrap_or(header.0.len());
    let api_width = rows
        .iter()
        .map(|row| row.1.len())
        .chain(std::iter::once(header.1.len()))
        .max()
        .unwrap_or(header.1.len());
    let mut lines = vec![format!(
        "{:<provider_width$}  {:<api_width$}  {}",
        header.0, header.1, header.2
    )];
    for (name, api, status) in rows {
        lines.push(format!(
            "{name:<provider_width$}  {api:<api_width$}  {status}"
        ));
    }
    let mut out = lines.join("\n");
    out.push('\n');

    let missing: Vec<&ProviderConfig> = config
        .providers
        .values()
        .filter(|provider| {
            provider.enabled
                && !provider.local
                && provider.api_key_source_from(env) == KeySource::None
        })
        .collect();
    if !missing.is_empty() {
        out.push('\n');
        if let Some(var) = missing[0]
            .api_key_env
            .as_deref()
            .filter(|name| !name.is_empty())
        {
            out.push_str("To use a provider, set its key in your shell, for example:\n");
            let _ = writeln!(out, "  export {var}=...");
        }
        let _ = writeln!(
            out,
            "or set api_key_env (or api_key) under [providers.<name>] in {}.",
            config_file.display()
        );
        if !config_file.exists() {
            out.push_str("Run open-prompts init to create it.\n");
        }
    }
    out
}

/// Ask provider list endpoints for models.
pub async fn models(config: &Config, selected: Option<&str>) -> anyhow::Result<()> {
    let client = engine::new_client()?;
    if let Some(name) = selected {
        let provider = provider_named(config, name)?;
        require_configured(provider)?;
        print_models(provider, &client).await
    } else {
        for provider in config
            .providers
            .values()
            .filter(|provider| provider.enabled)
        {
            if !provider.is_configured() {
                eprintln!("{}: {}", provider.name, provider_status_now(provider));
                continue;
            }
            println!("{}:", provider.name);
            match engine::list_models(&client, provider).await {
                Ok(models) => print_ids(&models),
                Err(error) => eprintln!("{}: {error}", provider.name),
            }
        }
        Ok(())
    }
}

/// List one provider's models.
async fn print_models(provider: &ProviderConfig, client: &reqwest::Client) -> anyhow::Result<()> {
    let models = engine::list_models(client, provider).await?;
    print_ids(&models);
    Ok(())
}

/// Print model IDs, one per line.
fn print_ids(models: &[String]) {
    for model in models {
        println!("{model}");
    }
}

/// The provider named on the command line.
fn provider_named<'a>(config: &'a Config, name: &str) -> anyhow::Result<&'a ProviderConfig> {
    let provider = config
        .providers
        .get(name)
        .ok_or_else(|| anyhow::anyhow!("provider `{name}` is not configured"))?;
    if !provider.enabled {
        bail!("provider `{name}` is disabled");
    }
    Ok(provider)
}

/// The wire protocol the adapter speaks, not the company behind it.
fn provider_api_label(provider_type: ProviderType) -> &'static str {
    match provider_type {
        ProviderType::Anthropic => "Anthropic Messages",
        ProviderType::OpenAi => "OpenAI-compatible",
        ProviderType::Gemini => "Gemini",
    }
}

/// A readable status that never contains the key itself.
pub(super) fn provider_status_text(
    provider: &ProviderConfig,
    env: &dyn Fn(&str) -> Option<String>,
) -> String {
    if !provider.enabled {
        return "disabled (enabled = false in config)".to_string();
    }
    if provider.local {
        return format!(
            "no key needed (local server at {}, not checked)",
            masked_base_url(&provider.base_url)
        );
    }
    match provider.api_key_source_from(env) {
        KeySource::EnvVar(name) => format!("ready (key from {name})"),
        KeySource::GoogleApiKey => "ready (key from GOOGLE_API_KEY)".to_string(),
        KeySource::ConfigFile => "ready (key in config file)".to_string(),
        KeySource::None => missing_key_status(provider),
    }
}

/// The status text used outside the table, reading the process environment.
pub(super) fn provider_status_now(provider: &ProviderConfig) -> String {
    provider_status_text(provider, &|name| std::env::var(name).ok())
}

fn missing_key_status(provider: &ProviderConfig) -> String {
    if provider.has_google_api_key_fallback() {
        return "no key: set GEMINI_API_KEY or GOOGLE_API_KEY".to_string();
    }
    match provider.api_key_env.as_deref() {
        Some(name) => format!("no key: set {name}"),
        None => format!("no key: add api_key_env to [providers.{}]", provider.name),
    }
}

/// List chats, pinned first.
pub async fn chats(paths: &Paths, query: Option<&str>) -> anyhow::Result<()> {
    let database = database_path(paths);
    let query = query.map(str::to_string);
    let chats = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let store = Store::open(&database)?;
        let chats = match query {
            Some(query) => store.search_chats(&query)?,
            None => store.list_chats()?,
        };
        Ok(chats)
    })
    .await
    .context("waiting for the chat list")??;
    for chat in chats {
        let pin = if chat.pinned { "*" } else { " " };
        println!(
            "{pin} {}\t{}:{}\t{}",
            chat.id, chat.provider, chat.model, chat.title
        );
    }
    Ok(())
}

/// Export a chat to a file or standard output.
pub async fn export(paths: &Paths, args: ExportArgs) -> anyhow::Result<()> {
    let database = database_path(paths);
    let ExportArgs { id, json, file } = args;
    let text = tokio::task::spawn_blocking(move || export_chat(&database, id, json))
        .await
        .context("waiting for the export")??;
    match file {
        Some(path) => write_file(&path, &text)?,
        None => print!("{text}"),
    }
    Ok(())
}

/// Render one chat as Markdown or JSON.
fn export_chat(database: &Path, id: ChatId, json: bool) -> anyhow::Result<String> {
    let store = Store::open(database)?;
    let chat = store
        .chat(id)?
        .ok_or_else(|| anyhow::anyhow!("chat {id} does not exist"))?;
    let messages = store.messages(id)?;
    let prompt_contents = match &chat.prompt_path {
        Some(path) => prompts::read(path).ok(),
        None => None,
    };
    let text = if json {
        storage::export::to_json(&chat, &messages, prompt_contents.as_deref())?
    } else {
        storage::export::to_markdown(&chat, &messages, prompt_contents.as_deref())
    };
    Ok(text)
}

/// Write an export, naming the destination when it fails.
fn write_file(path: &Path, text: &str) -> anyhow::Result<()> {
    std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
}

/// Show an exchange detail or a list of exchanges.
pub async fn log(paths: &Paths, args: LogArgs) -> anyhow::Result<()> {
    let database = database_path(paths);
    let LogArgs {
        chat_id,
        exchange,
        raw,
    } = args;
    let text = tokio::task::spawn_blocking(move || show_log(&database, chat_id, exchange, raw))
        .await
        .context("waiting for the exchange log")??;
    print!("{text}");
    Ok(())
}

/// Render the log request the command line asked for.
fn show_log(
    database: &Path,
    chat_id: Option<ChatId>,
    exchange: Option<ExchangeId>,
    raw: bool,
) -> anyhow::Result<String> {
    let store = Store::open(database)?;
    match exchange {
        Some(id) => exchange_detail(&store, id, raw),
        None => exchange_list(&store, chat_id),
    }
}

/// Render one exchange, with the stored masked request.
fn exchange_detail(store: &Store, id: ExchangeId, raw: bool) -> anyhow::Result<String> {
    let exchange = store
        .exchange(id)?
        .ok_or_else(|| anyhow::anyhow!("exchange {id} does not exist"))?;
    let mut out = String::new();
    writeln!(out, "exchange {}", exchange.id)?;
    writeln!(out, "chat: {}", exchange.chat_id)?;
    writeln!(out, "message: {}", message_name(exchange.message_id))?;
    writeln!(out, "started: {}", local_time(exchange.started_at))?;
    writeln!(out, "finished: {}", finished_name(exchange.finished_at))?;
    writeln!(out, "edited: {}", exchange.edited)?;
    writeln!(out, "status: {}", status_name(exchange.status_code))?;
    writeln!(out, "outcome: {}", outcome_name(exchange.outcome))?;
    out.push_str("\nrequest:\n");
    out.push_str(&pretty_json(&exchange.request));
    out.push('\n');
    if let Some(headers) = &exchange.response_headers {
        out.push_str("\nresponse headers:\n");
        out.push_str(headers);
        out.push('\n');
    }
    if raw {
        out.push_str("\nresponse:\n");
        match &exchange.response_raw {
            Some(body) => out.push_str(body),
            None => out.push_str("(not logged)"),
        }
        out.push('\n');
    }
    Ok(out)
}

/// Render a chat's exchanges, or every chat's exchanges when no chat is given.
fn exchange_list(store: &Store, chat_id: Option<ChatId>) -> anyhow::Result<String> {
    let mut titles = HashMap::new();
    let mut summaries = Vec::new();
    match chat_id {
        Some(id) => {
            if let Some(chat) = store.chat(id)? {
                titles.insert(chat.id, chat.title);
            }
            summaries.extend(store.list_exchanges(id)?);
        }
        None => {
            for chat in store.list_chats()? {
                titles.insert(chat.id, chat.title);
                summaries.extend(store.list_exchanges(chat.id)?);
            }
            summaries.sort_by_key(|summary| summary.id);
        }
    }
    let mut out = String::new();
    for exchange in summaries {
        let title = titles
            .get(&exchange.chat_id)
            .map(String::as_str)
            .unwrap_or("?");
        writeln!(
            out,
            "{}\tchat {}\t{}\t{}\t{}\t{}",
            exchange.id,
            exchange.chat_id,
            title,
            local_time(exchange.started_at),
            outcome_name(exchange.outcome),
            status_name(exchange.status_code)
        )?;
    }
    Ok(out)
}

/// The process's UTC offset, read while `main` is still single-threaded.
///
/// `time` cannot read the system timezone safely once another thread may change
/// the environment, and the CLI runs on a multi-thread runtime. So `main` calls
/// [`capture_local_offset`] before building the runtime.
static LOCAL_OFFSET: OnceLock<Option<UtcOffset>> = OnceLock::new();

/// Read the local UTC offset before any runtime thread starts.
pub fn capture_local_offset() {
    LOCAL_OFFSET.get_or_init(|| UtcOffset::current_local_offset().ok());
}

/// The captured offset, or UTC when the system timezone is unreadable.
fn local_offset() -> UtcOffset {
    match LOCAL_OFFSET.get_or_init(|| UtcOffset::current_local_offset().ok()) {
        Some(offset) => *offset,
        None => UtcOffset::UTC,
    }
}

/// A stored unix-millisecond time at `offset`, `YYYY-MM-DD HH:MM:SS`.
fn format_time(millis: i64, offset: UtcOffset) -> String {
    let Ok(utc) = OffsetDateTime::from_unix_timestamp(millis.div_euclid(1_000)) else {
        return format!("{millis} ms");
    };
    let local = utc.to_offset(offset);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        local.year(),
        u8::from(local.month()),
        local.day(),
        local.hour(),
        local.minute(),
        local.second()
    )
}

/// A stored unix-millisecond time in the local timezone, `YYYY-MM-DD HH:MM:SS`.
fn local_time(millis: i64) -> String {
    format_time(millis, local_offset())
}

/// A reply's message ID, or `—` before the reply exists.
fn message_name(message_id: Option<MessageId>) -> String {
    match message_id {
        Some(id) => id.to_string(),
        None => "—".to_string(),
    }
}

/// The finish time, or `—` while the exchange is still running.
fn finished_name(finished_at: Option<i64>) -> String {
    match finished_at {
        Some(millis) => local_time(millis),
        None => "—".to_string(),
    }
}

/// The stored outcome, or `running` while the exchange has not finished.
fn outcome_name(outcome: Option<Outcome>) -> &'static str {
    match outcome {
        Some(outcome) => outcome.as_str(),
        None => "running",
    }
}

/// The HTTP status in a short log column.
fn status_name(status: Option<u16>) -> String {
    match status {
        Some(status) => status.to_string(),
        None => "—".to_string(),
    }
}

/// Pretty-print a stored request, falling back to the raw text if it is invalid.
fn pretty_json(text: &str) -> String {
    match serde_json::from_str::<Value>(text) {
        Ok(value) => serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_string()),
        Err(_) => text.to_string(),
    }
}

/// The database file inside the resolved data directory.
fn database_path(paths: &Paths) -> std::path::PathBuf {
    paths.data_dir.join("chats.db")
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use time::UtcOffset;

    use super::{format_time, provider_status_text, providers_table};
    use crate::config::Config;
    use crate::config::test_support::{config_dir, fake_env, provider};

    fn offset(hours: i8) -> UtcOffset {
        UtcOffset::from_hms(hours, 0, 0)
            .unwrap_or_else(|error| panic!("the test offset is invalid: {error}"))
    }

    #[test]
    fn providers_table_snapshot() {
        let config = Config::with_defaults(Path::new("/home/you/.config/open-prompts"));
        let env = fake_env(&[("DEEPSEEK_API_KEY", "test-key")]);
        let table = providers_table(
            &config,
            &env,
            Path::new("/home/you/.config/open-prompts/config.toml"),
        );
        insta::assert_snapshot!(table);
    }

    #[test]
    fn every_status_situation_has_plain_wording() {
        let config = Config::from_toml(
            r#"
[providers.anthropic]
enabled = false
[providers.openai]
api_key = "test-file-key"
api_key_env = "MY_OPENAI_KEY"
[providers.work]
type = "openai"
base_url = "https://work.example/v1"
"#,
            &config_dir(),
        )
        .unwrap_or_else(|error| panic!("failed to parse the test config: {error}"));

        let empty = fake_env(&[]);
        assert_eq!(
            provider_status_text(provider(&config, "anthropic"), &empty),
            "disabled (enabled = false in config)"
        );
        assert_eq!(
            provider_status_text(provider(&config, "ollama"), &empty),
            "no key needed (local server at http://localhost:11434/v1, not checked)"
        );
        assert_eq!(
            provider_status_text(
                provider(&config, "deepseek"),
                &fake_env(&[("DEEPSEEK_API_KEY", "test-key")])
            ),
            "ready (key from DEEPSEEK_API_KEY)"
        );
        assert_eq!(
            provider_status_text(
                provider(&config, "gemini"),
                &fake_env(&[("GOOGLE_API_KEY", "test-key")])
            ),
            "ready (key from GOOGLE_API_KEY)"
        );
        assert_eq!(
            provider_status_text(
                provider(&config, "openai"),
                &fake_env(&[("MY_OPENAI_KEY", "")])
            ),
            "ready (key in config file)"
        );
        assert_eq!(
            provider_status_text(provider(&config, "gemini"), &empty),
            "no key: set GEMINI_API_KEY or GOOGLE_API_KEY"
        );
        assert_eq!(
            provider_status_text(provider(&config, "deepseek"), &empty),
            "no key: set DEEPSEEK_API_KEY"
        );
        assert_eq!(
            provider_status_text(provider(&config, "work"), &empty),
            "no key: add api_key_env to [providers.work]"
        );
    }

    #[test]
    fn no_hint_when_every_provider_is_ready_local_or_disabled() {
        let config = Config::from_toml(
            r#"
[providers.anthropic]
enabled = false
[providers.gemini]
enabled = false
[providers.openai]
enabled = false
"#,
            &config_dir(),
        )
        .unwrap_or_else(|error| panic!("failed to parse the test config: {error}"));
        let env = fake_env(&[("DEEPSEEK_API_KEY", "test-key")]);
        let table = providers_table(&config, &env, Path::new("/does/not/matter/config.toml"));
        assert!(
            !table.contains("To use a provider"),
            "unexpected hint: {table}"
        );
        assert!(
            !table.contains("Run open-prompts init"),
            "unexpected hint: {table}"
        );
    }

    #[test]
    fn the_init_line_appears_only_when_the_config_file_is_missing() {
        let directory = tempfile::tempdir()
            .unwrap_or_else(|error| panic!("failed to create a temp dir: {error}"));
        let config_file = directory.path().join("config.toml");
        let config = Config::with_defaults(directory.path());
        let env = fake_env(&[]);

        let missing = providers_table(&config, &env, &config_file);
        assert!(missing.contains("Run open-prompts init to create it."));

        std::fs::write(&config_file, "")
            .unwrap_or_else(|error| panic!("failed to write the config: {error}"));
        let existing = providers_table(&config, &env, &config_file);
        assert!(!existing.contains("Run open-prompts init to create it."));
    }

    #[test]
    fn columns_align_and_have_no_tabs_or_trailing_spaces() {
        let config = Config::with_defaults(Path::new("/home/you/.config/open-prompts"));
        let env = fake_env(&[("DEEPSEEK_API_KEY", "test-key")]);
        let table = providers_table(
            &config,
            &env,
            Path::new("/home/you/.config/open-prompts/config.toml"),
        );
        let table_part = table.split("\n\n").next().unwrap_or_default();
        let header = table_part.lines().next().unwrap_or_default();
        let api_start = header.find("API").unwrap_or_default();
        let status_start = header.find("STATUS").unwrap_or_default();
        assert!(api_start > 0 && status_start > api_start);
        for line in table_part.lines() {
            assert!(!line.contains('\t'), "tab in line: {line:?}");
            assert!(!line.ends_with(' '), "trailing space in line: {line:?}");
            for column in [api_start, status_start] {
                let before = line.chars().nth(column - 1).unwrap_or(' ');
                let first = line.chars().nth(column).unwrap_or(' ');
                assert!(before.is_whitespace(), "column not separated: {line:?}");
                assert!(!first.is_whitespace(), "column starts too early: {line:?}");
            }
        }
    }

    #[test]
    fn a_time_is_rendered_in_the_given_offset() {
        // 2026-12-14T10:00:00Z
        let millis = 1_797_242_400_000;
        assert_eq!(format_time(millis, offset(2)), "2026-12-14 12:00:00");
        assert_eq!(format_time(millis, UtcOffset::UTC), "2026-12-14 10:00:00");
        assert_eq!(format_time(millis, offset(-5)), "2026-12-14 05:00:00");
    }

    #[test]
    fn a_negative_offset_can_cross_into_the_previous_day() {
        // 2026-12-14T02:00:00Z
        let millis = 1_797_213_600_000;
        assert_eq!(format_time(millis, offset(-5)), "2026-12-13 21:00:00");
    }
}
