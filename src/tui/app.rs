//! Application state and the Elm-style update surface; `update` never performs
//! HTTP, and the app's one `Store` is used only on the UI loop.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::Rect;
use ratatui::widgets::Block;
use ratatui_textarea::TextArea;

use crate::config::Config;
use crate::generation::{Generation, Generations};
use crate::prompts::PromptFileInfo;
use crate::storage::{
    Chat, ChatId, ChatSummary, Message, MessageAttachment, MessageId, Role, Store,
};

use super::action::Action;
use super::clipboard::{self, ClipboardEnv};
use super::keymap;
use super::markdown::{Continuation, Rendered};
use super::screens::attach_path::AttachPath;
use super::screens::code_blocks::CodeBlocks;
use super::screens::confirm::Confirm;
use super::screens::exchange_log::ExchangeLog;
use super::screens::model_picker::ModelPicker;
use super::screens::palette::Palette;
use super::screens::params_editor::ParamsEditor;
use super::screens::request_preview::RequestPreview;
use super::screens::text_input::TextInput;
use super::theme::Theme;

mod chat_list;
pub(crate) mod exchange_log;
pub(crate) mod export;
mod history;
pub(crate) mod images;
mod input;
pub(crate) mod keys;
mod mouse;
mod params;
mod preview;
mod prompt_file;
mod rewind;
mod send;
mod target;

/// Where keyboard input goes when no modal screen is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    Sidebar,
    Conversation,
    Prompt,
    Attachments,
}

impl Focus {
    pub(crate) fn next(self) -> Focus {
        match self {
            Focus::Sidebar => Focus::Conversation,
            Focus::Conversation => Focus::Prompt,
            Focus::Prompt => Focus::Attachments,
            Focus::Attachments => Focus::Sidebar,
        }
    }
}

/// What the header can say about the open chat's prompt file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PromptState {
    None,
    Missing(PathBuf),
    Present(PromptFileInfo),
}

/// The open chat, shown in the conversation pane.
pub(crate) struct Conversation {
    pub(crate) chat: Chat,
    pub(crate) messages: Vec<Message>,
    pub(crate) prompt: PromptState,
    pub(crate) spent_usd: Option<f64>,
}

/// Figures for the sidebar context panel and the hidden-sidebar header summary.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ContextSummary {
    pub(crate) tokens: Option<u64>,
    pub(crate) context_window: Option<u64>,
    pub(crate) spent_usd: Option<f64>,
    pub(crate) has_prices: bool,
    pub(crate) target: String,
}

pub(crate) struct Composer {
    pub(super) prompt: TextArea<'static>,
    pub(super) pending_images: Vec<images::PendingImage>,
    pub(super) selected_image: usize,
    pub(super) edit: Option<history::EditTarget>,
    pub(super) pending_rewind: Option<rewind::PendingRewind>,
    pub(super) chip_columns: RefCell<Vec<(usize, u16, u16)>>,
}

impl Composer {
    fn new() -> Composer {
        Composer {
            prompt: new_prompt(&placeholder(false)),
            pending_images: Vec::new(),
            selected_image: 0,
            edit: None,
            pending_rewind: None,
            chip_columns: RefCell::new(Vec::new()),
        }
    }

    fn text(&self) -> String {
        self.prompt.lines().join("\n")
    }

    fn set_text(&mut self, text: &str, chat_open: bool) {
        let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        self.prompt = TextArea::new(lines);
        self.prompt.set_block(Block::bordered().title(" Prompt "));
        self.prompt.set_placeholder_text(placeholder(chat_open));
        self.prompt
            .move_cursor(ratatui_textarea::CursorMove::Bottom);
        self.prompt.move_cursor(ratatui_textarea::CursorMove::End);
    }

    fn reset(&mut self, chat_open: bool) {
        self.prompt = new_prompt(&placeholder(chat_open));
        self.clear_images();
        self.edit = None;
        self.pending_rewind = None;
    }

