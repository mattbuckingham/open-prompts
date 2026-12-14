//! Library root for open-prompts.
//!
//! The module tree mirrors ARCHITECTURE §2. Everything except process startup
//! lives here so that the binary and the integration tests share one
//! implementation. This file must not run anything: `main.rs` owns startup,
//! argument parsing and dispatch.

#![forbid(unsafe_code)]

/// Image import, signature sniffing and byte loading.
pub mod attachments;
/// Command-line parsing and subcommands.
pub mod cli;
/// Configuration types, built-in defaults and loading.
pub mod config;
/// Request assembly and HTTP sending.
pub mod engine;
/// Per-chat streaming tasks and their registry.
pub mod generation;
/// Config, data and state directories.
pub mod paths;
/// System prompt files.
pub mod prompts;
/// Provider adapters and neutral stream types.
pub mod providers;
/// Server-sent event parsing.
pub mod sse;
/// SQLite storage.
pub mod storage;
/// `provider:model` target parsing.
pub mod target;
/// Chat titles from the first line of a prompt.
pub mod title;
// The TUI keeps its internals crate-private; only the entry point is public.
mod tui;
/// Request masking, attachment expansion and curl export.
pub mod wire;

#[cfg(test)]
mod test_support;

/// Run the terminal interface until the user quits.
///
/// This is the binary's only entry into the TUI; its state and screens stay
/// private to this crate. `started_at` is the process start captured by
/// `main`; when `bench_startup` is set, the TUI draws one frame, prints the
/// elapsed time to stderr and returns.
pub async fn run_tui(
    paths: paths::Paths,
    config: config::Config,
    bench_startup: bool,
    started_at: std::time::Instant,
) -> std::io::Result<()> {
    tui::run(paths, config, bench_startup, started_at).await
}
