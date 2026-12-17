//! The full help screen: every command, every key a pane or pop-up handles,
//! and the mouse, clash and theme notes. Content is built from [`Action::all`],
//! the keymap table and the `KEYS` consts, so a key cannot be missing here.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Paragraph};

use super::super::action::{Action, HelpSection};
use super::super::app::keys::{CHIP_KEYS, PROMPT_KEYS, SEARCH_KEYS, SIDEBAR_KEYS};
use super::super::keymap;
use super::super::markdown::wrap_text;
use super::super::theme::{self, Theme};
use super::{
    attach_path, code_blocks, confirm, exchange_log, model_picker, palette, params_editor,
    request_preview, text_input,
};

const SECTIONS: [HelpSection; 6] = [
    HelpSection::General,
    HelpSection::Navigation,
    HelpSection::Conversation,
    HelpSection::ChatList,
    HelpSection::Prompt,
    HelpSection::Request,
];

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
    ("Code blocks", code_blocks::KEYS),
    ("Confirm dialogs", confirm::KEYS),
];

const NOTE_ROWS: u16 = 9;

const MOUSE_LINES: [&str; 6] = [
    " Click a pane to focus it; the wheel scrolls the pane or pop-up under it.",
    " Click outside a list pop-up to close it; the header target changes it.",
    " Drag in the conversation to copy text; click a block's copy label or c",
    " on a selected message for a code block. Footer keys are buttons.",
    " Hold Shift (Option on macOS terminals) to select text; mouse = false turns",
    " capture off; edit pop-ups ignore outside clicks.",
];

/// How far the help body scrolls and how many lines a page moves it.
pub(crate) struct HelpLayout {
    pub(crate) max_scroll: u16,
    pub(crate) page_rows: u16,
}

/// Draw the help screen over `area` and report its scroll limits.
pub(crate) fn draw(
    frame: &mut Frame,
    area: Rect,
    theme: Theme,
    scroll: u16,
    clipboard: &str,
) -> HelpLayout {
    super::clear(frame, area);
    theme::fill(frame, area, theme);
    let block = Block::bordered()
        .title(" Help · F1 or Esc closes · PgUp/PgDn scroll · copy: terminal must allow OSC 52 ")
        .style(theme.base());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return HelpLayout {
            max_scroll: 0,
            page_rows: 1,
        };
    }

    let mut intro_lines = Vec::new();
    push_text(
        &mut intro_lines,
        &intro_text(),
        1,
        theme.muted(),
        inner.width,
    );
    let intro_rows = u16::try_from(intro_lines.len())
        .unwrap_or(u16::MAX)
        .min(inner.height);
    let note_rows = NOTE_ROWS.min(inner.height.saturating_sub(intro_rows));
    let rows = Layout::vertical([
        Constraint::Length(intro_rows),
        Constraint::Min(0),
        Constraint::Length(note_rows),
    ])
    .split(inner);
    frame.render_widget(
        Paragraph::new(Text::from(intro_lines)).style(theme.base()),
        rows[0],
    );
    let panes =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).split(rows[1]);
    let column_width = panes
        .iter()
        .map(|pane| pane.width)
        .min()
        .unwrap_or(inner.width);
    let columns = split_sections(theme, column_width, clipboard);
    let longest = columns[0].len().max(columns[1].len());
    let page_rows = rows[1].height.max(1);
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
    HelpLayout {
        max_scroll: max,
        page_rows,
    }
}

fn draw_notes(frame: &mut Frame, area: Rect, theme: Theme) {
    let mut lines = vec![Line::styled(
        " MOUSE",
        theme.accent().add_modifier(Modifier::BOLD),
    )];
    for line in MOUSE_LINES {
        lines.push(Line::from(Span::styled(line, theme.muted())));
    }
    lines.push(Line::from(vec![
        Span::styled(" THEME ", theme.accent().add_modifier(Modifier::BOLD)),
        Span::styled(
            format!(
                "{} · change with theme in [settings] in the config file",
                theme.name()
            ),
            theme.muted(),
        ),
    ]));
    lines.push(Line::from(Span::styled(
        " Estimates from built-in or [models] prices; see PROVIDERS.md.",
        theme.muted(),
    )));
    frame.render_widget(Paragraph::new(lines).style(theme.base()), area);
}

fn intro_text() -> String {
    format!(
        "The footer shows the keys for where you are. {} runs any command by name.",
        keymap::first_label(Action::ShowPalette)
    )
}

/// Build the two columns, adding each section to the shorter side.
fn split_sections(theme: Theme, width: u16, clipboard: &str) -> [Vec<Line<'static>>; 2] {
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
    let side = if columns[0].len() <= columns[1].len() {
        0
    } else {
        1
    };
    append_copying(&mut columns[side], clipboard, theme, width);
    columns
}

fn append_copying(lines: &mut Vec<Line<'static>>, clipboard: &str, theme: Theme, width: u16) {
    let heading_style = theme.accent().add_modifier(Modifier::BOLD);
    push_text(lines, "COPYING", 1, heading_style, width);
    let notes = [
        format!("Clipboard: {clipboard}"),
        format!(
            "{} on a selected message copies a code block; click a block's copy label or drag in the conversation to copy text.",
            keymap::first_label(Action::CopyCodeBlock)
        ),
        "Install wl-clipboard (Wayland) or xclip (X11).".to_string(),
        "In tmux add: set -g set-clipboard on".to_string(),
        "GNOME Terminal, Ptyxis and Tilix ignore OSC 52; or set clipboard_command.".to_string(),
        format!(
            "{} hides the sidebar so a Shift+drag terminal selection picks up less.",
            keymap::first_label(Action::ToggleSidebar)
        ),
    ];
    for note in notes {
        push_text(lines, &note, 1, theme.muted(), width);
    }
}