    fn set_placeholder(&mut self, chat_open: bool) {
        self.prompt.set_placeholder_text(placeholder(chat_open));
    }

    fn clear_images(&mut self) {
        self.pending_images.clear();
        self.selected_image = 0;
    }

    /// Replace the chips with the images stored on one message.
    ///
    /// Editing a user message restores its own attachments, so the replacement
    /// keeps them unless the user removes a chip. An assistant reply has none.
    fn restore_images(&mut self, attachments: &[MessageAttachment]) {
        self.clear_images();
        for attachment in attachments {
            self.pending_images
                .push(images::PendingImage::from_stored(attachment));
        }
    }
}

pub(crate) struct ChatList {
    pub(super) chats: Vec<ChatSummary>,
    pub(super) selected: usize,
    pub(super) list_top: usize,
    pub(super) search: String,
    pub(super) search_due: Option<Instant>,
    pub(super) search_focused: bool,
    pub(super) unread: HashSet<ChatId>,
}

impl ChatList {
    fn new() -> ChatList {
        ChatList {
            chats: Vec::new(),
            selected: 0,
            list_top: 0,
            search: String::new(),
            search_due: None,
            search_focused: false,
            unread: HashSet::new(),
        }
    }

    fn selected_chat_id(&self) -> Option<ChatId> {
        self.chats.get(self.selected).map(|chat| chat.id)
    }

    fn select_chat_id(&mut self, chat_id: ChatId) {
        if let Some(index) = self.chats.iter().position(|chat| chat.id == chat_id) {
            self.selected = index;
        }
    }

    fn clamp_top(&mut self, visible: usize) {
        if self.selected < self.list_top {
            self.list_top = self.selected;
        }
        if self.selected >= self.list_top + visible {
            self.list_top = self.selected + 1 - visible;
        }
        let max_top = self.chats.len().saturating_sub(visible);
        self.list_top = self.list_top.min(max_top);
    }

    fn move_selection(&mut self, delta: isize) {
        if self.chats.is_empty() {
            return;
        }
        let last = self.chats.len() - 1;
        self.selected = if delta < 0 {
            self.selected.saturating_sub(delta.unsigned_abs())
        } else {
            self.selected.saturating_add(delta.unsigned_abs()).min(last)
        };
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct MessageSpan {
    pub(super) id: MessageId,
    pub(super) start: usize,
    pub(super) end: usize,
}

/// A cell in the rendered conversation: a line index and a display column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineColumn {
    pub(crate) line: usize,
    pub(crate) column: u16,
}

/// A drag selection in the conversation pane, both ends inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextSelection {
    pub(crate) anchor: LineColumn,
    pub(crate) head: LineColumn,
}

/// A rendered line that is the label of a fenced code block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CodeLabelLine {
    pub(crate) line: usize,
    pub(crate) message_id: Option<MessageId>,
    pub(crate) block: usize,
}

/// The open conversation and everything derived from where it is scrolled.
pub(crate) struct ConversationView {
    pub(super) conversation: Option<Conversation>,
    pub(super) selected_message: Option<MessageId>,
    pub(super) raw_view: bool,
    pub(super) expanded_thinking: HashSet<MessageId>,
    pub(super) scroll_back: u16,
    /// The view knows how many lines the content produced at the current size;
    /// `update` clamps against this so Home and repeated paging cannot store a
    /// hidden overshoot.
    pub(super) max_scroll_back: Cell<u16>,
    pub(super) message_spans: RefCell<Vec<MessageSpan>>,
    pub(super) thinking_starts: RefCell<Vec<(MessageId, usize)>>,
    /// Parallel to the rendered conversation lines.
    pub(super) continuations: RefCell<Vec<Continuation>>,
    pub(super) code_labels: RefCell<Vec<CodeLabelLine>>,
    pub(super) text_selection: Option<TextSelection>,
    pub(super) visible_rows: Cell<u16>,
    /// This is derived data, not app state: `update` clears it when the width,
    /// raw mode or highlighting assets change, and the view fills it on first
    /// use.
    pub(super) render_cache: RefCell<HashMap<(MessageId, u16), Rendered>>,
}

