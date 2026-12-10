//! The status line and key-hint footer.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;

use super::super::app::{App, Focus};

/// Draw the latest status message, or the key hints when there is none.
pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    match app.status() {
        Some(status) => frame.render_widget(
            Paragraph::new(format!(" {status}")).style(theme.warning()),
            area,
        ),
        None => frame.render_widget(Paragraph::new(hints(app)).style(theme.base()), area),
    }
}

/// The hint line for the focused pane.
fn hints(app: &App) -> &'static str {
    match app.focus() {
        Focus::Sidebar if app.search_focused() => {
            " type to filter · ↑/↓ select · Enter open · Esc clear/leave · F1 help"
        }
        Focus::Sidebar => {
            " Enter open · r rename · p pin · c dup · d delete · x export · Ctrl+P palette · F1 help"
        }
        Focus::Conversation => {
            " ↑/↓ select · PgUp/PgDn scroll · Tab focus · Ctrl+P palette · Ctrl+Q quit"
        }
        Focus::Prompt => " Enter send · Shift+Enter newline · Tab focus · Ctrl+P palette · F1 help",
        Focus::Attachments => " ←/→ select · Delete remove · Ctrl+A attach · Tab focus · F1 help",
    }
}
