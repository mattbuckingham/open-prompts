//! Every user command, used by both the keymap and the command palette.
//!
//! Adding a variant requires a key binding and a palette entry.

/// A user command, independent of the key or screen that produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Quit the app.
    Quit,
    /// Show or hide the placeholder help overlay.
    ToggleHelp,
}
