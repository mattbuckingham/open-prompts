//! JSON editor for a chat's provider-native params and extra headers.
//! Owns text only; saving returns validated data to the app, which writes the
//! store. Must not read SQLite, perform HTTP or render anything else.

use std::collections::BTreeMap;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::widgets::{Block, Paragraph};
use ratatui_textarea::{CursorMove, Input, TextArea};
use serde_json::{Map, Value};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::storage::Chat;
use crate::wire::is_secret_header;

use super::super::theme::{self, Theme};
use super::textarea_click::textarea_cell;
use super::{WHEEL_LINES, keys_hint, wrapped_text};

/// The keys the params editor handles itself.
pub(crate) const KEYS: &[(&str, &str)] = &[
    ("type", "edit JSON"),
    ("Ctrl+S", "save"),
    ("Ctrl+P", "toggle preview"),
    ("Esc", "cancel"),
];

use super::text_input::centred_popup;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ParamsEdits {
    /// Provider-native body fields, stored verbatim.
    pub(crate) params: Map<String, Value>,
    pub(crate) headers: BTreeMap<String, String>,
    /// The chat's preview override; `None` uses the global setting.
    pub(crate) preview_before_send: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ParamsEvent {
    Cancel,
    Save(ParamsEdits),
}

pub(crate) struct ParamsEditor {
    textarea: TextArea<'static>,
    provider: String,
    /// Body keys the provider adapter owns and the chat may not set.
    reserved: &'static [&'static str],
    preview_before_send: Option<bool>,
    global_preview: bool,
    error: Option<String>,
}

