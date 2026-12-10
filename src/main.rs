//! Entry point: parse the command line, build the tokio runtime and dispatch.
//!
//! This file only wires the crate together. It must not contain app behaviour:
//! request assembly lives in `engine`, rendering in `tui::view`, and so on.

#![forbid(unsafe_code)]

// The module tree mirrors ARCHITECTURE §2. A module that gains its public API
// before its consumer exists carries a scoped allow naming the task that wires
// it in, so unused scaffolding cannot hide elsewhere in the crate.
// Attachments are used by request assembly (T9) and the TUI (T21); prompt
// files by request assembly (T9) and the chat workflow (T16).
#[allow(dead_code)]
mod attachments;
mod cli;
mod config;
// The engine is used by tests now; generations (T10) and the CLI (T11) call it
// from the running binary.
#[allow(dead_code)]
mod engine;
// Generations are used by the TUI loop (T15); the tests use them now.
#[allow(dead_code)]
mod generation;
mod paths;
#[allow(dead_code)]
mod prompts;
// The adapters are used by the engine (T9); until then nothing in the binary
// calls them.
#[allow(dead_code)]
mod providers;
// The SSE parser is used by the engine (T9), but the parser itself has no
// caller in the binary until the engine lands. Keep the allow scoped to this
// module even if a follow-up task slips.
#[allow(dead_code)]
mod sse;
// The storage API is used by the engine (T9), generations (T10) and the TUI
// (T13+); until then nothing in the binary calls it.
#[allow(dead_code)]
mod storage;
mod target;
mod tui;
// The request-building surface is used by the engine (T9) and the preview
// screen (T18); only the storage masking helpers in `is_secret_header` and
// `mask_secret` are called today. Keep the allow scoped to this module even if
// a follow-up task slips.
#[allow(dead_code)]
mod wire;

#[cfg(test)]
mod test_support;

use anyhow::Context;
use clap::Parser;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    cli::Cli::parse();

    // Reading the files is blocking work, so keep it off the async runtime.
    tokio::task::spawn_blocking(load_configuration)
        .await
        .context("waiting for the configuration to load")??;

    // F11: launching with no subcommand opens the TUI. T11 adds the other
    // subcommands, which return before this point. `tui::run` refuses a
    // non-interactive stdin/stdout with a clear error.
    tui::run().await.context("running the terminal interface")?;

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
