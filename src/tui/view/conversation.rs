//! The conversation pane.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::{Block, Paragraph};

/// Draw the empty conversation; T14 renders messages here.
pub(crate) fn draw(frame: &mut Frame, area: Rect) {
    let block = Block::bordered().title(" Conversation ");
    frame.render_widget(Paragraph::new("No chat open").block(block), area);
}
