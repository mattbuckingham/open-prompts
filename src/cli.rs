//! Clap definitions and non-TUI subcommands.
//!
//! This module owns argument parsing only. It must not render the TUI, build
//! provider JSON or touch the database directly; it calls into the same engine,
//! storage and provider code the TUI uses.

use clap::Parser;

/// A terminal client for talking to LLM providers with full control over the wire.
///
/// T1 only exposes `--version` and `--help`; the subcommands from PRODUCT_SPEC
/// §F11 are added in T11.
#[derive(Debug, Parser)]
#[command(name = "open-prompts", version, about)]
pub struct Cli;
