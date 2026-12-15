//! The command palette: every action, filtered as you type.
//!
//! The palette is pure state. It returns the chosen [`Action`] and lets the app
//! close the screen and run it; it must not change any other state.

use std::cell::Cell;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use super::super::action::Action;
use super::super::keymap;
use super::super::theme::{self, Theme};
use super::text_input::centred_popup;
use super::{WHEEL_ROWS, keys_hint};

/// What the user chose in the palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaletteEvent {
    /// Esc: close without running anything.
    Cancel,
    /// Run this command.
    Run(Action),
}

/// The keys the palette handles itself.
pub(crate) const KEYS: &[(&str, &str)] = &[
    ("type", "filter commands"),
    ("Backspace", "delete a character"),
    ("↑/↓", "move selection"),
    ("Enter", "run the command"),
    ("Esc", "close"),
];

/// The palette's filter text and selection.
pub(crate) struct Palette {
    query: String,
    selected: usize,
    /// The command rows as the last draw placed them, for clicks.
    list_area: Cell<Rect>,
    list_offset: Cell<usize>,
}

impl Palette {
    /// Start with no filter and the first command selected.
    pub(crate) fn new() -> Palette {
        Palette {
            query: String::new(),
            selected: 0,
            list_area: Cell::new(Rect::default()),
            list_offset: Cell::new(0),
        }
    }

    /// The commands matching the current filter.
    pub(crate) fn visible(&self) -> Vec<Action> {
        let query = self.query.trim().to_lowercase();
        Action::all()
            .iter()
            .copied()
            .filter(|action| {
                query.is_empty()
                    || action.title().to_lowercase().contains(&query)
                    || keymap::labels(*action).to_lowercase().contains(&query)
            })
            .collect()
    }

