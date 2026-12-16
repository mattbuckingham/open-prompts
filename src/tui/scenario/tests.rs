//! Scenarios for flows that work today, so later fixes cannot break them.

use crate::config::ProviderType;
use crate::storage::MessageStatus;
use crate::tui::app::{Focus, Screen};
use crate::tui::effects::Effect;

use super::Scenario;

const ANTHROPIC_TEXT: &str = include_str!("../../../tests/fixtures/sse/anthropic_text.txt");
const ANTHROPIC_THINKING: &str = include_str!("../../../tests/fixtures/sse/anthropic_thinking.txt");

fn conversation_messages(scenario: &Scenario) -> &[crate::storage::Message] {
    match scenario.app().conversation() {
        Some(conversation) => &conversation.messages,
        None => panic!("no chat is open"),
    }
}

fn open_chat_id(scenario: &Scenario) -> crate::storage::ChatId {
    match scenario.app().conversation() {
        Some(conversation) => conversation.chat.id,
        None => panic!("no chat is open"),
    }
}

fn open_chat(scenario: &Scenario) -> &crate::storage::Chat {
    match scenario.app().conversation() {
        Some(conversation) => &conversation.chat,
        None => panic!("no chat is open"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sending_a_prompt_streams_the_reply_and_the_request_has_the_prompt() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_TEXT)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("hello from the scenario");
    scenario.keys("enter");
    scenario.wait_idle().await;

    let requests = scenario.requests().await;
    assert_eq!(requests.len(), 1, "the send must not be retried");
    let body = String::from_utf8_lossy(&requests[0].body);
    assert!(body.contains("hello from the scenario"), "body:\n{body}");

    let messages = conversation_messages(&scenario);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].content, "Hello, world");
    assert_eq!(messages[1].status, MessageStatus::Ok);

    insta::assert_snapshot!("send_streams_a_reply", scenario.screen());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn esc_keeps_the_partial_reply_and_marks_it_stopped() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.mock_slow_stream(ProviderType::Anthropic, ANTHROPIC_TEXT);
    let chat_id = scenario.chat_id(0);

    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario
        .wait_until(|app| {
            app.live_reply(chat_id)
                .is_some_and(|generation| generation.text == "Hello")
        })
        .await;

    scenario.keys("esc");
    scenario.wait_idle().await;

    let messages = conversation_messages(&scenario);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].content, "Hello");
    assert_eq!(messages[1].status, MessageStatus::Stopped);

    insta::assert_snapshot!("esc_keeps_the_partial_reply", scenario.screen());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_http_error_shows_the_provider_body_and_is_not_retried() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_error(400, "{\"error\":{\"message\":\"provider says no\"}}")
        .await;

    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario.wait_idle().await;

    let messages = conversation_messages(&scenario);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].status, MessageStatus::Error);
    let screen = scenario.screen();
    assert!(screen.contains("HTTP 400"), "screen:\n{screen}");
    assert!(screen.contains("provider says no"), "screen:\n{screen}");
    assert_eq!(scenario.requests().await.len(), 1);

    insta::assert_snapshot!("http_error_is_shown_inline", screen);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_chats_stream_at_once_and_switching_keeps_them() {
    let mut scenario = Scenario::with_chats(&[
        ("First chat", "anthropic", "claude-opus-5-5"),
        ("Second chat", "anthropic", "claude-opus-5-5"),
    ])
    .await;
    scenario.mock_slow_stream(ProviderType::Anthropic, ANTHROPIC_TEXT);

    scenario.keys("enter tab");
    let first = open_chat_id(&scenario);
    scenario.type_text("from the first chat");
    scenario.keys("enter");
    scenario
        .wait_until(|app| {
            app.live_reply(first)
                .is_some_and(|generation| generation.text == "Hello")
        })
        .await;

    scenario.keys("tab down enter tab");
    let second = open_chat_id(&scenario);
    assert_ne!(first, second);
    scenario.type_text("from the second chat");
    scenario.keys("enter");
    scenario
        .wait_until(|app| {
            app.live_reply(second)
                .is_some_and(|generation| generation.text == "Hello")
        })
        .await;

    scenario.wait_idle().await;

    scenario.app_mut().open_chat(first);
    let messages = conversation_messages(&scenario);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].content, "Hello, world");

    scenario.app_mut().open_chat(second);
    let messages = conversation_messages(&scenario);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].content, "Hello, world");

    insta::assert_snapshot!("two_chats_when_idle", scenario.screen());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn editing_a_user_message_confirms_the_deletion_count() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_TEXT)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("original message");
    scenario.keys("enter");
    scenario.wait_idle().await;

    scenario.keys("tab tab down e");
    scenario.type_text(" and a change");
    scenario.keys("enter");

    let confirm = scenario.screen();
    assert!(
        confirm.contains("delete 1 later message"),
        "screen:\n{confirm}"
    );
    insta::assert_snapshot!("edit_confirmation", confirm);

    scenario.keys("enter");
    scenario.wait_idle().await;

    let messages = conversation_messages(&scenario);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].content, "original message and a change");
    assert_eq!(messages[1].content, "Hello, world");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_preview_then_ctrl_s_sends_the_body_it_shows() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_TEXT)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("preview this prompt");
    scenario.keys("f5");

    let preview = scenario.screen();
    assert!(preview.contains("Request preview"), "screen:\n{preview}");
    assert!(
        preview.contains("preview this prompt"),
        "screen:\n{preview}"
    );
    insta::assert_snapshot!("request_preview", preview);

    scenario.keys("ctrl+s");
    scenario.wait_idle().await;

    let messages = conversation_messages(&scenario);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].content, "Hello, world");
    let requests = scenario.requests().await;
    assert_eq!(requests.len(), 1);
    let body = String::from_utf8_lossy(&requests[0].body);
    assert!(body.contains("preview this prompt"), "body:\n{body}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_harness_reports_the_row_style_and_status_lines() {
    let mut scenario = Scenario::with_size(80, 24).await;
    scenario.keys("f4");

    assert_eq!(scenario.recorded_effects(), &[Effect::EditPrompt]);
    let screen = scenario.screen();
    assert!(screen.contains("cursor: hidden"), "screen:\n{screen}");
    assert!(screen.contains("focus: Sidebar"), "screen:\n{screen}");
    assert!(screen.contains("status: none"), "screen:\n{screen}");
    assert!(scenario.row(0).contains("open-prompts"));
    assert_eq!(
        scenario.cell_style(0, 0).bg,
        scenario.app().theme().base().bg
    );
}

