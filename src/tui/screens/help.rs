//! Full-screen key and feature help.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::widgets::{Block, Clear, Paragraph};

/// Draw a small centred placeholder until T22 adds the full help content.
pub(crate) fn draw(frame: &mut Frame, area: Rect) {
    let width = area.width.saturating_sub(4).clamp(1, 50);
    let height = area.height.saturating_sub(2).clamp(1, 11);
    let rows = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(height),
        Constraint::Fill(1),
    ])
    .split(area);
    let Some(row) = rows.get(1) else {
        return;
    };
    let columns = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(width),
        Constraint::Fill(1),
    ])
    .split(*row);
    let Some(popup) = columns.get(1).copied() else {
        return;
    };

    let text = "Ctrl+F   Search chats\nr p c d x  rename, pin, dup, delete, export\nCtrl+↑/↓  Select a message\n e r d y  Edit, regenerate, delete, copy\n l        Open the reply's exchange\nCtrl+L   Exchange log\nCtrl+Q   Quit\nF1       Close help\nFull help arrives with the palette.";
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(text).block(Block::bordered().title(" Help ")),
        popup,
    );
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    #[test]
    fn draws_at_a_small_terminal_size() {
        let mut terminal = Terminal::new(TestBackend::new(20, 5))
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));

        terminal
            .draw(|frame| draw(frame, frame.area()))
            .unwrap_or_else(|error| panic!("failed to draw the help overlay: {error}"));

        assert!(terminal.backend().to_string().contains("Help"));
    }
}
