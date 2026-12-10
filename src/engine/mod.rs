//! Request assembly and HTTP sending.
//!
//! `assemble_request` is the only code that produces a `WireRequest`, and
//! `send` is the only code that performs HTTP. This module must not render
//! anything or persist exchanges; the caller owns the store and records the
//! outcome.

mod assemble;
mod send;

// The binary has no caller until T10 (generations) and T11 (CLI); the tests
// use the whole surface now.
#[allow(unused_imports)]
pub use assemble::{DraftImage, SendBlocked, UserDraft, assemble_request};
#[allow(unused_imports)]
pub use send::{AppEvent, SendOutcome, SendResult, new_client, send};

#[cfg(test)]
use send::read_chunks;

#[cfg(test)]
mod tests;
