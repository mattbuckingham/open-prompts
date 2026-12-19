//! The prompt box.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Block;

use super::super::app::{App, Focus};
use super::focus_block;

pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    frame.render_widget(app.prompt(), area);
    if app.focus() != Focus::Prompt {
        return;
    }
    // Redraw the block so the focused border takes the accent colour without touching
    // the text.
    let block = app
        .prompt()
        .block()
        .cloned()
        .unwrap_or_else(|| Block::bordered().title(" Prompt "));
    frame.render_widget(focus_block(block, app.theme()), area);
}
