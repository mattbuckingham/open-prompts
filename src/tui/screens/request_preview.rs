//! Request preview: read-only URL and headers with an editable, sendable body.
//!
//! The screen owns the assembled request and the draft that produced it. It
//! validates edited JSON but never reads SQLite or performs HTTP: the app saves
//! and sends, and the view draws. Image data keeps its `$attachment:` placeholder,
//! so copying as curl is refused while one is present.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::widgets::{Block, Paragraph};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui_textarea::{Input, TextArea};
use serde_json::{Map, Value};

use crate::engine::UserDraft;
use crate::wire::WireRequest;

use super::super::theme::{self, Theme};
use super::{WHEEL_LINES, keys_hint};

/// The keys the request preview handles itself.
pub(crate) const KEYS: &[(&str, &str)] = &[
    ("type", "edit body"),
    ("Ctrl+S", "send this body once"),
    ("Ctrl+K", "keep as params"),
    ("Ctrl+Y", "copy as curl"),
    ("Esc", "cancel"),
];

use super::text_input::centred_popup;

/// What the user did in the preview.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PreviewEvent {
    /// Esc: close without sending.
    Cancel,
    /// Ctrl+S: send this body once, leaving the chat params alone.
    Send {
        /// The request with the edited body in place.
        wire: WireRequest,
        /// The user turn that produced it, if the prompt was not empty.
        draft: Option<UserDraft>,
    },
    /// Ctrl+K: keep these body fields as the chat params.
    KeepParams(Map<String, Value>),
    /// Ctrl+Y: copy this curl command.
    CopyCurl(String),
}

/// A modal showing one assembled request over an editable body.
pub(crate) struct RequestPreview {
    /// The chat's provider name, shown in the title.
    provider: String,
    /// The assembled request; its body is replaced by an edited body on send.
    wire: WireRequest,
    /// The user turn that produced the request, when there is one.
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
    /// The editable body.
    body: TextArea<'static>,
    /// Why the last action was refused, if it was.
    error: Option<String>,
}

impl RequestPreview {
    /// Show `wire`, keeping the values needed to send or export it.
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

    /// Apply one key press, or return what the user chose.
    ///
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

    /// Scroll the editable body with the wheel; the preview takes no clicks.
    pub(crate) fn handle_mouse(&mut self, mouse: MouseEvent, area: Rect) {
        let popup = centred_popup(area, 110, area.height);
        if !popup.contains(Position::new(mouse.column, mouse.row)) {
            return;
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => self.body.scroll((-WHEEL_LINES, 0)),
            MouseEventKind::ScrollDown => self.body.scroll((WHEEL_LINES, 0)),
            _ => {}
        }
    }

    /// Draw the preview over `area`.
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
        let rows = Layout::vertical([
            Constraint::Length(header_rows),
            Constraint::Min(3),
            Constraint::Length(2),
        ])
        .split(inner);

        frame.render_widget(
            Paragraph::new(headers.join("\n")).style(theme.muted()),
            rows[0],
        );
        frame.render_widget(&self.body, rows[1]);

        let feedback =
            Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).split(rows[2]);
        if let Some(error) = &self.error {
            frame.render_widget(
                Paragraph::new(format!(" {error}")).style(theme.error()),
                feedback[0],
            );
        }
        frame.render_widget(
            Paragraph::new(format!(" {}", keys_hint(KEYS))).style(theme.muted()),
            feedback[1],
        );
    }

    /// The masked status line and headers, exactly as they will be sent.
    fn header_lines(&self) -> Vec<String> {
        let masked = self.wire.masked();
        let mut lines = vec![format!(" {} {}", masked.method, masked.url)];
        for (name, value) in &masked.headers {
            lines.push(format!(" {name}: {value}"));
        }
        lines
    }

    /// Parse the edited text as a JSON object.
    fn parsed_body(&self) -> Result<Map<String, Value>, String> {
        let text = self.body.lines().join("\n");
        let value: Value =
            serde_json::from_str(&text).map_err(|error| format!("Invalid JSON: {error}"))?;
        match value {
            Value::Object(map) => Ok(map),
            _ => Err("The request body must be a JSON object".to_string()),
        }
    }

    /// Ctrl+S: use the edited body for one send.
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

    /// Ctrl+K: keep every edited field the adapter does not own.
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

    /// Ctrl+Y: a runnable curl command that reads the key from its env var.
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

    /// The body text, for tests that inspect or replace it.
    #[cfg(test)]
    pub(crate) fn body_text(&self) -> String {
        self.body.lines().join("\n")
    }

    /// Replace the body text, for tests that simulate an edit.
    #[cfg(test)]
    pub(crate) fn replace_body_text(&mut self, text: &str) {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        self.body = TextArea::new(lines);
    }

    /// Why the last action was refused, for tests.
    #[cfg(test)]
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

/// Pretty-print a body, keeping its key order.
///
/// A `Value` always serializes; `{}` is only a defensive replacement for an
/// impossible failure.
fn body_text(body: &Value) -> String {
    serde_json::to_string_pretty(body).unwrap_or_else(|_| "{}".to_string())
}

#[cfg(test)]
mod tests;
