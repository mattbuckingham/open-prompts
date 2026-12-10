//! Terminal setup, restore, panic hook and the main event loop.
//!
//! This module owns the terminal and drives `App::update` and `view::draw`. It
//! must not build requests or touch SQLite outside the event loop.

mod action;
mod app;
mod clipboard;
mod editor;
mod effects;
mod highlight;
mod keymap;
mod markdown;
pub(crate) mod screens;
pub(crate) mod view;
