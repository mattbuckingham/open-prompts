//! The status line and key-hint footer.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;

use super::super::app::{App, Focus};

/// Draw the latest status message, or the key hints when there is none.
pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    match app.status() {
        Some(status) => frame.render_widget(
            Paragraph::new(fit_status(status, area.width)).style(theme.warning()),
            area,
        ),
        None => frame.render_widget(Paragraph::new(hints(app)).style(theme.base()), area),
    }
}

/// Keep a status on its one line: cut it at the terminal width and mark the cut.
fn fit_status(status: &str, width: u16) -> String {
    let line = format!(" {status}");
    let limit = usize::from(width);
    if limit == 0 {
        return String::new();
    }
    if Span::raw(line.as_str()).width() <= limit {
        return line;
    }

    let mut fitted = String::new();
    let mut used = 0;
    for character in line.chars() {
        let character_width = Span::raw(character.to_string()).width();
        if used + character_width > limit - 1 {
            break;
        }
        fitted.push(character);
        used += character_width;
    }
    fitted.push('…');
    fitted
}

/// The hint line for the focused pane.
fn hints(app: &App) -> &'static str {
    match app.focus() {
        Focus::Sidebar if app.search_focused() => {
            " type to filter · ↑/↓ select · Enter open · Esc clear/leave · F1 help"
        }
        Focus::Sidebar => {
            " Enter open · r rename · p pin · c dup · d delete · x export · Ctrl+P palette · F1 help"
        }
        Focus::Conversation => {
            " ↑/↓ scroll/select · Alt+↑/↓ select · PgUp/PgDn scroll · Tab focus · Ctrl+P palette · Ctrl+Q quit"
        }
        Focus::Prompt => {
            " Enter send · Shift+Enter newline · PgUp/PgDn scroll · ↑ select · Tab focus · Ctrl+P palette · F1 help"
        }
        Focus::Attachments => " ←/→ select · Delete remove · Ctrl+A attach · Tab focus · F1 help",
    }
}

#[cfg(test)]
mod tests {
    use super::fit_status;

    #[test]
    fn a_short_status_is_shown_in_full() {
        assert_eq!(fit_status("Params saved", 40), " Params saved");
    }

    #[test]
    fn a_long_status_is_cut_and_marked() {
        let fitted = fit_status(
            "Exported a-very-long-chat-name.md and a-very-long-chat-name.json in exports/",
            20,
        );
        assert_eq!(ratatui::text::Span::raw(fitted.as_str()).width(), 20);
        assert!(fitted.ends_with('…'), "status:\n{fitted}");
    }
}
