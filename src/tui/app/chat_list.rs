//! Chat-list state changes: loading, searching, opening and the list commands.
//!
//! Runs on the UI loop with the app's one `Store`; must not render or perform HTTP.

use crate::storage::ChatId;

use super::super::effects::Effect;
use super::super::screens::confirm::{Confirm, ConfirmKind};
use super::super::screens::text_input::{TextInput, TextPurpose};
use super::prompt_file::prompt_state;
use super::{App, Conversation, Focus, Screen, non_conversation_rows};

/// Two rows per chat: title and model.
pub(super) const CHAT_ROW_LINES: u16 = 2;

/// Rows the sidebar spends on the search line. The block borders are already
/// counted in `non_conversation_rows`.
const SIDEBAR_CHROME_ROWS: u16 = 1;

/// The context panel is three lines tall (Context, tokens, spent).
pub(super) const CONTEXT_PANEL_LINES: u16 = 3;

/// The chat list keeps at least five chats before the context panel is shown.
pub(super) const MIN_PANEL_CHAT_ROWS: u16 = 5;

pub(super) fn chat_list_rows_for(screen_height: u16, prompt_height: u16, panel_lines: u16) -> u16 {
    screen_height
        .saturating_sub(non_conversation_rows(prompt_height) + SIDEBAR_CHROME_ROWS)
        .saturating_sub(panel_lines)
}

/// How many chats the sidebar can show at the current height.
pub(crate) fn visible_chat_rows_for(screen_height: u16, prompt_height: u16) -> usize {
    let rows = chat_list_rows_for(screen_height, prompt_height, 0);
    usize::from((rows / CHAT_ROW_LINES).max(1))
}

impl App {
    /// Reload from the store, keeping the selected chat selected.
    pub(super) fn reload_chats(&mut self) {
        let selected_id = self.list.chats.get(self.list.selected).map(|chat| chat.id);
        let query = self.list.search.trim();
        let result = if query.is_empty() {
            self.store.list_chats()
        } else {
            self.store.search_chats(query)
        };

        match result {
            Ok(chats) => {
                self.list.chats = chats;
                match selected_id
                    .and_then(|id| self.list.chats.iter().position(|chat| chat.id == id))
                {
                    Some(index) => self.list.selected = index,
                    None if self.list.chats.is_empty() => self.list.selected = 0,
                    None => {
                        self.list.selected = self.list.selected.min(self.list.chats.len() - 1);
                    }
                }
                self.clamp_list_top();
            }
            Err(error) => {
                self.status = Some(format!("Cannot load chats: {error}"));
            }
        }
    }

    pub(crate) fn visible_chat_rows(&self) -> usize {
        if self.context_panel_visible() {
            let rows = chat_list_rows_for(
                self.screen_height,
                self.prompt_box_height(),
                CONTEXT_PANEL_LINES,
            );
            usize::from((rows / CHAT_ROW_LINES).max(1))
        } else {
            visible_chat_rows_for(self.screen_height, self.prompt_box_height())
        }
    }

    pub(super) fn clamp_list_top(&mut self) {
        let visible = self.visible_chat_rows();
        self.list.clamp_top(visible);
    }

    pub(super) fn move_selection(&mut self, delta: isize) {
        self.list.move_selection(delta);
        self.clamp_list_top();
        self.needs_redraw = true;
    }

