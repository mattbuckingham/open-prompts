//! Behaviour tests for the Markdown renderer.

use ratatui::style::{Color, Modifier};

use super::*;

/// Render and join each line's spans into its visible text.
fn lines(markdown: &str) -> Vec<String> {
    render(markdown, 80)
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
