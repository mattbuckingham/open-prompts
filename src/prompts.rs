//! System prompt files: creation, on-demand reads and file info.
//!
//! Prompt contents are never cached; `engine::assemble_request` reads the file
//! on every send.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use thiserror::Error;

/// The longest title fragment used in a new prompt file name.
const MAX_SLUG_LENGTH: usize = 48;

/// What the chat header reports about a prompt file (PRODUCT_SPEC F4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptFileInfo {
    /// The file the chat points at.
    pub path: PathBuf,
    /// File size in bytes.
    pub bytes: u64,
    /// Last modification time, when the platform reports one.
    pub modified: Option<SystemTime>,
}

/// Why a prompt file could not be created, read or inspected.
#[derive(Debug, Error)]
pub enum PromptError {
    /// A chat ID cannot be part of a prompt file name.
    #[error("chat id {chat_id} cannot be used in a prompt file name")]
    InvalidChatId {
        /// The rejected ID.
        chat_id: i64,
    },
    /// The prompt file no longer exists.
    #[error("prompt file `{}` is missing", path.display())]
    Missing {
        /// The file that no longer exists.
        path: PathBuf,
    },
    /// The file exists but could not be read.
    #[error("cannot read prompt file `{}`: {source}", path.display())]
    Read {
        /// The file that failed.
        path: PathBuf,
        /// The operating-system error.
        #[source]
        source: io::Error,
    },
    /// The bytes are not valid UTF-8, so they cannot be sent as a prompt.
    #[error("prompt file `{}` is not valid UTF-8", path.display())]
    NotUtf8 {
        /// The rejected file.
        path: PathBuf,
    },
    /// The prompts directory could not be created.
    #[error("cannot create the prompts directory `{}`: {source}", path.display())]
    CreateDir {
        /// The directory that failed.
        path: PathBuf,
        /// The operating-system error.
        #[source]
        source: io::Error,
    },
    /// A new chat prompt file could not be written.
    #[error("cannot write prompt file `{}`: {source}", path.display())]
    Write {
        /// The file that failed.
        path: PathBuf,
        /// The operating-system error.
        #[source]
        source: io::Error,
    },
}

/// The prompt file a new chat starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedPrompt {
    /// The file path to store on the chat.
    pub path: PathBuf,
    /// True when this call created the file; false when it already existed.
    pub created: bool,
}

