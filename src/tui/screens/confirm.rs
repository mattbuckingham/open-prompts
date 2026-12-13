//! A yes/no confirmation dialog for destructive or branching actions.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Text;
use ratatui::widgets::{Block, Paragraph, Wrap};

use std::path::PathBuf;

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::storage::{ChatId, MessageId};

use super::super::markdown::wrap_text;
use super::super::theme::{self, Theme};
use super::text_input::centred_popup;

/// Which action the dialog asks about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConfirmKind {
    /// Delete the chat with this ID and everything it contains.
    DeleteChat(ChatId),
    /// Delete one message and renumber the messages after it.
    DeleteMessage(MessageId),
    /// Replace the message at the pending rewind's position, or regenerate
    /// from it, once the user confirms.
    Rewind(RewindAction),
    /// Copy this chat's settings, with or without its history.
    DuplicateChat {
        /// The chat to copy.
        chat_id: ChatId,
        /// Whether the copy keeps the messages.
        copy_history: bool,
    },
    /// Attach the image file this path names.
    AttachPastedImage(PathBuf),
    /// Send the prompt even though an image is larger than the warning limit.
    SendLargeImages,
}

/// The two history rewrites that need a confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RewindAction {
    /// Replace a user message with the edited text and delete what followed.
    ReplaceUser,
    /// Delete an assistant message and what followed, then request a new reply.
    Regenerate,
}

/// What the user did in the dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmEvent {
    /// Esc: leave everything as it is.
    Cancel,
    /// Enter or `y`: perform the action.
    Confirmed,
    /// `n` on a dialog with a second positive choice: perform that one.
    Alternate,
}

/// A second positive choice, so one dialog can ask "with or without?".
struct Alternate {
    /// What the `n` key does, shown beside it.
    verb: &'static str,
    /// The action to perform.
    kind: ConfirmKind,
}

/// A one-question modal. The message states exactly what will be lost.
pub(crate) struct Confirm {
    title: String,
    message: String,
    verb: &'static str,
    kind: ConfirmKind,
    alternate: Option<Alternate>,
}

impl Confirm {
    /// Build a confirmation with an explicit message.
    pub(crate) fn new(title: &str, message: String, kind: ConfirmKind) -> Confirm {
        Confirm::with_verb(title, message, "delete", kind)
    }

    /// Build a confirmation whose yes key says what it does.
    pub(crate) fn with_verb(
        title: &str,
        message: String,
        verb: &'static str,
        kind: ConfirmKind,
    ) -> Confirm {
        Confirm {
            title: title.to_string(),
            message,
            verb,
            kind,
            alternate: None,
        }
    }

    /// Build a two-choice confirmation.
    ///
    /// Enter or `y` performs `kind`; `n` performs `alternate_kind`; Esc cancels.
    pub(crate) fn with_alternate(
        title: &str,
        message: String,
        verb: &'static str,
        kind: ConfirmKind,
        alternate_verb: &'static str,
        alternate_kind: ConfirmKind,
    ) -> Confirm {
        Confirm {
            alternate: Some(Alternate {
                verb: alternate_verb,
                kind: alternate_kind,
            }),
            ..Confirm::with_verb(title, message, verb, kind)
        }
    }

    /// Which action a confirmation will perform.
    pub(crate) fn kind(&self) -> ConfirmKind {
        self.kind.clone()
    }

    /// The exact consequence the dialog states, for tests.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    /// Apply one key press, or return what the user chose.
    pub(crate) fn handle_key(&self, key: KeyEvent) -> Option<ConfirmEvent> {
        match key.code {
            KeyCode::Enter | KeyCode::Char('y' | 'Y') => Some(ConfirmEvent::Confirmed),
            KeyCode::Esc => Some(ConfirmEvent::Cancel),
            KeyCode::Char('n' | 'N') if self.alternate.is_some() => Some(ConfirmEvent::Alternate),
            KeyCode::Char('n' | 'N') => Some(ConfirmEvent::Cancel),
            _ => None,
        }
    }

    /// The action the `n` key performs on a two-choice dialog.
    pub(crate) fn alternate_kind(&self) -> Option<ConfirmKind> {
        self.alternate
            .as_ref()
            .map(|alternate| alternate.kind.clone())
    }

    /// Draw the dialog centred on `area`.
    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let hint = match &self.alternate {
            Some(alternate) => format!(" y {} · n {} · Esc cancel", self.verb, alternate.verb),
            None => format!(" Enter/y {} · Esc/n cancel", self.verb),
        };
        // Two border columns leave 68 for the message; the popup grows with it.
        let message = format!(" {}", self.message());
        let rows = wrap_text(Text::raw(message), 68).lines.len();
        let height = u16::try_from(rows).unwrap_or(u16::MAX).saturating_add(4);
        let popup = centred_popup(area, 70, height);
        super::clear(frame, popup);
        theme::fill(frame, popup, theme);
        frame.render_widget(
            Paragraph::new(format!(" {}\n\n{hint}", self.message()))
                .style(theme.base())
                .wrap(Wrap { trim: false })
                .block(
                    Block::bordered()
                        .title(format!(" {} ", self.title))
                        .style(theme.base()),
                ),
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

    #[test]
    fn a_second_choice_turns_n_into_that_choice() {
        let confirm = Confirm::with_alternate(
            "Duplicate chat",
            "Copy the history too?".to_string(),
            "copy history",
            ConfirmKind::DuplicateChat {
                chat_id: 3,
                copy_history: true,
            },
            "settings only",
            ConfirmKind::DuplicateChat {
                chat_id: 3,
                copy_history: false,
            },
        );
        assert_eq!(
            confirm.handle_key(key(KeyCode::Char('n'))),
            Some(ConfirmEvent::Alternate)
        );
        assert_eq!(
            confirm.handle_key(key(KeyCode::Esc)),
            Some(ConfirmEvent::Cancel)
        );
        assert_eq!(
            confirm.alternate_kind(),
            Some(ConfirmKind::DuplicateChat {
                chat_id: 3,
                copy_history: false,
            })
        );
    }

    #[test]
    fn a_long_message_wraps_inside_the_popup() {
        let confirm = Confirm::new(
            "Delete chat",
            "Delete this chat and its 12 messages? The whole conversation cannot be recovered."
                .to_string(),
            ConfirmKind::DeleteChat(7),
        );
        let screen = draw(&confirm, 80, 24);
        assert!(screen.contains("conversation cannot"), "screen:\n{screen}");
        assert!(screen.contains("be recovered."), "screen:\n{screen}");
        assert!(screen.contains("Enter/y delete"), "screen:\n{screen}");
    }

    /// Draw the dialog over a blank terminal and return its text.
    fn draw(confirm: &Confirm, width: u16, height: u16) -> String {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let backend = TestBackend::new(width, height);
        let mut terminal = match Terminal::new(backend) {
            Ok(terminal) => terminal,
            Err(error) => panic!("failed to create the test terminal: {error}"),
        };
        if let Err(error) = terminal.draw(|frame| confirm.draw(frame, frame.area(), Theme::Dark)) {
            panic!("failed to draw the dialog: {error}");
        }
        terminal.backend().to_string()
    }
}
