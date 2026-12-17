//! Clipboard routes: native tools, tmux and OSC 52, with per-route results.
//! Planning is pure; tools run on a blocking thread and OSC 52 is written between frames.

use std::env;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{ChildStdin, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::config::{ClipboardMode, Settings};

const TOOL_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const OSC52_TOO_LONG: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClipboardEnv {
    pub(crate) wayland_display: bool,
    pub(crate) display: bool,
    pub(crate) tmux: bool,
    pub(crate) ssh: bool,
    pub(crate) macos: bool,
    pub(crate) has_wl_copy: bool,
    pub(crate) has_xclip: bool,
    pub(crate) has_xsel: bool,
    pub(crate) has_pbcopy: bool,
    pub(crate) has_tmux: bool,
}

impl ClipboardEnv {
    pub(crate) fn detect() -> ClipboardEnv {
        ClipboardEnv {
            wayland_display: env_set("WAYLAND_DISPLAY"),
            display: env_set("DISPLAY"),
            tmux: env_set("TMUX"),
            ssh: env_set("SSH_TTY") || env_set("SSH_CONNECTION"),
            macos: cfg!(target_os = "macos"),
            has_wl_copy: on_path("wl-copy"),
            has_xclip: on_path("xclip"),
            has_xsel: on_path("xsel"),
            has_pbcopy: on_path("pbcopy"),
            has_tmux: on_path("tmux"),
        }
    }

    #[cfg(test)]
    pub(crate) fn none() -> ClipboardEnv {
        ClipboardEnv {
            wayland_display: false,
            display: false,
            tmux: false,
            ssh: false,
            macos: false,
            has_wl_copy: false,
            has_xclip: false,
            has_xsel: false,
            has_pbcopy: false,
            has_tmux: false,
        }
    }
}

fn env_set(name: &str) -> bool {
    env::var_os(name).is_some_and(|value| !value.is_empty())
}

fn on_path(name: &str) -> bool {
    let Some(path) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path).any(|directory| {
        directory.join(name).is_file()
            || (cfg!(windows) && directory.join(format!("{name}.exe")).is_file())
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Route {
    Command { argv: Vec<String> },
    Tmux,
    Osc52,
}

impl Route {
    fn label(&self) -> String {
        match self {
            Route::Command { argv } => argv
                .first()
                .and_then(|program| Path::new(program).file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "command".to_string()),
            Route::Tmux => "tmux".to_string(),
            Route::Osc52 => "OSC 52".to_string(),
        }
    }
}

pub(crate) fn plan(env: &ClipboardEnv, settings: &Settings) -> Vec<Route> {
    match settings.clipboard {
        ClipboardMode::Auto => {
            let mut routes = Vec::new();
            if let Some(native) = native_route(env) {
                routes.push(native);
            }
            routes.push(terminal_route(env));
            routes
        }
        ClipboardMode::Osc52 => vec![terminal_route(env)],
        ClipboardMode::Command => match &settings.clipboard_command {
            Some(argv) if !argv.is_empty() => vec![Route::Command { argv: argv.clone() }],
            _ => Vec::new(),
        },
    }
}

fn native_route(env: &ClipboardEnv) -> Option<Route> {
    // Over SSH a native tool would copy on the remote machine unless forwarding is set.
    if env.ssh && !env.wayland_display && !env.display {
        return None;
    }
    if env.wayland_display && env.has_wl_copy {
        return Some(string_command(&[
            "wl-copy",
            "--type",
            "text/plain;charset=utf-8",
        ]));
    }
    if env.display && env.has_xclip {
        return Some(string_command(&["xclip", "-selection", "clipboard", "-in"]));
    }
    if env.display && env.has_xsel {
        return Some(string_command(&["xsel", "--clipboard", "--input"]));
    }
    if env.macos && env.has_pbcopy {
        return Some(string_command(&["pbcopy"]));
    }
    None
}

fn terminal_route(env: &ClipboardEnv) -> Route {
    if env.tmux && env.has_tmux {
        Route::Tmux
    } else {
        Route::Osc52
    }
}

fn string_command(parts: &[&str]) -> Route {
    Route::Command {
        argv: parts.iter().map(|part| part.to_string()).collect(),
    }
}

pub(crate) fn describe(routes: &[Route]) -> String {
    let labels: Vec<String> = routes.iter().map(Route::label).collect();
    match labels.as_slice() {
        [] => "none".to_string(),
        [only] => only.clone(),
        [first, rest @ ..] => format!("{first}, then {}", rest.join(", then ")),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RouteOutcome {
    pub(crate) route: Route,
    pub(crate) result: Result<(), String>,
}

#[derive(Debug)]
pub(crate) enum CopyStep {
    Done(RouteOutcome),
    Osc52,
}

/// Work that still needs the UI loop's terminal writer for its OSC 52 steps.
#[derive(Debug)]
pub(crate) struct PendingCopy {
    pub(crate) text: String,
    pub(crate) steps: Vec<CopyStep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CopyReport {
    pub(crate) char_count: usize,
    pub(crate) outcomes: Vec<RouteOutcome>,
}

/// Runs command and tmux routes (blocking); OSC 52 steps wait for the terminal.
pub(crate) fn run_processes(text: &str, routes: &[Route]) -> PendingCopy {
    let mut steps = Vec::new();
    for route in routes {
        match route {
            Route::Command { argv } => {
                let result = run_process(argv, text);
                steps.push(CopyStep::Done(RouteOutcome {
                    route: route.clone(),
                    result,
                }));
            }
            Route::Tmux => {
                let result = run_tmux(text);
                let failed = result.is_err();
                steps.push(CopyStep::Done(RouteOutcome {
                    route: route.clone(),
                    result,
                }));
                if failed {
                    steps.push(CopyStep::Osc52);
                }
            }
            Route::Osc52 => steps.push(CopyStep::Osc52),
        }
    }
    PendingCopy {
        text: text.to_string(),
        steps,
    }
}

pub(crate) fn complete(
    pending: PendingCopy,
    write_terminal: &mut dyn FnMut(&str) -> io::Result<()>,
) -> CopyReport {
    let char_count = pending.text.chars().count();
    let mut outcomes = Vec::new();
    let mut sequence: Option<String> = None;
    for step in pending.steps {
        match step {
            CopyStep::Done(outcome) => outcomes.push(outcome),
            CopyStep::Osc52 => {
                let sequence = sequence.get_or_insert_with(|| osc52(&pending.text));
                let result = write_terminal(sequence).map_err(|error| error.to_string());
                outcomes.push(RouteOutcome {
                    route: Route::Osc52,
                    result,
                });
            }
        }
    }
    CopyReport {
        char_count,
        outcomes,
    }
}

fn run_process(argv: &[String], text: &str) -> Result<(), String> {
    let Some((program, args)) = argv.split_first() else {
        return Err("missing program".to_string());
    };
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "not found".to_string(),
        _ => error.to_string(),
    })?;
    let writer = spawn_stdin_writer(child.stdin.take(), text.to_string());
    let status = wait_for_exit(&mut child)?;
    let write_error = writer.join().ok().and_then(|result| result.err());
    if !status.success() {
        return Err(status_reason(&status));
    }
    match write_error {
        Some(error) => Err(error.to_string()),
        None => Ok(()),
    }
}

fn spawn_stdin_writer(
    stdin: Option<ChildStdin>,
    text: String,
) -> thread::JoinHandle<io::Result<()>> {
    thread::spawn(move || match stdin {
        Some(mut stdin) => stdin.write_all(text.as_bytes()),
        None => Ok(()),
    })
}

fn wait_for_exit(child: &mut std::process::Child) -> Result<std::process::ExitStatus, String> {
    let deadline = Instant::now() + TOOL_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error.to_string());
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("timed out after {} s", TOOL_TIMEOUT.as_secs()));
        }
        thread::sleep(POLL_INTERVAL);
    }
}

