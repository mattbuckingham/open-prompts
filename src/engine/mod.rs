//! Request assembly, HTTP sending and live model lists.
//!
//! `assemble_request` is the only code that produces a `WireRequest`.
//! `send` and `list_models` are the only code that performs HTTP. This module
//! must not render anything or persist exchanges; the caller owns the store and
//! records the outcome.

mod assemble;
mod models;
mod secrets;
mod send;

pub(crate) use assemble::assemble_request_from_messages;
pub use assemble::{DraftImage, SendBlocked, UserDraft, assemble_request};
pub use models::{ModelListError, list_models};
pub use secrets::secrets_for;
pub use send::{AppEvent, SendOutcome, SendResult, new_client, send};

#[cfg(test)]
use send::read_chunks;

#[cfg(test)]
mod tests;
