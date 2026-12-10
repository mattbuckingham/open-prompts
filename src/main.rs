//! Entry point: parse the command line, build the tokio runtime and dispatch.
//!
//! This file only wires the crate together. It must not contain app behaviour:
//! request assembly lives in `engine`, rendering in `tui::view`, and so on.

#![forbid(unsafe_code)]

// The module tree mirrors ARCHITECTURE §2. The stubs are declared now so every
// later task adds code in its documented place; empty modules produce no
// dead-code warnings. A module that gains unused items will be wired in by the
// task that needs it, so no blanket `dead_code` allow is hidden here.
mod attachments;
mod cli;
mod config;
mod engine;
mod generation;
mod paths;
mod prompts;
mod providers;
mod sse;
mod storage;
mod target;
mod tui;
mod wire;

use anyhow::Context;
use clap::Parser;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    cli::Cli::parse();

    // Load the configuration before anything else so an unknown provider `type`
    // fails at startup with a message naming the provider (PRODUCT_SPEC F1.5).
    let paths = paths::Paths::resolve().context("resolving the config and data directories")?;
    let config_file = paths.config_file();
    // Validated now; the TUI (T12) keeps the loaded configuration.
    let _config = config::Config::load(&config_file)
        .with_context(|| format!("loading configuration from {}", config_file.display()))?;

    Ok(())
}
