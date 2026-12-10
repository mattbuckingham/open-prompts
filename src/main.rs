//! Entry point: parse the command line, build the tokio runtime and dispatch.
//!
//! This file only wires the crate together. It must not contain app behaviour:
//! request assembly lives in `engine`, rendering in `tui::view`, and so on.

#![forbid(unsafe_code)]

use anyhow::Context;
use clap::Parser;
use open_prompts::{cli, config, paths, run_tui};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    cli::Cli::parse();

    // Reading the files is blocking work, so keep it off the async runtime.
    tokio::task::spawn_blocking(load_configuration)
        .await
        .context("waiting for the configuration to load")??;

    // F11: launching with no subcommand opens the TUI. T11 adds the other
    // subcommands, which return before this point. `run_tui` refuses a
    // non-interactive stdin/stdout with a clear error.
    run_tui().await.context("running the terminal interface")?;

    Ok(())
}

/// Resolve the app's directories and load the configuration.
///
/// An unknown provider `type` fails here with a message naming the provider
/// (PRODUCT_SPEC F1.5). The value is intentionally discarded until T13 needs it
/// for the first-run notice; loading it once at startup is what makes a broken
/// config fail before the first request instead of after the user has typed one.
///
/// This must stay runtime-free: `main` runs it on a blocking pool thread.
fn load_configuration() -> anyhow::Result<()> {
    let paths = paths::Paths::resolve().context("resolving the config and data directories")?;
    let config_file = paths.config_file();
    config::Config::load(&config_file, &paths.config_dir)
        .with_context(|| format!("loading configuration from {}", config_file.display()))?;
    Ok(())
}
