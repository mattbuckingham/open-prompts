//! Renders Markdown to ratatui `Text` for display only.
//! The stored message text is never modified.

mod code_blocks;
mod render;
mod wrap;

pub(crate) use code_blocks::{CodeBlock, code_blocks};
pub(crate) use render::{Rendered, render};
pub(crate) use wrap::{Continuation, Wrapped, wrap_marked, wrap_text};

#[cfg(test)]
mod tests;
