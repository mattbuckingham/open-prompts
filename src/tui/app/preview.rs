//! Opening the request preview, sending from it, and keeping its body as params.
//!
//! The preview is assembled on the UI loop from the same `assemble_request`
//! path that sends. This module must not perform HTTP or render anything.

use serde_json::{Map, Value};

use crate::engine::{self, UserDraft};
use crate::providers::adapter_for;
use crate::storage::Chat;
use crate::wire::WireRequest;

use super::super::effects::Effect;
use super::super::screens::request_preview::RequestPreview;
use super::{App, Screen};

/// The env var used when a provider has no key at all (local endpoints).
const DEFAULT_KEY_ENV: &str = "OPEN_PROMPTS_API_KEY";

impl App {
    /// Show the request for the current prompt without sending it (F5).
    pub(super) fn preview_request(&mut self) -> Vec<Effect> {
        let Some(conversation) = self.conversation.as_ref() else {
            self.set_status("No chat open".to_string());
            return Vec::new();
        };
        let chat = conversation.chat.clone();
        if self.generations.is_streaming(chat.id) {
            self.set_status("This chat is already replying; Esc stops it".to_string());
            return Vec::new();
        }
        let text = self.prompt_text();
        let draft = if text.trim().is_empty() {
            None
        } else {
            Some(UserDraft {
                text,
                images: Vec::new(),
            })
        };
        match engine::assemble_request(&self.config, &self.store, &chat, draft.as_ref()) {
            Ok(wire) => self.open_preview(&chat, wire, draft),
            Err(error) => self.set_status(error.to_string()),
        }
        Vec::new()
    }

    /// Show the assembled request over the app.
    pub(super) fn open_preview(
        &mut self,
        chat: &Chat,
        wire: WireRequest,
        draft: Option<UserDraft>,
    ) {
        let Some(provider) = self.config.providers.get(&chat.provider) else {
            self.set_status(format!("Provider `{}` is not configured", chat.provider));
            return;
        };
        let key = provider.resolved_api_key().unwrap_or_default();
        // A local provider has no key, so any valid name works; a key that only
        // exists in the config file has no env var the command could read.
        let key_env = provider.api_key_env.clone().or_else(|| {
            if key.is_empty() {
                Some(DEFAULT_KEY_ENV.to_string())
            } else {
                None
            }
        });
        let reserved = adapter_for(provider.provider_type).reserved_body_keys();
        self.screen = Some(Screen::Preview(Box::new(RequestPreview::new(
            &chat.provider,
            wire,
            draft,
            key_env,
            key,
            reserved,
        ))));
        self.needs_redraw = true;
    }

    /// Send the preview's body once, leaving the chat params alone.
    pub(super) fn send_previewed(
        &mut self,
        wire: WireRequest,
        draft: Option<UserDraft>,
    ) -> Vec<Effect> {
        match self.prepare_edited_send(wire, draft) {
            Some(prepared) => {
                self.pending_send = Some(prepared);
                vec![Effect::Send]
            }
            None => Vec::new(),
        }
    }

    /// Keep the preview's non-reserved body fields as the chat params.
    pub(super) fn keep_preview_params(&mut self, params: Map<String, Value>) {
        let Some(conversation) = self.conversation.as_ref() else {
            self.set_status("No chat open".to_string());
            return;
        };
        let chat_id = conversation.chat.id;
        let headers = conversation.chat.headers.clone();
        let preview_before_send = conversation.chat.preview_before_send;
        match self
            .store
            .set_chat_request_settings(chat_id, &params, &headers, preview_before_send)
        {
            Ok(true) => {
                if let Some(conversation) = &mut self.conversation
                    && conversation.chat.id == chat_id
                {
                    conversation.chat.params = params;
                }
                self.set_status("Params saved".to_string());
            }
            Ok(false) => self.set_status("That chat is gone".to_string()),
            Err(error) => self.set_status(format!("Cannot save the params: {error}")),
        }
        self.needs_redraw = true;
    }
}
