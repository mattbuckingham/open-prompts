//! The starter config file written by `open-prompts init`.
//!
//! The file is created privately and never replaces a user's existing config
//! unless forced. This module must not parse configuration or perform HTTP.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::ConfigError;

/// The `open-prompts init` starter file. Keys come from environment variables,
/// so the file never contains a secret.
const SAMPLE_CONFIG: &str = r#"# open-prompts configuration.
#
# Every field you leave out keeps its built-in default (see docs/PROVIDERS.md),
# so this file only needs the values you want to change. Prefer api_key_env:
# a plain `api_key` here is stored unencrypted.

[settings]
default_target = "anthropic:claude-opus-5-5"
# preview_before_send = false
# log_bodies = true
# image_warn_bytes = 5000000
# theme = "dark"

[providers.anthropic]
api_key_env = "ANTHROPIC_API_KEY"
default_params = { max_tokens = 16000 }

[providers.openai]
api_key_env = "OPENAI_API_KEY"
system_role = "developer"

[providers.gemini]
api_key_env = "GEMINI_API_KEY"

[providers.ollama]
base_url = "http://localhost:11434/v1"
local = true
default_model = "llama3.3"

# Any other OpenAI-compatible endpoint only needs type, base_url, a key and a model.
# It uses the `system` role unless its base_url is api.openai.com (`developer`).
# [providers.openrouter]
# type = "openai"
# base_url = "https://openrouter.ai/api/v1"
# api_key_env = "OPENROUTER_API_KEY"
# default_model = "openrouter/auto"
"#;

/// The starter system prompt copied next to the sample config.
const DEFAULT_PROMPT: &str = "You are a helpful assistant.\n";

/// Write the commented starter config and a `default.md` system prompt.
///
/// This performs blocking file I/O, so callers on the async runtime (the CLI's
/// `init` in T11) must run it under `spawn_blocking`.
///
/// The config file is created with mode 0600 on Unix and is never replaced
/// unless `force` is set. `default.md` is created only when missing, so `init`
/// cannot throw away a prompt the user has edited.
#[allow(dead_code)] // Wired to `open-prompts init` in T11.
pub fn write_sample_config(
    config_file: &Path,
    prompts_dir: &Path,
    force: bool,
) -> Result<(), ConfigError> {
    // Refuse before touching the filesystem: a failed init must not leave a
    // prompt directory behind. `create_config_file` still checks again to cover
    // a file that appears between this check and its `create_new`.
    if !force && config_file.exists() {
        return Err(ConfigError::Exists {
            path: config_file.to_path_buf(),
        });
    }
    // `default.md` is safe to repeat, so create it first; a failed config write
    // must not leave the user without a prompt file.
    write_default_prompt(prompts_dir)?;
    write_config_file(config_file, force)
}

/// Create the config file (mode 0600 on Unix), refusing to replace it unless forced.
fn write_config_file(config_file: &Path, force: bool) -> Result<(), ConfigError> {
    create_parent(config_file)?;
    if force {
        replace_config_file(config_file)
    } else {
        create_config_file(config_file)
    }
}

/// Create a config file that must not exist yet.
fn create_config_file(config_file: &Path) -> Result<(), ConfigError> {
    let mut file = match create_private_file(config_file) {
        Ok(file) => file,
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
            return Err(ConfigError::Exists {
                path: config_file.to_path_buf(),
            });
        }
        Err(source) => {
            return Err(ConfigError::Write {
                path: config_file.to_path_buf(),
                source,
            });
        }
    };
    file.write_all(SAMPLE_CONFIG.as_bytes())
        .map_err(|source| ConfigError::Write {
            path: config_file.to_path_buf(),
            source,
        })
}

/// Replace an existing config file atomically.
///
/// The new contents go to a private temporary file that is renamed over the old
/// one, so a failed write cannot leave a truncated `config.toml`, and the result
/// is 0600 even when the old file was not.
fn replace_config_file(config_file: &Path) -> Result<(), ConfigError> {
    let temp_file = temporary_sibling(config_file)?;
    if let Err(error) = write_temp_config(&temp_file) {
        let _ = fs::remove_file(&temp_file);
        return Err(error);
    }
    fs::rename(&temp_file, config_file).map_err(|source| {
        let _ = fs::remove_file(&temp_file);
        ConfigError::Write {
            path: config_file.to_path_buf(),
            source,
        }
    })?;
    // Make the rename itself durable. Opening a directory is not supported on
    // every platform, so this stays best-effort.
    if let Some(parent) = config_file.parent() {
        let _ = fs::File::open(parent).and_then(|directory| directory.sync_all());
    }
    Ok(())
}

fn write_temp_config(temp_file: &Path) -> Result<(), ConfigError> {
    let mut file = create_private_file(temp_file).map_err(|source| ConfigError::Write {
        path: temp_file.to_path_buf(),
        source,
    })?;
    file.write_all(SAMPLE_CONFIG.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|source| ConfigError::Write {
            path: temp_file.to_path_buf(),
            source,
        })
}

