//! Mouse events: clicks focus, open, select and place the cursor; the wheel
//! scrolls the pane or the pop-up under the pointer.
//!
//! Every action here is one the keyboard can also do, through the same methods.
//! This module runs on the UI loop and must not perform HTTP.

use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::widgets::Block;
use ratatui_textarea::{CursorMove, TextArea};

use super::super::effects::Effect;
use super::super::screens::exchange_log::ExchangeLogEvent;
use super::super::screens::model_picker::PickerEvent;
use super::super::screens::palette::PaletteEvent;
use super::super::view::{self, PaneAreas};
use super::chat_list::CHAT_ROW_LINES;
use super::{App, Focus, Screen};

/// Lines one wheel step scrolls a pane.
const WHEEL_LINES: i32 = 3;

/// Chats one wheel step moves the chat list.
const WHEEL_CHATS: isize = 3;

impl App {
    /// Apply one mouse event.
    pub(super) fn handle_mouse(&mut self, mouse: MouseEvent) -> Vec<Effect> {
        let point = Position::new(mouse.column, mouse.row);
        if self.help_visible {
            self.scroll_help_mouse(mouse);
            return Vec::new();
        }
        if self.screen.is_some() {
            return self.handle_screen_mouse(mouse);
        }
        let panes = view::layout(self.screen_area(), self);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => self.click(point, &panes),
            MouseEventKind::ScrollUp => self.wheel(point, &panes, -WHEEL_LINES),
            MouseEventKind::ScrollDown => self.wheel(point, &panes, WHEEL_LINES),
            _ => Vec::new(),
        }
    }

    /// Focus and act on the pane under `point`.
    ///
    /// A click never confirms a dialog or opens a chat from inside a pop-up;
    /// those paths only run from the screen handlers.
    fn click(&mut self, point: Position, panes: &PaneAreas) -> Vec<Effect> {
        if self.new_chat_at(point) {
            return self.apply(super::super::action::Action::NewChat);
        }
        if let Some(sidebar) = panes.sidebar
            && sidebar.contains(point)
        {
            self.click_sidebar(point, sidebar);
            return Vec::new();
        }
        if panes.chips.contains(point) {
            self.click_chips(point);
            return Vec::new();
        }
        if panes.conversation.contains(point) {
            return self.click_conversation(point, panes.conversation);
        }
        if panes.prompt.contains(point) {
            self.click_prompt(point, panes.prompt);
        }
        Vec::new()
    }

    /// Click the search line to search, or a chat to open it.
    fn click_sidebar(&mut self, point: Position, area: Rect) {
        self.focus = Focus::Sidebar;
        self.list.search_focused = false;
        let inner = Block::bordered().inner(area);
        if !inner.contains(point) {
            return;
        }
        if point.y == inner.y {
            self.focus_search();
            return;
        }
        let row = point.y - inner.y - 1;
        let index = self.list_top() + usize::from(row / CHAT_ROW_LINES);
        if let Some(chat_id) = self.chats().get(index).map(|chat| chat.id) {
            self.select_chat_id(chat_id);
            self.open_selected();
        }
    }

    /// Click a chip to select it; an empty chip row takes nothing.
    fn click_chips(&mut self, point: Position) {
        let Some(index) = self.chip_at(point.x) else {
            return;
        };
        if index < self.pending_images().len() {
            self.focus = Focus::Attachments;
            self.composer.selected_image = index;
        }
    }

    /// Click a message to select it, or a reply's thinking line to toggle it.
    fn click_conversation(&mut self, point: Position, area: Rect) -> Vec<Effect> {
        self.focus = Focus::Conversation;
        let inner = Block::bordered().inner(area);
        if !inner.contains(point) {
            return Vec::new();
        }
        let offset = self
            .view
            .max_scroll_back
            .get()
            .saturating_sub(self.scroll_back());
        let line = usize::from(point.y - inner.y) + usize::from(offset);

        let thinking = self
            .view
            .thinking_starts
            .borrow()
            .iter()
            .find(|(_, start)| *start == line)
            .map(|(id, _)| *id);
        if let Some(id) = thinking {
            self.view.selected_message = Some(id);
            return self.toggle_selected_thinking();
        }

        let selected = self
            .view
            .message_spans
            .borrow()
            .iter()
            .filter(|span| span.start <= line)
            .max_by_key(|span| span.start)
            .map(|span| span.id);
        if let Some(id) = selected {
            self.view.selected_message = Some(id);
        }
        Vec::new()
    }

    /// Focus the prompt and put its cursor on the clicked cell.
    fn click_prompt(&mut self, point: Position, area: Rect) {
        self.focus = Focus::Prompt;
        let inner = Block::bordered().inner(area);
        if !inner.contains(point) {
            return;
        }
        let (row, column) = prompt_cell(&self.composer.prompt, inner, point);
        self.composer
            .prompt
            .move_cursor(CursorMove::Jump(row, column));
        self.needs_redraw = true;
    }

    /// Scroll the pane under `point` without moving focus or the selection.
    fn wheel(&mut self, point: Position, panes: &PaneAreas, delta: i32) -> Vec<Effect> {
        if panes.sidebar.is_some_and(|area| area.contains(point)) {
            let steps = if delta < 0 { -WHEEL_CHATS } else { WHEEL_CHATS };
            self.move_selection(steps);
            return Vec::new();
        }
        if panes.conversation.contains(point) {
            self.view.scroll_lines(delta);
            self.needs_redraw = true;
            return Vec::new();
        }
        if panes.prompt.contains(point) {
            let amount = i16::try_from(delta).unwrap_or(i16::MAX);
            self.composer.prompt.scroll((amount, 0));
            self.needs_redraw = true;
        }
        Vec::new()
    }

    /// The wheel over the help screen moves its columns.
    fn scroll_help_mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::ScrollUp => self.scroll_help_lines(-WHEEL_LINES),
            MouseEventKind::ScrollDown => self.scroll_help_lines(WHEEL_LINES),
            _ => {}
        }
    }

    /// Give the event to the open screen; the panes behind it never see it.
    fn handle_screen_mouse(&mut self, mouse: MouseEvent) -> Vec<Effect> {
        let area = self.screen_area();
        let Some(screen) = self.screen.take() else {
            return Vec::new();
        };
        self.needs_redraw = true;
        match screen {
            Screen::Palette(mut palette) => match palette.handle_mouse(mouse, area) {
                None => {
                    self.screen = Some(Screen::Palette(palette));
                    Vec::new()
                }
                Some(PaletteEvent::Cancel) => self.close_screen(),
                Some(PaletteEvent::Run(action)) => {
                    // The palette closes first, so the command can open its own
                    // screen, exactly as Enter does.
                    self.screen = None;
                    self.apply(action)
                }
            },
            Screen::Picker(mut picker) => match picker.handle_mouse(mouse, area) {
                None => {
                    self.screen = Some(Screen::Picker(picker));
                    Vec::new()
                }
                Some(PickerEvent::Cancel) => self.close_screen(),
                Some(PickerEvent::Target(target)) => {
                    self.choose_target(picker.purpose(), &target);
                    Vec::new()
                }
            },
            Screen::ExchangeLog(mut log) => match log.handle_mouse(mouse, area) {
                None => {
                    self.screen = Some(Screen::ExchangeLog(log));
                    Vec::new()
                }
                Some(ExchangeLogEvent::Cancel) => self.close_screen(),
                Some(ExchangeLogEvent::Open(id)) => {
                    self.screen = Some(Screen::ExchangeLog(log));
                    self.show_exchange(id);
                    Vec::new()
                }
            },
            Screen::Preview(mut preview) => {
                preview.handle_mouse(mouse, area);
                self.screen = Some(Screen::Preview(preview));
                Vec::new()
            }
            Screen::Params(mut editor) => {
                editor.handle_mouse(mouse, area);
                self.screen = Some(Screen::Params(editor));
                Vec::new()
            }
            // A click never confirms a dialog or edits a value; these screens
            // take no mouse input.
            other => {
                self.screen = Some(other);
                Vec::new()
            }
        }
    }
}

