//! Key routing for the panes: keys become actions or prompt edits.
//!
//! This module owns what a key press does when no modal screen is open. Modal
//! keys are routed in `input`. It runs on the UI loop and must not perform HTTP.

use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::super::effects::Effect;
use super::super::keymap;
use super::super::screens::palette::Palette;
use super::{App, Focus, Screen};

/// How long the search box waits after the last key before querying messages.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);

/// Keys the chat list handles before the keymap.
pub(crate) const SIDEBAR_KEYS: &[(&str, &str)] = &[
    ("↑/↓", "select"),
    ("Enter", "open"),
    ("Esc", "focus prompt"),
];

/// Keys the search box handles itself.
pub(crate) const SEARCH_KEYS: &[(&str, &str)] = &[
    ("type", "to filter"),
    ("↑/↓", "select"),
    ("Enter", "open"),
    ("Esc", "clear/leave"),
    ("Backspace", "delete a character"),
];

/// Keys the prompt box handles before the keymap.
pub(crate) const PROMPT_KEYS: &[(&str, &str)] = &[("↑", "select message when empty")];

/// Keys the attachment chip row handles before the keymap.
pub(crate) const CHIP_KEYS: &[(&str, &str)] = &[
    ("←/→", "select"),
    ("Delete", "remove"),
    ("Esc", "focus prompt"),
];

