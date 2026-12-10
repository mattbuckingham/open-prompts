//! Provider adapters and the neutral request/response types they share.
//!
//! Providers are pure: they build URL, headers and body and translate SSE
//! events. They must not perform I/O or depend on the UI.

pub mod anthropic;
pub mod gemini;
pub mod openai;