impl ConversationView {
    fn new() -> ConversationView {
        ConversationView {
            conversation: None,
            selected_message: None,
            raw_view: false,
            expanded_thinking: HashSet::new(),
            scroll_back: 0,
            max_scroll_back: Cell::new(0),
            message_spans: RefCell::new(Vec::new()),
            thinking_starts: RefCell::new(Vec::new()),
            continuations: RefCell::new(Vec::new()),
            code_labels: RefCell::new(Vec::new()),
            text_selection: None,
            visible_rows: Cell::new(0),
            render_cache: RefCell::new(HashMap::new()),
        }
    }

    fn selected_message(&self) -> Option<&Message> {
        let conversation = self.conversation.as_ref()?;
        let id = self.selected_message?;
        conversation
            .messages
            .iter()
            .find(|message| message.id == id)
    }

    fn move_message_selection(&mut self, delta: isize) {
        let Some(conversation) = &self.conversation else {
            return;
        };
        if conversation.messages.is_empty() {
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
    }

    fn scroll(&mut self, action: Action, page_lines: u16) {
        let max = self.max_scroll_back.get();
        match action {
            Action::ScrollPageUp => {
                self.scroll_back = self.scroll_back.saturating_add(page_lines).min(max);
            }
            Action::ScrollPageDown => {
                self.scroll_back = self.scroll_back.min(max).saturating_sub(page_lines);
            }
            Action::ScrollTop => self.scroll_back = max,
            Action::ScrollBottom => self.scroll_back = 0,
            _ => {}
        }
    }

    /// A negative `delta` scrolls back toward older messages.
    fn scroll_lines(&mut self, delta: i32) {
        let max = self.max_scroll_back.get();
        if delta < 0 {
            let amount = u16::try_from(delta.unsigned_abs()).unwrap_or(u16::MAX);
            self.scroll_back = self.scroll_back.saturating_add(amount).min(max);
        } else {
            let amount = u16::try_from(delta).unwrap_or(u16::MAX);
            self.scroll_back = self.scroll_back.min(max).saturating_sub(amount);
        }
    }

    fn cached_markdown(&self, id: MessageId, width: u16) -> Option<Rendered> {
        self.render_cache.borrow().get(&(id, width)).cloned()
    }

    fn cache_markdown(&self, id: MessageId, width: u16, rendered: Rendered) {
        self.render_cache.borrow_mut().insert((id, width), rendered);
    }

    fn clear_render_cache(&self) {
        self.render_cache.borrow_mut().clear();
    }

    fn clear_cached_markdown(&self, id: MessageId) {
        self.render_cache
            .borrow_mut()
            .retain(|(message_id, _), _| *message_id != id);
    }
}

/// An open modal screen. Keys go to it until it closes.
pub(crate) enum Screen {
    Picker(ModelPicker),
    Text(TextInput),
    Confirm(Confirm),
    /// Boxed because its text area is much larger than the other screens.
    Params(Box<ParamsEditor>),
    /// Boxed for the same reason as the params editor: it dwarfs the rest.
    Preview(Box<RequestPreview>),
    ExchangeLog(ExchangeLog),
    Palette(Palette),
    AttachPath(Box<AttachPath>),
    CodeBlocks(CodeBlocks),
}

/// Rows outside the conversation's inner area when the prompt box is
/// `prompt_height` tall: the header, the attachment chips, the footer and the
/// conversation block's two borders.
pub(crate) fn non_conversation_rows(prompt_height: u16) -> u16 {
    5 + prompt_height
}

/// The prompt box's height: one row per text line plus borders, no more than a
/// third of the screen and never below the empty box's three rows.
pub(crate) fn prompt_box_height_for(lines: usize, screen_height: u16) -> u16 {
    let text_rows = u16::try_from(lines.max(1)).unwrap_or(u16::MAX);
    let height = text_rows.saturating_add(2);
    let maximum = (screen_height / 3).max(3);
    height.clamp(3, maximum)
}

pub(crate) struct App {
    pub(crate) should_quit: bool,
    pub(crate) needs_redraw: bool,
    data_dir: PathBuf,
    config: Config,
    /// The single-writer SQLite connection.
    store: Store,
    composer: Composer,
    list: ChatList,
    view: ConversationView,
    focus: Focus,
    sidebar_visible: bool,
    theme: Theme,
    help_visible: bool,
    /// Set when the terminal was left and re-entered (external editor), so the
    /// next draw must clear stale cells first.
    full_redraw: bool,
    screen: Option<Screen>,
    /// The screen returns the checked request, but spawning needs the HTTP
    /// client that only `effects` holds. This is cleared in the same iteration.
    pending_send: Option<send::PreparedSend>,
    status: Option<String>,
    generations: Generations,
    screen_width: u16,
    screen_height: u16,
    help_scroll: u16,
    help_max_scroll: Cell<u16>,
    help_page_rows: Cell<u16>,
    new_chat_rects: RefCell<Vec<Rect>>,
    target_rect: RefCell<Option<Rect>>,
    footer_keys: RefCell<Vec<(Rect, KeyEvent)>>,
    /// Each visible code block's `copy` label: rectangle, message and block.
    copy_rects: RefCell<Vec<(Rect, MessageId, usize)>>,
    clipboard_env: ClipboardEnv,
}

impl App {
    pub(crate) fn new(data_dir: PathBuf, config: Config, store: Store) -> App {
        let theme_setting = config.settings.theme.clone();
        let theme = Theme::from_setting(&theme_setting);
        let unknown_theme = Theme::parse_setting(&theme_setting)
            .is_none()
            .then(|| super::theme::unknown_setting_status(&theme_setting));
        let mut app = App {
            should_quit: false,
            needs_redraw: true,
            data_dir,
            config,
            store,
            composer: Composer::new(),
            list: ChatList::new(),
            view: ConversationView::new(),
            focus: Focus::Sidebar,
            sidebar_visible: true,
            theme,
            help_visible: false,
            full_redraw: false,
            screen: None,
            pending_send: None,
            status: None,
            generations: Generations::new(),
            screen_width: 80,
            screen_height: 24,
            help_scroll: 0,
            help_max_scroll: Cell::new(0),
            help_page_rows: Cell::new(1),
            new_chat_rects: RefCell::new(Vec::new()),
            target_rect: RefCell::new(None),
            footer_keys: RefCell::new(Vec::new()),
            copy_rects: RefCell::new(Vec::new()),
            clipboard_env: ClipboardEnv::detect(),
        };
        app.reload_chats();
        let mut notices = Vec::new();
        if !app.has_remote_provider() {
            notices.push(target::no_provider_notice(&app.config));
        }
        if let Some(unknown_theme) = unknown_theme {
            notices.push(unknown_theme);
        }
        if !notices.is_empty() {
            app.status = Some(notices.join(" "));
        }
        app
    }

