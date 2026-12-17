//! The code-block pick list for a message with several blocks.

use std::cell::Cell;

use ratatui::Frame;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};

use super::super::markdown::CodeBlock;
use super::super::theme::{self, Theme};
use super::text_input::centred_popup;
use super::{WHEEL_ROWS, wrapped_keys_hint};

pub(crate) const KEYS: &[(&str, &str)] = &[
    ("↑/↓", "select"),
    ("Enter", "copy block"),
    ("1–9", "copy that block"),
    ("Esc", "close"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CodeBlocksEvent {
    Cancel,
    Copy(String),
}

pub(crate) struct CodeBlocks {
    blocks: Vec<CodeBlock>,
    selected: usize,
    scroll: Cell<usize>,
    visible_rows: Cell<usize>,
    list_area: Cell<Rect>,
    list_offset: Cell<usize>,
}

impl CodeBlocks {
    pub(crate) fn new(blocks: Vec<CodeBlock>) -> CodeBlocks {
        CodeBlocks {
            blocks,
            selected: 0,
            scroll: Cell::new(0),
            visible_rows: Cell::new(1),
            list_area: Cell::new(Rect::default()),
            list_offset: Cell::new(0),
        }
    }

    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Option<CodeBlocksEvent> {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || key.modifiers.contains(KeyModifiers::ALT)
        {
            return None;
        }
        match key.code {
            KeyCode::Esc => Some(CodeBlocksEvent::Cancel),
            KeyCode::Enter => self.copy_selected(),
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                self.keep_selection_visible();
                None
            }
            KeyCode::Down => {
                if self.selected + 1 < self.blocks.len() {
                    self.selected += 1;
                }
                self.keep_selection_visible();
                None
            }
            KeyCode::Char(character) => {
                let number = character.to_digit(10)?;
                if !(1..=9).contains(&number) {
                    return None;
                }
                let index = usize::try_from(number - 1).ok()?;
                self.blocks
                    .get(index)
                    .map(|block| CodeBlocksEvent::Copy(block.text.clone()))
            }
            _ => None,
        }
    }

    pub(crate) fn handle_mouse(
        &mut self,
        mouse: MouseEvent,
        area: Rect,
    ) -> Option<CodeBlocksEvent> {
        let popup = self.popup_rect(area);
        let point = Position::new(mouse.column, mouse.row);
        if !popup.contains(point) {
            return (mouse.kind == MouseEventKind::Down(MouseButton::Left))
                .then_some(CodeBlocksEvent::Cancel);
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => self.scroll_rows(-(WHEEL_ROWS as isize)),
            MouseEventKind::ScrollDown => self.scroll_rows(WHEEL_ROWS as isize),
            MouseEventKind::Down(MouseButton::Left) => {
                let index = self.row_at(point)?;
                if index == self.selected {
                    return self
                        .blocks
                        .get(index)
                        .map(|block| CodeBlocksEvent::Copy(block.text.clone()));
                }
                self.selected = index;
                self.keep_selection_visible();
            }
            _ => {}
        }
        None
    }

    fn copy_selected(&self) -> Option<CodeBlocksEvent> {
        self.blocks
            .get(self.selected)
            .map(|block| CodeBlocksEvent::Copy(block.text.clone()))
    }

    fn scroll_rows(&self, delta: isize) {
        let visible = self.visible_rows.get().max(1);
        let max_top = self.blocks.len().saturating_sub(visible);
        let current = self.scroll.get();
        let next = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs())
        } else {
            current
                .saturating_add(usize::try_from(delta).unwrap_or(0))
                .min(max_top)
        };
        self.scroll.set(next);
    }

    fn keep_selection_visible(&self) {
        let visible = self.visible_rows.get().max(1);
        let mut top = self.scroll.get();
        if self.selected < top {
            top = self.selected;
        }
        if self.selected >= top.saturating_add(visible) {
            top = self.selected + 1 - visible;
        }
        self.scroll.set(top);
    }

    fn row_at(&self, point: Position) -> Option<usize> {
        let area = self.list_area.get();
        if !area.contains(point) {
            return None;
        }
        let index = self.list_offset.get() + usize::from(point.y - area.y);
        (index < self.blocks.len()).then_some(index)
    }

    fn popup_rect(&self, area: Rect) -> Rect {
        let width = area.width.saturating_sub(4).clamp(1, 80);
        let inner_width = width.saturating_sub(2).max(1);
        let hint_rows =
            u16::try_from(wrapped_keys_hint(KEYS, inner_width).lines.len()).unwrap_or(u16::MAX);
        let rows = u16::try_from(self.blocks.len()).unwrap_or(u16::MAX);
        let height = rows
            .saturating_add(hint_rows)
            .saturating_add(2)
            .min(area.height.saturating_sub(2).max(1));
        centred_popup(area, width, height)
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let popup = self.popup_rect(area);
        super::clear(frame, popup);
        theme::fill(frame, popup, theme);
        let block = Block::bordered().title(" Code blocks ").style(theme.base());
        let inner = block.inner(popup);
        frame.render_widget(block, popup);
        if inner.height == 0 {
            return;
        }
        let hint = wrapped_keys_hint(KEYS, inner.width);
        let hint_rows = u16::try_from(hint.lines.len()).unwrap_or(u16::MAX);
        let sections =
            Layout::vertical([Constraint::Min(1), Constraint::Length(hint_rows)]).split(inner);
        self.draw_rows(frame, sections[0], theme);
        frame.render_widget(Paragraph::new(hint).style(theme.muted()), sections[1]);
    }

    fn draw_rows(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        self.list_area.set(area);
        let rows = usize::from(area.height).max(1);
        self.visible_rows.set(rows);
        let max_top = self.blocks.len().saturating_sub(rows);
        let top = self.scroll.get().min(max_top);
        self.scroll.set(top);
        self.list_offset.set(top);
        let items = self
            .blocks
            .iter()
            .enumerate()
            .skip(top)
            .take(rows)
            .map(|(index, block)| {
                let prefix = format!(" {} {}  ", index + 1, block.language_label());
                let used = Span::raw(prefix.as_str()).width();
                let available = usize::from(area.width).saturating_sub(used);
                let preview = truncate_to_width(block.first_line(), available);
                ListItem::new(Line::from(vec![
                    Span::styled(prefix, theme.muted()),
                    Span::raw(preview),
                ]))
            })
            .collect::<Vec<_>>();
        let mut state = ListState::default();
        let selected = self.selected.checked_sub(top).filter(|index| *index < rows);
        state.select(selected);
        frame.render_stateful_widget(
            List::new(items)
                .style(theme.base())
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED)),
            area,
            &mut state,
        );
    }
}

