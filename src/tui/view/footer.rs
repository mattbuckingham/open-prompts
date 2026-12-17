//! The status line and key-hint footer.

use ratatui::Frame;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::storage::Role;

use super::super::action::Action;
use super::super::app::keys::{CHIP_KEYS, PROMPT_KEYS, SEARCH_KEYS, SIDEBAR_KEYS};
use super::super::app::{App, Focus};
use super::super::keymap;
use super::super::markdown;
use super::super::screens::{key_events_for_label, key_label};

type Hint = (&'static str, &'static str);

pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    match app.status() {
        Some(status) => frame.render_widget(
            Paragraph::new(fit_status(status, area.width)).style(theme.warning()),
            area,
        ),
        None => draw_hints(frame, area, &fitted_hints(app, area.width), app),
    }
}

fn draw_hints(frame: &mut Frame, area: Rect, hints: &[Hint], app: &App) {
    let theme = app.theme();
    let mut spans = Vec::new();
    let mut cursor = area.x;
    if !hints.is_empty() {
        spans.push(Span::raw(" "));
        cursor = cursor.saturating_add(1);
    }
    for (index, hint) in hints.iter().enumerate() {
        let (label, what) = *hint;
        if index > 0 {
            spans.push(Span::raw(" · "));
            cursor = cursor.saturating_add(3);
        }
        let key_events = if label == "type" {
            Vec::new()
        } else {
            key_events_for_label(label)
        };
        if key_events.is_empty() {
            let text = format!("{label} {what}");
            cursor = cursor.saturating_add(display_width(&text));
            spans.push(Span::styled(text, theme.base()));
            continue;
        }
        let start = cursor;
        let tokens: Vec<&str> = label.split('/').collect();
        if label.contains('/') && tokens.len() == key_events.len() {
            for (index, token) in tokens.iter().enumerate() {
                let width = display_width(token);
                record_key(app, area, cursor, width, key_events[index]);
                spans.push(Span::styled((*token).to_string(), theme.accent()));
                cursor = cursor.saturating_add(width);
                if index + 1 < tokens.len() {
                    spans.push(Span::styled("/", theme.accent()));
                    cursor = cursor.saturating_add(1);
                }
            }
            let word = format!(" {what}");
            cursor = cursor.saturating_add(display_width(&word));
            spans.push(Span::styled(word, theme.base()));
            continue;
        }
        let width = display_width(&format!("{label} {what}"));
        record_key(app, area, start, width, key_events[0]);
        spans.push(Span::styled(label.to_string(), theme.accent()));
        spans.push(Span::styled(format!(" {what}"), theme.base()));
        cursor = cursor.saturating_add(width);
    }
    frame.render_widget(Paragraph::new(Line::from(spans)).style(theme.base()), area);
}

fn display_width(text: &str) -> u16 {
    u16::try_from(Span::raw(text).width()).unwrap_or(u16::MAX)
}

fn record_key(app: &App, area: Rect, x: u16, width: u16, key: KeyEvent) {
    let end = x.saturating_add(width).min(area.right());
    if end > x && area.height > 0 {
        app.record_footer_key(
            Rect {
                x,
                y: area.y,
                width: end - x,
                height: 1,
            },
            key,
        );
    }
}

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

#[cfg(test)]
fn hints(app: &App, width: u16) -> String {
    let hints = fitted_hints(app, width);
    if hints.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = hints
        .iter()
        .map(|(key, what)| format!("{key} {what}"))
        .collect();
    format!(" {}", parts.join(" · "))
}

/// The three common hints stay at the end; the others drop from the right
/// until the line fits, so a hint is never cut in half.
fn fitted_hints(app: &App, width: u16) -> Vec<Hint> {
    let (optional, new_label) = match app.focus() {
        Focus::Sidebar if app.search_focused() => (search_hints(), "new"),
        Focus::Sidebar if app.chats().is_empty() && app.search().is_empty() => (
            vec![(keymap::first_label(Action::FocusSearch), "search")],
            "new chat",
        ),
        Focus::Sidebar => (sidebar_hints(app), "new"),
        Focus::Conversation => (conversation_hints(app), "new"),
        Focus::Prompt if app.conversation().is_none() => (
            vec![(keymap::first_label(Action::FocusNext), "focus")],
            "new chat",
        ),
        Focus::Prompt => (prompt_hints(app), "new"),
        Focus::Attachments => (chip_hints(), "new"),
    };
    let mandatory: [Hint; 3] = [
        (keymap::first_label(Action::NewChat), new_label),
        (keymap::first_label(Action::ShowPalette), "palette"),
        (keymap::first_label(Action::ToggleHelp), "all keys"),
    ];
    fit_hints(optional, &mandatory, width)
}

