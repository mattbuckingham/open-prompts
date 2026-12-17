//! Real-terminal smoke tests: the built binary in a detached tmux session against a mock provider.
//! Ignored by default; run with `cargo test --locked --test tmux -- --ignored`.
//! They skip with a printed message when `tmux` is not installed.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use open_prompts::storage::{ChatId, NewChat, NewMessage, Store};
use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TIMEOUT: Duration = Duration::from_secs(20);
const POLL: Duration = Duration::from_millis(100);
static NEXT_SESSION: AtomicUsize = AtomicUsize::new(1);

fn tmux_available() -> bool {
    Command::new("tmux")
        .arg("-V")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

struct TestEnv {
    directory: TempDir,
    config_file: PathBuf,
    config_home: PathBuf,
    data_home: PathBuf,
    editor: Option<PathBuf>,
}

impl TestEnv {
    fn new() -> TestEnv {
        let directory = match tempfile::tempdir() {
            Ok(directory) => directory,
            Err(error) => panic!("failed to create a temp dir: {error}"),
        };
        let config_home = directory.path().join("config");
        let data_home = directory.path().join("data");
        for path in [&config_home, &data_home.join("open-prompts")] {
            if let Err(error) = std::fs::create_dir_all(path) {
                panic!("failed to create {}: {error}", path.display());
            }
        }
        TestEnv {
            config_file: directory.path().join("config.toml"),
            config_home,
            data_home,
            directory,
            editor: None,
        }
    }

    fn use_editor(&mut self, script: &Path) {
        self.editor = Some(script.to_path_buf());
    }

    fn point_at(&self, server: &MockServer) {
        self.write_config(server, "");
    }

    fn write_config(&self, server: &MockServer, settings: &str) {
        let config = format!(
            "[settings]\n{settings}\n[providers.anthropic]\nbase_url = \"{}\"\napi_key = \"test-key-0123456789\"\n",
            server.uri()
        );
        if let Err(error) = std::fs::write(&self.config_file, config) {
            panic!("failed to write the config: {error}");
        }
    }

    fn database(&self) -> PathBuf {
        self.data_home.join("open-prompts").join("chats.db")
    }

    /// The app, its exit status, then a sleep so the pane survives the exit.
    fn script(&self) -> String {
        let home = self.directory.path();
        let editor = match &self.editor {
            Some(path) => format!(
                "export VISUAL=; export EDITOR={};",
                shell_quote(&path.display().to_string())
            ),
            None => String::new(),
        };
        format!(
            "export OPEN_PROMPTS_CONFIG={}; export XDG_CONFIG_HOME={}; export XDG_DATA_HOME={}; \
             export HOME={}; export USERPROFILE={}; {} {}; echo EXITED $?; sleep 60",
            shell_quote(&self.config_file.display().to_string()),
            shell_quote(&self.config_home.display().to_string()),
            shell_quote(&self.data_home.display().to_string()),
            shell_quote(&home.display().to_string()),
            shell_quote(&home.display().to_string()),
            editor,
            shell_quote(env!("CARGO_BIN_EXE_open-prompts")),
        )
    }
}

/// Dropping it kills the session.
struct Session {
    name: String,
}

impl Session {
    fn start(script: &str) -> Session {
        let name = format!(
            "open-prompts-smoke-{}-{}",
            std::process::id(),
            NEXT_SESSION.fetch_add(1, Ordering::Relaxed)
        );
        let output = Command::new("tmux")
            .args([
                "new-session",
                "-d",
                "-s",
                &name,
                "-x",
                "120",
                "-y",
                "40",
                "sh",
                "-c",
                script,
            ])
            .output()
            .unwrap_or_else(|error| panic!("failed to run tmux: {error}"));
        assert!(
            output.status.success(),
            "tmux new-session failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Session { name }
    }

    fn send(&self, keys: &[&str]) {
        let output = Command::new("tmux")
            .args(["send-keys", "-t", &self.name])
            .args(keys)
            .output()
            .unwrap_or_else(|error| panic!("failed to run tmux send-keys: {error}"));
        assert!(
            output.status.success(),
            "tmux send-keys failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn send_text(&self, text: &str) {
        self.send(&["-l", text]);
    }

    fn capture(&self) -> String {
        match Command::new("tmux")
            .args(["capture-pane", "-p", "-t", &self.name])
            .output()
        {
            Ok(output) if output.status.success() => {
                String::from_utf8_lossy(&output.stdout).into_owned()
            }
            _ => String::new(),
        }
    }

    fn capture_colours(&self) -> String {
        match Command::new("tmux")
            .args(["capture-pane", "-p", "-e", "-t", &self.name])
            .output()
        {
            Ok(output) if output.status.success() => {
                String::from_utf8_lossy(&output.stdout).into_owned()
            }
            _ => String::new(),
        }
    }

    fn wait_for(&self, needle: &str) -> String {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let screen = self.capture();
            if screen.contains(needle) {
                return screen;
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting for `{needle}`; screen:\n{screen}");
            }
            std::thread::sleep(POLL);
        }
    }

    fn format(&self, format: &str) -> String {
        match Command::new("tmux")
            .args(["display-message", "-p", "-t", &self.name, format])
            .output()
        {
            Ok(output) if output.status.success() => {
                String::from_utf8_lossy(&output.stdout).trim().to_string()
            }
            _ => String::new(),
        }
    }

    fn wait_for_format(&self, format: &str, expected: &str) {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let value = self.format(format);
            if value == expected {
                return;
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting for {format} = `{expected}`; got `{value}`");
            }
            std::thread::sleep(POLL);
        }
    }

    /// Send one SGR mouse report for `button` at a 0-based screen cell.
    fn send_mouse(&self, button: u8, column: u16, row: u16, press: bool) {
        let suffix = if press { 'M' } else { 'm' };
        self.send_text(&format!(
            "\u{1b}[<{button};{};{}{suffix}",
            column.saturating_add(1),
            row.saturating_add(1)
        ));
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["kill-session", "-t", &self.name])
            .output();
    }
}