/// Open a new file that no one else can read, on every platform.
fn create_private_file(path: &Path) -> Result<fs::File, io::Error> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// A unique sibling path for the atomic replacement.
fn temporary_sibling(path: &Path) -> Result<PathBuf, ConfigError> {
    let Some(file_name) = path.file_name() else {
        return Err(ConfigError::Write {
            path: path.to_path_buf(),
            source: io::Error::new(
                io::ErrorKind::InvalidInput,
                "the config path has no file name to replace",
            ),
        });
    };
    // The process id separates concurrent processes; the counter separates
    // concurrent calls inside one process (and repeated tests).
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let mut name = file_name.to_os_string();
    name.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    Ok(path.with_file_name(name))
}

/// Create `prompts_dir/default.md`, leaving an existing file untouched.
fn write_default_prompt(prompts_dir: &Path) -> Result<(), ConfigError> {
    let prompt_file = prompts_dir.join("default.md");
    create_parent(&prompt_file)?;
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&prompt_file)
    {
        Ok(mut file) => {
            file.write_all(DEFAULT_PROMPT.as_bytes())
                .map_err(|source| ConfigError::Write {
                    path: prompt_file,
                    source,
                })
        }
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(source) => Err(ConfigError::Write {
            path: prompt_file,
            source,
        }),
    }
}

fn create_parent(path: &Path) -> Result<(), ConfigError> {
    // Only a root or empty path has no parent; the write itself then reports
    // the problem.
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    if parent.as_os_str().is_empty() {
        return Ok(());
    }
    fs::create_dir_all(parent).map_err(|source| ConfigError::Write {
        path: parent.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use serde_json::Value;

    use crate::config::Config;
    use crate::config::test_support::{config_dir, provider};

    use super::*;

    #[test]
    fn a_refused_init_leaves_the_filesystem_alone() -> Result<(), Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let config_file = directory.path().join("config.toml");
        let prompts_dir = directory.path().join("prompts");
        fs::write(&config_file, "existing config")?;

        let error = match write_sample_config(&config_file, &prompts_dir, false) {
            Ok(()) => panic!("init should refuse an existing config"),
            Err(error) => error,
        };
        assert!(
            matches!(error, ConfigError::Exists { .. }),
            "unexpected error: {error}"
        );
        assert!(
            !prompts_dir.exists(),
            "a refused init created the prompts directory"
        );
        Ok(())
    }

    #[test]
    fn init_creates_the_sample_and_keeps_existing_files() -> Result<(), Box<dyn Error>> {
        let directory = tempfile::tempdir()?;
        let config_file = directory.path().join("config.toml");
        let prompts_dir = directory.path().join("prompts");

        write_sample_config(&config_file, &prompts_dir, false)?;
        assert!(config_file.exists());
        let prompt_file = prompts_dir.join("default.md");
        assert!(prompt_file.exists());

        // A second init refuses the config file but never touches the prompt.
        fs::write(&prompt_file, "my own prompt")?;
        let error = match write_sample_config(&config_file, &prompts_dir, false) {
            Ok(()) => panic!("a second init should refuse to overwrite"),
            Err(error) => error,
        };
        assert!(
            matches!(error, ConfigError::Exists { .. }),
            "unexpected error: {error}"
        );

        write_sample_config(&config_file, &prompts_dir, true)?;
        assert_eq!(fs::read_to_string(&prompt_file)?, "my own prompt");
        Ok(())
    }

    #[test]
    fn the_sample_config_parses_with_the_builtin_defaults() -> Result<(), Box<dyn Error>> {
        let config = Config::from_toml(SAMPLE_CONFIG, &config_dir())?;

        assert_eq!(config.providers.len(), 4);
        assert_eq!(
            provider(&config, "anthropic")
                .default_params
                .get("max_tokens"),
            Some(&Value::from(16000))
        );
        assert!(provider(&config, "ollama").local);
        Ok(())
    }

    #[test]
    fn a_config_path_without_a_file_name_is_an_error() {
        let error = match temporary_sibling(Path::new("/")) {
            Ok(path) => panic!("unexpected temp path: {}", path.display()),
            Err(error) => error,
        };
        assert!(
            matches!(error, ConfigError::Write { .. }),
            "unexpected error: {error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_sample_config_is_private_on_unix() -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir()?;
        let config_file = directory.path().join("config.toml");
        write_sample_config(&config_file, &directory.path().join("prompts"), false)?;

        let mode = fs::metadata(&config_file)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn init_force_tightens_permissions_and_replaces_the_file() -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir()?;
        let config_file = directory.path().join("config.toml");
        fs::write(&config_file, "old contents")?;
        fs::set_permissions(&config_file, fs::Permissions::from_mode(0o644))?;

        write_sample_config(&config_file, &directory.path().join("prompts"), true)?;

        let mode = fs::metadata(&config_file)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(
            fs::read_to_string(&config_file)?.contains("open-prompts configuration"),
            "force did not replace the file"
        );
        Ok(())
    }
}