fn search_hints() -> Vec<Hint> {
    SEARCH_KEYS.to_vec()
}

fn sidebar_hints(app: &App) -> Vec<Hint> {
    let mut hints = vec![(key_label(SIDEBAR_KEYS, "open"), "open")];
    if app.has_unread_chats() {
        hints.push((keymap::first_label(Action::NextUnreadChat), "next unread"));
    }
    hints.push((keymap::first_label(Action::RenameChat), "rename"));
    hints.push((keymap::first_label(Action::TogglePin), "pin"));
    hints.push((keymap::first_label(Action::DuplicateChat), "dup"));
    hints.push((keymap::first_label(Action::DeleteChat), "delete"));
    hints.push((keymap::first_label(Action::ExportChat), "export"));
    hints
}

fn prompt_hints(app: &App) -> Vec<Hint> {
    let mut hints = Vec::new();
    if let Some(conversation) = app.conversation()
        && app.is_streaming(conversation.chat.id)
    {
        hints.push((keymap::first_label(Action::StopSend), "stop"));
    }
    hints.push((keymap::first_label(Action::Send), "send"));
    hints.push((keymap::first_label(Action::InsertNewline), "newline"));
    if app.prompt_text().is_empty() {
        let arrow = key_label(PROMPT_KEYS, "select message when empty");
        hints.push((arrow, "select message"));
    }
    hints.push((keymap::first_label(Action::ChangeTarget), "model"));
    hints.push((keymap::first_label(Action::AttachImage), "attach"));
    hints.push((keymap::first_label(Action::PreviewRequest), "preview"));
    hints
}

fn conversation_hints(app: &App) -> Vec<Hint> {
    let Some(selected) = app.selected_message_id() else {
        return vec![
            (
                key_pair(
                    keymap::first_label(Action::StepPreviousMessage),
                    keymap::first_label(Action::StepNextMessage),
                ),
                "select",
            ),
            (
                key_pair(
                    keymap::first_label(Action::ScrollPageUp),
                    keymap::first_label(Action::ScrollPageDown),
                ),
                "scroll",
            ),
            (keymap::first_label(Action::ShowExchangeLog), "log"),
        ];
    };
    let selected_message = app
        .conversation()
        .and_then(|conversation| conversation.messages.iter().find(|m| m.id == selected));
    let mut hints = vec![
        (keymap::first_label(Action::EditMessage), "edit"),
        (keymap::first_label(Action::RegenerateMessage), "regen"),
        (keymap::first_label(Action::DeleteMessage), "delete"),
        (keymap::first_label(Action::CopyMessage), "copy"),
    ];
    if selected_message.is_some_and(|message| !markdown::code_blocks(&message.content).is_empty()) {
        hints.push((keymap::first_label(Action::CopyCodeBlock), "code"));
    }
    hints.push((keymap::first_label(Action::ShowMessageExchange), "log"));
    if let Some(message) = selected_message {
        if message.role == Role::Assistant
            && message
                .thinking
                .as_deref()
                .is_some_and(|thinking| !thinking.trim().is_empty())
        {
            hints.push((keymap::first_label(Action::ToggleThinking), "thinking"));
        }
        if !message.attachments.is_empty() {
            hints.push((keymap::first_label(Action::OpenImage), "image"));
        }
    }
    hints.push((keymap::first_label(Action::StopSend), "prompt"));
    hints
}

fn chip_hints() -> Vec<Hint> {
    let mut hints: Vec<Hint> = CHIP_KEYS.to_vec();
    hints.push((keymap::first_label(Action::AttachImage), "attach"));
    hints.push((keymap::first_label(Action::FocusNext), "focus"));
    hints
}

