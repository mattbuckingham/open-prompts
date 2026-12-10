//! The chat list sidebar: search line and two-line chat rows.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};

use super::super::app::App;

/// Draw the search box and the chats that fit at the current height.
pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let block = Block::bordered().title(" Chats ");
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let search = if app.search().is_empty() {
        Span::styled("search…", Style::new().fg(Color::DarkGray))
    } else {
        Span::raw(app.search())
    };
    let search_area = Rect {
        width: inner.width,
        height: 1,
        ..inner
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("> ", Style::new().fg(Color::Cyan)),
            search,
        ])),
        search_area,
    );

    if inner.height < 2 {
        return;
    }
    let list_area = Rect {
        y: inner.y + 1,
        height: inner.height - 1,
        ..inner
    };

    if app.chats().is_empty() {
        let message = if app.search().is_empty() {
            "No chats yet"
        } else {
            "No matches"
        };
        frame.render_widget(
            Paragraph::new(message).style(Style::new().fg(Color::DarkGray)),
            list_area,
        );
        return;
    }

    let visible = app.visible_chat_rows();
    let items = app
        .chats()
        .iter()
        .skip(app.list_top())
        .take(visible)
        .map(|chat| {
            let pin = if chat.pinned { "*" } else { " " };
            let live = if app.is_streaming(chat.id) { "~" } else { " " };
            let title = Line::from(vec![
                Span::styled(pin, Style::new().fg(Color::Yellow)),
                Span::raw(" "),
                Span::styled(
                    chat.title.clone(),
                    Style::new().add_modifier(Modifier::BOLD),
                ),
                Span::raw(" "),
                Span::styled(live, Style::new().fg(Color::Green)),
            ]);
            let target = Line::from(vec![
                Span::raw("   "),
                Span::styled(chat.model.clone(), Style::new().fg(Color::DarkGray)),
            ]);
            ListItem::new(vec![title, target])
        })
        .collect::<Vec<_>>();

    let mut state = ListState::default();
    let selected = app.selected().saturating_sub(app.list_top());
    state.select(Some(selected));
    frame.render_stateful_widget(
        List::new(items).highlight_style(Style::new().add_modifier(Modifier::REVERSED)),
        list_area,
        &mut state,
    );
}