    pub(crate) fn config(&self) -> &Config {
        &self.config
    }

    pub(crate) fn clipboard_env(&self) -> &ClipboardEnv {
        &self.clipboard_env
    }

    pub(crate) fn clipboard_summary(&self) -> String {
        clipboard::describe(&clipboard::plan(&self.clipboard_env, &self.config.settings))
    }

    #[cfg(test)]
    pub(crate) fn set_clipboard_env_for_test(&mut self, env: ClipboardEnv) {
        self.clipboard_env = env;
    }

    pub(crate) fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub(crate) fn set_status(&mut self, status: String) {
        self.status = Some(status);
        self.needs_redraw = true;
    }

    pub(crate) fn help_visible(&self) -> bool {
        self.help_visible
    }

    pub(crate) fn conversation(&self) -> Option<&Conversation> {
        self.view.conversation.as_ref()
    }

    /// The open chat's last finished reply and its stored spend, when there is a reply.
    pub(crate) fn context_summary(&self) -> Option<ContextSummary> {
        let conversation = self.view.conversation.as_ref()?;
        let last = conversation
            .messages
            .iter()
            .rev()
            .find(|message| message.role == Role::Assistant)?;
        let tokens = match (last.input_tokens, last.output_tokens) {
            (None, None) => None,
            (input, output) => Some(u64::from(input.unwrap_or(0)) + u64::from(output.unwrap_or(0))),
        };
        let target = format!("{}:{}", conversation.chat.provider, conversation.chat.model);
        let model = self.config.models.get(&target);
        let context_window = model.and_then(|model| model.context_window);
        let has_prices = model
            .is_some_and(|model| model.prices.input.is_some() && model.prices.output.is_some());
        Some(ContextSummary {
            tokens,
            context_window,
            spent_usd: conversation.spent_usd,
            has_prices,
            target,
        })
    }

