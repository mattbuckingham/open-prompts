//! Target picker: config suggestions merged with live model lists.
//! Pure state: receives live lists from the event loop and returns the chosen
//! target; it must not perform HTTP itself.

use std::cell::Cell;
use std::collections::BTreeSet;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::target::Target;

use super::super::theme::{self, Theme};
use super::text_input::centred_popup;
use super::{WHEEL_ROWS, wrapped_keys_hint};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickerPurpose {
    /// Create a new chat with this target.
    NewChat,
    /// Change the open chat's target, keeping its history.
    ChangeTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PickerEvent {
    /// Esc: change nothing.
    Cancel,
    /// A validated `provider:model`.
    Target(String),
}

/// The keys the model picker handles itself.
pub(crate) const KEYS: &[(&str, &str)] = &[
    ("type", "filter"),
    ("Backspace", "delete"),
    ("↑/↓", "select"),
    ("Enter", "choose (or typed text)"),
    ("Esc", "cancel"),
];

pub(crate) struct ModelPicker {
    purpose: PickerPurpose,
    configured: BTreeSet<String>,
    recent: Vec<String>,
    entries: Vec<String>,
    query: String,
    selected: usize,
    /// The first entry row shown; the wheel moves it without the highlight.
    scroll: Cell<usize>,
    /// How many entry rows fit, reported by the latest draw.
    visible_rows: Cell<usize>,
    error: Option<String>,
    fetch_errors: Vec<String>,
    /// The entry rows as the last draw placed them, for clicks.
    entries_area: Cell<Rect>,
    entries_offset: Cell<usize>,
}

impl ModelPicker {
    /// Start with the recent targets, then the config suggestions without repeats.
    pub(crate) fn new(
        purpose: PickerPurpose,
        configured: BTreeSet<String>,
        recent: Vec<String>,
        suggestions: Vec<String>,
    ) -> ModelPicker {
        let mut unique_recent = Vec::new();
        for target in recent {
            push_unique(&mut unique_recent, target);
        }
        let mut entries: Vec<String> = Vec::new();
        for suggestion in suggestions {
            if !unique_recent.contains(&suggestion) {
                push_unique(&mut entries, suggestion);
            }
        }
        ModelPicker {
            purpose,
            configured,
            recent: unique_recent,
            entries,
            query: String::new(),
            selected: 0,
            scroll: Cell::new(0),
            visible_rows: Cell::new(1),
            error: None,
            fetch_errors: Vec::new(),
            entries_area: Cell::new(Rect::default()),
            entries_offset: Cell::new(0),
        }
    }

    pub(crate) fn purpose(&self) -> PickerPurpose {
        self.purpose
    }

    /// Merge one provider's live list in after the suggestions.
    ///
    /// Duplicates keep their first position, so the config order wins
    /// (PRODUCT_SPEC F5.1).
    pub(crate) fn add_live(&mut self, provider: &str, models: Vec<String>) {
        for model in models {
            let target = format!("{provider}:{model}");
            if !self.recent.contains(&target) {
                push_unique(&mut self.entries, target);
            }
        }
    }

    /// Show a provider's list failure without failing the picker.
    pub(crate) fn add_fetch_error(&mut self, provider: &str, message: &str) {
        self.fetch_errors.push(format!("{provider}: {message}"));
    }

    #[cfg(test)]
    pub(crate) fn contains(&self, entry: &str) -> bool {
        self.recent
            .iter()
            .chain(self.entries.iter())
            .any(|candidate| candidate == entry)
    }

    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Option<PickerEvent> {
        self.error = None;
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || key.modifiers.contains(KeyModifiers::ALT)
        {
            return None;
        }
        match key.code {
            KeyCode::Esc => Some(PickerEvent::Cancel),
            KeyCode::Enter => self.resolve(),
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
                if self.selected + 1 < self.visible().len() {
                    self.selected += 1;
                }
                self.keep_selection_visible();
                None
            }
            _ => None,
        }
    }

    /// The wheel scrolls the rows without moving the highlight; a click selects
    /// the entry under the pointer and a click on that same entry chooses it, as
    /// Enter does. A left click outside the pop-up cancels, as Esc does.
    pub(crate) fn handle_mouse(&mut self, mouse: MouseEvent, area: Rect) -> Option<PickerEvent> {
        let popup = centred_popup(area, 80, 20);
        let point = Position::new(mouse.column, mouse.row);
        if !popup.contains(point) {
            return (mouse.kind == MouseEventKind::Down(MouseButton::Left))
                .then_some(PickerEvent::Cancel);
        }
        self.error = None;
        match mouse.kind {
            MouseEventKind::ScrollUp => self.scroll_rows(-(WHEEL_ROWS as isize)),
            MouseEventKind::ScrollDown => self.scroll_rows(WHEEL_ROWS as isize),
            MouseEventKind::Down(MouseButton::Left) => {
                let index = self.row_at(point)?;
                if index == self.selected {
                    return self.resolve();
                }
                self.selected = index;
            }
            _ => {}
        }
        None
    }

    fn scroll_rows(&self, delta: isize) {
        let visible = self.visible_rows.get().max(1);
        let max_top = self.row_count().saturating_sub(visible);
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
        let heading = usize::from(self.has_recent_heading());
        let selected_row = self.selected + heading;
        let mut top = self.scroll.get();
        if selected_row < top {
            top = selected_row;
        }
        if selected_row >= top.saturating_add(visible) {
            top = selected_row + 1 - visible;
        }
        self.scroll.set(top);
    }

    fn row_at(&self, point: Position) -> Option<usize> {
        let area = self.entries_area.get();
        if !area.contains(point) {
            return None;
        }
        let row = self.entries_offset.get() + usize::from(point.y - area.y);
        let heading = usize::from(self.has_recent_heading());
        let index = row.checked_sub(heading)?;
        (index < self.visible().len()).then_some(index)
    }

    fn visible_recent(&self) -> Vec<&String> {
        let query = self.query.trim().to_lowercase();
        self.recent
            .iter()
            .filter(|entry| query.is_empty() || entry.to_lowercase().contains(&query))
            .collect()
    }

    fn visible_entries(&self) -> Vec<&String> {
        let query = self.query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|entry| query.is_empty() || entry.to_lowercase().contains(&query))
            .collect()
    }

    fn visible(&self) -> Vec<&String> {
        let mut visible = self.visible_recent();
        visible.extend(self.visible_entries());
        visible
    }

    fn has_recent_heading(&self) -> bool {
        !self.visible_recent().is_empty()
    }

    fn row_count(&self) -> usize {
        self.visible().len() + usize::from(self.has_recent_heading())
    }

    /// Enter takes the highlighted match, so a filter that names a target
    /// prefix (`anthropic:claude-son`) still picks the full ID under it. The
    /// typed text is used only when nothing matches: a value with a colon must
    /// then name a configured provider (F5.2).
    fn resolve(&mut self) -> Option<PickerEvent> {
        let visible = self.visible();
        if let Some(entry) = visible.get(self.selected) {
            return Some(PickerEvent::Target((*entry).clone()));
        }

        let query = self.query.trim().to_string();
        if query.is_empty() {
            self.error = Some("choose a model or type provider:model".to_string());
            return None;
        }
        match self.check_target(&query) {
            Ok(target) => Some(PickerEvent::Target(target)),
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// Validate a typed target without checking that the model exists.
    fn check_target(&self, text: &str) -> Result<String, String> {
        let target = Target::parse(text).map_err(|error| error.to_string())?;
        if !self.configured.contains(&target.provider) {
            return Err(format!("provider `{}` is not configured", target.provider));
        }
        Ok(target.to_string())
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let popup = centred_popup(area, 80, 20);
        super::clear(frame, popup);
        theme::fill(frame, popup, theme);
        let block = Block::bordered().title(match self.purpose {
            PickerPurpose::NewChat => " New chat target ",
            PickerPurpose::ChangeTarget => " Change target ",
        });
        let block = block.style(theme.base());
        let inner = block.inner(popup);
        frame.render_widget(block, popup);
        if inner.height < 3 {
            return;
        }

        let hint = wrapped_keys_hint(KEYS, inner.width);
        let hint_rows = u16::try_from(hint.lines.len()).unwrap_or(u16::MAX);
        let rows = Layout::vertical([
            Constraint::Length(1),         // filter
            Constraint::Min(1),            // entries
            Constraint::Length(3),         // fetch errors
            Constraint::Length(hint_rows), // hints
        ])
        .split(inner);

        self.draw_filter(frame, rows[0], theme);
        self.draw_entries(frame, rows[1], theme);

        let mut notes = self.fetch_errors.clone();
        if let Some(error) = &self.error {
            notes.push(error.clone());
        }
        frame.render_widget(
            Paragraph::new(notes.join("\n")).style(theme.error()),
            rows[2],
        );
        frame.render_widget(Paragraph::new(hint).style(theme.muted()), rows[3]);
    }

    fn draw_filter(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("> ", theme.accent()),
                Span::raw(self.query.clone()),
            ]))
            .style(theme.base()),
            area,
        );
    }

    fn draw_entries(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        self.entries_area.set(area);
        let visible = self.visible();
        let heading = usize::from(self.has_recent_heading());
        let total = visible.len() + heading;
        let rows = usize::from(area.height).max(1);
        self.visible_rows.set(rows);
        let (items, selected) = if visible.is_empty() {
            self.scroll.set(0);
            self.entries_offset.set(0);
            (Vec::new(), None)
        } else {
            let max_top = total.saturating_sub(rows);
            let top = self.scroll.get().min(max_top);
            self.scroll.set(top);
            self.entries_offset.set(top);
            let items = (top..total.min(top + rows))
                .map(|row| {
                    if heading == 1 && row == 0 {
                        ListItem::new(Line::styled(
                            "Recent",
                            theme.muted().add_modifier(Modifier::BOLD),
                        ))
                    } else {
                        ListItem::new(visible[row - heading].clone())
                    }
                })
                .collect::<Vec<_>>();
            let selected_row = self.selected + heading;
            let selected = selected_row.checked_sub(top).filter(|index| *index < rows);
            (items, selected)
        };
        let mut state = ListState::default();
        state.select(selected);
        frame.render_stateful_widget(
            List::new(items)
                .style(theme.base())
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
                .block(Block::default()),
            area,
            &mut state,
        );
    }
}

