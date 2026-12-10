//! The chat list sidebar.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::{Block, Paragraph};

/// Draw the empty chat list; T13 fills it from the store.
pub(crate) fn draw(frame: &mut Frame, area: Rect) {
    let block = Block::bordered().title(" Chats ");
    frame.render_widget(Paragraph::new("No chats yet").block(block), area);
}
