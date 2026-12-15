//! Library root for open-prompts: everything except process startup lives here so
//! the binary and integration tests share one implementation; `main.rs` owns startup.

#![forbid(unsafe_code)]

pub mod attachments;
pub mod cli;
pub mod config;
pub mod engine;
pub mod generation;
pub mod paths;
pub mod prompts;
pub mod providers;
pub mod sse;
pub mod storage;
pub mod target;
pub mod title;
// The TUI keeps its internals crate-private; only the entry point is public.
mod tui;
pub mod wire;

#[cfg(test)]
mod test_support;

/// The binary's only entry into the TUI; its state and screens stay crate-private.
///
/// `started_at` is the process start captured by `main`; with `bench_startup`
/// the TUI draws one frame, prints the elapsed time to stderr and returns.
pub async fn run_tui(
    paths: paths::Paths,
    config: config::Config,
    bench_startup: bool,
    started_at: std::time::Instant,
) -> std::io::Result<()> {
    tui::run(paths, config, bench_startup, started_at).await
}
