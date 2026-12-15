//! The full help screen: every command, every key a pane or pop-up handles,
//! and the mouse, clash and theme notes.
//!
//! The content is built from [`Action::all`], the keymap table and the
//! modules' `KEYS` consts, so a key cannot be added without appearing here.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Paragraph};

use super::super::action::{Action, HelpSection};
use super::super::app::keys::{CHIP_KEYS, PROMPT_KEYS, SEARCH_KEYS, SIDEBAR_KEYS};
use super::super::keymap;
use super::super::markdown::wrap_text;
use super::super::theme::{self, Theme};
use super::{
    attach_path, confirm, exchange_log, model_picker, palette, params_editor, request_preview,
    text_input,
};

/// The sections in help order.
const SECTIONS: [HelpSection; 6] = [
    HelpSection::General,
    HelpSection::Navigation,
    HelpSection::Conversation,
    HelpSection::ChatList,
    HelpSection::Prompt,
    HelpSection::Request,
];

/// Sections for keys a pane or pop-up handles itself.
const KEY_SECTIONS: &[(&str, &[(&str, &str)])] = &[
    ("Chat list", SIDEBAR_KEYS),
    ("Search box", SEARCH_KEYS),
    ("Prompt box", PROMPT_KEYS),
    ("Attachment chips", CHIP_KEYS),
    ("Palette", palette::KEYS),
    ("Model picker", model_picker::KEYS),
    ("Request preview", request_preview::KEYS),
    ("Params editor", params_editor::KEYS),
    ("Exchange log list", exchange_log::LIST_KEYS),
    ("Exchange log detail", exchange_log::DETAIL_KEYS),
    ("Text input", text_input::KEYS),
    ("Attach path", attach_path::KEYS),
    ("Confirm dialogs", confirm::KEYS),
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
        .title(" Help · F1 or Esc closes · PgUp/PgDn scroll · copy: terminal must allow OSC 52 ")
        .style(theme.base());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return 0;
    }

    let intro = wrap_text(
        Text::from(Line::styled(intro_text(), theme.muted())),
        inner.width.max(1),
    )
    .lines;
    let intro_rows = u16::try_from(intro.len())
        .unwrap_or(u16::MAX)
        .min(inner.height);
    let note_rows = NOTE_ROWS.min(inner.height.saturating_sub(intro_rows));
    let rows = Layout::vertical([
        Constraint::Length(intro_rows),
        Constraint::Min(0),
        Constraint::Length(note_rows),
    ])
    .split(inner);
    frame.render_widget(Paragraph::new(intro).style(theme.base()), rows[0]);
    let panes =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).split(rows[1]);
    let column_width = panes
        .iter()
        .map(|pane| pane.width)
        .min()
        .unwrap_or(inner.width);
    let columns = split_sections(theme, column_width);
    let longest = columns[0].len().max(columns[1].len());
    let max =
        u16::try_from(longest.saturating_sub(usize::from(rows[1].height))).unwrap_or(u16::MAX);
    let offset = scroll.min(max);

    for (pane, lines) in panes.iter().zip(columns) {
        frame.render_widget(
            Paragraph::new(lines)
                .style(theme.base())
                .scroll((offset, 0)),
            *pane,
        );
    }
    draw_notes(frame, rows[2], theme);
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

fn intro_text() -> String {
    format!(
        "The footer shows the keys for where you are. {} runs any command by name.",
        keymap::first_label(Action::ShowPalette)
    )
}

