//! Scenarios for copying code blocks and drag-selecting text (T46).

use std::path::PathBuf;

use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::widgets::Block;

use crate::config::ClipboardMode;
use crate::storage::{MessageId, NewMessage};
use crate::tui::view;

use super::Scenario;

#[cfg(unix)]
async fn scenario_with_clipboard(theme: Option<&str>) -> (Scenario, tempfile::TempDir, PathBuf) {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
    let output = directory.path().join("clipboard.txt");
    let script = directory.path().join("fake-clipboard");
    let contents = format!("#!/bin/sh\ncat > '{}'\n", output.display());
    if let Err(error) = std::fs::write(&script, contents) {
        panic!("failed to write the fake clipboard script: {error}");
    }
    if let Err(error) = std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)) {
        panic!("failed to make the fake clipboard script executable: {error}");
    }
    let script_path = script.display().to_string();
    let theme = theme.map(str::to_string);
    let scenario = Scenario::with_settings(
        &[("Test chat", "anthropic", "claude-opus-5-5")],
        move |settings| {
            settings.clipboard = ClipboardMode::Command;
            settings.clipboard_command = Some(vec![script_path.clone()]);
            if let Some(theme) = &theme {
                settings.theme = theme.clone();
            }
        },
    )
    .await;
    (scenario, directory, output)
}

