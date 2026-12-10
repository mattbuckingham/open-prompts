//! Chat export: Markdown and JSON written next to the database.

use std::path::PathBuf;

use crate::prompts;
use crate::storage::{ChatId, export};

use super::App;

impl App {
    /// Write the chat to Markdown and JSON next to the database.
    pub(crate) fn export_chat(&mut self, chat_id: ChatId) {
        self.status = Some(match self.write_export(chat_id) {
            Ok((markdown, json)) => {
                format!("Exported {} and {}", markdown.display(), json.display())
            }
            Err(error) => error,
        });
        self.needs_redraw = true;
    }

    /// Build and write both export files.
    fn write_export(&self, chat_id: ChatId) -> Result<(PathBuf, PathBuf), String> {
        let chat = self
            .store
            .chat(chat_id)
            .map_err(|error| format!("Cannot load the chat: {error}"))?
            .ok_or_else(|| "That chat is gone".to_string())?;
        let messages = self
            .store
            .messages(chat_id)
            .map_err(|error| format!("Cannot load the messages: {error}"))?;
        let prompt = chat
            .prompt_path
            .as_deref()
            .and_then(|path| prompts::read(path).ok());

        let markdown = export::to_markdown(&chat, &messages, prompt.as_deref());
        let json = export::to_json(&chat, &messages, prompt.as_deref())
            .map_err(|error| format!("Cannot build the JSON export: {error}"))?;

        let directory = self.data_dir.join("exports");
        std::fs::create_dir_all(&directory)
            .map_err(|error| format!("Cannot create {}: {error}", directory.display()))?;
        let stem = format!("{}-{}", chat.id, export_slug(&chat.title));
        let markdown_path = directory.join(format!("{stem}.md"));
        let json_path = directory.join(format!("{stem}.json"));

        std::fs::write(&markdown_path, markdown)
            .map_err(|error| format!("Cannot write {}: {error}", markdown_path.display()))?;
        std::fs::write(&json_path, json)
            .map_err(|error| format!("Cannot write {}: {error}", json_path.display()))?;
        Ok((markdown_path, json_path))
    }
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
}
