//! The command palette: every action, filtered as you type.
//! Pure state: returns the chosen [`Action`] and lets the app close the screen
//! and run it; it must not change any other state.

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
use super::{WHEEL_ROWS, wrapped_keys_hint};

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

pub(crate) struct Palette {
    query: String,
    selected: usize,
    /// The first command row shown; the wheel moves it without the highlight.
    scroll: Cell<usize>,
    /// How many command rows fit, reported by the latest draw.
    visible_rows: Cell<usize>,
    /// The command rows as the last draw placed them, for clicks.
    list_area: Cell<Rect>,
    list_offset: Cell<usize>,
}

impl Palette {
    pub(crate) fn new() -> Palette {
        Palette {
            query: String::new(),
            selected: 0,
            scroll: Cell::new(0),
            visible_rows: Cell::new(1),
            list_area: Cell::new(Rect::default()),
            list_offset: Cell::new(0),
        }
    }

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
                self.keep_selection_visible();
                None
            }
            KeyCode::Backspace => {
                self.query.pop();
                self.selected = 0;
                self.keep_selection_visible();
                None
            }
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                self.keep_selection_visible();
                None
            }
            KeyCode::Down => {
                let last = self.visible().len().saturating_sub(1);
                self.selected = self.selected.saturating_add(1).min(last);
                self.keep_selection_visible();
                None
            }
            _ => None,
        }
    }

    /// The wheel scrolls the rows without moving the highlight; a click selects
    /// the row under the pointer and a click on that same row runs it, as Enter
    /// does. A left click outside the pop-up cancels, as Esc does.
    pub(crate) fn handle_mouse(&mut self, mouse: MouseEvent, area: Rect) -> Option<PaletteEvent> {
        let popup = centred_popup(area, 70, 24);
        let point = Position::new(mouse.column, mouse.row);
        if !popup.contains(point) {
            return (mouse.kind == MouseEventKind::Down(MouseButton::Left))
                .then_some(PaletteEvent::Cancel);
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => self.scroll_rows(-(WHEEL_ROWS as isize)),
            MouseEventKind::ScrollDown => self.scroll_rows(WHEEL_ROWS as isize),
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

    fn scroll_rows(&self, delta: isize) {
        let visible = self.visible_rows.get().max(1);
        let max_top = self.visible().len().saturating_sub(visible);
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
        (index < self.visible().len()).then_some(index)
    }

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

        let hint = wrapped_keys_hint(KEYS, inner.width);
        let hint_rows = u16::try_from(hint.lines.len()).unwrap_or(u16::MAX);
        let rows = Layout::vertical([
            Constraint::Length(1),         // filter
            Constraint::Min(1),            // commands
            Constraint::Length(hint_rows), // hints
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

        frame.render_widget(Paragraph::new(hint).style(theme.muted()), rows[2]);
    }

    fn draw_commands(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        self.list_area.set(area);
        let visible = self.visible();
        if visible.is_empty() {
            self.scroll.set(0);
            self.visible_rows.set(1);
            self.list_offset.set(0);
            frame.render_widget(
                Paragraph::new("No matching commands").style(theme.muted()),
                area,
            );
            return;
        }
        let rows = usize::from(area.height).max(1);
        self.visible_rows.set(rows);
        let max_top = visible.len().saturating_sub(rows);
        let top = self.scroll.get().min(max_top);
        self.scroll.set(top);
        self.list_offset.set(top);
        let key_width = visible
            .iter()
            .map(|action| Span::raw(keymap::labels(*action)).width())
            .max()
            .unwrap_or(0);
        let items = visible
            .iter()
            .skip(top)
            .take(rows)
            .map(|action| {
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!(" {:<key_width$}  ", keymap::labels(*action)),
                        theme.muted(),
                    ),
                    Span::raw(action.title()),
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

    fn render(palette: &Palette, width: u16, height: u16) -> String {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
        terminal
            .draw(|frame| palette.draw(frame, frame.area(), Theme::Dark))
            .unwrap_or_else(|error| panic!("failed to draw the palette: {error}"));
        terminal.backend().to_string()
    }

    #[test]
    fn every_command_row_has_a_gap_after_its_key() {
        let palette = Palette::new();
        let screen = render(&palette, 120, 40);
        let mut checked = 0;
        for line in screen.lines() {
            let Some(start) = line.find('│') else {
                continue;
            };
            let Some(end) = line.rfind('│') else {
                continue;
            };
            if end <= start {
                continue;
            }
            let inner = &line[start + '│'.len_utf8()..end];
            let Some(action) = Action::all()
                .iter()
                .copied()
                .filter(|action| inner.trim_end().ends_with(action.title()))
                .max_by_key(|action| action.title().len())
            else {
                continue;
            };
            let position = inner
                .rfind(action.title())
                .unwrap_or_else(|| panic!("missing title in {inner:?}"));
            let before = &inner[..position];
            assert!(
                before.ends_with("  "),
                "no gap before {:?} in {inner:?}",
                action.title()
            );
            checked += 1;
        }
        assert!(checked > 0, "no command rows were checked:\n{screen}");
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
    fn the_wheel_scrolls_the_commands_without_moving_the_selection() {
        let mut palette = Palette::new();
        render(&palette, 100, 24);
        palette.handle_mouse(
            MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: 50,
                row: 10,
                modifiers: KeyModifiers::NONE,
            },
            Rect::new(0, 0, 100, 24),
        );
        render(&palette, 100, 24);
        assert_eq!(palette.selected, 0);
        assert_eq!(palette.scroll.get(), WHEEL_ROWS);
        assert_eq!(palette.list_offset.get(), WHEEL_ROWS);
    }

    #[test]
    fn a_click_outside_closes_the_palette() {
        let mut palette = Palette::new();
        let event = palette.handle_mouse(
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: 0,
                row: 0,
                modifiers: KeyModifiers::NONE,
            },
            Rect::new(0, 0, 100, 24),
        );
        assert_eq!(event, Some(PaletteEvent::Cancel));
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
