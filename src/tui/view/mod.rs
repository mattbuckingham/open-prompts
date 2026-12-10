//! Pure rendering from `App` state.
//!
//! Views only read state; all mutations happen in `App::update`.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};

use super::app::App;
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

    header::draw(frame, rows[0]);

    let main = Layout::horizontal([Constraint::Length(26), Constraint::Min(1)]).split(rows[1]);
    sidebar::draw(frame, main[0]);
    conversation::draw(frame, main[1], app);

    attachments::draw(frame, rows[2]);
    prompt::draw(frame, rows[3]);
    footer::draw(frame, rows[4]);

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
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
        let app = App::new();

        terminal
            .draw(|frame| draw(frame, &app))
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
}
