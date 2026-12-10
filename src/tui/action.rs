//! Every user command, used by both the keymap and the command palette.
//!
//! Adding a variant requires a key binding and a palette entry.

/// A user command, independent of the key or screen that produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    /// Quit the app.
    Quit,
    /// Show or hide the placeholder help overlay.
    ToggleHelp,
    /// Show replies as stored text instead of rendered Markdown.
    ToggleRawView,
    /// Scroll the conversation up by one line.
    ScrollUp,
    /// Scroll the conversation down by one line.
    ScrollDown,
    /// Scroll the conversation up by one page.
    ScrollPageUp,
    /// Scroll the conversation down by one page.
    ScrollPageDown,
    /// Scroll to the oldest message.
    ScrollTop,
    /// Scroll to the newest message and follow new content.
    ScrollBottom,
}