fn status_reason(status: &std::process::ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("status {code}"),
        None => "terminated by signal".to_string(),
    }
}

fn run_tmux(text: &str) -> Result<(), String> {
    let argv = vec![
        "tmux".to_string(),
        "load-buffer".to_string(),
        "-w".to_string(),
        "-".to_string(),
    ];
    run_process(&argv, text).map_err(tmux_reason)
}

fn tmux_reason(reason: String) -> String {
    if !reason.starts_with("status ") {
        return reason;
    }
    match tmux_version() {
        Some(version) => format!("{reason}; {version} needs tmux 3.2+"),
        None => format!("{reason}; needs tmux 3.2+"),
    }
}

fn tmux_version() -> Option<String> {
    let mut child = Command::new("tmux")
        .arg("-V")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let status = wait_for_exit(&mut child).ok()?;
    if !status.success() {
        return None;
    }
    let mut text = String::new();
    stdout.read_to_string(&mut text).ok()?;
    let version = text.trim().to_string();
    (!version.is_empty()).then_some(version)
}

fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", STANDARD.encode(text))
}

pub(crate) fn status_line(report: &CopyReport) -> String {
    if report.outcomes.is_empty() {
        return "Cannot copy: no clipboard route is available".to_string();
    }
    let count = format_characters(report.char_count);
    let commands: Vec<&RouteOutcome> = report
        .outcomes
        .iter()
        .filter(|outcome| matches!(outcome.route, Route::Command { .. }))
        .collect();
    let terminals: Vec<&RouteOutcome> = report
        .outcomes
        .iter()
        .filter(|outcome| matches!(outcome.route, Route::Tmux | Route::Osc52))
        .collect();
    let command_ok = commands.iter().find(|outcome| outcome.result.is_ok());
    let terminal_ok = terminals.iter().find(|outcome| outcome.result.is_ok());
    if let Some(command) = command_ok {
        let label = command.route.label();
        return match terminal_ok {
            Some(terminal) => format!("Copied {count} ({label} + {})", terminal.route.label()),
            None => format!("Copied {count} ({label})"),
        };
    }
    let failures: Vec<String> = report
        .outcomes
        .iter()
        .filter_map(|outcome| match &outcome.result {
            Ok(()) => None,
            Err(reason) => Some(format!("{} failed ({reason})", outcome.route.label())),
        })
        .collect();
    if let Some(terminal) = terminal_ok {
        let label = terminal.route.label();
        if failures.is_empty() {
            let mut status = format!(
                "Sent {count} to the terminal ({label}), which may ignore it: F1 › Copying"
            );
            if report.char_count > OSC52_TOO_LONG {
                status.push_str(" (may be too long for OSC 52)");
            }
            return status;
        }
        return format!(
            "{}; sent to the terminal ({label}) instead",
            failures.join("; ")
        );
    }
    format!("Cannot copy: {}", failures.join("; "))
}

