//! Pure rendering from `App` state.
//!
//! Views only read state; all mutations happen in `App::update`.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};

use super::app::{App, Screen};
use super::screens;

pub(crate) mod attachments;
pub(crate) mod conversation;
pub(crate) mod footer;
pub(crate) mod header;
pub(crate) mod prompt;
pub(crate) mod sidebar;

/// Draw the whole app: header, sidebar, conversation, prompt and footer.
pub(crate) fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let rows = Layout::vertical([
        Constraint::Length(1), // header
        Constraint::Min(1),    // sidebar and conversation
        Constraint::Length(1), // attachment chips, empty until T21
        Constraint::Length(3), // prompt
        Constraint::Length(1), // footer
    ])
    .split(area);

    header::draw(frame, rows[0], app);

    let main = Layout::horizontal([Constraint::Length(26), Constraint::Min(1)]).split(rows[1]);
    sidebar::draw(frame, main[0], app);
    conversation::draw(frame, main[1], app);

    attachments::draw(frame, rows[2]);
    prompt::draw(frame, rows[3], app);
    footer::draw(frame, rows[4], app);

    if let Some(screen) = app.screen() {
        match screen {
            Screen::Picker(picker) => picker.draw(frame, area),
            Screen::Text(input) => input.draw(frame, area),
            Screen::Confirm(confirm) => confirm.draw(frame, area),
            Screen::Params(editor) => editor.draw(frame, area),
            Screen::Preview(preview) => preview.draw(frame, area),
            Screen::ExchangeLog(log) => log.draw(frame, area),
        }
    }

    if app.help_visible() {
        screens::help::draw(frame, area);
    }
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    /// Render the empty layout and return the test terminal's text view.
    fn render(width: u16, height: u16) -> String {
        render_app(&App::test_app(), width, height)
    }

    /// Render `app` and return the test terminal's text view.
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

    /// A list with a pinned and an unpinned chat, for the sidebar snapshot.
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
}
