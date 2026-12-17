//! Maps terminal key events to actions for each focus and screen.
//!
//! This module must not change state or perform I/O.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::action::Action;
use super::app::Focus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    Global,
    Prompt,
    Conversation,
    Sidebar,
    Attachments,
}

impl Scope {
    fn for_focus(focus: Focus) -> Scope {
        match focus {
            Focus::Prompt => Scope::Prompt,
            Focus::Conversation => Scope::Conversation,
            Focus::Sidebar => Scope::Sidebar,
            Focus::Attachments => Scope::Attachments,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Binding {
    pub(crate) scope: Scope,
    pub(crate) code: KeyCode,
    pub(crate) modifiers: KeyModifiers,
    pub(crate) action: Action,
    pub(crate) label: &'static str,
}

/// In help and label order.
pub(crate) const BINDINGS: &[Binding] = &[
    // Global bindings.
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('q'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::Quit,
        label: "Ctrl+Q",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('r'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::ToggleRawView,
        label: "Ctrl+R",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('n'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::NewChat,
        label: "Ctrl+N",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('o'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::ChangeTarget,
        label: "Ctrl+O",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('e'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::EditPromptFile,
        label: "Ctrl+E",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('t'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::EditParams,
        label: "Ctrl+T",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('f'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::FocusSearch,
        label: "Ctrl+F",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('a'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::AttachImage,
        label: "Ctrl+A",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('l'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::ShowExchangeLog,
        label: "Ctrl+L",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('p'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::ShowPalette,
        label: "Ctrl+P",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Char('b'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::ToggleSidebar,
        label: "Ctrl+B",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Up,
        modifiers: KeyModifiers::ALT,
        action: Action::SelectPreviousMessage,
        label: "Alt+↑",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Up,
        modifiers: KeyModifiers::CONTROL,
        action: Action::SelectPreviousMessage,
        label: "Ctrl+↑",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Down,
        modifiers: KeyModifiers::ALT,
        action: Action::SelectNextMessage,
        label: "Alt+↓",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Down,
        modifiers: KeyModifiers::CONTROL,
        action: Action::SelectNextMessage,
        label: "Ctrl+↓",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Tab,
        modifiers: KeyModifiers::NONE,
        action: Action::FocusNext,
        label: "Tab",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::BackTab,
        modifiers: KeyModifiers::SHIFT,
        action: Action::FocusNext,
        label: "Shift+Tab",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::F(1),
        modifiers: KeyModifiers::NONE,
        action: Action::ToggleHelp,
        label: "F1",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::F(4),
        modifiers: KeyModifiers::NONE,
        action: Action::EditPrompt,
        label: "F4",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::F(5),
        modifiers: KeyModifiers::NONE,
        action: Action::PreviewRequest,
        label: "F5",
    },
    Binding {
        scope: Scope::Global,
        code: KeyCode::Esc,
        modifiers: KeyModifiers::NONE,
        action: Action::StopSend,
        label: "Esc",
    },
    // Prompt bindings.
    Binding {
        scope: Scope::Prompt,
        code: KeyCode::Enter,
        modifiers: KeyModifiers::NONE,
        action: Action::Send,
        label: "Enter",
    },
    Binding {
        scope: Scope::Prompt,
        code: KeyCode::Enter,
        modifiers: KeyModifiers::SHIFT,
        action: Action::InsertNewline,
        label: "Shift+Enter",
    },
    Binding {
        scope: Scope::Prompt,
        code: KeyCode::Enter,
        modifiers: KeyModifiers::ALT,
        action: Action::InsertNewline,
        label: "Alt+Enter",
    },
    Binding {
        scope: Scope::Prompt,
        code: KeyCode::Char('j'),
        modifiers: KeyModifiers::CONTROL,
        action: Action::InsertNewline,
        label: "Ctrl+J",
    },
    Binding {
        scope: Scope::Prompt,
        code: KeyCode::PageUp,
        modifiers: KeyModifiers::NONE,
        action: Action::ScrollPageUp,
        label: "PgUp",
    },
    Binding {
        scope: Scope::Prompt,
        code: KeyCode::PageDown,
        modifiers: KeyModifiers::NONE,
        action: Action::ScrollPageDown,
        label: "PgDn",
    },
    // Conversation bindings.
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Up,
        modifiers: KeyModifiers::NONE,
        action: Action::StepPreviousMessage,
        label: "↑",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Down,
        modifiers: KeyModifiers::NONE,
        action: Action::StepNextMessage,
        label: "↓",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Char('e'),
        modifiers: KeyModifiers::NONE,
        action: Action::EditMessage,
        label: "e",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Char('r'),
        modifiers: KeyModifiers::NONE,
        action: Action::RegenerateMessage,
        label: "r",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Char('d'),
        modifiers: KeyModifiers::NONE,
        action: Action::DeleteMessage,
        label: "d",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Char('y'),
        modifiers: KeyModifiers::NONE,
        action: Action::CopyMessage,
        label: "y",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Char('c'),
        modifiers: KeyModifiers::NONE,
        action: Action::CopyCodeBlock,
        label: "c",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Char('t'),
        modifiers: KeyModifiers::NONE,
        action: Action::ToggleThinking,
        label: "t",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Char('o'),
        modifiers: KeyModifiers::NONE,
        action: Action::OpenImage,
        label: "o",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Char('l'),
        modifiers: KeyModifiers::NONE,
        action: Action::ShowMessageExchange,
        label: "l",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::PageUp,
        modifiers: KeyModifiers::NONE,
        action: Action::ScrollPageUp,
        label: "PgUp",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::PageDown,
        modifiers: KeyModifiers::NONE,
        action: Action::ScrollPageDown,
        label: "PgDn",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Home,
        modifiers: KeyModifiers::NONE,
        action: Action::ScrollTop,
        label: "Home",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::End,
        modifiers: KeyModifiers::NONE,
        action: Action::ScrollBottom,
        label: "End",
    },
    Binding {
        scope: Scope::Conversation,
        code: KeyCode::Char('?'),
        modifiers: KeyModifiers::NONE,
        action: Action::ToggleHelp,
        label: "?",
    },
    // Sidebar bindings.
    Binding {
        scope: Scope::Sidebar,
        code: KeyCode::Char('r'),
        modifiers: KeyModifiers::NONE,
        action: Action::RenameChat,
        label: "r",
    },
    Binding {
        scope: Scope::Sidebar,
        code: KeyCode::Char('u'),
        modifiers: KeyModifiers::NONE,
        action: Action::NextUnreadChat,
        label: "u",
    },
    Binding {
        scope: Scope::Sidebar,
        code: KeyCode::Char('p'),
        modifiers: KeyModifiers::NONE,
        action: Action::TogglePin,
        label: "p",
    },
    Binding {
        scope: Scope::Sidebar,
        code: KeyCode::Char('c'),
        modifiers: KeyModifiers::NONE,
        action: Action::DuplicateChat,
        label: "c",
    },
    Binding {
        scope: Scope::Sidebar,
        code: KeyCode::Char('d'),
        modifiers: KeyModifiers::NONE,
        action: Action::DeleteChat,
        label: "d",
    },
    Binding {
        scope: Scope::Sidebar,
        code: KeyCode::Char('x'),
        modifiers: KeyModifiers::NONE,
        action: Action::ExportChat,
        label: "x",
    },
    Binding {
        scope: Scope::Sidebar,
        code: KeyCode::Char('?'),
        modifiers: KeyModifiers::NONE,
        action: Action::ToggleHelp,
        label: "?",
    },
    // Attachment chip bindings.
    Binding {
        scope: Scope::Attachments,
        code: KeyCode::Char('o'),
        modifiers: KeyModifiers::NONE,
        action: Action::OpenImage,
        label: "o",
    },
    Binding {
        scope: Scope::Attachments,
        code: KeyCode::Char('?'),
        modifiers: KeyModifiers::NONE,
        action: Action::ToggleHelp,
        label: "?",
    },
];

/// `None` when the key does nothing in this focus.
pub(crate) fn action_for_key(key: KeyEvent, focus: Focus) -> Option<Action> {
    if let Some(action) = action_in_scope(key, Scope::Global) {
        return Some(action);
    }
    action_in_scope(key, Scope::for_focus(focus))
}

fn action_in_scope(key: KeyEvent, scope: Scope) -> Option<Action> {
    BINDINGS
        .iter()
        .find(|binding| binding.scope == scope && binding_matches(binding, key))
        .map(|binding| binding.action)
}

/// In table order and without duplicates.
pub(crate) fn labels(action: Action) -> String {
    let mut seen: Vec<&'static str> = Vec::new();
    for binding in BINDINGS.iter().filter(|binding| binding.action == action) {
        if !seen.contains(&binding.label) {
            seen.push(binding.label);
        }
    }
    if seen.is_empty() {
        "palette".to_string()
    } else {
        seen.join(" / ")
    }
}

pub(crate) fn first_label(action: Action) -> &'static str {
    BINDINGS
        .iter()
        .find(|binding| binding.action == action)
        .map(|binding| binding.label)
        .unwrap_or("palette")
}

fn binding_matches(binding: &Binding, key: KeyEvent) -> bool {
    if !code_matches(binding, key) {
        return false;
    }
    modifiers_match(binding, key)
}

fn code_matches(binding: &Binding, key: KeyEvent) -> bool {
    match (binding.code, key.code) {
        (KeyCode::Char(bound), KeyCode::Char(typed)) => {
            if binding.modifiers.contains(KeyModifiers::CONTROL) || bound.is_ascii_alphabetic() {
                bound.eq_ignore_ascii_case(&typed)
            } else {
                bound == typed
            }
        }
        (bound, typed) => bound == typed,
    }
}

fn modifiers_match(binding: &Binding, key: KeyEvent) -> bool {
    // A modified Enter in the prompt inserts a newline, exactly as before.
    if binding.scope == Scope::Prompt
        && binding.code == KeyCode::Enter
        && binding.modifiers == KeyModifiers::SHIFT
    {
        return key
            .modifiers
            .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT | KeyModifiers::CONTROL);
    }
    if binding.scope == Scope::Prompt
        && binding.code == KeyCode::Enter
        && binding.modifiers == KeyModifiers::NONE
    {
        return !key
            .modifiers
            .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT | KeyModifiers::CONTROL);
    }
    if binding.modifiers.contains(KeyModifiers::CONTROL) {
        return key.modifiers.contains(KeyModifiers::CONTROL);
    }
    if binding.modifiers.contains(KeyModifiers::ALT) {
        return key.modifiers.contains(KeyModifiers::ALT);
    }
    if binding.modifiers != KeyModifiers::NONE {
        return key.modifiers.contains(binding.modifiers);
    }
    // Global plain keys match regardless of extra modifiers.
    if binding.scope == Scope::Global {
        return true;
    }
    // Page/Home/End scrolling in the conversation still works with modifiers.
    if binding.scope == Scope::Conversation
        && matches!(
            binding.code,
            KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End
        )
    {
        return true;
    }
    !key.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn mapped(code: KeyCode, modifiers: KeyModifiers, focus: Focus) -> Option<Action> {
        action_for_key(key(code, modifiers), focus)
    }

    #[test]
    fn ctrl_q_quits() {
        assert_eq!(
            mapped(KeyCode::Char('q'), KeyModifiers::CONTROL, Focus::Prompt),
            Some(Action::Quit)
        );
    }

    #[test]
    fn ctrl_q_with_extra_modifiers_or_uppercase_still_quits() {
        assert_eq!(
            mapped(
                KeyCode::Char('q'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                Focus::Conversation
            ),
            Some(Action::Quit)
        );
        assert_eq!(
            mapped(KeyCode::Char('Q'), KeyModifiers::CONTROL, Focus::Prompt),
            Some(Action::Quit)
        );
    }

    #[test]
    fn f1_toggles_help() {
        assert_eq!(
            mapped(KeyCode::F(1), KeyModifiers::NONE, Focus::Sidebar),
            Some(Action::ToggleHelp)
        );
    }

    #[test]
    fn ctrl_r_toggles_the_raw_view() {
        assert_eq!(
            mapped(KeyCode::Char('r'), KeyModifiers::CONTROL, Focus::Prompt),
            Some(Action::ToggleRawView)
        );
        assert_eq!(
            mapped(
                KeyCode::Char('R'),
                KeyModifiers::CONTROL,
                Focus::Conversation
            ),
            Some(Action::ToggleRawView)
        );
        assert_eq!(
            mapped(KeyCode::Char('r'), KeyModifiers::NONE, Focus::Conversation),
            Some(Action::RegenerateMessage)
        );
    }

    #[test]
    fn message_keys_are_mapped_in_the_conversation() {
        let cases = [
            (KeyCode::Up, Action::StepPreviousMessage),
            (KeyCode::Down, Action::StepNextMessage),
            (KeyCode::Char('e'), Action::EditMessage),
            (KeyCode::Char('r'), Action::RegenerateMessage),
            (KeyCode::Char('d'), Action::DeleteMessage),
            (KeyCode::Char('y'), Action::CopyMessage),
            (KeyCode::Char('c'), Action::CopyCodeBlock),
            (KeyCode::Char('t'), Action::ToggleThinking),
            (KeyCode::Char('o'), Action::OpenImage),
            (KeyCode::Char('l'), Action::ShowMessageExchange),
        ];
        for (code, action) in cases {
            assert_eq!(
                mapped(code, KeyModifiers::NONE, Focus::Conversation),
                Some(action)
            );
            // The prompt needs the arrows and its own letters for typing.
            assert_eq!(mapped(code, KeyModifiers::NONE, Focus::Prompt), None);
        }
    }

    #[test]
    fn ctrl_and_alt_up_and_down_select_from_any_focus() {
        for focus in [Focus::Sidebar, Focus::Conversation, Focus::Prompt] {
            for modifiers in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
                assert_eq!(
                    mapped(KeyCode::Up, modifiers, focus),
                    Some(Action::SelectPreviousMessage)
                );
                assert_eq!(
                    mapped(KeyCode::Down, modifiers, focus),
                    Some(Action::SelectNextMessage)
                );
            }
        }
    }

    #[test]
    fn o_opens_an_image_in_the_conversation_or_the_chip_row() {
        for focus in [Focus::Conversation, Focus::Attachments] {
            assert_eq!(
                mapped(KeyCode::Char('o'), KeyModifiers::NONE, focus),
                Some(Action::OpenImage)
            );
        }
        // The prompt needs `o` for typing, and Ctrl+O still changes the model.
        assert_eq!(
            mapped(KeyCode::Char('o'), KeyModifiers::NONE, Focus::Prompt),
            None
        );
        assert_eq!(
            mapped(
                KeyCode::Char('o'),
                KeyModifiers::CONTROL,
                Focus::Conversation
            ),
            Some(Action::ChangeTarget)
        );
    }

    #[test]
    fn scrolling_keys_are_mapped_in_the_conversation() {
        let cases = [
            (KeyCode::PageUp, Action::ScrollPageUp),
            (KeyCode::PageDown, Action::ScrollPageDown),
            (KeyCode::Home, Action::ScrollTop),
            (KeyCode::End, Action::ScrollBottom),
        ];
        for (code, action) in cases {
            assert_eq!(
                mapped(code, KeyModifiers::NONE, Focus::Conversation),
                Some(action)
            );
        }
        // The prompt pages the conversation but keeps Home/End for the cursor.
        assert_eq!(
            mapped(KeyCode::PageUp, KeyModifiers::NONE, Focus::Prompt),
            Some(Action::ScrollPageUp)
        );
        assert_eq!(
            mapped(KeyCode::PageDown, KeyModifiers::NONE, Focus::Prompt),
            Some(Action::ScrollPageDown)
        );
        assert_eq!(
            mapped(KeyCode::Home, KeyModifiers::NONE, Focus::Prompt),
            None
        );
        assert_eq!(
            mapped(KeyCode::End, KeyModifiers::NONE, Focus::Prompt),
            None
        );
    }

    #[test]
    fn chat_commands_are_mapped() {
        assert_eq!(
            mapped(KeyCode::Tab, KeyModifiers::NONE, Focus::Conversation),
            Some(Action::FocusNext)
        );
        assert_eq!(
            mapped(
                KeyCode::Char('n'),
                KeyModifiers::CONTROL,
                Focus::Conversation
            ),
            Some(Action::NewChat)
        );
        assert_eq!(
            mapped(
                KeyCode::Char('o'),
                KeyModifiers::CONTROL,
                Focus::Conversation
            ),
            Some(Action::ChangeTarget)
        );
    }

    #[test]
    fn ctrl_f_focuses_the_search_box() {
        for focus in [Focus::Sidebar, Focus::Conversation, Focus::Prompt] {
            assert_eq!(
                mapped(KeyCode::Char('f'), KeyModifiers::CONTROL, focus),
                Some(Action::FocusSearch)
            );
        }
        assert_eq!(
            mapped(
                KeyCode::Char('F'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                Focus::Prompt
            ),
            Some(Action::FocusSearch)
        );
    }

    #[test]
    fn chat_list_letters_are_mapped_only_in_the_sidebar() {
        let cases = [
            ('r', Action::RenameChat, Some(Action::RegenerateMessage)),
            ('u', Action::NextUnreadChat, None),
            ('p', Action::TogglePin, None),
            ('c', Action::DuplicateChat, Some(Action::CopyCodeBlock)),
            ('d', Action::DeleteChat, Some(Action::DeleteMessage)),
            ('x', Action::ExportChat, None),
        ];
        for (character, sidebar, conversation) in cases {
            assert_eq!(
                mapped(KeyCode::Char(character), KeyModifiers::NONE, Focus::Sidebar),
                Some(sidebar)
            );
            // The conversation owns some of the same letters for history work.
            assert_eq!(
                mapped(
                    KeyCode::Char(character),
                    KeyModifiers::NONE,
                    Focus::Conversation
                ),
                conversation
            );
            assert_eq!(
                mapped(KeyCode::Char(character), KeyModifiers::NONE, Focus::Prompt),
                None
            );
        }
    }

    #[test]
    fn enter_sends_and_the_newline_shortcuts_insert() {
        for modifiers in [
            KeyModifiers::NONE,
            KeyModifiers::SHIFT,
            KeyModifiers::ALT,
            KeyModifiers::CONTROL,
        ] {
            let expected = if modifiers == KeyModifiers::NONE {
                Action::Send
            } else {
                Action::InsertNewline
            };
            assert_eq!(
                mapped(KeyCode::Enter, modifiers, Focus::Prompt),
                Some(expected)
            );
        }
        assert_eq!(
            mapped(KeyCode::Char('j'), KeyModifiers::CONTROL, Focus::Prompt),
            Some(Action::InsertNewline)
        );
    }

    #[test]
    fn typing_a_character_has_no_action() {
        assert_eq!(
            mapped(KeyCode::Char('a'), KeyModifiers::NONE, Focus::Prompt),
            None
        );
    }

    #[test]
    fn tab_switches_focus() {
        assert_eq!(
            mapped(KeyCode::Tab, KeyModifiers::NONE, Focus::Prompt),
            Some(Action::FocusNext)
        );
        assert_eq!(
            mapped(KeyCode::BackTab, KeyModifiers::SHIFT, Focus::Conversation),
            Some(Action::FocusNext)
        );
    }

    #[test]
    fn removed_chat_shortcuts_have_no_action() {
        for (code, modifiers) in [
            (KeyCode::F(2), KeyModifiers::NONE),
            (KeyCode::Delete, KeyModifiers::NONE),
            (KeyCode::Char('d'), KeyModifiers::CONTROL),
            (KeyCode::Char('x'), KeyModifiers::CONTROL),
        ] {
            for focus in [Focus::Sidebar, Focus::Conversation, Focus::Prompt] {
                assert_eq!(
                    mapped(code, modifiers, focus),
                    None,
                    "{code:?} in {focus:?}"
                );
            }
        }
    }

    #[test]
    fn esc_stops_and_f4_edits_the_prompt() {
        assert_eq!(
            mapped(KeyCode::Esc, KeyModifiers::NONE, Focus::Prompt),
            Some(Action::StopSend)
        );
        assert_eq!(
            mapped(KeyCode::F(4), KeyModifiers::NONE, Focus::Conversation),
            Some(Action::EditPrompt)
        );
    }

    #[test]
    fn ctrl_e_edits_the_system_prompt_file() {
        for focus in [Focus::Sidebar, Focus::Conversation, Focus::Prompt] {
            assert_eq!(
                mapped(KeyCode::Char('e'), KeyModifiers::CONTROL, focus),
                Some(Action::EditPromptFile)
            );
        }
        assert_eq!(
            mapped(
                KeyCode::Char('E'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                Focus::Prompt
            ),
            Some(Action::EditPromptFile)
        );
    }

    #[test]
    fn ctrl_t_edits_the_chat_params() {
        for focus in [Focus::Sidebar, Focus::Conversation, Focus::Prompt] {
            assert_eq!(
                mapped(KeyCode::Char('t'), KeyModifiers::CONTROL, focus),
                Some(Action::EditParams)
            );
        }
        assert_eq!(
            mapped(
                KeyCode::Char('T'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                Focus::Prompt
            ),
            Some(Action::EditParams)
        );
    }

    #[test]
    fn ctrl_l_opens_the_exchange_log() {
        for focus in [Focus::Sidebar, Focus::Conversation, Focus::Prompt] {
            assert_eq!(
                mapped(KeyCode::Char('l'), KeyModifiers::CONTROL, focus),
                Some(Action::ShowExchangeLog)
            );
        }
        assert_eq!(
            mapped(
                KeyCode::Char('L'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                Focus::Prompt
            ),
            Some(Action::ShowExchangeLog)
        );
    }

    #[test]
    fn ctrl_p_opens_the_palette() {
        for focus in [Focus::Sidebar, Focus::Conversation, Focus::Prompt] {
            assert_eq!(
                mapped(KeyCode::Char('p'), KeyModifiers::CONTROL, focus),
                Some(Action::ShowPalette)
            );
        }
        assert_eq!(
            mapped(
                KeyCode::Char('P'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                Focus::Prompt
            ),
            Some(Action::ShowPalette)
        );
    }

    #[test]
    fn ctrl_b_toggles_the_sidebar() {
        for focus in [Focus::Sidebar, Focus::Conversation, Focus::Prompt] {
            assert_eq!(
                mapped(KeyCode::Char('b'), KeyModifiers::CONTROL, focus),
                Some(Action::ToggleSidebar)
            );
        }
        assert_eq!(
            mapped(
                KeyCode::Char('B'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                Focus::Prompt
            ),
            Some(Action::ToggleSidebar)
        );
    }

    #[test]
    fn f5_shows_the_request_preview() {
        for focus in [Focus::Sidebar, Focus::Conversation, Focus::Prompt] {
            assert_eq!(
                mapped(KeyCode::F(5), KeyModifiers::NONE, focus),
                Some(Action::PreviewRequest)
            );
        }
    }

    #[test]
    fn ctrl_a_attaches_an_image() {
        for focus in [
            Focus::Sidebar,
            Focus::Conversation,
            Focus::Prompt,
            Focus::Attachments,
        ] {
            assert_eq!(
                mapped(KeyCode::Char('a'), KeyModifiers::CONTROL, focus),
                Some(Action::AttachImage)
            );
        }
        assert_eq!(
            mapped(
                KeyCode::Char('A'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT,
                Focus::Prompt
            ),
            Some(Action::AttachImage)
        );
    }

    #[test]
    fn other_keys_have_no_action() {
        assert_eq!(
            mapped(KeyCode::Char('q'), KeyModifiers::NONE, Focus::Prompt),
            None
        );
        assert_eq!(
            mapped(
                KeyCode::Char('z'),
                KeyModifiers::CONTROL,
                Focus::Conversation
            ),
            None
        );
    }

    fn focus_for_scope(scope: Scope) -> Focus {
        match scope {
            Scope::Global | Scope::Prompt => Focus::Prompt,
            Scope::Conversation => Focus::Conversation,
            Scope::Sidebar => Focus::Sidebar,
            Scope::Attachments => Focus::Attachments,
        }
    }

    #[test]
    fn every_action_has_a_binding_or_is_palette_only() {
        let palette_only = [Action::ChoosePromptFile, Action::ClearPromptFile];
        for action in Action::all() {
            let bound = BINDINGS.iter().any(|binding| binding.action == *action);
            assert!(
                bound || palette_only.contains(action),
                "{action:?} has no binding and is not palette-only"
            );
            if palette_only.contains(action) {
                assert_eq!(labels(*action), "palette");
            }
        }
    }

    #[test]
    fn every_binding_maps_back_to_its_own_action() {
        for binding in BINDINGS {
            let event = KeyEvent::new(binding.code, binding.modifiers);
            assert_eq!(
                action_for_key(event, focus_for_scope(binding.scope)),
                Some(binding.action),
                "{binding:?} does not map to its own action"
            );
        }
    }

    #[test]
    fn no_two_bindings_share_a_key_in_one_scope_or_with_global() {
        for (index, first) in BINDINGS.iter().enumerate() {
            for second in &BINDINGS[index + 1..] {
                if first.code != second.code || first.modifiers != second.modifiers {
                    continue;
                }
                assert!(
                    first.scope != second.scope
                        || first.scope == Scope::Global
                        || second.scope == Scope::Global,
                    "{first:?} and {second:?} share a key"
                );
            }
        }
    }

    #[test]
    fn labels_join_every_bound_key_in_table_order() {
        assert_eq!(
            labels(Action::InsertNewline),
            "Shift+Enter / Alt+Enter / Ctrl+J"
        );
        assert_eq!(labels(Action::ToggleHelp), "F1 / ?");
        assert_eq!(first_label(Action::NewChat), "Ctrl+N");
        assert_eq!(first_label(Action::ToggleHelp), "F1");
    }

    #[test]
    fn question_mark_opens_help_outside_the_prompt_and_search() {
        for focus in [Focus::Sidebar, Focus::Conversation, Focus::Attachments] {
            assert_eq!(
                mapped(KeyCode::Char('?'), KeyModifiers::NONE, focus),
                Some(Action::ToggleHelp)
            );
        }
        assert_eq!(
            mapped(KeyCode::Char('?'), KeyModifiers::NONE, Focus::Prompt),
            None
        );
    }
}
