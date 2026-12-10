//! Config, data and state directories (XDG on Unix, known folders on Windows).
//!
//! This module resolves and creates paths. It must not read configuration
//! values or decide which files the app uses; `config.rs` and `storage/` do that.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use directories::BaseDirs;
use thiserror::Error;

/// The app's directories and the `OPEN_PROMPTS_CONFIG` override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Configuration directory; `config.toml` lives here unless overridden.
    pub config_dir: PathBuf,
    /// Data directory holding `chats.db` and the attachment store.
    #[allow(dead_code)] // Read when the engine opens the store (T9); remove then.
    pub data_dir: PathBuf,
    /// State directory for data that is useful between runs but never precious.
    /// On Windows this is `<data_dir>/state`.
    #[allow(dead_code)] // Read by the TUI's session state (T13); remove then.
    pub state_dir: PathBuf,
    /// `OPEN_PROMPTS_CONFIG` when it is set and non-empty.
    config_file_override: Option<PathBuf>,
}

/// Why the directories could not be resolved.
#[derive(Debug, Error)]
pub enum PathsError {
    /// The environment has no home directory to fall back on.
    #[error("cannot find the home directory; set HOME (or USERPROFILE on Windows)")]
    NoHomeDirectory,
    /// `OPEN_PROMPTS_CONFIG` was set to a relative path.
    #[error("OPEN_PROMPTS_CONFIG must be an absolute path, got `{value}`")]
    ConfigOverrideNotAbsolute {
        /// The rejected value.
        value: String,
    },
}

impl Paths {
    /// Resolve the directories from the process environment.
    pub fn resolve() -> Result<Paths, PathsError> {
        let base = BaseDirs::new().ok_or(PathsError::NoHomeDirectory)?;
        resolve_from(
            &|name| std::env::var_os(name),
            base.home_dir(),
            cfg!(windows),
        )
    }

    /// The configuration file: `OPEN_PROMPTS_CONFIG` wins over `<config_dir>/config.toml`.
    pub fn config_file(&self) -> PathBuf {
        match &self.config_file_override {
            Some(path) => path.clone(),
            None => self.config_dir.join("config.toml"),
        }
    }
}

/// Resolve directories from an injected environment. Tests pass a closure so
/// they can cover the XDG rules without mutating the process environment.
fn resolve_from(
    env: &dyn Fn(&str) -> Option<OsString>,
    home: &Path,
    windows: bool,
) -> Result<Paths, PathsError> {
    if windows {
        return resolve_windows(env, home);
    }
    Ok(Paths {
        config_dir: xdg_dir(env, "XDG_CONFIG_HOME", home, ".config").join("open-prompts"),
        data_dir: xdg_dir(env, "XDG_DATA_HOME", home, ".local/share").join("open-prompts"),
        state_dir: xdg_dir(env, "XDG_STATE_HOME", home, ".local/state").join("open-prompts"),
        config_file_override: config_override(env)?,
    })
}

/// Windows keeps everything under the roaming and local app-data folders.
///
/// The product targets `%APPDATA%\open-prompts`; state gets its own `state`
/// subfolder under the local data directory so clearing it can never touch
/// `chats.db`. Unset, empty or relative `%APPDATA%`/`%LOCALAPPDATA%` values fall
/// back to `<home>/AppData/Roaming` and `<home>/AppData/Local`.
fn resolve_windows(
    env: &dyn Fn(&str) -> Option<OsString>,
    home: &Path,
) -> Result<Paths, PathsError> {
    let roaming =
        env_absolute(env, "APPDATA").unwrap_or_else(|| home.join("AppData").join("Roaming"));
    let local =
        env_absolute(env, "LOCALAPPDATA").unwrap_or_else(|| home.join("AppData").join("Local"));
    let data_dir = local.join("open-prompts");
    Ok(Paths {
        config_dir: roaming.join("open-prompts"),
        state_dir: data_dir.join("state"),
        data_dir,
        config_file_override: config_override(env)?,
    })
}

/// An XDG base directory: the env var when it holds an absolute path, otherwise
/// `<home>/<fallback>`. The XDG spec says empty and relative values are ignored.
fn xdg_dir(
    env: &dyn Fn(&str) -> Option<OsString>,
    name: &str,
    home: &Path,
    fallback: &str,
) -> PathBuf {
    env_absolute(env, name).unwrap_or_else(|| home.join(fallback))
}

/// The value of an environment variable when it is an absolute path.
fn env_absolute(env: &dyn Fn(&str) -> Option<OsString>, name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env(name)?);
    path.is_absolute().then_some(path)
}

