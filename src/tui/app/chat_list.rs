//! Chat-list state changes: loading, searching, opening and the list commands.
//!
//! Every method here runs on the UI loop and uses the app's one `Store`. This
//! module must not render anything or perform HTTP.

use crate::storage::ChatId;

use super::super::effects::Effect;
use super::super::screens::confirm::{Confirm, ConfirmKind};
use super::super::screens::text_input::{TextInput, TextPurpose};
use super::prompt_file::prompt_state;
use super::{App, Conversation, Focus, NON_CONVERSATION_ROWS, Screen};

/// Two rows per chat: title and model.
const CHAT_ROW_LINES: u16 = 2;

/// Rows the sidebar spends on the search line. The block borders are already
/// counted in `NON_CONVERSATION_ROWS`.
const SIDEBAR_CHROME_ROWS: u16 = 1;

/// How many chats the sidebar can show at the current height.
pub(crate) fn visible_chat_rows_for(screen_height: u16) -> usize {
    let rows = screen_height.saturating_sub(NON_CONVERSATION_ROWS + SIDEBAR_CHROME_ROWS);
    usize::from((rows / CHAT_ROW_LINES).max(1))
}

impl App {
    /// Reload the list from the store, keeping the selected chat selected.
    pub(super) fn reload_chats(&mut self) {
        let selected_id = self.chats.get(self.selected).map(|chat| chat.id);
        let query = self.search.trim();
        let result = if query.is_empty() {
            self.store.list_chats()
        } else {
            self.store.search_chats(query)
        };

        match result {
            Ok(chats) => {
                self.chats = chats;
                match selected_id.and_then(|id| self.chats.iter().position(|chat| chat.id == id)) {
                    Some(index) => self.selected = index,
                    None if self.chats.is_empty() => self.selected = 0,
                    None => {
                        self.selected = self.selected.min(self.chats.len() - 1);
                    }
                }
                self.clamp_list_top();
            }
            Err(error) => {
                self.status = Some(format!("Cannot load chats: {error}"));
            }
        }
    }

    /// The chats the sidebar can show now.
    pub(crate) fn visible_chat_rows(&self) -> usize {
        visible_chat_rows_for(self.screen_height)
    }

    /// Keep the selection inside the visible window.
    pub(super) fn clamp_list_top(&mut self) {
        let visible = self.visible_chat_rows();
        if self.selected < self.list_top {
            self.list_top = self.selected;
        }
        if self.selected >= self.list_top + visible {
            self.list_top = self.selected + 1 - visible;
        }
        let max_top = self.chats.len().saturating_sub(visible);
        self.list_top = self.list_top.min(max_top);
    }

    /// Move the sidebar selection by `delta` chats.
    pub(super) fn move_selection(&mut self, delta: isize) {
        if self.chats.is_empty() {
            return;
        }
        let last = self.chats.len() - 1;
        self.selected = if delta < 0 {
            self.selected.saturating_sub(delta.unsigned_abs())
        } else {
            self.selected.saturating_add(delta.unsigned_abs()).min(last)
        };
        self.clamp_list_top();
        self.needs_redraw = true;
    }

    /// The selected chat's ID, if any.
    pub(super) fn selected_chat_id(&self) -> Option<ChatId> {
        self.chats.get(self.selected).map(|chat| chat.id)
    }

    /// Open the selected chat, or explain that there is nothing to open.
    pub(super) fn open_selected(&mut self) {
        match self.selected_chat_id() {
            Some(chat_id) => self.open_chat(chat_id),
            None => self.status = Some("No chat selected".to_string()),
        }
    }

    /// Load a chat and its messages into the conversation pane.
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
        let prompt = prompt_state(chat.prompt_path.as_deref());
        self.conversation = Some(Conversation {
            chat,
            messages,
            prompt,
        });
        self.selected_message = None;
        self.edit = None;
        self.pending_rewind = None;
        self.clear_pending_images();
        self.clear_render_cache();
        self.scroll_back = 0;
        self.focus = Focus::Conversation;
        // A search still waiting for its debounce belongs to the list, not to
        // the chat that just opened.
        self.search_due = None;
        // A draft belongs to the chat that was open; never carry it across.
        self.prompt = super::new_prompt();
        self.select_chat_id(chat_id);
        self.status = None;
        self.needs_redraw = true;
    }

    /// Select `chat_id` without opening it.
    pub(super) fn select_chat_id(&mut self, chat_id: ChatId) {
        if let Some(index) = self.chats.iter().position(|chat| chat.id == chat_id) {
            self.selected = index;
            self.clamp_list_top();
        }
    }

    /// Open the rename dialog for the selected chat.
    pub(super) fn open_rename(&mut self) -> Vec<Effect> {
        let Some(chat) = self.chats.get(self.selected) else {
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

    /// Apply text submitted by a dialog.
    pub(super) fn apply_text(&mut self, purpose: TextPurpose, value: &str) {
        match purpose {
            TextPurpose::RenameChat => self.rename_selected(value),
            TextPurpose::PromptFile => self.set_prompt_file(value),
        }
    }

    /// Rename the selected chat.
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
                if let Some(conversation) = &mut self.conversation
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

    /// Pin or unpin the selected chat.
    pub(super) fn toggle_pin(&mut self) -> Vec<Effect> {
        let Some(chat) = self.chats.get(self.selected) else {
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

    /// Ask whether the selected chat's copy keeps its history.
    pub(super) fn duplicate_selected(&mut self) -> Vec<Effect> {
        let Some(chat) = self.chats.get(self.selected) else {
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

    /// Copy a chat with or without its messages and open the copy.
    fn duplicate_chat(&mut self, chat_id: ChatId, copy_history: bool) {
        match self.store.duplicate_chat(chat_id, copy_history) {
            Ok(Some(copy)) => {
                self.reload_chats();
                self.select_chat_id(copy);
                self.open_chat(copy);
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

    /// Ask for confirmation before deleting the selected chat.
    pub(super) fn confirm_delete(&mut self) -> Vec<Effect> {
        let Some(chat) = self.chats.get(self.selected) else {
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
        self.screen = Some(Screen::Confirm(Confirm::new(
            "Delete chat",
            format!(
                "Delete \"{title}\"?\nThis removes {messages} messages and {exchanges} exchanges."
            ),
            ConfirmKind::DeleteChat(chat_id),
        )));
        Vec::new()
    }

    /// Perform a confirmed action and return any effect it needs.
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
        }
    }

    /// Delete a chat and clear it from the conversation if it was open.
    fn delete_chat(&mut self, chat_id: ChatId) {
        match self.store.delete_chat(chat_id) {
            Ok(_) => {
                if self
                    .conversation
                    .as_ref()
                    .is_some_and(|conversation| conversation.chat.id == chat_id)
                {
                    self.conversation = None;
                    self.selected_message = None;
                    self.edit = None;
                    self.pending_rewind = None;
                    self.clear_pending_images();
                    self.clear_render_cache();
                    self.scroll_back = 0;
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
        assert_eq!(visible_chat_rows_for(24), 7);
        assert_eq!(visible_chat_rows_for(40), 15);
        assert_eq!(visible_chat_rows_for(5), 1);
    }
}
