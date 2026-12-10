//! The prompt box.

use ratatui::Frame;
use ratatui::layout::Rect;

use super::super::app::App;

/// Draw the prompt text box, including its cursor.
pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    frame.render_widget(app.prompt(), area);
}
