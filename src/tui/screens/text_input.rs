//! Single-line text input used by small dialogs.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Text};
use ratatui::widgets::{Block, Paragraph};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::super::theme::{self, Theme};
use super::wrapped_keys_hint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextPurpose {
    RenameChat,
    /// Point the open chat at this file; empty clears the prompt.
    PromptFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TextEvent {
    Cancel,
    Submit(String),
}

/// The keys the text input dialog handles itself.
pub(crate) const KEYS: &[(&str, &str)] = &[
    ("type", "edit"),
    ("←/→ Home/End", "move cursor"),
    ("Backspace/Delete", "delete"),
    ("Tab", "complete path"),
    ("Enter", "save"),
    ("Esc", "cancel"),
];

/// One editable line, with the cursor kept on a character boundary.
pub(crate) struct TextInput {
    title: String,
    value: Vec<char>,
    cursor: usize,
    purpose: TextPurpose,
}

impl TextInput {
    pub(crate) fn new(title: &str, value: &str, purpose: TextPurpose) -> TextInput {
        let value: Vec<char> = value.chars().collect();
        TextInput {
            title: title.to_string(),
            cursor: value.len(),
            value,
            purpose,
        }
    }

    pub(crate) fn purpose(&self) -> TextPurpose {
        self.purpose
    }

    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Option<TextEvent> {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || key.modifiers.contains(KeyModifiers::ALT)
        {
            return None;
        }
        match key.code {
            KeyCode::Enter => Some(TextEvent::Submit(self.value.iter().collect())),
            KeyCode::Esc => Some(TextEvent::Cancel),
            KeyCode::Tab if self.purpose == TextPurpose::PromptFile => {
                self.complete();
                None
            }
            KeyCode::Char(character) => {
                self.value.insert(self.cursor, character);
                self.cursor += 1;
                None
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.value.remove(self.cursor);
                None
            }
            KeyCode::Delete if self.cursor < self.value.len() => {
                self.value.remove(self.cursor);
                None
            }
            KeyCode::Left if self.cursor > 0 => {
                self.cursor -= 1;
                None
            }
            KeyCode::Right if self.cursor < self.value.len() => {
                self.cursor += 1;
                None
            }
            KeyCode::Home => {
                self.cursor = 0;
                None
            }
            KeyCode::End => {
                self.cursor = self.value.len();
                None
            }
            _ => None,
        }
    }

    fn complete(&mut self) {
        let text: String = self.value.iter().collect();
        let completion = super::attach_path::complete_path(&text);
        if completion.value == text {
            return;
        }
        self.value = completion.value.chars().collect();
        self.cursor = self.value.len();
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let width = area.width.saturating_sub(4).clamp(1, 80);
        let inner_width = width.saturating_sub(2).max(1);
        let hint = wrapped_keys_hint(KEYS, inner_width);
        let hint_rows = u16::try_from(hint.lines.len()).unwrap_or(u16::MAX);
        let popup = centred_popup(area, 80, hint_rows.saturating_add(4));
        let text = self.value.iter().collect::<String>();
        super::clear(frame, popup);
        theme::fill(frame, popup, theme);
        let mut lines = vec![Line::raw(format!(" {text}")), Line::raw("")];
        lines.extend(hint.lines);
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

/// A centred popup, at most `width` and `height` cells inside `area`.
pub(crate) fn centred_popup(area: Rect, width: u16, height: u16) -> Rect {
    let width = area.width.saturating_sub(4).min(width).max(1);
    let height = area.height.saturating_sub(2).min(height).max(1);
    let rows = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(height),
        Constraint::Fill(1),
    ])
    .split(area);
    let Some(row) = rows.get(1).copied() else {
        return area;
    };
    let columns = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(width),
        Constraint::Fill(1),
    ])
    .split(row);
    columns.get(1).copied().unwrap_or(area)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn edits_at_the_cursor() {
        let mut input = TextInput::new("Rename chat", "ab", TextPurpose::RenameChat);
        input.handle_key(key(KeyCode::Left));
        input.handle_key(key(KeyCode::Char('X')));
        input.handle_key(key(KeyCode::End));
        input.handle_key(key(KeyCode::Backspace));

        assert_eq!(
            input.handle_key(key(KeyCode::Enter)),
            Some(TextEvent::Submit("aX".to_string()))
        );
    }

    #[test]
    fn tab_completes_a_prompt_file_path() {
        let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(directory.path().join("system.md"), "x")
            .unwrap_or_else(|error| panic!("{error}"));
        let start = format!("{}/sys", directory.path().display());

        let mut input = TextInput::new("System prompt file", &start, TextPurpose::PromptFile);
        input.handle_key(key(KeyCode::Tab));

        assert_eq!(
            input.handle_key(key(KeyCode::Enter)),
            Some(TextEvent::Submit(format!(
                "{}/system.md",
                directory.path().display()
            )))
        );
    }

    #[test]
    fn tab_leaves_a_rename_alone() {
        let mut input = TextInput::new("Rename chat", "ab", TextPurpose::RenameChat);
        input.handle_key(key(KeyCode::Tab));
        assert_eq!(
            input.handle_key(key(KeyCode::Enter)),
            Some(TextEvent::Submit("ab".to_string()))
        );
    }

    #[test]
    fn esc_cancels_and_ctrl_keys_are_left_to_the_app() {
        let mut input = TextInput::new("Rename chat", "ab", TextPurpose::RenameChat);
        assert_eq!(input.handle_key(key(KeyCode::Esc)), Some(TextEvent::Cancel));

        let ctrl = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert_eq!(input.handle_key(ctrl), None);
        assert_eq!(
            input.handle_key(key(KeyCode::Enter)),
            Some(TextEvent::Submit("ab".to_string()))
        );
    }

    #[test]
    fn every_listed_key_is_handled() {
        for (label, _) in KEYS {
            for event in crate::tui::screens::key_events_for_label(label) {
                let mut input = TextInput::new("Test", "ab", TextPurpose::RenameChat);
                let handled = match event.code {
                    KeyCode::Char(_) => {
                        input.handle_key(event);
                        input.value.len() == 3
                    }
                    KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End => {
                        if matches!(event.code, KeyCode::Right | KeyCode::End) {
                            input.cursor = 0;
                        }
                        let before = input.cursor;
                        input.handle_key(event);
                        input.cursor != before
                    }
                    KeyCode::Backspace => {
                        input.handle_key(event);
                        input.value.len() == 1
                    }
                    KeyCode::Delete => {
                        input.handle_key(key(KeyCode::Home));
                        input.handle_key(event);
                        input.value.len() == 1
                    }
                    KeyCode::Tab => {
                        let directory =
                            tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
                        std::fs::write(directory.path().join("system.md"), "x")
                            .unwrap_or_else(|error| panic!("{error}"));
                        let start = format!("{}/sys", directory.path().display());
                        let mut path =
                            TextInput::new("System prompt file", &start, TextPurpose::PromptFile);
                        path.handle_key(event);
                        path.value.len() > start.len()
                    }
                    KeyCode::Enter | KeyCode::Esc => input.handle_key(event).is_some(),
                    _ => false,
                };
                assert!(handled, "{label}: {event:?}");
            }
        }
    }
}
