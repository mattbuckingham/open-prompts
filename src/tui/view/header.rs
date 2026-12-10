//! The one-line app header.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;

/// Draw the app name until T13 adds the chat title, target and prompt file.
pub(crate) fn draw(frame: &mut Frame, area: Rect) {
    frame.render_widget(Paragraph::new(format!(" {}", env!("CARGO_PKG_NAME"))), area);
}