/// `OPEN_PROMPTS_CONFIG`, ignoring an unset or empty variable. A relative path
/// would resolve against the launch directory, so it is rejected instead.
fn config_override(env: &dyn Fn(&str) -> Option<OsString>) -> Result<Option<PathBuf>, PathsError> {
    let Some(value) = env("OPEN_PROMPTS_CONFIG") else {
        return Ok(None);
    };
    let path = PathBuf::from(value);
    if path.as_os_str().is_empty() {
        return Ok(None);
    }
    if !path.is_absolute() {
        return Err(PathsError::ConfigOverrideNotAbsolute {
            value: path.to_string_lossy().into_owned(),
        });
    }
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An environment lookup backed by a fixed list of variables.
    fn env(pairs: &[(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| OsString::from(value))
        }
    }

    #[test]
    fn unix_falls_back_to_the_home_directory() -> Result<(), PathsError> {
        let paths = resolve_from(&env(&[]), Path::new("/home/matt"), false)?;
        assert_eq!(
            paths.config_dir,
            PathBuf::from("/home/matt/.config/open-prompts")
        );
        assert_eq!(
            paths.data_dir,
            PathBuf::from("/home/matt/.local/share/open-prompts")
        );
        assert_eq!(
            paths.state_dir,
            PathBuf::from("/home/matt/.local/state/open-prompts")
        );
        Ok(())
    }

    #[test]
    fn unix_uses_absolute_xdg_directories() -> Result<(), PathsError> {
        let paths = resolve_from(
            &env(&[
                ("XDG_CONFIG_HOME", "/xdg/config"),
                ("XDG_DATA_HOME", "/xdg/data"),
                ("XDG_STATE_HOME", "/xdg/state"),
            ]),
            Path::new("/home/matt"),
            false,
        )?;
        assert_eq!(paths.config_dir, PathBuf::from("/xdg/config/open-prompts"));
        assert_eq!(paths.data_dir, PathBuf::from("/xdg/data/open-prompts"));
        assert_eq!(paths.state_dir, PathBuf::from("/xdg/state/open-prompts"));
        Ok(())
    }

    #[test]
    fn unix_ignores_relative_and_empty_xdg_directories() -> Result<(), PathsError> {
        let paths = resolve_from(
            &env(&[
                ("XDG_CONFIG_HOME", "relative"),
                ("XDG_DATA_HOME", ""),
                ("XDG_STATE_HOME", "./state"),
            ]),
            Path::new("/home/matt"),
            false,
        )?;
        assert_eq!(
            paths.config_dir,
            PathBuf::from("/home/matt/.config/open-prompts")
        );
        assert_eq!(
            paths.data_dir,
            PathBuf::from("/home/matt/.local/share/open-prompts")
        );
        assert_eq!(
            paths.state_dir,
            PathBuf::from("/home/matt/.local/state/open-prompts")
        );
        Ok(())
    }

    #[test]
    fn open_prompts_config_overrides_the_config_file() -> Result<(), PathsError> {
        let paths = resolve_from(
            &env(&[("OPEN_PROMPTS_CONFIG", "/elsewhere/settings.toml")]),
            Path::new("/home/matt"),
            false,
        )?;
        assert_eq!(
            paths.config_file(),
            PathBuf::from("/elsewhere/settings.toml")
        );
        Ok(())
    }

    #[test]
    fn open_prompts_config_must_be_absolute() {
        let error = match resolve_from(
            &env(&[("OPEN_PROMPTS_CONFIG", "relative/settings.toml")]),
            Path::new("/home/matt"),
            false,
        ) {
            Ok(_) => panic!("a relative override should be rejected"),
            Err(error) => error,
        };
        assert!(
            matches!(error, PathsError::ConfigOverrideNotAbsolute { .. }),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn config_file_defaults_to_the_config_directory() -> Result<(), PathsError> {
        let paths = resolve_from(
            &env(&[("OPEN_PROMPTS_CONFIG", "")]),
            Path::new("/home/matt"),
            false,
        )?;
        assert_eq!(
            paths.config_file(),
            PathBuf::from("/home/matt/.config/open-prompts/config.toml")
        );
        Ok(())
    }

    #[test]
    fn windows_uses_app_data_directories() -> Result<(), PathsError> {
        let paths = resolve_from(
            &env(&[
                ("APPDATA", "/roaming"),
                ("LOCALAPPDATA", "/local"),
                ("OPEN_PROMPTS_CONFIG", "/roaming/custom.toml"),
            ]),
            Path::new("C:/Users/matt"),
            true,
        )?;
        assert_eq!(paths.config_dir, PathBuf::from("/roaming/open-prompts"));
        assert_eq!(paths.data_dir, PathBuf::from("/local/open-prompts"));
        assert_eq!(paths.state_dir, PathBuf::from("/local/open-prompts/state"));
        assert_eq!(paths.config_file(), PathBuf::from("/roaming/custom.toml"));
        Ok(())
    }

    #[test]
    fn windows_falls_back_to_the_home_directory() -> Result<(), PathsError> {
        let paths = resolve_from(&env(&[]), Path::new("C:/Users/matt"), true)?;
        assert_eq!(
            paths.config_dir,
            PathBuf::from("C:/Users/matt/AppData/Roaming/open-prompts")
        );
        assert_eq!(
            paths.data_dir,
            PathBuf::from("C:/Users/matt/AppData/Local/open-prompts")
        );
        assert_eq!(
            paths.state_dir,
            PathBuf::from("C:/Users/matt/AppData/Local/open-prompts/state")
        );
        Ok(())
    }
}
