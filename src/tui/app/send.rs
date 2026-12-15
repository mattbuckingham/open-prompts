//! Turning the prompt into a stored user message and a running generation.
//!
//! The request is assembled before the user message is saved, so a blocked send
//! (missing prompt file, reserved param) leaves no half-written exchange. A send
//! reviewed in the preview is prepared the same way, with the edited body and
//! `edited = true` in its exchange. `effects.rs` spawns the HTTP task; this
//! module never performs it.

use crate::engine::{self, AppEvent, UserDraft};
use crate::providers::Accumulator;
use crate::storage::{Chat, ChatId, ExchangeId, NewExchange, NewMessage, Role};
use crate::title;
use crate::wire::WireRequest;

use super::super::effects::Effect;
use super::super::screens::confirm::{Confirm, ConfirmKind, RewindAction};
use super::rewind::PendingRewind;
use super::{App, Screen};

/// Everything an effect needs to spawn one send.
pub(crate) struct PreparedSend {
    /// The chat expecting the reply.
    pub(crate) chat_id: ChatId,
    /// The assembled request, with attachment placeholders.
    pub(crate) wire: WireRequest,
    /// The body with placeholders expanded.
    pub(crate) body: String,
    /// Collects this provider's stream.
    pub(crate) accumulator: Accumulator,
    /// The exchange row this send updates.
    pub(crate) exchange_id: ExchangeId,
}

impl App {
    /// Handle Enter: save an edited reply, preview the request first, or send
    /// it immediately. Editing a user message always replaces it through a
    /// confirmation, so its request is assembled from the history before it.
    pub(super) fn request_send(&mut self) -> Vec<Effect> {
        self.send_prompt(true)
    }

    /// The send path, with the large-image confirmation skipped once the user
    /// has accepted it.
    pub(super) fn send_prompt(&mut self, check_large: bool) -> Vec<Effect> {
        if self.editing_role() == Some(Role::Assistant) {
            return self.save_assistant_edit();
        }
        let Some((chat, draft)) = self.current_draft() else {
            return Vec::new();
        };
        let rewind = self
            .composer
            .edit
            .filter(|edit| edit.chat_id == chat.id && edit.role == Role::User)
            .map(|edit| edit.position);
        let preview = self.preview_enabled(&chat);
        if self.confirm_large_send(check_large, preview) {
            return Vec::new();
        }
        if rewind.is_none() && !preview {
            return vec![Effect::Send];
        }

        let wire = match self.assemble_for_send(&chat, Some(&draft), rewind) {
            Ok(wire) => wire,
            Err(error) => {
                self.set_status(error);
                return Vec::new();
            }
        };
        let Some(position) = rewind else {
            self.open_preview(&chat, wire, Some(draft));
            return Vec::new();
        };
        if preview {
            self.composer.pending_rewind = Some(PendingRewind {
                action: RewindAction::ReplaceUser,
                chat: chat.clone(),
                position,
                draft: Some(draft.clone()),
                wire: None,
                edited: true,
            });
            self.open_preview(&chat, wire, Some(draft));
            Vec::new()
        } else {
            self.open_rewind_confirm(PendingRewind {
                action: RewindAction::ReplaceUser,
                chat,
                position,
                draft: Some(draft),
                wire: Some(wire),
                edited: false,
            })
        }
    }

    /// Ask before an oversized send; returns true when it opened the dialog.
    ///
    /// A preview is the user's own review, so it needs no second warning.
    fn confirm_large_send(&mut self, check_large: bool, preview: bool) -> bool {
        if !check_large || preview {
            return false;
        }
        let Some(message) = self.large_image_warning() else {
            return false;
        };
        self.screen = Some(Screen::Confirm(Confirm::with_verb(
            "Large images",
            message,
            "send",
            ConfirmKind::SendLargeImages,
        )));
        self.needs_redraw = true;
        true
    }

    /// Assemble the request from the history the send will leave behind.
    pub(super) fn assemble_for_send(
        &self,
        chat: &Chat,
        draft: Option<&UserDraft>,
        rewind: Option<i64>,
    ) -> Result<WireRequest, String> {
        let messages = match rewind {
            Some(position) => self.messages_before(chat.id, position)?,
            None => self
                .store
                .messages(chat.id)
                .map_err(|error| format!("Cannot read the messages: {error}"))?,
        };
        engine::assemble_request_from_messages(&self.config, chat, &messages, draft)
            .map_err(|error| error.to_string())
    }

    /// Whether this chat asks for the request preview before sending.
    pub(super) fn preview_enabled(&self, chat: &Chat) -> bool {
        chat.preview_before_send
            .unwrap_or(self.config.settings.preview_before_send)
    }