fn seed_chat(database: &Path) {
    seed_chats(database, &["Smoke chat"]);
}

fn seed_chats(database: &Path, titles: &[&str]) -> ChatId {
    let mut store = match Store::open(database) {
        Ok(store) => store,
        Err(error) => panic!("failed to open the seed database: {error}"),
    };
    let mut first = 0;
    for title in titles {
        first = store
            .create_chat(&NewChat {
                title: (*title).to_string(),
                provider: "anthropic".to_string(),
                model: "claude-opus-5-5".to_string(),
                ..NewChat::default()
            })
            .unwrap_or_else(|error| panic!("failed to create the seed chat: {error}"));
    }
    first
}

fn seed_messages(database: &Path, chat_id: ChatId, contents: &[&str]) {
    let mut store = match Store::open(database) {
        Ok(store) => store,
        Err(error) => panic!("failed to open the seed database: {error}"),
    };
    for content in contents {
        store
            .append_message(chat_id, &NewMessage::user((*content).to_string()), &[])
            .unwrap_or_else(|error| panic!("failed to seed a message: {error}"));
    }
}

fn seed_assistant_message(database: &Path, chat_id: ChatId, content: &str) {
    let mut store = match Store::open(database) {
        Ok(store) => store,
        Err(error) => panic!("failed to open the seed database: {error}"),
    };
    store
        .append_message(
            chat_id,
            &NewMessage::assistant(
                content.to_string(),
                "anthropic".to_string(),
                "claude-opus-5-5".to_string(),
            ),
            &[],
        )
        .unwrap_or_else(|error| panic!("failed to seed a reply: {error}"));
}

/// The 0-based cell where `text` first appears on a captured screen.
fn find_cell(screen: &str, text: &str) -> (u16, u16) {
    for (row, line) in screen.lines().enumerate() {
        if let Some(byte) = line.find(text) {
            let column = line[..byte].chars().count();
            return (
                u16::try_from(column).unwrap_or(0),
                u16::try_from(row).unwrap_or(0),
            );
        }
    }
    panic!("`{text}` is not on the screen:\n{screen}");
}

