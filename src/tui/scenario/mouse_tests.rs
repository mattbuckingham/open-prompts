//! Scenario tests for T43 mouse behaviour: immediate redraws, list scrolling,
//! click-to-edit, outside-click closing and clickable footer keys.

use ratatui::layout::Position;
use ratatui::style::Modifier;

use crate::config::ProviderType;
use crate::storage::NewMessage;
use crate::tui::app::{Focus, Screen};

use super::Scenario;

const ANTHROPIC_TEXT: &str = include_str!("../../../tests/fixtures/sse/anthropic_text.txt");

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

async fn chat_with_messages(chats: &[(&str, &str, &str)]) -> Scenario {
    let mut scenario = Scenario::with_chats(chats).await;
    let chat_id = scenario.chat_id(0);
    scenario
        .app_mut()
        .seed_messages_for_test(chat_id, &["first message", "second message"]);
    scenario.redraw();
    scenario
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_a_message_changes_the_screen_on_that_click() {
    let mut scenario = chat_with_messages(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;

    scenario.click_text("second message");

    let screen = scenario.screen();
    assert!(screen.contains("▌ second message"), "screen:\n{screen}");
    assert!(screen.contains("e edit"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_a_chip_changes_focus_and_the_footer_on_that_click() {
    let mut scenario = chat_with_messages(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .app_mut()
        .add_pending_image_for_test(chip("tiny.png"));
    scenario.redraw();

    scenario.click_text("tiny.png");

    assert_eq!(scenario.app().focus(), Focus::Attachments);
    let screen = scenario.screen();
    assert!(screen.contains("Delete remove"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_the_chat_list_border_focuses_it_on_that_click() {
    let mut scenario = chat_with_messages(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    assert_eq!(scenario.app().focus(), Focus::Conversation);

    scenario.click(0, 5);

    assert_eq!(scenario.app().focus(), Focus::Sidebar);
    let accent = scenario.app().theme().accent().fg;
    assert_eq!(scenario.cell_style(0, 1).fg, accent);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_click_clears_a_status_message() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter ctrl+up");
    assert!(scenario.app().status().is_some());

    scenario.click(40, 5);

    assert_eq!(scenario.app().status(), None);
    assert!(
        scenario.screen().contains("status: none"),
        "screen:\n{}",
        scenario.screen()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wheel_over_a_thirty_chat_list_scrolls_the_rows_and_keeps_the_open_chat() {
    let titles: Vec<String> = (0..30).map(|index| format!("Chat {index:02}")).collect();
    let chats: Vec<(&str, &str, &str)> = titles
        .iter()
        .map(|title| (title.as_str(), "anthropic", "claude-opus-5-5"))
        .collect();
    let mut scenario = Scenario::with_size_and_chats(120, 40, &chats).await;
    let open_title = scenario.app().chats()[10].title.clone();
    let next_title = scenario.app().chats()[11].title.clone();

    scenario.click_text(&open_title);
    assert_eq!(scenario.app().selected(), 10);
    assert!(
        scenario.row(0).contains(&open_title),
        "header:\n{}",
        scenario.row(0)
    );
    scenario.click(0, 5);
    assert_eq!(scenario.app().focus(), Focus::Sidebar);

    scenario.wheel_down(5, 10);

    assert_eq!(scenario.app().list_top(), 3);
    assert_eq!(scenario.app().selected(), 10);
    assert!(
        scenario.row(0).contains(&open_title),
        "header:\n{}",
        scenario.row(0)
    );
    let screen = scenario.screen();
    assert!(screen.contains(&open_title), "screen:\n{screen}");
    let (column, row) = sidebar_cell(&scenario, &open_title);
    assert!(
        scenario
            .cell_style(column, row)
            .add_modifier
            .contains(Modifier::REVERSED),
        "the open chat should stay highlighted"
    );

    scenario.keys("down");
    assert_eq!(scenario.app().selected(), 11);
    let screen = scenario.screen();
    assert!(screen.contains(&next_title), "screen:\n{screen}");
    let (column, row) = sidebar_cell(&scenario, &next_title);
    assert!(
        scenario
            .cell_style(column, row)
            .add_modifier
            .contains(Modifier::REVERSED)
    );
}

fn sidebar_cell(scenario: &Scenario, text: &str) -> (u16, u16) {
    let height = scenario.app().screen_area().height;
    for row in 2..height {
        let line = scenario.row(row);
        if let Some(byte) = line.find(text) {
            let column = line[..byte].chars().count() as u16;
            return (column, row);
        }
    }
    panic!("`{text}` is not in the sidebar:\n{}", scenario.screen());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wheel_over_the_model_picker_scrolls_rows_without_moving_the_highlight() {
    let mut scenario = Scenario::with_size(80, 24).await;
    scenario.keys("ctrl+n");
    let before = scenario.screen();
    assert!(before.contains("New chat target"), "screen:\n{before}");

    scenario.wheel_down(40, 10);
    let after = scenario.screen();
    assert_ne!(after, before, "the picker rows should scroll");

    scenario.keys("enter");
    let chat = scenario
        .app()
        .conversation()
        .unwrap_or_else(|| panic!("the picker should open a chat"))
        .chat
        .clone();
    assert_eq!(chat.model, "claude-opus-5-5");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_a_visible_line_of_a_long_reply_marks_every_visible_line() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    let reply = (0..120)
        .map(|index| format!("- reply {index:03}"))
        .collect::<Vec<_>>()
        .join("\n");
    scenario.app_mut().seed_conversation_for_test(
        chat_id,
        &[
            NewMessage::user("question".to_string()),
            NewMessage::assistant(
                reply,
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
        ],
    );
    scenario.redraw();
    let before = scenario.screen();
    assert!(
        !before.contains("Assistant · anthropic"),
        "the reply header should be off-screen:\n{before}"
    );
    let scroll_before = scenario.app().scroll_back();

    let mut reply_rows = Vec::new();
    for row in 0..scenario.app().screen_area().height {
        if let Some(byte) = scenario.row(row).find("• reply") {
            let column = scenario.row(row)[..byte].chars().count() as u16;
            reply_rows.push((column, row));
        }
    }
    let (column, row) = *reply_rows
        .get(4)
        .unwrap_or_else(|| panic!("fewer than five reply lines are visible:\n{before}"));
    scenario.click(column, row);

    let screen = scenario.screen();
    assert_eq!(
        scenario.app().selected_message_id(),
        scenario
            .app()
            .conversation()
            .and_then(|conversation| conversation.messages.get(1))
            .map(|message| message.id)
    );
    assert_eq!(scenario.app().scroll_back(), scroll_before);
    let marked = screen
        .lines()
        .filter(|line| line.contains("• reply"))
        .filter(|line| line.contains("▌ "))
        .count();
    assert!(marked >= 5, "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_in_the_request_preview_places_the_cursor() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter tab");
    scenario.type_text("hello");
    scenario.keys("f5");
    assert!(matches!(scenario.app().screen(), Some(Screen::Preview(_))));

    let (column, row) = scenario.find_text("hello");
    scenario.click(column, row);
    scenario.type_text("X");

    let screen = scenario.screen();
    assert!(screen.contains("\"Xhello\""), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_in_the_params_editor_places_the_cursor() {
    let mut scenario = chat_with_messages(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("ctrl+t");
    assert!(matches!(scenario.app().screen(), Some(Screen::Params(_))));

    let (column, row) = scenario.find_text("{}");
    scenario.click(column + 1, row);
    scenario.type_text("X");

    let screen = scenario.screen();
    assert!(screen.contains("{X}"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_a_detail_pane_in_the_exchange_log_makes_it_active() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_TEXT)
        .await;
    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario.wait_idle().await;
    scenario.keys("ctrl+l");
    scenario.keys("enter");

    let before = scenario.screen();
    assert!(before.contains("▸ Request (masked)"), "screen:\n{before}");
    scenario.click_text("Response (raw)");

    let screen = scenario.screen();
    assert!(screen.contains("▸ Response (raw)"), "screen:\n{screen}");
    assert!(!screen.contains("▸ Request (masked)"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicks_outside_list_popups_close_them() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;

    scenario.keys("ctrl+p");
    scenario.click(0, 0);
    assert!(scenario.app().screen().is_none());

    scenario.keys("ctrl+n");
    scenario.click(0, 0);
    assert!(scenario.app().screen().is_none());

    scenario.keys("f1");
    assert!(scenario.app().help_visible());
    scenario.click(0, 0);
    assert!(!scenario.app().help_visible());

    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_TEXT)
        .await;
    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario.wait_idle().await;
    scenario.keys("ctrl+l");
    assert!(matches!(
        scenario.app().screen(),
        Some(Screen::ExchangeLog(_))
    ));
    scenario.click(0, 0);
    assert!(scenario.app().screen().is_none());

    scenario.keys("ctrl+l");
    scenario.keys("enter");
    let detail = scenario.screen();
    assert!(detail.contains("Exchange #"), "screen:\n{detail}");
    scenario.click(0, 0);
    let list = scenario.screen();
    assert!(list.contains("Exchange log"), "screen:\n{list}");
    assert!(!list.contains("Exchange #"), "screen:\n{list}");
    scenario.click(0, 0);
    assert!(scenario.app().screen().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicks_outside_edit_popups_and_confirm_dialogs_change_nothing() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter tab");
    scenario.keys("f5");
    scenario.type_text("X");
    assert!(matches!(scenario.app().screen(), Some(Screen::Preview(_))));
    let preview = scenario.screen();
    scenario.click(0, 0);
    assert_eq!(scenario.screen(), preview);
    assert!(matches!(scenario.app().screen(), Some(Screen::Preview(_))));
    scenario.keys("esc");

    scenario.keys("ctrl+t");
    assert!(matches!(scenario.app().screen(), Some(Screen::Params(_))));
    let params = scenario.screen();
    scenario.click(0, 0);
    assert_eq!(scenario.screen(), params);
    assert!(matches!(scenario.app().screen(), Some(Screen::Params(_))));
    scenario.keys("esc");

    scenario.keys("tab d");
    assert!(matches!(scenario.app().screen(), Some(Screen::Confirm(_))));
    let confirm = scenario.screen();
    scenario.click(0, 0);
    assert_eq!(scenario.screen(), confirm);
    assert!(matches!(scenario.app().screen(), Some(Screen::Confirm(_))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_the_header_target_changes_the_model_when_a_chat_is_open() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter");
    scenario.click_text("anthropic:claude-opus-5-5");

    assert!(matches!(scenario.app().screen(), Some(Screen::Picker(_))));
    let screen = scenario.screen();
    assert!(screen.contains("Change target"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_the_header_target_works_with_the_sidebar_hidden() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("enter ctrl+b");
    assert!(!scenario.app().sidebar_visible());
    scenario.click_text("anthropic:claude-opus-5-5");
    assert!(matches!(scenario.app().screen(), Some(Screen::Picker(_))));
    assert!(scenario.screen().contains("Change target"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_the_header_with_no_chat_open_does_nothing() {
    let mut scenario = Scenario::with_size(120, 40).await;
    let before = scenario.screen();
    scenario.click(40, 0);
    assert!(scenario.app().screen().is_none());
    assert_eq!(scenario.screen(), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_footer_hint_is_drawn_the_same_and_does_nothing_when_mouse_is_off() {
    let mut scenario = Scenario::with_settings(&[], |settings| settings.mouse = false).await;
    let before = scenario.screen();
    assert!(before.contains("Ctrl+N new chat"), "screen:\n{before}");
    click_footer_target(&mut scenario, "Ctrl+N new chat");
    assert_eq!(scenario.screen(), before);
    assert!(scenario.app().screen().is_none());
}

#[derive(Debug, Clone, Copy)]
enum FooterCase {
    ChatList,
    Search,
    Conversation,
    Selected,
    PromptEmpty,
    PromptText,
    Chips,
}

async fn footer_scenario(case: FooterCase) -> Scenario {
    let one = [("Test chat", "anthropic", "claude-opus-5-5")];
    let two = [
        ("First chat", "anthropic", "claude-opus-5-5"),
        ("Second chat", "anthropic", "claude-opus-5-5"),
    ];
    match case {
        FooterCase::ChatList => Scenario::with_size_and_chats(200, 40, &two).await,
        FooterCase::Search => {
            let mut scenario = Scenario::with_size_and_chats(200, 40, &two).await;
            scenario.keys("ctrl+f");
            scenario
        }
        FooterCase::Conversation => {
            let mut scenario = Scenario::with_size_and_chats(200, 40, &one).await;
            let chat_id = scenario.chat_id(0);
            let contents: Vec<String> = (0..60).map(|index| format!("message {index}")).collect();
            let contents: Vec<&str> = contents.iter().map(String::as_str).collect();
            scenario
                .app_mut()
                .seed_messages_for_test(chat_id, &contents);
            scenario.redraw();
            scenario
        }
        FooterCase::Selected => {
            let mut scenario = Scenario::with_size_and_chats(200, 40, &one).await;
            let chat_id = scenario.chat_id(0);
            let mut answer = NewMessage::assistant(
                "the answer".to_string(),
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            );
            answer.thinking = Some("reasoning".to_string());
            scenario.app_mut().seed_conversation_for_test(
                chat_id,
                &[NewMessage::user("question".to_string()), answer],
            );
            scenario.redraw();
            scenario.keys("ctrl+up");
            scenario
        }
        FooterCase::PromptEmpty => {
            let mut scenario = Scenario::with_size_and_chats(200, 40, &one).await;
            let chat_id = scenario.chat_id(0);
            scenario
                .app_mut()
                .seed_messages_for_test(chat_id, &["one message"]);
            scenario.redraw();
            scenario.keys("tab");
            scenario
        }
        FooterCase::PromptText => {
            let mut scenario = Scenario::with_size_and_chats(200, 40, &one).await;
            let chat_id = scenario.chat_id(0);
            scenario
                .app_mut()
                .seed_messages_for_test(chat_id, &["one message"]);
            scenario.redraw();
            scenario.keys("tab");
            scenario.type_text("hello");
            scenario
        }
        FooterCase::Chips => {
            let mut scenario = Scenario::with_size_and_chats(200, 40, &one).await;
            scenario.keys("enter");
            scenario
                .app_mut()
                .add_pending_image_for_test(chip("first.png"));
            scenario
                .app_mut()
                .add_pending_image_for_test(chip("second.png"));
            scenario.redraw();
            scenario.keys("tab tab");
            scenario
        }
    }
}

fn footer_targets(case: FooterCase) -> &'static [(&'static str, &'static str)] {
    match case {
        FooterCase::ChatList => &[
            ("Enter open", "enter"),
            ("r rename", "r"),
            ("p pin", "p"),
            ("c dup", "c"),
            ("d delete", "d"),
            ("x export", "x"),
            ("Ctrl+N new", "ctrl+n"),
            ("Ctrl+P palette", "ctrl+p"),
            ("F1 all keys", "f1"),
        ],
        FooterCase::Search => &[
            ("↑/↓ select", "up"),
            ("↓ select", "down"),
            ("Enter open", "enter"),
            ("Esc clear/leave", "esc"),
            ("Backspace delete a character", "backspace"),
            ("Ctrl+N new", "ctrl+n"),
            ("Ctrl+P palette", "ctrl+p"),
            ("F1 all keys", "f1"),
        ],
        FooterCase::Conversation => &[
            ("↑/↓ select", "up"),
            ("↓ select", "down"),
            ("PgUp/PgDn scroll", "pgup"),
            ("PgDn scroll", "pgdn"),
            ("Ctrl+L log", "ctrl+l"),
            ("Ctrl+N new", "ctrl+n"),
            ("Ctrl+P palette", "ctrl+p"),
            ("F1 all keys", "f1"),
        ],
        FooterCase::Selected => &[
            ("e edit", "e"),
            ("r regen", "r"),
            ("d delete", "d"),
            ("y copy", "y"),
            ("l log", "l"),
            ("t thinking", "t"),
            ("Esc prompt", "esc"),
            ("Ctrl+N new", "ctrl+n"),
            ("Ctrl+P palette", "ctrl+p"),
            ("F1 all keys", "f1"),
        ],
        FooterCase::PromptEmpty => &[
            ("Enter send", "enter"),
            ("Shift+Enter newline", "shift+enter"),
            ("↑ select message", "up"),
            ("Ctrl+O model", "ctrl+o"),
            ("Ctrl+A attach", "ctrl+a"),
            ("F5 preview", "f5"),
            ("Ctrl+N new", "ctrl+n"),
            ("Ctrl+P palette", "ctrl+p"),
            ("F1 all keys", "f1"),
        ],
        FooterCase::PromptText => &[
            ("Enter send", "enter"),
            ("Shift+Enter newline", "shift+enter"),
            ("Ctrl+O model", "ctrl+o"),
            ("Ctrl+A attach", "ctrl+a"),
            ("F5 preview", "f5"),
            ("Ctrl+N new", "ctrl+n"),
            ("Ctrl+P palette", "ctrl+p"),
            ("F1 all keys", "f1"),
        ],
        FooterCase::Chips => &[
            ("←/→ select", "left"),
            ("→ select", "right"),
            ("Delete remove", "delete"),
            ("Esc focus prompt", "esc"),
            ("Ctrl+A attach", "ctrl+a"),
            ("Tab focus", "tab"),
            ("Ctrl+N new", "ctrl+n"),
            ("Ctrl+P palette", "ctrl+p"),
            ("F1 all keys", "f1"),
        ],
    }
}

fn styled_screen(scenario: &Scenario) -> String {
    let area = scenario.app().screen_area();
    let mut result = scenario.screen();
    for y in 0..area.height {
        for x in 0..area.width {
            let style = scenario.cell_style(x, y);
            if !style.add_modifier.is_empty() {
                result.push_str(&format!("|{x},{y}:{:?}", style.add_modifier));
            }
        }
    }
    result
}

fn click_footer_target(scenario: &mut Scenario, target: &str) {
    let area = scenario.app().screen_area();
    let row = area.height.saturating_sub(1);
    let line = scenario.row(row);
    let byte = line.find(target).unwrap_or_else(|| {
        panic!(
            "`{target}` is not in the footer `{line}` on the screen:\n{}",
            scenario.screen()
        )
    });
    let column = u16::try_from(line[..byte].chars().count()).unwrap_or(u16::MAX);
    scenario.click(column, row);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_footer_hint_runs_its_key_on_a_click() {
    for case in [
        FooterCase::ChatList,
        FooterCase::Search,
        FooterCase::Conversation,
        FooterCase::Selected,
        FooterCase::PromptEmpty,
        FooterCase::PromptText,
        FooterCase::Chips,
    ] {
        for (target, keys) in footer_targets(case) {
            let mut by_key = footer_scenario(case).await;
            by_key.keys(keys);
            let mut by_click = footer_scenario(case).await;
            click_footer_target(&mut by_click, target);
            assert_eq!(
                styled_screen(&by_click),
                styled_screen(&by_key),
                "{case:?}: clicking `{target}` should match pressing `{keys}`"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn type_to_filter_is_not_clickable() {
    let mut scenario = footer_scenario(FooterCase::Search).await;
    let before = styled_screen(&scenario);
    click_footer_target(&mut scenario, "type to filter");
    assert_eq!(styled_screen(&scenario), before);
    assert_eq!(scenario.app().search(), "");
    assert!(scenario.app().search_focused());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_footer_click_does_not_run_when_a_dialog_is_open() {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    scenario.keys("d");
    let before = scenario.screen();
    click_footer_target(&mut scenario, "Ctrl+N new");
    assert_eq!(scenario.screen(), before);
    assert!(matches!(scenario.app().screen(), Some(Screen::Confirm(_))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hint_dropped_at_eighty_columns_is_not_clickable() {
    let mut scenario =
        Scenario::with_size_and_chats(80, 24, &[("Test chat", "anthropic", "claude-opus-5-5")])
            .await;
    scenario.keys("enter tab");
    let row = 23;
    let line = scenario.row(row);
    assert!(!line.contains("F5 preview"), "footer:\n{line}");
    let last_text = line
        .rfind(|character: char| character != ' ')
        .unwrap_or_else(|| panic!("the footer is empty:\n{line}"));
    let x = u16::try_from(line[..=last_text].chars().count()).unwrap_or(u16::MAX);
    assert!(x < 80, "the footer fills the whole row:\n{line}");
    assert!(
        scenario
            .app()
            .footer_key_at(Position::new(x, row))
            .is_none(),
        "a blank footer cell must not be clickable"
    );
    let before = scenario.screen();
    scenario.click(x, row);
    assert_eq!(scenario.screen(), before);
    assert!(scenario.app().screen().is_none());
}
