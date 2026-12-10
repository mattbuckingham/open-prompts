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
