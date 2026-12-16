//! Request preview: read-only URL and headers with an editable, sendable body.
//! Owns the assembled request and draft but never reads SQLite or sends HTTP;
//! image data keeps its `$attachment:` placeholder, so curl copy is refused.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::widgets::{Block, Paragraph};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui_textarea::{CursorMove, Input, TextArea};
use serde_json::{Map, Value};

use crate::engine::UserDraft;
use crate::wire::WireRequest;

use super::super::theme::{self, Theme};
use super::textarea_click::textarea_cell;
use super::{WHEEL_LINES, wrapped_keys_hint};

/// The keys the request preview handles itself.
pub(crate) const KEYS: &[(&str, &str)] = &[
    ("type", "edit body"),
    ("Ctrl+S", "send this body once"),
    ("Ctrl+K", "keep as params"),
    ("Ctrl+Y", "copy as curl"),
    ("Esc", "cancel"),
];

use super::text_input::centred_popup;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PreviewEvent {
    Cancel,
    /// Ctrl+S: send this body once, leaving the chat params alone.
    Send {
        wire: WireRequest,
        draft: Option<UserDraft>,
    },
    KeepParams(Map<String, Value>),
    CopyCurl(String),
}

pub(crate) struct RequestPreview {
    provider: String,
    wire: WireRequest,
    draft: Option<UserDraft>,
    /// The provider's key environment variable for curl output.
    ///
    /// `None` when the key came from the config file and no variable is named;
    /// a runnable command cannot then avoid embedding the key.
    key_env: Option<String>,
    /// The resolved key, used only to recognise the header that carries it.
    key: String,
    /// Body keys the provider adapter owns and Ctrl+K must not keep.
    reserved: &'static [&'static str],
    body: TextArea<'static>,
    error: Option<String>,
}

