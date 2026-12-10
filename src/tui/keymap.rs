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
        Focus::Conversation => match key.code {
            KeyCode::Delete => Some(Action::DeleteChat),
            _ => scrolling_action(key),
        },
        // The sidebar handles arrows, Enter and typing before this module.
        Focus::Sidebar if key.code == KeyCode::Delete => Some(Action::DeleteChat),
        Focus::Sidebar => None,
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
        KeyCode::Char('p' | 'P') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::TogglePin)
        }
        KeyCode::Char('d' | 'D') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::DuplicateChat)
        }
        KeyCode::Char('x' | 'X') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::ExportChat)
        }
        KeyCode::Tab | KeyCode::BackTab => Some(Action::FocusNext),
        KeyCode::F(1) => Some(Action::ToggleHelp),
        KeyCode::F(2) => Some(Action::RenameChat),
        KeyCode::F(4) => Some(Action::EditPrompt),
        KeyCode::Esc => Some(Action::StopSend),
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

    #[test]
    fn ctrl_q_quits() {
        assert_eq!(
            action_for_key(
                key(KeyCode::Char('q'), KeyModifiers::CONTROL),
                Focus::Prompt
            ),
            Some(Action::Quit)
        );
    }

    #[test]
    fn ctrl_q_with_extra_modifiers_or_uppercase_still_quits() {
        assert_eq!(
            action_for_key(
                key(
                    KeyCode::Char('q'),
                    KeyModifiers::CONTROL | KeyModifiers::SHIFT
                ),
                Focus::Conversation
            ),
            Some(Action::Quit)
        );
        assert_eq!(
            action_for_key(
                key(KeyCode::Char('Q'), KeyModifiers::CONTROL),
                Focus::Prompt
            ),
            Some(Action::Quit)
        );
    }

    #[test]
    fn f1_toggles_help() {
        assert_eq!(
            action_for_key(key(KeyCode::F(1), KeyModifiers::NONE), Focus::Sidebar),
            Some(Action::ToggleHelp)
        );
    }

    #[test]
    fn ctrl_r_toggles_the_raw_view() {
        assert_eq!(
            action_for_key(
                key(KeyCode::Char('r'), KeyModifiers::CONTROL),
                Focus::Prompt
            ),
            Some(Action::ToggleRawView)
        );
        assert_eq!(
            action_for_key(
                key(KeyCode::Char('r'), KeyModifiers::NONE),
                Focus::Conversation
            ),
            None
        );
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
                action_for_key(key(KeyCode::Enter, modifiers), Focus::Prompt),
                Some(expected)
            );
        }
        assert_eq!(
            action_for_key(
                key(KeyCode::Char('j'), KeyModifiers::CONTROL),
                Focus::Prompt
            ),
            Some(Action::InsertNewline)
        );
    }

    #[test]
    fn typing_a_character_has_no_action() {
        assert_eq!(
            action_for_key(key(KeyCode::Char('a'), KeyModifiers::NONE), Focus::Prompt),
            None
        );
    }

    #[test]
    fn tab_switches_focus() {
        assert_eq!(
            action_for_key(key(KeyCode::Tab, KeyModifiers::NONE), Focus::Prompt),
            Some(Action::FocusNext)
        );
        assert_eq!(
            action_for_key(
                key(KeyCode::BackTab, KeyModifiers::SHIFT),
                Focus::Conversation
            ),
            Some(Action::FocusNext)
        );
    }

    #[test]
    fn scrolling_keys_are_mapped_only_in_the_conversation() {
        assert_eq!(
            action_for_key(key(KeyCode::Up, KeyModifiers::NONE), Focus::Conversation),
            Some(Action::ScrollUp)
        );
        assert_eq!(
            action_for_key(
                key(KeyCode::PageDown, KeyModifiers::NONE),
                Focus::Conversation
            ),
            Some(Action::ScrollPageDown)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Up, KeyModifiers::NONE), Focus::Prompt),
            None
        );
    }

    #[test]
    fn delete_is_a_chat_command_only_outside_the_prompt() {
        assert_eq!(
            action_for_key(key(KeyCode::Delete, KeyModifiers::NONE), Focus::Prompt),
            None
        );
        assert_eq!(
            action_for_key(key(KeyCode::Delete, KeyModifiers::NONE), Focus::Sidebar),
            Some(Action::DeleteChat)
        );
        assert_eq!(
            action_for_key(
                key(KeyCode::Delete, KeyModifiers::NONE),
                Focus::Conversation
            ),
            Some(Action::DeleteChat)
        );
    }

    #[test]
    fn esc_stops_and_f4_edits_the_prompt() {
        assert_eq!(
            action_for_key(key(KeyCode::Esc, KeyModifiers::NONE), Focus::Prompt),
            Some(Action::StopSend)
        );
        assert_eq!(
            action_for_key(key(KeyCode::F(4), KeyModifiers::NONE), Focus::Conversation),
            Some(Action::EditPrompt)
        );
    }
}
