//! Selecting, editing and deleting stored messages.
//!
//! Regeneration and user-message replacement live in `rewind`. Every write happens on the UI loop; no HTTP.

use ratatui::widgets::Block;

use crate::storage::{ChatId, Message, MessageId, Role};

use super::super::effects::Effect;
use super::super::markdown;
use super::super::screens::code_blocks::CodeBlocks;
use super::super::screens::confirm::{Confirm, ConfirmKind};
use super::super::screens::exchange_log::ExchangeLog;
use super::{App, Focus, MessageSpan, Screen};

/// Lines an arrow moves the conversation inside a tall selected message.
const ARROW_SCROLL_LINES: usize = 3;

/// Whether an arrow scrolls inside the selected message or steps past it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ArrowMove {
    Scroll(usize),
    Step,
    Stay,
}

/// Which way to reveal an off-screen selected message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RevealDirection {
    Up,
    Down,
    Nearest,
}

fn reveal_direction(delta: isize) -> RevealDirection {
    if delta < 0 {
        RevealDirection::Up
    } else {
        RevealDirection::Down
    }
}

/// The scroll offset that reveals an entirely off-screen message, or `None`
/// when any line of it is already in the visible window.
pub(super) fn reveal_offset(
    span: (usize, usize),
    offset: usize,
    visible_rows: usize,
    direction: RevealDirection,
) -> Option<usize> {
    let bottom = offset.saturating_add(visible_rows);
    if span.0 < bottom && span.1 > offset {
        return None;
    }
    let reveal_end = match direction {
        RevealDirection::Up => true,
        RevealDirection::Down => false,
        RevealDirection::Nearest => span.1 <= offset,
    };
    Some(if reveal_end {
        span.1.saturating_sub(visible_rows)
    } else {
        span.0
    })
}

