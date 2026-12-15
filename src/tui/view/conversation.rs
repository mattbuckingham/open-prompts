//! The conversation pane.
//!
//! Draws the open chat's stored messages. Message content is Markdown unless
//! raw view is on; error replies are always shown as the provider sent them.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Paragraph};

use crate::generation::Generation;
use crate::storage::{Chat, Message, MessageId, MessageStatus, Role};

use super::super::action::Action;
use super::super::app::images::format_bytes;
use super::super::app::keys::SIDEBAR_KEYS;
use super::super::app::{App, Conversation, Focus, MessageSpan};
use super::super::keymap;
use super::super::markdown;
use super::super::screens::key_label;
use super::super::theme::Theme;
use super::focus_block;

/// Draw the conversation, scrolled to `App::scroll_back` lines from the end.
pub(crate) fn draw(frame: &mut Frame, area: Rect, app: &App) {
    let block = Block::bordered().title(" Conversation ");
    let block = if app.focus() == Focus::Conversation {
        focus_block(block, app.theme())
    } else {
        block
    };
    let inner = block.inner(area);
    let Some(conversation) = app.conversation() else {
        frame.render_widget(block, area);
        draw_empty(frame, inner, app);
        return;
    };

    let (lines, spans, thinking_starts) = conversation_lines(app, conversation, inner.width);
    let max_back = max_scroll_back(lines.len(), inner.height);
    app.set_max_scroll_back(max_back);
    app.set_message_spans(spans, thinking_starts, inner.height);
    let offset = max_back.saturating_sub(app.scroll_back());
    let paragraph = Paragraph::new(Text::from(lines)).block(block);

    frame.render_widget(paragraph.scroll((offset, 0)), area);
}

/// The empty conversation pane, naming the key that starts a chat.
fn draw_empty(frame: &mut Frame, inner: Rect, app: &App) {
    let theme = app.theme();
    let new = keymap::first_label(Action::NewChat);
    let new_label = format!("+ New chat ({new})");
    let mut lines = vec![
        Line::styled("No chat open.", theme.base()),
        Line::styled(new_label.clone(), theme.accent()),
    ];
    if !app.sidebar_visible() {
        let toggle = keymap::first_label(Action::ToggleSidebar);
        lines.push(Line::styled(
            format!("{toggle} shows the chat list"),
            theme.muted(),
        ));
    } else if !app.chats().is_empty() {
        let tab = keymap::first_label(Action::FocusNext);
        let enter = key_label(SIDEBAR_KEYS, "open");
        lines.push(Line::styled(
            format!("or pick one from the chat list ({tab}, then {enter})"),
            theme.muted(),
        ));
    }
    let label_width = u16::try_from(Span::raw(new_label).width())
        .unwrap_or(u16::MAX)
        .min(inner.width);
    if inner.height > 1 && label_width > 0 {
        app.record_new_chat_rect(Rect {
            x: inner.x,
            y: inner.y + 1,
            width: label_width,
            height: 1,
        });
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Every display line, with where each message and each thinking summary sits.
type ConversationLines = (
    Vec<Line<'static>>,
    Vec<MessageSpan>,
    Vec<(MessageId, usize)>,
);

/// Build every display line for the conversation, with each message's span and
/// each thinking summary's line so a click can land on them.
fn conversation_lines(app: &App, conversation: &Conversation, width: u16) -> ConversationLines {
    let mut lines = Vec::new();
    let mut spans = Vec::new();
    let mut thinking_starts = Vec::new();
    for message in &conversation.messages {
        let start = lines.len();
        if message
            .thinking
            .as_deref()
            .is_some_and(|thinking| !thinking.trim().is_empty())
        {
            thinking_starts.push((message.id, start + 1));
        }
        append_message(app, message, width, &mut lines);
        spans.push(MessageSpan {
            id: message.id,
            start,
            end: lines.len(),
        });
        lines.push(Line::raw(""));
    }
    if let Some(generation) = app.live_reply(conversation.chat.id) {
        append_live(app, &conversation.chat, generation, width, &mut lines);
    }
    while lines.last().is_some_and(|line| line.width() == 0) {
        lines.pop();
    }
    (lines, spans, thinking_starts)
}

/// Append one message's role line, thinking, content, images and status.
fn append_message(app: &App, message: &Message, width: u16, lines: &mut Vec<Line<'static>>) {
    let theme = app.theme();
    let selected = app.selected_message_id() == Some(message.id);
    lines.push(role_line(message, selected, theme));

    if let Some(thinking) = &message.thinking
        && !thinking.trim().is_empty()
    {
        append_thinking(
            thinking,
            app.raw_view() || app.thinking_expanded(message.id),
            theme,
            width,
            lines,
        );
    }

    if message.status == MessageStatus::Error {
        for raw in message.content.trim_end_matches('\n').split('\n') {
            for line in markdown::wrap_text(
                Text::from(vec![Line::styled(raw.to_string(), theme.error())]),
                width,
            )
            .lines
            {
                lines.push(line);
            }
        }
    } else if app.raw_view() {
        for raw in message.content.trim_end_matches('\n').split('\n') {
            for line in
                markdown::wrap_text(Text::from(vec![Line::raw(raw.to_string())]), width).lines
            {
                lines.push(line);
            }
        }
    } else {
        lines.extend(markdown_lines(app, message, width));
    }

    for attachment in &message.attachments {
        lines.push(attachment_line(
            &attachment.filename,
            attachment.width,
            attachment.height,
            attachment.bytes,
            theme,
        ));
    }

    if let Some(status) = status_line(message, theme) {
        lines.push(status);
    }
}

/// Append the reply that is still streaming, from its live buffer.
fn append_live(
    app: &App,
    chat: &Chat,
    generation: &Generation,
    width: u16,
    lines: &mut Vec<Line<'static>>,
) {
    let theme = app.theme();
    lines.push(live_role_line(chat, theme));

    if !generation.thinking.trim().is_empty() {
        append_thinking(&generation.thinking, app.raw_view(), theme, width, lines);
    }

    if generation.text.is_empty() {
        lines.push(Line::styled("…", theme.muted()));
    } else if app.raw_view() {
        for raw in generation.text.trim_end_matches('\n').split('\n') {
            for line in
                markdown::wrap_text(Text::from(vec![Line::raw(raw.to_string())]), width).lines
            {
                lines.push(line);
            }
        }
    } else {
        lines.extend(markdown::render(&generation.text, width, theme).lines);
    }

    lines.push(Line::styled(
        "streaming — Esc stops",
        theme.muted().add_modifier(Modifier::ITALIC),
    ));
}

/// The heading for a live reply.
fn live_role_line(chat: &Chat, theme: Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled("Assistant", theme.success().add_modifier(Modifier::BOLD)),
        Span::styled(
            format!(" · {}:{}", chat.provider, chat.model),
            theme.muted(),
        ),
    ])
}