/// The text cursor cell under `point`, which must be inside the prompt's inner
/// area.
///
/// The textarea scrolls its own viewport, so the clicked row and column count
/// from the scrolled text rather than from the box.
fn prompt_cell(prompt: &TextArea<'static>, inner: Rect, point: Position) -> (u16, u16) {
    let (row_scroll, column_scroll) = prompt.scroll_offset();
    let row = usize::from(point.y.saturating_sub(inner.y) + row_scroll);
    let column = usize::from(point.x.saturating_sub(inner.x) + column_scroll);
    let cell = prompt.screen_to_data(row, column);
    (
        u16::try_from(cell.0).unwrap_or(u16::MAX),
        u16::try_from(cell.1).unwrap_or(u16::MAX),
    )
}

#[cfg(test)]
mod tests {
    use ratatui::buffer::Buffer;
    use ratatui::widgets::Widget;

    use super::*;

    /// A prompt drawn once at 30×6, so its viewport is known.
    fn prompt(lines: &[&str]) -> (TextArea<'static>, Rect) {
        let mut prompt = TextArea::new(lines.iter().map(|line| (*line).to_string()).collect());
        prompt.set_block(Block::bordered().title(" Prompt "));
        let area = Rect::new(0, 0, 30, 6);
        let mut buffer = Buffer::empty(area);
        (&prompt).render(area, &mut buffer);
        (prompt, area)
    }

    #[test]
    fn a_click_maps_to_the_text_cell() {
        let (prompt, area) = prompt(&["hello", "world"]);
        let inner = Block::bordered().inner(area);
        let point = Position::new(inner.x + 2, inner.y + 1);
        assert_eq!(prompt_cell(&prompt, inner, point), (1, 2));
    }

    #[test]
    fn a_click_past_the_end_of_a_line_lands_at_its_end() {
        let (prompt, area) = prompt(&["hello", "hi"]);
        let inner = Block::bordered().inner(area);
        let point = Position::new(inner.x + 20, inner.y + 1);
        assert_eq!(prompt_cell(&prompt, inner, point), (1, 2));
    }

    #[test]
    fn a_click_allows_for_the_textarea_scroll() {
        let lines: Vec<String> = (0..20).map(|index| format!("line {index}")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let (mut prompt, area) = prompt(&refs);
        prompt.scroll((5, 0));
        assert_eq!(prompt.scroll_offset().0, 5);
        let inner = Block::bordered().inner(area);
        let point = Position::new(inner.x + 3, inner.y);
        assert_eq!(prompt_cell(&prompt, inner, point), (5, 3));
    }
}
