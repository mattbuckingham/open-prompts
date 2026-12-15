//! Application state and the Elm-style update surface.
//!
//! The state lives here, grouped into `Composer`, `ChatList` and
//! `ConversationView`; pane keys are routed in `keys`, modal keys and terminal
//! events in `input`, chat-list commands in `chat_list`, target changes in
//! `target`, prompt-file changes in `prompt_file`, params changes in `params`,
//! the request preview in `preview`, the exchange log in `exchange_log`, message
//! history edits in `history`, regeneration in `rewind`, image chips in
//! `images`, exports in `export` and mouse events in `mouse`. `update` never
//! performs HTTP, and the app's one `Store` is used only on the UI loop.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use ratatui::layout::Rect;
use ratatui::text::Text;
use ratatui::widgets::Block;
use ratatui_textarea::TextArea;

use crate::config::Config;
use crate::generation::{Generation, Generations};
use crate::prompts::PromptFileInfo;
use crate::storage::{
    Chat, ChatId, ChatSummary, Message, MessageAttachment, MessageId, Role, Store,
};

use super::action::Action;
use super::keymap;
use super::screens::attach_path::AttachPath;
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
    /// The chat list: arrows move the selection, letters act on the chat.
    Sidebar,
    /// The conversation: arrows scroll.
    Conversation,
    /// The prompt: typing edits it, Enter sends.
    Prompt,
    /// The attachment chips: arrows select, Delete removes.
    Attachments,
}

impl Focus {
    /// The next pane in the Tab cycle.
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
    /// The chat has no system prompt file.
    None,
    /// The chat points at a file that is not readable now.
    Missing(PathBuf),
    /// The file exists and its metadata was read.
    Present(PromptFileInfo),
}

/// The open chat, shown in the conversation pane.
pub(crate) struct Conversation {
    /// The stored chat, including its current target and prompt path.
    pub(crate) chat: Chat,
    /// Messages in display order.
    pub(crate) messages: Vec<Message>,
    /// The prompt file's current state, refreshed when the chat is opened.
    pub(crate) prompt: PromptState,
}

/// The prompt box, its image chips and the edit or rewind it is carrying.
pub(crate) struct Composer {
    /// The prompt text box.
    pub(super) prompt: TextArea<'static>,
    /// Images attached to the next message.
    pub(super) pending_images: Vec<images::PendingImage>,
    /// Which chip the attachment row highlights.
    pub(super) selected_image: usize,
    /// The message being edited in the prompt, with the position it replaces.
    pub(super) edit: Option<history::EditTarget>,
    /// A rewind waiting for confirmation or for the request preview to send.
    pub(super) pending_rewind: Option<rewind::PendingRewind>,
    /// Each chip's screen columns as the last draw placed them, for clicks.
    pub(super) chip_columns: RefCell<Vec<(usize, u16, u16)>>,
}

impl Composer {
    /// An empty composer with a fresh prompt box.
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

    /// The prompt as plain text, with lines joined by newlines.
    fn text(&self) -> String {
        self.prompt.lines().join("\n")
    }

    /// Replace the prompt text and put the cursor at the end.
    fn set_text(&mut self, text: &str, chat_open: bool) {
        let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        self.prompt = TextArea::new(lines);
        self.prompt.set_block(Block::bordered().title(" Prompt "));
        self.prompt.set_placeholder_text(placeholder(chat_open));
        self.prompt
            .move_cursor(ratatui_textarea::CursorMove::Bottom);
        self.prompt.move_cursor(ratatui_textarea::CursorMove::End);
    }

    /// Drop the draft, the images and every edit or rewind marker.
    fn reset(&mut self, chat_open: bool) {
        self.prompt = new_prompt(&placeholder(chat_open));
        self.clear_images();
        self.edit = None;
        self.pending_rewind = None;
    }

    /// Change the placeholder shown while the prompt is empty.
    fn set_placeholder(&mut self, chat_open: bool) {
        self.prompt.set_placeholder_text(placeholder(chat_open));
    }