/// `offset` is the first visible line and `visible_rows` is the pane height.
/// An arrow scrolls through a tall message until its relevant edge is visible,
/// then steps to the neighbouring message when there is one.
pub(super) fn arrow_move(
    up: bool,
    span: (usize, usize),
    offset: usize,
    visible_rows: usize,
    has_neighbor: bool,
) -> ArrowMove {
    if up {
        if span.0 < offset {
            let step = (offset - span.0).min(ARROW_SCROLL_LINES);
            ArrowMove::Scroll(offset - step)
        } else if has_neighbor {
            ArrowMove::Step
        } else {
            ArrowMove::Stay
        }
    } else {
        let bottom = offset.saturating_add(visible_rows);
        // `span.1` is exclusive; the last display line is `span.1 - 1`.
        let last_line = span.1.saturating_sub(1);
        if last_line >= bottom {
            let step = (last_line - bottom + 1).min(ARROW_SCROLL_LINES);
            ArrowMove::Scroll(offset.saturating_add(step))
        } else if has_neighbor {
            ArrowMove::Step
        } else {
            ArrowMove::Stay
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct EditTarget {
    pub(crate) chat_id: ChatId,
    pub(crate) message_id: MessageId,
    /// Zero-based position, used to cut the history.
    pub(crate) position: i64,
    pub(crate) role: Role,
}

impl App {
    pub(super) fn select_previous_message(&mut self) -> Vec<Effect> {
        self.move_message_selection(-1);
        Vec::new()
    }

    pub(super) fn select_next_message(&mut self) -> Vec<Effect> {
        self.move_message_selection(1);
        Vec::new()
    }

    pub(super) fn step_previous_message(&mut self) -> Vec<Effect> {
        self.scroll_or_step_message(-1);
        Vec::new()
    }

    pub(super) fn step_next_message(&mut self) -> Vec<Effect> {
        self.scroll_or_step_message(1);
        Vec::new()
    }

    fn move_message_selection(&mut self, delta: isize) {
        if !self.ensure_messages() {
            return;
        }
        self.view.move_message_selection(delta);
        self.scroll_selected_into_view(reveal_direction(delta));
        self.needs_redraw = true;
    }

    fn scroll_or_step_message(&mut self, delta: isize) {
        if !self.ensure_messages() {
            return;
        }
        let Some(span) = self.selected_span() else {
            self.move_message_selection(delta);
            return;
        };
        let max_back = usize::from(self.view.max_scroll_back.get());
        let visible = usize::from(self.view.visible_rows.get()).max(1);
        let mut offset = max_back.saturating_sub(usize::from(self.view.scroll_back));
        if span.end <= offset || span.start >= offset.saturating_add(visible) {
            self.scroll_selected_into_view(RevealDirection::Nearest);
            offset = max_back.saturating_sub(usize::from(self.view.scroll_back));
        }
        let has_neighbor = self.selected_has_neighbor(delta);
        match arrow_move(
            delta < 0,
            (span.start, span.end),
            offset,
            visible,
            has_neighbor,
        ) {
            ArrowMove::Scroll(new_offset) => {
                let new_offset = new_offset.min(max_back);
                let scroll_back = u16::try_from(max_back - new_offset).unwrap_or(u16::MAX);
                self.view.scroll_back = scroll_back;
            }
            ArrowMove::Step => {
                self.view.move_message_selection(delta);
                self.scroll_selected_into_view(reveal_direction(delta));
            }
            ArrowMove::Stay => {}
        }
        self.needs_redraw = true;
    }

    fn ensure_messages(&mut self) -> bool {
        let Some(conversation) = &self.view.conversation else {
            self.set_status(super::no_chat_status());
            return false;
        };
        if conversation.messages.is_empty() {
            self.set_status("This chat has no messages".to_string());
            return false;
        }
        true
    }

    fn selected_span(&self) -> Option<MessageSpan> {
        let selected = self.view.selected_message?;
        self.view
            .message_spans
            .borrow()
            .iter()
            .find(|span| span.id == selected)
            .copied()
    }

    fn selected_has_neighbor(&self, delta: isize) -> bool {
        let Some(conversation) = &self.view.conversation else {
            return false;
        };
        let Some(index) = self.view.selected_message.and_then(|id| {
            conversation
                .messages
                .iter()
                .position(|message| message.id == id)
        }) else {
            return false;
        };
        if delta < 0 {
            index > 0
        } else {
            index + 1 < conversation.messages.len()
        }
    }

    /// A selection made while the message is off-screen moves the scroll window
    /// to it instead of leaving the marker hidden. Nothing to scroll against
    /// until the view has drawn the open chat once.
    fn scroll_selected_into_view(&mut self, direction: RevealDirection) {
        let Some(span) = self.selected_span() else {
            return;
        };
        let height = usize::from(self.view.visible_rows.get()).max(1);
        let max_back = usize::from(self.view.max_scroll_back.get());
        let offset = max_back.saturating_sub(usize::from(self.view.scroll_back));
        let Some(desired) = reveal_offset((span.start, span.end), offset, height, direction) else {
            return;
        };
        let desired = desired.min(max_back);
        // Both values come from `u16`s and `desired` is at most `max_back`.
        self.view.scroll_back = (max_back - desired) as u16;
    }

    pub(super) fn edit_selected_message(&mut self) -> Vec<Effect> {
        let Some(message) = self.view.selected_message().cloned() else {
            self.set_status("Select a message first".to_string());
            return Vec::new();
        };
        let Some(chat_id) = self
            .view
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.id)
        else {
            self.set_status(super::no_chat_status());
            return Vec::new();
        };
        if self.generations.is_streaming(chat_id) {
            self.set_status("This chat is replying; Esc stops it".to_string());
            return Vec::new();
        }

        self.composer.edit = Some(EditTarget {
            chat_id,
            message_id: message.id,
            position: message.position,
            role: message.role,
        });
        // A user message comes back with its own images; an assistant reply
        // never carries chips. Chips from the previous prompt are dropped.
        if message.role == Role::User {
            self.composer.restore_images(&message.attachments);
        } else {
            self.composer.clear_images();
        }
        self.set_prompt(&message.content);
        let title = match message.role {
            Role::User => " Editing message ",
            Role::Assistant => " Editing reply ",
        };
        self.composer
            .prompt
            .set_block(Block::bordered().title(title));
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

    pub(super) fn save_assistant_edit(&mut self) -> Vec<Effect> {
        let Some(target) = self.composer.edit else {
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

    pub(super) fn cancel_edit(&mut self) -> Vec<Effect> {
        if self.composer.edit.take().is_some() {
            self.clear_edit_state();
            self.status = Some("Edit cancelled".to_string());
        }
        Vec::new()
    }

    fn clear_edit_state(&mut self) {
        self.composer.reset(true);
        self.needs_redraw = true;
    }

    pub(super) fn delete_selected_message(&mut self) -> Vec<Effect> {
        let Some(message) = self.view.selected_message().cloned() else {
            self.set_status("Select a message first".to_string());
            return Vec::new();
        };
        let Some(chat_id) = self
            .view
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.id)
        else {
            self.set_status(super::no_chat_status());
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

    pub(super) fn copy_selected_message(&mut self) -> Vec<Effect> {
        let text = {
            let Some(message) = self.view.selected_message() else {
                self.set_status("Select a message first".to_string());
                return Vec::new();
            };
            if message.content.is_empty() {
                self.set_status("That message is empty".to_string());
                return Vec::new();
            }
            message.content.clone()
        };
        vec![Effect::CopyToClipboard {
            text,
            selection: false,
        }]
    }

    pub(super) fn copy_selected_code_block(&mut self) -> Vec<Effect> {
        let Some(message) = self.view.selected_message() else {
            self.set_status("Select a message first".to_string());
            return Vec::new();
        };
        let blocks = markdown::code_blocks(&message.content);
        match blocks.len() {
            0 => {
                self.set_status("No code blocks in this message".to_string());
                Vec::new()
            }
            1 => vec![Effect::CopyToClipboard {
                text: blocks[0].text.clone(),
                selection: false,
            }],
            _ => {
                self.screen = Some(Screen::CodeBlocks(CodeBlocks::new(blocks)));
                Vec::new()
            }
        }
    }

    pub(super) fn toggle_selected_thinking(&mut self) -> Vec<Effect> {
        let Some(message) = self.view.selected_message() else {
            self.set_status("Select a reply first".to_string());
            return Vec::new();
        };
        let has_thinking = message.role == Role::Assistant
            && message
                .thinking
                .as_deref()
                .is_some_and(|thinking| !thinking.trim().is_empty());
        if !has_thinking {
            self.set_status("The selected reply has no thinking text".to_string());
            return Vec::new();
        }
        let id = message.id;
        if !self.view.expanded_thinking.remove(&id) {
            self.view.expanded_thinking.insert(id);
        }
        self.needs_redraw = true;
        Vec::new()
    }

    pub(super) fn show_selected_exchange(&mut self) -> Vec<Effect> {
        let Some(message) = self.view.selected_message().cloned() else {
            self.set_status("Select a reply first".to_string());
            return Vec::new();
        };
        if message.role != Role::Assistant {
            self.set_status("Only an assistant reply has an exchange".to_string());
            return Vec::new();
        }
        let Some(chat) = self
            .view
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.clone())
        else {
            self.set_status(super::no_chat_status());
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

    pub(super) fn confirm_delete_message(&mut self, id: MessageId) -> Vec<Effect> {
        match self.store.delete_message(id) {
            Ok(true) => {
                self.clear_cached_markdown(id);
                if self.view.selected_message == Some(id) {
                    self.view.selected_message = None;
                }
                self.reload_open_messages();
                self.status = Some("Message deleted".to_string());
            }
            Ok(false) => self.status = Some("That message is gone".to_string()),
            Err(error) => self.set_status(format!("Cannot delete the message: {error}")),
        }
        Vec::new()
    }

    /// History before `position`, which is what a rewind leaves.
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
