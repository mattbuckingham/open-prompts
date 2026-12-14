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

use super::{ExportArgs, LogArgs, key_hint, require_configured};
use crate::config::{Config, ProviderConfig, ProviderType};
use crate::engine;
use crate::paths::Paths;
use crate::prompts;
use crate::storage::{self, ChatId, ExchangeId, MessageId, Outcome, Store};

/// Print each configured provider and whether it has what it needs.
pub fn providers(config: &Config) -> anyhow::Result<()> {
    for provider in config.providers.values() {
        println!(
            "{}\t{}\t{}",
            provider.name,
            provider_type_name(provider.provider_type),
            provider_status(provider)
        );
    }
    Ok(())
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
                eprintln!("{}: not configured; {}", provider.name, key_hint(provider));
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

/// The provider's type as the config names it.
fn provider_type_name(provider_type: ProviderType) -> &'static str {
    match provider_type {
        ProviderType::Anthropic => "anthropic",
        ProviderType::OpenAi => "openai",
        ProviderType::Gemini => "gemini",
    }
}

/// A key status that never contains the key itself.
fn provider_status(provider: &ProviderConfig) -> String {
    if !provider.enabled {
        return "disabled".to_string();
    }
    if provider.local {
        return "local".to_string();
    }
    if provider.is_configured() {
        return "ready".to_string();
    }
    match &provider.api_key_env {
        Some(name) => format!("missing key ({name})"),
        None if provider.api_key.is_some() => "missing key (api_key)".to_string(),
        None => "missing key".to_string(),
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
    use time::UtcOffset;

    use super::format_time;

    fn offset(hours: i8) -> UtcOffset {
        UtcOffset::from_hms(hours, 0, 0)
            .unwrap_or_else(|error| panic!("the test offset is invalid: {error}"))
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
