//! Application state and the Elm-style update surface.
//!
//! The state lives here; input handling is in `input`, chat-list commands in
//! `chat_list`, target changes in `target`, prompt-file changes in
//! `prompt_file`, params changes in `params`, the request preview in `preview`,
//! the exchange log in `exchange_log`, message history edits in `history`,
//! regeneration in `rewind`, image chips in `images` and exports in `export`.
//! `update` never performs HTTP, and the app's one `Store` is used only on the
//! UI loop.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use ratatui::text::Text;
use ratatui::widgets::Block;
use ratatui_textarea::TextArea;

use crate::config::Config;
use crate::generation::{Generation, Generations};
use crate::prompts::PromptFileInfo;
use crate::storage::{Chat, ChatId, ChatSummary, Message, MessageId, Role, Store};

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

/// Rows outside the conversation's inner area: header, attachment chips,
/// prompt box, footer, and the conversation block's two borders.
pub(crate) const NON_CONVERSATION_ROWS: u16 = 8;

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
    /// The chat list, filtered by `search` when it is not empty.
    chats: Vec<ChatSummary>,
    /// Index into `chats`.
    selected: usize,
    /// First chat index the sidebar shows, so the selection stays visible.
    list_top: usize,
    /// Text typed into the sidebar's search box.
    search: String,
    /// When the debounced search should run, if it is pending.
    search_due: Option<std::time::Instant>,
    /// Whether typed characters go to the search box instead of the chat list.
    search_focused: bool,
    /// Which pane receives navigation keys.
    focus: Focus,
    /// Whether the chat-list sidebar is shown.
    sidebar_visible: bool,
    /// The configured colours.
    theme: Theme,
    help_visible: bool,
    /// The open conversation, or `None` before a chat is opened.
    conversation: Option<Conversation>,
    /// The selected message in the open conversation, by database ID.
    selected_message: Option<MessageId>,
    /// The message being edited in the prompt, with the position it will replace.
    edit: Option<history::EditTarget>,
    /// A rewind waiting for confirmation or for the request preview to send.
    pending_rewind: Option<rewind::PendingRewind>,
    /// The prompt text box.
    prompt: TextArea<'static>,
    /// Images attached to the next message.
    pending_images: Vec<images::PendingImage>,
    /// Which chip the attachment row highlights.
    selected_image: usize,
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
    /// Whether replies show their stored text instead of rendered Markdown.
    raw_view: bool,
    /// How many lines the conversation is scrolled back from the bottom.
    scroll_back: u16,
    /// The largest useful `scroll_back`, reported by the conversation view.
    ///
    /// The view knows how many lines the content produced at the current size;
    /// `update` clamps against this so Home and repeated paging cannot store a
    /// hidden overshoot.
    max_scroll_back: Cell<u16>,
    /// The terminal height, used to size a scroll page and the chat list.
    screen_height: u16,
    /// Rendered Markdown keyed by message and pane width.
    ///
    /// This is derived data, not app state: `update` clears it when the width,
    /// raw mode or highlighting assets change, and the view fills it on first
    /// use.
    render_cache: RefCell<HashMap<(MessageId, u16), Text<'static>>>,
}

