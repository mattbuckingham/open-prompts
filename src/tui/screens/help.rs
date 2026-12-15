//! The full help screen: every command, grouped in two columns, plus the mouse
//! and theme notes.
//!
//! The content is built from [`Action::all`], so a command cannot be added
//! without appearing here. This module only renders; F1 in `App` toggles it and
//! its scroll keys and wheel move the columns.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use super::super::action::{Action, HelpSection};
use super::super::theme::{self, Theme};

/// The sections in help order.
const SECTIONS: [HelpSection; 6] = [
    HelpSection::General,
    HelpSection::Navigation,
    HelpSection::Conversation,
    HelpSection::ChatList,
    HelpSection::Prompt,
    HelpSection::Request,
];

/// Rows the mouse and theme notes keep at the bottom of the box.
const NOTE_ROWS: u16 = 5;

/// The mouse note under the command columns.
const MOUSE_LINES: [&str; 3] = [
    " Click a pane to focus it; the wheel scrolls the pane or pop-up under it.",
    " Hold Shift (Option on macOS terminals) to select text with the terminal;",
    " mouse = false turns mouse capture off.",
];

/// Draw the help screen over `area` and return how far it can scroll.
pub(crate) fn draw(frame: &mut Frame, area: Rect, theme: Theme, scroll: u16) -> u16 {
    super::clear(frame, area);
    theme::fill(frame, area, theme);
    let block = Block::bordered()
        .title(" Help · F1 closes · PgUp/PgDn scroll · copy: terminal must allow OSC 52 ")
        .style(theme.base());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return 0;
    }

    let note_rows = NOTE_ROWS.min(inner.height);
    let rows = Layout::vertical([Constraint::Min(0), Constraint::Length(note_rows)]).split(inner);
    let columns = split_sections(theme);
    let longest = columns[0].len().max(columns[1].len());
    let max =
        u16::try_from(longest.saturating_sub(usize::from(rows[0].height))).unwrap_or(u16::MAX);
    let offset = scroll.min(max);

    let panes =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).split(rows[0]);
    for (pane, lines) in panes.iter().zip(columns) {
        frame.render_widget(
            Paragraph::new(lines)
                .style(theme.base())
                .scroll((offset, 0)),
            *pane,
        );
    }
    draw_notes(frame, rows[1], theme);
    max
}

/// The fixed mouse and theme notes at the bottom of the box.
fn draw_notes(frame: &mut Frame, area: Rect, theme: Theme) {
    let mut lines = vec![Line::styled(
        "MOUSE",
        theme.accent().add_modifier(Modifier::BOLD),
    )];
    for line in MOUSE_LINES {
        lines.push(Line::from(Span::styled(line, theme.muted())));
    }
    lines.push(Line::from(vec![
        Span::styled("THEME ", theme.accent().add_modifier(Modifier::BOLD)),
        Span::styled(
            format!(
                "{} · change with theme in [settings] in the config file",
                theme.name()
            ),
            theme.muted(),
        ),
    ]));
    frame.render_widget(Paragraph::new(lines).style(theme.base()), area);
}

/// Build the two columns, adding each section to the shorter side.
fn split_sections(theme: Theme) -> [Vec<Line<'static>>; 2] {
    let mut columns: [Vec<Line<'static>>; 2] = [Vec::new(), Vec::new()];
    for section in SECTIONS {
        let side = if columns[0].len() <= columns[1].len() {
            0
        } else {
            1
        };
        append_section(&mut columns[side], section, theme);
    }
    columns
}

/// Add a heading and one line per command in `section`.
fn append_section(lines: &mut Vec<Line<'static>>, section: HelpSection, theme: Theme) {
    lines.push(Line::styled(
        section.heading().to_uppercase(),
        theme.accent().add_modifier(Modifier::BOLD),
    ));
    for action in Action::all() {
        if action.section() != section {
            continue;
        }
        lines.push(Line::from(vec![
            Span::styled(format!(" {:<13}", action.keys()), theme.muted()),
            Span::raw(action.title()),
        ]));
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    /// Draw the help screen at one scroll offset and return its text.
    fn draw_at(scroll: u16, width: u16, height: u16) -> (String, u16) {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
        let mut max = 0;
        terminal
            .draw(|frame| max = draw(frame, frame.area(), Theme::Dark, scroll))
            .unwrap_or_else(|error| panic!("failed to draw the help screen: {error}"));
        (terminal.backend().to_string(), max)
    }

    #[test]
    fn every_action_is_shown_at_80x24() {
        let (first, max) = draw_at(0, 80, 24);
        assert!(
            first.contains("OSC 52"),
            "the clipboard note is missing:\n{first}"
        );
        assert!(
            first.contains("Hold Shift (Option on macOS terminals)"),
            "the mouse note is missing:\n{first}"
        );

        // The columns do not fit under the mouse note at 80x24, so scrolling
        // has to reach every command.
        let mut seen = first;
        for scroll in 1..=max {
            seen.push_str(&draw_at(scroll, 80, 24).0);
        }
        for action in Action::all() {
            assert!(
                seen.contains(action.title()),
                "{action:?} is missing from the help screen:\n{seen}"
            );
        }
    }

    #[test]
    fn everything_fits_at_120x40_without_scrolling() {
        let (screen, max) = draw_at(0, 120, 40);
        assert_eq!(max, 0, "a 120x40 help screen should not scroll");
        for action in Action::all() {
            assert!(
                screen.contains(action.title()),
                "{action:?} is missing from the help screen:\n{screen}"
            );
        }
    }

    #[test]
    fn help_names_the_current_theme_and_its_setting() {
        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
        terminal
            .draw(|frame| {
                draw(frame, frame.area(), Theme::GruvboxDark, 0);
            })
            .unwrap_or_else(|error| panic!("failed to draw the help screen: {error}"));
        let screen = terminal.backend().to_string();
        assert!(screen.contains("gruvbox-dark"), "screen:\n{screen}");
        assert!(
            screen.contains("change with theme in [settings]"),
            "screen:\n{screen}"
        );
    }

    #[test]
    fn every_action_has_a_section() {
        for action in Action::all() {
            assert!(
                SECTIONS.contains(&action.section()),
                "{action:?} has no section"
            );
        }
    }
}
