//! Opening the request preview, sending from it, and keeping its body as params.
//!
//! The preview is assembled on the UI loop from the same `assemble_request`
//! path that sends. This module must not perform HTTP or render anything.

use serde_json::{Map, Value};

use crate::engine::UserDraft;
use crate::providers::adapter_for;
use crate::storage::{Chat, Role};
use crate::wire::WireRequest;

use super::super::effects::Effect;
use super::super::screens::confirm::RewindAction;
use super::super::screens::request_preview::RequestPreview;
use super::rewind::PendingRewind;
use super::{App, Screen};

/// The env var used when a provider has no key at all (local endpoints).
const DEFAULT_KEY_ENV: &str = "OPEN_PROMPTS_API_KEY";

impl App {
    /// Show the request for the current prompt without sending it (F5).
    pub(super) fn preview_request(&mut self) -> Vec<Effect> {
        let Some(conversation) = self.view.conversation.as_ref() else {
            self.set_status("No chat open".to_string());
            return Vec::new();
        };
        let chat = conversation.chat.clone();
        if self.generations.is_streaming(chat.id) {
            self.set_status("This chat is already replying; Esc stops it".to_string());
            return Vec::new();
        }
        if self.editing_role() == Some(Role::Assistant) {
            self.set_status("Editing a reply: Enter saves it; Esc cancels".to_string());
            return Vec::new();
        }
        let text = self.prompt_text();
        let images = self.draft_images();
        let draft = if text.trim().is_empty() && images.is_empty() {
            None
        } else {
            Some(UserDraft { text, images })
        };
        let rewind = self
            .composer
            .edit
            .filter(|edit| edit.chat_id == chat.id && edit.role == Role::User)
            .map(|edit| edit.position);
        if rewind.is_some() && draft.is_none() {
            self.set_status("Type the edited message before previewing".to_string());
            return Vec::new();
        }
        let wire = match self.assemble_for_send(&chat, draft.as_ref(), rewind) {
            Ok(wire) => wire,
            Err(error) => {
                self.set_status(error);
                return Vec::new();
            }
        };
        if let Some(position) = rewind {
            self.composer.pending_rewind = Some(PendingRewind {
                action: RewindAction::ReplaceUser,
                chat: chat.clone(),
                position,
                draft: draft.clone(),
                wire: None,
                edited: true,
            });
        }
        self.open_preview(&chat, wire, draft);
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
    ///
    /// A preview opened for a rewind becomes a confirmation first; the
    /// deletion happens only if the user confirms.
    pub(super) fn send_previewed(
        &mut self,
        wire: WireRequest,
        draft: Option<UserDraft>,
    ) -> Vec<Effect> {
        if let Some(pending) = self.composer.pending_rewind.take() {
            return self.open_rewind_confirm(PendingRewind {
                wire: Some(wire),
                draft,
                edited: true,
                ..pending
            });
        }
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
        let Some(conversation) = self.view.conversation.as_ref() else {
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
                if let Some(conversation) = &mut self.view.conversation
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