/// Render a message's Markdown, using the cache when the width matches.
fn markdown_lines(app: &App, message: &Message, width: u16) -> Vec<Line<'static>> {
    if let Some(cached) = app.cached_markdown(message.id, width) {
        return cached.lines;
    }
    let rendered = markdown::render(&message.content, width, app.theme());
    let lines = rendered.lines.clone();
    app.cache_markdown(message.id, width, rendered);
    lines
}

/// The "You" or "Assistant · provider:model" heading for a message.
fn role_line(message: &Message, selected: bool, theme: Theme) -> Line<'static> {
    let mut line = match message.role {
        Role::User => Line::from(Span::styled(
            "You",
            theme.accent().add_modifier(Modifier::BOLD),
        )),
        Role::Assistant => {
            let mut spans = vec![Span::styled(
                "Assistant",
                theme.success().add_modifier(Modifier::BOLD),
            )];
            if let Some(model) = &message.model {
                let target = match &message.provider {
                    Some(provider) => format!(" · {provider}:{model}"),
                    None => format!(" · {model}"),
                };
                spans.push(Span::styled(target, theme.muted()));
            }
            if message.edited {
                spans.push(Span::styled(" · edited", theme.muted()));
            }
            Line::from(spans)
        }
    };
    if selected {
        line.spans.insert(
            0,
            Span::styled("▌ ", theme.warning().add_modifier(Modifier::BOLD)),
        );
    }
    line
}

/// The "Thinking" summary above a reply, with the text when expanded.
fn append_thinking(
    thinking: &str,
    expanded: bool,
    theme: Theme,
    width: u16,
    lines: &mut Vec<Line<'static>>,
) {
    let line_count = thinking.lines().count().max(1);
    lines.push(Line::styled(
        format!(
            "Thinking · {line_count} line{} ({})",
            if line_count == 1 { "" } else { "s" },
            if expanded { "expanded" } else { "collapsed" }
        ),
        theme.muted().add_modifier(Modifier::ITALIC),
    ));
    if !expanded {
        return;
    }
    let style = theme.muted().add_modifier(Modifier::ITALIC);
    for raw in thinking.trim_end_matches('\n').split('\n') {
        for line in markdown::wrap_text(
            Text::from(vec![Line::styled(raw.to_string(), style)]),
            width,
        )
        .lines
        {
            lines.push(line);
        }
    }
}

