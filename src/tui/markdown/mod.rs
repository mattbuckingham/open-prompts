//! Renders Markdown to ratatui `Text`.
//!
//! Rendering is display-only; the stored message text is never modified. The
//! renderer keeps enough structure for a terminal (headings, lists, quotes,
//! rules, links, inline code and fenced code) and delegates fenced blocks to
//! `highlight` for optional syntax colours.

mod render;
mod wrap;

pub(crate) use render::render;
pub(crate) use wrap::wrap_text;

#[cfg(test)]
mod tests;
