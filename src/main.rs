//! Entry point: parse the command line, build the tokio runtime and dispatch.
//!
//! This file only wires the crate together. It must not contain app behaviour:
//! request assembly lives in `engine`, rendering in `tui::view`, and so on.

#![forbid(unsafe_code)]

// The module tree mirrors ARCHITECTURE §2. A module that gains its public API
// before its consumer exists carries a scoped allow naming the task that wires
// it in, so unused scaffolding cannot hide elsewhere in the crate.
mod attachments;
mod cli;
mod config;
mod engine;
mod generation;
mod paths;
mod prompts;
mod providers;
mod sse;
// The storage API is used by the engine (T9), generations (T10) and the TUI
// (T12+); until then nothing in the binary calls it.
#[allow(dead_code)]
mod storage;
mod target;
mod tui;
mod wire;

use clap::Parser;

#[tokio::main]
async fn main() {
    cli::Cli::parse();
}
