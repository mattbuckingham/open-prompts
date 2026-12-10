//! Regenerating a reply and the confirmation that guards a history rewrite.
//!
//! The request is assembled from the history before the cut, so a blocked send
//! leaves the stored messages untouched. This module must not perform HTTP.

use crate::engine::{self, UserDraft};
use crate::storage::{Chat, Role};
use crate::wire::WireRequest;

use super::super::effects::Effect;
use super::super::screens::confirm::{Confirm, ConfirmKind, RewindAction};
use super::{App, Screen};

/// A rewind that has a checked request but is waiting for confirmation.
pub(crate) struct PendingRewind {
    /// Replace a user message, or regenerate from a reply.
    pub(crate) action: RewindAction,
    /// The chat the rewind belongs to.
    pub(crate) chat: Chat,
    /// The position of the message being replaced or regenerated from.
    pub(crate) position: i64,
    /// The replacement user turn, when the action has one.
    pub(crate) draft: Option<UserDraft>,
    /// The request assembled from the history before the cut.
    ///
    /// `None` while the request preview is open; the preview supplies its
    /// possibly edited body when the user sends it.
    pub(crate) wire: Option<WireRequest>,
    /// Whether the request came from the preview and should be logged as edited.
    pub(crate) edited: bool,
}

impl App {
    /// Delete the selected reply and what follows, then request a new reply.
    pub(super) fn regenerate_selected_message(&mut self) -> Vec<Effect> {
        let Some(message) = self.selected_message().cloned() else {
            self.set_status("Select a reply first".to_string());
            return Vec::new();
        };
        if message.role != Role::Assistant {
            self.set_status("Only an assistant reply can be regenerated".to_string());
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
        if self.generations.is_streaming(chat.id) {
            self.set_status("This chat is replying; Esc stops it".to_string());
            return Vec::new();
        }

        let wire = match self.wire_before(&chat, message.position) {
            Ok(wire) => wire,
            Err(error) => {
                self.set_status(error);
                return Vec::new();
            }
        };
        if self.preview_enabled(&chat) {
            self.pending_rewind = Some(PendingRewind {
                action: RewindAction::Regenerate,
                chat: chat.clone(),
                position: message.position,
                draft: None,
                wire: None,
                edited: true,
            });
            self.open_preview(&chat, wire, None);
            Vec::new()
        } else {
            self.open_rewind_confirm(PendingRewind {
                action: RewindAction::Regenerate,
                chat,
                position: message.position,
                draft: None,
                wire: Some(wire),
                edited: false,
            })
        }
    }

    /// Assemble the regenerated request from the history before `position`.
    fn wire_before(&self, chat: &Chat, position: i64) -> Result<WireRequest, String> {
        let messages = self.messages_before(chat.id, position)?;
        engine::assemble_request_from_messages(&self.config, chat, &messages, None)
            .map_err(|error| error.to_string())
    }

    /// Open the confirmation for a checked rewind.
    pub(super) fn open_rewind_confirm(&mut self, pending: PendingRewind) -> Vec<Effect> {
        let later = match self.store.count_after(pending.chat.id, pending.position) {
            Ok(later) => later,
            Err(error) => {
                self.set_status(format!("Cannot read the messages: {error}"));
                return Vec::new();
            }
        };
        let (title, message, verb) = match pending.action {
            RewindAction::ReplaceUser => {
                let message = if later == 0 {
                    "Replace this message? No later messages will be deleted.".to_string()
                } else {
                    format!(
                        "Replace this message and delete {}?",
                        message_count(later, "later message")
                    )
                };
                ("Replace message", message, "replace")
            }
            RewindAction::Regenerate => {
                let deleted = later + 1;
                let tail = if later == 0 {
                    "this reply".to_string()
                } else {
                    format!("this reply and {}", message_count(later, "later message"))
                };
                (
                    "Regenerate reply",
                    format!(
                        "Regenerate from this reply?\nThis deletes {}: {tail}.",
                        message_count(deleted, "message")
                    ),
                    "regenerate",
                )
            }
        };
        self.screen = Some(Screen::Confirm(Confirm::with_verb(
            title,
            message,
            verb,
            ConfirmKind::Rewind(pending.action),
        )));
        self.pending_rewind = Some(pending);
        self.needs_redraw = true;
        Vec::new()
    }

    /// Perform a confirmed rewind and start its send.
    pub(super) fn confirm_rewind(&mut self, action: RewindAction) -> Vec<Effect> {
        let Some(pending) = self.pending_rewind.take() else {
            self.set_status("That confirmation has expired".to_string());
            return Vec::new();
        };
        if pending.action != action {
            self.set_status("That confirmation has expired".to_string());
            return Vec::new();
        }
        if pending.action == RewindAction::ReplaceUser && pending.draft.is_none() {
            self.set_status("The replacement message is empty".to_string());
            return Vec::new();
        }
        let Some(wire) = pending.wire else {
            self.set_status("The request has not been assembled".to_string());
            return Vec::new();
        };
        match self.finish_send(
            &pending.chat,
            pending.draft.as_ref(),
            wire,
            pending.edited,
            Some(pending.position),
        ) {
            Some(prepared) => {
                self.pending_send = Some(prepared);
                vec![Effect::Send]
            }
            None => Vec::new(),
        }
    }

    /// Clear a pending rewind when its confirmation is cancelled.
    pub(super) fn cancel_confirm(&mut self, kind: ConfirmKind) {
        if matches!(kind, ConfirmKind::Rewind(_)) {
            self.pending_rewind = None;
        }
    }
}

/// "1 message" or "3 messages", with the noun singularized when needed.
fn message_count(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}
