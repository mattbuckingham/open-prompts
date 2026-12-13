//! Real-terminal smoke tests: the built binary in a detached tmux session,
//! against a mock provider.
//!
//! Ignored by default. Run them with:
//!
//!     cargo test --locked --test tmux -- --ignored
//!
//! They skip with a printed message when `tmux` is not installed.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use open_prompts::storage::{NewChat, Store};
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

/// Quote a value for `/bin/sh -c`.
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// Isolated XDG directories and a config file.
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

    /// Run this script as `$EDITOR` instead of the user's editor.
    fn use_editor(&mut self, script: &Path) {
        self.editor = Some(script.to_path_buf());
    }

    fn point_at(&self, server: &MockServer) {
        let config = format!(
            "[providers.anthropic]\nbase_url = \"{}\"\napi_key = \"test-key-0123456789\"\n",
            server.uri()
        );
        if let Err(error) = std::fs::write(&self.config_file, config) {
            panic!("failed to write the config: {error}");
        }
    }

    fn database(&self) -> PathBuf {
        self.data_home.join("open-prompts").join("chats.db")
    }

    /// The shell command a tmux pane runs: the app, its exit status, then a
    /// sleep so the pane survives the exit and the test can read its output.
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

/// One detached tmux session. Dropping it kills the session.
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
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["kill-session", "-t", &self.name])
            .output();
    }
}

/// Seed one chat so the app opens straight into it.
fn seed_chat(database: &Path) {
    let mut store = match Store::open(database) {
        Ok(store) => store,
        Err(error) => panic!("failed to open the seed database: {error}"),
    };
    store
        .create_chat(&NewChat {
            title: "Smoke chat".to_string(),
            provider: "anthropic".to_string(),
            model: "claude-opus-5-5".to_string(),
            ..NewChat::default()
        })
        .unwrap_or_else(|error| panic!("failed to create the seed chat: {error}"));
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

    let screen = session.wait_for("Enter open");
    assert!(screen.contains("open-prompts"), "screen:\n{screen}");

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
