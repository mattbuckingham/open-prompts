//! The conversation pane: the open chat's stored messages and streaming reply.
//! Content is Markdown unless raw view is on; error replies are always shown
//! as the provider sent them.

use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Paragraph};

use crate::generation::Generation;
use crate::storage::{Chat, Message, MessageId, MessageStatus, Role};

use super::super::action::Action;
use super::super::app::images::format_bytes;
use super::super::app::keys::SIDEBAR_KEYS;
use super::super::app::{
    App, CodeLabelLine, Conversation, Focus, LineColumn, MessageSpan, TextSelection,
};
use super::super::keymap;
use super::super::markdown::{self, Continuation, Rendered, Wrapped};
use super::super::screens::key_label;
use super::super::theme::Theme;
use super::selection;
use super::{focus_block, format_cost, format_tokens};

/// Every display line, with the metadata clicks and copy selection need.
struct BuiltConversation {
    lines: Vec<Line<'static>>,
    spans: Vec<MessageSpan>,
    thinking_starts: Vec<(MessageId, usize)>,
    continuations: Vec<Continuation>,
    code_labels: Vec<CodeLabelLine>,
}

impl BuiltConversation {
    fn new() -> BuiltConversation {
        BuiltConversation {
            lines: Vec::new(),
            spans: Vec::new(),
            thinking_starts: Vec::new(),
            continuations: Vec::new(),
            code_labels: Vec::new(),
        }
    }

    fn push(&mut self, line: Line<'static>) {
        self.lines.push(line);
        self.continuations.push(Continuation::None);
    }

    fn extend_wrapped(&mut self, wrapped: Wrapped) {
        self.lines.extend(wrapped.text.lines);
        self.continuations.extend(wrapped.continuations);
    }

    fn extend_rendered(&mut self, message_id: Option<MessageId>, rendered: Rendered) {
        let offset = self.lines.len();
        for label in rendered.code_labels {
            self.code_labels.push(CodeLabelLine {
                line: offset + label.line,
                message_id,
                block: label.block,
            });
        }
        self.lines.extend(rendered.lines);
        self.continuations.extend(rendered.continuations);
    }
}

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

    let built = conversation_lines(app, conversation, inner.width);
    let max_back = max_scroll_back(built.lines.len(), inner.height);
    app.set_max_scroll_back(max_back);
    let offset = usize::from(max_back.saturating_sub(app.scroll_back()));
    let visible = usize::from(inner.height);

    if app.mouse_enabled() && inner.width >= 4 {
        for label in &built.code_labels {
            let Some(message_id) = label.message_id else {
                continue;
            };
            if label.line < offset || label.line >= offset.saturating_add(visible) {
                continue;
            }
            let row = u16::try_from(label.line - offset).unwrap_or(u16::MAX);
            app.record_copy_rect(
                Rect {
                    x: inner.x + inner.width - 4,
                    y: inner.y + row,
                    width: 4,
                    height: 1,
                },
                message_id,
                label.block,
            );
        }
    }

    let BuiltConversation {
        mut lines,
        spans,
        thinking_starts,
        continuations,
        code_labels,
    } = built;
    if let Some(selection) = app.text_selection() {
        selection::apply_highlight(&mut lines, selection, offset, inner.height, inner.width);
    }
    app.set_message_spans(spans, thinking_starts, inner.height);
    app.set_conversation_meta(continuations, code_labels);
    let paragraph = Paragraph::new(Text::from(lines)).block(block);
    let offset = u16::try_from(offset).unwrap_or(u16::MAX);

    frame.render_widget(paragraph.scroll((offset, 0)), area);
}

/// The cell under `point` in the conversation layout after the click's own
/// state changes, such as selecting the message and adding its marker.
pub(crate) fn cell_at(app: &App, inner: Rect, point: Position) -> Option<LineColumn> {
    let conversation = app.conversation()?;
    if !inner.contains(point) {
        return None;
    }
    let built = conversation_lines(app, conversation, inner.width);
    let max_back = max_scroll_back(built.lines.len(), inner.height);
    let offset = usize::from(max_back.saturating_sub(app.scroll_back()));
    let line = if built.lines.is_empty() {
        0
    } else {
        (offset + usize::from(point.y.saturating_sub(inner.y))).min(built.lines.len() - 1)
    };
    let column = point
        .x
        .saturating_sub(inner.x)
        .min(inner.width.saturating_sub(1));
    Some(LineColumn { line, column })
}

