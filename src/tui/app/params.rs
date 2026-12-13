//! The open chat's params and extra headers: opening the editor and saving it.
//!
//! Params are stored verbatim and validated again by request assembly. This
//! module uses the app's one `Store` on the UI loop, and must not perform HTTP.

use crate::providers::adapter_for;

use super::super::effects::Effect;
use super::super::screens::params_editor::{ParamsEditor, ParamsEdits};
use super::{App, Screen};

impl App {
    /// Open the params editor for the open chat.
    pub(super) fn open_params_editor(&mut self) -> Vec<Effect> {
        let Some(conversation) = &self.view.conversation else {
            self.set_status("No chat open".to_string());
            return Vec::new();
        };
        let provider_type = match self.config.providers.get(&conversation.chat.provider) {
            Some(provider) => provider.provider_type,
            None => {
                self.set_status(format!(
                    "Provider `{}` is not configured",
                    conversation.chat.provider
                ));
                return Vec::new();
            }
        };
        let reserved = adapter_for(provider_type).reserved_body_keys();
        let editor = ParamsEditor::new(
            &conversation.chat,
            &conversation.chat.provider,
            reserved,
            self.config.settings.preview_before_send,
        );
        self.screen = Some(Screen::Params(Box::new(editor)));
        self.needs_redraw = true;
        Vec::new()
    }

    /// Save the params editor's validated contents onto the open chat.
    pub(super) fn save_params(&mut self, edits: ParamsEdits) {
        let Some(chat_id) = self
            .view
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.id)
        else {
            self.set_status("No chat open".to_string());
            return;
        };
        let saved = self.store.set_chat_request_settings(
            chat_id,
            &edits.params,
            &edits.headers,
            edits.preview_before_send,
        );
        match saved {
            Ok(true) => {
                if let Some(conversation) = &mut self.view.conversation {
                    conversation.chat.params = edits.params;
                    conversation.chat.headers = edits.headers;
                    conversation.chat.preview_before_send = edits.preview_before_send;
                }
                self.set_status("Params saved".to_string());
            }
            Ok(false) => self.set_status("That chat is gone".to_string()),
            Err(error) => self.set_status(format!("Cannot save the params: {error}")),
        }
        self.needs_redraw = true;
    }
}
