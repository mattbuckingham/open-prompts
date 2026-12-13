//! Width-aware wrapping for rendered `Text`.
//!
//! Widths are display columns, not characters: a CJK ideograph or an emoji
//! takes two columns, and a combining mark takes none. A wide character that
//! does not fit in the remaining space moves to the next line.

use ratatui::style::Style;
use ratatui::text::{Line, Span, Text};

/// Wrap every line in `text` so no piece is wider than `width` columns.
pub(crate) fn wrap_text(text: Text<'static>, width: u16) -> Text<'static> {
    let width = usize::from(width.max(1));
    let mut wrapped = Vec::new();
    for line in text.lines {
        wrapped.extend(wrap_line(line, width));
    }
    Text::from(wrapped)
}

/// One character with the style it was drawn in.
struct Piece {
    character: char,
    style: Style,
}

/// Split one styled line so no piece is wider than `width` columns.
///
/// A line breaks at its last space; a word longer than the whole line is split
/// at the column count. The span styles come through unchanged.
fn wrap_line(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    let mut pieces = Vec::new();
    for span in line.spans {
        let style = span.style;
        for character in span.content.chars() {
            pieces.push(Piece { character, style });
        }
    }

    let mut lines: Vec<Vec<Piece>> = Vec::new();
    let mut current: Vec<Piece> = Vec::new();
    let mut used = 0;

    for piece in pieces {
        let piece_width = char_width(piece.character);
        while used + piece_width > width && used > 0 {
            wrap_current(&mut lines, &mut current, &mut used);
        }
        used += piece_width;
        current.push(piece);
    }

    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(Vec::new());
    }
    lines.into_iter().map(build_line).collect()
}

/// End the current line at its last space, or at its end when it has none.
fn wrap_current(lines: &mut Vec<Vec<Piece>>, current: &mut Vec<Piece>, used: &mut usize) {
    let Some(space) = current.iter().rposition(|piece| piece.character == ' ') else {
        lines.push(std::mem::take(current));
        *used = 0;
        return;
    };

    let mut tail = current.split_off(space + 1);
    current.pop();
    while current.last().is_some_and(|piece| piece.character == ' ') {
        current.pop();
    }
    if !current.is_empty() {
        lines.push(std::mem::take(current));
    }
    while tail.first().is_some_and(|piece| piece.character == ' ') {
        tail.remove(0);
    }
    *current = tail;
    *used = current
        .iter()
        .map(|piece| char_width(piece.character))
        .sum();
}

/// Build a styled line, merging neighbouring characters with the same style.
fn build_line(pieces: Vec<Piece>) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    for piece in pieces {
        match spans.last_mut() {
            Some(span) if span.style == piece.style => {
                span.content.to_mut().push(piece.character);
            }
            _ => spans.push(Span::styled(piece.character.to_string(), piece.style)),
        }
    }
    Line::from(spans)
}

/// One character's display width, measured the way ratatui measures spans.
fn char_width(character: char) -> usize {
    Span::raw(character.to_string()).width()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, width: u16) -> Vec<String> {
        wrap_text(Text::raw(text.to_string()), width)
            .lines
            .into_iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn ascii_wraps_at_the_column_count() {
        assert_eq!(lines("abcdefgh", 4), vec!["abcd", "efgh"]);
        assert_eq!(lines("abcde", 4), vec!["abcd", "e"]);
    }

    #[test]
    fn wide_characters_count_as_two_columns() {
        // Each ideograph is two columns wide.
        assert_eq!(lines("你好世界", 4), vec!["你好", "世界"]);
        assert_eq!(lines("你好世界", 5), vec!["你好", "世界"]);
        assert_eq!(lines("你好世界", 3), vec!["你", "好", "世", "界"]);
    }

    #[test]
    fn an_emoji_moves_to_the_next_line_when_it_does_not_fit() {
        assert_eq!(lines("a🙂b", 2), vec!["a", "🙂", "b"]);
        assert_eq!(lines("🙂🙂", 2), vec!["🙂", "🙂"]);
    }

    #[test]
    fn a_character_wider_than_the_pane_still_makes_progress() {
        assert_eq!(lines("你好", 1), vec!["你", "好"]);
    }

    #[test]
    fn a_paragraph_breaks_at_the_last_space() {
        assert_eq!(
            lines("only after buffering", 12),
            vec!["only after", "buffering"]
        );
        assert_eq!(
            lines("the quick brown fox", 10),
            vec!["the quick", "brown fox"]
        );
    }

    #[test]
    fn a_word_longer_than_the_line_is_split() {
        assert_eq!(
            lines("abcdefghij klm", 4),
            vec!["abcd", "efgh", "ij", "klm"]
        );
    }

    #[test]
    fn styles_survive_a_wrap() {
        use ratatui::style::Style;

        let mut line = Line::default();
        line.spans
            .push(Span::styled("bold words", Style::new().bold()));
        let wrapped = wrap_line(line, 5);
        assert_eq!(wrapped.len(), 2);
        for piece in &wrapped {
            assert!(piece.spans.iter().all(|span| {
                span.style
                    .add_modifier
                    .contains(ratatui::style::Modifier::BOLD)
            }));
        }
    }

    #[test]
    fn empty_lines_are_kept() {
        assert_eq!(lines("", 4), vec![""]);
        assert_eq!(lines("a\n\nb", 4), vec!["a", "", "b"]);
    }
}
