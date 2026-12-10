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

use clap::Parser;

#[tokio::main]
async fn main() {
    cli::Cli::parse();
}
