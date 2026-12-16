//! A yes/no confirmation dialog for destructive or branching actions.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Paragraph};

use std::path::PathBuf;

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::storage::{ChatId, MessageId};

use super::super::markdown::wrap_text;
use super::super::theme::{self, Theme};
use super::key_label;
use super::text_input::centred_popup;

/// The keys the confirmation dialog handles itself.
pub(crate) const KEYS: &[(&str, &str)] = &[
    ("Enter/y", "confirm"),
    ("n", "second choice or cancel"),
    ("Esc", "cancel"),
];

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
        chat_id: ChatId,
        /// Whether the copy keeps the messages.
        copy_history: bool,
    },
    /// Attach the image file this path names.
    AttachPastedImage(PathBuf),
    /// Send the prompt even though an image is larger than the warning limit.
    SendLargeImages,
    /// Change a chat's provider and model, optionally replacing its params
    /// with the new provider's defaults.
    ChangeTarget {
        chat_id: ChatId,
        provider: String,
        model: String,
        /// Whether the chat's params become the new provider's defaults.
        replace_params: bool,
    },
    /// Cancel every streaming reply and quit once their partial text is saved.
    QuitStreaming,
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
    verb: &'static str,
    kind: ConfirmKind,
}

/// A one-question modal. The message states exactly what will be lost.
pub(crate) struct Confirm {
    title: String,
    message: String,
    verb: &'static str,
    kind: ConfirmKind,
    alternate: Option<Alternate>,
    /// Custom letters for the positive choices, when Enter/y and n would not
    /// say what they do.
    keys: Option<[char; 2]>,
}

impl Confirm {
    pub(crate) fn new(title: &str, message: String, kind: ConfirmKind) -> Confirm {
        Confirm::with_verb(title, message, "delete", kind)
    }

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
            keys: None,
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

    /// Replace the default Enter/y and n with letters that name the choices.
    pub(crate) fn with_key_choices(mut self, first: char, second: char) -> Confirm {
        self.keys = Some([first, second]);
        self
    }

    pub(crate) fn kind(&self) -> ConfirmKind {
        self.kind.clone()
    }

    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    pub(crate) fn handle_key(&self, key: KeyEvent) -> Option<ConfirmEvent> {
        if let Some([first, second]) = self.keys {
            if key.code == KeyCode::Esc {
                return Some(ConfirmEvent::Cancel);
            }
            let KeyCode::Char(character) = key.code else {
                return None;
            };
            if character.eq_ignore_ascii_case(&first) {
                return Some(ConfirmEvent::Confirmed);
            }
            if character.eq_ignore_ascii_case(&second) {
                return Some(ConfirmEvent::Alternate);
            }
            return None;
        }
        match key.code {
            KeyCode::Enter | KeyCode::Char('y' | 'Y') => Some(ConfirmEvent::Confirmed),
            KeyCode::Esc => Some(ConfirmEvent::Cancel),
            KeyCode::Char('n' | 'N') if self.alternate.is_some() => Some(ConfirmEvent::Alternate),
            KeyCode::Char('n' | 'N') => Some(ConfirmEvent::Cancel),
            _ => None,
        }
    }

    pub(crate) fn alternate_kind(&self) -> Option<ConfirmKind> {
        self.alternate
            .as_ref()
            .map(|alternate| alternate.kind.clone())
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let confirm = key_label(KEYS, "confirm");
        let second = key_label(KEYS, "second choice or cancel");
        let cancel = key_label(KEYS, "cancel");
        let hint = match (&self.alternate, self.keys) {
            (Some(alternate), Some([first, second])) => format!(
                "{first} {} · {second} {} · {cancel} cancel",
                self.verb, alternate.verb
            ),
            (Some(alternate), None) => format!(
                "{confirm} {} · {second} {} · {cancel} cancel",
                self.verb, alternate.verb
            ),
            (None, _) => format!("{confirm} {} · {cancel}/{second} cancel", self.verb),
        };
        let popup_width = area.width.saturating_sub(4).clamp(1, 70);
        let inner_width = popup_width.saturating_sub(2).max(1);
        let message_lines = indent_wrapped(self.message(), inner_width);
        let hint_lines = indent_wrapped(&hint, inner_width);
        let content_rows = message_lines.len() + 1 + hint_lines.len();
        let height = u16::try_from(content_rows)
            .unwrap_or(u16::MAX)
            .saturating_add(2);
        let popup = centred_popup(area, 70, height);
        super::clear(frame, popup);
        theme::fill(frame, popup, theme);
        let mut lines = message_lines;
        lines.push(Line::raw(""));
        lines.extend(hint_lines);
        frame.render_widget(
            Paragraph::new(Text::from(lines)).style(theme.base()).block(
                Block::bordered()
                    .title(format!(" {} ", self.title))
                    .style(theme.base()),
            ),
            popup,
        );
    }
}

