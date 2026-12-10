//! The key-hint footer.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;

/// Draw the always-visible key hints; T22 expands this into the full help.
pub(crate) fn draw(frame: &mut Frame, area: Rect) {
    frame.render_widget(
        Paragraph::new(" Ctrl+Q quit · Ctrl+R raw · ↑/↓ scroll · F1 help"),
        area,
    );
}