fn wait_for_path(path: &Path) {
    let deadline = Instant::now() + TIMEOUT;
    while !path.exists() {
        if Instant::now() >= deadline {
            panic!("timed out waiting for {}", path.display());
        }
        std::thread::sleep(POLL);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn startup_lists_chats_and_ctrl_q_restores_the_terminal() {
    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the startup smoke test");
        return;
    }
    let env = TestEnv::new();
    let session = Session::start(&env.script());

    let screen = session.wait_for("No chats yet");
    assert!(screen.contains("open-prompts"), "screen:\n{screen}");
    assert!(screen.contains("Chats"), "screen:\n{screen}");

    session.send(&["C-q"]);
    let screen = session.wait_for("EXITED 0");
    assert!(
        !screen.contains("┌ Chats"),
        "the terminal must be restored after exit; screen:\n{screen}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn f4_shows_the_edited_prompt_without_another_key_press() {
    use std::os::unix::fs::PermissionsExt;

    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the editor smoke test");
        return;
    }
    let server = MockServer::start().await;
    let mut env = TestEnv::new();
    env.point_at(&server);

    let script = env.directory.path().join("editor.sh");
    if let Err(error) = std::fs::write(
        &script,
        "#!/bin/sh\nprintf 'edited in the editor\\n' >> \"$1\"\n",
    ) {
        panic!("failed to write the editor script: {error}");
    }
    if let Err(error) = std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)) {
        panic!("failed to make the editor script executable: {error}");
    }
    env.use_editor(&script);
    seed_chat(&env.database());

    let session = Session::start(&env.script());
    session.wait_for("Enter open");
    session.send(&["F4"]);

    // No further key press: the redraw after the editor must show the text.
    session.wait_for("edited in the editor");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn clicking_a_message_changes_the_footer_without_another_key() {
    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the message click smoke test");
        return;
    }
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.point_at(&server);
    let chat_id = seed_chats(&env.database(), &["Smoke chat"]);
    seed_messages(
        &env.database(),
        chat_id,
        &["first message", "second message"],
    );

    let session = Session::start(&env.script());
    session.wait_for("Enter open");
    session.send(&["Enter"]);
    let screen = session.wait_for("second message");
    let (column, row) = find_cell(&screen, "second message");
    session.send_mouse(0, column, row, true);
    session.send_mouse(0, column, row, false);

    // No key is sent after the click; one frame is enough to show the selection.
    std::thread::sleep(Duration::from_millis(250));
    let screen = session.capture();
    assert!(
        screen.contains("e edit") && screen.contains("r regen"),
        "the selected-message footer is missing:\n{screen}"
    );
    assert!(
        screen.contains("▌ second message"),
        "the clicked message should be marked:\n{screen}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn a_send_streams_into_the_conversation() {
    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the send smoke test");
        return;
    }
    let fixture = include_str!("fixtures/sse/anthropic_text.txt");
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(fixture.as_bytes(), "text/event-stream"),
        )
        .mount(&server)
        .await;

    let env = TestEnv::new();
    env.point_at(&server);
    seed_chat(&env.database());

    let session = Session::start(&env.script());
    session.wait_for("Enter open");
    session.send(&["Enter", "Tab"]);
    session.send_text("hello from tmux");
    session.send(&["Enter"]);

    let screen = session.wait_for("Hello, world");
    assert!(screen.contains("Smoke chat"), "screen:\n{screen}");
    assert_eq!(
        server
            .received_requests()
            .await
            .map(|r| r.len())
            .unwrap_or(0),
        1
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn mouse_capture_is_on_until_the_app_exits() {
    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the mouse capture smoke test");
        return;
    }
    let env = TestEnv::new();
    seed_chat(&env.database());
    let session = Session::start(&env.script());
    session.wait_for("Smoke chat");
    session.wait_for_format("#{mouse_sgr_flag}", "1");

    session.send(&["C-q"]);
    session.wait_for("EXITED 0");
    session.wait_for_format("#{mouse_sgr_flag}", "0");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn mouse_false_never_captures_the_mouse() {
    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the disabled-mouse smoke test");
        return;
    }
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.write_config(&server, "mouse = false");
    seed_chat(&env.database());

    let session = Session::start(&env.script());
    session.wait_for("Enter open");
    // Give a capture that must not happen a chance to show up.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        session.format("#{mouse_sgr_flag}"),
        "0",
        "mouse = false must never capture the mouse"
    );

    session.send(&["C-q"]);
    session.wait_for("EXITED 0");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn a_click_opens_the_chat_under_the_pointer() {
    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the click smoke test");
        return;
    }
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.point_at(&server);
    seed_chats(&env.database(), &["First chat", "Second chat"]);

    let session = Session::start(&env.script());
    session.wait_for("Enter open");
    let screen = session.wait_for("Second chat");
    let (column, row) = find_cell(&screen, "Second chat");
    session.send_mouse(0, column, row, true);
    session.send_mouse(0, column, row, false);

    // The header names the open chat; the sidebar lists only its title.
    let screen = session.wait_for("Second chat · anthropic");
    let header = screen.lines().next().unwrap_or_default();
    assert!(
        header.contains("Second chat"),
        "the header should show the opened chat:\n{header}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn clicking_the_new_chat_label_opens_the_picker() {
    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the new-chat click smoke test");
        return;
    }
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.point_at(&server);

    let session = Session::start(&env.script());
    let screen = session.wait_for("No chats yet");
    let (column, row) = find_cell(&screen, "+ New");
    session.send_mouse(0, column, row, true);
    session.send_mouse(0, column, row, false);

    session.wait_for("New chat target");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn the_wheel_scrolls_the_conversation() {
    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the wheel smoke test");
        return;
    }
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.point_at(&server);
    let chat_id = seed_chats(&env.database(), &["Long chat"]);
    let contents: Vec<String> = (0..40).map(|index| format!("message {index}")).collect();
    let messages: Vec<&str> = contents.iter().map(String::as_str).collect();
    seed_messages(&env.database(), chat_id, &messages);

    let session = Session::start(&env.script());
    session.wait_for("Enter open");
    session.send(&["Enter"]);
    let screen = session.wait_for("message 39");
    assert!(
        !screen.contains("message 0"),
        "the newest messages should fill the pane:\n{screen}"
    );

    // The conversation lies right of the sidebar; scroll to its top.
    for _ in 0..40 {
        session.send_mouse(64, 60, 10, true);
    }
    session.wait_for("message 0");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn mouse_capture_is_off_while_the_editor_runs() {
    use std::os::unix::fs::PermissionsExt;

    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the editor mouse smoke test");
        return;
    }
    let server = MockServer::start().await;
    let mut env = TestEnv::new();
    env.point_at(&server);

    let marker = env.directory.path().join("editor-started");
    let gate = env.directory.path().join("editor-gate");
    let script = env.directory.path().join("editor.sh");
    let text = format!(
        "#!/bin/sh\ntouch '{}'\nwhile [ ! -f '{}' ]; do sleep 0.1; done\nprintf 'edited by the editor\\n' > \"$1\"\n",
        marker.display(),
        gate.display()
    );
    if let Err(error) = std::fs::write(&script, text) {
        panic!("failed to write the editor script: {error}");
    }
    if let Err(error) = std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)) {
        panic!("failed to make the editor script executable: {error}");
    }
    env.use_editor(&script);
    seed_chat(&env.database());

    let session = Session::start(&env.script());
    session.wait_for("Enter open");
    session.wait_for_format("#{mouse_sgr_flag}", "1");

    session.send(&["F4"]);
    wait_for_path(&marker);
    session.wait_for_format("#{mouse_sgr_flag}", "0");

    if let Err(error) = std::fs::write(&gate, "go") {
        panic!("failed to open the editor gate: {error}");
    }
    session.wait_for("edited by the editor");
    session.wait_for_format("#{mouse_sgr_flag}", "1");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn copying_a_reply_puts_it_in_the_tmux_buffer() {
    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the clipboard smoke test");
        return;
    }
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.write_config(&server, "clipboard = \"osc52\"");
    let chat_id = seed_chats(&env.database(), &["Copy chat"]);
    seed_messages(&env.database(), chat_id, &["question"]);
    seed_assistant_message(&env.database(), chat_id, "reply text for tmux");

    let session = Session::start(&env.script());
    session.wait_for("Enter open");
    session.send(&["Enter"]);
    let screen = session.wait_for("reply text for tmux");
    let (column, row) = find_cell(&screen, "reply text for tmux");
    session.send_mouse(0, column, row, true);
    session.send_mouse(0, column, row, false);
    session.wait_for("e edit");
    session.send(&["y"]);

    let deadline = Instant::now() + TIMEOUT;
    loop {
        let output = Command::new("tmux").arg("show-buffer").output();
        if let Ok(output) = output
            && output.status.success()
            && String::from_utf8_lossy(&output.stdout).contains("reply text for tmux")
        {
            break;
        }
        if Instant::now() >= deadline {
            panic!(
                "timed out waiting for the tmux buffer; screen:\n{}",
                session.capture()
            );
        }
        std::thread::sleep(POLL);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "real-terminal tmux smoke test; run with cargo test --test tmux -- --ignored"]
async fn gruvbox_dark_paints_the_themed_background() {
    if !tmux_available() {
        eprintln!("tmux is not installed; skipping the theme smoke test");
        return;
    }
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.write_config(&server, "theme = \"gruvbox-dark\"");
    seed_chat(&env.database());

    let session = Session::start(&env.script());
    session.wait_for("Enter open");
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let screen = session.capture_colours();
        if screen.contains("48;2;40;40;40") {
            break;
        }
        if Instant::now() >= deadline {
            panic!("the gruvbox background escape is missing; screen:\n{screen}");
        }
        std::thread::sleep(POLL);
    }
}
