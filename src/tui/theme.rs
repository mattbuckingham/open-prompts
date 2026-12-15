//! The colour themes: one palette per theme, chosen from `Settings::theme`.
//!
//! Views paint the base colours over their area first, then use the semantic
//! colours for labels, Markdown and statuses. This module must not read the
//! config or change state.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::widgets::Block;

/// Every colour one theme uses.
pub(crate) struct Palette {
    background: Color,
    foreground: Color,
    muted: Color,
    accent: Color,
    error: Color,
    warning: Color,
    success: Color,
    heading: Color,
    inline_code: Color,
    link: Color,
    quote: Color,
}

const DARK: Palette = Palette {
    background: Color::Rgb(20, 22, 27),
    foreground: Color::Rgb(215, 218, 224),
    muted: Color::Rgb(130, 136, 148),
    accent: Color::Rgb(120, 180, 255),
    error: Color::Rgb(255, 120, 120),
    warning: Color::Rgb(235, 195, 100),
    success: Color::Rgb(130, 220, 140),
    heading: Color::Rgb(215, 218, 224),
    inline_code: Color::Rgb(235, 195, 100),
    link: Color::Rgb(120, 180, 255),
    quote: Color::Rgb(130, 136, 148),
};

const LIGHT: Palette = Palette {
    background: Color::Rgb(250, 250, 247),
    foreground: Color::Rgb(30, 32, 36),
    muted: Color::Rgb(100, 104, 112),
    accent: Color::Rgb(0, 92, 170),
    error: Color::Rgb(175, 25, 25),
    warning: Color::Rgb(140, 90, 0),
    success: Color::Rgb(20, 115, 45),
    heading: Color::Rgb(30, 32, 36),
    inline_code: Color::Rgb(140, 90, 0),
    link: Color::Rgb(0, 92, 170),
    quote: Color::Rgb(100, 104, 112),
};

const GRUVBOX_DARK: Palette = Palette {
    background: Color::Rgb(40, 40, 40),
    foreground: Color::Rgb(235, 219, 178),
    muted: Color::Rgb(168, 153, 132),
    accent: Color::Rgb(131, 165, 152),
    error: Color::Rgb(251, 73, 52),
    warning: Color::Rgb(250, 189, 47),
    success: Color::Rgb(184, 187, 38),
    heading: Color::Rgb(235, 219, 178),
    inline_code: Color::Rgb(254, 128, 25),
    link: Color::Rgb(131, 165, 152),
    quote: Color::Rgb(168, 153, 132),
};

const CATPPUCCIN_MOCHA: Palette = Palette {
    background: Color::Rgb(30, 30, 46),
    foreground: Color::Rgb(205, 214, 244),
    muted: Color::Rgb(147, 153, 178),
    accent: Color::Rgb(137, 180, 250),
    error: Color::Rgb(243, 139, 168),
    warning: Color::Rgb(249, 226, 175),
    success: Color::Rgb(166, 227, 161),
    heading: Color::Rgb(205, 214, 244),
    inline_code: Color::Rgb(250, 179, 135),
    link: Color::Rgb(137, 180, 250),
    quote: Color::Rgb(147, 153, 178),
};

const SOLARIZED_LIGHT: Palette = Palette {
    background: Color::Rgb(253, 246, 227),
    foreground: Color::Rgb(88, 110, 117),
    muted: Color::Rgb(101, 123, 131),
    accent: Color::Rgb(38, 139, 210),
    error: Color::Rgb(220, 50, 47),
    warning: Color::Rgb(203, 75, 22),
    success: Color::Rgb(133, 153, 0),
    heading: Color::Rgb(88, 110, 117),
    inline_code: Color::Rgb(181, 137, 0),
    link: Color::Rgb(38, 139, 210),
    quote: Color::Rgb(101, 123, 131),
};

/// The built-in themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Theme {
    Dark,
    Light,
    GruvboxDark,
    CatppuccinMocha,
    SolarizedLight,
}

