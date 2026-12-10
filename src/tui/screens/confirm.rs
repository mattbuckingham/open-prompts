//! A yes/no confirmation dialog for destructive actions.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::{Block, Clear, Paragraph};

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::storage::ChatId;

use super::text_input::centred_popup;

/// Which destructive action the user is confirming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmKind {
    /// Delete the chat with this ID and everything it contains.
    DeleteChat(ChatId),
}

/// What the user did in the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmEvent {
    /// Esc or `n`: leave everything as it is.
    Cancel,
    /// Enter or `y`: perform the action.
    Confirmed,
}

/// A one-question modal. The message states exactly what will be lost.
pub(crate) struct Confirm {
    title: String,
    message: String,
    kind: ConfirmKind,
}

impl Confirm {
    /// Build a confirmation with an explicit message.
    pub(crate) fn new(title: &str, message: String, kind: ConfirmKind) -> Confirm {
        Confirm {
            title: title.to_string(),
            message,
            kind,
        }
    }

    /// Which action a confirmation will perform.
    pub(crate) fn kind(&self) -> ConfirmKind {
        self.kind
    }

    /// Apply one key press, or return what the user chose.
    pub(crate) fn handle_key(&self, key: KeyEvent) -> Option<ConfirmEvent> {
        match key.code {
            KeyCode::Enter | KeyCode::Char('y' | 'Y') => Some(ConfirmEvent::Confirmed),
            KeyCode::Esc | KeyCode::Char('n' | 'N') => Some(ConfirmEvent::Cancel),
            _ => None,
        }
    }

    /// Draw the dialog centred on `area`.
    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect) {
        let popup = centred_popup(area, 70, 7);
        frame.render_widget(Clear, popup);
        frame.render_widget(
            Paragraph::new(format!(
                " {}\n\n Enter/y delete · Esc/n cancel",
                self.message
            ))
            .block(Block::bordered().title(format!(" {} ", self.title))),
            popup,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn enter_and_y_confirm_escape_and_n_cancel() {
        let confirm = Confirm::new(
            "Delete chat",
            "Delete?".to_string(),
            ConfirmKind::DeleteChat(7),
        );
        assert_eq!(
            confirm.handle_key(key(KeyCode::Enter)),
            Some(ConfirmEvent::Confirmed)
        );
        assert_eq!(
            confirm.handle_key(key(KeyCode::Char('y'))),
            Some(ConfirmEvent::Confirmed)
        );
        assert_eq!(
            confirm.handle_key(key(KeyCode::Esc)),
            Some(ConfirmEvent::Cancel)
        );
        assert_eq!(
            confirm.handle_key(key(KeyCode::Char('n'))),
            Some(ConfirmEvent::Cancel)
        );
        assert_eq!(confirm.handle_key(key(KeyCode::Char('x'))), None);
    }
}
