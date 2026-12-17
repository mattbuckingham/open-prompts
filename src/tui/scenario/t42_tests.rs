//! Scenarios for T42: unread replies and recent picker targets.

use crate::config::ProviderType;
use crate::storage::ChatId;
use crate::tui::app::Focus;

use super::Scenario;

const ANTHROPIC_TEXT: &str = include_str!("../../../tests/fixtures/sse/anthropic_text.txt");

fn chat_id(scenario: &Scenario, title: &str) -> ChatId {
    scenario
        .app()
        .chats()
        .iter()
        .find(|chat| chat.title == title)
        .unwrap_or_else(|| panic!("no chat titled `{title}`"))
        .id
}

fn open_id(scenario: &Scenario) -> ChatId {
    scenario
        .app()
        .conversation()
        .unwrap_or_else(|| panic!("no chat is open"))
        .chat
        .id
}

async fn unread_scenario() -> (Scenario, ChatId, ChatId) {
    let mut scenario = Scenario::with_chats(&[
        ("Alpha", "anthropic", "claude-opus-5-5"),
        ("Beta", "anthropic", "claude-opus-5-5"),
    ])
    .await;
    scenario.mock_slow_stream(ProviderType::Anthropic, ANTHROPIC_TEXT);
    let alpha = chat_id(&scenario, "Alpha");
    let beta = chat_id(&scenario, "Beta");

    scenario.click_text("Alpha");
    scenario.keys("tab");
    scenario.type_text("hello");
    scenario.keys("enter");
    scenario
        .wait_until(|app| {
            app.live_reply(alpha)
                .is_some_and(|generation| generation.text == "Hello")
        })
        .await;
    scenario.click_text("Beta");
    assert_eq!(open_id(&scenario), beta);
    scenario.wait_idle().await;
    (scenario, alpha, beta)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_background_reply_marks_its_chat_unread_and_u_opens_it() {
    let (mut scenario, alpha, beta) = unread_scenario().await;

    assert!(scenario.app().is_unread(alpha));
    let screen = scenario.screen();
    assert!(screen.contains("• Alpha"), "screen:\n{screen}");
    insta::assert_snapshot!("unread_mark_in_sidebar", screen);

    scenario.keys("tab tab");
    assert_eq!(scenario.app().focus(), Focus::Sidebar);
    let screen = scenario.screen();
    assert!(screen.contains("u next unread"), "screen:\n{screen}");
    scenario.keys("u");

    assert_eq!(open_id(&scenario), alpha);
    assert_ne!(alpha, beta);
    assert!(!scenario.app().is_unread(alpha));
    let screen = scenario.screen();
    assert!(!screen.contains("• Alpha"), "screen:\n{screen}");
    assert!(!screen.contains("• Beta"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn u_with_no_unread_chats_reports_it() {
    let mut scenario = Scenario::with_chats(&[("Only", "anthropic", "claude-opus-5-5")]).await;

    scenario.keys("u");

    assert_eq!(scenario.app().status(), Some("No unread chats"));
    let screen = scenario.screen();
    assert!(
        screen.contains("status: No unread chats"),
        "screen:\n{screen}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_an_unread_chat_removes_its_mark() {
    let (mut scenario, alpha, _) = unread_scenario().await;
    assert!(scenario.app().is_unread(alpha));

    scenario.keys("tab tab down d");
    scenario.keys("enter");

    assert!(!scenario.app().has_unread_chats());
    assert!(!scenario.app().chats().iter().any(|chat| chat.id == alpha));
    let screen = scenario.screen();
    assert!(!screen.contains("• Alpha"), "screen:\n{screen}");
    assert!(!screen.contains("u next unread"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn model_picker_lists_recent_targets_first_without_repeats() {
    let mut scenario = Scenario::with_chats(&[
        ("OpenAI chat", "openai", "gpt-6-luna"),
        ("Gemini chat", "gemini", "gemini-3.8-flash"),
    ])
    .await;

    scenario.keys("ctrl+n");

    let screen = scenario.screen();
    let gemini = screen
        .find("gemini:gemini-3.8-flash")
        .unwrap_or_else(|| panic!("missing Gemini target:\n{screen}"));
    let openai = screen
        .find("openai:gpt-6-luna")
        .unwrap_or_else(|| panic!("missing OpenAI target:\n{screen}"));
    assert!(screen.contains("Recent"), "screen:\n{screen}");
    assert!(gemini < openai, "Gemini should be first:\n{screen}");
    assert_eq!(screen.matches("gemini:gemini-3.8-flash").count(), 1);
    assert_eq!(screen.matches("openai:gpt-6-luna").count(), 1);
    insta::assert_snapshot!("picker_with_recent_targets", screen);

    scenario.type_text("flash");
    let screen = scenario.screen();
    assert!(
        screen.contains("gemini:gemini-3.8-flash"),
        "screen:\n{screen}"
    );
    assert!(!screen.contains("openai:gpt-6-luna"), "screen:\n{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn palette_and_help_include_next_unread_chat() {
    let mut scenario = Scenario::with_chats(&[]).await;

    scenario.keys("ctrl+p");
    scenario.type_text("next unread");
    let screen = scenario.screen();
    assert!(screen.contains("Next unread chat"), "screen:\n{screen}");
    scenario.keys("esc");

    scenario.keys("f1");
    let mut seen = scenario.screen();
    for _ in 0..20 {
        let before = scenario.app().help_scroll();
        scenario.keys("pgdn");
        seen.push_str(&scenario.screen());
        if scenario.app().help_scroll() == before {
            break;
        }
    }
    assert!(
        seen.contains("u  Next unread chat"),
        "help misses u:\n{seen}"
    );
}
