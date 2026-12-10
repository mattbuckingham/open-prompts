//! The dark and light colour themes.
//!
//! The theme is chosen once from `Settings::theme` and read through
//! `App::theme`. Views paint the base colours over their area first, then use
//! the semantic colours for labels and statuses. This module must not read the
//! config or change state.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::widgets::Block;

/// The two built-in themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Theme {
    /// Light text on a near-black background.
    Dark,
    /// Dark text on a near-white background.
    Light,
}

impl Theme {
    /// Pick a theme from the config value, falling back to dark.
    pub(crate) fn from_setting(value: &str) -> Theme {
        match value.trim().to_lowercase().as_str() {
            "light" => Theme::Light,
            _ => Theme::Dark,
        }
    }

    /// The background and default text colour.
    pub(crate) fn base(self) -> Style {
        Style::new().fg(self.foreground()).bg(self.background())
    }

    /// The theme's background colour.
    fn background(self) -> Color {
        match self {
            Theme::Dark => Color::Rgb(20, 22, 27),
            Theme::Light => Color::Rgb(250, 250, 247),
        }
    }

    /// The theme's default text colour.
    fn foreground(self) -> Color {
        match self {
            Theme::Dark => Color::Rgb(215, 218, 224),
            Theme::Light => Color::Rgb(30, 32, 36),
        }
    }

    /// The colour for secondary text: paths, models and hints.
    pub(crate) fn muted(self) -> Style {
        self.on_colour(match self {
            Theme::Dark => Color::Rgb(130, 136, 148),
            Theme::Light => Color::Rgb(100, 104, 112),
        })
    }

    /// The colour for the app's own highlights: "You", the search caret.
    pub(crate) fn accent(self) -> Style {
        self.on_colour(match self {
            Theme::Dark => Color::Rgb(120, 180, 255),
            Theme::Light => Color::Rgb(0, 92, 170),
        })
    }

    /// The colour for provider errors.
    pub(crate) fn error(self) -> Style {
        self.on_colour(match self {
            Theme::Dark => Color::Rgb(255, 120, 120),
            Theme::Light => Color::Rgb(175, 25, 25),
        })
    }

    /// The colour for pins and warnings.
    pub(crate) fn warning(self) -> Style {
        self.on_colour(match self {
            Theme::Dark => Color::Rgb(235, 195, 100),
            Theme::Light => Color::Rgb(140, 90, 0),
        })
    }

    /// The colour for live replies and other "good" states.
    pub(crate) fn success(self) -> Style {
        self.on_colour(match self {
            Theme::Dark => Color::Rgb(130, 220, 140),
            Theme::Light => Color::Rgb(20, 115, 45),
        })
    }

    /// A foreground colour on the theme's background.
    fn on_colour(self, colour: Color) -> Style {
        Style::new().fg(colour).bg(self.background())
    }
}

/// Paint `area` with the theme's background and default text colour.
///
/// Drawing over the whole area first keeps the themed background behind cells
/// that widgets later render without a background of their own.
pub(crate) fn fill(frame: &mut Frame, area: Rect, theme: Theme) {
    frame.render_widget(Block::default().style(theme.base()), area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_picks_a_theme_and_defaults_to_dark() {
        assert_eq!(Theme::from_setting("light"), Theme::Light);
        assert_eq!(Theme::from_setting(" Light "), Theme::Light);
        assert_eq!(Theme::from_setting("dark"), Theme::Dark);
        assert_eq!(Theme::from_setting("solarized"), Theme::Dark);
    }

    #[test]
    fn the_two_themes_look_different() {
        assert_ne!(Theme::Dark.base(), Theme::Light.base());
        assert_ne!(Theme::Dark.muted(), Theme::Light.muted());
        assert_ne!(Theme::Dark.accent(), Theme::Light.accent());
    }
}