/// The text of the current drag selection at `width` (the inner width).
pub(crate) fn selected_text(app: &App, width: u16) -> Option<String> {
    let selection: TextSelection = app.text_selection()?;
    let conversation = app.conversation()?;
    let built = conversation_lines(app, conversation, width);
    Some(selection::extract_selection(
        &built.lines,
        &built.continuations,
        &built.code_labels,
        selection,
    ))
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

/// Build every display line for the conversation, with each message's span and
/// each thinking summary's line so a click can land on them.
fn conversation_lines(app: &App, conversation: &Conversation, width: u16) -> BuiltConversation {
    let mut built = BuiltConversation::new();
    for message in &conversation.messages {
        let start = built.lines.len();
        if message
            .thinking
            .as_deref()
            .is_some_and(|thinking| !thinking.trim().is_empty())
        {
            built.thinking_starts.push((message.id, start + 1));
        }
        let selected = app.selected_message_id() == Some(message.id);
        let content_width = if selected {
            width.saturating_sub(2)
        } else {
            width
        };
        append_message(app, message, content_width, &mut built);
        if selected {
            let style = app.theme().warning().add_modifier(Modifier::BOLD);
            for line in &mut built.lines[start..] {
                line.spans.insert(0, Span::styled("▌ ", style));
            }
        }
        built.spans.push(MessageSpan {
            id: message.id,
            start,
            end: built.lines.len(),
        });
        built.push(Line::raw(""));
    }
    if let Some(generation) = app.live_reply(conversation.chat.id) {
        append_live(app, &conversation.chat, generation, width, &mut built);
    }
    while built.lines.last().is_some_and(|line| line.width() == 0) {
        built.lines.pop();
        built.continuations.pop();
    }
    built
}

fn append_wrapped_lines(built: &mut BuiltConversation, lines: Vec<Line<'static>>, width: u16) {
    built.extend_wrapped(markdown::wrap_marked(Text::from(lines), width));
}

fn append_message(app: &App, message: &Message, width: u16, built: &mut BuiltConversation) {
    let theme = app.theme();
    built.push(role_line(message, theme));

    if let Some(thinking) = &message.thinking
        && !thinking.trim().is_empty()
    {
        append_thinking(
            thinking,
            app.raw_view() || app.thinking_expanded(message.id),
            theme,
            width,
            built,
        );
    }

    if message.status == MessageStatus::Error {
        let lines = message
            .content
            .trim_end_matches('\n')
            .split('\n')
            .map(|raw| Line::styled(raw.to_string(), theme.error()))
            .collect();
        append_wrapped_lines(built, lines, width);
    } else if app.raw_view() {
        let lines = message
            .content
            .trim_end_matches('\n')
            .split('\n')
            .map(|raw| Line::raw(raw.to_string()))
            .collect();
        append_wrapped_lines(built, lines, width);
    } else {
        built.extend_rendered(Some(message.id), markdown_lines(app, message, width));
    }

    for attachment in &message.attachments {
        built.push(attachment_line(
            &attachment.filename,
            attachment.width,
            attachment.height,
            attachment.bytes,
            theme,
        ));
    }

    if let Some(status) = status_line(message, theme) {
        built.push(status);
    }
}

fn append_live(
    app: &App,
    chat: &Chat,
    generation: &Generation,
    width: u16,
    built: &mut BuiltConversation,
) {
    let theme = app.theme();
    built.push(live_role_line(chat, theme));

    if !generation.thinking.trim().is_empty() {
        append_thinking(&generation.thinking, app.raw_view(), theme, width, built);
    }

    if generation.text.is_empty() {
        built.push(Line::styled("…", theme.muted()));
    } else if app.raw_view() {
        let lines = generation
            .text
            .trim_end_matches('\n')
            .split('\n')
            .map(|raw| Line::raw(raw.to_string()))
            .collect();
        append_wrapped_lines(built, lines, width);
    } else {
        built.extend_rendered(None, markdown::render(&generation.text, width, theme));
    }

    built.push(Line::styled(
        "streaming — Esc stops",
        theme.muted().add_modifier(Modifier::ITALIC),
    ));
}

fn live_role_line(chat: &Chat, theme: Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled("Assistant", theme.success().add_modifier(Modifier::BOLD)),
        Span::styled(
            format!(" · {}:{}", chat.provider, chat.model),
            theme.muted(),
        ),
    ])
}

