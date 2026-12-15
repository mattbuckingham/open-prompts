//! Target picker: config suggestions merged with live model lists.
//!
//! The picker is pure state. It receives live lists from the event loop and
//! returns the chosen target; it must not perform HTTP itself.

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
use super::{WHEEL_ROWS, keys_hint};

/// What the chosen target is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PickerPurpose {
    /// Create a new chat with this target.
    NewChat,
    /// Change the open chat's target, keeping its history.
    ChangeTarget,
}

/// What the user chose in the picker.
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

/// The picker's state: suggestions, live results, filter and selection.
pub(crate) struct ModelPicker {
    purpose: PickerPurpose,
    configured: BTreeSet<String>,
    entries: Vec<String>,
    query: String,
    selected: usize,
    error: Option<String>,
    fetch_errors: Vec<String>,
    /// The entry rows as the last draw placed them, for clicks.
    entries_area: Cell<Rect>,
    entries_offset: Cell<usize>,
}

impl ModelPicker {
    /// Start with the config suggestions, in the order the caller supplied.
    pub(crate) fn new(
        purpose: PickerPurpose,
        configured: BTreeSet<String>,
        suggestions: Vec<String>,
    ) -> ModelPicker {
        let mut entries: Vec<String> = Vec::new();
        for suggestion in suggestions {
            push_unique(&mut entries, suggestion);
        }
        ModelPicker {
            purpose,
            configured,
            entries,
            query: String::new(),
            selected: 0,
            error: None,
            fetch_errors: Vec::new(),
            entries_area: Cell::new(Rect::default()),
            entries_offset: Cell::new(0),
        }
    }

    /// What a chosen target will be used for.
    pub(crate) fn purpose(&self) -> PickerPurpose {
        self.purpose
    }

    /// Merge one provider's live list in after the suggestions.
    ///
    /// Duplicates keep their first position, so the config order wins
    /// (PRODUCT_SPEC F5.1).
    pub(crate) fn add_live(&mut self, provider: &str, models: Vec<String>) {
        for model in models {
            push_unique(&mut self.entries, format!("{provider}:{model}"));
        }
    }

    /// Show a provider's list failure without failing the picker.
    pub(crate) fn add_fetch_error(&mut self, provider: &str, message: &str) {
        self.fetch_errors.push(format!("{provider}: {message}"));
    }

    /// Whether `entry` is among the suggestions or live results.
    #[cfg(test)]
    pub(crate) fn contains(&self, entry: &str) -> bool {
        self.entries.iter().any(|candidate| candidate == entry)
    }

    /// Apply one key press, or return what the user chose.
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
                if self.selected + 1 < self.visible().len() {
                    self.selected += 1;
                }
                None
            }
            _ => None,
        }
    }

    /// Apply one mouse event over `area`, or return what the user chose.
    ///
    /// The wheel moves the selection; a click selects the entry under the
    /// pointer and a click on that same entry chooses it, as Enter does.
    pub(crate) fn handle_mouse(&mut self, mouse: MouseEvent, area: Rect) -> Option<PickerEvent> {
        let popup = centred_popup(area, 80, 20);
        let point = Position::new(mouse.column, mouse.row);
        if !popup.contains(point) {
            return None;
        }
        self.error = None;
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
                    return self.resolve();
                }
                self.selected = index;
            }
            _ => {}
        }
        None
    }

    /// The entry row under `point`, from the rows the last draw showed.
    fn row_at(&self, point: Position) -> Option<usize> {
        let area = self.entries_area.get();
        if !area.contains(point) {
            return None;
        }
        let index = self.entries_offset.get() + usize::from(point.y - area.y);
        (index < self.visible().len()).then_some(index)
    }

    /// The entries matching the current filter, in display order.
    fn visible(&self) -> Vec<&String> {
        let query = self.query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|entry| query.is_empty() || entry.to_lowercase().contains(&query))
            .collect()
    }

    /// Turn the filter or selection into a target.
    ///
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

    /// Draw the picker centred on `area`.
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

        let rows = Layout::vertical([
            Constraint::Length(1), // filter
            Constraint::Min(1),    // entries
            Constraint::Length(3), // fetch errors
            Constraint::Length(1), // hints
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
        frame.render_widget(
            Paragraph::new(format!(" {}", keys_hint(KEYS))).style(theme.muted()),
            rows[3],
        );
    }

    /// Draw the typed filter.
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

    /// Draw the matching targets with the selection highlighted.
    fn draw_entries(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        self.entries_area.set(area);
        let visible = self.visible();
        let items = visible
            .iter()
            .map(|entry| ListItem::new((*entry).clone()))
            .collect::<Vec<_>>();
        let mut state = ListState::default();
        if !visible.is_empty() {
            state.select(Some(self.selected.min(visible.len() - 1)));
        }
        frame.render_stateful_widget(
            List::new(items)
                .style(theme.base())
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED))
                .block(Block::default()),
            area,
            &mut state,
        );
        self.entries_offset.set(state.offset());
    }
}

/// Append `entry` when it is not present yet.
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
    fn enter_chooses_the_highlighted_match_over_the_typed_filter() {
        let mut picker = ModelPicker::new(
            PickerPurpose::NewChat,
            configured(),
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
        let mut picker = ModelPicker::new(PickerPurpose::NewChat, configured(), Vec::new());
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
        let mut picker = ModelPicker::new(PickerPurpose::NewChat, configured(), Vec::new());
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