    /// Drop every image chip.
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

/// The chat list, its search box and the visible window into it.
pub(crate) struct ChatList {
    /// The chats, filtered by `search` when it is not empty.
    pub(super) chats: Vec<ChatSummary>,
    /// Index into `chats`.
    pub(super) selected: usize,
    /// First chat index the sidebar shows, so the selection stays visible.
    pub(super) list_top: usize,
    /// Text typed into the sidebar's search box.
    pub(super) search: String,
    /// When the debounced search should run, if it is pending.
    pub(super) search_due: Option<Instant>,
    /// Whether typed characters go to the search box instead of the list.
    pub(super) search_focused: bool,
}

impl ChatList {
    /// An empty list with the search box unfocused.
    fn new() -> ChatList {
        ChatList {
            chats: Vec::new(),
            selected: 0,
            list_top: 0,
            search: String::new(),
            search_due: None,
            search_focused: false,
        }
    }

    /// The selected chat's ID, if any.
    fn selected_chat_id(&self) -> Option<ChatId> {
        self.chats.get(self.selected).map(|chat| chat.id)
    }

    /// Select `chat_id` without opening it.
    fn select_chat_id(&mut self, chat_id: ChatId) {
        if let Some(index) = self.chats.iter().position(|chat| chat.id == chat_id) {
            self.selected = index;
        }
    }

    /// Keep the selection inside a window of `visible` chats.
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

    /// Move the selection by `delta` chats, clamped to the list.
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

/// Where one message's display lines start and end in the conversation.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MessageSpan {
    pub(super) id: MessageId,
    pub(super) start: usize,
    pub(super) end: usize,
}

/// The open conversation and everything derived from where it is scrolled.
pub(crate) struct ConversationView {
    /// The open conversation, or `None` before a chat is opened.
    pub(super) conversation: Option<Conversation>,
    /// The selected message in the open conversation, by database ID.
    pub(super) selected_message: Option<MessageId>,
    /// Whether replies show their stored text instead of rendered Markdown.
    pub(super) raw_view: bool,
    /// The replies whose thinking text the user expanded with `t`.
    pub(super) expanded_thinking: HashSet<MessageId>,
    /// How many lines the conversation is scrolled back from the bottom.
    pub(super) scroll_back: u16,
    /// The largest useful `scroll_back`, reported by the conversation view.
    ///
    /// The view knows how many lines the content produced at the current size;
    /// `update` clamps against this so Home and repeated paging cannot store a
    /// hidden overshoot.
    pub(super) max_scroll_back: Cell<u16>,
    /// Each stored message's display lines, reported by the view.
    pub(super) message_spans: RefCell<Vec<MessageSpan>>,
    /// The display line of each reply's "Thinking" summary, reported by the view.
    pub(super) thinking_starts: RefCell<Vec<(MessageId, usize)>>,
    /// How many lines the conversation pane showed last, reported by the view.
    pub(super) visible_rows: Cell<u16>,
    /// Rendered Markdown keyed by message and pane width.
    ///
    /// This is derived data, not app state: `update` clears it when the width,
    /// raw mode or highlighting assets change, and the view fills it on first
    /// use.
    pub(super) render_cache: RefCell<HashMap<(MessageId, u16), Text<'static>>>,
}

impl ConversationView {
    /// No open chat, nothing selected and no cached renderings.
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
            visible_rows: Cell::new(0),
            render_cache: RefCell::new(HashMap::new()),
        }
    }

    /// The selected message, when it is still in the open conversation.
    fn selected_message(&self) -> Option<&Message> {
        let conversation = self.conversation.as_ref()?;
        let id = self.selected_message?;
        conversation
            .messages
            .iter()
            .find(|message| message.id == id)
    }

    /// Move the message selection by `delta`, starting at the nearest end.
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

    /// Move the conversation by one scroll action, clamped to the content.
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

    /// Move the conversation by `delta` lines, as a wheel does.
    ///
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

    /// Return a cached rendering of `id` at `width`, if present.
    fn cached_markdown(&self, id: MessageId, width: u16) -> Option<Text<'static>> {
        self.render_cache.borrow().get(&(id, width)).cloned()
    }

    /// Cache a rendering of `id` at `width`.
    fn cache_markdown(&self, id: MessageId, width: u16, text: Text<'static>) {
        self.render_cache.borrow_mut().insert((id, width), text);
    }

    /// Drop every cached rendering.
    fn clear_render_cache(&self) {
        self.render_cache.borrow_mut().clear();
    }

    /// Drop one message's cached renderings at every width.
    fn clear_cached_markdown(&self, id: MessageId) {
        self.render_cache
            .borrow_mut()
            .retain(|(message_id, _), _| *message_id != id);
    }
}

