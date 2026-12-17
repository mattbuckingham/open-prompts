//! The Markdown event renderer: parser events to styled lines.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};

use super::super::highlight;
use super::super::theme::Theme;
use super::wrap::{Continuation, wrap_marked};

/// A code block's label line and the block it copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeLabel {
    pub(crate) line: usize,
    pub(crate) block: usize,
}

/// Rendered Markdown with the metadata the conversation needs for clicks and
/// copy selection.
#[derive(Debug, Clone)]
pub(crate) struct Rendered {
    pub(crate) lines: Vec<Line<'static>>,
    /// Parallel to `lines`.
    pub(crate) continuations: Vec<Continuation>,
    pub(crate) code_labels: Vec<CodeLabel>,
}

#[cfg(test)]
impl Rendered {
    pub(crate) fn plain(text: &str) -> Rendered {
        let lines = Text::raw(text.to_string()).lines;
        Rendered {
            continuations: vec![Continuation::None; lines.len()],
            lines,
            code_labels: Vec::new(),
        }
    }
}

/// `width` is the width available to the conversation pane. It is used for
/// rules and to wrap the finished document.
pub(crate) fn render(markdown: &str, width: u16, theme: Theme) -> Rendered {
    let mut renderer = Renderer::new(width, theme);
    for event in Parser::new_ext(markdown, Options::empty()) {
        renderer.event(event);
    }
    let (text, labels) = renderer.finish();
    let wrapped = wrap_marked(text, width);
    let code_labels = labels
        .into_iter()
        .map(|(line, block)| CodeLabel {
            line: wrapped.starts.get(line).copied().unwrap_or(line),
            block,
        })
        .collect();
    Rendered {
        lines: wrapped.text.lines,
        continuations: wrapped.continuations,
        code_labels,
    }
}

struct ListState {
    /// The next number to print, or `None` for a bullet list.
    next: Option<u64>,
}

struct CodeBlock {
    /// The language token from the fence, or an empty string.
    language: String,
    text: String,
    fenced: bool,
    /// The block's position among all code blocks in the message.
    index: usize,
}

struct Renderer {
    lines: Vec<Line<'static>>,
    spans: Vec<Span<'static>>,
    /// Prefixes alone do not count as visible text.
    line_has_text: bool,
    style: Style,
    style_stack: Vec<Style>,
    quote_depth: usize,
    /// The open lists, innermost last.
    lists: Vec<ListState>,
    /// The marker for the next list-item line, until that line starts.
    pending_marker: Option<String>,
    code: Option<CodeBlock>,
    /// How many code blocks have started, including indented ones.
    block_count: usize,
    /// The label lines pushed so far, as `(line index, block index)`.
    code_labels: Vec<(usize, usize)>,
    /// The destinations of open links and images, innermost last.
    link_destinations: Vec<String>,
    /// The width available for rules.
    width: usize,
    theme: Theme,
}

