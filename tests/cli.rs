//! Command-line surface tests.
//!
//! These run the compiled binary, so they cover the clap wiring that unit
//! tests inside the crate cannot reach.

use std::process::Command;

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