impl ParamsEditor {
    pub(crate) fn new(
        chat: &Chat,
        provider: &str,
        reserved: &'static [&'static str],
        global_preview: bool,
    ) -> ParamsEditor {
        let document = serde_json::json!({
            "params": chat.params,
            "headers": chat.headers,
        });
        // A `Value` document always serializes: its map keys are strings.
        let text = serde_json::to_string_pretty(&document).unwrap_or_else(|_| "{}".to_string());
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        ParamsEditor {
            textarea: TextArea::new(lines),
            provider: provider.to_string(),
            reserved,
            preview_before_send: chat.preview_before_send,
            global_preview,
            error: None,
        }
    }

    /// Ctrl+S validates first; invalid JSON leaves the editor open with the
    /// reason on its hint line, so nothing is lost.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Option<ParamsEvent> {
        match key.code {
            KeyCode::Esc => Some(ParamsEvent::Cancel),
            KeyCode::Char('s' | 'S') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.save()
            }
            KeyCode::Char('p' | 'P') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.cycle_preview();
                self.error = None;
                None
            }
            _ => {
                self.textarea.input(Input::from(key));
                self.error = None;
                None
            }
        }
    }

    /// Scroll the document with the wheel and place the cursor on a click.
    /// A click outside the pop-up changes nothing.
    pub(crate) fn handle_mouse(&mut self, mouse: MouseEvent, area: Rect) {
        let popup = centred_popup(area, 110, area.height);
        let point = Position::new(mouse.column, mouse.row);
        if !popup.contains(point) {
            return;
        }
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let inner = self.body_inner(area);
                if inner.contains(point) {
                    let (row, column) = textarea_cell(&self.textarea, inner, point);
                    self.textarea.move_cursor(CursorMove::Jump(row, column));
                }
            }
            MouseEventKind::ScrollUp => self.textarea.scroll((-WHEEL_LINES, 0)),
            MouseEventKind::ScrollDown => self.textarea.scroll((WHEEL_LINES, 0)),
            _ => {}
        }
    }

    fn body_inner(&self, area: Rect) -> Rect {
        let popup = centred_popup(area, 110, area.height);
        let inner = Block::bordered().inner(popup);
        let hint = wrapped_text(
            format!("{} · preview: {}", keys_hint(KEYS), self.preview_label()),
            inner.width,
        );
        let hint_rows = u16::try_from(hint.lines.len()).unwrap_or(u16::MAX);
        let rows = Layout::vertical([
            Constraint::Min(3),
            Constraint::Length(hint_rows.saturating_add(1)),
        ])
        .split(inner);
        rows[0]
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let popup = centred_popup(area, 110, area.height);
        super::clear(frame, popup);
        theme::fill(frame, popup, theme);
        let block = Block::bordered()
            .title(format!(" Params · {} ", self.provider))
            .style(theme.base());
        let inner = block.inner(popup);
        frame.render_widget(block, popup);

        let hint = wrapped_text(
            format!("{} · preview: {}", keys_hint(KEYS), self.preview_label()),
            inner.width,
        );
        let hint_rows = u16::try_from(hint.lines.len()).unwrap_or(u16::MAX);
        let rows = Layout::vertical([
            Constraint::Min(3),
            Constraint::Length(hint_rows.saturating_add(1)),
        ])
        .split(inner);
        frame.render_widget(&self.textarea, rows[0]);

        let feedback =
            Layout::vertical([Constraint::Length(1), Constraint::Length(hint_rows)]).split(rows[1]);
        if let Some(error) = &self.error {
            frame.render_widget(
                Paragraph::new(format!(" {error}")).style(theme.error()),
                feedback[0],
            );
        }
        frame.render_widget(Paragraph::new(hint).style(theme.muted()), feedback[1]);
    }

    fn save(&mut self) -> Option<ParamsEvent> {
        let text = self.textarea.lines().join("\n");
        match parse(&text, self.reserved) {
            Ok((params, headers)) => Some(ParamsEvent::Save(ParamsEdits {
                params,
                headers,
                preview_before_send: self.preview_before_send,
            })),
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    /// Cycle the chat's preview override: global, always, never.
    fn cycle_preview(&mut self) {
        self.preview_before_send = match self.preview_before_send {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
    }

    fn preview_label(&self) -> String {
        match self.preview_before_send {
            None => format!(
                "global ({})",
                if self.global_preview { "on" } else { "off" }
            ),
            Some(true) => "always".to_string(),
            Some(false) => "never".to_string(),
        }
    }

    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        self.textarea.lines().join("\n")
    }

    #[cfg(test)]
    pub(crate) fn replace_text(&mut self, text: &str) {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        self.textarea = TextArea::new(lines);
    }

    #[cfg(test)]
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    #[cfg(test)]
    pub(crate) fn preview(&self) -> Option<bool> {
        self.preview_before_send
    }
}

type ParsedDocument = (Map<String, Value>, BTreeMap<String, String>);

/// The document is `{"params": {...}, "headers": {...}}`; both sections are
/// optional. Any other top-level key is an error, never silently dropped.
fn parse(text: &str, reserved: &[&str]) -> Result<ParsedDocument, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|error| format!("Invalid JSON: {error}"))?;
    let Value::Object(mut document) = value else {
        return Err("The editor must contain a JSON object".to_string());
    };
    for key in document.keys() {
        if key != "params" && key != "headers" {
            return Err(format!(
                "Unknown section `{key}`; use only `params` and `headers`"
            ));
        }
    }

    let params = match document.remove("params") {
        None => Map::new(),
        Some(Value::Object(params)) => params,
        Some(_) => return Err("`params` must be a JSON object".to_string()),
    };
    for key in reserved {
        if params.contains_key(*key) {
            return Err(format!(
                "chat params may not set `{key}`; the app owns that field"
            ));
        }
    }

    let headers = match document.remove("headers") {
        None => BTreeMap::new(),
        Some(Value::Object(headers)) => parse_headers(headers)?,
        Some(_) => return Err("`headers` must be a JSON object".to_string()),
    };

    Ok((params, headers))
}

