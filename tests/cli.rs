//! Command-line surface tests: run the compiled binary for clap wiring that unit
//! tests cannot reach. HTTP is answered by wiremock; no test needs a real key.

use std::fs::File;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use open_prompts::storage::{Outcome, Role, Store};
use tempfile::TempDir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// A key no test's output may print.
const SECRET: &str = "sk-test-secret-0123456789";

struct TestEnv {
    directory: TempDir,
    config_dir: PathBuf,
    data_dir: PathBuf,
    config_file: PathBuf,
}

impl TestEnv {
    fn new() -> TestEnv {
        let directory = tempfile::tempdir()
            .unwrap_or_else(|error| panic!("failed to create a temp dir: {error}"));
        let config_dir = directory.path().join("config");
        let config_home = config_dir.join("open-prompts");
        let data_dir = directory.path().join("data");
        std::fs::create_dir_all(&config_home)
            .unwrap_or_else(|error| panic!("failed to create the config dir: {error}"));
        TestEnv {
            config_file: config_home.join("config.toml"),
            config_dir,
            data_dir,
            directory,
        }
    }

    fn point_at(&self, server: &MockServer) {
        let config = format!(
            "[providers.anthropic]\nbase_url = \"{}\"\napi_key = \"{SECRET}\"\n",
            server.uri()
        );
        self.write_config(&config);
    }

    fn write_config(&self, config: &str) {
        std::fs::write(&self.config_file, config)
            .unwrap_or_else(|error| panic!("failed to write the config: {error}"));
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_open-prompts"));
        command
            .env_clear()
            .env("OPEN_PROMPTS_CONFIG", &self.config_file)
            .env("XDG_CONFIG_HOME", &self.config_dir)
            .env("XDG_DATA_HOME", &self.data_dir)
            .env("HOME", self.directory.path())
            .env("USERPROFILE", self.directory.path());
        command
    }

    fn database(&self) -> PathBuf {
        self.data_dir.join("open-prompts").join("chats.db")
    }
}

fn stdout_of(command: &mut Command) -> String {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("failed to run open-prompts: {error}"));
    assert!(
        output.status.success(),
        "open-prompts failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

async fn text_server() -> MockServer {
    let fixture = include_str!("fixtures/sse/anthropic_text.txt");
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(fixture.as_bytes(), "text/event-stream"),
        )
        .mount(&server)
        .await;
    server
}

#[test]
fn version_flag_prints_the_package_version() {
    let output = Command::new(env!("CARGO_BIN_EXE_open-prompts"))
        .arg("--version")
        .output()
        .unwrap_or_else(|error| panic!("failed to run open-prompts: {error}"));

    assert!(
        output.status.success(),
        "open-prompts --version failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("open-prompts {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn startup_fails_on_an_unknown_provider_type() {
    let directory =
        tempfile::tempdir().unwrap_or_else(|error| panic!("failed to create a temp dir: {error}"));
    let config_file = directory.path().join("config.toml");
    std::fs::write(&config_file, "[providers.anthropic]\ntype = \"bogus\"\n")
        .unwrap_or_else(|error| panic!("failed to write the config: {error}"));

    let output = Command::new(env!("CARGO_BIN_EXE_open-prompts"))
        .env_clear()
        .env("OPEN_PROMPTS_CONFIG", &config_file)
        .env("HOME", directory.path())
        .env("USERPROFILE", directory.path())
        .output()
        .unwrap_or_else(|error| panic!("failed to run open-prompts: {error}"));

    assert!(!output.status.success(), "startup should fail");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("provider `anthropic`"),
        "unexpected stderr: {stderr}"
    );
    assert!(stderr.contains("bogus"), "unexpected stderr: {stderr}");
}

#[test]
fn bench_startup_cannot_be_combined_with_a_subcommand() {
    let output = Command::new(env!("CARGO_BIN_EXE_open-prompts"))
        .args(["--bench-startup", "providers"])
        .output()
        .unwrap_or_else(|error| panic!("failed to run open-prompts: {error}"));

    assert!(
        !output.status.success(),
        "--bench-startup with a subcommand should fail"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--bench-startup runs the TUI and cannot be combined with a subcommand"),
        "unexpected stderr: {stderr}"
    );
}

#[test]
fn help_flag_prints_usage() {
    let output = Command::new(env!("CARGO_BIN_EXE_open-prompts"))
        .arg("--help")
        .output()
        .unwrap_or_else(|error| panic!("failed to run open-prompts: {error}"));

    assert!(
        output.status.success(),
        "open-prompts --help failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Usage"), "unexpected help output: {stdout}");
}

#[tokio::test]
async fn ask_dry_run_prints_the_masked_request_without_sending() {
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.point_at(&server);

    let mut command = env.command();
    command.args([
        "ask",
        "-m",
        "anthropic:claude-opus-5-5",
        "--dry-run",
        "hello",
    ]);
    let stdout = stdout_of(&mut command);

    assert!(stdout.contains(&format!("POST {}/v1/messages", server.uri())));
    assert!(stdout.contains("\"text\": \"hello\""));
    assert!(stdout.contains("x-api-key: sk-tes…6789"));
    assert!(!stdout.contains(SECRET), "the key leaked: {stdout}");
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty(),
        "dry-run must not send a request"
    );
}