    /// Scroll the list window without moving the selected chat.
    pub(super) fn scroll_chat_list(&mut self, delta: isize) {
        let visible = self.visible_chat_rows();
        let max_top = self.list.chats.len().saturating_sub(visible);
        let current = self.list.list_top;
        let next = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs())
        } else {
            current
                .saturating_add(usize::try_from(delta).unwrap_or(0))
                .min(max_top)
        };
        if next != current {
            self.list.list_top = next;
            self.needs_redraw = true;
        }
    }

    pub(super) fn selected_chat_id(&self) -> Option<ChatId> {
        self.list.selected_chat_id()
    }

    pub(super) fn open_selected(&mut self) {
        match self.selected_chat_id() {
            Some(chat_id) => self.open_chat(chat_id),
            None => self.status = Some("No chat selected".to_string()),
        }
    }

    pub(super) fn next_unread_chat(&mut self) -> Vec<Effect> {
        if self.list.unread.is_empty() {
            self.status = Some("No unread chats".to_string());
            return Vec::new();
        }
        let open_id = self
            .view
            .conversation
            .as_ref()
            .map(|conversation| conversation.chat.id);
        let open_index =
            open_id.and_then(|id| self.list.chats.iter().position(|chat| chat.id == id));
        let count = self.list.chats.len();
        let start = open_index.map_or(0, |index| index + 1);
        for offset in 0..count {
            let chat_id = self.list.chats[(start + offset) % count].id;
            if self.list.unread.contains(&chat_id) {
                self.open_chat(chat_id);
                return Vec::new();
            }
        }
        self.status = Some("No unread chats".to_string());
        Vec::new()
    }

    pub(crate) fn open_chat(&mut self, chat_id: ChatId) {
        let chat = match self.store.chat(chat_id) {
            Ok(Some(chat)) => chat,
            Ok(None) => {
                self.status = Some("That chat is gone".to_string());
                return;
            }
            Err(error) => {
                self.status = Some(format!("Cannot load the chat: {error}"));
                return;
            }
        };
        let messages = match self.store.messages(chat_id) {
            Ok(messages) => messages,
            Err(error) => {
                self.status = Some(format!("Cannot load the messages: {error}"));
                return;
            }
        };
        let spent_usd = match self.store.chat_spent_usd(chat_id) {
            Ok(spent) => spent,
            Err(error) => {
                self.status = Some(format!("Cannot read the chat's spend: {error}"));
                return;
            }
        };
        let prompt = prompt_state(chat.prompt_path.as_deref());
        self.list.unread.remove(&chat_id);
        self.view.conversation = Some(Conversation {
            chat,
            messages,
            prompt,
            spent_usd,
        });
        self.view.selected_message = None;
        self.view.expanded_thinking.clear();
        self.view.text_selection = None;
        self.clear_render_cache();
        self.view.scroll_back = 0;
        self.focus = Focus::Conversation;
        // A search still waiting for its debounce belongs to the list, not to
        // the chat that just opened.
        self.list.search_due = None;
        // A draft belongs to the chat that was open; never carry it across.
        self.composer.reset(true);
        self.select_chat_id(chat_id);
        self.status = None;
        self.needs_redraw = true;
    }

    /// Select `chat_id` without opening it.
    pub(super) fn select_chat_id(&mut self, chat_id: ChatId) {
        self.list.select_chat_id(chat_id);
        self.clamp_list_top();
    }

    pub(super) fn open_rename(&mut self) -> Vec<Effect> {
        let Some(chat) = self.list.chats.get(self.list.selected) else {
            self.status = Some("No chat selected".to_string());
            return Vec::new();
        };
        self.screen = Some(Screen::Text(TextInput::new(
            "Rename chat",
            &chat.title,
            TextPurpose::RenameChat,
        )));
        Vec::new()
    }

    pub(super) fn apply_text(&mut self, purpose: TextPurpose, value: &str) {
        match purpose {
            TextPurpose::RenameChat => self.rename_selected(value),
            TextPurpose::PromptFile => self.set_prompt_file(value),
        }
    }

    fn rename_selected(&mut self, value: &str) {
        let title = value.trim();
        if title.is_empty() {
            self.status = Some("A chat needs a title".to_string());
            return;
        }
        let Some(chat_id) = self.selected_chat_id() else {
            self.status = Some("No chat selected".to_string());
            return;
        };
        match self.store.rename_chat(chat_id, title) {
            Ok(_) => {
                if let Some(conversation) = &mut self.view.conversation
                    && conversation.chat.id == chat_id
                {
                    conversation.chat.title = title.to_string();
                }
                self.reload_chats();
                self.select_chat_id(chat_id);
                self.status = Some(format!("Renamed to \"{title}\""));
            }
            Err(error) => self.status = Some(format!("Cannot rename the chat: {error}")),
        }
    }

    pub(super) fn toggle_pin(&mut self) -> Vec<Effect> {
        let Some(chat) = self.list.chats.get(self.list.selected) else {
            self.status = Some("No chat selected".to_string());
            return Vec::new();
        };
        let chat_id = chat.id;
        let pinned = !chat.pinned;
        match self.store.set_chat_pinned(chat_id, pinned) {
            Ok(_) => {
                self.reload_chats();
                self.select_chat_id(chat_id);
                self.status = Some(if pinned {
                    "Chat pinned".to_string()
                } else {
                    "Chat unpinned".to_string()
                });
            }
            Err(error) => self.status = Some(format!("Cannot pin the chat: {error}")),
        }
        Vec::new()
    }

    pub(super) fn duplicate_selected(&mut self) -> Vec<Effect> {
        let Some(chat) = self.list.chats.get(self.list.selected) else {
            self.status = Some("No chat selected".to_string());
            return Vec::new();
        };
        let chat_id = chat.id;
        let title = chat.title.clone();
        self.screen = Some(Screen::Confirm(Confirm::with_alternate(
            "Duplicate chat",
            format!("Copy \"{title}\" with its history?"),
            "copy history",
            ConfirmKind::DuplicateChat {
                chat_id,
                copy_history: true,
            },
            "settings only",
            ConfirmKind::DuplicateChat {
                chat_id,
                copy_history: false,
            },
        )));
        Vec::new()
    }

    fn duplicate_chat(&mut self, chat_id: ChatId, copy_history: bool) {
        match self.store.duplicate_chat(chat_id, copy_history) {
            Ok(Some(copy)) => {
                self.reload_chats();
                self.select_chat_id(copy);
                self.open_chat(copy);
                // The copy is what the user wants to write in next (F10).
                self.focus = Focus::Prompt;
                self.status = Some(if copy_history {
                    "Chat duplicated with history".to_string()
                } else {
                    "Chat duplicated".to_string()
                });
            }
            Ok(None) => self.status = Some("That chat is gone".to_string()),
            Err(error) => self.status = Some(format!("Cannot duplicate the chat: {error}")),
        }
    }

    pub(super) fn confirm_delete(&mut self) -> Vec<Effect> {
        let Some(chat) = self.list.chats.get(self.list.selected) else {
            self.status = Some("No chat selected".to_string());
            return Vec::new();
        };
        let chat_id = chat.id;
        let title = chat.title.clone();
        let messages = match self.store.messages(chat_id) {
            Ok(messages) => messages.len(),
            Err(error) => {
                self.status = Some(format!("Cannot read the chat: {error}"));
                return Vec::new();
            }
        };
        let exchanges = match self.store.list_exchanges(chat_id) {
            Ok(exchanges) => exchanges.len(),
            Err(error) => {
                self.status = Some(format!("Cannot read the chat's exchanges: {error}"));
                return Vec::new();
            }
        };
        let messages = super::count_label(messages, "message");
        let exchanges = super::count_label(exchanges, "exchange");
        self.screen = Some(Screen::Confirm(Confirm::new(
            "Delete chat",
            format!("Delete \"{title}\"?\nThis removes {messages} and {exchanges}."),
            ConfirmKind::DeleteChat(chat_id),
        )));
        Vec::new()
    }

    pub(super) fn confirm_action(&mut self, kind: ConfirmKind) -> Vec<Effect> {
        match kind {
            ConfirmKind::DeleteChat(chat_id) => {
                self.delete_chat(chat_id);
                Vec::new()
            }
            ConfirmKind::DuplicateChat {
                chat_id,
                copy_history,
            } => {
                self.duplicate_chat(chat_id, copy_history);
                Vec::new()
            }
            ConfirmKind::DeleteMessage(id) => self.confirm_delete_message(id),
            ConfirmKind::Rewind(action) => self.confirm_rewind(action),
            ConfirmKind::AttachPastedImage(path) => {
                self.add_image(&path);
                Vec::new()
            }
            ConfirmKind::SendLargeImages => self.send_prompt(false),
            ConfirmKind::ChangeTarget {
                chat_id,
                provider,
                model,
                replace_params,
            } => self.change_target_to(chat_id, &provider, &model, replace_params),
            ConfirmKind::QuitStreaming => {
                self.generations.cancel_all();
                self.should_quit = true;
                Vec::new()
            }
        }
    }

    fn delete_chat(&mut self, chat_id: ChatId) {
        if self.generations.is_streaming(chat_id) {
            self.generations.cancel(chat_id);
            self.generations.remove(chat_id);
        }
        match self.store.delete_chat(chat_id) {
            Ok(_) => {
                self.list.unread.remove(&chat_id);
                if self
                    .view
                    .conversation
                    .as_ref()
                    .is_some_and(|conversation| conversation.chat.id == chat_id)
                {
                    self.view.conversation = None;
                    self.view.selected_message = None;
                    self.composer.edit = None;
                    self.composer.pending_rewind = None;
                    self.composer.clear_images();
                    self.composer.set_placeholder(false);
                    self.clear_render_cache();
                    self.view.scroll_back = 0;
                }
                self.reload_chats();
                self.status = Some("Chat deleted".to_string());
            }
            Err(error) => self.status = Some(format!("Cannot delete the chat: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_rows_depend_on_the_terminal_height() {
        assert_eq!(visible_chat_rows_for(24, 3), 7);
        assert_eq!(visible_chat_rows_for(40, 3), 15);
        assert_eq!(visible_chat_rows_for(5, 3), 1);
    }

    #[test]
    fn a_taller_prompt_leaves_room_for_fewer_chats() {
        assert_eq!(visible_chat_rows_for(40, 8), 13);
    }
}
