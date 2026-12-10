//! Selecting, editing and deleting stored messages.
//!
//! This module never rewrites a whole tail; regeneration and the user-message
//! replacement live in `rewind`, which validates the request first. Every
//! write happens on the UI loop, and this module must not perform HTTP.

use ratatui::widgets::Block;

use crate::storage::{ChatId, Message, MessageId, Role};

use super::super::effects::Effect;
use super::super::screens::confirm::{Confirm, ConfirmKind};
use super::super::screens::exchange_log::ExchangeLog;
use super::{App, Focus, Screen};

/// A message loaded into the prompt for editing.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EditTarget {
    /// The chat the message belongs to.
    pub(crate) chat_id: ChatId,
    /// The message being edited.
    pub(crate) message_id: MessageId,
    /// Its zero-based position, used to cut the history.
    pub(crate) position: i64,
    /// Whether this is a user message or a reply.
    pub(crate) role: Role,
}

impl App {
    /// Select the older neighbouring message.
    pub(super) fn select_previous_message(&mut self) -> Vec<Effect> {
        self.move_message_selection(-1);
        Vec::new()
    }

    /// Select the newer neighbouring message.
    pub(super) fn select_next_message(&mut self) -> Vec<Effect> {
        self.move_message_selection(1);
        Vec::new()
    }

    /// Move the message selection by `delta`, starting at the nearest end.
    fn move_message_selection(&mut self, delta: isize) {
        let Some(conversation) = &self.conversation else {
            self.set_status("No chat open".to_string());
            return;
        };
        if conversation.messages.is_empty() {
            self.set_status("This chat has no messages".to_string());
            return;
        }
        let current = self.selected_message.and_then(|id| {
            conversation
                .messages
                .iter()
                .position(|message| message.id == id)
        });
        let next = match current {
            None if delta < 0 => conversation.messages.len() - 1,
            None => 0,
            Some(index) if delta < 0 => index.saturating_sub(1),
            Some(index) => (index + 1).min(conversation.messages.len() - 1),
        };
        self.selected_message = Some(conversation.messages[next].id);
        self.needs_redraw = true;
    }

    /// Load the selected message into the prompt for editing.
    pub(super) fn edit_selected_message(&mut self) -> Vec<Effect> {
        let Some(message) = self.selected_message().cloned() else {
            self.set_status("Select a message first".to_string());
            return Vec::new();
        };
        let Some(chat_id) = self
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.id)
        else {
            self.set_status("No chat open".to_string());
            return Vec::new();
        };
        if self.generations.is_streaming(chat_id) {
            self.set_status("This chat is replying; Esc stops it".to_string());
            return Vec::new();
        }