/// The "[image] name · 1024×768 · 340 KB" chip for one attachment.
fn attachment_line(
    filename: &str,
    width: Option<u32>,
    height: Option<u32>,
    bytes: u32,
    theme: Theme,
) -> Line<'static> {
    let dimensions = match (width, height) {
        (Some(width), Some(height)) => format!("{width}×{height}"),
        _ => "size unknown".to_string(),
    };
    Line::styled(
        format!(
            "[image] {filename} · {dimensions} · {}",
            format_bytes(u64::from(bytes))
        ),
        theme.muted(),
    )
}

/// The token and stop-reason line under a reply, when the provider reported one.
fn status_line(message: &Message, theme: Theme) -> Option<Line<'static>> {
    if message.role != Role::Assistant {
        return None;
    }

    let mut parts = Vec::new();
    let mut style = theme.muted();
    match message.status {
        MessageStatus::Ok => {}
        MessageStatus::Stopped => parts.push("stopped".to_string()),
        MessageStatus::Error => {
            parts.push("error".to_string());
            style = theme.error();
        }
    }
    if let Some(reason) = &message.stop_reason {
        parts.push(format!("stop: {reason}"));
    }
    match (message.input_tokens, message.output_tokens) {
        (Some(input), Some(output)) => {
            parts.push(format!("{input} in / {output} out"));
        }
        (Some(input), None) => parts.push(format!("{input} in")),
        (None, Some(output)) => parts.push(format!("{output} out")),
        (None, None) => {}
    }
    if parts.is_empty() {
        return None;
    }
    Some(Line::styled(parts.join(" · "), style))
}