fn key_pair(first: &'static str, second: &'static str) -> &'static str {
    if first == "↑" && second == "↓" {
        "↑/↓"
    } else if first == "PgUp" && second == "PgDn" {
        "PgUp/PgDn"
    } else {
        first
    }
}

fn fit_hints(optional: Vec<Hint>, mandatory: &[Hint; 3], width: u16) -> Vec<Hint> {
    if width == 0 {
        return Vec::new();
    }
    let mut optional = optional;
    loop {
        let parts: Vec<String> = optional
            .iter()
            .chain(mandatory.iter())
            .map(|(key, what)| format!("{key} {what}"))
            .collect();
        let line = format!(" {}", parts.join(" · "));
        if Span::raw(line.as_str()).width() <= usize::from(width) || optional.is_empty() {
            return optional.iter().chain(mandatory.iter()).copied().collect();
        }
        optional.pop();
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ratatui::text::Span;

    use crate::storage::{ChatSummary, Message, MessageAttachment, MessageStatus, Role};

    use super::super::super::app::{App, images::PendingImage};
    use super::*;

    fn press(app: &mut App, code: KeyCode) {
        app.update(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
    }

    fn with_chats() -> App {
        let mut app = App::test_app();
        app.set_chats_for_test(vec![ChatSummary {
            id: 1,
            title: "Test chat".to_string(),
            provider: "anthropic".to_string(),
            model: "claude-opus-5-5".to_string(),
            pinned: false,
            updated_at: 1,
        }]);
        app
    }

    fn message(thinking: bool, image: bool) -> Message {
        Message {
            id: 1,
            chat_id: 1,
            position: 0,
            role: Role::Assistant,
            content: "hello".to_string(),
            provider: Some("anthropic".to_string()),
            model: Some("claude-opus-5-5".to_string()),
            native: None,
            thinking: thinking.then(|| "reason".to_string()),
            status: MessageStatus::Ok,
            stop_reason: None,
            input_tokens: None,
            cached_tokens: None,
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens: None,
            reasoning_tokens: None,
            cost_usd: None,
            edited: false,
            created_at: 0,
            started_at: None,
            finished_at: None,
            first_token_at: None,
            attachments: if image {
                vec![MessageAttachment {
                    sha256: "abc".to_string(),
                    filename: "a.png".to_string(),
                    ordinal: 0,
                    mime: "image/png".to_string(),
                    ext: "png".to_string(),
                    bytes: 1,
                    width: Some(1),
                    height: Some(1),
                }]
            } else {
                Vec::new()
            },
        }
    }

    fn check_line(app: &App, width: u16, tail: &str) {
        let line = hints(app, width);
        assert!(
            Span::raw(line.as_str()).width() <= usize::from(width),
            "too wide at {width}: `{line}`"
        );
        assert!(line.ends_with(tail), "expected tail `{tail}` in `{line}`");
    }

    #[test]
    fn every_pane_ends_with_the_common_hints_and_fits() {
        let mut states: Vec<(&str, App, &str)> = Vec::new();

        states.push((
            "chat list, no chats",
            App::test_app(),
            " Ctrl+N new chat · Ctrl+P palette · F1 all keys",
        ));

        let list = with_chats();
        states.push((
            "chat list",
            list,
            " Ctrl+N new · Ctrl+P palette · F1 all keys",
        ));

        let mut search = with_chats();
        search.update(Event::Key(KeyEvent::new(
            KeyCode::Char('f'),
            KeyModifiers::CONTROL,
        )));
        states.push((
            "search box",
            search,
            " Ctrl+N new · Ctrl+P palette · F1 all keys",
        ));

        let mut prompt_no_chat = App::test_app();
        press(&mut prompt_no_chat, KeyCode::Tab);
        press(&mut prompt_no_chat, KeyCode::Tab);
        states.push((
            "prompt, no chat",
            prompt_no_chat,
            " Ctrl+N new chat · Ctrl+P palette · F1 all keys",
        ));

        let mut prompt_rows = vec![message(true, true)];
        prompt_rows[0].role = Role::User;
        prompt_rows[0].thinking = None;
        let mut prompt = App::with_conversation(prompt_rows);
        press(&mut prompt, KeyCode::Tab);
        press(&mut prompt, KeyCode::Tab);
        states.push((
            "prompt, chat open",
            prompt,
            " Ctrl+N new · Ctrl+P palette · F1 all keys",
        ));

        let mut conversation = App::with_conversation(Vec::new());
        press(&mut conversation, KeyCode::Tab);
        states.push((
            "conversation",
            conversation,
            " Ctrl+N new · Ctrl+P palette · F1 all keys",
        ));

        let mut selected = App::with_conversation(vec![message(true, true)]);
        press(&mut selected, KeyCode::Tab);
        selected.select_message_for_test(Some(1));
        states.push((
            "selected reply",
            selected,
            " Ctrl+N new · Ctrl+P palette · F1 all keys",
        ));

        let mut chips = App::with_conversation(Vec::new());
        chips.add_pending_image_for_test(PendingImage {
            sha256: "abc".to_string(),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            filename: "a.png".to_string(),
            bytes: 1,
            width: 1,
            height: 1,
        });
        press(&mut chips, KeyCode::Tab);
        press(&mut chips, KeyCode::Tab);
        press(&mut chips, KeyCode::Tab);
        states.push(("chips", chips, " Ctrl+N new · Ctrl+P palette · F1 all keys"));

        for (name, app, tail) in states {
            for width in [120, 80] {
                check_line(&app, width, tail);
            }
            let line = hints(&app, 120);
            assert!(!line.contains("  "), "{name} at 120: `{line}`");
        }
    }

    #[test]
    fn state_specific_hints_are_shown() {
        let list = with_chats();
        let line = hints(&list, 120);
        assert!(
            line.contains("Enter open · r rename · p pin · c dup · d delete · x export"),
            "list: `{line}`"
        );

        let mut prompt = App::with_conversation(vec![message(false, false)]);
        press(&mut prompt, KeyCode::Tab);
        press(&mut prompt, KeyCode::Tab);
        let line = hints(&prompt, 120);
        assert!(
            line.starts_with(" Enter send · Shift+Enter newline"),
            "`{line}`"
        );
        assert!(line.contains("↑ select message · Ctrl+O model"), "`{line}`");

        let mut conversation = App::with_conversation(Vec::new());
        press(&mut conversation, KeyCode::Tab);
        let line = hints(&conversation, 120);
        assert!(
            line.contains("↑/↓ select · PgUp/PgDn scroll · Ctrl+L log"),
            "conversation: `{line}`"
        );

        let mut selected = App::with_conversation(vec![message(true, true)]);
        press(&mut selected, KeyCode::Tab);
        selected.select_message_for_test(Some(1));
        let line = hints(&selected, 160);
        assert!(
            line.contains(
                "e edit · r regen · d delete · y copy · l log · t thinking · o image · Esc prompt"
            ),
            "selected: `{line}`"
        );

        let mut chips = App::with_conversation(Vec::new());
        chips.add_pending_image_for_test(PendingImage {
            sha256: "abc".to_string(),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            filename: "a.png".to_string(),
            bytes: 1,
            width: 1,
            height: 1,
        });
        press(&mut chips, KeyCode::Tab);
        press(&mut chips, KeyCode::Tab);
        press(&mut chips, KeyCode::Tab);
        let line = hints(&chips, 120);
        assert!(
            line.contains(
                "←/→ select · Delete remove · Esc focus prompt · Ctrl+A attach · Tab focus"
            ),
            "chips: `{line}`"
        );

        let no_chat = App::test_app();
        let line = hints(&no_chat, 80);
        assert!(line.contains("Ctrl+F search"), "`{line}`");
        let mut prompt_no_chat = App::test_app();
        press(&mut prompt_no_chat, KeyCode::Tab);
        press(&mut prompt_no_chat, KeyCode::Tab);
        let line = hints(&prompt_no_chat, 80);
        assert!(line.contains("Tab focus"), "`{line}`");

        let mut unread = with_chats();
        unread.set_unread_for_test(1);
        let line = hints(&unread, 120);
        assert!(
            line.contains("Enter open · u next unread · r rename"),
            "unread: `{line}`"
        );
    }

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