fn seed_reply(scenario: &mut Scenario, content: &str) -> MessageId {
    let chat_id = scenario.chat_id(0);
    scenario.app_mut().seed_conversation_for_test(
        chat_id,
        &[
            NewMessage::user("question".to_string()),
            NewMessage::assistant(
                content.to_string(),
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
        ],
    );
    scenario.redraw();
    scenario
        .app()
        .conversation()
        .and_then(|conversation| conversation.messages.get(1))
        .map(|message| message.id)
        .unwrap_or_else(|| panic!("the seeded reply should exist"))
}

fn clipped(output: &PathBuf) -> String {
    std::fs::read_to_string(output)
        .unwrap_or_else(|error| panic!("failed to read the fake clipboard output: {error}"))
}

async fn wait_copied(scenario: &mut Scenario, prefix: &str) -> String {
    scenario
        .wait_until(|app| {
            app.status()
                .is_some_and(|status| status.starts_with(prefix))
        })
        .await;
    scenario.app().status().unwrap_or("").to_string()
}

fn conversation_inner(scenario: &Scenario) -> Rect {
    let area = view::layout(scenario.app().screen_area(), scenario.app()).conversation;
    Block::bordered().inner(area)
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c_with_one_block_copies_the_body_without_fences() {
    let (mut scenario, _directory, output) = scenario_with_clipboard(None).await;
    seed_reply(&mut scenario, "```rust\nfn main() {}\n```");

    scenario.keys("ctrl+up");
    let screen = scenario.screen();
    assert!(screen.contains("c code"), "screen:\n{screen}");
    scenario.keys("c");
    let status = wait_copied(&mut scenario, "Copied").await;
    assert!(status.contains("(fake-clipboard)"), "status: {status}");
    assert_eq!(clipped(&output), "fn main() {}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c_with_three_blocks_opens_the_pick_list_and_two_copies_the_second() {
    let (mut scenario, _directory, output) = scenario_with_clipboard(None).await;
    seed_reply(
        &mut scenario,
        "```rust\nfirst()\n```\n\n```sh\nsecond\n```\n\n```\nthird\n```",
    );

    scenario.keys("ctrl+up c");
    let list = scenario.screen();
    assert!(list.contains("Code blocks"), "screen:\n{list}");
    assert!(list.contains("1 rust  first()"), "screen:\n{list}");
    assert!(list.contains("2 sh  second"), "screen:\n{list}");

    scenario.keys("2");
    wait_copied(&mut scenario, "Copied").await;
    assert_eq!(clipped(&output), "second");
    assert!(
        !scenario.screen().contains("Code blocks"),
        "the pick list should close"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c_with_no_block_says_so() {
    let (mut scenario, _directory, output) = scenario_with_clipboard(None).await;
    seed_reply(&mut scenario, "just prose and `inline` code");

    scenario.keys("ctrl+up");
    assert!(
        !scenario.screen().contains("c code"),
        "no code hint without a block"
    );
    scenario.keys("c");
    assert_eq!(
        scenario.app().status(),
        Some("No code blocks in this message")
    );
    assert!(!output.exists(), "nothing should be copied");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_a_code_blocks_copy_label_copies_it_without_changing_selection() {
    let (mut scenario, _directory, output) = scenario_with_clipboard(None).await;
    let message_id = seed_reply(&mut scenario, "```rust\nfirst()\n```\n\n```sh\nsecond\n```");
    scenario.keys("ctrl+up");
    let focus = scenario.app().focus();
    assert_eq!(scenario.app().selected_message_id(), Some(message_id));

    scenario.click_text("copy");
    wait_copied(&mut scenario, "Copied").await;
    assert_eq!(clipped(&output), "first()");
    assert_eq!(scenario.app().selected_message_id(), Some(message_id));
    assert_eq!(scenario.app().focus(), focus);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dragging_across_wrapped_paragraphs_joins_the_wrap_and_keeps_one_break() {
    let (mut scenario, _directory, output) = scenario_with_clipboard(None).await;
    let content = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty\n\nsecond paragraph starts here and ends";
    seed_reply(&mut scenario, content);
    scenario.keys("ctrl+up");

    let (start_column, start_row) = scenario.find_text("five");
    let (end_column, end_row) = scenario.find_text("here");
    assert!(
        start_row + 1 < end_row,
        "the first paragraph should wrap onto more than one line"
    );
    scenario.drag((start_column, start_row), (end_column + 3, end_row));
    let status = wait_copied(&mut scenario, "Selection: Copied").await;
    assert!(status.starts_with("Selection: Copied"), "status: {status}");

    let start = content.find("five").unwrap_or(0);
    let end = content.find("here").unwrap_or(0) + "here".len();
    let expected = content[start..end].replace("\n\n", "\n");
    assert_eq!(clipped(&output), expected);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dragging_on_a_selected_message_copies_no_marker() {
    let (mut scenario, _directory, output) = scenario_with_clipboard(None).await;
    seed_reply(&mut scenario, "hello selection");
    scenario.keys("ctrl+up");

    let inner = conversation_inner(&scenario);
    let (column, row) = scenario.find_text("hello");
    scenario.drag(
        (inner.x, row),
        (column + "hello selection".len() as u16 - 1, row),
    );
    wait_copied(&mut scenario, "Selection: Copied").await;
    assert_eq!(clipped(&output), "hello selection");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_drag_ending_over_the_sidebar_stops_at_the_conversation_edge() {
    let (mut scenario, _directory, output) = scenario_with_clipboard(None).await;
    seed_reply(&mut scenario, "conversation words here");
    scenario.keys("ctrl+up");

    let (column, row) = scenario.find_text("conversation");
    let anchor = (column + "conversation".len() as u16 - 1, row);
    scenario.drag(anchor, (2, row));
    wait_copied(&mut scenario, "Selection: Copied").await;
    let copied = clipped(&output);
    assert_eq!(copied, "conversation");
    assert!(!copied.contains("Chats"), "sidebar text leaked: {copied}");
    assert!(
        scenario
            .cell_style(column, row)
            .add_modifier
            .contains(Modifier::REVERSED),
        "the selected cells should stay highlighted in the conversation"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plain_click_copies_nothing() {
    let (mut scenario, _directory, output) = scenario_with_clipboard(None).await;
    seed_reply(&mut scenario, "hello selection");
    scenario.keys("ctrl+up");

    let (column, row) = scenario.find_text("selection");
    scenario.click(column, row);
    assert!(!output.exists(), "a click without dragging copies nothing");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dragging_past_the_bottom_edge_scrolls_the_conversation() {
    let (mut scenario, _directory, _output) = scenario_with_clipboard(None).await;
    let reply = (0..100)
        .map(|index| format!("- reply {index:03}"))
        .collect::<Vec<_>>()
        .join("\n");
    seed_reply(&mut scenario, &reply);
    scenario.keys("pgup");
    let before = scenario.app().scroll_back();
    assert!(before > 0, "the reply should scroll first");

    let inner = conversation_inner(&scenario);
    scenario.mouse_down(inner.x + 4, inner.y + 2);
    let below = inner.y + inner.height + 1;
    scenario.drag_to(inner.x + 4, below);
    scenario.drag_to(inner.x + 4, below);
    scenario.drag_to(inner.x + 4, below);
    assert_eq!(
        scenario.app().scroll_back(),
        before - 3,
        "each drag event past the bottom should scroll one line"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_code_block_label_line_is_snapshotted_in_dark_and_light() {
    use crate::tui::highlight::tests::load_now;

    load_now();
    for theme in ["dark", "light"] {
        let (mut scenario, _directory, _output) = scenario_with_clipboard(Some(theme)).await;
        seed_reply(&mut scenario, "```rust\nfn main() {}\n```");
        let (copy_column, row) = scenario.find_text("copy");
        let (language_column, _) = scenario.find_text("rust");
        let language_style = scenario.cell_style(language_column, row);
        let copy_style = scenario.cell_style(copy_column, row);
        assert_eq!(copy_style.fg, scenario.app().theme().accent().fg);
        assert_eq!(language_style.fg, scenario.app().theme().muted().fg);
        let snapshot = format!(
            "{}\nrust: fg={:?} bg={:?}\ncopy: fg={:?} bg={:?}",
            scenario.row(row),
            language_style.fg,
            language_style.bg,
            copy_style.fg,
            copy_style.bg
        );
        insta::assert_snapshot!(format!("code_block_label_{theme}"), snapshot);
    }
}