/// Create the prompt file a new chat starts with.
///
/// The file is `<prompts_dir>/<chat_id>-<slug>.md` and holds a copy of
/// `default_file`. The chat ID is the uniqueness key; the slug is only there for
/// readability and may fall back to `chat`. A missing default creates a blank
/// file; an existing chat file is never overwritten, so the user's edits are
/// safe. The result says whether this call actually created the file.
///
/// This only supplies the file a new chat starts with. Sharing is still allowed:
/// the chat's stored `prompt_path` may point at any existing file, including
/// another chat's prompt file (PRODUCT_SPEC F4.4).
///
/// An invalid chat ID is rejected before anything touches the filesystem.
pub fn create_for_chat(
    prompts_dir: &Path,
    default_file: &Path,
    chat_id: i64,
    title: &str,
) -> Result<CreatedPrompt, PromptError> {
    // SQLite chat IDs start at 1; a zero or negative id would make an
    // ambiguous file name.
    if chat_id < 1 {
        return Err(PromptError::InvalidChatId { chat_id });
    }
    fs::create_dir_all(prompts_dir).map_err(|source| PromptError::CreateDir {
        path: prompts_dir.to_path_buf(),
        source,
    })?;
    let path = prompts_dir.join(format!("{chat_id}-{}.md", slug(title)));
    let mut file = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(file) => file,
        // The chat file already exists. Do not read the default or touch the
        // file; the caller can point the chat at it as it stands.
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
            return Ok(CreatedPrompt {
                path,
                created: false,
            });
        }
        Err(source) => {
            return Err(PromptError::Write {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let contents = match read_default(default_file) {
        Ok(contents) => contents,
        Err(error) => {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(error);
        }
    };
    if let Err(source) = file.write_all(&contents).and_then(|()| file.sync_all()) {
        drop(file);
        // `create_new` proved the file did not exist, so this removes only our
        // own partial write and never a user's prompt.
        let _ = fs::remove_file(&path);
        return Err(PromptError::Write {
            path: path.to_path_buf(),
            source,
        });
    }
    Ok(CreatedPrompt {
        path,
        created: true,
    })
}

/// Read the default prompt, treating a missing file as an empty prompt.
///
/// PRODUCT_SPEC F4: "If `default_prompt_file` is missing, the new file is
/// created empty." A blank prompt means no system field.
fn read_default(default_file: &Path) -> Result<Vec<u8>, PromptError> {
    match fs::read(default_file) {
        Ok(contents) => Ok(contents),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(source) => Err(PromptError::Read {
            path: default_file.to_path_buf(),
            source,
        }),
    }
}

/// Read a prompt file from disk. Nothing is cached (PRODUCT_SPEC F4.1).
///
/// A missing file is an error naming the path, so the engine can block the
/// send instead of silently omitting the system prompt (F4.3).
pub fn read(path: &Path) -> Result<String, PromptError> {
    let bytes = fs::read(path).map_err(|source| read_error(path, source))?;
    String::from_utf8(bytes).map_err(|_| PromptError::NotUtf8 {
        path: path.to_path_buf(),
    })
}

/// Report the path, size and modification time shown in the chat header.
pub fn info(path: &Path) -> Result<PromptFileInfo, PromptError> {
    let metadata = fs::metadata(path).map_err(|source| read_error(path, source))?;
    Ok(PromptFileInfo {
        path: path.to_path_buf(),
        bytes: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

/// Whether an empty or whitespace-only file means "no system prompt" (F4.2).
pub fn is_blank(contents: &str) -> bool {
    contents.trim().is_empty()
}

/// A safe file-name fragment from the chat title.
///
/// Only ASCII letters and digits survive, lowercased and joined by single
/// hyphens. Anything else (including a title in another script) becomes a
/// separator, so an all-punctuation title falls back to `chat`.
fn slug(title: &str) -> String {
    let mut slug = String::new();
    let mut separator = false;
    for character in title.chars() {
        if character.is_ascii_alphanumeric() {
            if separator && !slug.is_empty() {
                slug.push('-');
            }
            separator = false;
            slug.push(character.to_ascii_lowercase());
        } else {
            separator = true;
        }
    }
    if slug.len() > MAX_SLUG_LENGTH {
        // The slug is ASCII, so truncating at a byte boundary is safe.
        slug.truncate(MAX_SLUG_LENGTH);
        while slug.ends_with('-') {
            slug.pop();
        }
    }
    if slug.is_empty() {
        "chat".to_string()
    } else {
        slug
    }
}

/// Distinguish a file that has gone away from one that cannot be read.
fn read_error(path: &Path, source: io::Error) -> PromptError {
    if source.kind() == io::ErrorKind::NotFound {
        PromptError::Missing {
            path: path.to_path_buf(),
        }
    } else {
        PromptError::Read {
            path: path.to_path_buf(),
            source,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use tempfile::{TempDir, tempdir};

    use super::*;

    /// A temporary directory holding a default and chat prompt files.
    fn workspace() -> Result<TempDir, Box<dyn Error>> {
        Ok(tempdir()?)
    }

    #[test]
    fn creates_a_copy_of_the_default() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let prompts = directory.path().join("prompts");
        let default = directory.path().join("base.md");
        fs::write(&default, "base instructions\n")?;

        let prompt = create_for_chat(&prompts, &default, 7, "Hello, World!")?;

        assert_eq!(prompt.path, prompts.join("7-hello-world.md"));
        assert!(prompt.created);
        assert_eq!(fs::read_to_string(&prompt.path)?, "base instructions\n");
        Ok(())
    }

    #[test]
    fn a_missing_default_creates_a_blank_file() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let prompts = directory.path().join("prompts");
        let missing_default = directory.path().join("missing.md");

        let prompt = create_for_chat(&prompts, &missing_default, 3, "New chat")?;

        assert_eq!(prompt.path, prompts.join("3-new-chat.md"));
        assert!(prompt.created);
        let contents = read(&prompt.path)?;
        assert!(contents.is_empty());
        assert!(is_blank(&contents));
        Ok(())
    }

    #[test]
    fn never_overwrites_an_existing_chat_file() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let prompts = directory.path().join("prompts");
        fs::create_dir(&prompts)?;
        let default = directory.path().join("base.md");
        fs::write(&default, "default\n")?;
        let path = prompts.join("1-edited.md");
        fs::write(&path, "my edits\n")?;

        let prompt = create_for_chat(&prompts, &default, 1, "Edited")?;

        assert_eq!(prompt.path, path);
        assert!(!prompt.created);
        assert_eq!(read(&path)?, "my edits\n");
        Ok(())
    }

    #[test]
    fn a_prompts_path_that_is_a_file_is_an_error() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let prompts = directory.path().join("prompts");
        fs::write(&prompts, "not a directory")?;
        let default = directory.path().join("base.md");
        fs::write(&default, "base\n")?;

        let error = match create_for_chat(&prompts, &default, 1, "Chat") {
            Ok(_) => panic!("a prompts path that is a file should fail"),
            Err(error) => error,
        };

        assert!(
            matches!(error, PromptError::CreateDir { path: ref rejected, .. } if rejected == &prompts),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn zero_or_negative_chat_ids_are_refused() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let prompts = directory.path().join("prompts");
        let default = directory.path().join("base.md");
        fs::write(&default, "base\n")?;

        for chat_id in [0, -1] {
            let error = match create_for_chat(&prompts, &default, chat_id, "Chat") {
                Ok(_) => panic!("chat id {chat_id} should be refused"),
                Err(error) => error,
            };
            assert!(
                matches!(error, PromptError::InvalidChatId { chat_id: rejected } if rejected == chat_id),
                "unexpected error: {error}"
            );
        }
        assert!(
            !prompts.exists(),
            "a refused ID created the prompts directory"
        );
        Ok(())
    }

    #[test]
    fn slugs_are_lowercase_and_hyphenated() {
        assert_eq!(slug("  Hello,   World!  "), "hello-world");
        assert_eq!(slug("MiXeD 123"), "mixed-123");
        assert_eq!(slug("already-hyphenated"), "already-hyphenated");
        assert_eq!(slug("!!!***"), "chat");
        assert_eq!(slug("日本語"), "chat");
        assert_eq!(slug(""), "chat");
        assert_eq!(slug("../etc/passwd"), "etc-passwd");
    }

    #[test]
    fn long_titles_are_capped_without_a_trailing_hyphen() {
        let capped = slug(&"word ".repeat(40));

        assert!(capped.len() <= MAX_SLUG_LENGTH, "slug was {capped:?}");
        assert!(!capped.ends_with('-'), "slug was {capped:?}");
        assert!(!capped.is_empty());

        // The separator after 47 characters falls exactly on the cap, so the
        // trailing hyphen must be removed after truncation.
        let capped_after_separator = slug(&format!("{} extra", "a".repeat(47)));
        assert_eq!(capped_after_separator, "a".repeat(47));
        assert!(!capped_after_separator.ends_with('-'));
    }

    #[test]
    fn two_chats_with_the_same_title_get_different_files() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let prompts = directory.path().join("prompts");
        let default = directory.path().join("base.md");
        fs::write(&default, "base\n")?;

        let first = create_for_chat(&prompts, &default, 1, "Same title")?;
        let second = create_for_chat(&prompts, &default, 2, "Same title")?;

        assert!(first.created && second.created);
        assert_ne!(first.path, second.path);
        Ok(())
    }

    #[test]
    fn read_sees_a_change_on_disk() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let path = directory.path().join("prompt.md");
        fs::write(&path, "first version\n")?;

        assert_eq!(read(&path)?, "first version\n");

        fs::write(&path, "second version\n")?;
        assert_eq!(read(&path)?, "second version\n");
        Ok(())
    }

    #[test]
    fn two_chats_can_share_one_prompt_file() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let shared = directory.path().join("shared.md");
        fs::write(&shared, "shared instructions\n")?;

        let first_chat = read(&shared)?;
        let second_chat = read(&shared)?;

        assert_eq!(first_chat, second_chat);
        assert_eq!(info(&shared)?.path, shared);
        Ok(())
    }

    #[test]
    fn empty_and_whitespace_are_blank() {
        assert!(is_blank(""));
        assert!(is_blank(" \n\t\r\n"));
        assert!(!is_blank("x"));
        assert!(!is_blank("\n instructions \n"));
    }

    #[test]
    fn a_missing_prompt_file_is_an_error() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let path = directory.path().join("missing.md");

        let error = match read(&path) {
            Ok(_) => panic!("a missing prompt file should not read"),
            Err(error) => error,
        };
        assert!(
            matches!(error, PromptError::Missing { path: ref missing } if missing == &path),
            "unexpected error: {error}"
        );

        let error = match info(&path) {
            Ok(_) => panic!("a missing prompt file should have no info"),
            Err(error) => error,
        };
        assert!(
            matches!(error, PromptError::Missing { path: ref missing } if missing == &path),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn invalid_utf8_is_an_error() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let path = directory.path().join("binary.md");
        fs::write(&path, [0xFF, 0xFE, 0x00])?;

        let error = match read(&path) {
            Ok(_) => panic!("invalid UTF-8 should not read"),
            Err(error) => error,
        };
        assert!(
            matches!(error, PromptError::NotUtf8 { path: ref rejected } if rejected == &path),
            "unexpected error: {error}"
        );
        Ok(())
    }

    #[test]
    fn info_reports_the_size_and_modification_time() -> Result<(), Box<dyn Error>> {
        let directory = workspace()?;
        let path = directory.path().join("prompt.md");
        fs::write(&path, "12345")?;

        let info = info(&path)?;

        assert_eq!(info.path, path);
        assert_eq!(info.bytes, 5);
        assert!(info.modified.is_some());
        Ok(())
    }
}