pub(crate) fn push_unique(entries: &mut Vec<String>, entry: String) {
    if !entries.contains(&entry) {
        entries.push(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured() -> BTreeSet<String> {
        BTreeSet::from(["anthropic".to_string(), "openai".to_string()])
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn type_text(picker: &mut ModelPicker, text: &str) {
        for character in text.chars() {
            picker.handle_key(key(KeyCode::Char(character)));
        }
    }

    #[test]
    fn live_models_merge_without_duplicates() {
        let mut picker = ModelPicker::new(
            PickerPurpose::NewChat,
            configured(),
            Vec::new(),
            vec![
                "anthropic:claude-opus-5-5".to_string(),
                "openai:gpt-6.2-sol".to_string(),
            ],
        );
        picker.add_live(
            "openai",
            vec!["gpt-6.2-sol".to_string(), "gpt-6.2-mini".to_string()],
        );

        let entries = &picker.entries;
        assert_eq!(
            entries,
            &[
                "anthropic:claude-opus-5-5",
                "openai:gpt-6.2-sol",
                "openai:gpt-6.2-mini"
            ]
        );
    }

    #[test]
    fn recent_targets_come_first_without_repeats_and_survive_filtering() {
        let mut picker = ModelPicker::new(
            PickerPurpose::NewChat,
            configured(),
            vec![
                "openai:gpt-6-luna".to_string(),
                "gemini:gemini-3.8-flash".to_string(),
            ],
            vec![
                "gemini:gemini-3.8-flash".to_string(),
                "openai:gpt-6-luna".to_string(),
                "openai:gpt-6-mini".to_string(),
            ],
        );
        picker.add_live(
            "openai",
            vec!["gpt-6-luna".to_string(), "gpt-6-sol".to_string()],
        );

        assert_eq!(
            picker.visible(),
            vec![
                "openai:gpt-6-luna",
                "gemini:gemini-3.8-flash",
                "openai:gpt-6-mini",
                "openai:gpt-6-sol",
            ]
        );
        assert_eq!(
            picker.handle_key(key(KeyCode::Enter)),
            Some(PickerEvent::Target("openai:gpt-6-luna".to_string()))
        );

        type_text(&mut picker, "openai:gpt");
        assert_eq!(
            picker.visible(),
            vec!["openai:gpt-6-luna", "openai:gpt-6-mini", "openai:gpt-6-sol"]
        );
    }

    #[test]
    fn a_click_maps_rows_past_the_recent_heading() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let mut picker = ModelPicker::new(
            PickerPurpose::NewChat,
            configured(),
            vec!["openai:gpt-6-luna".to_string()],
            vec![
                "openai:gpt-6-luna".to_string(),
                "anthropic:claude-opus-5-5".to_string(),
            ],
        );
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
        terminal
            .draw(|frame| picker.draw(frame, frame.area(), Theme::Dark))
            .unwrap_or_else(|error| panic!("failed to draw the picker: {error}"));

        let entries = picker.entries_area.get();
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: entries.x + 1,
            row: entries.y + 2,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(picker.handle_mouse(click, Rect::new(0, 0, 80, 24)), None);
        assert_eq!(picker.selected, 1);
        assert_eq!(
            picker.handle_mouse(click, Rect::new(0, 0, 80, 24)),
            Some(PickerEvent::Target("anthropic:claude-opus-5-5".to_string()))
        );
    }

    #[test]
    fn enter_chooses_the_highlighted_match_over_the_typed_filter() {
        let mut picker = ModelPicker::new(
            PickerPurpose::NewChat,
            configured(),
            Vec::new(),
            vec![
                "anthropic:claude-opus-5-5".to_string(),
                "openai:gpt-6.2-sol".to_string(),
            ],
        );
        type_text(&mut picker, "anthropic:claude");
        assert_eq!(
            picker.handle_key(key(KeyCode::Enter)),
            Some(PickerEvent::Target("anthropic:claude-opus-5-5".to_string()))
        );
    }

    #[test]
    fn typed_target_needs_a_configured_provider() {
        let mut picker =
            ModelPicker::new(PickerPurpose::NewChat, configured(), Vec::new(), Vec::new());
        type_text(&mut picker, "ollama:qwen3:8b");

        assert_eq!(picker.handle_key(key(KeyCode::Enter)), None);
        assert!(
            picker
                .error
                .as_deref()
                .is_some_and(|error| error.contains("not configured"))
        );
    }

    #[test]
    fn typed_target_is_accepted_for_a_configured_provider() {
        let mut picker =
            ModelPicker::new(PickerPurpose::NewChat, configured(), Vec::new(), Vec::new());
        type_text(&mut picker, "openai:gpt-6.2-sol");
        assert_eq!(
            picker.handle_key(key(KeyCode::Enter)),
            Some(PickerEvent::Target("openai:gpt-6.2-sol".to_string()))
        );
    }

    #[test]
    fn enter_chooses_the_selected_entry() {
        let mut picker = ModelPicker::new(
            PickerPurpose::ChangeTarget,
            configured(),
            Vec::new(),
            vec![
                "anthropic:claude-opus-5-5".to_string(),
                "openai:gpt-6.2-sol".to_string(),
            ],
        );
        picker.handle_key(key(KeyCode::Down));
        assert_eq!(
            picker.handle_key(key(KeyCode::Enter)),
            Some(PickerEvent::Target("openai:gpt-6.2-sol".to_string()))
        );
    }

    #[test]
    fn the_filter_narrows_the_list() {
        let mut picker = ModelPicker::new(
            PickerPurpose::NewChat,
            configured(),
            Vec::new(),
            vec![
                "anthropic:claude-opus-5-5".to_string(),
                "openai:gpt-6.2-sol".to_string(),
            ],
        );
        type_text(&mut picker, "claude");
        assert_eq!(picker.visible(), vec!["anthropic:claude-opus-5-5"]);
        assert_eq!(
            picker.handle_key(key(KeyCode::Enter)),
            Some(PickerEvent::Target("anthropic:claude-opus-5-5".to_string()))
        );
    }

    #[test]
    fn every_listed_key_is_handled() {
        for (label, _) in KEYS {
            for event in crate::tui::screens::key_events_for_label(label) {
                let mut picker = ModelPicker::new(
                    PickerPurpose::NewChat,
                    configured(),
                    Vec::new(),
                    vec![
                        "anthropic:claude-opus-5-5".to_string(),
                        "openai:gpt-6.2-sol".to_string(),
                    ],
                );
                let handled = match event.code {
                    KeyCode::Char(_) => {
                        picker.handle_key(event);
                        !picker.query.is_empty()
                    }
                    KeyCode::Backspace => {
                        picker.query = "x".to_string();
                        picker.handle_key(event);
                        picker.query.is_empty()
                    }
                    KeyCode::Up => {
                        picker.selected = 1;
                        picker.handle_key(event);
                        picker.selected == 0
                    }
                    KeyCode::Down => {
                        picker.handle_key(event);
                        picker.selected == 1
                    }
                    KeyCode::Enter | KeyCode::Esc => picker.handle_key(event).is_some(),
                    _ => false,
                };
                assert!(handled, "{label}: {event:?}");
            }
        }
    }
}