impl App {
    /// Map a key press through the active screen, the sidebar or the keymap.
    pub(super) fn handle_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        // A status describes the moment it was set in; the next key press brings
        // the key hints back. A status the same press sets stays.
        if self.status.is_some() {
            self.status = None;
            self.needs_redraw = true;
        }
        // Quitting and help stay available behind every modal.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('q' | 'Q'))
        {
            self.needs_redraw = true;
            return vec![Effect::Quit];
        }
        if key.code == KeyCode::F(1) {
            return self.toggle_help();
        }
        if self.help_visible
            && key.code == KeyCode::Esc
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            self.help_visible = false;
            self.scroll_help_top();
            return Vec::new();
        }
        if self.help_visible && self.scroll_help_key(key) {
            return Vec::new();
        }
        if self.screen.is_some() {
            return self.handle_screen_key(key);
        }
        if self.focus == Focus::Sidebar {
            return self.handle_sidebar_key(key);
        }
        if self.focus == Focus::Prompt {
            return self.handle_prompt_key(key);
        }
        if self.focus == Focus::Attachments {
            return self.handle_attachment_key(key);
        }
        match keymap::action_for_key(key, self.focus) {
            Some(action) => self.apply(action),
            None => Vec::new(),
        }
    }

    /// Route one key press to the chat list or its search box.
    fn handle_sidebar_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match key.code {
            KeyCode::Up if plain => {
                self.move_selection(-1);
                return Vec::new();
            }
            KeyCode::Down if plain => {
                self.move_selection(1);
                return Vec::new();
            }
            KeyCode::Enter => {
                self.open_selected();
                return Vec::new();
            }
            KeyCode::Esc => {
                self.leave_sidebar_or_search();
                return Vec::new();
            }
            _ => {}
        }
        if self.list.search_focused && self.search_key(key) {
            return Vec::new();
        }
        match keymap::action_for_key(key, Focus::Sidebar) {
            Some(action) => self.apply(action),
            None => Vec::new(),
        }
    }

    /// Route one key press to the prompt box or a prompt command.
    fn handle_prompt_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
        if plain
            && key.code == KeyCode::Up
            && self.composer.text().is_empty()
            && self.view.conversation.is_some()
        {
            self.focus = Focus::Conversation;
            return self.select_previous_message();
        }
        match keymap::action_for_key(key, Focus::Prompt) {
            Some(action) => self.apply(action),
            None => {
                self.composer
                    .prompt
                    .input(ratatui_textarea::Input::from(key));
                self.needs_redraw = true;
                Vec::new()
            }
        }
    }

    /// Route one key press to the attachment chip row.
    fn handle_attachment_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        match key.code {
            KeyCode::Esc => {
                self.focus = Focus::Prompt;
                self.needs_redraw = true;
                Vec::new()
            }
            KeyCode::Left => {
                self.select_image(-1);
                Vec::new()
            }
            KeyCode::Right => {
                self.select_image(1);
                Vec::new()
            }
            KeyCode::Delete => {
                self.remove_selected_image();
                Vec::new()
            }
            _ => match keymap::action_for_key(key, Focus::Attachments) {
                Some(action) => self.apply(action),
                None => Vec::new(),
            },
        }
    }

    /// Esc in the sidebar: clear the search, leave its box, or focus the prompt.
    fn leave_sidebar_or_search(&mut self) {
        // Esc abandons a search edit that has not queried the store yet.
        self.list.search_due = None;
        if self.list.search_focused && self.list.search.is_empty() {
            self.list.search_focused = false;
        } else if self.list.search_focused {
            self.list.search.clear();
            self.reload_chats();
        } else {
            self.focus = Focus::Prompt;
        }
        self.needs_redraw = true;
    }

    /// Put a printable character or backspace into the search box.
    ///
    /// Returns false for keys the sidebar does not own so they can fall through
    /// to the global keymap.
    fn search_key(&mut self, key: KeyEvent) -> bool {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return false;
        }
        match key.code {
            KeyCode::Char(character) => {
                self.list.search.push(character);
            }
            KeyCode::Backspace => {
                self.list.search.pop();
            }
            _ => return false,
        }
        self.needs_redraw = true;
        if self.list.search.trim().is_empty() {
            self.list.search_due = None;
            self.reload_chats();
        } else {
            self.list.search_due = Some(Instant::now() + SEARCH_DEBOUNCE);
        }
        true
    }

    /// Show or hide the help overlay, starting it at its first line.
    pub(super) fn toggle_help(&mut self) -> Vec<Effect> {
        self.help_visible = !self.help_visible;
        self.scroll_help_top();
        Vec::new()
    }

    /// While help is open, the scroll keys move its columns instead of the
    /// conversation behind it.
    fn scroll_help_key(&mut self, key: KeyEvent) -> bool {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return false;
        }
        let page = i32::from(self.help_page_lines());
        match key.code {
            KeyCode::Up => self.scroll_help_lines(-1),
            KeyCode::Down => self.scroll_help_lines(1),
            KeyCode::PageUp => self.scroll_help_lines(-page),
            KeyCode::PageDown => self.scroll_help_lines(page),
            KeyCode::Home => self.scroll_help_top(),
            KeyCode::End => self.scroll_help_bottom(),
            _ => return false,
        }
        true
    }

    /// Open the command palette.
    pub(super) fn open_palette(&mut self) -> Vec<Effect> {
        self.screen = Some(Screen::Palette(Palette::new()));
        Vec::new()
    }

    /// Hide or show the sidebar, moving focus out of it when it disappears.
    pub(super) fn toggle_sidebar(&mut self) -> Vec<Effect> {
        self.sidebar_visible = !self.sidebar_visible;
        if !self.sidebar_visible && self.focus == Focus::Sidebar {
            self.focus = Focus::Conversation;
        }
        if !self.sidebar_visible {
            self.list.search_focused = false;
            self.list.search_due = None;
        }
        Vec::new()
    }

    /// Move to the next pane in the Tab cycle.
    pub(super) fn focus_next(&mut self) -> Vec<Effect> {
        let mut next = self.focus.next();
        // A hidden sidebar and an empty chip row are not part of the cycle.
        while (next == Focus::Sidebar && !self.sidebar_visible)
            || (next == Focus::Attachments && self.composer.pending_images.is_empty())
        {
            next = next.next();
        }
        self.focus = next;
        self.list.search_focused = false;
        self.list.search_due = None;
        Vec::new()
    }

    /// Add a line to the prompt instead of sending it.
    pub(super) fn insert_newline(&mut self) -> Vec<Effect> {
        self.composer.prompt.insert_newline();
        Vec::new()
    }

    /// Toggle raw Markdown and drop cached renderings that no longer apply.
    pub(super) fn toggle_raw_view(&mut self) -> Vec<Effect> {
        self.view.raw_view = !self.view.raw_view;
        self.clear_render_cache();
        Vec::new()
    }

    /// Focus the sidebar's search box so typed characters filter the list.
    pub(super) fn focus_search(&mut self) -> Vec<Effect> {
        self.focus = Focus::Sidebar;
        self.list.search_focused = true;
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::screens::key_events_for_label;

    fn handled(app: &mut App, event: KeyEvent) -> bool {
        app.status = None;
        app.needs_redraw = false;
        let effects = app.handle_key(event);
        app.needs_redraw || !effects.is_empty() || app.status.is_some()
    }

    #[test]
    fn every_listed_sidebar_key_is_handled() {
        for (label, _) in SIDEBAR_KEYS {
            for event in key_events_for_label(label) {
                let mut app = App::test_app();
                assert!(handled(&mut app, event), "{label}: {event:?}");
            }
        }
    }

    #[test]
    fn every_listed_search_key_is_handled() {
        for (label, _) in SEARCH_KEYS {
            for event in key_events_for_label(label) {
                let mut app = App::test_app();
                app.focus_search();
                assert!(handled(&mut app, event), "{label}: {event:?}");
            }
        }
    }

    fn image(filename: &str) -> super::super::images::PendingImage {
        super::super::images::PendingImage {
            sha256: filename.to_string(),
            mime: "image/png".to_string(),
            ext: "png".to_string(),
            filename: filename.to_string(),
            bytes: 1,
            width: 1,
            height: 1,
        }
    }

    #[test]
    fn every_listed_chip_key_is_handled() {
        for (label, _) in CHIP_KEYS {
            for event in key_events_for_label(label) {
                let mut app = App::test_app();
                app.add_pending_image_for_test(image("a.png"));
                app.add_pending_image_for_test(image("b.png"));
                app.focus = Focus::Attachments;
                if matches!(event.code, KeyCode::Left | KeyCode::Char('x')) {
                    app.composer.selected_image = 1;
                }
                assert!(handled(&mut app, event), "{label}: {event:?}");
            }
        }
    }

    #[test]
    fn every_listed_prompt_key_is_handled() {
        for (label, _) in PROMPT_KEYS {
            for event in key_events_for_label(label) {
                let mut app = crate::tui::app::App::with_conversation(Vec::new());
                app.focus = Focus::Prompt;
                assert!(handled(&mut app, event), "{label}: {event:?}");
            }
        }
    }
}
