//! The one-line app header: chat title, target and prompt file.

use std::time::SystemTime;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;

use super::super::app::{App, PromptState};

/// Draw the open chat's title, target and prompt-file info.
pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let text = match app.conversation() {
        Some(conversation) => {
            let chat = &conversation.chat;
            let prompt = match &conversation.prompt {
                PromptState::None => "prompt: none".to_string(),
                PromptState::Missing(path) => {
                    format!("prompt: {} (missing)", path.display())
                }
                PromptState::Present(info) => format!(
                    "prompt: {} ({} B, {})",
                    info.path.display(),
                    info.bytes,
                    changed_label(info.modified)
                ),
            };
            format!(
                " {} · {}:{} · {prompt}",
                chat.title, chat.provider, chat.model
            )
        }
        None => format!(" open-prompts · {} chats", app.chats().len()),
    };
    if app.sidebar_visible() {
        frame.render_widget(Paragraph::new(text), area);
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
    frame.render_widget(Paragraph::new(text), text_area);
    frame.render_widget(
        Paragraph::new(Span::styled(label, app.theme().accent())),
        label_area,
    );
    app.record_new_chat_rect(label_area);
}

/// A short age for the prompt file's last modification time.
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
