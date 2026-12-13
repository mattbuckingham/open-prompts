//! Startup budget: the release binary reaches its first drawn frame quickly with many chats.
//!
//! Ignored by default because it needs a release build and a pseudo-terminal and
//! asserts a timing budget. Run it with:
//!
//!     cargo test --release -- --ignored startup
//!
//! `script` supplies the terminal the TUI requires; the app writes its timing
//! line to the pseudo-terminal after restoring it.

#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;

use open_prompts::storage::{NewChat, NewMessage, Store};

/// How many chats the budget uses.
const CHAT_COUNT: usize = 1_000;
/// Messages per chat, so loading any history at startup would blow the budget.
const MESSAGES_PER_CHAT: usize = 3;
/// The first frame must arrive within this many milliseconds.
const BUDGET_MS: f64 = 100.0;

/// Seed the isolated database with `CHAT_COUNT` chats.
fn seed_chats(database: &Path) {
    let mut store = Store::open(database)
        .unwrap_or_else(|error| panic!("failed to open the seed database: {error}"));
    for index in 0..CHAT_COUNT {
        let chat = store
            .create_chat(&NewChat {
                title: format!("Chat {index}"),
                provider: "anthropic".to_string(),
                model: "claude-opus-5-5".to_string(),
                ..NewChat::default()
            })
            .unwrap_or_else(|error| panic!("failed to create chat {index}: {error}"));
        for turn in 0..MESSAGES_PER_CHAT {
            store
                .append_message(chat, &NewMessage::user(format!("message {turn}")), &[])
                .unwrap_or_else(|error| panic!("failed to add a message: {error}"));
        }
    }
}

/// Quote a value for `/bin/sh -c`.
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// Find the milliseconds in the `--bench-startup` output.
fn parse_first_frame_ms(output: &str) -> Option<f64> {
    let (_, rest) = output.split_once("first drawn frame: ")?;
    let (number, _) = rest.split_once(" ms")?;
    number.trim().parse().ok()
}

#[test]
#[ignore = "release-mode startup budget; run with cargo test --release -- --ignored startup"]
fn startup_first_frame_with_1000_chats_is_under_100_ms() {
    let temp =
        tempfile::tempdir().unwrap_or_else(|error| panic!("failed to create a temp dir: {error}"));
    let data_home = temp.path().join("data");
    let config_home = temp.path().join("config");
    let store_dir = data_home.join("open-prompts");
    std::fs::create_dir_all(&store_dir)
        .unwrap_or_else(|error| panic!("failed to create the data dir: {error}"));
    std::fs::create_dir_all(&config_home)
        .unwrap_or_else(|error| panic!("failed to create the config dir: {error}"));

    seed_chats(&store_dir.join("chats.db"));

    let binary = env!("CARGO_BIN_EXE_open-prompts");
    let command = format!("{} --bench-startup", shell_quote(binary));
    let output = Command::new("script")
        .args(["-q", "-e", "-c", &command, "/dev/null"])
        .env("XDG_DATA_HOME", &data_home)
        .env("XDG_CONFIG_HOME", &config_home)
        .env("TERM", "xterm-256color")
        .output()
        .unwrap_or_else(|error| panic!("failed to run the binary under script: {error}"));

    let screen = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let elapsed = parse_first_frame_ms(&screen).unwrap_or_else(|| {
        panic!(
            "no `first drawn frame` line (status {:?}):\nstdout:\n{screen}\nstderr:\n{stderr}",
            output.status
        )
    });
    assert!(
        elapsed < BUDGET_MS,
        "first frame took {elapsed:.1} ms with {CHAT_COUNT} chats; budget is {BUDGET_MS} ms"
    );
    eprintln!("first drawn frame with {CHAT_COUNT} chats: {elapsed:.1} ms");
}