impl RequestPreview {
    pub(crate) fn new(
        provider: &str,
        wire: WireRequest,
        draft: Option<UserDraft>,
        key_env: Option<String>,
        key: String,
        reserved: &'static [&'static str],
    ) -> RequestPreview {
        let text = body_text(&wire.body);
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let mut body = TextArea::new(lines);
        body.set_block(Block::bordered().title(" Body · editable "));
        RequestPreview {
            provider: provider.to_string(),
            wire,
            draft,
            key_env,
            key,
            reserved,
            body,
            error: None,
        }
    }

    /// Ctrl+S and Ctrl+K validate first; invalid JSON leaves the screen open
    /// with the reason on its hint line, so nothing is lost.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Option<PreviewEvent> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('s' | 'S') => return self.send(),
                KeyCode::Char('k' | 'K') => return self.keep_params(),
                KeyCode::Char('y' | 'Y') => return self.copy_curl(),
                // Every other chord belongs to the app or does nothing here;
                // never let a textarea shortcut rewrite the JSON behind the
                // user's back. Ctrl+Q quits because the app checks it first.
                _ => return None,
            }
        }
        if key.code == KeyCode::Esc {
            return Some(PreviewEvent::Cancel);
        }
        self.body.input(Input::from(key));
        self.error = None;
        None
    }

    /// Scroll the editable body with the wheel and place the cursor on a click.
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
                    let (row, column) = textarea_cell(&self.body, inner, point);
                    self.body.move_cursor(CursorMove::Jump(row, column));
                }
            }
            MouseEventKind::ScrollUp => self.body.scroll((-WHEEL_LINES, 0)),
            MouseEventKind::ScrollDown => self.body.scroll((WHEEL_LINES, 0)),
            _ => {}
        }
    }

    fn body_inner(&self, area: Rect) -> Rect {
        let popup = centred_popup(area, 110, area.height);
        let inner = Block::bordered().inner(popup);
        let headers = self.header_lines();
        let header_rows = (headers.len() as u16).min(inner.height / 3);
        let hint = wrapped_keys_hint(KEYS, inner.width);
        let hint_rows = u16::try_from(hint.lines.len()).unwrap_or(u16::MAX);
        let rows = Layout::vertical([
            Constraint::Length(header_rows),
            Constraint::Min(3),
            Constraint::Length(hint_rows.saturating_add(1)),
        ])
        .split(inner);
        Block::bordered().inner(rows[1])
    }

    pub(crate) fn draw(&self, frame: &mut Frame, area: Rect, theme: Theme) {
        let popup = centred_popup(area, 110, area.height);
        super::clear(frame, popup);
        theme::fill(frame, popup, theme);
        let block = Block::bordered()
            .title(format!(" Request preview · {} ", self.provider))
            .style(theme.base());
        let inner = block.inner(popup);
        frame.render_widget(block, popup);

        let headers = self.header_lines();
        // Leave the body most of the space; a long header list is clipped
        // rather than pushing the editable body off the screen.
        let header_rows = (headers.len() as u16).min(inner.height / 3);
        let hint = wrapped_keys_hint(KEYS, inner.width);
        let hint_rows = u16::try_from(hint.lines.len()).unwrap_or(u16::MAX);
        let rows = Layout::vertical([
            Constraint::Length(header_rows),
            Constraint::Min(3),
            Constraint::Length(hint_rows.saturating_add(1)),
        ])
        .split(inner);

        frame.render_widget(
            Paragraph::new(headers.join("\n")).style(theme.muted()),
            rows[0],
        );
        frame.render_widget(&self.body, rows[1]);

        let feedback =
            Layout::vertical([Constraint::Length(1), Constraint::Length(hint_rows)]).split(rows[2]);
        if let Some(error) = &self.error {
            frame.render_widget(
                Paragraph::new(format!(" {error}")).style(theme.error()),
                feedback[0],
            );
        }
        frame.render_widget(Paragraph::new(hint).style(theme.muted()), feedback[1]);
    }

    /// The method, URL and masked headers as the preview shows them.
    fn header_lines(&self) -> Vec<String> {
        let masked = self.wire.masked();
        let mut lines = vec![format!(" {} {}", masked.method, masked.url)];
        for (name, value) in &masked.headers {
            lines.push(format!(" {name}: {value}"));
        }
        lines
    }

    fn parsed_body(&self) -> Result<Map<String, Value>, String> {
        let text = self.body.lines().join("\n");
        let value: Value =
            serde_json::from_str(&text).map_err(|error| format!("Invalid JSON: {error}"))?;
        match value {
            Value::Object(map) => Ok(map),
            _ => Err("The request body must be a JSON object".to_string()),
        }
    }

    fn send(&mut self) -> Option<PreviewEvent> {
        match self.parsed_body() {
            Ok(body) => {
                self.wire.body = Value::Object(body);
                Some(PreviewEvent::Send {
                    wire: self.wire.clone(),
                    draft: self.draft.clone(),
                })
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    fn keep_params(&mut self) -> Option<PreviewEvent> {
        match self.parsed_body() {
            Ok(mut body) => {
                for key in self.reserved {
                    body.remove(*key);
                }
                Some(PreviewEvent::KeepParams(body))
            }
            Err(error) => {
                self.error = Some(error);
                None
            }
        }
    }

    fn copy_curl(&mut self) -> Option<PreviewEvent> {
        let Some(key_env) = self.key_env.clone() else {
            self.error = Some("Set api_key_env on this provider to copy as curl".to_string());
            return None;
        };
        let body = match self.parsed_body() {
            Ok(body) => Value::Object(body),
            Err(error) => {
                self.error = Some(error);
                return None;
            }
        };
        let mut wire = self.wire.clone();
        wire.body = body;
        // `to_curl` refuses an unexpanded image placeholder and any body that
        // repeats the key, so the command can never leak or silently break.
        match wire.to_curl(&key_env, &self.key) {
            Ok(command) => Some(PreviewEvent::CopyCurl(command)),
            Err(error) => {
                self.error = Some(format!("Cannot copy as curl: {error}"));
                None
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn body_text(&self) -> String {
        self.body.lines().join("\n")
    }

    #[cfg(test)]
    pub(crate) fn replace_body_text(&mut self, text: &str) {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        self.body = TextArea::new(lines);
    }

    #[cfg(test)]
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// Pretty-print a body, keeping its key order. `{}` is only a defensive
/// replacement for an impossible serialization failure.
fn body_text(body: &Value) -> String {
    serde_json::to_string_pretty(body).unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests;
