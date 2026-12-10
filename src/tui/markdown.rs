//! Renders Markdown to ratatui `Text`.
//!
//! Rendering is display-only; the stored message text is never modified. The
//! renderer keeps enough structure for a terminal (headings, lists, quotes,
//! rules, links, inline code and fenced code) and delegates fenced blocks to
//! `highlight` for optional syntax colours.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};

use super::highlight;

/// Render `markdown` as styled lines.
///
/// `width` is the width available to the conversation pane. It is used for
/// rules and to hard-wrap fenced code so those blocks stay readable when the
/// terminal is narrow.
pub(crate) fn render(markdown: &str, width: u16) -> Text<'static> {
    let mut renderer = Renderer::new(width);
    for event in Parser::new_ext(markdown, Options::empty()) {
        renderer.event(event);
    }
    renderer.finish()
}

/// A list being rendered: `Some(n)` for an ordered list's next number.
struct ListState {
    /// The next number to print, or `None` for a bullet list.
    next: Option<u64>,
}

/// A fenced code block being collected before it is highlighted.
struct CodeBlock {
    /// The language token from the fence, or an empty string.
    language: String,
    /// The raw block text.
    text: String,
}

/// State for one Markdown document.
struct Renderer {
    /// Completed lines.
    lines: Vec<Line<'static>>,
    /// The line currently being built.
    spans: Vec<Span<'static>>,
    /// Whether the current line has visible text (prefixes alone do not count).
    line_has_text: bool,
    /// The inline style to apply to new text.
    style: Style,
    /// Styles to restore when an inline span ends.
    style_stack: Vec<Style>,
    /// The nesting depth of block quotes.
    quote_depth: usize,
    /// The open lists, innermost last.
    lists: Vec<ListState>,
    /// The marker for the next list-item line, until that line starts.
    pending_marker: Option<String>,
    /// The code block being collected, if any.
    code: Option<CodeBlock>,
    /// The destinations of open links and images, innermost last.
    link_destinations: Vec<String>,
    /// The width available for rules and code wrapping.
    width: usize,
}

impl Renderer {
    /// Start a renderer for a pane `width` columns wide.
    fn new(width: u16) -> Renderer {
        Renderer {
            lines: Vec::new(),
            spans: Vec::new(),
            line_has_text: false,
            style: Style::new(),
            style_stack: Vec::new(),
            quote_depth: 0,
            lists: Vec::new(),
            pending_marker: None,
            code: None,
            link_destinations: Vec::new(),
            width: usize::from(width.max(1)),
        }
    }

