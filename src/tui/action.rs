//! Every user command, used by both the keymap and the command palette.
//!
//! This module is the command catalogue: [`Action::all`] lists every command,
//! and [`Action::title`], [`Action::keys`] and [`Action::section`] describe it
//! for the palette and the help screen. Adding a variant requires adding it
//! here, so every command stays reachable.

/// A user command, independent of the key or screen that produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Quit the app.
    Quit,
    /// Show or hide the full help screen.
    ToggleHelp,
    /// Open the command palette.
    ShowPalette,
    /// Hide or show the chat-list sidebar.
    ToggleSidebar,
    /// Show replies as stored text instead of rendered Markdown.
    ToggleRawView,
    /// Move focus to the next pane.
    FocusNext,
    /// Scroll the conversation up by one page.
    ScrollPageUp,
    /// Scroll the conversation down by one page.
    ScrollPageDown,
    /// Scroll to the oldest message.
    ScrollTop,
    /// Scroll to the newest message and follow new content.
    ScrollBottom,
    /// Focus the sidebar's search box so typing filters the list.
    FocusSearch,
    /// Select the previous (older) message in the conversation.
    SelectPreviousMessage,
    /// Select the next (newer) message in the conversation.
    SelectNextMessage,
    /// Move up from the selected message, scrolling through it when it is tall.
    StepPreviousMessage,
    /// Move down from the selected message, scrolling through it when it is tall.
    StepNextMessage,
    /// Edit the selected message in the prompt.
    EditMessage,
    /// Regenerate from the selected assistant message.
    RegenerateMessage,
    /// Delete the selected message.
    DeleteMessage,
    /// Copy the selected message's text.
    CopyMessage,
    /// Expand or collapse the selected reply's thinking text.
    ToggleThinking,
    /// Open the selected message's image, or the highlighted chip, in the
    /// system viewer.
    OpenImage,
    /// Open the exchange that produced the selected reply.
    ShowMessageExchange,
    /// Show the open chat's raw request/response log.
    ShowExchangeLog,
    /// Create a chat with a target chosen in the picker.
    NewChat,
    /// Change the open chat's target.
    ChangeTarget,
    /// Rename the selected chat.
    RenameChat,
    /// Pin or unpin the selected chat.
    TogglePin,
    /// Copy the selected chat's settings, optionally with its history.
    DuplicateChat,
    /// Delete the selected chat after a confirmation.
    DeleteChat,
    /// Write the selected chat to Markdown and JSON.
    ExportChat,
    /// Send the prompt to the open chat.
    Send,
    /// Open the path dialog for attaching an image.
    AttachImage,
    /// Insert a newline in the prompt instead of sending.
    InsertNewline,
    /// Stop the open chat's running reply.
    StopSend,
    /// Edit the prompt in the external editor.
    EditPrompt,
    /// Show the assembled request for the current prompt without sending it.
    PreviewRequest,
    /// Edit the open chat's params and extra headers as JSON.
    EditParams,
    /// Edit the open chat's system prompt file in the external editor.
    EditPromptFile,
    /// Point the open chat at another existing system prompt file.
    ChoosePromptFile,
    /// Stop using a system prompt file for the open chat.
    ClearPromptFile,
}

/// A group of commands on the help screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HelpSection {
    /// Commands available everywhere.
    General,
    /// Moving around the conversation.
    Navigation,
    /// Commands that act on a selected message.
    Conversation,
    /// Chat-list commands.
    ChatList,
    /// Writing and sending the prompt.
    Prompt,
    /// Per-chat request settings.
    Request,
}

impl HelpSection {
    /// The heading shown above the section.
    pub(crate) fn heading(self) -> &'static str {
        match self {
            HelpSection::General => "General",
            HelpSection::Navigation => "Navigation",
            HelpSection::Conversation => "Conversation",
            HelpSection::ChatList => "Chats",
            HelpSection::Prompt => "Prompt",
            HelpSection::Request => "Chat setup",
        }
    }
}

/// Every command, in the order the palette lists them.
///
/// This is the one list: adding a variant means adding it here, with its title,
/// keys and section.
const ALL: &[Action] = &[
    Action::Quit,
    Action::ToggleHelp,
    Action::ShowPalette,
    Action::ToggleSidebar,
    Action::ToggleRawView,
    Action::FocusNext,
    Action::ScrollPageUp,
    Action::ScrollPageDown,
    Action::ScrollTop,
    Action::ScrollBottom,
    Action::FocusSearch,
    Action::SelectPreviousMessage,
    Action::SelectNextMessage,
    Action::StepPreviousMessage,
    Action::StepNextMessage,
    Action::EditMessage,
    Action::RegenerateMessage,
    Action::DeleteMessage,
    Action::CopyMessage,
    Action::ToggleThinking,
    Action::OpenImage,
    Action::ShowMessageExchange,
    Action::ShowExchangeLog,
    Action::NewChat,
    Action::ChangeTarget,
    Action::RenameChat,
    Action::TogglePin,
    Action::DuplicateChat,
    Action::DeleteChat,
    Action::ExportChat,
    Action::Send,
    Action::AttachImage,
    Action::InsertNewline,
    Action::StopSend,
    Action::EditPrompt,
    Action::PreviewRequest,
    Action::EditParams,
    Action::EditPromptFile,
    Action::ChoosePromptFile,
    Action::ClearPromptFile,
];