async fn conversation_scenario() -> Scenario {
    let mut scenario =
        Scenario::with_chats(&[("Overlay chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_TEXT)
        .await;
    scenario.keys("enter tab");
    scenario.type_text("behind the popup");
    scenario.keys("enter");
    scenario.wait_idle().await;
    scenario
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn overlays_blank_the_panes_behind_them() {
    let cases = [
        ("overlay_help", "f1", "f1"),
        ("overlay_palette", "ctrl+p", "esc"),
        ("overlay_picker", "ctrl+n", "esc"),
        ("overlay_params", "ctrl+t", "esc"),
        ("overlay_preview", "f5", "esc"),
        ("overlay_attach", "ctrl+a", "esc"),
    ];
    for (name, open, close) in cases {
        let mut scenario = conversation_scenario().await;
        scenario.type_text("preview me");
        scenario.keys(open);
        insta::assert_snapshot!(name, scenario.screen());
        scenario.keys(close);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_prompt_file_and_delete_dialogs_blank_the_conversation() {
    let cases = [
        ("overlay_text_input", "choose system prompt"),
        ("overlay_confirm", "delete chat"),
    ];
    for (name, filter) in cases {
        let mut scenario = conversation_scenario().await;
        scenario.keys("ctrl+p");
        scenario.type_text(filter);
        scenario.keys("enter");
        insta::assert_snapshot!(name, scenario.screen());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_exchange_log_list_and_detail_blank_the_conversation() {
    let mut scenario = conversation_scenario().await;

    scenario.keys("ctrl+l");
    let list = scenario.screen();
    assert!(list.contains("Exchange log"), "screen:\n{list}");
    assert!(!list.contains("behind the popup"), "screen:\n{list}");

    scenario.keys("enter");
    let detail = scenario.screen();
    assert!(!detail.contains("behind the popup"), "screen:\n{detail}");
    assert_ne!(list, detail);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_three_line_prompt_shows_three_lines() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter tab");
    scenario.type_text("first line");
    scenario.keys("shift+enter");
    scenario.type_text("second line");
    scenario.keys("shift+enter");
    scenario.type_text("third line");

    let screen = scenario.screen();
    for line in ["first line", "second line", "third line"] {
        assert!(screen.contains(line), "screen:\n{screen}");
    }
    insta::assert_snapshot!("three_line_prompt", screen);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_title_still_shows_the_streaming_mark() {
    let title = "A very long chat title that overflows the sidebar";
    let mut scenario = Scenario::with_chats(&[(title, "anthropic", "claude-opus-5-5")]).await;
    scenario.mock_slow_stream(ProviderType::Anthropic, ANTHROPIC_TEXT);
    let chat_id = scenario.chat_id(0);

    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario.wait_until(|app| app.is_streaming(chat_id)).await;

    let screen = scenario.screen();
    let row = screen
        .lines()
        .find(|line| line.contains('│') && line.contains("A very long"))
        .unwrap_or_else(|| panic!("the title row is missing; screen:\n{screen}"));
    assert!(row.contains('~'), "row:\n{row}");
    insta::assert_snapshot!("long_title_streaming", screen);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_focused_pane_draws_an_accent_border() {
    use ratatui::style::Modifier;

    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let accent = scenario.app().theme().accent().fg;

    // The sidebar starts focused: its left border and bold title.
    assert_eq!(scenario.app().focus(), Focus::Sidebar);
    assert_eq!(scenario.cell_style(0, 1).fg, accent);
    assert!(
        scenario
            .cell_style(2, 1)
            .add_modifier
            .contains(Modifier::BOLD)
    );

    scenario.keys("tab");
    assert_eq!(scenario.app().focus(), Focus::Conversation);
    assert_eq!(scenario.cell_style(26, 1).fg, accent);
    assert_ne!(scenario.cell_style(0, 1).fg, accent);

    scenario.keys("tab");
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    assert_eq!(scenario.cell_style(0, 36).fg, accent);
    assert_ne!(scenario.cell_style(26, 1).fg, accent);
    insta::assert_snapshot!("focus_on_the_prompt", scenario.screen());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_status_disappears_on_the_next_key_press() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;

    scenario.keys("enter");
    scenario.keys("ctrl+up");
    assert!(
        scenario
            .screen()
            .contains("status: This chat has no messages"),
        "screen:\n{}",
        scenario.screen()
    );

    scenario.keys("tab");
    assert!(
        scenario.screen().contains("status: none"),
        "screen:\n{}",
        scenario.screen()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn esc_from_the_conversation_focuses_the_prompt() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;

    scenario.keys("enter");
    assert_eq!(scenario.app().focus(), Focus::Conversation);

    scenario.keys("esc");
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    insta::assert_snapshot!("esc_focuses_the_prompt", scenario.screen());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn esc_stops_a_stream_before_it_focuses_the_prompt() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.mock_slow_stream(ProviderType::Anthropic, ANTHROPIC_TEXT);
    let chat_id = scenario.chat_id(0);

    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario.wait_until(|app| app.is_streaming(chat_id)).await;

    scenario.keys("tab tab");
    assert_eq!(scenario.app().focus(), Focus::Conversation);
    scenario.keys("esc");
    scenario.wait_idle().await;
    assert_eq!(scenario.app().focus(), Focus::Conversation);
    assert_eq!(
        conversation_messages(&scenario)[1].status,
        MessageStatus::Stopped
    );

    scenario.keys("esc");
    assert_eq!(scenario.app().focus(), Focus::Prompt);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ctrl_n_then_a_target_leaves_focus_on_the_prompt() {
    let mut scenario = Scenario::with_size(120, 40).await;

    scenario.keys("ctrl+n");
    assert!(matches!(scenario.app().screen(), Some(Screen::Picker(_))));

    scenario.keys("enter");
    assert!(scenario.app().screen().is_none());
    assert!(scenario.app().conversation().is_some());
    assert_eq!(scenario.app().focus(), Focus::Prompt);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selecting_the_first_message_of_a_long_chat_scrolls_it_into_view() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    let contents = (0..30)
        .map(|index| format!("message {index}"))
        .collect::<Vec<_>>();
    let contents = contents.iter().map(String::as_str).collect::<Vec<_>>();
    scenario
        .app_mut()
        .seed_messages_for_test(chat_id, &contents);

    for _ in 0..30 {
        scenario.keys("ctrl+up");
    }

    let screen = scenario.screen();
    assert!(screen.contains("▌ You"), "screen:\n{screen}");
    assert!(screen.contains("message 0"), "screen:\n{screen}");
    insta::assert_snapshot!("selection_scrolls_into_view", screen);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn duplicating_a_chat_leaves_focus_on_the_prompt() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;

    scenario.keys("c");
    scenario.keys("enter");

    assert_eq!(scenario.app().chats().len(), 2);
    assert!(scenario.app().conversation().is_some());
    assert_eq!(scenario.app().focus(), Focus::Prompt);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_message_titles_a_new_chat() {
    let mut scenario = Scenario::with_chats(&[("New chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_TEXT)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("A first prompt that names the chat");
    scenario.keys("enter");
    scenario.wait_idle().await;

    let chat = open_chat(&scenario);
    assert_eq!(chat.title, "A first prompt that names the chat");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_renamed_chat_keeps_its_title() {
    let mut scenario = Scenario::with_chats(&[("My chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_TEXT)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("a message that must not rename it");
    scenario.keys("enter");
    scenario.wait_idle().await;

    let chat = open_chat(&scenario);
    assert_eq!(chat.title, "My chat");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn t_expands_and_collapses_the_selected_thinking() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_THINKING)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("think first");
    scenario.keys("enter");
    scenario.wait_idle().await;

    scenario.keys("tab tab up t");
    let expanded = scenario.screen();
    assert!(
        expanded.contains("Thinking · 1 line (expanded)"),
        "screen:\n{expanded}"
    );
    assert!(expanded.contains("Let me think."), "screen:\n{expanded}");
    insta::assert_snapshot!("thinking_expanded", expanded);

    scenario.keys("t");
    let collapsed = scenario.screen();
    assert!(
        collapsed.contains("Thinking · 1 line (collapsed)"),
        "screen:\n{collapsed}"
    );
    assert!(!collapsed.contains("Let me think."), "screen:\n{collapsed}");
}

fn switch_target(scenario: &mut Scenario, target: &str) {
    scenario.keys("ctrl+o");
    scenario.type_text(target);
    scenario.keys("enter");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacing_params_after_a_provider_switch_uses_the_new_defaults() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter");

    switch_target(&mut scenario, "openai:gpt-6.2-sol");
    assert!(
        matches!(scenario.app().screen(), Some(Screen::Confirm(_))),
        "the params warning did not open"
    );
    let dialog = scenario.screen();
    assert!(dialog.contains("Current params"), "screen:\n{dialog}");
    assert!(dialog.contains("New defaults"), "screen:\n{dialog}");
    assert!(dialog.contains("k keep params"), "screen:\n{dialog}");
    assert!(
        dialog.contains("r replace with defaults"),
        "screen:\n{dialog}"
    );

    scenario.keys("r");
    let chat = open_chat(&scenario);
    assert_eq!(chat.provider, "openai");
    assert_eq!(chat.model, "gpt-6.2-sol");
    let defaults = scenario.app().config().providers["openai"]
        .default_params
        .clone();
    assert_eq!(chat.params, defaults);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keeping_params_after_a_provider_switch_leaves_them_alone() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter");

    switch_target(&mut scenario, "openai:gpt-6.2-sol");
    scenario.keys("k");

    let chat = open_chat(&scenario);
    assert_eq!(chat.provider, "openai");
    assert!(chat.params.is_empty(), "params: {:?}", chat.params);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn esc_after_the_params_warning_keeps_the_old_target() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter");

    switch_target(&mut scenario, "openai:gpt-6.2-sol");
    scenario.keys("esc");

    assert!(scenario.app().screen().is_none());
    let chat = open_chat(&scenario);
    assert_eq!(chat.provider, "anthropic");
    assert_eq!(chat.model, "claude-opus-5-5");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_model_only_switch_opens_no_dialog() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter");

    switch_target(&mut scenario, "anthropic:claude-sonnet-5-5");

    assert!(scenario.app().screen().is_none());
    let chat = open_chat(&scenario);
    assert_eq!(chat.provider, "anthropic");
    assert_eq!(chat.model, "claude-sonnet-5-5");
}

fn chip(filename: &str) -> crate::tui::app::images::PendingImage {
    crate::tui::app::images::PendingImage {
        sha256: "0".repeat(64),
        mime: "image/png".to_string(),
        ext: "png".to_string(),
        filename: filename.to_string(),
        bytes: 68,
        width: 1,
        height: 1,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_a_pane_moves_the_focus_and_its_border() {
    let mut scenario = Scenario::with_chats(&[
        ("First chat", "anthropic", "claude-opus-5-5"),
        ("Second chat", "anthropic", "claude-opus-5-5"),
    ])
    .await;
    let accent = scenario.app().theme().accent().fg;

    scenario.click(40, 5);
    assert_eq!(scenario.app().focus(), Focus::Conversation);
    assert_eq!(scenario.cell_style(26, 1).fg, accent);

    scenario.click_text("No chat open: press Ctrl+N");
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    assert_eq!(scenario.cell_style(0, 36).fg, accent);

    scenario
        .app_mut()
        .add_pending_image_for_test(chip("tiny.png"));
    scenario.redraw();
    scenario.click_text("tiny.png");
    assert_eq!(scenario.app().focus(), Focus::Attachments);

    scenario.click_text("Second chat");
    let title = open_chat(&scenario).title.clone();
    assert_eq!(title, "Second chat");
    assert_eq!(scenario.app().focus(), Focus::Conversation);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_the_second_chat_opens_it_and_the_search_line_searches() {
    let mut scenario = Scenario::with_chats(&[
        ("First chat", "anthropic", "claude-opus-5-5"),
        ("Second chat", "anthropic", "claude-opus-5-5"),
    ])
    .await;

    scenario.click_text("Second chat");
    assert_eq!(open_chat(&scenario).title, "Second chat");
    assert_eq!(scenario.app().focus(), Focus::Conversation);

    scenario.click_text("search…");
    assert_eq!(scenario.app().focus(), Focus::Sidebar);
    assert!(scenario.app().search_focused());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_a_message_selects_it_for_the_message_keys() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    scenario
        .app_mut()
        .seed_messages_for_test(chat_id, &["first message", "second message"]);
    scenario.redraw();

    scenario.click_text("second message");
    let second = conversation_messages(&scenario)
        .iter()
        .find(|message| message.content == "second message")
        .map(|message| message.id);
    assert_eq!(scenario.app().selected_message_id(), second);

    scenario.keys("e");
    assert_eq!(
        scenario.app().editing_role(),
        Some(crate::storage::Role::User)
    );
    assert_eq!(scenario.app().prompt_text(), "second message");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_a_thinking_line_expands_and_collapses_it() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_THINKING)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("think first");
    scenario.keys("enter");
    scenario.wait_idle().await;

    scenario.click_text("Thinking · 1 line (collapsed)");
    let expanded = scenario.screen();
    assert!(
        expanded.contains("Thinking · 1 line (expanded)"),
        "screen:\n{expanded}"
    );
    assert!(expanded.contains("Let me think."), "screen:\n{expanded}");

    scenario.click_text("Thinking · 1 line (expanded)");
    let collapsed = scenario.screen();
    assert!(
        collapsed.contains("Thinking · 1 line (collapsed)"),
        "screen:\n{collapsed}"
    );
    assert!(!collapsed.contains("Let me think."), "screen:\n{collapsed}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_in_the_prompt_puts_the_cursor_there() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter tab");
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    scenario.type_text("one");
    scenario.keys("shift+enter");
    scenario.type_text("two");
    scenario.keys("shift+enter");
    scenario.type_text("three");

    let (column, row) = scenario.click_text("two");
    scenario.click(column + 1, row);
    scenario.type_text("X");
    assert_eq!(scenario.app().prompt_text(), "one\ntXwo\nthree");

    // A click past the end of the line lands at the line's end.
    let (column, row) = scenario.click_text("tXwo");
    scenario.click(column + 40, row);
    scenario.type_text("Y");
    assert_eq!(scenario.app().prompt_text(), "one\ntXwoY\nthree");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wheel_over_the_conversation_scrolls_without_moving_focus() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    let contents: Vec<String> = (0..40).map(|index| format!("message {index}")).collect();
    let messages: Vec<&str> = contents.iter().map(String::as_str).collect();
    scenario
        .app_mut()
        .seed_messages_for_test(chat_id, &messages);
    scenario.keys("esc");
    assert_eq!(scenario.app().focus(), Focus::Prompt);

    let before = scenario.screen();
    scenario.wheel_up(40, 10);
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    assert!(scenario.app().selected_message_id().is_none());
    assert!(scenario.app().scroll_back() > 0);
    assert_ne!(scenario.screen(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wheel_over_the_chat_list_scrolls_it_without_opening_a_chat() {
    const TITLES: [&str; 12] = [
        "Chat 0", "Chat 1", "Chat 2", "Chat 3", "Chat 4", "Chat 5", "Chat 6", "Chat 7", "Chat 8",
        "Chat 9", "Chat 10", "Chat 11",
    ];
    let chats: Vec<(&str, &str, &str)> = TITLES
        .iter()
        .map(|title| (*title, "anthropic", "claude-opus-5-5"))
        .collect();
    let mut scenario = Scenario::with_size_and_chats(80, 24, &chats).await;

    scenario.keys("tab tab");
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    let before_top = scenario.app().list_top();
    for _ in 0..3 {
        scenario.wheel_down(5, 10);
    }
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    assert!(scenario.app().list_top() > before_top);
    assert!(scenario.app().conversation().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_palette_row_click_highlights_and_a_second_click_runs_it() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("ctrl+p");
    assert!(matches!(scenario.app().screen(), Some(Screen::Palette(_))));

    scenario.click_text("Toggle sidebar");
    assert!(
        matches!(scenario.app().screen(), Some(Screen::Palette(_))),
        "the first click must only highlight the row"
    );

    scenario.click_text("Toggle sidebar");
    assert!(scenario.app().screen().is_none());
    assert!(!scenario.app().sidebar_visible());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wheel_scrolls_a_long_request_preview() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    let contents: Vec<String> = (0..40).map(|index| format!("message {index}")).collect();
    let messages: Vec<&str> = contents.iter().map(String::as_str).collect();
    scenario
        .app_mut()
        .seed_messages_for_test(chat_id, &messages);

    scenario.keys("f5");
    assert!(matches!(scenario.app().screen(), Some(Screen::Preview(_))));
    let before = scenario.screen();
    scenario.wheel_down(60, 20);
    assert_ne!(scenario.screen(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_outside_the_palette_closes_it_and_a_confirm_ignores_clicks() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;

    scenario.keys("ctrl+p");
    assert!(matches!(scenario.app().screen(), Some(Screen::Palette(_))));
    scenario.click(0, 0);
    assert!(scenario.app().screen().is_none());

    scenario.keys("d");
    assert!(matches!(scenario.app().screen(), Some(Screen::Confirm(_))));
    let before = scenario.screen();
    scenario.click(0, 0);
    assert_eq!(scenario.screen(), before);
    assert!(matches!(scenario.app().screen(), Some(Screen::Confirm(_))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_disabled_mouse_changes_nothing() {
    let mut scenario = Scenario::with_settings(
        &[
            ("First chat", "anthropic", "claude-opus-5-5"),
            ("Second chat", "anthropic", "claude-opus-5-5"),
        ],
        |settings| settings.mouse = false,
    )
    .await;

    let before = scenario.screen();
    scenario.click_text("Second chat");
    assert!(scenario.app().conversation().is_none());
    assert_eq!(scenario.app().focus(), Focus::Sidebar);
    assert_eq!(scenario.screen(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicks_land_on_the_right_panes_at_80x24_without_the_sidebar() {
    let mut scenario =
        Scenario::with_size_and_chats(80, 24, &[("Test chat", "anthropic", "claude-opus-5-5")])
            .await;
    scenario.keys("ctrl+b");
    assert!(!scenario.app().sidebar_visible());

    scenario.click(40, 5);
    assert_eq!(scenario.app().focus(), Focus::Conversation);

    scenario.click_text("No chat open: press Ctrl+N");
    assert_eq!(scenario.app().focus(), Focus::Prompt);

    // The sidebar is hidden, so its old columns belong to the conversation.
    scenario.click(2, 5);
    assert_eq!(scenario.app().focus(), Focus::Conversation);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wheel_scrolls_the_help_screen() {
    let mut scenario = Scenario::with_size(80, 24).await;
    scenario.keys("f1");

    let before = scenario.screen();
    scenario.wheel_down(40, 10);
    assert!(scenario.app().help_scroll() > 0);
    assert_ne!(scenario.screen(), before);

    scenario.keys("home");
    assert_eq!(scenario.app().help_scroll(), 0);
}

fn long_list(prefix: &str, count: usize, last: &str) -> String {
    let mut items = (0..count)
        .map(|index| format!("- {prefix} {index:03}"))
        .collect::<Vec<_>>();
    items.push(format!("- {last}"));
    items.join("\n")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn down_arrows_reach_the_end_of_a_tall_last_reply() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    let reply = long_list("reply", 120, "last reply line");
    scenario.app_mut().seed_conversation_for_test(
        chat_id,
        &[
            crate::storage::NewMessage::user("question".to_string()),
            crate::storage::NewMessage::assistant(
                reply,
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
        ],
    );
    scenario.redraw();

    scenario.keys("ctrl+up");
    assert_eq!(
        scenario.app().selected_message_id(),
        conversation_messages(&scenario)
            .last()
            .map(|message| message.id)
    );
    for _ in 0..60 {
        scenario.keys("down");
    }

    let screen = scenario.screen();
    assert!(screen.contains("last reply line"), "screen:\n{screen}");
    insta::assert_snapshot!("tall_last_reply_end", screen);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn paging_from_the_prompt_scrolls_the_conversation_without_moving_focus() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    let reply = long_list("reply", 120, "last reply line");
    scenario.app_mut().seed_conversation_for_test(
        chat_id,
        &[
            crate::storage::NewMessage::user("question".to_string()),
            crate::storage::NewMessage::assistant(
                reply,
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
        ],
    );
    scenario.redraw();
    scenario.keys("tab");
    assert_eq!(scenario.app().focus(), Focus::Prompt);

    for _ in 0..20 {
        scenario.keys("pgup");
    }
    let top = scenario.screen();
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    assert!(top.contains("reply 000"), "screen:\n{top}");

    for _ in 0..20 {
        scenario.keys("pgdn");
    }
    let bottom = scenario.screen();
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    assert!(bottom.contains("last reply line"), "screen:\n{bottom}");
    insta::assert_snapshot!("paging_from_prompt", bottom);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn up_in_an_empty_prompt_selects_the_last_message() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    scenario
        .app_mut()
        .seed_messages_for_test(chat_id, &["first message", "second message"]);
    scenario.redraw();
    scenario.keys("tab");
    assert_eq!(scenario.app().focus(), Focus::Prompt);

    scenario.keys("up");

    assert_eq!(scenario.app().focus(), Focus::Conversation);
    assert_eq!(
        scenario.app().selected_message_id(),
        conversation_messages(&scenario)
            .last()
            .map(|message| message.id)
    );
    insta::assert_snapshot!("up_selects_last_message", scenario.screen());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn up_with_text_in_the_prompt_moves_the_cursor_instead() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    scenario
        .app_mut()
        .seed_messages_for_test(chat_id, &["first message", "second message"]);
    scenario.redraw();
    scenario.keys("tab");
    scenario.type_text("prompt text");

    scenario.keys("up");

    assert_eq!(scenario.app().focus(), Focus::Prompt);
    assert_eq!(scenario.app().selected_message_id(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn alt_down_from_the_prompt_selects_the_next_message() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    scenario.app_mut().seed_messages_for_test(
        chat_id,
        &["first message", "second message", "third message"],
    );
    scenario.redraw();
    scenario.keys("tab");

    scenario.keys("ctrl+up ctrl+up");
    let second = conversation_messages(&scenario)[1].id;
    assert_eq!(scenario.app().selected_message_id(), Some(second));
    assert_eq!(scenario.app().focus(), Focus::Prompt);

    scenario.keys("alt+down");
    assert_eq!(
        scenario.app().selected_message_id(),
        conversation_messages(&scenario)
            .last()
            .map(|message| message.id)
    );
    assert_eq!(scenario.app().focus(), Focus::Prompt);

    scenario.keys("alt+up");
    assert_eq!(scenario.app().selected_message_id(), Some(second));
    insta::assert_snapshot!("alt_selection_from_prompt", scenario.screen());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn alt_down_on_a_tall_message_selects_the_next_message_at_once() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    let middle = long_list("middle", 120, "middle end");
    scenario.app_mut().seed_conversation_for_test(
        chat_id,
        &[
            crate::storage::NewMessage::user("top message".to_string()),
            crate::storage::NewMessage::assistant(
                middle,
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
            crate::storage::NewMessage::user("bottom message".to_string()),
        ],
    );
    scenario.redraw();

    scenario.keys("ctrl+up alt+up");
    let middle_id = conversation_messages(&scenario)[1].id;
    assert_eq!(scenario.app().selected_message_id(), Some(middle_id));

    scenario.keys("alt+down");
    let bottom_id = conversation_messages(&scenario)[2].id;
    assert_eq!(scenario.app().selected_message_id(), Some(bottom_id));
    let screen = scenario.screen();
    assert!(screen.contains("▌ You"), "screen:\n{screen}");
    insta::assert_snapshot!("alt_down_selects_past_tall", screen);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn up_scrolls_through_a_tall_middle_message_before_selecting_the_one_above() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    let middle = long_list("middle", 120, "middle end");
    scenario.app_mut().seed_conversation_for_test(
        chat_id,
        &[
            crate::storage::NewMessage::user("top message".to_string()),
            crate::storage::NewMessage::assistant(
                middle,
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
            crate::storage::NewMessage::user("bottom message".to_string()),
        ],
    );
    scenario.redraw();

    scenario.keys("ctrl+up alt+up");
    let middle_id = conversation_messages(&scenario)[1].id;
    assert_eq!(scenario.app().selected_message_id(), Some(middle_id));
    scenario.keys("end");
    assert_eq!(scenario.app().selected_message_id(), Some(middle_id));

    scenario.keys("up");
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(middle_id),
        "the first up must scroll inside the selected message"
    );
    assert!(scenario.app().scroll_back() > 0);

    for _ in 0..80 {
        scenario.keys("up");
    }
    let top = conversation_messages(&scenario)[0].id;
    assert_eq!(scenario.app().selected_message_id(), Some(top));
    let screen = scenario.screen();
    assert!(screen.contains("top message"), "screen:\n{screen}");
    insta::assert_snapshot!("up_through_tall_middle", screen);
}

const THEME_MARKDOWN: &str = "# Title\n\n## Section\n\n#### Small\n\nUse `inline` and [link](https://example.com).\n\n> quoted\n\n```rust\nfn main() {\n    let value = 1;\n}\n```";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_theme_colours_the_panes_markdown_and_code() {
    use crate::storage::NewMessage;
    use crate::tui::highlight::tests::load_now;
    use crate::tui::theme::Theme;

    load_now();
    let mut first_screen = None;
    let mut keyword_colours = Vec::new();

    for theme in Theme::ALL {
        let mut scenario = Scenario::with_settings(
            &[
                ("Theme chat", "anthropic", "claude-opus-5-5"),
                ("Second chat", "anthropic", "claude-opus-5-5"),
            ],
            |settings| settings.theme = theme.name().to_string(),
        )
        .await;
        let chat_id = scenario.chat_id(0);
        let mut error = NewMessage::assistant(
            "HTTP 400: provider says no".to_string(),
            "anthropic".to_string(),
            "claude-opus-5-5".to_string(),
        );
        error.status = MessageStatus::Error;
        scenario.app_mut().seed_conversation_for_test(
            chat_id,
            &[
                NewMessage::user("show the theme".to_string()),
                NewMessage::assistant(
                    THEME_MARKDOWN.to_string(),
                    "anthropic".to_string(),
                    "claude-opus-5-5".to_string(),
                ),
                error,
            ],
        );
        scenario.keys("tab tab p tab");
        scenario.keys("ctrl+up");

        let screen = scenario.screen();
        match &first_screen {
            Some(first) => assert_eq!(first, &screen, "screen text differs for {}", theme.name()),
            None => {
                insta::assert_snapshot!("theme_common_screen", screen.clone());
                first_screen = Some(screen);
            }
        }

        let summary = scenario.style_summary();
        let snapshot_name = format!("theme_{}_summary", theme.name().replace('-', "_"));
        insta::assert_snapshot!(snapshot_name, summary);

        let (column, row) = scenario.find_text("fn main");
        let style = scenario.cell_style(column, row);
        assert_eq!(
            style.bg,
            scenario.app().theme().base().bg,
            "{} code background",
            theme.name()
        );
        keyword_colours.push((theme.name(), style.fg));
    }

    for (index, (first_name, first_colour)) in keyword_colours.iter().enumerate() {
        for (other_name, other_colour) in &keyword_colours[index + 1..] {
            assert_ne!(
                first_colour, other_colour,
                "code keyword colour matches for {first_name} and {other_name}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fresh_start_names_ctrl_n_in_every_empty_state() {
    let scenario = Scenario::with_size(120, 40).await;

    let screen = scenario.screen();
    assert!(screen.contains("┌ Chats"), "screen:\n{screen}");
    assert!(screen.contains("+ New"), "sidebar + New missing:\n{screen}");
    assert!(
        screen.contains("Ctrl+N to start one"),
        "chat list empty state missing Ctrl+N:\n{screen}"
    );
    assert!(
        screen.contains("+ New chat (Ctrl+N)"),
        "conversation empty state missing Ctrl+N:\n{screen}"
    );
    assert!(
        screen.contains("No chat open: press Ctrl+N to start one."),
        "prompt placeholder missing Ctrl+N:\n{screen}"
    );
    assert!(
        screen.contains("Ctrl+N new chat · Ctrl+P palette · F1 all keys"),
        "footer missing Ctrl+N:\n{screen}"
    );
    insta::assert_snapshot!("fresh_start", screen);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sending_with_no_chat_open_says_to_press_ctrl_n() {
    let mut scenario = Scenario::with_size(120, 40).await;

    scenario.keys("tab tab");
    scenario.type_text("hello");
    scenario.keys("enter");

    let screen = scenario.screen();
    assert!(
        screen.contains("status: No chat open: press Ctrl+N to start one"),
        "screen:\n{screen}"
    );
    insta::assert_snapshot!("no_chat_open_status", screen);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn help_opens_at_the_top_and_end_reaches_the_last_popup_section() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;

    scenario.keys("f1");
    assert!(scenario.app().help_visible());
    scenario.keys("end");
    let screen = scenario.screen();
    assert!(screen.contains("CONFIRM DIALOGS"), "screen:\n{screen}");
    assert!(
        screen.contains("second choice or cancel"),
        "screen:\n{screen}"
    );
    insta::assert_snapshot!("help_end", screen);

    scenario.keys("esc");
    assert!(!scenario.app().help_visible());
    assert!(
        !scenario.screen().contains("CONFIRM DIALOGS"),
        "screen:\n{}",
        scenario.screen()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_selected_reply_shows_the_selected_message_footer() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_THINKING)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("think first");
    scenario.keys("enter");
    scenario.wait_idle().await;

    scenario.keys("ctrl+up tab tab");
    assert_eq!(scenario.app().focus(), Focus::Conversation);
    let screen = scenario.screen();
    assert!(
        screen.contains("e edit · r regen · d delete · y copy · l log · t thinking"),
        "screen:\n{screen}"
    );
    insta::assert_snapshot!("selected_reply_footer", screen);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn help_paging_shows_every_line() {
    let mut scenario = Scenario::with_size(130, 38).await;
    scenario.keys("f1");
    let mut seen = String::new();
    let mut pages = 0;
    loop {
        seen.push_str(&scenario.screen());
        pages += 1;
        assert!(pages < 20, "help paging did not reach the bottom:\n{seen}");
        let before = scenario.app().help_scroll();
        scenario.keys("pgdn");
        if scenario.app().help_scroll() == before {
            break;
        }
    }
    for expected in [
        "Delete  remove",
        "MODEL PICKER",
        "PALETTE",
        "CONFIRM DIALOGS",
    ] {
        assert!(
            seen.contains(expected),
            "`{expected}` was skipped by paging:\n{seen}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn palette_and_picker_show_the_whole_hint_at_80_and_130_columns() {
    for (width, height, suffix) in [(80u16, 24u16, "80x24"), (130, 38, "130x38")] {
        let mut palette = Scenario::with_size(width, height).await;
        palette.keys("ctrl+p");
        let screen = palette.screen();
        for expected in [
            "type filter commands",
            "Backspace delete a character",
            "↑/↓ move",
            "selection",
            "Enter run the command",
            "Esc close",
        ] {
            assert!(
                screen.contains(expected),
                "palette hint `{expected}` missing at {width} columns:\n{screen}"
            );
        }
        insta::assert_snapshot!(format!("palette_{suffix}"), screen);

        let mut picker = Scenario::with_size(width, height).await;
        picker.keys("ctrl+n");
        let screen = picker.screen();
        for expected in [
            "type filter",
            "Backspace delete",
            "↑/↓ select",
            "Enter choose",
            "Esc cancel",
        ] {
            assert!(
                screen.contains(expected),
                "picker hint `{expected}` missing at {width} columns:\n{screen}"
            );
        }
        insta::assert_snapshot!(format!("picker_{suffix}"), screen);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn question_mark_opens_help_and_esc_closes_it() {
    let mut scenario = Scenario::with_size(120, 40).await;
    scenario.keys("?");
    assert!(scenario.app().help_visible());
    scenario.keys("esc");
    assert!(!scenario.app().help_visible());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_the_new_chat_labels_opens_the_picker() {
    // The sidebar border label.
    let mut scenario = Scenario::with_size(120, 40).await;
    scenario.click_text("+ New");
    assert!(
        matches!(scenario.app().screen(), Some(Screen::Picker(_))),
        "screen:\n{}",
        scenario.screen()
    );
    scenario.keys("enter");
    assert!(scenario.app().conversation().is_some());
    assert_eq!(scenario.app().focus(), Focus::Prompt);

    // The header label when the sidebar is hidden.
    let mut hidden = Scenario::with_size(120, 40).await;
    hidden.keys("ctrl+b");
    hidden.click_text("+ New");
    assert!(matches!(hidden.app().screen(), Some(Screen::Picker(_))));
    hidden.keys("esc");

    // The empty conversation pane label.
    let mut pane = Scenario::with_size(120, 40).await;
    pane.click_text("+ New chat");
    assert!(matches!(pane.app().screen(), Some(Screen::Picker(_))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_new_chat_labels_still_render_when_mouse_capture_is_off() {
    let mut scenario = Scenario::with_settings(&[], |settings| settings.mouse = false).await;
    let screen = scenario.screen();
    assert!(screen.contains("+ New"), "screen:\n{screen}");
    assert!(screen.contains("+ New chat"), "screen:\n{screen}");
    scenario.click_text("+ New");
    assert!(scenario.app().screen().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_footer_shows_esc_stop_first_while_a_reply_streams() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.mock_slow_stream(ProviderType::Anthropic, ANTHROPIC_TEXT);
    let chat_id = scenario.chat_id(0);

    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario.wait_until(|app| app.is_streaming(chat_id)).await;

    let screen = scenario.screen();
    let footer = screen
        .lines()
        .find(|line| line.contains("Ctrl+N new · Ctrl+P palette"))
        .unwrap_or_else(|| panic!("the streaming footer is missing; screen:\n{screen}"));
    assert!(
        footer.contains("Esc stop · Enter send"),
        "footer: `{footer}`"
    );
    assert!(
        footer.contains("Ctrl+N new · Ctrl+P palette · F1 all keys"),
        "footer: `{footer}`"
    );
}

const ANTHROPIC_ERROR_AFTER_DELTA: &str = concat!(
    "event: content_block_start\n",
    "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
    "event: content_block_delta\n",
    "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"partial\"}}\n\n",
    "event: error\n",
    "data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n",
);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_provider_error_event_keeps_the_partial_reply_and_marks_it_error() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_ERROR_AFTER_DELTA)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario.wait_idle().await;

    let messages = conversation_messages(&scenario);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].status, MessageStatus::Error);
    assert!(messages[1].content.starts_with("partial\n\n"));
    assert!(messages[1].content.contains("overloaded_error"));
    let screen = scenario.screen();
    assert!(screen.contains("partial"), "screen:\n{screen}");
    assert!(screen.contains("Overloaded"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ctrl_q_while_streaming_asks_and_confirms_to_stop_and_quit() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.mock_slow_stream(ProviderType::Anthropic, ANTHROPIC_TEXT);
    let chat_id = scenario.chat_id(0);

    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario
        .wait_until(|app| {
            app.live_reply(chat_id)
                .is_some_and(|generation| generation.text == "Hello")
        })
        .await;

    scenario.keys("ctrl+q");
    let dialog = scenario.screen();
    assert!(
        dialog.contains("1 reply is still streaming. Stop it and quit?"),
        "screen:\n{dialog}"
    );
    assert!(!scenario.app().should_quit);
    insta::assert_snapshot!("ctrl_q_while_streaming", dialog);

    scenario.keys("y");
    scenario.wait_idle().await;

    assert!(scenario.app().should_quit);
    let messages = conversation_messages(&scenario);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].content, "Hello");
    assert_eq!(messages[1].status, MessageStatus::Stopped);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_the_quit_dialog_keeps_streaming() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.mock_slow_stream(ProviderType::Anthropic, ANTHROPIC_TEXT);
    let chat_id = scenario.chat_id(0);

    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario
        .wait_until(|app| {
            app.live_reply(chat_id)
                .is_some_and(|generation| generation.text == "Hello")
        })
        .await;

    scenario.keys("ctrl+q");
    scenario.keys("esc");
    assert!(!scenario.app().should_quit);
    assert!(scenario.app().is_streaming(chat_id));
    assert!(scenario.app().screen().is_none());

    scenario.wait_idle().await;
    let messages = conversation_messages(&scenario);
    assert_eq!(messages[1].status, MessageStatus::Ok);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_streaming_chat_cancels_its_generation() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.mock_slow_stream(ProviderType::Anthropic, ANTHROPIC_TEXT);
    let chat_id = scenario.chat_id(0);

    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario
        .wait_until(|app| {
            app.live_reply(chat_id)
                .is_some_and(|generation| generation.text == "Hello")
        })
        .await;

    scenario.keys("tab d");
    assert!(
        scenario.screen().contains("Delete chat"),
        "screen:\n{}",
        scenario.screen()
    );
    scenario.keys("enter");

    assert!(!scenario.app().is_streaming(chat_id));
    assert!(scenario.app().live_reply(chat_id).is_none());
    assert!(scenario.app().chats().is_empty());
    assert_eq!(scenario.app().status(), Some("Chat deleted"));
}

async fn context_scenario(width: u16, height: u16) -> Scenario {
    let mut scenario =
        Scenario::with_size_and_chats(width, height, &[("Chat", "anthropic", "claude-opus-5-5")])
            .await;
    let chat_id = scenario.chat_id(0);
    let mut reply = crate::storage::NewMessage::assistant(
        "Answer".to_string(),
        "anthropic".to_string(),
        "claude-opus-5-5".to_string(),
    );
    reply.stop_reason = Some("end_turn".to_string());
    reply.input_tokens = Some(30_000);
    reply.cached_tokens = Some(10_000);
    reply.output_tokens = Some(11_230);
    reply.reasoning_tokens = Some(512);
    reply.cost_usd = Some(0.0042);
    scenario.app_mut().seed_conversation_for_test(
        chat_id,
        &[crate::storage::NewMessage::user("hello".to_string()), reply],
    );
    scenario.app_mut().set_spent_for_test(Some(0.05));
    scenario
        .app_mut()
        .set_reply_timing_for_test(1_000, 4_200, 1_200);
    scenario.keep_reply_timings();
    scenario.redraw();
    scenario
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn context_panel_and_footer_snapshots_at_80_and_130_columns() {
    for width in [80, 130] {
        let scenario = context_scenario(width, 40).await;
        assert!(scenario.screen().contains("Context"));
        let name = format!("context_panel_and_footer_{width}_columns");
        insta::assert_snapshot!(name, scenario.screen());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hidden_sidebar_header_summary_snapshots_at_80_and_130_columns() {
    for width in [80, 130] {
        let mut scenario = context_scenario(width, 40).await;
        scenario.keys("ctrl+b");
        assert!(!scenario.app().sidebar_visible());
        let screen = scenario.screen();
        assert!(screen.contains("41.2k · 4% · $0.05"), "screen:\n{screen}");
        let name = format!("context_header_summary_{width}_columns");
        insta::assert_snapshot!(name, screen);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_context_panel_hides_when_the_chat_list_would_drop_below_five_rows() {
    let tall = context_scenario(120, 24).await;
    assert!(tall.app().context_panel_visible());
    let five_rows = context_scenario(120, 22).await;
    assert!(five_rows.app().context_panel_visible());
    let short = context_scenario(120, 21).await;
    assert!(!short.app().context_panel_visible());
    let screen = short.screen();
    assert!(!screen.contains("Context"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_priced_replies_show_the_second_context_and_total_spend() {
    let mut scenario = Scenario::with_chats(&[("Chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_TEXT)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("first");
    scenario.keys("enter");
    scenario.wait_idle().await;
    scenario.type_text("second");
    scenario.keys("enter");
    scenario.wait_idle().await;

    let screen = scenario.screen();
    assert!(screen.contains("37 tokens"), "screen:\n{screen}");
    assert!(screen.contains("0% of 1M"), "screen:\n{screen}");
    assert!(screen.contains("$0.0006 spent (est.)"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unpriced_model_says_no_prices_in_the_context_panel() {
    let mut scenario =
        Scenario::with_size_and_chats(130, 40, &[("Chat", "openai", "gpt-6.2-astra")]).await;
    let chat_id = scenario.chat_id(0);
    let mut reply = crate::storage::NewMessage::assistant(
        "Answer".to_string(),
        "openai".to_string(),
        "gpt-6.2-astra".to_string(),
    );
    reply.input_tokens = Some(100);
    reply.output_tokens = Some(20);
    scenario.app_mut().seed_conversation_for_test(
        chat_id,
        &[crate::storage::NewMessage::user("hello".to_string()), reply],
    );
    scenario.redraw();
    let screen = scenario.screen();
    assert!(
        screen.contains("no prices for openai:gpt"),
        "screen:\n{screen}"
    );
    assert!(!screen.contains("$0.00"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_header_drops_the_context_summary_before_the_prompt_path() {
    let mut scenario = context_scenario(60, 40).await;
    scenario.keys("ctrl+b");
    let screen = scenario.screen();
    let header = screen.lines().next().unwrap_or_default();
    assert!(header.contains("prompt: none"), "header:\n{header}");
    assert!(!header.contains("41.2k"), "header:\n{header}");
}
