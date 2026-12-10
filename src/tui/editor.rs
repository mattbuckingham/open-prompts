//! Suspends the terminal, runs `$VISUAL`/`$EDITOR`, then restores it.
//!
//! Blocking is intentional; the UI is suspended while the editor runs. This
//! module must not touch app state: it returns the edited text.

use std::fs;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Edit `initial` in the user's editor and return the saved text.
///
/// The terminal is restored before the editor starts and re-entered afterwards,
/// even when the editor fails. A non-zero editor exit is returned as an error.
pub(crate) fn edit(initial: &str) -> io::Result<String> {
    let path = temp_path()?;
    write_private(&path, initial)?;
    let editor = with_terminal_restored(|| run_editor(&path));
    let contents = fs::read_to_string(&path);
    let _ = fs::remove_file(&path);
    editor?;
    contents
}

/// Edit an existing file in place, such as a chat's system prompt file.
///
/// The editor opens the real path, so a save is the file itself; nothing is
/// copied to a temporary file. The terminal is restored and re-entered around
/// the editor exactly as for [`edit`].
pub(crate) fn edit_file(path: &Path) -> io::Result<()> {
    with_terminal_restored(|| run_editor(path))
}

/// Run `action` with the terminal restored, then re-enter the terminal modes.
fn with_terminal_restored<T>(action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    super::restore_terminal();
    let result = action();
    super::enable_terminal_modes()?;
    // The cached probe answer is reused here; only the flags are pushed again.
    super::enable_keyboard_enhancement()?;
    result
}

/// Create `path` and write `contents`, refusing an existing file.
///
/// The prompt may contain private text or pasted secrets, so the file is never
/// group- or world-readable on Unix. `create_new` also refuses to follow a
/// symlink another user may have planted at the path.
fn write_private(path: &Path, contents: &str) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    let result = file
        .write_all(contents.as_bytes())
        .and_then(|()| file.flush());
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

/// Run the configured editor on `path`.
fn run_editor(path: &Path) -> io::Result<()> {
    run_editor_with(&editor_command(), path)
}

/// Run `editor` (program plus whitespace-separated arguments) on `path`.
///
/// The value is split on whitespace so `EDITOR="code --wait"` works without a
/// shell. An empty value is an error.
fn run_editor_with(editor: &str, path: &Path) -> io::Result<()> {
    let mut parts = editor.split_whitespace();
    let Some(program) = parts.next() else {
        return Err(io::Error::other("the editor command is empty"));
    };
    let status = Command::new(program).args(parts).arg(path).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{editor} exited with {status}")))
    }
}

/// `$VISUAL`, then `$EDITOR`, then `vi`, skipping empty values.
fn editor_command() -> String {
    let visual = std::env::var("VISUAL").ok();
    let editor = std::env::var("EDITOR").ok();
    visual
        .filter(|value| !value.trim().is_empty())
        .or_else(|| editor.filter(|value| !value.trim().is_empty()))
        .unwrap_or_else(|| "vi".to_string())
}

/// A unique file name for one edit session.
fn temp_path() -> io::Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    Ok(std::env::temp_dir().join(format!("open-prompts-{}-{nanos}.txt", std::process::id())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn an_editor_with_arguments_can_rewrite_the_file() {
        use std::os::unix::fs::PermissionsExt;

        let directory = match tempfile::tempdir() {
            Ok(directory) => directory,
            Err(error) => panic!("failed to create a temp dir: {error}"),
        };
        let script = directory.path().join("editor.sh");
        if let Err(error) = fs::write(&script, "#!/bin/sh\nprintf 'edited' > \"$2\"\n") {
            panic!("failed to write the editor script: {error}");
        }
        if let Err(error) = fs::set_permissions(&script, fs::Permissions::from_mode(0o755)) {
            panic!("failed to make the editor script executable: {error}");
        }
        let file = directory.path().join("prompt.txt");
        if let Err(error) = fs::write(&file, "original") {
            panic!("failed to write the prompt file: {error}");
        }

        let command = format!("{} --ignored", script.display());
        if let Err(error) = run_editor_with(&command, &file) {
            panic!("the editor failed: {error}");
        }

        match fs::read_to_string(&file) {
            Ok(text) => assert_eq!(text, "edited"),
            Err(error) => panic!("failed to read the edited file: {error}"),
        }
    }

    #[test]
    fn an_empty_editor_command_is_an_error() {
        let result = run_editor_with("   ", Path::new("/tmp/not-used"));
        assert!(result.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_prompt_file_is_private_and_never_overwritten() {
        use std::os::unix::fs::PermissionsExt;

        let directory = match tempfile::tempdir() {
            Ok(directory) => directory,
            Err(error) => panic!("failed to create a temp dir: {error}"),
        };
        let path = directory.path().join("prompt.txt");

        if let Err(error) = write_private(&path, "secret") {
            panic!("failed to write the prompt file: {error}");
        }
        let mode = match fs::metadata(&path) {
            Ok(metadata) => metadata.permissions().mode() & 0o777,
            Err(error) => panic!("failed to read the file mode: {error}"),
        };
        assert_eq!(mode, 0o600, "the prompt must not be readable by others");

        assert!(
            write_private(&path, "again").is_err(),
            "an existing path must not be replaced"
        );
        match fs::read_to_string(&path) {
            Ok(text) => assert_eq!(text, "secret"),
            Err(error) => panic!("failed to read the prompt file: {error}"),
        }
    }
}
