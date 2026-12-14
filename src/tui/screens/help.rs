//! The full help screen: every command, grouped and in two columns.
//!
//! The content is built from [`Action::all`], so a command cannot be added
//! without appearing here. This module only renders; F1 in `App` toggles it.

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

/// Draw the help screen over the whole terminal.
pub(crate) fn draw(frame: &mut Frame, area: Rect, theme: Theme) {
    super::clear(frame, area);
    theme::fill(frame, area, theme);
    let block = Block::bordered()
        .title(" Help · F1 closes · copy: terminal must allow OSC 52 ")
        .style(theme.base());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let columns = split_sections(theme);
    let panes =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).split(inner);
    for (pane, lines) in panes.iter().zip(columns) {
        frame.render_widget(Paragraph::new(lines).style(theme.base()), *pane);
    }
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

    #[test]
    fn every_action_is_shown_at_80x24() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
        terminal
            .draw(|frame| draw(frame, frame.area(), Theme::Dark))
            .unwrap_or_else(|error| panic!("failed to draw the help screen: {error}"));
        let screen = terminal.backend().to_string();
        assert!(
            screen.contains("OSC 52"),
            "the clipboard note is missing:\n{screen}"
        );
        for action in Action::all() {
            assert!(
                screen.contains(action.title()),
                "{action:?} is missing from the help screen:\n{screen}"
            );
        }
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
