//! Pure rendering from `App` state.
//!
//! Views only read state; all mutations happen in `App::update`.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Modifier;
use ratatui::widgets::Block;

use super::app::{App, Screen, prompt_box_height_for};
use super::screens;
use super::theme;
use super::theme::Theme;

pub(crate) mod attachments;
pub(crate) mod conversation;
pub(crate) mod footer;
pub(crate) mod header;
pub(crate) mod prompt;
pub(crate) mod selection;
pub(crate) mod sidebar;

/// The rectangles one frame is split into. `draw` and the mouse handler both
/// use [`layout`], so a click always lands in the pane it was drawn in.
pub(crate) struct PaneAreas {
    pub(crate) header: Rect,
    pub(crate) sidebar: Option<Rect>,
    pub(crate) conversation: Rect,
    pub(crate) chips: Rect,
    pub(crate) prompt: Rect,
    pub(crate) footer: Rect,
}

pub(crate) fn layout(area: Rect, app: &App) -> PaneAreas {
    let prompt_height = prompt_box_height_for(app.prompt().lines().len(), area.height);
    let rows = Layout::vertical([
        Constraint::Length(1),             // header
        Constraint::Min(1),                // sidebar and conversation
        Constraint::Length(1),             // attachment chips
        Constraint::Length(prompt_height), // prompt
        Constraint::Length(1),             // footer
    ])
    .split(area);
    let (sidebar, conversation) = if app.sidebar_visible() {
        let main = Layout::horizontal([Constraint::Length(26), Constraint::Min(1)]).split(rows[1]);
        (Some(main[0]), main[1])
    } else {
        (None, rows[1])
    };
    PaneAreas {
        header: rows[0],
        sidebar,
        conversation,
        chips: rows[2],
        prompt: rows[3],
        footer: rows[4],
    }
}

pub(crate) fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let theme = app.theme();
    theme::fill(frame, area, theme);
    app.clear_new_chat_rects();
    app.clear_target_rect();
    app.clear_footer_keys();
    app.clear_copy_rects();
    let panes = layout(area, app);

    header::draw(frame, panes.header, app);

    if let Some(sidebar) = panes.sidebar {
        sidebar::draw(frame, sidebar, app);
    }
    conversation::draw(frame, panes.conversation, app);

    attachments::draw(frame, panes.chips, app);
    prompt::draw(frame, panes.prompt, app);
    footer::draw(frame, panes.footer, app);

    if let Some(screen) = app.screen() {
        match screen {
            Screen::Picker(picker) => picker.draw(frame, area, theme),
            Screen::Text(input) => input.draw(frame, area, theme),
            Screen::Confirm(confirm) => confirm.draw(frame, area, theme),
            Screen::Params(editor) => editor.draw(frame, area, theme),
            Screen::Preview(preview) => preview.draw(frame, area, theme),
            Screen::ExchangeLog(log) => log.draw(frame, area, theme),
            Screen::Palette(palette) => palette.draw(frame, area, theme),
            Screen::AttachPath(path) => path.draw(frame, area, theme),
            Screen::CodeBlocks(blocks) => blocks.draw(frame, area, theme),
        }
    }

    if app.help_visible() {
        let help = screens::help::draw(
            frame,
            area,
            theme,
            app.help_scroll(),
            &app.clipboard_summary(),
        );
        app.set_help_max_scroll(help.max_scroll);
        app.set_help_page_rows(help.page_rows);
    }
}

/// Mark a pane's block as owning the keyboard. Letters in the conversation and
/// chat list are commands, so focus must be visible beyond the footer hints.
pub(crate) fn focus_block(block: Block<'static>, theme: Theme) -> Block<'static> {
    block
        .border_style(theme.accent())
        .title_style(theme.accent().add_modifier(Modifier::BOLD))
}

/// Group digits with commas: `12345` → `12,345`.
pub(crate) fn format_tokens(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(character);
    }
    out
}

/// Four decimals under a cent so small estimates stay visible, otherwise two.
pub(crate) fn format_cost(cost: f64) -> String {
    if cost < 0.01 {
        format!("{cost:.4}")
    } else {
        format!("{cost:.2}")
    }
}

/// Short token figure for the hidden-sidebar header: `41230` → `41.2k`.
pub(crate) fn format_compact_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        return format!("{}M", trimmed_decimal(tokens as f64 / 1_000_000.0));
    }
    if tokens >= 1_000 {
        return format!("{}k", trimmed_decimal(tokens as f64 / 1_000.0));
    }
    tokens.to_string()
}