    pub(crate) fn selected_message_id(&self) -> Option<MessageId> {
        self.view.selected_message
    }

    pub(crate) fn editing_role(&self) -> Option<Role> {
        self.composer.edit.as_ref().map(|edit| edit.role)
    }

    pub(crate) fn chats(&self) -> &[ChatSummary] {
        &self.list.chats
    }

    pub(crate) fn list_top(&self) -> usize {
        self.list.list_top
    }

    pub(crate) fn selected(&self) -> usize {
        self.list.selected
    }

    pub(crate) fn search(&self) -> &str {
        &self.list.search
    }

    pub(crate) fn search_focused(&self) -> bool {
        self.list.search_focused
    }

    pub(crate) fn is_unread(&self, chat_id: ChatId) -> bool {
        self.list.unread.contains(&chat_id)
    }

    pub(crate) fn has_unread_chats(&self) -> bool {
        !self.list.unread.is_empty()
    }

    pub(crate) fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    pub(crate) fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref()
    }

    pub(crate) fn is_streaming(&self, chat_id: ChatId) -> bool {
        self.generations.is_streaming(chat_id)
    }

    pub(crate) fn has_active_generations(&self) -> bool {
        self.generations.active_count() > 0
    }

    /// A local provider does not count: the app cannot know its server is
    /// running (F10.3).
    fn has_remote_provider(&self) -> bool {
        self.config
            .providers
            .values()
            .any(|provider| !provider.local && provider.is_configured())
    }

    pub(crate) fn raw_view(&self) -> bool {
        self.view.raw_view
    }

    pub(crate) fn thinking_expanded(&self, id: MessageId) -> bool {
        self.view.expanded_thinking.contains(&id)
    }

    pub(crate) fn scroll_back(&self) -> u16 {
        self.view.scroll_back
    }

    pub(crate) fn set_screen_size(&mut self, width: u16, height: u16) {
        self.screen_width = width;
        self.screen_height = height;
        let visible = self.visible_chat_rows();
        self.list.clamp_top(visible);
    }

    pub(crate) fn screen_area(&self) -> Rect {
        Rect::new(0, 0, self.screen_width, self.screen_height)
    }

    pub(crate) fn mouse_enabled(&self) -> bool {
        self.config.settings.mouse
    }

    pub(crate) fn help_scroll(&self) -> u16 {
        self.help_scroll
    }

    pub(crate) fn set_help_max_scroll(&self, max: u16) {
        self.help_max_scroll.set(max);
    }

    pub(crate) fn set_help_page_rows(&self, rows: u16) {
        self.help_page_rows.set(rows.max(1));
    }

    pub(crate) fn scroll_help_lines(&mut self, delta: i32) {
        let max = self.help_max_scroll.get();
        if delta < 0 {
            let amount = u16::try_from(delta.unsigned_abs()).unwrap_or(u16::MAX);
            self.help_scroll = self.help_scroll.saturating_sub(amount);
        } else {
            let amount = u16::try_from(delta).unwrap_or(u16::MAX);
            self.help_scroll = self.help_scroll.saturating_add(amount).min(max);
        }
        self.needs_redraw = true;
    }