    /// Apply one parser event.
    fn event(&mut self, event: Event<'_>) {
        if let Event::End(TagEnd::CodeBlock) = event {
            if let Some(block) = self.code.take() {
                self.code_block(&block);
            }
            self.blank_line();
            return;
        }
        if self.code.is_some() {
            match event {
                Event::Text(text) => self.code_text(&text),
                Event::SoftBreak | Event::HardBreak => self.code_text("\n"),
                _ => {}
            }
            return;
        }

        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => self.text(&text),
            Event::Code(code) => self.inline_code(&code),
            Event::SoftBreak => self.end_line(),
            Event::HardBreak => self.end_line(),
            Event::Rule => self.rule(),
            Event::Html(html) | Event::InlineHtml(html) => self.text(&html),
            Event::TaskListMarker(checked) => {
                let marker = if checked { "[x] " } else { "[ ] " };
                self.text(marker);
            }
            Event::FootnoteReference(name) => self.text(&format!("[^{name}]")),
            _ => {}
        }
    }

    /// Handle the start of a block or inline element.
    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { level, .. } => {
                self.end_line();
                self.push_style(heading_style(level));
            }
            Tag::BlockQuote(_) => {
                self.end_line();
                self.quote_depth += 1;
            }
            Tag::CodeBlock(kind) => {
                self.end_line();
                self.blank_line();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                self.code = Some(CodeBlock {
                    language,
                    text: String::new(),
                });
            }
            Tag::List(first) => {
                self.end_line();
                if self.lists.is_empty() {
                    self.blank_line();
                }
                self.lists.push(ListState { next: first });
            }
            Tag::Item => {
                self.end_line();
                let marker = match self.lists.last_mut() {
                    Some(state) => match state.next {
                        Some(number) => {
                            state.next = Some(number + 1);
                            format!("{number}. ")
                        }
                        None => "• ".to_string(),
                    },
                    None => String::new(),
                };
                self.pending_marker = Some(marker);
            }
            Tag::Emphasis => self.push_style(Style::new().add_modifier(Modifier::ITALIC)),
            Tag::Strong => self.push_style(Style::new().add_modifier(Modifier::BOLD)),
            Tag::Strikethrough => {
                self.push_style(Style::new().add_modifier(Modifier::CROSSED_OUT));
            }
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                self.link_destinations.push(dest_url.to_string());
            }
            _ => {}
        }
    }

    /// Handle the end of a block or inline element.
    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => {
                self.end_line();
                if self.lists.is_empty() {
                    self.blank_line();
                }
            }
            TagEnd::Heading(_) => {
                self.end_line();
                self.pop_style();
                self.blank_line();
            }
            TagEnd::BlockQuote(_) => {
                self.end_line();
                self.quote_depth = self.quote_depth.saturating_sub(1);
                self.blank_line();
            }
            TagEnd::List(_) => {
                self.end_line();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.blank_line();
                }
            }
            TagEnd::Item => self.end_line(),
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => self.pop_style(),
            TagEnd::Link | TagEnd::Image => {
                if let Some(destination) = self.link_destinations.pop()
                    && !destination.is_empty()
                {
                    self.styled_text(&format!(" ({destination})"), Style::new().fg(Color::Blue));
                }
            }
            _ => {}
        }
    }

    /// Append inline text with the current style.
    fn text(&mut self, text: &str) {
        self.start_line();
        self.spans.push(Span::styled(text.to_string(), self.style));
        self.line_has_text = true;
    }

    /// Append inline code with its own style.
    fn inline_code(&mut self, code: &str) {
        self.styled_text(code, Style::new().fg(Color::Yellow));
    }

    /// Append styled text.
    fn styled_text(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        self.start_line();
        self.spans.push(Span::styled(text.to_string(), style));
        self.line_has_text = true;
    }

    /// Append text to the code block being collected.
    fn code_text(&mut self, text: &str) {
        if let Some(block) = &mut self.code {
            block.text.push_str(text);
        }
    }

    /// Finish the current code block, highlighting it when possible.
    fn code_block(&mut self, block: &CodeBlock) {
        let code = block.text.trim_end_matches('\n');
        if code.is_empty() {
            return;
        }
        match highlight::highlight_code(&block.language, code) {
            Some(lines) => {
                for line in lines {
                    self.lines.extend(wrap_line(line, self.width));
                }
            }
            None => {
                for line in code.split('\n') {
                    let line = Line::raw(line.to_string());
                    self.lines.extend(wrap_line(line, self.width));
                }
            }
        }
    }

    /// Add a horizontal rule as wide as the pane.
    fn rule(&mut self) {
        self.end_line();
        self.blank_line();
        self.lines.push(Line::styled(
            "─".repeat(self.width),
            Style::new().fg(Color::DarkGray),
        ));
        self.blank_line();
    }

    /// Start the current line, adding quote and list prefixes.
    fn start_line(&mut self) {
        if !self.spans.is_empty() {
            return;
        }
        for _ in 0..self.quote_depth {
            self.spans
                .push(Span::styled("> ", Style::new().fg(Color::DarkGray)));
        }
        if let Some(depth) = self.lists.len().checked_sub(1) {
            let indent = "  ".repeat(depth);
            match self.pending_marker.take() {
                Some(marker) => self.spans.push(Span::styled(
                    format!("{indent}{marker}"),
                    Style::new().fg(Color::Cyan),
                )),
                None => self.spans.push(Span::raw(format!("{indent}  "))),
            }
        }
    }

    /// Push the current line if it has text, then reset it.
    fn end_line(&mut self) {
        if self.line_has_text {
            self.lines.push(Line::from(std::mem::take(&mut self.spans)));
        } else {
            self.spans.clear();
        }
        self.line_has_text = false;
    }

    /// Add one blank separator line unless the previous line is already blank.
    fn blank_line(&mut self) {
        self.end_line();
        if self.lines.last().is_some_and(|line| line.width() > 0) {
            self.lines.push(Line::raw(""));
        }
    }

    /// Save the current style and switch to `style`.
    fn push_style(&mut self, style: Style) {
        self.style_stack.push(self.style);
        self.style = self.style.patch(style);
    }

    /// Restore the style saved by the matching `push_style`.
    fn pop_style(&mut self) {
        if let Some(style) = self.style_stack.pop() {
            self.style = style;
        }
    }

    /// Finish the document.
    fn finish(mut self) -> Text<'static> {
        self.end_line();
        while self.lines.last().is_some_and(|line| line.width() == 0) {
            self.lines.pop();
        }
        Text::from(self.lines)
    }
}

