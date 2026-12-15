//! The starter config file written by `open-prompts init`.
//!
//! The file is created privately and never replaces a user's existing config
//! unless forced. This module must not parse configuration or perform HTTP.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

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
# theme = "dark"  # dark, light, gruvbox-dark, catppuccin-mocha, solarized-light
# mouse = true
# Set mouse = false to keep the terminal's own text selection and copy without
# holding Shift.

[providers.anthropic]
api_key_env = "ANTHROPIC_API_KEY"
default_params = { max_tokens = 16000 }

[providers.openai]
api_key_env = "OPENAI_API_KEY"
system_role = "developer"

[providers.gemini]
api_key_env = "GEMINI_API_KEY"

[providers.deepseek]
api_key_env = "DEEPSEEK_API_KEY"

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
/// `init`) must run it under `spawn_blocking`.
///
/// The config file is created with mode 0600 on Unix and is never replaced
/// unless `force` is set. `default.md` is created only when missing, so `init`
/// cannot throw away a prompt the user has edited.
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

/// Create or replace the config file (mode 0600 on Unix).
fn write_config_file(config_file: &Path, force: bool) -> Result<(), ConfigError> {
    create_parent(config_file)?;
    let mut file = open_config_file(config_file, force)?;
    file.write_all(SAMPLE_CONFIG.as_bytes())
        .map_err(|source| ConfigError::Write {
            path: config_file.to_path_buf(),
            source,
        })
}

/// Open the config file for writing.
///
/// A forced init truncates the file in place and tightens it to mode 0600 on
/// Unix even when the old file was readable by others. Without `force`, the
/// file must not exist yet.
fn open_config_file(config_file: &Path, force: bool) -> Result<fs::File, ConfigError> {
    if !force {
        return create_private_file(config_file).map_err(|source| match source.kind() {
            io::ErrorKind::AlreadyExists => ConfigError::Exists {
                path: config_file.to_path_buf(),
            },
            _ => ConfigError::Write {
                path: config_file.to_path_buf(),
                source,
            },
        });
    }
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(config_file)
        .map_err(|source| ConfigError::Write {
            path: config_file.to_path_buf(),
            source,
        })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|source| ConfigError::Write {
                path: config_file.to_path_buf(),
                source,
            })?;
    }
    Ok(file)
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

        assert_eq!(config.providers.len(), 5);
        assert_eq!(
            provider(&config, "anthropic")
                .default_params
                .get("max_tokens"),
            Some(&Value::from(16000))
        );
        assert!(provider(&config, "ollama").local);
        Ok(())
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
        let contents = fs::read_to_string(&config_file)?;
        assert!(
            contents.starts_with("# open-prompts configuration"),
            "force did not replace the file"
        );
        assert!(
            !contents.contains("old contents"),
            "force did not truncate the old contents"
        );
        Ok(())
    }
}