    /// The chat and draft to send, after the checks every send path shares.
    fn current_draft(&mut self) -> Option<(Chat, UserDraft)> {
        let Some(conversation) = self.view.conversation.as_ref() else {
            self.set_status(super::no_chat_status());
            return None;
        };
        let chat = conversation.chat.clone();
        if self.generations.is_streaming(chat.id) {
            self.set_status("This chat is already replying; Esc stops it".to_string());
            return None;
        }
        let text = self.prompt_text();
        let images = self.draft_images();
        if text.trim().is_empty() && images.is_empty() {
            self.set_status("Type a message or attach an image before sending".to_string());
            return None;
        }
        let draft = UserDraft { text, images };
        Some((chat, draft))
    }

    /// Assemble, validate and save the prompt, ready for `effects` to send.
    pub(crate) fn prepare_send(&mut self) -> Option<PreparedSend> {
        let (chat, draft) = self.current_draft()?;
        // The draft is included by the assembler, so the request and the saved
        // history are the same turn. Nothing is written if this is blocked.
        let wire = match engine::assemble_request(&self.config, &self.store, &chat, Some(&draft)) {
            Ok(wire) => wire,
            Err(error) => {
                self.set_status(error.to_string());
                return None;
            }
        };
        self.finish_send(&chat, Some(&draft), wire, false, None)
    }

    /// Send the body the user reviewed in the preview, once.
    pub(crate) fn prepare_edited_send(
        &mut self,
        wire: WireRequest,
        draft: Option<UserDraft>,
    ) -> Option<PreparedSend> {
        let Some(conversation) = self.view.conversation.as_ref() else {
            self.set_status(super::no_chat_status());
            return None;
        };
        let chat = conversation.chat.clone();
        if self.generations.is_streaming(chat.id) {
            self.set_status("This chat is already replying; Esc stops it".to_string());
            return None;
        }
        self.finish_send(&chat, draft.as_ref(), wire, true, None)
    }

    /// Save the user turn, start the exchange and render the body to send.
    ///
    /// With `rewind`, first delete the message at `position` and everything
    /// after it, optionally appending `draft` as the replacement, in one
    /// transaction. The wire must already have been assembled from the history
    /// before the cut.
    pub(super) fn finish_send(
        &mut self,
        chat: &Chat,
        draft: Option<&UserDraft>,
        wire: WireRequest,
        edited: bool,
        rewind: Option<i64>,
    ) -> Option<PreparedSend> {
        // Load the image bytes before saving anything, so a missing stored
        // file blocks the send instead of leaving a message without its images.
        let images = match self.attachment_bytes() {
            Ok(images) => images,
            Err(error) => {
                self.set_status(format!("Cannot load the images: {error}"));
                return None;
            }
        };
        self.status = None;
        if !self.write_turn(chat, draft, rewind) {
            return None;
        }
        self.reload_open_messages();

        let exchange_id = self.start_exchange(chat, &wire, edited)?;
        let body = match wire.body_for_sending(&images) {
            Ok(body) => body,
            Err(error) => {
                self.set_status(format!("Cannot render the body: {error}"));
                return None;
            }
        };
        let Some(provider) = self.config.providers.get(&chat.provider) else {
            self.set_status(format!("Provider `{}` is not configured", chat.provider));
            return None;
        };
        Some(PreparedSend {
            chat_id: chat.id,
            wire,
            body,
            accumulator: crate::providers::adapter_for(provider.provider_type).new_accumulator(),
            exchange_id,
        })
    }

    /// Save the new turn, or replace the tail from `rewind`, before sending.
    ///
    /// The attachment rows and links are written in the same transaction as
    /// the message, so a chip is never lost from a stored turn.
    fn write_turn(&mut self, chat: &Chat, draft: Option<&UserDraft>, rewind: Option<i64>) -> bool {
        let links: Vec<_> = if draft.is_some() {
            self.composer
                .pending_images
                .iter()
                .map(|image| (image.attachment(), image.filename.clone()))
                .collect()
        } else {
            Vec::new()
        };
        if let Some(position) = rewind {
            let replacement = draft.map(|draft| NewMessage::user(draft.text.clone()));
            if let Err(error) =
                self.store
                    .rewind_from(chat.id, position, replacement.as_ref(), &links)
            {
                self.set_status(format!("Cannot rewrite the history: {error}"));
                return false;
            }
            self.composer.reset(true);
            self.view.selected_message = None;
            // The deleted turns may have cached renderings of their own.
            self.clear_render_cache();
        } else if let Some(draft) = draft {
            let first_message = self
                .store
                .count_after(chat.id, -1)
                .map(|count| count == 0)
                .unwrap_or(false);
            if let Err(error) =
                self.store
                    .append_message(chat.id, &NewMessage::user(draft.text.clone()), &links)
            {
                self.set_status(format!("Cannot save the message: {error}"));
                return false;
            }
            if first_message && chat.title == "New chat" {
                self.set_first_title(chat.id, &draft.text);
            }
            self.composer.reset(true);
        }
        true
    }

