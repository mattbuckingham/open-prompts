//! Library root: everything but process startup, so the binary and integration tests
//! share one implementation.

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
mod tui;
pub mod wire;

#[cfg(test)]
mod test_support;

/// With `bench_startup`, draws one frame, prints the time since `started_at` to
/// stderr and returns.
pub async fn run_tui(
    paths: paths::Paths,
    config: config::Config,
    bench_startup: bool,
    started_at: std::time::Instant,
) -> std::io::Result<()> {
    tui::run(paths, config, bench_startup, started_at).await
}