#[tokio::test]
async fn ask_dry_run_uses_the_provider_default_params() {
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.point_at(&server);

    let mut command = env.command();
    command.args([
        "ask",
        "-m",
        "anthropic:claude-opus-5-5",
        "--dry-run",
        "hello",
    ]);
    let stdout = stdout_of(&mut command);
    assert!(
        stdout.contains("\"max_tokens\": 16000"),
        "the default params are missing: {stdout}"
    );

    let mut command = env.command();
    command.args([
        "ask",
        "-m",
        "anthropic:claude-opus-5-5",
        "-p",
        "{\"max_tokens\": 5}",
        "--dry-run",
        "hello",
    ]);
    let stdout = stdout_of(&mut command);
    assert!(
        stdout.contains("\"max_tokens\": 5"),
        "`-p` did not override the default: {stdout}"
    );
    assert!(!stdout.contains("16000"), "the default leaked: {stdout}");
}

#[tokio::test]
async fn ask_dry_run_keeps_default_params_table_key_order() {
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.write_config(&format!(
        "[providers.anthropic]\nbase_url = \"{}\"\napi_key = \"{SECRET}\"\n\
         default_params = {{ thinking = {{ type = \"enabled\", budget_tokens = 4000 }} }}\n",
        server.uri()
    ));

    let mut command = env.command();
    command.args([
        "ask",
        "-m",
        "anthropic:claude-opus-5-5",
        "--dry-run",
        "hello",
    ]);
    let stdout = stdout_of(&mut command);
    let type_pos = stdout
        .find("\"type\": \"enabled\"")
        .unwrap_or_else(|| panic!("the thinking type is missing: {stdout}"));
    let budget_pos = stdout
        .find("\"budget_tokens\": 4000")
        .unwrap_or_else(|| panic!("the thinking budget is missing: {stdout}"));
    assert!(
        type_pos < budget_pos,
        "default_params did not keep the TOML key order: {stdout}"
    );
}

#[tokio::test]
async fn ask_reads_the_prompt_from_stdin() {
    let server = MockServer::start().await;
    let env = TestEnv::new();
    env.point_at(&server);
    let prompt_file = env.directory.path().join("prompt.txt");
    std::fs::write(&prompt_file, "piped prompt")
        .unwrap_or_else(|error| panic!("failed to write the prompt: {error}"));
    let stdin = File::open(&prompt_file)
        .unwrap_or_else(|error| panic!("failed to open the prompt: {error}"));

    let mut command = env.command();
    command
        .args(["ask", "-m", "anthropic:claude-opus-5-5", "--dry-run"])
        .stdin(Stdio::from(stdin));
    let stdout = stdout_of(&mut command);
    assert!(stdout.contains("\"text\": \"piped prompt\""));
}

#[tokio::test]
async fn ask_without_save_streams_and_writes_no_chat() {
    let server = text_server().await;
    let env = TestEnv::new();
    env.point_at(&server);

    let stdout =
        stdout_of(
            env.command()
                .args(["ask", "-m", "anthropic:claude-opus-5-5", "say hello"]),
        );
    assert!(
        stdout.contains("Hello, world"),
        "unexpected stdout: {stdout}"
    );
    assert!(
        !env.database().exists(),
        "an unsaved ask must not create the database"
    );
}

