//! Config and data directories (XDG on Unix, known folders on Windows).
//! Resolves paths; must not read config values or choose app files.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use directories::BaseDirs;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    config_file_override: Option<PathBuf>,
}

#[derive(Debug, Error)]
pub enum PathsError {
    #[error("cannot find the home directory; set HOME (or USERPROFILE on Windows)")]
    NoHomeDirectory,
    #[error("OPEN_PROMPTS_CONFIG must be an absolute path, got `{value}`")]
    ConfigOverrideNotAbsolute {
        /// The rejected value.
        value: String,
    },
}

impl Paths {
    pub fn resolve() -> Result<Paths, PathsError> {
        let base = BaseDirs::new().ok_or(PathsError::NoHomeDirectory)?;
        resolve_from(
            &|name| std::env::var_os(name),
            base.home_dir(),
            cfg!(windows),
        )
    }

    pub fn config_file(&self) -> PathBuf {
        match &self.config_file_override {
            Some(path) => path.clone(),
            None => self.config_dir.join("config.toml"),
        }
    }
}

// Tests pass a closure so they can cover the XDG rules without changing the
// process environment.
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
        config_file_override: config_override(env)?,
    })
}

/// Windows keeps configuration under roaming app data and everything else
/// under local app data; unset, empty or relative values fall back under `<home>`.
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
        data_dir,
        config_file_override: config_override(env)?,
    })
}

/// The XDG spec says empty and relative env values are ignored, falling back to `<home>`.
fn xdg_dir(
    env: &dyn Fn(&str) -> Option<OsString>,
    name: &str,
    home: &Path,
    fallback: &str,
) -> PathBuf {
    env_absolute(env, name).unwrap_or_else(|| home.join(fallback))
}

fn env_absolute(env: &dyn Fn(&str) -> Option<OsString>, name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env(name)?);
    path.is_absolute().then_some(path)
}

/// A relative `OPEN_PROMPTS_CONFIG` would resolve against the launch directory,
/// so it is rejected instead.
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
        Ok(())
    }

    #[test]
    fn unix_uses_absolute_xdg_directories() -> Result<(), PathsError> {
        let paths = resolve_from(
            &env(&[
                ("XDG_CONFIG_HOME", "/xdg/config"),
                ("XDG_DATA_HOME", "/xdg/data"),
            ]),
            Path::new("/home/matt"),
            false,
        )?;
        assert_eq!(paths.config_dir, PathBuf::from("/xdg/config/open-prompts"));
        assert_eq!(paths.data_dir, PathBuf::from("/xdg/data/open-prompts"));
        Ok(())
    }

    #[test]
    fn unix_ignores_relative_and_empty_xdg_directories() -> Result<(), PathsError> {
        let paths = resolve_from(
            &env(&[("XDG_CONFIG_HOME", "relative"), ("XDG_DATA_HOME", "")]),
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
        Ok(())
    }
}
