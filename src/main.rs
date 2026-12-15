//! Entry point: parse the command line, build the tokio runtime and dispatch.
//! Wires the crate together only; app behaviour belongs in the modules.

#![forbid(unsafe_code)]

use std::time::Instant;

use anyhow::Context;
use clap::Parser;
use open_prompts::{cli, config, paths, run_tui};

fn main() -> anyhow::Result<()> {
    // Read the local timezone before the runtime starts any thread: `time`
    // cannot read it safely once another thread may change the environment.
    cli::capture_local_offset();
    // `--bench-startup` measures from before argument parsing, so the number
    // covers everything the process does before the first frame.
    let started_at = Instant::now();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("building the async runtime")?;
    runtime.block_on(run(started_at))
}

async fn run(started_at: Instant) -> anyhow::Result<()> {
    let cli = cli::Cli::parse();
    let bench_startup = cli.bench_startup;
    let command = cli.command;
    if bench_startup && command.is_some() {
        anyhow::bail!("--bench-startup runs the TUI and cannot be combined with a subcommand");
    }
    let paths = paths::Paths::resolve().context("resolving the config and data directories")?;

    // `init` runs before the config is loaded: `--force` must be able to replace
    // a file that no longer parses.
    if let Some(cli::Command::Init { force }) = &command {
        return cli::init(&paths, *force)
            .await
            .context("writing the starter configuration");
    }

    // Reading the files is blocking work, so keep it off the async runtime.
    let config_paths = paths.clone();
    let config = tokio::task::spawn_blocking(move || load_configuration(&config_paths))
        .await
        .context("waiting for the configuration to load")??;

    match command {
        Some(command) => cli::run(command, &config, &paths).await,
        // The TUI refuses a non-interactive stdin/stdout with a clear error (F11).
        None => run_tui(paths.clone(), config, bench_startup, started_at)
            .await
            .context("running the terminal interface"),
    }
}

/// Loading once at startup makes a broken config fail before the first request,
/// naming the provider for an unknown `type` (F1.5), instead of after typing.
///
/// This must stay runtime-free: `main` runs it on a blocking pool thread.
fn load_configuration(paths: &paths::Paths) -> anyhow::Result<config::Config> {
    let config_file = paths.config_file();
    config::Config::load(&config_file, &paths.config_dir)
        .with_context(|| format!("loading configuration from {}", config_file.display()))
}