#[tokio::test]
async fn ask_save_persists_the_chat_messages_and_exchange() {
    let server = text_server().await;
    let env = TestEnv::new();
    env.point_at(&server);

    let mut command = env.command();
    command.args([
        "ask",
        "-m",
        "anthropic:claude-opus-5-5",
        "--save",
        "say hello",
    ]);
    let stdout = stdout_of(&mut command);
    assert!(
        stdout.contains("Hello, world"),
        "unexpected stdout: {stdout}"
    );

    let store = Store::open(&env.database())
        .unwrap_or_else(|error| panic!("failed to open the saved database: {error}"));
    let chats = store
        .list_chats()
        .unwrap_or_else(|error| panic!("failed to list chats: {error}"));
    assert_eq!(chats.len(), 1);
    let messages = store
        .messages(chats[0].id)
        .unwrap_or_else(|error| panic!("failed to load messages: {error}"));
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, Role::User);
    assert_eq!(messages[0].content, "say hello");
    assert_eq!(messages[1].role, Role::Assistant);
    assert!(messages[1].content.contains("Hello, world"));

    let exchanges = store
        .list_exchanges(chats[0].id)
        .unwrap_or_else(|error| panic!("failed to list exchanges: {error}"));
    assert_eq!(exchanges.len(), 1);
    assert_eq!(exchanges[0].outcome, Some(Outcome::Ok));
    let exchange = store
        .exchange(exchanges[0].id)
        .unwrap_or_else(|error| panic!("failed to load exchange: {error}"))
        .unwrap_or_else(|| panic!("the exchange is missing"));
    assert!(!exchange.request.contains(SECRET), "the key leaked");
    assert!(
        exchange
            .response_raw
            .unwrap_or_default()
            .contains("message_stop")
    );
}

#[test]
fn init_force_replaces_a_broken_config() {
    let env = TestEnv::new();
    env.write_config("this is not TOML ===");

    let stdout = stdout_of(env.command().args(["init", "--force"]));
    assert!(
        stdout.contains("config.toml"),
        "unexpected stdout: {stdout}"
    );
    let config = std::fs::read_to_string(&env.config_file)
        .unwrap_or_else(|error| panic!("failed to read the config: {error}"));
    assert!(config.contains("[settings]"), "unexpected config: {config}");
    assert!(
        env.config_dir
            .join("open-prompts")
            .join("prompts")
            .join("default.md")
            .exists(),
        "init must create the default prompt"
    );
}

#[tokio::test]
async fn chats_and_export_show_a_saved_chat() {
    let server = text_server().await;
    let env = TestEnv::new();
    env.point_at(&server);
    stdout_of(env.command().args([
        "ask",
        "-m",
        "anthropic:claude-opus-5-5",
        "--save",
        "say hello",
    ]));

    let chats = stdout_of(env.command().args(["chats"]));
    assert!(chats.contains("say hello"), "unexpected chats: {chats}");
    assert!(chats.contains("anthropic:claude-opus-5-5"));

    let markdown = stdout_of(env.command().args(["export", "1"]));
    assert!(markdown.contains("# say hello"));
    assert!(markdown.contains("Hello, world"));

    let json = stdout_of(env.command().args(["export", "1", "--json"]));
    assert!(json.contains("\"title\": \"say hello\""));
    assert!(!json.contains(SECRET), "the key leaked: {json}");
}

#[tokio::test]
async fn providers_never_prints_a_key_value() {
    let env = TestEnv::new();
    env.write_config(&format!("[providers.anthropic]\napi_key = \"{SECRET}\"\n"));

    let stdout = stdout_of(env.command().args(["providers"]));
    assert!(
        stdout.starts_with("PROVIDER"),
        "unexpected output: {stdout}"
    );
    assert!(stdout.contains("anthropic"));
    assert!(stdout.contains("ready"));
    assert!(!stdout.contains(SECRET), "the key leaked: {stdout}");
}

