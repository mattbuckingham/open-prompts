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
        None => frame.render_widget(Paragraph::new(hints(app.focus())), area),
    }
}

/// The hint line for the focused pane.
fn hints(focus: Focus) -> &'static str {
    match focus {
        Focus::Sidebar => " Tab focus · Ctrl+N new · Ctrl+O target · Ctrl+Q quit · F1 help",
        Focus::Conversation => " ↑/↓ scroll · Tab to prompt · Ctrl+N new · Ctrl+Q quit · F1 help",
        Focus::Prompt => " Enter send · Shift+Enter newline · Tab focus · Ctrl+N new · F1 help",
    }
}