/// Require every header value to be a string and refuse credential-looking
/// names, which belong in the provider config.
fn parse_headers(headers: Map<String, Value>) -> Result<BTreeMap<String, String>, String> {
    let mut parsed = BTreeMap::new();
    for (name, value) in headers {
        if name.trim().is_empty() {
            return Err("Header names cannot be empty".to_string());
        }
        if is_secret_header(&name) {
            return Err(format!(
                "Header `{name}` looks like a credential; put keys in the provider config"
            ));
        }
        match value {
            Value::String(value) => {
                parsed.insert(name, value);
            }
            _ => return Err(format!("Header `{name}` must be a string")),
        }
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANTHROPIC_RESERVED: &[&str] = &["model", "messages", "system", "stream"];

    fn chat() -> Chat {
        let mut params = Map::new();
        params.insert("temperature".to_string(), Value::from(0.4));
        let mut headers = BTreeMap::new();
        headers.insert("x-chat".to_string(), "yes".to_string());
        Chat {
            id: 1,
            title: "Editor".to_string(),
            provider: "anthropic".to_string(),
            model: "claude-opus-5-5".to_string(),
            prompt_path: None,
            params,
            headers,
            preview_before_send: None,
            pinned: false,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn editor() -> ParamsEditor {
        ParamsEditor::new(&chat(), "anthropic", ANTHROPIC_RESERVED, false)
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn starts_with_the_stored_settings() {
        let editor = editor();
        let text = editor.text();
        assert!(text.contains("\"params\""), "text: {text}");
        assert!(text.contains("\"temperature\": 0.4"), "text: {text}");
        assert!(text.contains("\"headers\""), "text: {text}");
        assert!(text.contains("\"x-chat\": \"yes\""), "text: {text}");
        assert_eq!(editor.preview(), None);
    }

    #[test]
    fn unknown_params_pass_through_unchanged() {
        let (params, headers) = parse(
            r#"{"params": {"custom": {"nested": [1, true]}}, "headers": {}}"#,
            ANTHROPIC_RESERVED,
        )
        .unwrap_or_else(|error| panic!("valid params should parse: {error}"));

        assert_eq!(
            params.get("custom"),
            Some(&serde_json::json!({"nested": [1, true]}))
        );
        assert!(headers.is_empty());
    }

    #[test]
    fn reserved_keys_are_refused_with_a_message() {
        let error = parse(r#"{"params": {"model": "mine"}}"#, ANTHROPIC_RESERVED)
            .err()
            .unwrap_or_else(|| panic!("a reserved key should be refused"));
        assert!(error.contains("may not set `model`"), "error: {error}");
    }

    #[test]
    fn malformed_documents_are_refused() {
        for text in [
            "not json",
            "[]",
            r#"{"params": [], "headers": {}}"#,
            r#"{"params": {}, "headers": {"x-chat": 1}}"#,
            r#"{"params": {}, "extra": {}}"#,
            r#"{"headers": {"authorization": "Bearer secret"}}"#,
        ] {
            assert!(
                parse(text, ANTHROPIC_RESERVED).is_err(),
                "should refuse: {text}"
            );
        }
    }

    #[test]
    fn ctrl_s_returns_the_edits_and_esc_cancels() {
        let mut editor = editor();
        editor.replace_text(r#"{"params": {"max_tokens": 100}, "headers": {"x-chat": "no"}}"#);
        let saved =
            match editor.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)) {
                Some(ParamsEvent::Save(edits)) => edits,
                other => panic!("expected saved edits, got {other:?}"),
            };
        assert_eq!(saved.params.get("max_tokens"), Some(&Value::from(100)));
        assert_eq!(saved.headers.get("x-chat"), Some(&"no".to_string()));

        assert_eq!(
            editor.handle_key(key(KeyCode::Esc)),
            Some(ParamsEvent::Cancel)
        );
    }

    #[test]
    fn invalid_json_keeps_the_editor_open_with_an_error() {
        let mut editor = editor();
        editor.replace_text("{broken");
        assert_eq!(
            editor.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)),
            None
        );
        assert!(
            editor
                .error()
                .is_some_and(|error| error.contains("Invalid JSON")),
            "error: {:?}",
            editor.error()
        );
    }

    #[test]
    fn ctrl_p_cycles_the_preview_override() {
        let mut editor = editor();
        let ctrl_p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL);

        assert_eq!(editor.preview(), None);
        editor.handle_key(ctrl_p);
        assert_eq!(editor.preview(), Some(true));
        editor.handle_key(ctrl_p);
        assert_eq!(editor.preview(), Some(false));
        editor.handle_key(ctrl_p);
        assert_eq!(editor.preview(), None);
    }

    #[test]
    fn every_listed_key_is_handled() {
        for (label, _) in KEYS {
            for event in crate::tui::screens::key_events_for_label(label) {
                let mut editor = editor();
                let before = editor.text();
                let handled = match event.modifiers {
                    KeyModifiers::CONTROL if event.code == KeyCode::Char('s') => {
                        editor.handle_key(event).is_some()
                    }
                    KeyModifiers::CONTROL if event.code == KeyCode::Char('p') => {
                        editor.handle_key(event);
                        editor.preview().is_some()
                    }
                    KeyModifiers::CONTROL => false,
                    _ if event.code == KeyCode::Esc => editor.handle_key(event).is_some(),
                    _ => {
                        editor.handle_key(event);
                        editor.text() != before
                    }
                };
                assert!(handled, "{label}: {event:?}");
            }
        }
    }
}