/// Context window in readable units: `1000000` → `1M`, `200000` → `200k`.
pub(crate) fn format_context_window(window: u64) -> String {
    if window >= 1_000_000 {
        format!("{}M", trimmed_decimal(window as f64 / 1_000_000.0))
    } else if window >= 1_000 {
        format!("{}k", trimmed_decimal(window as f64 / 1_000.0))
    } else {
        window.to_string()
    }
}

fn trimmed_decimal(value: f64) -> String {
    let text = format!("{value:.1}");
    text.trim_end_matches(".0").to_string()
}

pub(crate) fn format_percent(tokens: u64, window: u64) -> String {
    if window == 0 {
        return "0%".to_string();
    }
    format!("{:.0}%", tokens as f64 * 100.0 / window as f64)
}

#[cfg(test)]
pub(crate) fn style_summary(buffer: &ratatui::buffer::Buffer) -> String {
    use std::collections::BTreeMap;

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for cell in buffer.content() {
        let key = format!("fg={:?} bg={:?}", cell.fg, cell.bg);
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut lines: Vec<(usize, String)> = counts
        .into_iter()
        .map(|(style, count)| (count, style))
        .collect();
    lines.sort_by(|left, right| right.0.cmp(&left.0).then(left.1.cmp(&right.1)));
    lines
        .into_iter()
        .map(|(count, style)| format!("{count:>4}  {style}"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    fn render(width: u16, height: u16) -> String {
        render_app(&App::test_app(), width, height)
    }

    fn render_app(app: &App, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));

        terminal
            .draw(|frame| draw(frame, app))
            .unwrap_or_else(|error| panic!("failed to draw the empty layout: {error}"));

        terminal.backend().to_string()
    }

    #[test]
    fn empty_layout_at_120x40() {
        insta::assert_snapshot!("empty_layout_120x40", render(120, 40));
    }

    #[test]
    fn empty_layout_at_80x24() {
        insta::assert_snapshot!("empty_layout_80x24", render(80, 24));
    }

    fn chat_list_app() -> App {
        let mut app = App::test_app();
        app.set_chats_for_test(vec![
            crate::storage::ChatSummary {
                id: 2,
                title: "Pinned chat".to_string(),
                provider: "anthropic".to_string(),
                model: "claude-opus-5-5".to_string(),
                pinned: true,
                updated_at: 2,
            },
            crate::storage::ChatSummary {
                id: 1,
                title: "Second chat".to_string(),
                provider: "openai".to_string(),
                model: "gpt-6.2-sol".to_string(),
                pinned: false,
                updated_at: 1,
            },
        ]);
        app
    }

    #[test]
    fn chat_list_snapshot_at_120x40() {
        insta::assert_snapshot!("chat_list_120x40", render_app(&chat_list_app(), 120, 40));
    }

    #[test]
    fn chat_list_snapshot_at_80x24() {
        insta::assert_snapshot!("chat_list_80x24", render_app(&chat_list_app(), 80, 24));
    }

    #[test]
    fn figures_are_grouped_and_formatted_for_the_panel_and_header() {
        assert_eq!(format_tokens(12_345), "12,345");
        assert_eq!(format_tokens(999), "999");
        assert_eq!(format_compact_tokens(41_230), "41.2k");
        assert_eq!(format_compact_tokens(1_000_000), "1M");
        assert_eq!(format_context_window(1_000_000), "1M");
        assert_eq!(format_context_window(200_000), "200k");
        assert_eq!(format_percent(41_230, 1_000_000), "4%");
        assert_eq!(format_cost(0.0042), "0.0042");
        assert_eq!(format_cost(0.05), "0.05");
    }

    #[test]
    fn the_layout_splits_the_sidebar_and_the_conversation() {
        use ratatui::layout::Rect;

        let panes = layout(Rect::new(0, 0, 80, 24), &chat_list_app());
        assert_eq!(panes.header, Rect::new(0, 0, 80, 1));
        assert_eq!(panes.sidebar, Some(Rect::new(0, 1, 26, 18)));
        assert_eq!(panes.conversation, Rect::new(26, 1, 54, 18));
        assert_eq!(panes.chips, Rect::new(0, 19, 80, 1));
        assert_eq!(panes.prompt, Rect::new(0, 20, 80, 3));
        assert_eq!(panes.footer, Rect::new(0, 23, 80, 1));
    }

    #[test]
    fn hiding_the_sidebar_gives_the_whole_width_to_the_conversation() {
        use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
        use ratatui::layout::Rect;

        let mut app = chat_list_app();
        app.update(Event::Key(KeyEvent::new(
            KeyCode::Char('b'),
            KeyModifiers::CONTROL,
        )));
        let panes = layout(Rect::new(0, 0, 80, 24), &app);
        assert_eq!(panes.sidebar, None);
        assert_eq!(panes.conversation, Rect::new(0, 1, 80, 18));
    }

    #[test]
    fn params_editor_draws_over_the_layout() {
        use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

        let mut app = App::with_conversation(Vec::new());
        app.update(Event::Key(KeyEvent::new(
            KeyCode::Char('t'),
            KeyModifiers::CONTROL,
        )));

        let screen = render_app(&app, 80, 24);
        assert!(screen.contains("Params · anthropic"), "screen:\n{screen}");
        assert!(screen.contains("\"params\""), "screen:\n{screen}");
        assert!(screen.contains("Ctrl+S save"), "screen:\n{screen}");
    }

    #[test]
    fn request_preview_draws_the_url_headers_and_body() {
        use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

        let mut app = App::with_conversation(Vec::new());
        app.update(Event::Key(KeyEvent::new(KeyCode::F(5), KeyModifiers::NONE)));

        let screen = render_app(&app, 80, 24);
        assert!(screen.contains("Request preview"), "screen:\n{screen}");
        assert!(screen.contains("POST"), "screen:\n{screen}");
        assert!(screen.contains("Ctrl+S send"), "screen:\n{screen}");
    }

    #[test]
    fn attach_path_draws_over_the_layout() {
        use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

        let mut app = App::with_conversation(Vec::new());
        app.update(Event::Key(KeyEvent::new(
            KeyCode::Char('a'),
            KeyModifiers::CONTROL,
        )));

        let screen = render_app(&app, 80, 24);
        assert!(screen.contains("Attach image"), "screen:\n{screen}");
        assert!(screen.contains("Tab complete"), "screen:\n{screen}");
    }

    #[test]
    fn exchange_log_draws_over_the_layout() {
        use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

        let mut app = App::with_conversation(Vec::new());
        app.update(Event::Key(KeyEvent::new(
            KeyCode::Char('l'),
            KeyModifiers::CONTROL,
        )));

        let screen = render_app(&app, 80, 24);
        assert!(screen.contains("Exchange log"), "screen:\n{screen}");
        assert!(screen.contains("No exchanges yet"), "screen:\n{screen}");
    }

    #[test]
    fn open_chat_header_snapshot_at_80x24() {
        let app = App::with_conversation(Vec::new());
        insta::assert_snapshot!("open_chat_header_80x24", render_app(&app, 80, 24));
    }

    #[test]
    fn the_sidebar_can_be_hidden_at_80x24() {
        use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

        let mut app = chat_list_app();
        app.update(Event::Key(KeyEvent::new(
            KeyCode::Char('b'),
            KeyModifiers::CONTROL,
        )));
        let screen = render_app(&app, 80, 24);

        assert!(!screen.contains("Chats"), "screen:\n{screen}");
        assert!(screen.contains("Conversation"), "screen:\n{screen}");
    }

    fn themed_app(setting: &str) -> App {
        let mut config = crate::test_support::test_config("anthropic");
        config.settings.theme = setting.to_string();
        let store = crate::storage::Store::open_in_memory()
            .unwrap_or_else(|error| panic!("failed to open the test store: {error}"));
        App::test_app_with(config, store, std::path::PathBuf::from("/nonexistent"))
    }

    fn themed_summary(app: &App) -> String {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
        terminal
            .draw(|frame| draw(frame, app))
            .unwrap_or_else(|error| panic!("failed to draw the themed layout: {error}"));
        style_summary(terminal.backend().buffer())
    }

    #[test]
    fn dark_theme_snapshot() {
        insta::assert_snapshot!("theme_dark_80x24", themed_summary(&themed_app("dark")));
    }

    #[test]
    fn light_theme_snapshot() {
        insta::assert_snapshot!("theme_light_80x24", themed_summary(&themed_app("light")));
    }
}
