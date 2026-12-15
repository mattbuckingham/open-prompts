//! The chat list sidebar: search line and two-line chat rows.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};

use crate::storage::ChatSummary;

use super::super::action::Action;
use super::super::app::{App, Focus};
use super::super::keymap;
use super::super::theme::Theme;
use super::focus_block;

/// Draw the search box and the chats that fit at the current height.
pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let block = Block::bordered()
        .title(" Chats ")
        .title_top(Line::from(Span::styled(" + New ", theme.accent())).right_aligned())
        .style(theme.base());
    let block = if app.focus() == Focus::Sidebar {
        focus_block(block, theme)
    } else {
        block
    };
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let label_width = 7.min(area.width);
    app.record_new_chat_rect(Rect {
        x: area.x + area.width.saturating_sub(label_width),
        y: area.y,
        width: label_width,
        height: 1,
    });
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    frame.render_widget(search_line(app, theme), search_area(inner));
    if inner.height < 2 {
        return;
    }
    draw_list(frame, list_area(inner), app, theme);
}

/// The one-row search line at the top of the sidebar.
fn search_area(inner: Rect) -> Rect {
    Rect {
        width: inner.width,
        height: 1,
        ..inner
    }
}

/// Everything under the search line.
fn list_area(inner: Rect) -> Rect {
    Rect {
        y: inner.y + 1,
        height: inner.height - 1,
        ..inner
    }
}

/// The search box: its text, or a placeholder while it is empty.
fn search_line(app: &App, theme: Theme) -> Paragraph<'static> {
    let search = if app.search().is_empty() {
        Span::styled("search…", theme.muted())
    } else {
        Span::raw(app.search().to_string())
    };
    Paragraph::new(Line::from(vec![Span::styled("> ", theme.accent()), search])).style(theme.base())
}

/// Draw the chat rows, or the message that explains an empty list.
fn draw_list(frame: &mut Frame, area: Rect, app: &App, theme: Theme) {
    if app.chats().is_empty() {
        if app.search().is_empty() {
            let new = keymap::first_label(Action::NewChat);
            frame.render_widget(
                Paragraph::new(format!("No chats yet\n{new} to start one")).style(theme.muted()),
                area,
            );
        } else {
            frame.render_widget(Paragraph::new("No matches").style(theme.muted()), area);
        }
        return;
    }

    let visible = app.visible_chat_rows();
    let items = app
        .chats()
        .iter()
        .skip(app.list_top())
        .take(visible)
        .map(|chat| chat_item(chat, app.is_streaming(chat.id), theme))
        .collect::<Vec<_>>();

    let mut state = ListState::default();
    let selected = app.selected().saturating_sub(app.list_top());
    state.select(Some(selected));
    frame.render_stateful_widget(
        List::new(items)
            .style(theme.base())
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED)),
        area,
        &mut state,
    );
}

/// One two-line row: the title with pin and live marks, then the model.
fn chat_item(chat: &ChatSummary, streaming: bool, theme: Theme) -> ListItem<'static> {
    let pin = if chat.pinned { "*" } else { " " };
    let live = if streaming { "~" } else { " " };
    // The live mark sits before the title so a long title cannot hide it.
    let title = Line::from(vec![
        Span::styled(pin, theme.warning()),
        Span::styled(live, theme.success()),
        Span::raw(" "),
        Span::styled(
            chat.title.clone(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
    ]);
    let target = Line::from(vec![
        Span::raw("   "),
        Span::styled(chat.model.clone(), theme.muted()),
    ]);
    ListItem::new(vec![title, target])
}
