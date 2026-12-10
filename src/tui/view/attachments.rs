//! The attachment chip row.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::super::app::images::format_bytes;
use super::super::app::{App, Focus};

/// Draw one chip per pending image, highlighting the selected chip.
pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let images = app.pending_images();
    if images.is_empty() {
        return;
    }
    let theme = app.theme();
    let mut spans = Vec::new();
    for (index, image) in images.iter().enumerate() {
        if index > 0 {
            spans.push(Span::raw("  "));
        }
        let large = u64::from(image.bytes) > app.image_warn_bytes();
        let mut style = if large { theme.warning() } else { theme.base() };
        if app.focus() == Focus::Attachments && app.selected_image() == index {
            style = style.add_modifier(Modifier::REVERSED);
        }
        let bytes = format_bytes(u64::from(image.bytes));
        spans.push(Span::styled(
            format!(
                " {} · {}×{} · {bytes} ",
                image.filename, image.width, image.height
            ),
            style,
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)).style(theme.base()), area);
}
