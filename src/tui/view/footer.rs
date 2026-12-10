//! The status line and key-hint footer.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::widgets::Paragraph;

use super::super::app::{App, Focus};

/// Draw the latest status message, or the key hints when there is none.
pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    match app.status() {
        Some(status) => frame.render_widget(
            Paragraph::new(format!(" {status}")).style(Style::new().fg(Color::Yellow)),
            area,
        ),
        None => frame.render_widget(Paragraph::new(hints(app)), area),
    }
}

/// The hint line for the focused pane.
fn hints(app: &App) -> &'static str {
    match app.focus() {
        Focus::Sidebar if app.search_focused() => {
            " type to filter · ↑/↓ select · Enter open · Esc clear/leave · F1 help"
        }
        Focus::Sidebar => {
            " Enter open · r rename · p pin · d delete · x export · Ctrl+F search · F1 help"
        }
        Focus::Conversation => {
            " ↑/↓ select · e/r/d/y message · l log · PgUp/PgDn scroll · Tab prompt · F1 help"
        }
        Focus::Prompt if app.editing_message() => {
            " Enter save/send · Shift+Enter newline · Esc cancel edit · Tab focus · F1 help"
        }
        Focus::Prompt => " Enter send · Shift+Enter newline · Tab focus · Ctrl+N new · F1 help",
    }
}