    /// Apply one key press, or return what the user chose.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Option<PaletteEvent> {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return None;
        }
        match key.code {
            KeyCode::Esc => Some(PaletteEvent::Cancel),
            KeyCode::Enter => self
                .visible()
                .get(self.selected)
                .copied()
                .map(PaletteEvent::Run),
            KeyCode::Char(character) => {
                self.query.push(character);
                self.selected = 0;
                None
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.selected = 0;
                None
            }
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                None
            }
            KeyCode::Down => {
                let last = self.visible().len().saturating_sub(1);
                self.selected = self.selected.saturating_add(1).min(last);
                None
            }
            _ => None,
        }
    }

    /// Apply one mouse event over `area`, or return what the user chose.
    ///
    /// The wheel moves the selection; a click selects the row under the pointer
    /// and a click on that same row runs it, as Enter does.
    pub(crate) fn handle_mouse(&mut self, mouse: MouseEvent, area: Rect) -> Option<PaletteEvent> {
        let popup = centred_popup(area, 70, 24);
        let point = Position::new(mouse.column, mouse.row);
        if !popup.contains(point) {
            return None;
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.selected = self.selected.saturating_sub(WHEEL_ROWS);
            }
            MouseEventKind::ScrollDown => {
                let last = self.visible().len().saturating_sub(1);
                self.selected = self.selected.saturating_add(WHEEL_ROWS).min(last);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let index = self.row_at(point)?;
                if index == self.selected {
                    return self.visible().get(index).copied().map(PaletteEvent::Run);
                }
                self.selected = index;
            }
            _ => {}
        }
        None
    }

    /// The command row under `point`, from the rows the last draw showed.
    fn row_at(&self, point: Position) -> Option<usize> {
        let area = self.list_area.get();
        if !area.contains(point) {
            return None;
        }
        let index = self.list_offset.get() + usize::from(point.y - area.y);
        (index < self.visible().len()).then_some(index)
    }

    /// Draw the palette centred on `area`.
    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let popup = centred_popup(area, 70, 24);
        super::clear(frame, popup);
        theme::fill(frame, popup, theme);
        let block = Block::bordered()
            .title(" Command palette ")
            .style(theme.base());
        let inner = block.inner(popup);
        frame.render_widget(block, popup);
        if inner.height < 3 {
            return;
        }

        let rows = Layout::vertical([
            Constraint::Length(1), // filter
            Constraint::Min(1),    // commands
            Constraint::Length(1), // hints
        ])
        .split(inner);

        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("> ", theme.accent()),
                Span::raw(self.query.clone()),
            ]))
            .style(theme.base()),
            rows[0],
        );

        self.draw_commands(frame, rows[1], theme);

        frame.render_widget(
            Paragraph::new(format!(" {}", keys_hint(KEYS))).style(theme.muted()),
            rows[2],
        );
    }

    /// Draw the matching commands with the selection highlighted.
    fn draw_commands(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        self.list_area.set(area);
        let visible = self.visible();
        if visible.is_empty() {
            self.list_offset.set(0);
            frame.render_widget(
                Paragraph::new("No matching commands").style(theme.muted()),
                area,
            );
            return;
        }
        let items = visible
            .iter()
            .map(|action| {
                ListItem::new(Line::from(vec![
                    Span::styled(format!(" {:<12}", keymap::labels(*action)), theme.muted()),
                    Span::raw(action.title()),
                ]))
            })
            .collect::<Vec<_>>();
        let mut state = ListState::default();
        state.select(Some(self.selected.min(visible.len() - 1)));
        frame.render_stateful_widget(
            List::new(items)
                .style(theme.base())
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED)),
            area,
            &mut state,
        );
        self.list_offset.set(state.offset());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn type_text(palette: &mut Palette, text: &str) {
        for character in text.chars() {
            palette.handle_key(key(KeyCode::Char(character)));
        }
    }

    #[test]
    fn lists_every_action_when_empty() {
        let palette = Palette::new();
        assert_eq!(palette.visible().len(), Action::all().len());
    }

    #[test]
    fn every_action_is_reachable_from_the_palette() {
        for &action in Action::all() {
            let mut palette = Palette::new();
            type_text(&mut palette, action.title());
            let visible = palette.visible();
            assert!(
                visible.contains(&action),
                "the palette filter `{}` hides {action:?}",
                action.title()
            );
            let index = visible
                .iter()
                .position(|candidate| *candidate == action)
                .unwrap_or(0);
            palette.selected = index;
            assert_eq!(
                palette.handle_key(key(KeyCode::Enter)),
                Some(PaletteEvent::Run(action))
            );
        }
    }

    #[test]
    fn the_filter_narrows_the_list_and_enter_runs_the_choice() {
        let mut palette = Palette::new();
        type_text(&mut palette, "sidebar");
        assert_eq!(palette.visible(), vec![Action::ToggleSidebar]);
        assert_eq!(
            palette.handle_key(key(KeyCode::Enter)),
            Some(PaletteEvent::Run(Action::ToggleSidebar))
        );
    }

    #[test]
    fn escape_cancels_and_enter_with_no_match_does_nothing() {
        let mut palette = Palette::new();
        assert_eq!(
            palette.handle_key(key(KeyCode::Esc)),
            Some(PaletteEvent::Cancel)
        );

        type_text(&mut palette, "zzzzzz");
        assert!(palette.visible().is_empty());
        assert_eq!(palette.handle_key(key(KeyCode::Enter)), None);
    }

    #[test]
    fn every_listed_key_is_handled() {
        for (label, _) in KEYS {
            for event in crate::tui::screens::key_events_for_label(label) {
                let mut palette = Palette::new();
                let handled = match event.code {
                    KeyCode::Char(_) => {
                        palette.handle_key(event);
                        !palette.query.is_empty()
                    }
                    KeyCode::Backspace => {
                        palette.query = "x".to_string();
                        palette.handle_key(event);
                        palette.query.is_empty()
                    }
                    KeyCode::Up => {
                        palette.selected = 1;
                        palette.handle_key(event);
                        palette.selected == 0
                    }
                    KeyCode::Down => {
                        palette.handle_key(event);
                        palette.selected == 1
                    }
                    KeyCode::Enter | KeyCode::Esc => palette.handle_key(event).is_some(),
                    _ => false,
                };
                assert!(handled, "{label}: {event:?}");
            }
        }
    }
}