    pub(crate) fn scroll_help_top(&mut self) {
        self.help_scroll = 0;
        self.needs_redraw = true;
    }

    pub(crate) fn scroll_help_bottom(&mut self) {
        self.help_scroll = self.help_max_scroll.get();
        self.needs_redraw = true;
    }

    pub(crate) fn help_page_lines(&self) -> u16 {
        self.help_page_rows.get().max(1)
    }

    pub(crate) fn prompt_box_height(&self) -> u16 {
        prompt_box_height_for(self.composer.prompt.lines().len(), self.screen_height)
    }

    /// The view calls this after measuring the content at the current size.
    pub(crate) fn set_max_scroll_back(&self, max: u16) {
        self.view.max_scroll_back.set(max);
    }

    pub(crate) fn set_message_spans(
        &self,
        spans: Vec<MessageSpan>,
        thinking_starts: Vec<(MessageId, usize)>,
        visible_rows: u16,
    ) {
        *self.view.message_spans.borrow_mut() = spans;
        *self.view.thinking_starts.borrow_mut() = thinking_starts;
        self.view.visible_rows.set(visible_rows);
    }

    pub(crate) fn set_conversation_meta(
        &self,
        continuations: Vec<Continuation>,
        code_labels: Vec<CodeLabelLine>,
    ) {
        *self.view.continuations.borrow_mut() = continuations;
        *self.view.code_labels.borrow_mut() = code_labels;
    }

    pub(crate) fn text_selection(&self) -> Option<TextSelection> {
        self.view.text_selection
    }

    pub(crate) fn set_text_selection(&mut self, selection: Option<TextSelection>) {
        if self.view.text_selection != selection {
            self.view.text_selection = selection;
            self.needs_redraw = true;
        }
    }

    pub(crate) fn set_chip_columns(&self, columns: Vec<(usize, u16, u16)>) {
        *self.composer.chip_columns.borrow_mut() = columns;
    }

    pub(crate) fn chip_at(&self, column: u16) -> Option<usize> {
        let columns = self.composer.chip_columns.borrow();
        columns
            .iter()
            .find(|(_, start, end)| column >= *start && column < *end)
            .map(|(index, _, _)| *index)
    }

    pub(crate) fn cached_markdown(&self, id: MessageId, width: u16) -> Option<Rendered> {
        self.view.cached_markdown(id, width)
    }

    pub(crate) fn cache_markdown(&self, id: MessageId, width: u16, rendered: Rendered) {
        self.view.cache_markdown(id, width, rendered);
    }

    /// Called when something every rendering depends on changes: the pane
    /// width, raw mode, or the messages being replaced wholesale.
    pub(crate) fn clear_render_cache(&mut self) {
        self.view.clear_render_cache();
    }

    /// Called when a message's text changes, so an edited reply cannot show its
    /// old rendering.
    pub(crate) fn clear_cached_markdown(&mut self, id: MessageId) {
        self.view.clear_cached_markdown(id);
    }

    pub(crate) fn focus(&self) -> Focus {
        self.focus
    }

    pub(crate) fn theme(&self) -> Theme {
        self.theme
    }

    pub(crate) fn sidebar_visible(&self) -> bool {
        self.sidebar_visible
    }

    /// The context panel needs three lines and the chat list keeps at least five rows.
    pub(crate) fn context_panel_visible(&self) -> bool {
        if self.context_summary().is_none() {
            return false;
        }
        let rows = chat_list::chat_list_rows_for(
            self.screen_height,
            self.prompt_box_height(),
            chat_list::CONTEXT_PANEL_LINES,
        );
        rows / chat_list::CHAT_ROW_LINES >= chat_list::MIN_PANEL_CHAT_ROWS
    }

