//! Lazily loaded syntect support for fenced code blocks.
//!
//! Syntax definitions and themes are large, so they are loaded on a background
//! thread the first time a fenced block is rendered. Until the load finishes,
//! code blocks render as plain text. The event loop asks `take_ready_notice`
//! for the one-shot transition so the frame is redrawn with colours.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Once, OnceLock};

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use syntect::highlighting::{FontStyle, Theme, ThemeSet};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

/// The bundled syntect theme used for code blocks.
const THEME_NAME: &str = "base16-ocean.dark";

/// Everything highlighting needs, loaded together off the startup path.
struct Highlighter {
    /// Bundled syntax definitions.
    syntaxes: SyntaxSet,
    /// The theme selected from the bundled themes.
    theme: Theme,
}

/// The loaded highlighter, or `None` while the background load is running.
static HIGHLIGHTER: OnceLock<Highlighter> = OnceLock::new();
/// Guards the one background load per process.
static LOAD_STARTED: Once = Once::new();
/// Whether the "assets are ready" redraw has already been reported.
static READY_REPORTED: AtomicBool = AtomicBool::new(false);

/// Start loading the highlighting assets if this is the first call.
///
/// The load runs on a plain thread because Markdown rendering happens inside
/// the synchronous draw path and must not wait for it.
pub(crate) fn start_loading() {
    LOAD_STARTED.call_once(|| {
        std::thread::spawn(|| {
            let _ = HIGHLIGHTER.set(load());
        });
    });
}

/// Whether the assets have just become available.
///
/// Returns `true` once per process. The event loop uses this to request one
/// redraw after the background load finishes.
pub(crate) fn take_ready_notice() -> bool {
    HIGHLIGHTER.get().is_some() && !READY_REPORTED.swap(true, Ordering::SeqCst)
}

/// Highlight `code` as `language`, or return `None` while assets are loading or
/// when the language is unknown.
pub(crate) fn highlight_code(language: &str, code: &str) -> Option<Vec<Line<'static>>> {
    if language.trim().is_empty() {
        return None;
    }
    start_loading();
    let highlighter = HIGHLIGHTER.get()?;
    let syntax = highlighter
        .syntaxes
        .find_syntax_by_token(language)
        .or_else(|| highlighter.syntaxes.find_syntax_by_extension(language))?;
    let mut lines = syntect::easy::HighlightLines::new(syntax, &highlighter.theme);
    let mut highlighted = Vec::new();

    for line in LinesWithEndings::from(code) {
        let ranges = lines.highlight_line(line, &highlighter.syntaxes).ok()?;
        let spans = ranges
            .into_iter()
            .map(|(style, text)| {
                Span::styled(
                    text.trim_end_matches(['\r', '\n']).to_string(),
                    style_for(style),
                )
            })
            .filter(|span| !span.content.is_empty())
            .collect::<Vec<_>>();
        highlighted.push(Line::from(spans));
    }

    Some(highlighted)
}

/// Build the highlighter from syntect's bundled assets.
fn load() -> Highlighter {
    let syntaxes = SyntaxSet::load_defaults_newlines();
    let themes = ThemeSet::load_defaults();
    let theme = match themes.themes.get(THEME_NAME) {
        Some(theme) => theme.clone(),
        None => themes.themes.values().next().cloned().unwrap_or_default(),
    };
    Highlighter { syntaxes, theme }
}

/// Convert a syntect style to a ratatui style.
fn style_for(style: syntect::highlighting::Style) -> Style {
    let colour = style.foreground;
    let mut converted = Style::new().fg(Color::Rgb(colour.r, colour.g, colour.b));
    if style.font_style.contains(FontStyle::BOLD) {
        converted = converted.add_modifier(Modifier::BOLD);
    }
    if style.font_style.contains(FontStyle::ITALIC) {
        converted = converted.add_modifier(Modifier::ITALIC);
    }
    if style.font_style.contains(FontStyle::UNDERLINE) {
        converted = converted.add_modifier(Modifier::UNDERLINED);
    }
    converted
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Load the assets synchronously so a test never races the background load.
    pub(crate) fn load_now() {
        LOAD_STARTED.call_once(|| {});
        if HIGHLIGHTER.get().is_none() {
            let _ = HIGHLIGHTER.set(load());
        }
    }

    #[test]
    fn highlights_a_known_language() {
        load_now();
        let lines = highlight_code("rust", "fn main() {\n    let x = 1;\n}\n")
            .unwrap_or_else(|| panic!("Rust should be a bundled syntax"));
        assert_eq!(lines.len(), 3);
        let text = lines[0]
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect::<String>();
        assert_eq!(text, "fn main() {");
        assert!(lines[0].spans.iter().any(|span| span.style.fg.is_some()));
    }

    #[test]
    fn an_unknown_language_renders_plainly() {
        load_now();
        assert!(highlight_code("not-a-language", "abc").is_none());
        assert!(highlight_code("", "abc").is_none());
    }
}
