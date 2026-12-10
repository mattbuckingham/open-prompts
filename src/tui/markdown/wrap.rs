//! Width-aware wrapping for rendered `Text`.
//!
//! Widths are display columns, not characters: a CJK ideograph or an emoji
//! takes two columns, and a combining mark takes none. A wide character that
//! does not fit in the remaining space moves to the next line.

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

/// Split one styled line so no piece is wider than `width` columns.
fn wrap_line(line: Line<'static>, width: usize) -> Vec<Line<'static>> {
    let mut wrapped = Vec::new();
    let mut current: Vec<Span<'static>> = Vec::new();
    let mut used = 0;

    for span in line.spans {
        let style = span.style;
        let mut rest = span.content.into_owned();
        while !rest.is_empty() {
            let available = width.saturating_sub(used);
            let first = rest.chars().next().map(char_width).unwrap_or(0);
            if available == 0 || (used > 0 && first > available) {
                wrapped.push(Line::from(std::mem::take(&mut current)));
                used = 0;
                continue;
            }
            let (piece, remainder) = split_at_width(&rest, available);
            used += span_width(&piece);
            current.push(Span::styled(piece, style));
            rest = remainder;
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

/// Split `text` after the last character that fits in `max` columns.
///
/// Returns the piece and the rest. When the first character alone is wider
/// than `max`, it still goes in the piece so the caller can make progress.
fn split_at_width(text: &str, max: usize) -> (String, String) {
    if span_width(text) <= max {
        return (text.to_string(), String::new());
    }
    let mut used = 0;
    let mut split = 0;
    for (index, character) in text.char_indices() {
        let width = char_width(character);
        if used + width > max {
            break;
        }
        used += width;
        split = index + character.len_utf8();
    }
    if split == 0 {
        split = text.chars().next().map(char::len_utf8).unwrap_or(0);
    }
    (text[..split].to_string(), text[split..].to_string())
}

/// One character's display width, measured the way ratatui measures spans.
fn char_width(character: char) -> usize {
    Span::raw(character.to_string()).width()
}

/// A string's display width, measured the way ratatui measures spans.
fn span_width(text: &str) -> usize {
    Span::raw(text).width()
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
    fn empty_lines_are_kept() {
        assert_eq!(lines("", 4), vec![""]);
        assert_eq!(lines("a\n\nb", 4), vec!["a", "", "b"]);
    }
}
