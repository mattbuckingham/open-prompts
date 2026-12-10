//! Entry point: parse the command line, build the tokio runtime and dispatch.
//!
//! This file only wires the crate together. It must not contain app behaviour:
//! request assembly lives in `engine`, rendering in `tui::view`, and so on.

#![forbid(unsafe_code)]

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
    let _ = cli::Cli::parse();
}