pub(crate) fn prefixed_status(status: String, selection: bool) -> String {
    if selection {
        format!("Selection: {status}")
    } else {
        status
    }
}

fn format_characters(count: usize) -> String {
    let digits = super::view::format_tokens(u64::try_from(count).unwrap_or(u64::MAX));
    if count == 1 {
        format!("{digits} character")
    } else {
        format!("{digits} characters")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_for(mode: ClipboardMode) -> Settings {
        let mut settings = Settings::with_defaults(Path::new("/cfg"));
        settings.clipboard = mode;
        settings
    }

    fn env() -> ClipboardEnv {
        ClipboardEnv::none()
    }

    fn command(argv: &[&str]) -> Route {
        Route::Command {
            argv: argv.iter().map(|part| part.to_string()).collect(),
        }
    }

    fn outcome(route: Route, result: Result<(), &str>) -> RouteOutcome {
        RouteOutcome {
            route,
            result: result.map_err(str::to_string),
        }
    }

    #[test]
    fn wayland_plans_wl_copy_and_osc52() {
        let env = ClipboardEnv {
            wayland_display: true,
            has_wl_copy: true,
            ..ClipboardEnv::none()
        };
        assert_eq!(
            plan(&env, &settings_for(ClipboardMode::Auto)),
            vec![
                command(&["wl-copy", "--type", "text/plain;charset=utf-8"]),
                Route::Osc52,
            ]
        );
    }

    #[test]
    fn x11_plans_the_first_x11_tool_found() {
        let only_xsel = ClipboardEnv {
            display: true,
            has_xsel: true,
            ..ClipboardEnv::none()
        };
        assert_eq!(
            plan(&only_xsel, &settings_for(ClipboardMode::Auto)),
            vec![command(&["xsel", "--clipboard", "--input"]), Route::Osc52]
        );

        let both = ClipboardEnv {
            display: true,
            has_xclip: true,
            has_xsel: true,
            ..ClipboardEnv::none()
        };
        assert_eq!(
            plan(&both, &settings_for(ClipboardMode::Auto)),
            vec![
                command(&["xclip", "-selection", "clipboard", "-in"]),
                Route::Osc52,
            ]
        );
    }

    #[test]
    fn wayland_wins_when_both_display_variables_are_set() {
        let env = ClipboardEnv {
            wayland_display: true,
            display: true,
            has_wl_copy: true,
            has_xclip: true,
            ..ClipboardEnv::none()
        };
        assert_eq!(
            plan(&env, &settings_for(ClipboardMode::Auto))[0],
            command(&["wl-copy", "--type", "text/plain;charset=utf-8"])
        );
    }

    #[test]
    fn ssh_without_a_display_uses_only_the_terminal_route() {
        let env = ClipboardEnv {
            ssh: true,
            has_wl_copy: true,
            has_xclip: true,
            ..ClipboardEnv::none()
        };
        assert_eq!(
            plan(&env, &settings_for(ClipboardMode::Auto)),
            vec![Route::Osc52]
        );
    }

    #[test]
    fn ssh_with_x_forwarding_may_use_a_native_tool() {
        let env = ClipboardEnv {
            ssh: true,
            display: true,
            has_xclip: true,
            ..ClipboardEnv::none()
        };
        assert_eq!(
            plan(&env, &settings_for(ClipboardMode::Auto)),
            vec![
                command(&["xclip", "-selection", "clipboard", "-in"]),
                Route::Osc52,
            ]
        );
    }

    #[test]
    fn inside_tmux_a_native_tool_is_followed_by_tmux() {
        let env = ClipboardEnv {
            wayland_display: true,
            tmux: true,
            has_wl_copy: true,
            has_tmux: true,
            ..ClipboardEnv::none()
        };
        assert_eq!(
            plan(&env, &settings_for(ClipboardMode::Auto)),
            vec![
                command(&["wl-copy", "--type", "text/plain;charset=utf-8"]),
                Route::Tmux,
            ]
        );
    }

    #[test]
    fn no_tools_and_no_display_plans_osc52_only() {
        assert_eq!(
            plan(&env(), &settings_for(ClipboardMode::Auto)),
            vec![Route::Osc52]
        );
    }

    #[test]
    fn osc52_mode_plans_only_the_terminal_route() {
        let tmux_env = ClipboardEnv {
            wayland_display: true,
            tmux: true,
            has_wl_copy: true,
            has_tmux: true,
            ..ClipboardEnv::none()
        };
        assert_eq!(
            plan(&tmux_env, &settings_for(ClipboardMode::Osc52)),
            vec![Route::Tmux]
        );
        assert_eq!(
            plan(&env(), &settings_for(ClipboardMode::Osc52)),
            vec![Route::Osc52]
        );
    }

    #[test]
    fn command_mode_plans_only_the_configured_command() {
        let mut settings = settings_for(ClipboardMode::Command);
        settings.clipboard_command = Some(vec!["fake".to_string(), "--flag".to_string()]);
        let env = ClipboardEnv {
            wayland_display: true,
            has_wl_copy: true,
            ..ClipboardEnv::none()
        };
        assert_eq!(plan(&env, &settings), vec![command(&["fake", "--flag"])]);
        assert_eq!(
            plan(&env, &settings_for(ClipboardMode::Command)),
            Vec::new()
        );
    }

    #[test]
    fn describe_names_each_route_in_order() {
        assert_eq!(describe(&[]), "none");
        assert_eq!(describe(&[Route::Osc52]), "OSC 52");
        assert_eq!(
            describe(&[
                command(&["wl-copy", "--type", "text/plain;charset=utf-8"]),
                Route::Tmux,
            ]),
            "wl-copy, then tmux"
        );
    }

    #[test]
    fn osc52_complete_writes_one_sequence_with_the_text() {
        let pending = PendingCopy {
            text: "hi".to_string(),
            steps: vec![CopyStep::Osc52],
        };
        let mut written = Vec::new();
        let report = complete(pending, &mut |sequence| {
            written.push(sequence.to_string());
            Ok(())
        });
        assert_eq!(written, vec!["\x1b]52;c;aGk=\x07".to_string()]);
        assert_eq!(report.char_count, 2);
        assert_eq!(report.outcomes.len(), 1);
        assert!(report.outcomes[0].result.is_ok());
    }

    #[test]
    fn tmux_failure_falls_back_to_osc52_in_the_report() {
        let pending = PendingCopy {
            text: "hi".to_string(),
            steps: vec![
                CopyStep::Done(outcome(
                    Route::Tmux,
                    Err("status 1; tmux 3.0a needs tmux 3.2+"),
                )),
                CopyStep::Osc52,
            ],
        };
        let mut written = 0;
        let report = complete(pending, &mut |_| {
            written += 1;
            Ok(())
        });
        assert_eq!(written, 1);
        assert_eq!(
            status_line(&report),
            "tmux failed (status 1; tmux 3.0a needs tmux 3.2+); sent to the terminal (OSC 52) instead"
        );
    }

    #[test]
    fn status_for_native_and_terminal_success() {
        let report = CopyReport {
            char_count: 1234,
            outcomes: vec![
                outcome(
                    command(&["wl-copy", "--type", "text/plain;charset=utf-8"]),
                    Ok(()),
                ),
                outcome(Route::Osc52, Ok(())),
            ],
        };
        assert_eq!(
            status_line(&report),
            "Copied 1,234 characters (wl-copy + OSC 52)"
        );
    }

    #[test]
    fn status_for_command_mode_success() {
        let report = CopyReport {
            char_count: 5,
            outcomes: vec![outcome(command(&["/tmp/fake"]), Ok(()))],
        };
        assert_eq!(status_line(&report), "Copied 5 characters (fake)");

        let one = CopyReport {
            char_count: 1,
            outcomes: vec![outcome(command(&["fake"]), Ok(()))],
        };
        assert_eq!(status_line(&one), "Copied 1 character (fake)");
    }

    #[test]
    fn status_for_terminal_only_success_never_says_copied() {
        let report = CopyReport {
            char_count: 1234,
            outcomes: vec![outcome(Route::Osc52, Ok(()))],
        };
        let status = status_line(&report);
        assert!(status.starts_with("Sent 1,234 characters to the terminal (OSC 52)"));
        assert!(status.contains("which may ignore it: F1 › Copying"));
        assert!(!status.contains("Copied"));
    }

    #[test]
    fn status_for_a_failed_tool_then_terminal_success() {
        let report = CopyReport {
            char_count: 1234,
            outcomes: vec![
                outcome(command(&["wl-copy"]), Err("status 1")),
                outcome(Route::Osc52, Ok(())),
            ],
        };
        assert_eq!(
            status_line(&report),
            "wl-copy failed (status 1); sent to the terminal (OSC 52) instead"
        );
    }

    #[test]
    fn status_for_every_route_failing_names_each_reason() {
        let report = CopyReport {
            char_count: 5,
            outcomes: vec![
                outcome(command(&["wl-copy"]), Err("status 1")),
                outcome(Route::Osc52, Err("write failed")),
            ],
        };
        assert_eq!(
            status_line(&report),
            "Cannot copy: wl-copy failed (status 1); OSC 52 failed (write failed)"
        );
    }

    #[test]
    fn status_warns_when_a_long_text_has_only_osc52() {
        let terminal_only = CopyReport {
            char_count: 100_001,
            outcomes: vec![outcome(Route::Osc52, Ok(()))],
        };
        assert!(status_line(&terminal_only).contains("may be too long for OSC 52"));

        let with_native = CopyReport {
            char_count: 100_001,
            outcomes: vec![
                outcome(command(&["wl-copy"]), Ok(())),
                outcome(Route::Osc52, Ok(())),
            ],
        };
        assert!(!status_line(&with_native).contains("may be too long for OSC 52"));
    }

    #[test]
    fn a_tmux_failure_with_a_reason_other_than_status_keeps_its_reason() {
        assert_eq!(tmux_reason("not found".to_string()), "not found");
        assert_eq!(
            tmux_reason("timed out after 2 s".to_string()),
            "timed out after 2 s"
        );
    }

    #[test]
    fn status_with_no_routes_says_it_cannot_copy() {
        let report = CopyReport {
            char_count: 5,
            outcomes: Vec::new(),
        };
        assert_eq!(
            status_line(&report),
            "Cannot copy: no clipboard route is available"
        );
    }

    #[test]
    fn the_sequence_carries_base64_between_the_osc_markers() {
        assert_eq!(osc52("hi"), "\x1b]52;c;aGk=\x07");
    }

    #[test]
    fn long_text_has_no_line_breaks() {
        let text = "x".repeat(200);
        let encoded = STANDARD.encode(&text);
        let sequence = osc52(&text);
        assert!(sequence.contains(&encoded), "encoded payload missing");
        assert!(!encoded.contains('\n'));
    }

    #[cfg(unix)]
    #[test]
    fn the_runner_writes_the_exact_text_including_multibyte_and_newline() {
        let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
        let output = directory.path().join("out.txt");
        let argv = vec![
            "sh".to_string(),
            "-c".to_string(),
            "cat > \"$1\"".to_string(),
            "sh".to_string(),
            output.display().to_string(),
        ];
        let text = "héllo\r\nline two\n";

        assert_eq!(run_process(&argv, text), Ok(()));
        assert_eq!(
            std::fs::read_to_string(&output).unwrap_or_else(|error| panic!("read output: {error}")),
            text
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_runner_reports_a_nonzero_exit() {
        let argv = command(&["sh", "-c", "exit 1"]);
        let Route::Command { argv } = argv else {
            panic!("expected a command route");
        };
        assert_eq!(run_process(&argv, "hi"), Err("status 1".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn the_runner_reports_a_missing_tool() {
        let argv = vec!["open-prompts-definitely-not-a-real-tool".to_string()];
        assert_eq!(run_process(&argv, "hi"), Err("not found".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn the_runner_times_out_within_three_seconds() {
        let argv = vec!["sh".to_string(), "-c".to_string(), "sleep 5".to_string()];
        let started = Instant::now();
        let result = run_process(&argv, "hi");
        assert_eq!(result, Err("timed out after 2 s".to_string()));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[cfg(unix)]
    #[test]
    fn the_runner_returns_at_once_when_a_child_keeps_stdout_open() {
        let argv = vec!["sh".to_string(), "-c".to_string(), "sleep 5 &".to_string()];
        let started = Instant::now();
        assert_eq!(run_process(&argv, "hi"), Ok(()));
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