impl Theme {
    pub(crate) const ALL: [Theme; 5] = [
        Theme::Dark,
        Theme::Light,
        Theme::GruvboxDark,
        Theme::CatppuccinMocha,
        Theme::SolarizedLight,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::GruvboxDark => "gruvbox-dark",
            Theme::CatppuccinMocha => "catppuccin-mocha",
            Theme::SolarizedLight => "solarized-light",
        }
    }

    pub(crate) fn parse_setting(value: &str) -> Option<Theme> {
        let name = value.trim().to_lowercase();
        Theme::ALL.into_iter().find(|theme| theme.name() == name)
    }

    /// Pick a theme from the config value, falling back to dark.
    pub(crate) fn from_setting(value: &str) -> Theme {
        Theme::parse_setting(value).unwrap_or(Theme::Dark)
    }

    pub(crate) fn palette(self) -> &'static Palette {
        match self {
            Theme::Dark => &DARK,
            Theme::Light => &LIGHT,
            Theme::GruvboxDark => &GRUVBOX_DARK,
            Theme::CatppuccinMocha => &CATPPUCCIN_MOCHA,
            Theme::SolarizedLight => &SOLARIZED_LIGHT,
        }
    }

    pub(crate) fn base(self) -> Style {
        let palette = self.palette();
        Style::new().fg(palette.foreground).bg(palette.background)
    }

    pub(crate) fn muted(self) -> Style {
        self.on_colour(self.palette().muted)
    }

    pub(crate) fn accent(self) -> Style {
        self.on_colour(self.palette().accent)
    }

    pub(crate) fn error(self) -> Style {
        self.on_colour(self.palette().error)
    }

    pub(crate) fn warning(self) -> Style {
        self.on_colour(self.palette().warning)
    }

    pub(crate) fn success(self) -> Style {
        self.on_colour(self.palette().success)
    }

    pub(crate) fn heading(self) -> Style {
        self.on_colour(self.palette().heading)
    }

    pub(crate) fn inline_code(self) -> Style {
        self.on_colour(self.palette().inline_code)
    }

    pub(crate) fn link(self) -> Style {
        self.on_colour(self.palette().link)
    }

    pub(crate) fn quote(self) -> Style {
        self.on_colour(self.palette().quote)
    }

    pub(crate) fn background_rgb(self) -> (u8, u8, u8) {
        match self.palette().background {
            Color::Rgb(red, green, blue) => (red, green, blue),
            _ => (0, 0, 0),
        }
    }

    fn on_colour(self, colour: Color) -> Style {
        Style::new().fg(colour).bg(self.palette().background)
    }
}

/// The startup status for a `theme` value that names no built-in theme.
pub(crate) fn unknown_setting_status(value: &str) -> String {
    let names = Theme::ALL
        .iter()
        .map(|theme| theme.name())
        .collect::<Vec<_>>()
        .join(", ");
    format!("Unknown theme \"{value}\"; using dark. Themes: {names}")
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

    fn rgb(colour: Color) -> (u8, u8, u8) {
        match colour {
            Color::Rgb(red, green, blue) => (red, green, blue),
            other => panic!("expected an RGB colour, got {other:?}"),
        }
    }

    fn relative_luminance(colour: Color) -> f64 {
        let (red, green, blue) = rgb(colour);
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue)
    }

    fn contrast_ratio(foreground: Color, background: Color) -> f64 {
        let first = relative_luminance(foreground);
        let second = relative_luminance(background);
        let (lighter, darker) = if first >= second {
            (first, second)
        } else {
            (second, first)
        };
        // Report at one decimal place, as contrast checkers do.
        let ratio = (lighter + 0.05) / (darker + 0.05);
        (ratio * 10.0).round() / 10.0
    }

    #[test]
    fn the_setting_picks_a_theme_and_defaults_to_dark() {
        for theme in Theme::ALL {
            assert_eq!(Theme::from_setting(theme.name()), theme);
            assert_eq!(Theme::from_setting(&theme.name().to_uppercase()), theme);
        }
        assert_eq!(Theme::from_setting(" Gruvbox-Dark "), Theme::GruvboxDark);
        assert_eq!(Theme::from_setting("solarized"), Theme::Dark);
        assert_eq!(Theme::parse_setting("light"), Some(Theme::Light));
        assert_eq!(Theme::parse_setting("nope"), None);
    }

    #[test]
    fn the_unknown_theme_status_lists_every_theme() {
        let status = unknown_setting_status("sunset");
        assert!(status.starts_with("Unknown theme \"sunset\"; using dark. Themes:"));
        for theme in Theme::ALL {
            assert!(
                status.contains(theme.name()),
                "{:?} is missing from `{status}`",
                theme
            );
        }
    }

    #[test]
    fn the_themes_look_different() {
        assert_ne!(Theme::Dark.base(), Theme::Light.base());
        assert_ne!(Theme::Dark.muted(), Theme::Light.muted());
        assert_ne!(Theme::Dark.accent(), Theme::Light.accent());
        for (index, theme) in Theme::ALL.iter().enumerate() {
            for other in &Theme::ALL[index + 1..] {
                assert_ne!(theme.base(), other.base());
                assert_ne!(theme.accent(), other.accent());
            }
        }
    }

    #[test]
    fn every_palette_colour_has_enough_contrast() {
        for theme in Theme::ALL {
            let palette = theme.palette();
            let background = palette.background;
            let foreground = contrast_ratio(palette.foreground, background);
            assert!(
                foreground >= 4.5,
                "{} foreground contrast is {foreground:.2}",
                theme.name()
            );
            let others = [
                ("muted", palette.muted),
                ("accent", palette.accent),
                ("error", palette.error),
                ("warning", palette.warning),
                ("success", palette.success),
                ("heading", palette.heading),
                ("inline_code", palette.inline_code),
                ("link", palette.link),
                ("quote", palette.quote),
            ];
            for (name, colour) in others {
                let ratio = contrast_ratio(colour, background);
                assert!(
                    ratio >= 3.0,
                    "{} {name} contrast is {ratio:.2}",
                    theme.name()
                );
            }
        }
    }
}