impl Renderer {
    fn new(width: u16, theme: Theme) -> Renderer {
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
            block_count: 0,
            code_labels: Vec::new(),
            link_destinations: Vec::new(),
            width: usize::from(width.max(1)),
            theme,
        }
    }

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

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { level, .. } => {
                self.end_line();
                self.push_style(heading_style(level, self.theme));
            }
            Tag::BlockQuote(_) => {
                self.end_line();
                self.quote_depth += 1;
            }
            Tag::CodeBlock(kind) => self.start_code_block(kind),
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

    fn start_code_block(&mut self, kind: CodeBlockKind<'_>) {
        self.end_line();
        self.blank_line();
        let (language, fenced) = match kind {
            CodeBlockKind::Fenced(info) => (
                info.split_whitespace().next().unwrap_or("").to_string(),
                true,
            ),
            CodeBlockKind::Indented => (String::new(), false),
        };
        self.code = Some(CodeBlock {
            language,
            text: String::new(),
            fenced,
            index: self.block_count,
        });
        self.block_count += 1;
    }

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
                    self.styled_text(&format!(" ({destination})"), self.theme.link());
                }
            }
            _ => {}
        }
    }

    fn text(&mut self, text: &str) {
        self.start_line();
        self.spans.push(Span::styled(text.to_string(), self.style));
        self.line_has_text = true;
    }

    fn inline_code(&mut self, code: &str) {
        self.styled_text(code, self.theme.inline_code());
    }

    fn styled_text(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        self.start_line();
        self.spans.push(Span::styled(text.to_string(), style));
        self.line_has_text = true;
    }

    fn code_text(&mut self, text: &str) {
        if let Some(block) = &mut self.code {
            block.text.push_str(text);
        }
    }

    fn code_block(&mut self, block: &CodeBlock) {
        if block.fenced {
            self.code_labels.push((self.lines.len(), block.index));
            self.lines
                .push(code_label_line(&block.language, self.width, self.theme));
        }
        let code = block.text.trim_end_matches('\n');
        if code.is_empty() {
            return;
        }
        match highlight::highlight_code(&block.language, code, self.theme) {
            Some(lines) => self.lines.extend(lines),
            None => {
                for line in code.split('\n') {
                    self.lines.push(Line::raw(line.to_string()));
                }
            }
        }
    }

    fn rule(&mut self) {
        self.end_line();
        self.blank_line();
        self.lines
            .push(Line::styled("─".repeat(self.width), self.theme.quote()));
        self.blank_line();
    }

    fn start_line(&mut self) {
        if !self.spans.is_empty() {
            return;
        }
        for _ in 0..self.quote_depth {
            self.spans.push(Span::styled("> ", self.theme.quote()));
        }
        if let Some(depth) = self.lists.len().checked_sub(1) {
            let indent = "  ".repeat(depth);
            match self.pending_marker.take() {
                Some(marker) => self.spans.push(Span::styled(
                    format!("{indent}{marker}"),
                    self.theme.accent(),
                )),
                None => self.spans.push(Span::raw(format!("{indent}  "))),
            }
        }
    }

    fn end_line(&mut self) {
        if self.line_has_text {
            self.lines.push(Line::from(std::mem::take(&mut self.spans)));
        } else {
            self.spans.clear();
        }
        self.line_has_text = false;
    }

    fn blank_line(&mut self) {
        self.end_line();
        if self.lines.last().is_some_and(|line| line.width() > 0) {
            self.lines.push(Line::raw(""));
        }
    }

    fn push_style(&mut self, style: Style) {
        self.style_stack.push(self.style);
        self.style = self.style.patch(style);
    }

    fn pop_style(&mut self) {
        if let Some(style) = self.style_stack.pop() {
            self.style = style;
        }
    }

    fn finish(mut self) -> (Text<'static>, Vec<(usize, usize)>) {
        self.end_line();
        while self.lines.last().is_some_and(|line| line.width() == 0) {
            self.lines.pop();
        }
        (Text::from(self.lines), self.code_labels)
    }
}

/// The label line above a fenced block: its language on the left, `copy`
/// right-aligned so a click can hit it.
fn code_label_line(language: &str, width: usize, theme: Theme) -> Line<'static> {
    let copy = "copy";
    let copy_width = copy.len();
    if width <= copy_width {
        return Line::from(Span::styled(
            copy.chars().take(width).collect::<String>(),
            theme.accent(),
        ));
    }
    let max_language = width - copy_width - 1;
    let language = clip_left(language, max_language);
    let language_width = Span::raw(language.as_str()).width();
    let padding = width - language_width - copy_width;
    let mut spans = Vec::new();
    if !language.is_empty() {
        spans.push(Span::styled(language, theme.muted()));
    }
    if padding > 0 {
        spans.push(Span::styled(" ".repeat(padding), theme.muted()));
    }
    spans.push(Span::styled(copy.to_string(), theme.accent()));
    Line::from(spans)
}

fn clip_left(text: &str, width: usize) -> String {
    let mut clipped = String::new();
    let mut used = 0;
    for character in text.chars() {
        let character_width = Span::raw(character.to_string()).width();
        if used + character_width > width {
            break;
        }
        clipped.push(character);
        used += character_width;
    }
    clipped
}

fn heading_style(level: HeadingLevel, theme: Theme) -> Style {
    let style = match level {
        HeadingLevel::H1 => theme.accent(),
        HeadingLevel::H2 => theme.success(),
        HeadingLevel::H3 => theme.warning(),
        _ => theme.heading(),
    };
    style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
}
