//! The open chat's system prompt file: choosing it, clearing it and keeping the
//! header's metadata current.
//!
//! This module stores only the path and reports the file's metadata. Prompt
//! contents are read on every send by `engine::assemble_request`, so nothing
//! here may cache them or perform HTTP.

use std::fs;
use std::path::{Path, PathBuf};

use crate::prompts;

use super::super::effects::Effect;
use super::super::screens::attach_path::input_path;
use super::super::screens::text_input::{TextInput, TextPurpose};
use super::{App, PromptState, Screen};

impl App {
    /// Open the dialog that points the open chat at another prompt file.
    ///
    /// An empty value clears the file; it never deletes anything on disk.
    pub(super) fn open_prompt_file_dialog(&mut self) -> Vec<Effect> {
        let Some(conversation) = &self.view.conversation else {
            self.set_status("No chat open".to_string());
            return Vec::new();
        };
        let current = conversation
            .chat
            .prompt_path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.screen = Some(Screen::Text(TextInput::new(
            "System prompt file (empty = none)",
            &current,
            TextPurpose::PromptFile,
        )));
        Vec::new()
    }

    /// Store a path typed into the prompt-file dialog.
    ///
    /// The path must name a regular file, so a typo is reported here instead of
    /// becoming a send-time block. An empty value clears the chat's file.
    pub(super) fn set_prompt_file(&mut self, value: &str) {
        let path = match value.trim() {
            "" => None,
            text => Some(input_path(text)),
        };
        if let Some(path) = &path {
            match fs::metadata(path) {
                Ok(metadata) if metadata.is_file() => {}
                Ok(_) => {
                    self.set_status(format!("System prompt `{}` is not a file", path.display()));
                    return;
                }
                Err(error) => {
                    self.set_status(format!(
                        "Cannot use system prompt `{}`: {error}",
                        path.display()
                    ));
                    return;
                }
            }
        }
        self.link_prompt_file(path);
    }

    /// Stop using a prompt file for the open chat; the file itself is kept.
    pub(super) fn clear_prompt_file(&mut self) -> Vec<Effect> {
        self.link_prompt_file(None);
        Vec::new()
    }

    /// The effect that edits the open chat's prompt file, if it has one.
    pub(super) fn edit_prompt_file(&mut self) -> Vec<Effect> {
        let Some(conversation) = &self.view.conversation else {
            self.set_status("No chat open".to_string());
            return Vec::new();
        };
        let Some(path) = &conversation.chat.prompt_path else {
            self.set_status("This chat has no system prompt file".to_string());
            return Vec::new();
        };
        vec![Effect::EditPromptFile { path: path.clone() }]
    }

    /// Re-read the open chat's prompt metadata for the header.
    pub(crate) fn refresh_prompt_state(&mut self) {
        if let Some(conversation) = &mut self.view.conversation {
            conversation.prompt = prompt_state(conversation.chat.prompt_path.as_deref());
            self.needs_redraw = true;
        }
    }

    /// Save the path on the open chat and refresh the header.
    fn link_prompt_file(&mut self, path: Option<PathBuf>) {
        let Some(chat_id) = self
            .view
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.id)
        else {
            self.set_status("No chat open".to_string());
            return;
        };
        match self.store.set_chat_prompt_path(chat_id, path.as_deref()) {
            Ok(_) => {
                if let Some(conversation) = &mut self.view.conversation {
                    conversation.chat.prompt_path = path.clone();
                    conversation.prompt = prompt_state(path.as_deref());
                }
                self.status = Some(match &path {
                    Some(path) => format!("System prompt: {}", path.display()),
                    None => "System prompt cleared".to_string(),
                });
                // Linking a file updates the chat's timestamp, which can move
                // it in the pinned-then-recent sidebar order.
                self.reload_chats();
                self.select_chat_id(chat_id);
                self.needs_redraw = true;
            }
            Err(error) => self.set_status(format!("Cannot link the system prompt: {error}")),
        }
    }
}

/// Read the prompt file's metadata for the header, if the chat has one.
pub(super) fn prompt_state(path: Option<&Path>) -> PromptState {
    match path {
        None => PromptState::None,
        Some(path) => match prompts::info(path) {
            Ok(info) => PromptState::Present(info),
            Err(_) => PromptState::Missing(path.to_path_buf()),
        },
    }
}
