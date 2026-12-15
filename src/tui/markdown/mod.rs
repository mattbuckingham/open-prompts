//! Renders Markdown to ratatui `Text` for display only.
//! The stored message text is never modified.

mod render;
mod wrap;

pub(crate) use render::render;
pub(crate) use wrap::wrap_text;

#[cfg(test)]
mod tests;