        self.edit = Some(EditTarget {
            chat_id,
            message_id: message.id,
            position: message.position,
            role: message.role,
        });
        // A user message comes back with its own images; an assistant reply
        // never carries chips. Chips from the previous prompt are dropped.
        if message.role == Role::User {
            self.restore_images(&message.attachments);
        } else {
            self.clear_pending_images();
        }
        self.set_prompt(&message.content);
        let title = match message.role {
            Role::User => " Editing message ",
            Role::Assistant => " Editing reply ",
        };
        self.prompt.set_block(Block::bordered().title(title));
        self.focus = Focus::Prompt;
        self.status = Some(match message.role {
            Role::User => "Editing the message. Enter replaces it after confirmation; Esc cancels."
                .to_string(),
            Role::Assistant => {
                "Editing the reply. Enter saves it in place; Esc cancels.".to_string()
            }
        });
        Vec::new()
    }

    /// Save the edited reply in place, without sending anything.
    pub(super) fn save_assistant_edit(&mut self) -> Vec<Effect> {
        let Some(target) = self.edit else {
            return Vec::new();
        };
        if target.role != Role::Assistant {
            return Vec::new();
        }
        let text = self.prompt_text();
        match self.store.edit_assistant(target.message_id, &text) {
            Ok(true) => {
                self.clear_cached_markdown(target.message_id);
                self.clear_edit_state();
                self.reload_open_messages();
                self.status = Some("Reply edited".to_string());
            }
            Ok(false) => {
                self.clear_edit_state();
                self.reload_open_messages();
                self.status = Some("That message is gone".to_string());
            }
            Err(error) => self.status = Some(format!("Cannot edit the reply: {error}")),
        }
        Vec::new()
    }

    /// Leave edit mode without changing the stored message.
    pub(super) fn cancel_edit(&mut self) -> Vec<Effect> {
        if self.edit.take().is_some() {
            self.clear_edit_state();
            self.status = Some("Edit cancelled".to_string());
        }
        Vec::new()
    }

    /// Clear the prompt and the state that made it an edit.
    fn clear_edit_state(&mut self) {
        self.edit = None;
        self.pending_rewind = None;
        self.clear_pending_images();
        self.prompt = super::new_prompt();
        self.needs_redraw = true;
    }

    /// Ask for confirmation before deleting the selected message.
    pub(super) fn delete_selected_message(&mut self) -> Vec<Effect> {
        let Some(message) = self.selected_message().cloned() else {
            self.set_status("Select a message first".to_string());
            return Vec::new();
        };
        let Some(chat_id) = self
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.id)
        else {
            self.set_status("No chat open".to_string());
            return Vec::new();
        };
        if self.generations.is_streaming(chat_id) {
            self.set_status("This chat is replying; Esc stops it".to_string());
            return Vec::new();
        }
        let later = match self.store.count_after(chat_id, message.position) {
            Ok(later) => later,
            Err(error) => {
                self.set_status(format!("Cannot read the messages: {error}"));
                return Vec::new();
            }
        };
        let message_text = if later == 0 {
            "Delete this message? This deletes 1 message; no later messages follow it.".to_string()
        } else if later == 1 {
            "Delete this message? This deletes 1 message; 1 later message moves up.".to_string()
        } else {
            format!("Delete this message? This deletes 1 message; {later} later messages move up.")
        };
        self.screen = Some(Screen::Confirm(Confirm::new(
            "Delete message",
            message_text,
            ConfirmKind::DeleteMessage(message.id),
        )));
        Vec::new()
    }

    /// Copy the selected message's text.
    pub(super) fn copy_selected_message(&mut self) -> Vec<Effect> {
        let text = {
            let Some(message) = self.selected_message() else {
                self.set_status("Select a message first".to_string());
                return Vec::new();
            };
            if message.content.is_empty() {
                self.set_status("That message is empty".to_string());
                return Vec::new();
            }
            message.content.clone()
        };
        vec![Effect::CopyToClipboard { text }]
    }

    /// Open the exchange log at the selected reply's exchange.
    pub(super) fn show_selected_exchange(&mut self) -> Vec<Effect> {
        let Some(message) = self.selected_message().cloned() else {
            self.set_status("Select a reply first".to_string());
            return Vec::new();
        };
        if message.role != Role::Assistant {
            self.set_status("Only an assistant reply has an exchange".to_string());
            return Vec::new();
        }
        let Some(chat) = self
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.clone())
        else {
            self.set_status("No chat open".to_string());
            return Vec::new();
        };
        let exchanges = match self.store.list_exchanges(chat.id) {
            Ok(exchanges) => exchanges,
            Err(error) => {
                self.set_status(format!("Cannot read the exchange log: {error}"));
                return Vec::new();
            }
        };
        let Some(exchange) = exchanges
            .iter()
            .rev()
            .find(|exchange| exchange.message_id == Some(message.id))
        else {
            self.set_status("No exchange is logged for this reply".to_string());
            return Vec::new();
        };
        let id = exchange.id;
        self.screen = Some(Screen::ExchangeLog(ExchangeLog::new(
            &chat.title,
            exchanges,
        )));
        self.show_exchange(id);
        Vec::new()
    }

    /// Delete one confirmed message.
    pub(super) fn confirm_delete_message(&mut self, id: MessageId) -> Vec<Effect> {
        match self.store.delete_message(id) {
            Ok(true) => {
                self.clear_cached_markdown(id);
                if self.selected_message == Some(id) {
                    self.selected_message = None;
                }
                self.reload_open_messages();
                self.status = Some("Message deleted".to_string());
            }
            Ok(false) => self.status = Some("That message is gone".to_string()),
            Err(error) => self.set_status(format!("Cannot delete the message: {error}")),
        }
        Vec::new()
    }

    /// The stored history before `position`, which is what a rewind leaves.
    pub(super) fn messages_before(
        &self,
        chat_id: ChatId,
        position: i64,
    ) -> Result<Vec<Message>, String> {
        let messages = self
            .store
            .messages(chat_id)
            .map_err(|error| format!("Cannot read the messages: {error}"))?;
        Ok(messages
            .into_iter()
            .filter(|message| message.position < position)
            .collect())
    }
}