/// Wrap each line of `text` to `width` with the same one-column indent.
fn indent_wrapped(text: &str, width: u16) -> Vec<Line<'static>> {
    let content_width = width.saturating_sub(1).max(1);
    let mut lines = Vec::new();
    for source in text.lines() {
        for mut line in wrap_text(Text::raw(source.to_string()), content_width).lines {
            line.spans.insert(0, Span::raw(" "));
            lines.push(line);
        }
    }
    lines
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
    fn custom_keys_name_the_two_choices() {
        let confirm = Confirm::with_alternate(
            "Change provider",
            "Keep or replace?".to_string(),
            "keep params",
            ConfirmKind::ChangeTarget {
                chat_id: 3,
                provider: "openai".to_string(),
                model: "gpt-6.2-sol".to_string(),
                replace_params: false,
            },
            "replace with defaults",
            ConfirmKind::ChangeTarget {
                chat_id: 3,
                provider: "openai".to_string(),
                model: "gpt-6.2-sol".to_string(),
                replace_params: true,
            },
        )
        .with_key_choices('k', 'r');
        assert_eq!(
            confirm.handle_key(key(KeyCode::Char('k'))),
            Some(ConfirmEvent::Confirmed)
        );
        assert_eq!(
            confirm.handle_key(key(KeyCode::Char('r'))),
            Some(ConfirmEvent::Alternate)
        );
        assert_eq!(
            confirm.handle_key(key(KeyCode::Enter)),
            None,
            "Enter must not pick either choice"
        );
        assert_eq!(
            confirm.handle_key(key(KeyCode::Esc)),
            Some(ConfirmEvent::Cancel)
        );
        let screen = draw(&confirm, 80, 24);
        assert!(screen.contains("k keep params"), "screen:\n{screen}");
        assert!(
            screen.contains("r replace with defaults"),
            "screen:\n{screen}"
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
        assert!(
            screen.contains("The whole conversation"),
            "screen:\n{screen}"
        );
        assert!(screen.contains("cannot be recovered."), "screen:\n{screen}");
        assert!(screen.contains("Enter/y delete"), "screen:\n{screen}");
    }

    #[test]
    fn every_message_line_uses_the_same_indent() {
        let confirm = Confirm::new(
            "Delete chat",
            "Delete \"Chat\"?\nThis removes 1 message and 1 exchange.".to_string(),
            ConfirmKind::DeleteChat(7),
        );
        let screen = draw(&confirm, 80, 24);
        assert!(screen.contains("│ Delete \"Chat\"?"), "screen:\n{screen}");
        assert!(
            screen.contains("│ This removes 1 message and 1 exchange."),
            "screen:\n{screen}"
        );
    }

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

    #[test]
    fn every_listed_key_is_handled() {
        for (label, _) in KEYS {
            for event in crate::tui::screens::key_events_for_label(label) {
                let confirm = Confirm::new(
                    "Delete chat",
                    "Delete?".to_string(),
                    ConfirmKind::DeleteChat(7),
                );
                let handled = match event.code {
                    KeyCode::Enter => confirm.handle_key(event) == Some(ConfirmEvent::Confirmed),
                    KeyCode::Esc => confirm.handle_key(event) == Some(ConfirmEvent::Cancel),
                    KeyCode::Char('y') => {
                        confirm.handle_key(event) == Some(ConfirmEvent::Confirmed)
                    }
                    KeyCode::Char('n') => confirm.handle_key(event) == Some(ConfirmEvent::Cancel),
                    _ => false,
                };
                assert!(handled, "{label}: {event:?}");
            }
        }
    }
}
