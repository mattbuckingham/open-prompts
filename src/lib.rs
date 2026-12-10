//! Library root for open-prompts.
//!
//! The module tree mirrors ARCHITECTURE §2. Everything except process startup
//! lives here so that the binary and the integration tests share one
//! implementation. This file must not run anything: `main.rs` owns startup,
//! argument parsing and dispatch.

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
// The TUI keeps its internals crate-private; only the entry point is public.
mod tui;
pub mod wire;

/// Run the terminal interface until the user quits.
///
/// This is the binary's only entry into the TUI; its state and screens stay
/// private to this crate.
pub async fn run_tui() -> std::io::Result<()> {
    tui::run().await
}
