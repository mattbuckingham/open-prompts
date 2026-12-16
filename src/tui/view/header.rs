//! The one-line app header: chat title, target and prompt file.

use std::time::SystemTime;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::super::app::{App, ContextSummary, PromptState};
use super::{format_compact_tokens, format_cost, format_percent};

pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    if app.sidebar_visible() {
        draw_chat_header(frame, area, app);
        return;
    }
    let label = " + New ";
    let label_width = u16::try_from(Span::raw(label).width()).unwrap_or(u16::MAX);
    let label_width = label_width.min(area.width);
    let text_width = area.width.saturating_sub(label_width);
    let text_area = Rect {
        width: text_width,
        ..area
    };
    let label_area = Rect {
        x: area.x + text_width,
        width: label_width,
        ..area
    };
    draw_chat_header(frame, text_area, app);
    frame.render_widget(
        Paragraph::new(Span::styled(label, app.theme().accent())),
        label_area,
    );
    app.record_new_chat_rect(label_area);
}

fn draw_chat_header(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let Some(conversation) = app.conversation() else {
        let text = format!(" open-prompts · {} chats", app.chats().len());
        frame.render_widget(Paragraph::new(text).style(theme.base()), area);
        return;
    };
    let chat = &conversation.chat;
    let prompt = match &conversation.prompt {
        PromptState::None => "prompt: none".to_string(),
        PromptState::Missing(path) => format!("prompt: {} (missing)", path.display()),
        PromptState::Present(info) => format!(
            "prompt: {} ({} B, {})",
            info.path.display(),
            info.bytes,
            changed_label(info.modified)
        ),
    };
    let prefix = format!(" {} · ", chat.title);
    let target = format!("{}:{}", chat.provider, chat.model);
    let prompt_suffix = format!(" · {prompt}");
    let summary = if app.sidebar_visible() {
        None
    } else {
        app.context_summary().as_ref().and_then(header_summary_text)
    };
    let mut suffix = prompt_suffix.clone();
    if let Some(summary) = summary {
        let with_summary = format!("{prompt_suffix} · {summary}");
        let base_width = Span::raw(prefix.as_str()).width()
            + Span::raw(target.as_str()).width()
            + Span::raw(with_summary.as_str()).width();
        if base_width <= usize::from(area.width) {
            suffix = with_summary;
        }
    }
    let prefix_width = u16::try_from(Span::raw(prefix.as_str()).width()).unwrap_or(u16::MAX);
    let target_width = u16::try_from(Span::raw(target.as_str()).width()).unwrap_or(u16::MAX);
    let start = area.x.saturating_add(prefix_width);
    let width = target_width.min(area.right().saturating_sub(start));
    if width > 0 && area.height > 0 {
        app.set_target_rect(Rect {
            x: start,
            y: area.y,
            width,
            height: 1,
        });
    }
    let line = Line::from(vec![
        Span::raw(prefix),
        Span::styled(target, theme.accent()),
        Span::raw(suffix),
    ]);
    frame.render_widget(Paragraph::new(line).style(theme.base()), area);
}

fn header_summary_text(summary: &ContextSummary) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(tokens) = summary.tokens {
        parts.push(format_compact_tokens(tokens));
        if let Some(window) = summary.context_window {
            parts.push(format_percent(tokens, window));
        }
    }
    if summary.has_prices {
        parts.push(format!(
            "${}",
            format_cost(summary.spent_usd.unwrap_or_default())
        ));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

fn changed_label(modified: Option<SystemTime>) -> String {
    let Some(modified) = modified else {
        return "changed: unknown".to_string();
    };
    let Ok(age) = SystemTime::now().duration_since(modified) else {
        return "changed: in the future".to_string();
    };
    let seconds = age.as_secs();
    if seconds < 60 {
        "changed: just now".to_string()
    } else if seconds < 3_600 {
        format!("changed: {}m ago", seconds / 60)
    } else if seconds < 86_400 {
        format!("changed: {}h ago", seconds / 3_600)
    } else {
        format!("changed: {}d ago", seconds / 86_400)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn prompt_age_uses_the_largest_useful_unit() {
        let now = SystemTime::now();
        assert_eq!(changed_label(Some(now)), "changed: just now");
        assert_eq!(
            changed_label(Some(now - Duration::from_secs(90))),
            "changed: 1m ago"
        );
        assert_eq!(
            changed_label(Some(now - Duration::from_secs(2 * 3_600))),
            "changed: 2h ago"
        );
        assert_eq!(
            changed_label(Some(now - Duration::from_secs(3 * 86_400))),
            "changed: 3d ago"
        );
    }
}
