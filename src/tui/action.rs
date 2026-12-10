//! Every user command, used by both the keymap and the command palette.
//!
//! Adding a variant requires a key binding or a palette entry, so every command
//! is reachable. The two prompt-file commands wait for the palette added in T22.

/// A user command, independent of the key or screen that produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    /// Quit the app.
    Quit,
    /// Show or hide the placeholder help overlay.
    ToggleHelp,
    /// Show replies as stored text instead of rendered Markdown.
    ToggleRawView,
    /// Scroll the conversation up by one page.
    ScrollPageUp,
    /// Scroll the conversation down by one page.
    ScrollPageDown,
    /// Scroll to the oldest message.
    ScrollTop,
    /// Scroll to the newest message and follow new content.
    ScrollBottom,
    /// Move focus between the chat list and the conversation.
    FocusNext,
    /// Focus the sidebar's search box so typing filters the list.
    FocusSearch,
    /// Select the previous (older) message in the conversation.
    SelectPreviousMessage,
    /// Select the next (newer) message in the conversation.
    SelectNextMessage,
    /// Edit the selected message in the prompt.
    EditMessage,
    /// Regenerate from the selected assistant message.
    RegenerateMessage,
    /// Delete the selected message.
    DeleteMessage,
    /// Copy the selected message's text.
    CopyMessage,
    /// Open the exchange that produced the selected reply.
    ShowMessageExchange,
    /// Create a chat with a target chosen in the picker.
    NewChat,
    /// Change the open chat's target.
    ChangeTarget,
    /// Rename the selected chat.
    RenameChat,
    /// Pin or unpin the selected chat.
    TogglePin,
    /// Copy the selected chat's settings into a new chat.
    DuplicateChat,
    /// Delete the selected chat after a confirmation.
    DeleteChat,
    /// Write the selected chat to Markdown and JSON.
    ExportChat,
    /// Send the prompt to the open chat.
    Send,
    /// Show the assembled request for the current prompt without sending it.
    PreviewRequest,
    /// Show the open chat's raw request/response log.
    ShowExchangeLog,
    /// Insert a newline in the prompt instead of sending.
    InsertNewline,
    /// Stop the open chat's running reply.
    StopSend,
    /// Edit the prompt in the external editor.
    EditPrompt,
    /// Edit the open chat's params and extra headers as JSON.
    EditParams,
    /// Edit the open chat's system prompt file in the external editor.
    EditPromptFile,
    /// Point the open chat at another existing system prompt file.
    ///
    /// The command palette lists this action in T22; until then it has no key
    /// binding.
    #[allow(dead_code)]
    ChoosePromptFile,
    /// Stop using a system prompt file for the open chat.
    ///
    /// The command palette lists this action in T22; until then it has no key
    /// binding.
    #[allow(dead_code)]
    ClearPromptFile,
}
