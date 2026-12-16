//! Maps a click inside a bordered textarea to a text cell.
//! Pure geometry; the caller moves the cursor.

use ratatui::layout::{Position, Rect};
use ratatui_textarea::TextArea;

/// The text cursor cell under `point`, which must be inside `inner`.
///
/// The textarea scrolls its own viewport, so the clicked row and column count
/// from the scrolled text rather than from the box.
pub(crate) fn textarea_cell(
    textarea: &TextArea<'static>,
    inner: Rect,
    point: Position,
) -> (u16, u16) {
    let (row_scroll, column_scroll) = textarea.scroll_offset();
    let row = usize::from(point.y.saturating_sub(inner.y) + row_scroll);
    let column = usize::from(point.x.saturating_sub(inner.x) + column_scroll);
    let cell = textarea.screen_to_data(row, column);
    (
        u16::try_from(cell.0).unwrap_or(u16::MAX),
        u16::try_from(cell.1).unwrap_or(u16::MAX),
    )
}

#[cfg(test)]
mod tests {
    use ratatui::buffer::Buffer;
    use ratatui::widgets::{Block, Widget};

    use super::*;

    fn prompt(lines: &[&str]) -> (TextArea<'static>, Rect) {
        let mut prompt = TextArea::new(lines.iter().map(|line| (*line).to_string()).collect());
        prompt.set_block(Block::bordered().title(" Prompt "));
        let area = Rect::new(0, 0, 30, 6);
        let mut buffer = Buffer::empty(area);
        (&prompt).render(area, &mut buffer);
        (prompt, area)
    }

    #[test]
    fn a_click_maps_to_the_text_cell() {
        let (prompt, area) = prompt(&["hello", "world"]);
        let inner = Block::bordered().inner(area);
        let point = Position::new(inner.x + 2, inner.y + 1);
        assert_eq!(textarea_cell(&prompt, inner, point), (1, 2));
    }

    #[test]
    fn a_click_past_the_end_of_a_line_lands_at_its_end() {
        let (prompt, area) = prompt(&["hello", "hi"]);
        let inner = Block::bordered().inner(area);
        let point = Position::new(inner.x + 20, inner.y + 1);
        assert_eq!(textarea_cell(&prompt, inner, point), (1, 2));
    }

    #[test]
    fn a_click_allows_for_the_textarea_scroll() {
        let lines: Vec<String> = (0..20).map(|index| format!("line {index}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (mut prompt, area) = prompt(&refs);
        prompt.scroll((5, 0));
        assert_eq!(prompt.scroll_offset().0, 5);
        let inner = Block::bordered().inner(area);
        let point = Position::new(inner.x + 3, inner.y);
        assert_eq!(textarea_cell(&prompt, inner, point), (5, 3));
    }
}
