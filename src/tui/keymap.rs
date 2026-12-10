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
        KeyCode::F(1) => Some(Action::ToggleHelp),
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
    fn other_keys_have_no_action() {
        assert_eq!(
            action_for_key(key(KeyCode::Char('q'), KeyModifiers::NONE)),
            None
        );
        assert_eq!(
            action_for_key(key(KeyCode::Char('x'), KeyModifiers::CONTROL)),
            None
        );
    }
}