fn markdown_lines(app: &App, message: &Message, width: u16) -> Rendered {
    if let Some(cached) = app.cached_markdown(message.id, width) {
        return cached;
    }
    let rendered = markdown::render(&message.content, width, app.theme());
    app.cache_markdown(message.id, width, rendered.clone());
    rendered
}

fn role_line(message: &Message, theme: Theme) -> Line<'static> {
    match message.role {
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
    }
}

fn append_thinking(
    thinking: &str,
    expanded: bool,
    theme: Theme,
    width: u16,
    built: &mut BuiltConversation,
) {
    let line_count = thinking.lines().count().max(1);
    built.push(Line::styled(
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
    let lines = thinking
        .trim_end_matches('\n')
        .split('\n')
        .map(|raw| Line::styled(raw.to_string(), style))
        .collect();
    append_wrapped_lines(built, lines, width);
}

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
    if let Some(input) = message.input_tokens {
        let mut text = format!("{} in", format_tokens(u64::from(input)));
        if let Some(cached) = message.cached_tokens {
            text.push_str(&format!(" ({} cached)", format_tokens(u64::from(cached))));
        }
        parts.push(text);
    }
    if let Some(output) = message.output_tokens {
        let mut text = format!("{} out", format_tokens(u64::from(output)));
        if let Some(reasoning) = message.reasoning_tokens {
            text.push_str(&format!(
                " ({} reasoning)",
                format_tokens(u64::from(reasoning))
            ));
        }
        parts.push(text);
    }
    if let (Some(started), Some(finished)) = (message.started_at, message.finished_at) {
        let elapsed = finished.saturating_sub(started).max(0);
        parts.push(format!("{:.1}s", elapsed as f64 / 1000.0));
        if let (Some(first_token), Some(output)) = (message.first_token_at, message.output_tokens) {
            let span = finished.saturating_sub(first_token).max(0);
            if span >= 500 {
                let speed = output as f64 / (span as f64 / 1000.0);
                parts.push(format!("{} tok/s", speed.round() as u64));
            }
        }
    }
    if let Some(cost) = message.cost_usd {
        parts.push(format!("${} est.", format_cost(cost)));
    }
    if parts.is_empty() {
        return None;
    }
    Some(Line::styled(parts.join(" · "), style))
}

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
            attachments: Vec::new(),
        }
    }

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
            cached_tokens: None,
            cache_write_tokens: None,
            cache_write_1h_tokens: None,
            output_tokens: Some(34),
            reasoning_tokens: None,
            cost_usd: None,
            edited: false,
            created_at: 0,
            started_at: None,
            finished_at: None,
            first_token_at: None,
            attachments: Vec::new(),
        }
    }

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
        assert!(screen.contains("stop: end_turn · 12 in · 34 out"));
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
    fn the_status_line_shows_cached_reasoning_timing_speed_and_cost() {
        let mut reply = assistant(3, "answer");
        reply.input_tokens = Some(12_345);
        reply.cached_tokens = Some(10_000);
        reply.output_tokens = Some(678);
        reply.reasoning_tokens = Some(512);
        reply.cost_usd = Some(0.0042);
        reply.started_at = Some(1_000);
        reply.finished_at = Some(4_200);
        reply.first_token_at = Some(1_200);
        let app = App::with_conversation(vec![user(1, "hello"), reply]);
        let screen = render(&app, 140, 24);
        assert!(
            screen.contains(
                "stop: end_turn · 12,345 in (10,000 cached) · 678 out (512 reasoning) · 3.2s"
            ),
            "screen:\n{screen}"
        );
        assert!(screen.contains("tok/s"), "screen:\n{screen}");
        assert!(screen.contains("$0.0042 est."), "screen:\n{screen}");
    }

    #[test]
    fn speed_is_left_out_when_the_stream_finished_within_half_a_second() {
        let mut reply = assistant(3, "answer");
        reply.started_at = Some(1_000);
        reply.finished_at = Some(1_300);
        reply.first_token_at = Some(1_000);
        let app = App::with_conversation(vec![user(1, "hello"), reply]);
        let screen = render(&app, 140, 24);
        assert!(screen.contains("0.3s"), "screen:\n{screen}");
        assert!(!screen.contains("tok/s"), "screen:\n{screen}");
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

        let first = conversation_lines(&app, conversation, 40).lines;
        assert_eq!(app.cached_entries(), 2);
        let second = conversation_lines(&app, conversation, 40).lines;
        assert_eq!(app.cached_entries(), 2);
        assert_eq!(first.len(), second.len());

        let other_width = conversation_lines(&app, conversation, 50).lines;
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
