//! Width-aware wrapping for rendered `Text`.
//! Widths are display columns, not characters: a wide character that does not
//! fit in the remaining space moves to the next line.

use ratatui::style::Style;
use ratatui::text::{Line, Span, Text};

/// How a wrapped line continues the line before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Continuation {
    /// The first line of something.
    None,
    /// A line split inside a word: join with no separator.
    Word,
    /// A line broken at a space: join with one space.
    Space,
}

pub(crate) struct Wrapped {
    pub(crate) text: Text<'static>,
    /// Parallel to `text.lines`.
    pub(crate) continuations: Vec<Continuation>,
    /// The first output line for each input line.
    pub(crate) starts: Vec<usize>,
}

pub(crate) fn wrap_text(text: Text<'static>, width: u16) -> Text<'static> {
    wrap_marked(text, width).text
}

pub(crate) fn wrap_marked(text: Text<'static>, width: u16) -> Wrapped {
    let width = usize::from(width.max(1));
    let mut lines = Vec::new();
    let mut continuations = Vec::new();
    let mut starts = Vec::new();
    for line in text.lines {
        starts.push(lines.len());
        for (line, continuation) in wrap_line(line, width) {
            lines.push(line);
            continuations.push(continuation);
        }
    }
    Wrapped {
        text: Text::from(lines),
        continuations,
        starts,
    }
}

struct Piece {
    character: char,
    style: Style,
}

/// A line breaks at its last space; a word longer than the whole line is split
/// at the column count. The span styles come through unchanged.
fn wrap_line(line: Line<'static>, width: usize) -> Vec<(Line<'static>, Continuation)> {
    let mut pieces = Vec::new();
    for span in line.spans {
        let style = span.style;
        for character in span.content.chars() {
            pieces.push(Piece { character, style });
        }
    }

    let mut finished: Vec<(Vec<Piece>, Continuation)> = Vec::new();
    let mut current: Vec<Piece> = Vec::new();
    let mut current_continuation = Continuation::None;
    let mut used = 0;

    for piece in pieces {
        let piece_width = char_width(piece.character);
        while used + piece_width > width && used > 0 {
            current_continuation =
                split_current(&mut finished, &mut current, current_continuation, &mut used);
        }
        used += piece_width;
        current.push(piece);
    }

    if !current.is_empty() {
        finished.push((current, current_continuation));
    }
    if finished.is_empty() {
        finished.push((Vec::new(), Continuation::None));
    }
    finished
        .into_iter()
        .map(|(pieces, continuation)| (build_line(pieces), continuation))
        .collect()
}

fn split_current(
    finished: &mut Vec<(Vec<Piece>, Continuation)>,
    current: &mut Vec<Piece>,
    current_continuation: Continuation,
    used: &mut usize,
) -> Continuation {
    let Some(space) = current.iter().rposition(|piece| piece.character == ' ') else {
        finished.push((std::mem::take(current), current_continuation));
        *used = 0;
        return Continuation::Word;
    };

    let mut tail = current.split_off(space + 1);
    current.pop();
    while current.last().is_some_and(|piece| piece.character == ' ') {
        current.pop();
    }
    while tail.first().is_some_and(|piece| piece.character == ' ') {
        tail.remove(0);
    }
    if current.is_empty() {
        *current = tail;
        *used = pieces_width(current);
        return current_continuation;
    }
    finished.push((std::mem::take(current), current_continuation));
    *current = tail;
    *used = pieces_width(current);
    Continuation::Space
}

fn pieces_width(pieces: &[Piece]) -> usize {
    pieces.iter().map(|piece| char_width(piece.character)).sum()
}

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
        for (piece, _) in &wrapped {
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

    #[test]
    fn wrapped_lines_record_how_to_join_them() {
        let wrapped = wrap_marked(Text::raw("the quick brown fox".to_string()), 10);
        assert_eq!(
            wrapped.continuations,
            vec![Continuation::None, Continuation::Space]
        );
        let split = wrap_marked(Text::raw("abcdefgh".to_string()), 4);
        assert_eq!(
            split.continuations,
            vec![Continuation::None, Continuation::Word]
        );
    }

    #[test]
    fn input_line_starts_map_to_the_wrapped_output() {
        let wrapped = wrap_marked(Text::raw("the quick brown fox\nb".to_string()), 10);
        assert_eq!(wrapped.starts, vec![0, 2]);
    }
}