    pub(crate) fn prompt(&self) -> &TextArea<'static> {
        &self.composer.prompt
    }

    pub(crate) fn prompt_text(&self) -> String {
        self.composer.text()
    }

    pub(crate) fn set_prompt(&mut self, text: &str) {
        let chat_open = self.view.conversation.is_some();
        self.composer.set_text(text, chat_open);
        self.needs_redraw = true;
    }

    pub(crate) fn clear_new_chat_rects(&self) {
        self.new_chat_rects.borrow_mut().clear();
    }

    pub(crate) fn record_new_chat_rect(&self, rect: Rect) {
        if rect.width > 0 && rect.height > 0 {
            self.new_chat_rects.borrow_mut().push(rect);
        }
    }

    pub(crate) fn new_chat_at(&self, point: ratatui::layout::Position) -> bool {
        self.new_chat_rects
            .borrow()
            .iter()
            .any(|rect| rect.contains(point))
    }

    pub(crate) fn clear_target_rect(&self) {
        *self.target_rect.borrow_mut() = None;
    }

    pub(crate) fn set_target_rect(&self, rect: Rect) {
        if rect.width > 0 && rect.height > 0 {
            *self.target_rect.borrow_mut() = Some(rect);
        }
    }

    pub(crate) fn target_at(&self, point: ratatui::layout::Position) -> bool {
        self.target_rect
            .borrow()
            .is_some_and(|rect| rect.contains(point))
    }

    pub(crate) fn clear_footer_keys(&self) {
        self.footer_keys.borrow_mut().clear();
    }

    pub(crate) fn record_footer_key(&self, rect: Rect, key: KeyEvent) {
        if rect.width > 0 && rect.height > 0 {
            self.footer_keys.borrow_mut().push((rect, key));
        }
    }

    pub(crate) fn footer_key_at(&self, point: ratatui::layout::Position) -> Option<KeyEvent> {
        self.footer_keys
            .borrow()
            .iter()
            .find(|(rect, _)| rect.contains(point))
            .map(|(_, key)| *key)
    }

    pub(crate) fn clear_copy_rects(&self) {
        self.copy_rects.borrow_mut().clear();
    }

    pub(crate) fn record_copy_rect(&self, rect: Rect, message_id: MessageId, block: usize) {
        if rect.width > 0 && rect.height > 0 {
            self.copy_rects.borrow_mut().push((rect, message_id, block));
        }
    }

    pub(crate) fn copy_label_at(
        &self,
        point: ratatui::layout::Position,
    ) -> Option<(MessageId, usize)> {
        self.copy_rects
            .borrow()
            .iter()
            .find(|(rect, _, _)| rect.contains(point))
            .map(|(_, message_id, block)| (*message_id, *block))
    }

    pub(crate) fn live_reply(&self, chat_id: ChatId) -> Option<&Generation> {
        self.generations.get(chat_id)
    }

    pub(crate) fn generations_mut(&mut self) -> &mut Generations {
        &mut self.generations
    }

    pub(crate) fn take_pending_send(&mut self) -> Option<send::PreparedSend> {
        self.pending_send.take()
    }

    pub(crate) fn take_full_redraw(&mut self) -> bool {
        std::mem::take(&mut self.full_redraw)
    }

    pub(crate) fn request_full_redraw(&mut self) {
        self.full_redraw = true;
        self.needs_redraw = true;
    }
}

#[cfg(test)]
mod tests;

fn placeholder(chat_open: bool) -> String {
    if chat_open {
        "Type a message. Enter sends; Shift+Enter adds a line.".to_string()
    } else {
        format!(
            "No chat open: press {} to start one.",
            keymap::first_label(Action::NewChat)
        )
    }
}

pub(super) fn no_chat_status() -> String {
    format!(
        "No chat open: press {} to start one.",
        keymap::first_label(Action::NewChat)
    )
}

/// "1 message" or "3 messages", with the noun singularized when needed.
pub(super) fn count_label(count: usize, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

fn new_prompt(placeholder: &str) -> TextArea<'static> {
    let mut prompt = TextArea::default();
    prompt.set_block(Block::bordered().title(" Prompt "));
    prompt.set_placeholder_text(placeholder);
    prompt
}
