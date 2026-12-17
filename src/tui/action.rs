//! Every user command, used by both the keymap and the command palette.
//!
//! Adding a variant requires adding it to [`Action::all`], so every command
//! stays reachable.

/// A user command, independent of the key or screen that produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Quit,
    ToggleHelp,
    ShowPalette,
    ToggleSidebar,
    ToggleRawView,
    FocusNext,
    ScrollPageUp,
    ScrollPageDown,
    ScrollTop,
    ScrollBottom,
    FocusSearch,
    SelectPreviousMessage,
    SelectNextMessage,
    StepPreviousMessage,
    StepNextMessage,
    EditMessage,
    RegenerateMessage,
    DeleteMessage,
    CopyMessage,
    CopyCodeBlock,
    ToggleThinking,
    OpenImage,
    ShowMessageExchange,
    ShowExchangeLog,
    NewChat,
    ChangeTarget,
    RenameChat,
    NextUnreadChat,
    TogglePin,
    DuplicateChat,
    DeleteChat,
    ExportChat,
    Send,
    AttachImage,
    InsertNewline,
    StopSend,
    EditPrompt,
    PreviewRequest,
    EditParams,
    EditPromptFile,
    ChoosePromptFile,
    ClearPromptFile,
}

/// A group of commands on the help screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HelpSection {
    General,
    Navigation,
    Conversation,
    ChatList,
    Prompt,
    Request,
}

impl HelpSection {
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
    Action::CopyCodeBlock,
    Action::ToggleThinking,
    Action::OpenImage,
    Action::ShowMessageExchange,
    Action::ShowExchangeLog,
    Action::NewChat,
    Action::ChangeTarget,
    Action::RenameChat,
    Action::NextUnreadChat,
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
    pub(crate) fn all() -> &'static [Action] {
        ALL
    }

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
            Action::CopyCodeBlock => "Copy code block",
            Action::ToggleThinking => "Toggle thinking",
            Action::OpenImage => "Open image",
            Action::ShowMessageExchange => "Open message exchange",
            Action::ShowExchangeLog => "Open exchange log",
            Action::NewChat => "New chat",
            Action::ChangeTarget => "Change model",
            Action::RenameChat => "Rename chat",
            Action::NextUnreadChat => "Next unread chat",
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
            | Action::CopyCodeBlock
            | Action::ToggleThinking
            | Action::OpenImage
            | Action::ShowMessageExchange
            | Action::ShowExchangeLog => HelpSection::Conversation,
            Action::NewChat
            | Action::ChangeTarget
            | Action::RenameChat
            | Action::NextUnreadChat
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
    fn every_action_has_a_title() {
        for action in Action::all() {
            assert!(!action.title().is_empty(), "{action:?} needs a title");
        }
    }
}
