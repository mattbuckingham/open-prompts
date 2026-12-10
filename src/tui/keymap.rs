//! Maps terminal key events to actions for each focus and screen.
//!
//! This module must not change state or perform I/O.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::action::Action;

/// The action bound to `key`, or `None` when the key does nothing here.
pub(crate) fn action_for_key(key: KeyEvent) -> Option<Action> {
    match key.code {
        KeyCode::Char('q' | 'Q') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::Quit)
        }
        KeyCode::Char('r' | 'R') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            Some(Action::ToggleRawView)
        }
        KeyCode::F(1) => Some(Action::ToggleHelp),
        KeyCode::Tab => Some(Action::FocusNext),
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
        KeyCode::F(2) => Some(Action::RenameChat),
        KeyCode::Delete => Some(Action::DeleteChat),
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
            action_for_key(key(KeyCode::Char('q'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );
    }

    #[test]
    fn ctrl_q_with_extra_modifiers_or_uppercase_still_quits() {
        assert_eq!(
            action_for_key(key(
                KeyCode::Char('q'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            )),
            Some(Action::Quit)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Char('Q'), KeyModifiers::CONTROL)),
            Some(Action::Quit)
        );
    }

    #[test]
    fn f1_toggles_help() {
        assert_eq!(
            action_for_key(key(KeyCode::F(1), KeyModifiers::NONE)),
            Some(Action::ToggleHelp)
        );
    }

    #[test]
    fn ctrl_r_toggles_the_raw_view() {
        assert_eq!(
            action_for_key(key(KeyCode::Char('r'), KeyModifiers::CONTROL)),
            Some(Action::ToggleRawView)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Char('R'), KeyModifiers::CONTROL)),
            Some(Action::ToggleRawView)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Char('r'), KeyModifiers::NONE)),
            None
        );
    }

    #[test]
    fn scrolling_keys_are_mapped() {
        assert_eq!(
            action_for_key(key(KeyCode::Up, KeyModifiers::NONE)),
            Some(Action::ScrollUp)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Down, KeyModifiers::NONE)),
            Some(Action::ScrollDown)
        );
        assert_eq!(
            action_for_key(key(KeyCode::PageUp, KeyModifiers::NONE)),
            Some(Action::ScrollPageUp)
        );
        assert_eq!(
            action_for_key(key(KeyCode::PageDown, KeyModifiers::NONE)),
            Some(Action::ScrollPageDown)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Home, KeyModifiers::NONE)),
            Some(Action::ScrollTop)
        );
        assert_eq!(
            action_for_key(key(KeyCode::End, KeyModifiers::NONE)),
            Some(Action::ScrollBottom)
        );
    }

    #[test]
    fn chat_commands_are_mapped() {
        assert_eq!(
            action_for_key(key(KeyCode::Tab, KeyModifiers::NONE)),
            Some(Action::FocusNext)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Char('n'), KeyModifiers::CONTROL)),
            Some(Action::NewChat)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Char('o'), KeyModifiers::CONTROL)),
            Some(Action::ChangeTarget)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Char('p'), KeyModifiers::CONTROL)),
            Some(Action::TogglePin)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            Some(Action::DuplicateChat)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Char('x'), KeyModifiers::CONTROL)),
            Some(Action::ExportChat)
        );
        assert_eq!(
            action_for_key(key(KeyCode::F(2), KeyModifiers::NONE)),
            Some(Action::RenameChat)
        );
        assert_eq!(
            action_for_key(key(KeyCode::Delete, KeyModifiers::NONE)),
            Some(Action::DeleteChat)
        );
    }

    #[test]
    fn other_keys_have_no_action() {
        assert_eq!(
            action_for_key(key(KeyCode::Char('q'), KeyModifiers::NONE)),
            None
        );
        assert_eq!(
            action_for_key(key(KeyCode::Char('z'), KeyModifiers::CONTROL)),
            None
        );
    }
}
