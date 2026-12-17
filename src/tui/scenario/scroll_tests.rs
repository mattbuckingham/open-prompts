//! Scenario tests for T44: ↑ and the wheel read long replies line by line.

use crate::storage::NewMessage;
use crate::tui::app::Focus;
use crate::tui::view;

use super::Scenario;

fn long_list(prefix: &str, count: usize, last: &str) -> String {
    let mut items = (0..count)
        .map(|index| format!("- {prefix} {index:03}"))
        .collect::<Vec<_>>();
    items.push(format!("- {last}"));
    items.join("\n")
}

fn reply(prefix: &str) -> String {
    long_list(prefix, 100, &format!("{prefix} end"))
}

async fn two_tall_replies() -> Scenario {
    let mut scenario = Scenario::with_chats(&[("Test chat", "anthropic", "claude-opus-5-5")]).await;
    let chat_id = scenario.chat_id(0);
    scenario.app_mut().seed_conversation_for_test(
        chat_id,
        &[
            NewMessage::user("first question".to_string()),
            NewMessage::assistant(
                reply("first reply"),
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
            NewMessage::user("second question".to_string()),
            NewMessage::assistant(
                reply("second reply"),
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
        ],
    );
    scenario.redraw();
    scenario
}

fn conversation_text(scenario: &Scenario) -> String {
    let rect = view::layout(scenario.app().screen_area(), scenario.app()).conversation;
    (rect.y..rect.y + rect.height)
        .map(|row| scenario.row(row))
        .collect::<Vec<_>>()
        .join("\n")
}

fn visible_lines(scenario: &Scenario) -> Vec<String> {
    conversation_text(scenario)
        .lines()
        .map(|line| {
            line.replace("▌ ", "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn message_id(scenario: &Scenario, index: usize) -> crate::storage::MessageId {
    scenario
        .app()
        .conversation()
        .unwrap_or_else(|| panic!("no chat is open"))
        .messages[index]
        .id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn up_from_the_bottom_reads_both_tall_replies_line_by_line() {
    let mut scenario = two_tall_replies().await;
    scenario.keys("tab");
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    let bottom = visible_lines(&scenario);

    // ↑ in the empty prompt selects the last reply without moving the view.
    scenario.keys("up");
    assert_eq!(scenario.app().focus(), Focus::Conversation);
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 3))
    );
    assert_eq!(visible_lines(&scenario), bottom);

    // Further ↑ presses scroll up through the reply 3 lines at a time.
    let mut ups = 0;
    while !conversation_text(&scenario).contains("▌ Assistant") {
        let before = scenario.app().scroll_back();
        scenario.keys("up");
        let moved = scenario.app().scroll_back() - before;
        assert!(
            (1..=3).contains(&moved),
            "each ↑ should move the view by at most 3 lines, moved {moved}"
        );
        assert_eq!(
            scenario.app().selected_message_id(),
            Some(message_id(&scenario, 3))
        );
        ups += 1;
        assert!(ups < 100, "never reached the top of the last reply");
    }

    // The next ↑ selects the user message above the last reply.
    scenario.keys("up");
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 2))
    );

    // The next ↑ selects the earlier reply; its last line is already visible.
    scenario.keys("up");
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 1))
    );
    let earlier = conversation_text(&scenario);
    assert!(earlier.contains("first reply end"), "screen:\n{earlier}");
    insta::assert_snapshot!("up_reads_both_tall_replies", scenario.screen());

    // ↑ again scrolls up inside the earlier reply instead of stepping away.
    let before = scenario.app().scroll_back();
    scenario.keys("up");
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 1))
    );
    assert!(scenario.app().scroll_back() > before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn down_from_the_first_message_shows_every_line_of_both_tall_replies() {
    let mut scenario = two_tall_replies().await;
    scenario.keys("ctrl+up ctrl+up ctrl+up ctrl+up");
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 0))
    );
    scenario.keys("home");

    let mut expected = vec!["first reply end", "second reply end"];
    let first: Vec<String> = (0..100)
        .map(|index| format!("first reply {index:03}"))
        .collect();
    let second: Vec<String> = (0..100)
        .map(|index| format!("second reply {index:03}"))
        .collect();
    expected.extend(first.iter().map(String::as_str));
    expected.extend(second.iter().map(String::as_str));
    let mut seen = std::collections::HashSet::new();

    for _ in 0..200 {
        let screen = conversation_text(&scenario);
        for marker in &expected {
            if screen.contains(marker) {
                seen.insert(*marker);
            }
        }
        if seen.len() == expected.len() {
            break;
        }
        scenario.keys("down");
    }

    let missing: Vec<&&str> = expected
        .iter()
        .filter(|marker| !seen.contains(*marker))
        .collect();
    assert!(missing.is_empty(), "missed lines: {missing:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn alt_up_from_the_prompt_with_the_last_reply_partly_visible_does_not_move_the_view() {
    let mut scenario = two_tall_replies().await;
    scenario.keys("tab");
    let before = visible_lines(&scenario);
    let scroll = scenario.app().scroll_back();

    scenario.keys("alt+up");

    assert_eq!(scenario.app().focus(), Focus::Prompt);
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 3))
    );
    assert_eq!(scenario.app().scroll_back(), scroll);
    assert_eq!(visible_lines(&scenario), before);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn down_returns_a_far_off_screen_selection_by_its_nearer_edge() {
    let mut scenario = two_tall_replies().await;
    scenario.keys("ctrl+up");
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 3))
    );
    scenario.keys("pgup pgup pgup");
    assert!(!conversation_text(&scenario).contains("second reply 090"));

    scenario.keys("down");

    let screen = conversation_text(&scenario);
    assert!(screen.contains("second reply 00"), "screen:\n{screen}");
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 3))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_wheel_scrolls_a_tall_reply_three_lines_without_moving_selection_or_focus() {
    let mut scenario = two_tall_replies().await;
    scenario.keys("tab ctrl+up");
    assert_eq!(scenario.app().focus(), Focus::Prompt);
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 3))
    );
    let before = conversation_text(&scenario);

    scenario.wheel_up(60, 15);

    assert_eq!(scenario.app().focus(), Focus::Prompt);
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 3))
    );
    assert_eq!(scenario.app().scroll_back(), 3);
    assert_ne!(conversation_text(&scenario), before);

    scenario.wheel_up(60, 15);
    assert_eq!(scenario.app().scroll_back(), 6);
    scenario.wheel_down(60, 15);
    assert_eq!(scenario.app().scroll_back(), 3);
    assert_eq!(
        scenario.app().selected_message_id(),
        Some(message_id(&scenario, 3))
    );
}
