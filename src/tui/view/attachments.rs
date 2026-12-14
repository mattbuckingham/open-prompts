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
        app.set_chip_columns(Vec::new());
        return;
    }
    let theme = app.theme();
    let mut spans = Vec::new();
    let mut columns = Vec::new();
    let mut column = area.x;
    for (index, image) in images.iter().enumerate() {
        if index > 0 {
            spans.push(Span::raw("  "));
            column = column.saturating_add(2);
        }
        let large = u64::from(image.bytes) > app.image_warn_bytes();
        let mut style = if large { theme.warning() } else { theme.base() };
        if app.focus() == Focus::Attachments && app.selected_image() == index {
            style = style.add_modifier(Modifier::REVERSED);
        }
        let bytes = format_bytes(u64::from(image.bytes));
        let text = format!(
            " {} · {}×{} · {bytes} ",
            image.filename, image.width, image.height
        );
        let width = u16::try_from(Span::raw(text.clone()).width()).unwrap_or(u16::MAX);
        columns.push((index, column, column.saturating_add(width)));
        column = column.saturating_add(width);
        spans.push(Span::styled(text, style));
    }
    app.set_chip_columns(columns);
    frame.render_widget(Paragraph::new(Line::from(spans)).style(theme.base()), area);
}
