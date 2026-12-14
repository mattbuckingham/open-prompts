//! Modal screens, each with its own state, key handling and drawing.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Clear;

/// Blank an overlay's area so no pane shows through it.
pub(crate) fn clear(frame: &mut Frame, area: Rect) {
    frame.render_widget(Clear, area);
}

/// Lines one wheel step scrolls.
pub(crate) const WHEEL_LINES: i16 = 3;

/// Rows one wheel step moves a selectable list.
pub(crate) const WHEEL_ROWS: usize = 3;

pub(crate) mod attach_path;
pub(crate) mod confirm;
pub(crate) mod exchange_log;
pub(crate) mod help;
pub(crate) mod model_picker;
pub(crate) mod palette;
pub(crate) mod params_editor;
pub(crate) mod request_preview;
pub(crate) mod text_input;