/// The furthest a pane `height` lines tall can scroll back in `total` lines.
fn max_scroll_back(total: usize, height: u16) -> u16 {
    let offset = total.saturating_sub(usize::from(height));
    u16::try_from(offset).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use crate::storage::{MessageAttachment, MessageId};

    use super::*;
    use crate::tui::app::App;

    /// A stored user message.
    fn user(id: MessageId, content: &str) -> Message {
        Message {
            id,
            chat_id: 1,
            position: id,
            role: Role::User,
            content: content.to_string(),
            provider: None,
            model: None,
            native: None,
            thinking: None,
            status: MessageStatus::Ok,
            stop_reason: None,
            input_tokens: None,
            output_tokens: None,
            edited: false,
            created_at: 0,
            attachments: Vec::new(),
        }
    }

    /// A stored assistant message with a target and usage.
    fn assistant(id: MessageId, content: &str) -> Message {
        Message {
            id,
            chat_id: 1,
            position: id,
            role: Role::Assistant,
            content: content.to_string(),
            provider: Some("anthropic".to_string()),
            model: Some("claude-opus-5-5".to_string()),
            native: None,
            thinking: None,
            status: MessageStatus::Ok,
            stop_reason: Some("end_turn".to_string()),
            input_tokens: Some(12),
            output_tokens: Some(34),
            edited: false,
            created_at: 0,
            attachments: Vec::new(),
        }
    }

    /// Render the pane and return the terminal's text view.
    fn render(app: &App, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"));
        terminal
            .draw(|frame| draw(frame, frame.area(), app))
            .unwrap_or_else(|error| panic!("failed to draw the conversation: {error}"));
        terminal.backend().to_string()
    }

    fn sample_app() -> App {
        let mut answer = assistant(
            3,
            "# Answers\n\nRust is *fast* and **safe**.\n\n- no garbage collector\n- no data races",
        );
        answer.thinking = Some("Weigh the trade-offs.\nCheck the borrow checker.".to_string());
        App::with_conversation(vec![user(1, "What is **Rust**?"), answer])
    }

    #[test]
    fn renders_roles_markdown_thinking_and_usage() {
        let app = sample_app();
        let screen = render(&app, 80, 24);
        assert!(screen.contains("You"));
        assert!(screen.contains("What is Rust?"), "screen:\n{screen}");
        assert!(screen.contains("Assistant · anthropic:claude-opus-5-5"));
        assert!(screen.contains("Thinking · 2 lines (collapsed)"));
        assert!(screen.contains("• no garbage collector"));
        assert!(screen.contains("stop: end_turn · 12 in / 34 out"));
        assert!(!screen.contains("**safe**"), "markdown should be rendered");
    }

    #[test]
    fn ctrl_r_shows_the_stored_markdown() {
        let mut app = sample_app();
        app.update(ratatui::crossterm::event::Event::Key(
            ratatui::crossterm::event::KeyEvent::new(
                ratatui::crossterm::event::KeyCode::Char('r'),
                ratatui::crossterm::event::KeyModifiers::CONTROL,
            ),
        ));
        let screen = render(&app, 80, 24);
        assert!(screen.contains("**safe**"), "screen:\n{screen}");
        assert!(screen.contains("# Answers"), "screen:\n{screen}");
        assert!(screen.contains("- no data races"), "screen:\n{screen}");
    }

    #[test]
    fn error_replies_show_the_provider_text_in_red() {
        let mut reply = assistant(3, "HTTP 400: {\"error\":\"bad request\"}\nTry again.");
        reply.status = MessageStatus::Error;
        reply.stop_reason = None;
        reply.input_tokens = None;
        reply.output_tokens = None;
        let app = App::with_conversation(vec![user(1, "hello"), reply]);
        let screen = render(&app, 80, 24);
        assert!(screen.contains("HTTP 400: {\"error\":\"bad request\"}"));
        assert!(screen.contains("Try again."));
        assert!(screen.contains("error"));
    }

    #[test]
    fn image_attachments_render_as_chips() {
        let mut message = user(1, "look");
        message.attachments.push(MessageAttachment {
            sha256: "abc".to_string(),
            filename: "photo.png".to_string(),
            ordinal: 0,
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            bytes: 340 * 1024,
            width: Some(1024),
            height: Some(768),
        });
        let app = App::with_conversation(vec![message]);
        let screen = render(&app, 80, 24);
        assert!(screen.contains("[image] photo.png · 1024×768 · 348 KB"));
    }

    #[test]
    fn the_conversation_follows_the_bottom_and_scrolls_back() {
        let messages = (0..30)
            .map(|index| user(index, &format!("message {index}")))
            .collect::<Vec<_>>();
        let mut app = App::with_conversation(messages);

        // Scrolling keys belong to the conversation pane.
        app.update(ratatui::crossterm::event::Event::Key(
            ratatui::crossterm::event::KeyEvent::new(
                ratatui::crossterm::event::KeyCode::Tab,
                ratatui::crossterm::event::KeyModifiers::NONE,
            ),
        ));

        let bottom = render(&app, 60, 12);
        assert!(bottom.contains("message 29"));
        assert!(!bottom.contains("message 0"));

        app.update(ratatui::crossterm::event::Event::Key(
            ratatui::crossterm::event::KeyEvent::new(
                ratatui::crossterm::event::KeyCode::Home,
                ratatui::crossterm::event::KeyModifiers::NONE,
            ),
        ));
        let top = render(&app, 60, 12);
        assert!(top.contains("message 0"), "screen:\n{top}");
        assert!(!top.contains("message 29"));
    }

    #[test]
    fn renderings_are_cached_by_message_and_width() {
        let app = sample_app();
        let conversation = app
            .conversation()
            .unwrap_or_else(|| panic!("the sample app should have a conversation"));
        assert_eq!(app.cached_entries(), 0);

        let first = conversation_lines(&app, conversation, 40).0;
        assert_eq!(app.cached_entries(), 2);
        let second = conversation_lines(&app, conversation, 40).0;
        assert_eq!(app.cached_entries(), 2);
        assert_eq!(first.len(), second.len());

        let other_width = conversation_lines(&app, conversation, 50).0;
        assert_eq!(app.cached_entries(), 4);
        assert!(other_width.len() <= first.len());
    }

    #[test]
    fn the_selected_message_gets_a_marker() {
        let mut app = sample_app();
        let first = app
            .conversation()
            .unwrap_or_else(|| panic!("the sample app should have a conversation"))
            .messages[0]
            .id;
        app.select_message_for_test(Some(first));
        let screen = render(&app, 80, 24);
        assert!(screen.contains("▌ You"), "screen:\n{screen}");
        assert!(!screen.contains("▌ Assistant"), "screen:\n{screen}");
    }

    #[test]
    fn max_scroll_back_stops_at_the_start() {
        assert_eq!(max_scroll_back(100, 10), 90);
        assert_eq!(max_scroll_back(5, 10), 0);
    }

    #[test]
    fn conversation_snapshot_at_120x40() {
        insta::assert_snapshot!("conversation_120x40", render(&sample_app(), 120, 40));
    }

    #[test]
    fn conversation_snapshot_at_80x24() {
        let mut app = sample_app();
        app.update(ratatui::crossterm::event::Event::Key(
            ratatui::crossterm::event::KeyEvent::new(
                ratatui::crossterm::event::KeyCode::Char('r'),
                ratatui::crossterm::event::KeyModifiers::CONTROL,
            ),
        ));
        insta::assert_snapshot!("conversation_raw_80x24", render(&app, 80, 24));
    }
}
