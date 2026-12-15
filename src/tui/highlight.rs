//! Lazily loaded syntect support for fenced code blocks.
//!
//! Syntax definitions and themes are large, so they are loaded on a background
//! thread the first time a fenced block is rendered. Until the load finishes,
//! code blocks render as plain text. The event loop asks `take_ready_notice`
//! for the one-shot transition so the frame is redrawn with colours.

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Once, OnceLock};

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use syntect::highlighting::{Color as SyntectColor, FontStyle, ThemeSet};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

use super::theme::Theme;

/// Everything highlighting needs, loaded together off the startup path.
struct Highlighter {
    /// Bundled syntax definitions.
    syntaxes: SyntaxSet,
    /// Every bundled syntect theme, so the app theme can pick one at draw time.
    themes: ThemeSet,
}

/// The vendored themes, embedded so the binary has no runtime theme files.
const GRUVBOX_DARK: &[u8] = include_bytes!("themes/gruvbox-dark.tmTheme");
const CATPPUCCIN_MOCHA: &[u8] = include_bytes!("themes/catppuccin-mocha.tmTheme");

/// The syntect theme code blocks use under this app theme.
fn theme_name(theme: Theme) -> &'static str {
    match theme {
        Theme::Dark => "base16-ocean.dark",
        Theme::Light => "InspiredGitHub",
        Theme::GruvboxDark => "gruvbox",
        Theme::CatppuccinMocha => "Catppuccin Mocha",
        Theme::SolarizedLight => "Solarized (light)",
    }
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
pub(crate) fn highlight_code(
    language: &str,
    code: &str,
    theme: Theme,
) -> Option<Vec<Line<'static>>> {
    if language.trim().is_empty() {
        return None;
    }
    start_loading();
    let highlighter = HIGHLIGHTER.get()?;
    let syntax = highlighter
        .syntaxes
        .find_syntax_by_token(language)
        .or_else(|| highlighter.syntaxes.find_syntax_by_extension(language))?;
    let syntect_theme = highlighter
        .themes
        .themes
        .get(theme_name(theme))
        .or_else(|| highlighter.themes.themes.get("base16-ocean.dark"))
        .or_else(|| highlighter.themes.themes.values().next())?;
    let background = theme.background_rgb();
    let mut lines = syntect::easy::HighlightLines::new(syntax, syntect_theme);
    let mut highlighted = Vec::new();

    for line in LinesWithEndings::from(code) {
        let ranges = lines.highlight_line(line, &highlighter.syntaxes).ok()?;
        let spans = ranges
            .into_iter()
            .map(|(style, text)| {
                Span::styled(
                    text.trim_end_matches(['\r', '\n']).to_string(),
                    style_for(style, background),
                )
            })
            .filter(|span| !span.content.is_empty())
            .collect::<Vec<_>>();
        highlighted.push(Line::from(spans));
    }

    Some(highlighted)
}

/// Build the highlighter from syntect's bundled assets and the vendored themes.
fn load() -> Highlighter {
    let mut themes = ThemeSet::load_defaults();
    for (name, bytes) in [
        ("gruvbox", GRUVBOX_DARK),
        ("Catppuccin Mocha", CATPPUCCIN_MOCHA),
    ] {
        if let Ok(theme) = ThemeSet::load_from_reader(&mut Cursor::new(bytes)) {
            themes.themes.insert(name.to_string(), theme);
        }
    }
    Highlighter {
        syntaxes: SyntaxSet::load_defaults_newlines(),
        themes,
    }
}

/// Convert a syntect style to a ratatui style on the app background.
fn style_for(style: syntect::highlighting::Style, background: (u8, u8, u8)) -> Style {
    let colour = blend(style.foreground, background);
    let mut converted =
        Style::new()
            .fg(colour)
            .bg(Color::Rgb(background.0, background.1, background.2));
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

/// Composite a syntect colour over the app background, honouring its alpha.
fn blend(foreground: SyntectColor, background: (u8, u8, u8)) -> Color {
    let alpha = u32::from(foreground.a);
    let channel = |value: u8, base: u8| {
        let mixed = u32::from(value) * alpha + u32::from(base) * (255 - alpha);
        u8::try_from(mixed / 255).unwrap_or(255)
    };
    Color::Rgb(
        channel(foreground.r, background.0),
        channel(foreground.g, background.1),
        channel(foreground.b, background.2),
    )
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
        let lines = highlight_code("rust", "fn main() {\n    let x = 1;\n}\n", Theme::Dark)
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
        assert!(highlight_code("not-a-language", "abc", Theme::Dark).is_none());
        assert!(highlight_code("", "abc", Theme::Dark).is_none());
    }

    #[test]
    fn each_app_theme_has_its_own_syntect_theme() {
        load_now();
        let highlighter = match HIGHLIGHTER.get() {
            Some(highlighter) => highlighter,
            None => panic!("the highlighter should be loaded"),
        };
        let expected = [
            (Theme::Dark, "base16-ocean.dark"),
            (Theme::Light, "InspiredGitHub"),
            (Theme::GruvboxDark, "gruvbox"),
            (Theme::CatppuccinMocha, "Catppuccin Mocha"),
            (Theme::SolarizedLight, "Solarized (light)"),
        ];
        let mut names = Vec::new();
        for (theme, name) in expected {
            assert_eq!(theme_name(theme), name);
            assert!(
                highlighter.themes.themes.contains_key(name),
                "syntect has no theme named {name}"
            );
            names.push(name);
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Theme::ALL.len());

        let dark = highlight_code("rust", "fn main() {}", Theme::Dark)
            .unwrap_or_else(|| panic!("Rust should be a bundled syntax"));
        let light = highlight_code("rust", "fn main() {}", Theme::Light)
            .unwrap_or_else(|| panic!("Rust should be a bundled syntax"));
        assert_ne!(dark[0].spans[0].style.fg, light[0].spans[0].style.fg);
    }

    #[test]
    fn the_vendored_theme_files_parse_and_name_the_expected_themes() {
        for bytes in [GRUVBOX_DARK, CATPPUCCIN_MOCHA] {
            assert!(
                ThemeSet::load_from_reader(&mut Cursor::new(bytes)).is_ok(),
                "a vendored theme file failed to parse"
            );
        }
        let gruvbox = String::from_utf8_lossy(GRUVBOX_DARK);
        assert!(gruvbox.contains("<string>gruvbox</string>"));
        let catppuccin = String::from_utf8_lossy(CATPPUCCIN_MOCHA);
        assert!(catppuccin.contains("<string>Catppuccin Mocha</string>"));
    }

    #[test]
    fn style_for_blends_translucent_colours_over_the_background() {
        let style = syntect::highlighting::Style {
            foreground: SyntectColor {
                r: 100,
                g: 150,
                b: 200,
                a: 128,
            },
            background: SyntectColor {
                r: 0,
                g: 0,
                b: 0,
                a: 255,
            },
            font_style: FontStyle::empty(),
        };
        let converted = style_for(style, (0, 0, 0));
        assert_eq!(converted.fg, Some(Color::Rgb(50, 75, 100)));

        let converted = style_for(style, (255, 255, 255));
        assert_eq!(converted.fg, Some(Color::Rgb(177, 202, 227)));
    }
}
