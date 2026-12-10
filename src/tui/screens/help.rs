//! Full-screen key and feature help.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::widgets::{Block, Clear, Paragraph};

/// Draw a small centred placeholder until T22 adds the full help content.
pub(crate) fn draw(frame: &mut Frame, area: Rect) {
    let width = area.width.saturating_sub(4).min(50);
    let height = area.height.saturating_sub(2).min(7);
    let rows = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(height),
        Constraint::Fill(1),
    ])
    .split(area);
    let popup = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(width),
        Constraint::Fill(1),
    ])
    .split(rows[1])[1];

    let text = "Ctrl+Q  Quit\nF1      Close help\n\nFull help arrives with the palette.";
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(text).block(Block::bordered().title(" Help ")),
        popup,
    );
}