fn append_section(lines: &mut Vec<Line<'static>>, section: HelpSection, theme: Theme, width: u16) {
    let heading_style = theme.accent().add_modifier(Modifier::BOLD);
    push_text(
        lines,
        &section.heading().to_uppercase(),
        1,
        heading_style,
        width,
    );
    for action in Action::all() {
        if action.section() != section {
            continue;
        }
        let label = keymap::labels(*action);
        push_entry(lines, &label, action.title(), theme, width);
    }
}

fn append_keys(
    lines: &mut Vec<Line<'static>>,
    heading: &str,
    keys: &[(&str, &str)],
    theme: Theme,
    width: u16,
) {
    let heading_style = theme.accent().add_modifier(Modifier::BOLD);
    push_text(lines, &heading.to_uppercase(), 1, heading_style, width);
    for (label, what) in keys {
        push_entry(lines, label, what, theme, width);
    }
}

fn append_clashes(lines: &mut Vec<Line<'static>>, theme: Theme, width: u16) {
    let heading_style = theme.accent().add_modifier(Modifier::BOLD);
    push_text(lines, "KEY CLASHES", 1, heading_style, width);
    let sidebar = keymap::first_label(Action::ToggleSidebar);
    let palette = keymap::first_label(Action::ShowPalette);
    let text = format!(
        "Inside tmux press {sidebar} twice (Ctrl+A twice in GNU screen). \
         Some terminals keep F1 for their own help, so use ? outside the prompt and search box. \
         On macOS Ctrl+↑/↓ belong to Mission Control, and Windows Terminal uses Alt+arrows for \
         split panes: use ↑ from an empty prompt. Every command is also in the palette ({palette})."
    );
    push_text(lines, &text, 1, theme.muted(), width);
}

fn push_entry(lines: &mut Vec<Line<'static>>, label: &str, what: &str, theme: Theme, width: u16) {
    let line = format!(" {label}  {what}");
    if Span::raw(line.as_str()).width() <= usize::from(width) {
        lines.push(Line::from(vec![
            Span::styled(format!(" {label}"), theme.muted()),
            Span::raw(format!("  {what}")),
        ]));
        return;
    }
    push_text(lines, label, 1, theme.muted(), width);
    push_text(lines, what, 3, Style::default(), width);
}

fn push_text(lines: &mut Vec<Line<'static>>, text: &str, indent: usize, style: Style, width: u16) {
    let indent_width = u16::try_from(indent).unwrap_or(u16::MAX);
    let content_width = width.saturating_sub(indent_width).max(1);
    let wrapped = wrap_text(
        Text::from(Line::styled(text.to_string(), style)),
        content_width,
    );
    let prefix = " ".repeat(indent);
    for mut line in wrapped.lines {
        line.spans.insert(0, Span::styled(prefix.clone(), style));
        lines.push(line);
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    fn draw_at(scroll: u16, width: u16, height: u16) -> (String, HelpLayout) {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
        let mut layout = HelpLayout {
            max_scroll: 0,
            page_rows: 1,
        };
        terminal
            .draw(|frame| {
                layout = draw(
                    frame,
                    frame.area(),
                    Theme::Dark,
                    scroll,
                    "wl-copy, then tmux",
                );
            })
            .unwrap_or_else(|error| panic!("failed to draw the help screen: {error}"));
        (terminal.backend().to_string(), layout)
    }

    fn scroll_all(width: u16, height: u16) -> String {
        let (first, layout) = draw_at(0, width, height);
        let mut seen = first;
        for scroll in 1..=layout.max_scroll {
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
        assert!(seen.contains("COPYING"), "copying section missing:\n{seen}");
        assert!(
            seen.contains("Clipboard: wl-copy, then tmux"),
            "planned clipboard routes missing:\n{seen}"
        );
        assert!(
            seen.contains("set -g set-clipboard on"),
            "the tmux clipboard fix is missing:\n{seen}"
        );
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
    fn paging_by_the_scroll_height_reaches_every_line() {
        let width = 130;
        let height = 38;
        draw_at(0, width, height);
        let column_width = (width - 2) / 2;
        let columns = split_sections(Theme::Dark, column_width, "wl-copy, then tmux");
        let mut scroll = 0;
        let mut pages = Vec::new();
        loop {
            let (screen, page) = draw_at(scroll, width, height);
            pages.push(screen);
            if scroll >= page.max_scroll {
                break;
            }
            let next = scroll.saturating_add(page.page_rows);
            assert!(next > scroll, "paging must move the view");
            scroll = next.min(page.max_scroll);
        }
        let seen = pages.join("\n");
        for line in columns.iter().flatten() {
            let text: String = line
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect();
            let text = text.trim();
            assert!(!text.is_empty());
            assert!(seen.contains(text), "line `{text}` was skipped:\n{seen}");
            assert!(
                line.spans
                    .first()
                    .is_some_and(|span| span.content.starts_with(' ')),
                "line `{text}` is not indented like its neighbours"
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
                draw(frame, frame.area(), Theme::GruvboxDark, 0, "OSC 52");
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
