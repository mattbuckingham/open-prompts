//! The chat list sidebar: search line and two-line chat rows.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};

use crate::storage::ChatSummary;

use super::super::action::Action;
use super::super::app::{App, ContextSummary, Focus};
use super::super::keymap;
use super::super::theme::Theme;
use super::{focus_block, format_context_window, format_cost, format_percent, format_tokens};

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
    let content = list_area(inner);
    let summary = app
        .context_panel_visible()
        .then(|| app.context_summary())
        .flatten();
    if let Some(summary) = summary {
        let panel_height = 3.min(content.height);
        let list_height = content.height.saturating_sub(panel_height);
        let list_rect = Rect {
            height: list_height,
            ..content
        };
        let panel_rect = Rect {
            y: content.y + list_height,
            height: panel_height,
            ..content
        };
        draw_list(frame, list_rect, app, theme);
        draw_context_panel(frame, panel_rect, &summary, theme);
    } else {
        draw_list(frame, content, app, theme);
    }
}

fn draw_context_panel(frame: &mut Frame, area: Rect, summary: &ContextSummary, theme: Theme) {
    let mut lines = vec![Line::styled(
        "Context",
        theme.accent().add_modifier(Modifier::BOLD),
    )];
    let token_line = match summary.tokens {
        Some(tokens) => {
            let mut text = format!("{} tokens", format_tokens(tokens));
            if let Some(window) = summary.context_window {
                text.push_str(&format!(
                    " · {} of {}",
                    format_percent(tokens, window),
                    format_context_window(window)
                ));
            }
            text
        }
        None => String::new(),
    };
    if !token_line.is_empty() {
        lines.push(Line::styled(token_line, theme.muted()));
    }
    let spent_line = if summary.has_prices {
        format!(
            "${} spent (est.)",
            format_cost(summary.spent_usd.unwrap_or_default())
        )
    } else {
        format!("no prices for {}", summary.target)
    };
    lines.push(Line::styled(spent_line, theme.muted()));
    frame.render_widget(Paragraph::new(lines).style(theme.base()), area);
}

fn search_area(inner: Rect) -> Rect {
    Rect {
        width: inner.width,
        height: 1,
        ..inner
    }
}

fn list_area(inner: Rect) -> Rect {
    Rect {
        y: inner.y + 1,
        height: inner.height - 1,
        ..inner
    }
}

fn search_line(app: &App, theme: Theme) -> Paragraph<'static> {
    let search = if app.search().is_empty() {
        Span::styled("search…", theme.muted())
    } else {
        Span::raw(app.search().to_string())
    };
    Paragraph::new(Line::from(vec![Span::styled("> ", theme.accent()), search])).style(theme.base())
}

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
        .map(|chat| {
            chat_item(
                chat,
                app.is_streaming(chat.id),
                app.is_unread(chat.id),
                theme,
            )
        })
        .collect::<Vec<_>>();

    let mut state = ListState::default();
    let top = app.list_top();
    let selected = app
        .selected()
        .checked_sub(top)
        .filter(|index| *index < visible);
    state.select(selected);
    frame.render_stateful_widget(
        List::new(items)
            .style(theme.base())
            .highlight_style(Style::new().add_modifier(Modifier::REVERSED)),
        area,
        &mut state,
    );
}

fn chat_item(chat: &ChatSummary, streaming: bool, unread: bool, theme: Theme) -> ListItem<'static> {
    let pin = if chat.pinned { "*" } else { " " };
    let live = if streaming { "~" } else { " " };
    // The live mark sits before the title so a long title cannot hide it.
    let mut title_spans = vec![
        Span::styled(pin, theme.warning()),
        Span::styled(live, theme.success()),
        Span::raw(" "),
    ];
    if unread {
        title_spans.push(Span::styled("• ", theme.accent()));
    }
    title_spans.push(Span::styled(
        chat.title.clone(),
        Style::new().add_modifier(Modifier::BOLD),
    ));
    let title = Line::from(title_spans);
    let target = Line::from(vec![
        Span::raw("   "),
        Span::styled(chat.model.clone(), theme.muted()),
    ]);
    ListItem::new(vec![title, target])
}