/// Build the two columns, adding each section to the shorter side.
fn split_sections(theme: Theme, width: u16) -> [Vec<Line<'static>>; 2] {
    let mut columns: [Vec<Line<'static>>; 2] = [Vec::new(), Vec::new()];
    for section in SECTIONS {
        let side = if columns[0].len() <= columns[1].len() {
            0
        } else {
            1
        };
        append_section(&mut columns[side], section, theme, width);
    }
    for (heading, keys) in KEY_SECTIONS {
        let side = if columns[0].len() <= columns[1].len() {
            0
        } else {
            1
        };
        append_keys(&mut columns[side], heading, keys, theme, width);
    }
    let side = if columns[0].len() <= columns[1].len() {
        0
    } else {
        1
    };
    append_clashes(&mut columns[side], theme, width);
    columns
}

/// Add a heading and one line per command in `section`.
fn append_section(lines: &mut Vec<Line<'static>>, section: HelpSection, theme: Theme, width: u16) {
    lines.push(Line::styled(
        section.heading().to_uppercase(),
        theme.accent().add_modifier(Modifier::BOLD),
    ));
    for action in Action::all() {
        if action.section() != section {
            continue;
        }
        let label = keymap::labels(*action);
        push_entry(lines, &label, action.title(), theme, width);
    }
}

/// Add a heading and one line per module-handled key.
fn append_keys(
    lines: &mut Vec<Line<'static>>,
    heading: &str,
    keys: &[(&str, &str)],
    theme: Theme,
    width: u16,
) {
    lines.push(Line::styled(
        heading.to_uppercase(),
        theme.accent().add_modifier(Modifier::BOLD),
    ));
    for (label, what) in keys {
        push_entry(lines, label, what, theme, width);
    }
}

/// Add the known key clashes, with key names taken from the keymap.
fn append_clashes(lines: &mut Vec<Line<'static>>, theme: Theme, width: u16) {
    lines.push(Line::styled(
        "KEY CLASHES".to_string(),
        theme.accent().add_modifier(Modifier::BOLD),
    ));
    let sidebar = keymap::first_label(Action::ToggleSidebar);
    let palette = keymap::first_label(Action::ShowPalette);
    let clash_lines = [
        format!(" Inside tmux press {sidebar} twice (Ctrl+A twice in GNU screen)."),
        " Some terminals keep F1 for their own help, so use ? outside the prompt and search box."
            .to_string(),
        " On macOS Ctrl+↑/↓ belong to Mission Control, and Windows Terminal uses".to_string(),
        " Alt+arrows for split panes: use ↑ from an empty prompt. Every command is".to_string(),
        format!(" in the palette ({palette})."),
    ];
    for line in clash_lines {
        push_wrapped(lines, Line::styled(line, theme.muted()), width);
    }
}

/// Append a key label and what it does, on one line when it fits or two.
fn push_entry(lines: &mut Vec<Line<'static>>, label: &str, what: &str, theme: Theme, width: u16) {
    let line = format!(" {label}  {what}");
    if Span::raw(line.as_str()).width() <= usize::from(width) {
        lines.push(Line::from(vec![
            Span::styled(format!(" {label}"), theme.muted()),
            Span::raw(format!("  {what}")),
        ]));
        return;
    }
    let label_line = Line::styled(format!(" {label}"), theme.muted());
    push_wrapped(lines, label_line, width);
    push_wrapped(lines, Line::raw(format!("   {what}")), width);
}

/// Append a styled line, wrapping it at `width` columns.
fn push_wrapped(lines: &mut Vec<Line<'static>>, line: Line<'static>, width: u16) {
    lines.extend(wrap_text(Text::from(line), width.max(1)).lines);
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

    fn scroll_all(width: u16, height: u16) -> String {
        let (first, max) = draw_at(0, width, height);
        let mut seen = first;
        for scroll in 1..=max {
            seen.push_str(&draw_at(scroll, width, height).0);
        }
        seen
    }

    #[test]
    fn every_action_is_shown_at_80x24() {
        let (first, _) = draw_at(0, 80, 24);
        assert!(
            first.contains("OSC 52"),
            "the clipboard note is missing:\n{first}"
        );
        assert!(
            first.contains("Hold Shift (Option on macOS terminals)"),
            "the mouse note is missing:\n{first}"
        );
        assert!(
            first.contains("The footer shows the keys for where you are."),
            "the intro line is missing:\n{first}"
        );

        let seen = scroll_all(80, 24);
        for action in Action::all() {
            assert!(
                seen.contains(action.title()),
                "{action:?} is missing from the help screen:\n{seen}"
            );
        }
        for binding in keymap::BINDINGS {
            assert!(
                seen.contains(binding.label),
                "binding label `{}` is missing from the help screen:\n{seen}",
                binding.label
            );
        }
        for (heading, keys) in KEY_SECTIONS {
            assert!(seen.contains(&heading.to_uppercase()), "{heading} heading");
            for (label, what) in *keys {
                assert!(
                    seen.contains(label),
                    "KEYS label `{label}` missing from {heading}:\n{seen}"
                );
                assert!(
                    seen.contains(what),
                    "KEYS description `{what}` missing from {heading}:\n{seen}"
                );
            }
        }
        assert!(seen.contains("KEY CLASHES"), "key clashes missing:\n{seen}");
    }

    #[test]
    fn scrolling_reaches_every_command_at_120x40() {
        let seen = scroll_all(120, 40);
        for action in Action::all() {
            assert!(
                seen.contains(action.title()),
                "{action:?} is missing from the help screen:\n{seen}"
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