    /// Name a new chat after its first user message (F2).
    ///
    /// A chat whose title is no longer "New chat" was renamed by the user, so
    /// it keeps that name.
    fn set_first_title(&mut self, chat_id: ChatId, prompt: &str) {
        let title = title::from_prompt(prompt, 48, true);
        match self.store.rename_chat(chat_id, &title) {
            Ok(true) => {
                if let Some(conversation) = &mut self.view.conversation
                    && conversation.chat.id == chat_id
                {
                    conversation.chat.title = title;
                }
                self.reload_chats();
            }
            Ok(false) => {}
            Err(error) => self.set_status(format!("Cannot title the chat: {error}")),
        }
    }

    /// Record the exchange row before the send starts.
    fn start_exchange(
        &mut self,
        chat: &Chat,
        wire: &WireRequest,
        edited: bool,
    ) -> Option<ExchangeId> {
        let request = match wire.to_log_json() {
            Ok(request) => request,
            Err(error) => {
                self.set_status(format!("Cannot log the request: {error}"));
                return None;
            }
        };
        match self.store.start_exchange(&NewExchange {
            chat_id: chat.id,
            message_id: None,
            request,
            edited,
        }) {
            Ok(id) => Some(id),
            Err(error) => {
                self.set_status(format!("Cannot start the exchange: {error}"));
                None
            }
        }
    }

    /// Apply one report from a running generation.
    pub(crate) fn handle_stream_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Stream { chat_id, event } => {
                self.generations.apply(chat_id, &event);
                self.needs_redraw = true;
            }
            AppEvent::Finished {
                chat_id,
                exchange_id,
                outcome,
            } => self.finish_generation(chat_id, exchange_id, outcome),
        }
    }

    /// Save a finished generation and refresh the open chat.
    fn finish_generation(
        &mut self,
        chat_id: ChatId,
        exchange_id: ExchangeId,
        outcome: engine::SendOutcome,
    ) {
        let chat = match self
            .view
            .conversation
            .as_ref()
            .filter(|conversation| conversation.chat.id == chat_id)
        {
            Some(conversation) => conversation.chat.clone(),
            None => match self.store.chat(chat_id) {
                Ok(Some(chat)) => chat,
                Ok(None) => {
                    // The chat was deleted mid-stream; drop the entry so it
                    // cannot keep sounding like a running generation.
                    self.generations.remove(chat_id);
                    self.set_status(format!("Chat {chat_id} disappeared"));
                    return;
                }
                Err(error) => {
                    self.generations.remove(chat_id);
                    self.set_status(format!("Cannot load chat {chat_id}: {error}"));
                    return;
                }
            },
        };
        let secrets = engine::secrets_for(&self.config, &chat);
        if let Err(error) =
            self.generations
                .finish(&mut self.store, &chat, exchange_id, outcome, &secrets)
        {
            self.set_status(format!("Cannot save the reply: {error}"));
            return;
        }
        if self
            .view
            .conversation
            .as_ref()
            .is_some_and(|conversation| conversation.chat.id == chat_id)
        {
            self.reload_open_messages();
        }
        self.needs_redraw = true;
    }

    /// Re-read the open chat's messages after the store changed.
    pub(super) fn reload_open_messages(&mut self) {
        let Some(chat_id) = self.view.conversation.as_ref().map(|c| c.chat.id) else {
            return;
        };
        match self.store.messages(chat_id) {
            Ok(messages) => {
                if self
                    .view
                    .selected_message
                    .is_some_and(|id| !messages.iter().any(|message| message.id == id))
                {
                    self.view.selected_message = None;
                }
                if self.composer.edit.is_some_and(|edit| {
                    !messages.iter().any(|message| message.id == edit.message_id)
                }) {
                    self.composer.edit = None;
                    self.composer.prompt = super::new_prompt(&super::placeholder(true));
                }
                if let Some(conversation) = &mut self.view.conversation {
                    conversation.messages = messages;
                }
                self.needs_redraw = true;
            }
            Err(error) => self.set_status(format!("Cannot load the messages: {error}")),
        }
    }
}
