//! Scenarios for clipboard routes (T45).

use crate::config::{ClipboardMode, ProviderType};

use super::Scenario;

const ANTHROPIC_TEXT: &str = include_str!("../../../tests/fixtures/sse/anthropic_text.txt");

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn copying_a_reply_with_a_fake_command_shows_its_name_and_receives_the_text() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
    let output = directory.path().join("received.txt");
    let script = directory.path().join("fake");
    let contents = format!("#!/bin/sh\ncat > '{}'\n", output.display());
    if let Err(error) = std::fs::write(&script, contents) {
        panic!("failed to write the fake clipboard script: {error}");
    }
    if let Err(error) = std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)) {
        panic!("failed to make the fake clipboard script executable: {error}");
    }

    let script_path = script.display().to_string();
    let mut scenario = Scenario::with_settings(
        &[("Test chat", "anthropic", "claude-opus-5-5")],
        move |settings| {
            settings.clipboard = ClipboardMode::Command;
            settings.clipboard_command = Some(vec![script_path.clone()]);
        },
    )
    .await;
    scenario
        .mock_stream(ProviderType::Anthropic, ANTHROPIC_TEXT)
        .await;

    scenario.keys("enter tab");
    scenario.type_text("hi");
    scenario.keys("enter");
    scenario.wait_idle().await;
    scenario.keys("up");
    scenario.keys("y");
    scenario
        .wait_until(|app| {
            app.status()
                .is_some_and(|status| status.starts_with("Copied"))
        })
        .await;

    assert_eq!(scenario.app().status(), Some("Copied 12 characters (fake)"));
    assert_eq!(
        std::fs::read_to_string(&output)
            .unwrap_or_else(|error| panic!("read fake output: {error}")),
        "Hello, world"
    );
}
