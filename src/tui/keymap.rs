//! Maps terminal key events to actions for each focus and screen.
//!
//! This module must not change state or perform I/O.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::action::Action;
use super::app::Focus;

/// The action bound to `key`, or `None` when the key does nothing here.
pub(crate) fn action_for_key(key: KeyEvent, focus: Focus) -> Option<Action> {
    if let Some(action) = global_action(key) {
        return Some(action);
    }
    match focus {
        Focus::Prompt => prompt_action(key),
        Focus::Conversation => scrolling_action(key),
        // The sidebar handles arrows, Enter, Esc and typing before this module.
        Focus::Sidebar => sidebar_action(key),
    }
}

/// Keys that mean the same thing wherever focus is.
fn global_action(key: KeyEvent) -> Option<Action> {
    match key.code {
        KeyCode::Char('q' | 'Q') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::Quit)
        }
        KeyCode::Char('r' | 'R') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::ToggleRawView)
        }
        KeyCode::Char('n' | 'N') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::NewChat)
        }
        KeyCode::Char('o' | 'O') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::ChangeTarget)
        }
        KeyCode::Char('e' | 'E') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::EditPromptFile)
        }
        KeyCode::Char('t' | 'T') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::EditParams)
        }
        KeyCode::Char('f' | 'F') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::FocusSearch)
        }
        KeyCode::Char('l' | 'L') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::ShowExchangeLog)
        }
        KeyCode::Tab | KeyCode::BackTab => Some(Action::FocusNext),
        KeyCode::F(1) => Some(Action::ToggleHelp),
        KeyCode::F(4) => Some(Action::EditPrompt),
        KeyCode::F(5) => Some(Action::PreviewRequest),
        KeyCode::Esc => Some(Action::StopSend),
        _ => None,
    }
}

/// Single-letter chat-list commands (PRODUCT_SPEC F10).
///
/// The focused search box consumes typed letters before this module sees them,
/// so these only act while the list itself has the keyboard.
fn sidebar_action(key: KeyEvent) -> Option<Action> {
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    match key.code {
        KeyCode::Char('r' | 'R') => Some(Action::RenameChat),
        KeyCode::Char('p' | 'P') => Some(Action::TogglePin),
        KeyCode::Char('c' | 'C') => Some(Action::DuplicateChat),
        KeyCode::Char('d' | 'D') => Some(Action::DeleteChat),
        KeyCode::Char('x' | 'X') => Some(Action::ExportChat),
        _ => None,
    }
}

/// Keys the prompt owns: sending and newlines.
fn prompt_action(key: KeyEvent) -> Option<Action> {
    if key.code == KeyCode::Enter {
        if key
            .modifiers
            .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT | KeyModifiers::CONTROL)
        {
            return Some(Action::InsertNewline);
        }
        return Some(Action::Send);
    }
    // Ctrl+J inserts a newline even on terminals that report Ctrl+Enter as Enter.
    if key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('j' | 'J'))
    {
        return Some(Action::InsertNewline);
    }
    None
}

/// Keys that scroll when the conversation has focus.
fn scrolling_action(key: KeyEvent) -> Option<Action> {
    match key.code {
        KeyCode::Up => Some(Action::ScrollUp),
        KeyCode::Down => Some(Action::ScrollDown),
        KeyCode::PageUp => Some(Action::ScrollPageUp),
        KeyCode::PageDown => Some(Action::ScrollPageDown),
        KeyCode::Home => Some(Action::ScrollTop),
        KeyCode::End => Some(Action::ScrollBottom),
        _ => None,
    }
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
            None
        );
    }

    #[test]
    fn scrolling_keys_are_mapped_in_the_conversation() {
        let cases = [
            (KeyCode::Up, Action::ScrollUp),
            (KeyCode::Down, Action::ScrollDown),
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
            // The prompt needs the arrows and Home/End for the cursor.
            assert_eq!(mapped(code, KeyModifiers::NONE, Focus::Prompt), None);
        }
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
            ('r', Action::RenameChat),
            ('p', Action::TogglePin),
            ('c', Action::DuplicateChat),
            ('d', Action::DeleteChat),
            ('x', Action::ExportChat),
        ];
        for (character, action) in cases {
            assert_eq!(
                mapped(KeyCode::Char(character), KeyModifiers::NONE, Focus::Sidebar),
                Some(action)
            );
            // The conversation and prompt own their letters (T20 and typing).
            assert_eq!(
                mapped(
                    KeyCode::Char(character),
                    KeyModifiers::NONE,
                    Focus::Conversation
                ),
                None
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
            (KeyCode::Char('p'), KeyModifiers::CONTROL),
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
    fn f5_shows_the_request_preview() {
        for focus in [Focus::Sidebar, Focus::Conversation, Focus::Prompt] {
            assert_eq!(
                mapped(KeyCode::F(5), KeyModifiers::NONE, focus),
                Some(Action::PreviewRequest)
            );
        }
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
}