fn truncate_to_width(text: &str, width: usize) -> String {
    if Span::raw(text).width() <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut clipped = String::new();
    let mut used = 0;
    for character in text.chars() {
        let character_width = Span::raw(character.to_string()).width();
        if used + character_width + 1 > width {
            break;
        }
        clipped.push(character);
        used += character_width;
    }
    clipped.push('…');
    clipped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks() -> Vec<CodeBlock> {
        vec![
            CodeBlock {
                language: "rust".to_string(),
                text: "fn main() {}".to_string(),
            },
            CodeBlock {
                language: String::new(),
                text: "second".to_string(),
            },
        ]
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn digits_copy_the_matching_block() {
        let mut picker = CodeBlocks::new(blocks());
        assert_eq!(
            picker.handle_key(key(KeyCode::Char('2'))),
            Some(CodeBlocksEvent::Copy("second".to_string()))
        );
        assert_eq!(picker.handle_key(key(KeyCode::Char('9'))), None);
        assert_eq!(picker.handle_key(key(KeyCode::Char('x'))), None);
    }

    #[test]
    fn arrows_move_and_enter_copies_the_selected_block() {
        let mut picker = CodeBlocks::new(blocks());
        assert_eq!(picker.handle_key(key(KeyCode::Down)), None);
        assert_eq!(
            picker.handle_key(key(KeyCode::Enter)),
            Some(CodeBlocksEvent::Copy("second".to_string()))
        );
        assert_eq!(picker.handle_key(key(KeyCode::Up)), None);
        assert_eq!(
            picker.handle_key(key(KeyCode::Enter)),
            Some(CodeBlocksEvent::Copy("fn main() {}".to_string()))
        );
    }

    #[test]
    fn esc_cancels_and_every_listed_key_is_handled() {
        let mut picker = CodeBlocks::new(blocks());
        assert_eq!(
            picker.handle_key(key(KeyCode::Esc)),
            Some(CodeBlocksEvent::Cancel)
        );
        for (label, _) in KEYS {
            for event in super::super::key_events_for_label(label) {
                let nine = (0..9)
                    .map(|index| CodeBlock {
                        language: String::new(),
                        text: format!("block {index}"),
                    })
                    .collect();
                let mut picker = CodeBlocks::new(nine);
                match event.code {
                    KeyCode::Up => {
                        picker.selected = 1;
                        assert_eq!(picker.handle_key(event), None);
                        assert_eq!(picker.selected, 0, "{label}: {event:?}");
                    }
                    KeyCode::Down => {
                        assert_eq!(picker.handle_key(event), None);
                        assert_eq!(picker.selected, 1, "{label}: {event:?}");
                    }
                    KeyCode::Enter | KeyCode::Esc => {
                        assert!(picker.handle_key(event).is_some(), "{label}: {event:?}");
                    }
                    KeyCode::Char(_) => {
                        assert!(picker.handle_key(event).is_some(), "{label}: {event:?}");
                    }
                    _ => panic!("{label}: unexpected key {event:?}"),
                }
            }
        }
    }

    #[test]
    fn a_click_outside_cancels_and_a_click_on_a_row_selects_then_copies() {
        use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

        let area = Rect::new(0, 0, 80, 24);
        let mut picker = CodeBlocks::new(blocks());
        let outside = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(
            picker.handle_mouse(outside, area),
            Some(CodeBlocksEvent::Cancel)
        );
        let popup = picker.popup_rect(area);
        picker
            .list_area
            .set(Rect::new(popup.x + 1, popup.y + 1, 40, 2));
        picker.list_offset.set(0);
        let second_row = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: popup.x + 2,
            row: popup.y + 2,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(picker.handle_mouse(second_row, area), None);
        assert_eq!(picker.selected, 1);
        assert_eq!(
            picker.handle_mouse(second_row, area),
            Some(CodeBlocksEvent::Copy("second".to_string()))
        );
    }

    #[test]
    fn rows_show_the_number_language_and_first_line() {
        let picker = CodeBlocks::new(blocks());
        let backend = ratatui::backend::TestBackend::new(120, 40);
        let mut terminal = ratatui::Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
        terminal
            .draw(|frame| picker.draw(frame, frame.area(), Theme::Dark))
            .unwrap_or_else(|error| panic!("failed to draw the picker: {error}"));
        let screen = terminal.backend().to_string();
        assert!(screen.contains("1 rust  fn main() {}"), "screen:\n{screen}");
        assert!(screen.contains("2 text  second"), "screen:\n{screen}");
    }
}