#[tokio::test]
async fn log_prints_the_masked_exchange() {
    let server = text_server().await;
    let env = TestEnv::new();
    env.point_at(&server);

    stdout_of(env.command().args([
        "ask",
        "-m",
        "anthropic:claude-opus-5-5",
        "--save",
        "say hello",
    ]));
    let stdout = stdout_of(env.command().args(["log", "1", "--exchange", "1", "--raw"]));

    assert!(stdout.contains("\"url\""), "unexpected log: {stdout}");
    assert!(stdout.contains("sk-tes…6789"), "unexpected log: {stdout}");
    assert!(!stdout.contains(SECRET), "the key leaked: {stdout}");
    assert!(
        stdout.contains("event: message_stop"),
        "unexpected log: {stdout}"
    );
    assert!(
        !stdout.contains("Some("),
        "log must print plain values: {stdout}"
    );

    let list = stdout_of(env.command().args(["log", "1"]));
    assert!(list.contains("say hello"), "unexpected log list: {list}");
    assert!(
        !list.contains("Some("),
        "the list must print plain values: {list}"
    );
    let line = list.lines().next().unwrap_or_default();
    assert!(
        line.split('\t').any(is_local_time),
        "the list has no start time: {line}"
    );
}

/// Whether a column looks like the `YYYY-MM-DD HH:MM:SS` of a local time.
fn is_local_time(column: &str) -> bool {
    let bytes = column.as_bytes();
    if bytes.len() != 19 {
        return false;
    }
    for (index, byte) in bytes.iter().enumerate() {
        let matches = match index {
            4 | 7 => *byte == b'-',
            10 => *byte == b' ',
            13 | 16 => *byte == b':',
            _ => byte.is_ascii_digit(),
        };
        if !matches {
            return false;
        }
    }
    true
}

#[tokio::test]
async fn models_lists_live_ids() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{"id": "claude-opus-5-5"}, {"id": "claude-haiku-5-5"}]
        })))
        .mount(&server)
        .await;
    let env = TestEnv::new();
    env.point_at(&server);

    let stdout = stdout_of(env.command().args(["models", "anthropic"]));
    assert!(stdout.contains("claude-opus-5-5"));
    assert!(stdout.contains("claude-haiku-5-5"));
    assert!(!stdout.contains(SECRET), "the key leaked: {stdout}");
}

#[tokio::test]
async fn models_exits_nonzero_when_a_provider_fails_and_lists_the_others() {
    let failing = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(500).set_body_string("down"))
        .mount(&failing)
        .await;
    let healthy = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": [{"id": "gpt-test"}]
        })))
        .mount(&healthy)
        .await;
    let env = TestEnv::new();
    env.write_config(&format!(
        "[providers.anthropic]\nbase_url = \"{}\"\napi_key = \"{SECRET}\"\n\
         [providers.deepseek]\nenabled = false\n\
         [providers.gemini]\nenabled = false\n\
         [providers.ollama]\nenabled = false\n\
         [providers.openai]\nbase_url = \"{}/v1\"\napi_key = \"{SECRET}\"\n",
        failing.uri(),
        healthy.uri()
    ));

    let output = env
        .command()
        .args(["models"])
        .output()
        .unwrap_or_else(|error| panic!("failed to run open-prompts: {error}"));
    assert!(!output.status.success(), "models must exit nonzero");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stdout.contains("openai:"),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("gpt-test"),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stderr.contains("anthropic:\n  HTTP 500: down"),
        "stderr: {stderr}"
    );
    let combined = format!("{stdout}{stderr}");
    assert_eq!(
        combined.matches("anthropic").count(),
        1,
        "the failing provider was printed more than once: {combined}"
    );
}

#[tokio::test]
async fn ask_exits_nonzero_on_a_provider_error_event_on_a_new_line() {
    let body = concat!(
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"partial\"}}\n\n",
        "event: error\n",
        "data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n",
    );
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "text/event-stream"))
        .mount(&server)
        .await;
    let env = TestEnv::new();
    env.point_at(&server);

    let output = env
        .command()
        .args(["ask", "-m", "anthropic:claude-opus-5-5", "hi"])
        .output()
        .unwrap_or_else(|error| panic!("failed to run open-prompts: {error}"));

    assert!(
        !output.status.success(),
        "a provider error event must exit nonzero"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stdout, "partial\n");
    assert!(
        stderr.contains("overloaded_error"),
        "unexpected stderr: {stderr}"
    );
}
