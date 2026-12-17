//! Mouse events: clicks focus, open, select and place the cursor; the wheel scrolls.
//!
//! Every action mirrors one the keyboard can do. Runs on the UI loop and must not perform HTTP.

use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::widgets::Block;
use ratatui_textarea::CursorMove;

use super::super::effects::Effect;
use super::super::markdown;
use super::super::screens::code_blocks::CodeBlocksEvent;
use super::super::screens::exchange_log::ExchangeLogEvent;
use super::super::screens::model_picker::PickerEvent;
use super::super::screens::palette::PaletteEvent;
use super::super::screens::textarea_click::textarea_cell;
use super::super::view::{self, PaneAreas};
use super::chat_list::CHAT_ROW_LINES;
use super::{App, Focus, LineColumn, Screen, TextSelection};

/// Lines one wheel step scrolls a pane.
const WHEEL_LINES: i32 = 3;

/// Chats one wheel step moves the chat list.
const WHEEL_CHATS: isize = 3;

impl App {
    pub(super) fn handle_mouse(&mut self, mouse: MouseEvent) -> Vec<Effect> {
        let point = Position::new(mouse.column, mouse.row);
        if matches!(mouse.kind, MouseEventKind::Down(_)) {
            self.needs_redraw = true;
            self.status = None;
            self.set_text_selection(None);
        }
        if self.help_visible {
            self.handle_help_mouse(mouse, point);
            return Vec::new();
        }
        if self.screen.is_some() {
            return self.handle_screen_mouse(mouse);
        }
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(key) = self.footer_key_at(point)
        {
            return self.handle_key(key);
        }
        let panes = view::layout(self.screen_area(), self);
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => self.click(point, &panes),
            MouseEventKind::Drag(MouseButton::Left) => {
                self.drag_conversation(point, &panes);
                Vec::new()
            }
            MouseEventKind::Up(MouseButton::Left) => self.finish_conversation_drag(&panes),
            MouseEventKind::ScrollUp => self.wheel(point, &panes, -WHEEL_LINES),
            MouseEventKind::ScrollDown => self.wheel(point, &panes, WHEEL_LINES),
            _ => Vec::new(),
        }
    }

    /// A click never confirms a dialog or opens a chat from inside a pop-up;
    /// those paths only run from the screen handlers.
    fn click(&mut self, point: Position, panes: &PaneAreas) -> Vec<Effect> {
        if let Some((message_id, block)) = self.copy_label_at(point) {
            return self.copy_code_block(message_id, block);
        }
        if self.new_chat_at(point) {
            return self.apply(super::super::action::Action::NewChat);
        }
        if self.target_at(point) {
            return self.apply(super::super::action::Action::ChangeTarget);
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

    fn click_chips(&mut self, point: Position) {
        let Some(index) = self.chip_at(point.x) else {
            return;
        };
        if index < self.pending_images().len() {
            self.focus = Focus::Attachments;
            self.composer.selected_image = index;
        }
    }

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
        let mut effects = Vec::new();
        if let Some(id) = thinking {
            self.view.selected_message = Some(id);
            effects = self.toggle_selected_thinking();
        } else {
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
        }
        if let Some(cell) = view::conversation::cell_at(self, inner, point) {
            self.set_text_selection(Some(TextSelection {
                anchor: cell,
                head: cell,
            }));
        }
        effects
    }

    fn copy_code_block(&mut self, message_id: super::MessageId, block: usize) -> Vec<Effect> {
        let text = self
            .view
            .conversation
            .as_ref()
            .and_then(|conversation| {
                conversation
                    .messages
                    .iter()
                    .find(|message| message.id == message_id)
            })
            .and_then(|message| markdown::code_blocks(&message.content).get(block).cloned());
        match text {
            Some(block) => vec![Effect::CopyToClipboard {
                text: block.text,
                selection: false,
            }],
            None => Vec::new(),
        }
    }

    fn drag_conversation(&mut self, point: Position, panes: &PaneAreas) {
        let Some(selection) = self.text_selection() else {
            return;
        };
        let inner = Block::bordered().inner(panes.conversation);
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let column = point
            .x
            .saturating_sub(inner.x)
            .min(inner.width.saturating_sub(1));
        let height = usize::from(inner.height);
        let max_back = usize::from(self.view.max_scroll_back.get());
        let line = if point.y < inner.y {
            self.view.scroll_lines(-1);
            max_back.saturating_sub(usize::from(self.view.scroll_back))
        } else if point.y >= inner.y.saturating_add(inner.height) {
            self.view.scroll_lines(1);
            let offset = max_back.saturating_sub(usize::from(self.view.scroll_back));
            offset.saturating_add(height.saturating_sub(1))
        } else {
            let offset = max_back.saturating_sub(usize::from(self.view.scroll_back));
            offset.saturating_add(usize::from(point.y - inner.y))
        };
        let line_count = self.view.continuations.borrow().len();
        let line = if line_count > 0 {
            line.min(line_count - 1)
        } else {
            line
        };
        self.set_text_selection(Some(TextSelection {
            anchor: selection.anchor,
            head: LineColumn { line, column },
        }));
        self.needs_redraw = true;
    }

    fn finish_conversation_drag(&mut self, panes: &PaneAreas) -> Vec<Effect> {
        let Some(selection) = self.text_selection() else {
            return Vec::new();
        };
        if selection.anchor == selection.head {
            return Vec::new();
        }
        let inner = Block::bordered().inner(panes.conversation);
        let text = view::conversation::selected_text(self, inner.width).unwrap_or_default();
        vec![Effect::CopyToClipboard {
            text,
            selection: true,
        }]
    }

    fn click_prompt(&mut self, point: Position, area: Rect) {
        self.focus = Focus::Prompt;
        let inner = Block::bordered().inner(area);
        if !inner.contains(point) {
            return;
        }
        let (row, column) = textarea_cell(&self.composer.prompt, inner, point);
        self.composer
            .prompt
            .move_cursor(CursorMove::Jump(row, column));
    }

    fn wheel(&mut self, point: Position, panes: &PaneAreas, delta: i32) -> Vec<Effect> {
        if panes.sidebar.is_some_and(|area| area.contains(point)) {
            let steps = if delta < 0 { -WHEEL_CHATS } else { WHEEL_CHATS };
            self.scroll_chat_list(steps);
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

    fn handle_help_mouse(&mut self, mouse: MouseEvent, point: Position) {
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && !Block::bordered().inner(self.screen_area()).contains(point)
        {
            self.help_visible = false;
            self.scroll_help_top();
            return;
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => self.scroll_help_lines(-WHEEL_LINES),
            MouseEventKind::ScrollDown => self.scroll_help_lines(WHEEL_LINES),
            _ => {}
        }
    }

    fn handle_screen_mouse(&mut self, mouse: MouseEvent) -> Vec<Effect> {
        let area = self.screen_area();
        let Some(screen) = self.screen.take() else {
            return Vec::new();
        };
        if matches!(
            mouse.kind,
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
        ) {
            self.needs_redraw = true;
        }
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
            Screen::CodeBlocks(mut blocks) => match blocks.handle_mouse(mouse, area) {
                None => {
                    self.screen = Some(Screen::CodeBlocks(blocks));
                    Vec::new()
                }
                Some(CodeBlocksEvent::Cancel) => self.close_screen(),
                Some(CodeBlocksEvent::Copy(text)) => vec![Effect::CopyToClipboard {
                    text,
                    selection: false,
                }],
            },
            // A click never confirms a dialog or edits a value; these screens
            // take no mouse input.
            other => {
                self.screen = Some(other);
                Vec::new()
            }
        }
    }
}