/// An open modal screen. Keys go to it until it closes.
pub(crate) enum Screen {
    /// Target picker for a new chat or for changing the open chat's target.
    Picker(ModelPicker),
    /// Rename dialog.
    Text(TextInput),
    /// Destructive-action confirmation.
    Confirm(Confirm),
    /// Params and extra-headers editor for the open chat.
    ///
    /// Boxed because its text area is much larger than the other screens.
    Params(Box<ParamsEditor>),
    /// The assembled request, with an editable body.
    ///
    /// Boxed for the same reason as the params editor: it dwarfs the rest.
    Preview(Box<RequestPreview>),
    /// The open chat's raw request/response log.
    ExchangeLog(ExchangeLog),
    /// The command palette.
    Palette(Palette),
    /// Path input for attaching an image.
    AttachPath(Box<AttachPath>),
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

/// State the views read and `update` changes.
pub(crate) struct App {
    /// Set when the event loop should stop after the current iteration.
    pub(crate) should_quit: bool,
    /// Set when the stored state no longer matches the last drawn frame.
    pub(crate) needs_redraw: bool,
    /// Where export files are written.
    data_dir: PathBuf,
    /// The loaded configuration.
    config: Config,
    /// The single-writer SQLite connection.
    store: Store,
    /// The prompt box and what will be sent with it.
    composer: Composer,
    /// The chat list and its search box.
    list: ChatList,
    /// The open conversation and its view state.
    view: ConversationView,
    /// Which pane receives navigation keys.
    focus: Focus,
    /// Whether the chat-list sidebar is shown.
    sidebar_visible: bool,
    /// The configured colours.
    theme: Theme,
    help_visible: bool,
    /// Set when the terminal was left and re-entered (external editor), so the
    /// next draw must clear stale cells first.
    full_redraw: bool,
    /// The modal screen, if one is open.
    screen: Option<Screen>,
    /// A send the preview prepared, waiting for its `Effect::Send`.
    ///
    /// The screen returns the checked request, but spawning needs the HTTP
    /// client that only `effects` holds. This is cleared in the same iteration.
    pending_send: Option<send::PreparedSend>,
    /// A one-line message for the footer, such as an error or export path.
    status: Option<String>,
    /// Running generations, for the sidebar's live indicator.
    generations: Generations,
    /// The terminal size, used to size a scroll page and the chat list and to
    /// turn a click into a pane.
    screen_width: u16,
    screen_height: u16,
    /// How many lines the help screen is scrolled down.
    help_scroll: u16,
    /// The furthest help can scroll, reported by its latest draw.
    help_max_scroll: Cell<u16>,
    /// The rectangles of the "+ New" labels as the last draw placed them.
    new_chat_rects: RefCell<Vec<Rect>>,
}

impl App {
    /// Load the chat list and show the first-run notice when it applies.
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
            new_chat_rects: RefCell::new(Vec::new()),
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

    /// The configuration, for effects that need a provider's URL or headers.
    pub(crate) fn config(&self) -> &Config {
        &self.config
    }

    /// Where exports are written.
    pub(crate) fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Show a one-line status and request a redraw.
    pub(crate) fn set_status(&mut self, status: String) {
        self.status = Some(status);
        self.needs_redraw = true;
    }

    /// Whether the placeholder help overlay is showing.
    pub(crate) fn help_visible(&self) -> bool {
        self.help_visible
    }

    /// The open conversation, if a chat is open.
    pub(crate) fn conversation(&self) -> Option<&Conversation> {
        self.view.conversation.as_ref()
    }

    /// The selected message's ID, when one is selected.
    pub(crate) fn selected_message_id(&self) -> Option<MessageId> {
        self.view.selected_message
    }

    /// The role of the message being edited in the prompt, if any.
    pub(crate) fn editing_role(&self) -> Option<Role> {
        self.composer.edit.as_ref().map(|edit| edit.role)
    }

    /// The chats currently listed in the sidebar.
    pub(crate) fn chats(&self) -> &[ChatSummary] {
        &self.list.chats
    }

