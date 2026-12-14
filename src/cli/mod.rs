//! Clap definitions and non-TUI subcommands.
//!
//! This module owns argument parsing and dispatch. It must not render the TUI,
//! build provider JSON or perform HTTP directly; it calls into the same engine,
//! storage and provider code the TUI uses.

use std::path::PathBuf;

use anyhow::Context;
use clap::{Args, Parser, Subcommand};

use crate::config::{Config, ProviderConfig};
use crate::paths::Paths;

mod ask;
mod report;
mod request;
mod send;

pub use report::capture_local_offset;

/// A terminal client for talking to LLM providers with full control over the wire.
#[derive(Debug, Parser)]
#[command(name = "open-prompts", version, about)]
pub struct Cli {
    /// Time the TUI from process start to its first drawn frame, then exit.
    ///
    /// The first frame is drawn before the optional keyboard-enhancement probe,
    /// so this measures what the user sees, not when input setup finishes. The
    /// time is printed to stderr. The terminal must still be interactive;
    /// scripts can supply a pseudo-terminal with `script`.
    #[arg(long)]
    pub bench_startup: bool,
    /// The command to run; launching without one opens the TUI.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// The commands from PRODUCT_SPEC §F11.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Write a starter config and system prompt directory.
    Init {
        /// Replace an existing config file.
        #[arg(long)]
        force: bool,
    },
    /// List configured providers and whether each can authenticate.
    Providers,
    /// List models from provider list endpoints.
    Models {
        /// One provider to ask; all enabled providers when omitted.
        provider: Option<String>,
    },
    /// Send one prompt and print the reply.
    Ask(AskArgs),
    /// List chats, optionally filtered by a search query.
    Chats {
        /// Text to look for in chat titles and messages.
        query: Option<String>,
    },
    /// Export a chat as Markdown or JSON.
    Export(ExportArgs),
    /// Show the exchange log.
    Log(LogArgs),
}

/// Arguments for `open-prompts ask`.
#[derive(Debug, Args)]
pub struct AskArgs {
    /// Target as `provider:model`.
    #[arg(short = 'm', long = "model")]
    pub model: String,
    /// System prompt file for this request.
    #[arg(short = 's', long = "system")]
    pub system: Option<PathBuf>,
    /// Provider-native body fields as a JSON object.
    #[arg(short = 'p', long = "params")]
    pub params: Option<String>,
    /// Image to attach; repeat for more than one.
    #[arg(short = 'i', long = "image")]
    pub images: Vec<PathBuf>,
    /// Print the masked wire request and exit.
    #[arg(long, conflicts_with = "save")]
    pub dry_run: bool,
    /// Save the chat, messages and exchange.
    #[arg(long)]
    pub save: bool,
    /// Prompt text; read from stdin when omitted.
    pub prompt: Option<String>,
}

/// Arguments for `open-prompts export`.
#[derive(Debug, Args)]
pub struct ExportArgs {
    /// Chat ID to export.
    pub id: i64,
    /// Write JSON instead of Markdown.
    #[arg(long)]
    pub json: bool,
    /// Destination file; standard output when omitted.
    pub file: Option<PathBuf>,
}

/// Arguments for `open-prompts log`.
#[derive(Debug, Args)]
pub struct LogArgs {
    /// Show this chat's exchanges.
    pub chat_id: Option<i64>,
    /// Show one exchange in full.
    #[arg(long)]
    pub exchange: Option<i64>,
    /// Include the raw response body in an exchange detail.
    #[arg(long)]
    pub raw: bool,
}

/// Refuse a provider that cannot authenticate instead of sending a keyless request.
pub(super) fn require_configured(provider: &ProviderConfig) -> anyhow::Result<()> {
    if provider.is_configured() {
        return Ok(());
    }
    anyhow::bail!(
        "provider `{}` is not configured; {}",
        provider.name,
        key_hint(provider)
    )
}

/// Where the user can set a missing key, without revealing a key value.
pub(super) fn key_hint(provider: &ProviderConfig) -> String {
    match (&provider.api_key_env, &provider.api_key) {
        (Some(name), _) => format!("set {name}"),
        (None, Some(_)) => "set api_key in the provider config".to_string(),
        (None, None) => "set an API key in the provider config".to_string(),
    }
}

/// Write the starter configuration and prompts directory.
///
/// This runs before the configuration is loaded, so `init --force` can replace
/// a file that would otherwise fail to parse.
pub async fn init(paths: &Paths, force: bool) -> anyhow::Result<()> {
    let paths = paths.clone();
    tokio::task::spawn_blocking(move || {
        let config_file = paths.config_file();
        let prompts_dir = paths.config_dir.join("prompts");
        crate::config::write_sample_config(&config_file, &prompts_dir, force)
            .with_context(|| format!("writing {}", config_file.display()))?;
        println!("config: {}", config_file.display());
        println!("prompts: {}", prompts_dir.display());
        Ok::<(), anyhow::Error>(())
    })
    .await
    .context("waiting for init to finish")??;
    Ok(())
}

/// Run one non-TUI subcommand.
pub async fn run(command: Command, config: &Config, paths: &Paths) -> anyhow::Result<()> {
    match command {
        Command::Init { .. } => {
            // `main` handles init before loading the configuration.
            Ok(())
        }
        Command::Providers => report::providers(config),
        Command::Models { provider } => report::models(config, provider.as_deref()).await,
        Command::Ask(args) => ask::run(config, paths, args).await,
        Command::Chats { query } => report::chats(paths, query.as_deref()).await,
        Command::Export(args) => report::export(paths, args).await,
        Command::Log(args) => report::log(paths, args).await,
    }
}
