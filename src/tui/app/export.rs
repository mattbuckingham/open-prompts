//! Chat export: Markdown and JSON written next to the database.
//!
//! Chat loading runs on the UI loop; file reads and writes run on a blocking thread via `Effect::ExportChat`.

use std::path::{Path, PathBuf};

use crate::prompts;
use crate::storage::{Chat, ChatId, Message, export};

use super::App;

/// Everything an export needs, copied off the store on the UI loop.
pub(crate) struct ExportPayload {
    pub(crate) chat: Chat,
    /// In order.
    pub(crate) messages: Vec<Message>,
}

impl App {
    pub(crate) fn export_payload(&self, chat_id: ChatId) -> Result<ExportPayload, String> {
        let chat = self
            .store
            .chat(chat_id)
            .map_err(|error| format!("Cannot load the chat: {error}"))?
            .ok_or_else(|| "That chat is gone".to_string())?;
        let messages = self
            .store
            .messages(chat_id)
            .map_err(|error| format!("Cannot load the messages: {error}"))?;
        Ok(ExportPayload { chat, messages })
    }

    pub(crate) fn export_finished(&mut self, result: Result<(PathBuf, PathBuf), String>) {
        self.status = Some(match result {
            Ok((markdown, json)) => format!(
                "Exported {} and {} in {}/",
                file_name(&markdown),
                file_name(&json),
                directory_name(&markdown)
            ),
            Err(error) => error,
        });
        self.needs_redraw = true;
    }
}

/// A path's final component, for a short status line.
fn file_name(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.display().to_string(),
    }
}

fn directory_name(path: &Path) -> String {
    path.parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Builds and writes both files; runs on a blocking thread.
pub(crate) fn write(payload: ExportPayload, data_dir: &Path) -> Result<(PathBuf, PathBuf), String> {
    let prompt = payload
        .chat
        .prompt_path
        .as_deref()
        .and_then(|path| prompts::read(path).ok());

    let markdown = export::to_markdown(&payload.chat, &payload.messages, prompt.as_deref());
    let json = export::to_json(&payload.chat, &payload.messages, prompt.as_deref())
        .map_err(|error| format!("Cannot build the JSON export: {error}"))?;

    let directory = data_dir.join("exports");
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("Cannot create {}: {error}", directory.display()))?;
    let stem = format!("{}-{}", payload.chat.id, export_slug(&payload.chat.title));
    let markdown_path = directory.join(format!("{stem}.md"));
    let json_path = directory.join(format!("{stem}.json"));

    std::fs::write(&markdown_path, markdown)
        .map_err(|error| format!("Cannot write {}: {error}", markdown_path.display()))?;
    std::fs::write(&json_path, json)
        .map_err(|error| format!("Cannot write {}: {error}", json_path.display()))?;
    Ok((markdown_path, json_path))
}

/// A file-name fragment from a chat title, with ASCII letters and digits only.
fn export_slug(title: &str) -> String {
    let mut slug = String::new();
    for character in title.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        "chat".to_string()
    } else {
        slug.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_slugs_are_safe_and_never_empty() {
        assert_eq!(export_slug("My Rust Chat!"), "my-rust-chat");
        assert_eq!(export_slug("  ...  "), "chat");
        assert_eq!(export_slug("Über chat"), "ber-chat");
    }

    #[test]
    fn the_export_status_names_only_the_files_and_folder() {
        let mut app = App::test_app();
        app.export_finished(Ok((
            PathBuf::from("/data/exports/4-my-chat.md"),
            PathBuf::from("/data/exports/4-my-chat.json"),
        )));
        assert_eq!(
            app.status(),
            Some("Exported 4-my-chat.md and 4-my-chat.json in exports/")
        );
    }
}
