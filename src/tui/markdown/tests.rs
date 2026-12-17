//! Behaviour tests for the Markdown renderer.

use ratatui::style::Modifier;

use crate::tui::theme::Theme;

use super::*;

fn render_dark(markdown: &str, width: u16) -> Rendered {
    render(markdown, width, Theme::Dark)
}

fn lines(markdown: &str) -> Vec<String> {
    render_dark(markdown, 80)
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
    let rendered = render_dark("# Title\n\n## Subtitle", 40);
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
    let rendered = render_dark("Use `cargo test` for **bold** and *soft* text.", 80);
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
    assert_eq!(code.style.fg, Theme::Dark.inline_code().fg);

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
fn renders_fenced_code_with_a_label_line_and_its_text() {
    let rendered = lines("```rust\nfn main() {}\n```");
    assert_eq!(rendered.len(), 2);
    assert!(rendered[0].starts_with("rust"), "label:\n{}", rendered[0]);
    assert!(rendered[0].ends_with("copy"), "label:\n{}", rendered[0]);
    assert_eq!(rendered[1], "fn main() {}");
}

#[test]
fn wraps_long_code_lines_at_the_pane_width() {
    let rendered = render_dark("```\nabcdef\n```", 3);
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
    assert_eq!(&text[text.len() - 2..], ["abc", "def"]);
}

#[test]
fn renders_quotes_and_rules() {
    assert_eq!(lines("> quoted"), vec!["> quoted"]);

    let rule = render_dark("---", 5);
    assert_eq!(rule.lines[0].spans[0].content.as_ref(), "─────");
}

#[test]
fn blank_markdown_renders_no_lines() {
    assert!(render_dark("   \n\n", 40).lines.is_empty());
}

#[test]
fn repeated_blank_lines_collapse_to_one() {
    assert_eq!(lines("a\n\n\n\nb"), vec!["a", "", "b"]);
}

#[test]
fn markdown_colours_follow_the_theme() {
    let light = render("Use `code` here.", 40, Theme::Light);
    let inline = light.lines[0]
        .spans
        .iter()
        .find(|span| span.content.as_ref() == "code")
        .unwrap_or_else(|| panic!("inline code span missing"));
    assert_eq!(inline.style.fg, Theme::Light.inline_code().fg);
    assert_ne!(Theme::Dark.inline_code().fg, Theme::Light.inline_code().fg);

    let heading = render("#### Fourth level", 40, Theme::Light);
    assert_eq!(
        heading.lines[0].spans[0].style.fg,
        Theme::Light.heading().fg
    );
}