/// Wrap every line in `text` so no piece is wider than `width` characters.
pub(crate) fn wrap_text(text: Text<'static>, width: u16) -> Text<'static> {
    let width = usize::from(width.max(1));
    let mut wrapped = Vec::new();
    for line in text.lines {
        wrapped.extend(wrap_line(line, width));
    }
    Text::from(wrapped)
}

/// The style for a heading level.
fn heading_style(level: HeadingLevel) -> Style {
    let colour = match level {
        HeadingLevel::H1 => Color::Cyan,
        HeadingLevel::H2 => Color::Green,
        HeadingLevel::H3 => Color::Yellow,
        _ => Color::White,
    };
    Style::new()
        .fg(colour)
        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Render and join each line's spans into its visible text.
    fn lines(markdown: &str) -> Vec<String> {
        render(markdown, 40)
            .lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn renders_headings_without_markers() {
        let rendered = render("# Title\n\n## Subtitle", 40);
        assert_eq!(rendered.lines[0].spans[0].content.as_ref(), "Title");
        assert!(
            rendered.lines[0]
                .spans
                .iter()
                .any(|span| span.style.add_modifier.contains(Modifier::BOLD))
        );
        assert_eq!(
            lines("# Title\n\n## Subtitle"),
            vec!["Title", "", "Subtitle"]
        );
    }

    #[test]
    fn renders_bullet_and_ordered_lists() {
        assert_eq!(lines("- one\n- two"), vec!["• one", "• two"]);
        assert_eq!(lines("3. three\n4. four"), vec!["3. three", "4. four"]);
    }

    #[test]
    fn renders_nested_lists_with_indentation() {
        assert_eq!(lines("- outer\n  - inner"), vec!["• outer", "  • inner"]);
    }

    #[test]
    fn renders_inline_code_and_emphasis() {
        let rendered = render("Use `cargo test` for **bold** and *soft* text.", 80);
        let text = rendered.lines[0]
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect::<String>();
        assert_eq!(text, "Use cargo test for bold and soft text.");

        let code = rendered.lines[0]
            .spans
            .iter()
            .find(|span| span.content.as_ref() == "cargo test");
        let code = code.unwrap_or_else(|| panic!("inline code span missing"));
        assert_eq!(code.style.fg, Some(Color::Yellow));

        let bold = rendered.lines[0]
            .spans
            .iter()
            .find(|span| span.content.as_ref() == "bold");
        let bold = bold.unwrap_or_else(|| panic!("bold span missing"));
        assert!(bold.style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn renders_links_as_text_and_destination() {
        assert_eq!(
            lines("Read [the docs](https://example.com/docs)."),
            vec!["Read the docs (https://example.com/docs)."]
        );
    }

    #[test]
    fn renders_fenced_code_as_its_text() {
        let rendered = lines("```rust\nfn main() {}\n```");
        assert_eq!(rendered, vec!["fn main() {}"]);
    }

    #[test]
    fn wraps_long_code_lines_at_the_pane_width() {
        let rendered = render("```\nabcdef\n```", 3);
        let text: Vec<String> = rendered
            .lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect();
        assert_eq!(text, vec!["abc", "def"]);
    }

    #[test]
    fn renders_quotes_and_rules() {
        assert_eq!(lines("> quoted"), vec!["> quoted"]);

        let rule = render("---", 5);
        assert_eq!(rule.lines[0].spans[0].content.as_ref(), "─────");
    }

    #[test]
    fn blank_markdown_renders_no_lines() {
        assert!(render("   \n\n", 40).lines.is_empty());
    }

    #[test]
    fn repeated_blank_lines_collapse_to_one() {
        assert_eq!(lines("a\n\n\n\nb"), vec!["a", "", "b"]);
    }
}