    /// The first chat the sidebar should draw.
    pub(crate) fn list_top(&self) -> usize {
        self.list.list_top
    }

    /// The selected chat index.
    pub(crate) fn selected(&self) -> usize {
        self.list.selected
    }

    /// The sidebar's current search text.
    pub(crate) fn search(&self) -> &str {
        &self.list.search
    }

    /// Whether the sidebar's search box owns typed characters.
    pub(crate) fn search_focused(&self) -> bool {
        self.list.search_focused
    }

    /// The status line, when there is one.
    pub(crate) fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// The open modal screen, if any.
    pub(crate) fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref()
    }

    /// Whether the chat has a reply streaming right now.
    pub(crate) fn is_streaming(&self, chat_id: ChatId) -> bool {
        self.generations.is_streaming(chat_id)
    }

    /// Whether any non-local provider has a key, so the first-run notice is
    /// not needed. A local provider does not count: the app cannot know its
    /// server is running (F10.3).
    fn has_remote_provider(&self) -> bool {
        self.config
            .providers
            .values()
            .any(|provider| !provider.local && provider.is_configured())
    }

    /// Whether the conversation is in raw (unrendered) mode.
    pub(crate) fn raw_view(&self) -> bool {
        self.view.raw_view
    }

    /// Whether the user expanded this reply's thinking text.
    pub(crate) fn thinking_expanded(&self, id: MessageId) -> bool {
        self.view.expanded_thinking.contains(&id)
    }

    /// How many lines the conversation is scrolled back from the bottom.
    pub(crate) fn scroll_back(&self) -> u16 {
        self.view.scroll_back
    }

    /// Record the terminal size used to size a scroll page, the chat list and
    /// mouse hit-testing.
    pub(crate) fn set_screen_size(&mut self, width: u16, height: u16) {
        self.screen_width = width;
        self.screen_height = height;
        let visible = self.visible_chat_rows();
        self.list.clamp_top(visible);
    }

    /// The whole terminal as one rectangle, for hit-testing.
    pub(crate) fn screen_area(&self) -> Rect {
        Rect::new(0, 0, self.screen_width, self.screen_height)
    }

    /// Whether the settings capture the mouse.
    pub(crate) fn mouse_enabled(&self) -> bool {
        self.config.settings.mouse
    }

    /// How far the help screen is scrolled down.
    pub(crate) fn help_scroll(&self) -> u16 {
        self.help_scroll
    }

    /// Record the furthest the help screen can scroll.
    pub(crate) fn set_help_max_scroll(&self, max: u16) {
        self.help_max_scroll.set(max);
    }

    /// Scroll the help screen by `delta` lines, clamped to its content.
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

    /// Scroll the help screen to its first line.
    pub(crate) fn scroll_help_top(&mut self) {
        self.help_scroll = 0;
        self.needs_redraw = true;
    }

    /// Scroll the help screen to its last page.
    pub(crate) fn scroll_help_bottom(&mut self) {
        self.help_scroll = self.help_max_scroll.get();
        self.needs_redraw = true;
    }

    /// The rows one help page moves: everything but the box border.
    pub(crate) fn help_page_lines(&self) -> u16 {
        self.screen_height.saturating_sub(2).max(1)
    }

    /// The prompt box's current height, from the text it holds.
    pub(crate) fn prompt_box_height(&self) -> u16 {
        prompt_box_height_for(self.composer.prompt.lines().len(), self.screen_height)
    }

    /// Record the furthest the conversation can be scrolled back.
    ///
    /// The view calls this after measuring the content at the current size.
    pub(crate) fn set_max_scroll_back(&self, max: u16) {
        self.view.max_scroll_back.set(max);
    }

    /// Record each message's display lines and each reply's thinking summary.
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

    /// Record each chip's screen columns, as the attachment row drew them.
    pub(crate) fn set_chip_columns(&self, columns: Vec<(usize, u16, u16)>) {
        *self.composer.chip_columns.borrow_mut() = columns;
    }

    /// The chip whose columns contain `column`, if any.
    pub(crate) fn chip_at(&self, column: u16) -> Option<usize> {
        let columns = self.composer.chip_columns.borrow();
        columns
            .iter()
            .find(|(_, start, end)| column >= *start && column < *end)
            .map(|(index, _, _)| *index)
    }

