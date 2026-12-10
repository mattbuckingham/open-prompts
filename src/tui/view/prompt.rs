//! The prompt box.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::{Block, Paragraph};

/// Draw the empty prompt; T15 adds the text area.
pub(crate) fn draw(frame: &mut Frame, area: Rect) {
    let block = Block::bordered().title(" Prompt ");
    frame.render_widget(Paragraph::new("").block(block), area);
}