impl App {
    /// Load the chat list and show the first-run notice when it applies.
    pub(crate) fn new(data_dir: PathBuf, config: Config, store: Store) -> App {
        let theme = Theme::from_setting(&config.settings.theme);
        let mut app = App {
            should_quit: false,
            needs_redraw: true,
            data_dir,
            config,
            store,
            chats: Vec::new(),
            selected: 0,
            list_top: 0,
            search: String::new(),
            search_due: None,
            search_focused: false,
            focus: Focus::Sidebar,
            sidebar_visible: true,
            theme,
            help_visible: false,
            conversation: None,
            selected_message: None,
            edit: None,
            pending_rewind: None,
            prompt: new_prompt(),
            pending_images: Vec::new(),
            selected_image: 0,
            full_redraw: false,
            screen: None,
            pending_send: None,
            status: None,
            generations: Generations::new(),
            raw_view: false,
            scroll_back: 0,
            max_scroll_back: Cell::new(0),
            screen_height: 24,
            render_cache: RefCell::new(HashMap::new()),
        };
        app.reload_chats();
        if !app.has_configured_provider() {
            app.status = Some(target::no_provider_notice(&app.config));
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
        self.conversation.as_ref()
    }

    /// The selected message's ID, when one is selected.
    pub(crate) fn selected_message_id(&self) -> Option<MessageId> {
        self.selected_message
    }

    /// The selected message, when it is still in the open conversation.
    pub(crate) fn selected_message(&self) -> Option<&Message> {
        let conversation = self.conversation.as_ref()?;
        let id = self.selected_message?;
        conversation
            .messages
            .iter()
            .find(|message| message.id == id)
    }

    /// The role of the message being edited in the prompt, if any.
    pub(crate) fn editing_role(&self) -> Option<Role> {
        self.edit.as_ref().map(|edit| edit.role)
    }

    /// The chats currently listed in the sidebar.
    pub(crate) fn chats(&self) -> &[ChatSummary] {
        &self.chats
    }

    /// The first chat the sidebar should draw.
    pub(crate) fn list_top(&self) -> usize {
        self.list_top
    }

    /// The selected chat index.
    pub(crate) fn selected(&self) -> usize {
        self.selected
    }

    /// The sidebar's current search text.
    pub(crate) fn search(&self) -> &str {
        &self.search
    }

    /// Whether the sidebar's search box owns typed characters.
    pub(crate) fn search_focused(&self) -> bool {
        self.search_focused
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

    /// Whether any provider has a key (or is local), so the app can send.
    pub(crate) fn has_configured_provider(&self) -> bool {
        self.config.providers.values().any(|p| p.is_configured())
    }

    /// Whether the conversation is in raw (unrendered) mode.
    pub(crate) fn raw_view(&self) -> bool {
        self.raw_view
    }

    /// How many lines the conversation is scrolled back from the bottom.
    pub(crate) fn scroll_back(&self) -> u16 {
        self.scroll_back
    }

    /// Record the terminal height used to size a scroll page and the list.
    pub(crate) fn set_screen_height(&mut self, height: u16) {
        self.screen_height = height;
        self.clamp_list_top();
    }

    /// Record the furthest the conversation can be scrolled back.
    ///
    /// The view calls this after measuring the content at the current size.
    pub(crate) fn set_max_scroll_back(&self, max: u16) {
        self.max_scroll_back.set(max);
    }

    /// The furthest the conversation can be scrolled back.
    pub(super) fn max_scroll_back(&self) -> u16 {
        self.max_scroll_back.get()
    }

    /// Return a cached rendering of `id` at `width`, if present.
    pub(crate) fn cached_markdown(&self, id: MessageId, width: u16) -> Option<Text<'static>> {
        self.render_cache.borrow().get(&(id, width)).cloned()
    }

    /// Cache a rendering of `id` at `width`.
    pub(crate) fn cache_markdown(&self, id: MessageId, width: u16, text: Text<'static>) {
        self.render_cache.borrow_mut().insert((id, width), text);
    }

    /// Drop every cached rendering.
    ///
    /// Called when something every rendering depends on changes: the pane
    /// width, raw mode, or the messages being replaced wholesale.
    pub(crate) fn clear_render_cache(&mut self) {
        self.render_cache.borrow_mut().clear();
    }

    /// Drop one message's cached renderings at every width.
    ///
    /// Called when a message's text changes, so an edited reply cannot show its
    /// old rendering.
    pub(crate) fn clear_cached_markdown(&mut self, id: MessageId) {
        self.render_cache
            .borrow_mut()
            .retain(|(message_id, _), _| *message_id != id);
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
        &self.prompt
    }

    /// The prompt as plain text, with lines joined by newlines.
    pub(crate) fn prompt_text(&self) -> String {
        self.prompt.lines().join("\n")
    }

    /// Replace the prompt text and put the cursor at the end.
    pub(crate) fn set_prompt(&mut self, text: &str) {
        let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        self.prompt = TextArea::new(lines);
        self.prompt.set_block(Block::bordered().title(" Prompt "));
        self.prompt.set_placeholder_text(PLACEHOLDER);
        self.prompt
            .move_cursor(ratatui_textarea::CursorMove::Bottom);
        self.prompt.move_cursor(ratatui_textarea::CursorMove::End);
        self.needs_redraw = true;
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
const PLACEHOLDER: &str = "Type a message. Enter sends; Shift+Enter adds a line.";

/// Build an empty prompt box.
fn new_prompt() -> TextArea<'static> {
    let mut prompt = TextArea::default();
    prompt.set_block(Block::bordered().title(" Prompt "));
    prompt.set_placeholder_text(PLACEHOLDER);
    prompt
}
