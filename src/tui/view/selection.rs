//! Rendered conversation text selection: cell highlighting and the copied text.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::super::app::{CodeLabelLine, LineColumn, TextSelection};
use super::super::markdown::Continuation;

/// The selection's start and end in reading order, both inclusive.
fn ordered(selection: TextSelection) -> (LineColumn, LineColumn) {
    if (selection.anchor.line, selection.anchor.column)
        <= (selection.head.line, selection.head.column)
    {
        (selection.anchor, selection.head)
    } else {
        (selection.head, selection.anchor)
    }
}

/// Reverse the selected cells on the visible lines without touching the layout.
pub(crate) fn apply_highlight(
    lines: &mut [Line<'static>],
    selection: TextSelection,
    offset: usize,
    height: u16,
    width: u16,
) {
    let (start, end) = ordered(selection);
    let first_visible = offset;
    let last_visible = offset.saturating_add(usize::from(height));
    for line_index in start.line..=end.line {
        if line_index < first_visible || line_index >= last_visible {
            continue;
        }
        let Some(line) = lines.get_mut(line_index) else {
            continue;
        };
        let from = if line_index == start.line {
            start.column
        } else {
            0
        };
        let to = if line_index == end.line {
            end.column
        } else {
            width.saturating_sub(1)
        };
        if from > to {
            continue;
        }
        *line = reverse_columns(line, from, to);
    }
}

fn reverse_columns(line: &Line<'static>, from: u16, to: u16) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut column: u16 = 0;
    for span in &line.spans {
        for character in span.content.chars() {
            let character_width = char_width(character);
            let end = column.saturating_add(character_width).saturating_sub(1);
            let highlighted = end >= from && column <= to;
            let style = if highlighted {
                span.style.add_modifier(Modifier::REVERSED)
            } else {
                span.style
            };
            push_styled(&mut spans, character, style);
            column = column.saturating_add(character_width);
        }
    }
    Line::from(spans)
}

fn push_styled(spans: &mut Vec<Span<'static>>, character: char, style: Style) {
    match spans.last_mut() {
        Some(span) if span.style == style => span.content.to_mut().push(character),
        _ => spans.push(Span::styled(character.to_string(), style)),
    }
}

/// The text of the selected rendered cells, with selection marks and code
/// label lines dropped, wrapped lines joined back and trailing spaces trimmed.
pub(crate) fn extract_selection(
    lines: &[Line<'static>],
    continuations: &[Continuation],
    code_labels: &[CodeLabelLine],
    selection: TextSelection,
) -> String {
    let (start, end) = ordered(selection);
    let mut out = String::new();
    for line_index in start.line..=end.line {
        let Some(line) = lines.get(line_index) else {
            break;
        };
        if code_labels.iter().any(|label| label.line == line_index) {
            continue;
        }
        let from = if line_index == start.line {
            start.column
        } else {
            0
        };
        let to = if line_index == end.line {
            end.column
        } else {
            u16::MAX
        };
        let text = slice_line(line, from, to);
        let text = text.trim_end_matches(' ');
        if text.trim().is_empty() {
            continue;
        }
        let continuation = continuations
            .get(line_index)
            .copied()
            .unwrap_or(Continuation::None);
        match continuation {
            Continuation::None => {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(text);
            }
            Continuation::Word => out.push_str(text),
            Continuation::Space => {
                if !out.is_empty() && !out.ends_with(' ') && !text.starts_with(' ') {
                    out.push(' ');
                }
                out.push_str(text);
            }
        }
    }
    out
}

fn slice_line(line: &Line<'static>, from: u16, to: u16) -> String {
    let mut out = String::new();
    let mut column: u16 = 0;
    let mut first = true;
    for span in &line.spans {
        if first && span.content.as_ref() == "▌ " {
            let width = u16::try_from(Span::raw("▌ ").width()).unwrap_or(2);
            column = column.saturating_add(width);
            first = false;
            continue;
        }
        first = false;
        for character in span.content.chars() {
            let character_width = char_width(character);
            let end = column.saturating_add(character_width).saturating_sub(1);
            if end >= from && column <= to {
                out.push(character);
            }
            column = column.saturating_add(character_width);
        }
    }
    out
}

fn char_width(character: char) -> u16 {
    u16::try_from(Span::raw(character.to_string()).width()).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection(anchor: (usize, u16), head: (usize, u16)) -> TextSelection {
        TextSelection {
            anchor: LineColumn {
                line: anchor.0,
                column: anchor.1,
            },
            head: LineColumn {
                line: head.0,
                column: head.1,
            },
        }
    }

    fn lines(items: &[&str]) -> Vec<Line<'static>> {
        items
            .iter()
            .map(|line| Line::raw((*line).to_string()))
            .collect()
    }

    #[test]
    fn highlight_reverses_only_the_selected_cells() {
        let mut rendered = vec![Line::raw("abcdef".to_string())];
        apply_highlight(&mut rendered, selection((0, 1), (0, 3)), 0, 5, 10);
        let reversed: String = rendered[0]
            .spans
            .iter()
            .map(|span| {
                let mark = if span.style.add_modifier.contains(Modifier::REVERSED) {
                    "+"
                } else {
                    ""
                };
                format!("{mark}{}", span.content)
            })
            .collect();
        assert_eq!(reversed, "a+bcdef");
    }

    #[test]
    fn highlight_skips_lines_outside_the_viewport() {
        let mut rendered = lines(&["one", "two"]);
        apply_highlight(&mut rendered, selection((0, 0), (1, 1)), 1, 1, 10);
        assert!(
            !rendered[0]
                .spans
                .iter()
                .any(|span| span.style.add_modifier.contains(Modifier::REVERSED))
        );
        assert!(
            rendered[1]
                .spans
                .iter()
                .any(|span| span.style.add_modifier.contains(Modifier::REVERSED))
        );
    }

    #[test]
    fn extract_joins_wrapped_lines_and_keeps_one_paragraph_break() {
        let rendered = lines(&["first long", "paragraph end", "", "second para"]);
        let continuations = vec![
            Continuation::None,
            Continuation::Space,
            Continuation::None,
            Continuation::None,
        ];
        let text = extract_selection(&rendered, &continuations, &[], selection((0, 6), (3, 5)));
        assert_eq!(text, "long paragraph end\nsecond");
    }

    #[test]
    fn extract_joins_a_word_split_with_no_space() {
        let rendered = lines(&["abcdef", "gh"]);
        let continuations = vec![Continuation::None, Continuation::Word];
        let text = extract_selection(&rendered, &continuations, &[], selection((0, 0), (1, 1)));
        assert_eq!(text, "abcdefgh");
    }

    #[test]
    fn extract_drops_the_selection_mark_and_code_label_lines() {
        let marked = Line::from(vec![
            Span::styled("▌ ", Style::new()),
            Span::raw("hello".to_string()),
        ]);
        let rendered = vec![
            marked,
            Line::raw("rust  copy".to_string()),
            Line::raw("code".to_string()),
        ];
        let labels = vec![CodeLabelLine {
            line: 1,
            message_id: None,
            block: 0,
        }];
        let text = extract_selection(
            &rendered,
            &[Continuation::None, Continuation::None, Continuation::None],
            &labels,
            selection((0, 0), (2, 3)),
        );
        assert_eq!(text, "hello\ncode");
    }
}