impl Action {
    /// Every command, in the order the palette lists them.
    pub(crate) fn all() -> &'static [Action] {
        ALL
    }

    /// A short name for the palette and help screen.
    pub(crate) fn title(self) -> &'static str {
        match self {
            Action::Quit => "Quit",
            Action::ToggleHelp => "Show help",
            Action::ShowPalette => "Open command palette",
            Action::ToggleSidebar => "Toggle sidebar",
            Action::ToggleRawView => "Toggle raw text",
            Action::FocusNext => "Next pane",
            Action::ScrollPageUp => "Page up",
            Action::ScrollPageDown => "Page down",
            Action::ScrollTop => "Scroll to top",
            Action::ScrollBottom => "Scroll to bottom",
            Action::FocusSearch => "Search chats",
            Action::SelectPreviousMessage => "Select previous message",
            Action::SelectNextMessage => "Select next message",
            Action::StepPreviousMessage => "Previous message",
            Action::StepNextMessage => "Next message",
            Action::EditMessage => "Edit message",
            Action::RegenerateMessage => "Regenerate reply",
            Action::DeleteMessage => "Delete message",
            Action::CopyMessage => "Copy message",
            Action::ToggleThinking => "Toggle thinking",
            Action::OpenImage => "Open image",
            Action::ShowMessageExchange => "Open message exchange",
            Action::ShowExchangeLog => "Open exchange log",
            Action::NewChat => "New chat",
            Action::ChangeTarget => "Change model",
            Action::RenameChat => "Rename chat",
            Action::TogglePin => "Pin or unpin chat",
            Action::DuplicateChat => "Duplicate chat",
            Action::DeleteChat => "Delete chat",
            Action::ExportChat => "Export chat",
            Action::Send => "Send prompt",
            Action::AttachImage => "Attach image",
            Action::InsertNewline => "New line",
            Action::StopSend => "Stop, cancel or focus",
            Action::EditPrompt => "Edit prompt in editor",
            Action::PreviewRequest => "Preview request",
            Action::EditParams => "Edit params and headers",
            Action::EditPromptFile => "Edit system prompt file",
            Action::ChoosePromptFile => "Choose system prompt file",
            Action::ClearPromptFile => "Clear system prompt file",
        }
    }

    /// The key label shown beside the title, or `—` for palette-only actions.
    pub(crate) fn keys(self) -> &'static str {
        match self {
            Action::Quit => "Ctrl+Q",
            Action::ToggleHelp => "F1",
            Action::ShowPalette => "Ctrl+P",
            Action::ToggleSidebar => "Ctrl+B",
            Action::ToggleRawView => "Ctrl+R",
            Action::FocusNext => "Tab",
            Action::ScrollPageUp => "PgUp",
            Action::ScrollPageDown => "PgDn",
            Action::ScrollTop => "Home",
            Action::ScrollBottom => "End",
            Action::FocusSearch => "Ctrl+F",
            Action::SelectPreviousMessage => "Alt/Ctrl+↑",
            Action::SelectNextMessage => "Alt/Ctrl+↓",
            Action::StepPreviousMessage => "↑",
            Action::StepNextMessage => "↓",
            Action::EditMessage => "e",
            Action::RegenerateMessage => "r",
            Action::DeleteMessage => "d",
            Action::CopyMessage => "y",
            Action::ToggleThinking => "t",
            Action::OpenImage => "o",
            Action::ShowMessageExchange => "l",
            Action::ShowExchangeLog => "Ctrl+L",
            Action::NewChat => "Ctrl+N",
            Action::ChangeTarget => "Ctrl+O",
            Action::RenameChat => "r",
            Action::TogglePin => "p",
            Action::DuplicateChat => "c",
            Action::DeleteChat => "d",
            Action::ExportChat => "x",
            Action::Send => "Enter",
            Action::AttachImage => "Ctrl+A",
            Action::InsertNewline => "Shift+Enter",
            Action::StopSend => "Esc",
            Action::EditPrompt => "F4",
            Action::PreviewRequest => "F5",
            Action::EditParams => "Ctrl+T",
            Action::EditPromptFile => "Ctrl+E",
            Action::ChoosePromptFile => "—",
            Action::ClearPromptFile => "—",
        }
    }

    /// The help section this command belongs to.
    pub(crate) fn section(self) -> HelpSection {
        match self {
            Action::Quit
            | Action::ToggleHelp
            | Action::ShowPalette
            | Action::ToggleSidebar
            | Action::ToggleRawView
            | Action::FocusNext => HelpSection::General,
            Action::ScrollPageUp
            | Action::ScrollPageDown
            | Action::ScrollTop
            | Action::ScrollBottom
            | Action::FocusSearch => HelpSection::Navigation,
            Action::SelectPreviousMessage
            | Action::SelectNextMessage
            | Action::StepPreviousMessage
            | Action::StepNextMessage
            | Action::EditMessage
            | Action::RegenerateMessage
            | Action::DeleteMessage
            | Action::CopyMessage
            | Action::ToggleThinking
            | Action::OpenImage
            | Action::ShowMessageExchange
            | Action::ShowExchangeLog => HelpSection::Conversation,
            Action::NewChat
            | Action::ChangeTarget
            | Action::RenameChat
            | Action::TogglePin
            | Action::DuplicateChat
            | Action::DeleteChat
            | Action::ExportChat => HelpSection::ChatList,
            Action::Send
            | Action::AttachImage
            | Action::InsertNewline
            | Action::StopSend
            | Action::EditPrompt
            | Action::PreviewRequest => HelpSection::Prompt,
            Action::EditParams
            | Action::EditPromptFile
            | Action::ChoosePromptFile
            | Action::ClearPromptFile => HelpSection::Request,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_is_in_the_catalogue_once() {
        let all = Action::all();
        for (index, action) in all.iter().enumerate() {
            assert!(!all[..index].contains(action), "{action:?} is listed twice");
        }
    }

    #[test]
    fn every_action_has_a_title_and_keys() {
        for action in Action::all() {
            assert!(!action.title().is_empty(), "{action:?} needs a title");
            assert!(!action.keys().is_empty(), "{action:?} needs a key label");
        }
    }
}
