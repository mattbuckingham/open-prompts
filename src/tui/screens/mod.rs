//! Modal screens, each with its own state, key handling and drawing.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Clear;

/// Blank an overlay's area so no pane shows through it.
pub(crate) fn clear(frame: &mut Frame, area: Rect) {
    frame.render_widget(Clear, area);
}

/// Lines one wheel step scrolls.
pub(crate) const WHEEL_LINES: i16 = 3;

/// Rows one wheel step moves a selectable list.
pub(crate) const WHEEL_ROWS: usize = 3;

/// Format module-handled keys as "label what it does" hints joined by dots.
pub(crate) fn keys_hint(keys: &[(&str, &str)]) -> String {
    keys.iter()
        .map(|(label, description)| format!("{label} {description}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The label of the entry with `description` in a module's `KEYS` const.
pub(crate) fn key_label(
    keys: &'static [(&'static str, &'static str)],
    description: &str,
) -> &'static str {
    keys.iter()
        .find(|(_, what)| *what == description)
        .map(|(label, _)| *label)
        .unwrap_or("")
}

#[cfg(test)]
pub(crate) fn key_events_for_label(label: &str) -> Vec<ratatui::crossterm::event::KeyEvent> {
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    let mut events = Vec::new();
    for token in label.split(['/', ' ']).filter(|token| !token.is_empty()) {
        if token == "type" {
            events.push(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
            continue;
        }
        let mut modifiers = KeyModifiers::NONE;
        let mut name = token;
        for (prefix, modifier) in [
            ("Ctrl+", KeyModifiers::CONTROL),
            ("Shift+", KeyModifiers::SHIFT),
            ("Alt+", KeyModifiers::ALT),
        ] {
            if let Some(rest) = name.strip_prefix(prefix) {
                modifiers |= modifier;
                name = rest;
                break;
            }
        }
        let code = match name {
            "Enter" => KeyCode::Enter,
            "Esc" => KeyCode::Esc,
            "Tab" => KeyCode::Tab,
            "Backspace" => KeyCode::Backspace,
            "Delete" => KeyCode::Delete,
            "Home" => KeyCode::Home,
            "End" => KeyCode::End,
            "PgUp" => KeyCode::PageUp,
            "PgDn" => KeyCode::PageDown,
            "↑" => KeyCode::Up,
            "↓" => KeyCode::Down,
            "←" => KeyCode::Left,
            "→" => KeyCode::Right,
            other => {
                let mut characters = other.chars();
                match (characters.next(), characters.next()) {
                    (Some(character), None) => {
                        let character = if modifiers.contains(KeyModifiers::CONTROL) {
                            character.to_ascii_lowercase()
                        } else {
                            character
                        };
                        KeyCode::Char(character)
                    }
                    _ => panic!("unknown key label token `{token}` in `{label}`"),
                }
            }
        };
        events.push(KeyEvent::new(code, modifiers));
    }
    events
}

pub(crate) mod attach_path;
pub(crate) mod confirm;
pub(crate) mod exchange_log;
pub(crate) mod help;
pub(crate) mod model_picker;
pub(crate) mod palette;
pub(crate) mod params_editor;
pub(crate) mod request_preview;
pub(crate) mod text_input;