    /// Return a cached rendering of `id` at `width`, if present.
    pub(crate) fn cached_markdown(&self, id: MessageId, width: u16) -> Option<Text<'static>> {
        self.view.cached_markdown(id, width)
    }

    /// Cache a rendering of `id` at `width`.
    pub(crate) fn cache_markdown(&self, id: MessageId, width: u16, text: Text<'static>) {
        self.view.cache_markdown(id, width, text);
    }

    /// Drop every cached rendering.
    ///
    /// Called when something every rendering depends on changes: the pane
    /// width, raw mode, or the messages being replaced wholesale.
    pub(crate) fn clear_render_cache(&mut self) {
        self.view.clear_render_cache();
    }

    /// Drop one message's cached renderings at every width.
    ///
    /// Called when a message's text changes, so an edited reply cannot show its
    /// old rendering.
    pub(crate) fn clear_cached_markdown(&mut self, id: MessageId) {
        self.view.clear_cached_markdown(id);
    }

    /// Which pane owns the keyboard.
    pub(crate) fn focus(&self) -> Focus {
        self.focus
    }

    /// The configured colour theme.
    pub(crate) fn theme(&self) -> Theme {
        self.theme
    }

    /// Whether the chat-list sidebar is shown.
    pub(crate) fn sidebar_visible(&self) -> bool {
        self.sidebar_visible
    }

    /// The prompt text box.
    pub(crate) fn prompt(&self) -> &TextArea<'static> {
        &self.composer.prompt
    }

    /// The prompt as plain text, with lines joined by newlines.
    pub(crate) fn prompt_text(&self) -> String {
        self.composer.text()
    }

    /// Replace the prompt text and put the cursor at the end.
    pub(crate) fn set_prompt(&mut self, text: &str) {
        let chat_open = self.view.conversation.is_some();
        self.composer.set_text(text, chat_open);
        self.needs_redraw = true;
    }

    /// Forget the "+ New" label rectangles before a new frame is drawn.
    pub(crate) fn clear_new_chat_rects(&self) {
        self.new_chat_rects.borrow_mut().clear();
    }

    /// Record a "+ New" label's rectangle for mouse hit-testing.
    pub(crate) fn record_new_chat_rect(&self, rect: Rect) {
        if rect.width > 0 && rect.height > 0 {
            self.new_chat_rects.borrow_mut().push(rect);
        }
    }

    /// Whether `point` is inside one of the "+ New" labels.
    pub(crate) fn new_chat_at(&self, point: ratatui::layout::Position) -> bool {
        self.new_chat_rects
            .borrow()
            .iter()
            .any(|rect| rect.contains(point))
    }

    /// The chat's running generation, if it has one.
    pub(crate) fn live_reply(&self, chat_id: ChatId) -> Option<&Generation> {
        self.generations.get(chat_id)
    }

    /// The generation registry, for effects that start a send.
    pub(crate) fn generations_mut(&mut self) -> &mut Generations {
        &mut self.generations
    }

    /// Take the send the preview prepared, if there is one.
    pub(crate) fn take_pending_send(&mut self) -> Option<send::PreparedSend> {
        self.pending_send.take()
    }

    /// Whether the next draw must clear the terminal first.
    pub(crate) fn take_full_redraw(&mut self) -> bool {
        std::mem::take(&mut self.full_redraw)
    }

    /// Ask for a clean screen after the external editor changed the terminal.
    pub(crate) fn request_full_redraw(&mut self) {
        self.full_redraw = true;
        self.needs_redraw = true;
    }
}

#[cfg(test)]
mod tests;

/// The prompt hint shown while the box is empty.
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

/// The single status for an action that needs an open chat.
pub(super) fn no_chat_status() -> String {
    format!(
        "No chat open: press {} to start one.",
        keymap::first_label(Action::NewChat)
    )
}

/// Build an empty prompt box.
fn new_prompt(placeholder: &str) -> TextArea<'static> {
    let mut prompt = TextArea::default();
    prompt.set_block(Block::bordered().title(" Prompt "));
    prompt.set_placeholder_text(placeholder);
    prompt
}
