//! Width-aware wrapping for rendered `Text`.

use ratatui::text::{Line, Span, Text};

/// Wrap every line in `text` so no piece is wider than `width` characters.
pub(crate) fn wrap_text(text: Text<'static>, width: u16) -> Text<'static> {
    let width = usize::from(width.max(1));
    let mut wrapped = Vec::new();
    for line in text.lines {
        wrapped.extend(wrap_line(line, width));
    }
    Text::from(wrapped)
}

/// Split one styled line so no piece is wider than `width` characters.
fn wrap_line(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    let mut wrapped = Vec::new();
    let mut current: Vec<Span<'static>> = Vec::new();
    let mut used = 0;

    for span in line.spans {
        let style = span.style;
        let mut rest = span.content.into_owned();
        while !rest.is_empty() {
            let available = width.saturating_sub(used);
            if available == 0 {
                wrapped.push(Line::from(std::mem::take(&mut current)));
                used = 0;
                continue;
            }
            if rest.chars().count() <= available {
                used += rest.chars().count();
                current.push(Span::styled(rest, style));
                break;
            }
            let split = rest
                .char_indices()
                .nth(available)
                .map(|(index, _)| index)
                .unwrap_or(rest.len());
            current.push(Span::styled(rest[..split].to_string(), style));
            wrapped.push(Line::from(std::mem::take(&mut current)));
            rest = rest[split..].to_string();
            used = 0;
        }
    }

    if !current.is_empty() {
        wrapped.push(Line::from(current));
    }
    if wrapped.is_empty() {
        wrapped.push(Line::raw(""));
    }
    wrapped
}
