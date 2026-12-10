//! Application state and the Elm-style `update` function.
//!
//! `update` is pure: it changes state and returns effects. All I/O happens in
//! `effects.rs`. Derived render data is cached here so `view/` stays read-only.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use ratatui::crossterm::event::{Event, KeyEvent, KeyEventKind};
use ratatui::text::Text;

use crate::storage::{Message, MessageId};

use super::action::Action;
use super::effects::Effect;
use super::keymap;

/// The open chat's messages, shown in the conversation pane.
///
/// T13 opens a chat and fills this; T14 only renders it.
pub(crate) struct Conversation {
    /// Messages in display order.
    pub(crate) messages: Vec<Message>,
}

/// Rows outside the conversation's inner area: header, attachment chips,
/// prompt box, footer, and the conversation block's two borders.
const NON_CONVERSATION_ROWS: u16 = 8;

/// State the views read and `update` changes.
pub(crate) struct App {
    /// Set when the event loop should stop after the current iteration.
    pub(crate) should_quit: bool,
    /// Set when the stored state no longer matches the last drawn frame.
    pub(crate) needs_redraw: bool,
    help_visible: bool,
    /// The open conversation, or `None` before a chat is opened.
    conversation: Option<Conversation>,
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
    /// The terminal height, used to size a scroll page.
    screen_height: u16,
    /// Rendered Markdown keyed by message and pane width.
    ///
    /// This is derived data, not app state: `update` clears it when the width,
    /// raw mode or highlighting assets change, and the view fills it on first
    /// use.
    render_cache: RefCell<HashMap<(MessageId, u16), Text<'static>>>,
}

impl App {
    /// A fresh app with an empty layout and no open chat.
    pub(crate) fn new() -> App {
        App {
            should_quit: false,
            needs_redraw: true,
            help_visible: false,
            conversation: None,
            raw_view: false,
            scroll_back: 0,
            max_scroll_back: Cell::new(0),
            screen_height: 24,
            render_cache: RefCell::new(HashMap::new()),
        }
    }

    /// Whether the placeholder help overlay is showing.
    pub(crate) fn help_visible(&self) -> bool {
        self.help_visible
    }

    /// The open conversation, if a chat is open.
    pub(crate) fn conversation(&self) -> Option<&Conversation> {
        self.conversation.as_ref()
    }

    /// Whether the conversation is in raw (unrendered) mode.
    pub(crate) fn raw_view(&self) -> bool {
        self.raw_view
    }

    /// How many lines the conversation is scrolled back from the bottom.
    pub(crate) fn scroll_back(&self) -> u16 {
        self.scroll_back
    }

    /// The number of rows one page scroll moves: the visible conversation rows.
    fn page_lines(&self) -> u16 {
        self.screen_height
            .saturating_sub(NON_CONVERSATION_ROWS)
            .max(1)
    }

    /// Record the terminal height used to size a scroll page.
    pub(crate) fn set_screen_height(&mut self, height: u16) {
        self.screen_height = height;
    }

    /// Record the furthest the conversation can be scrolled back.
    ///
    /// The view calls this after measuring the content at the current size.
    pub(crate) fn set_max_scroll_back(&self, max: u16) {
        self.max_scroll_back.set(max);
    }

    /// The furthest the conversation can be scrolled back.
    fn max_scroll_back(&self) -> u16 {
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
    /// Called when something the renderings depend on changes: the pane width,
    /// raw mode, the messages, or the lazy highlighting assets becoming ready.
    pub(crate) fn clear_render_cache(&mut self) {
        self.render_cache.borrow_mut().clear();
    }

    /// Apply one terminal event, returning the effects it requires.
    ///
    /// Only key presses are acted on; repeats and releases are ignored so a
    /// held key does not repeat a command.
    pub(crate) fn update(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.handle_key(key),
            Event::Resize(_, height) => {
                self.set_screen_height(height);
                // Cached renderings include the pane width.
                self.clear_render_cache();
                self.needs_redraw = true;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    /// Map a key press through the keymap and apply the resulting action.
    fn handle_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        match keymap::action_for_key(key) {
            Some(action) => self.apply(action),
            None => Vec::new(),
        }
    }

    /// Change state for `action` and return the effects it needs.
    fn apply(&mut self, action: Action) -> Vec<Effect> {
        self.needs_redraw = true;
        match action {
            Action::Quit => vec![Effect::Quit],
            Action::ToggleHelp => {
                self.help_visible = !self.help_visible;
                Vec::new()
            }
            Action::ToggleRawView => {
                self.raw_view = !self.raw_view;
                self.clear_render_cache();
                Vec::new()
            }
            Action::ScrollUp => {
                self.scroll_back = self
                    .scroll_back
                    .saturating_add(1)
                    .min(self.max_scroll_back());
                Vec::new()
            }
            Action::ScrollDown => {
                self.scroll_back = self
                    .scroll_back
                    .min(self.max_scroll_back())
                    .saturating_sub(1);
                Vec::new()
            }
            Action::ScrollPageUp => {
                self.scroll_back = self
                    .scroll_back
                    .saturating_add(self.page_lines())
                    .min(self.max_scroll_back());
                Vec::new()
            }
            Action::ScrollPageDown => {
                self.scroll_back = self
                    .scroll_back
                    .min(self.max_scroll_back())
                    .saturating_sub(self.page_lines());
                Vec::new()
            }
            Action::ScrollTop => {
                self.scroll_back = self.max_scroll_back();
                Vec::new()
            }
            Action::ScrollBottom => {
                self.scroll_back = 0;
                Vec::new()
            }
        }
    }
}

impl Default for App {
    fn default() -> App {
        App::new()
    }
}

#[cfg(test)]
impl App {
    /// An app showing `messages`, for rendering tests until T13 opens chats.
    pub(crate) fn with_conversation(messages: Vec<Message>) -> App {
        let mut app = App::new();
        app.conversation = Some(Conversation { messages });
        app
    }

    /// The number of cached renderings.
    pub(crate) fn cached_entries(&self) -> usize {
        self.render_cache.borrow().len()
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::*;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new(code, modifiers))
    }

    #[test]
    fn ctrl_q_returns_quit_effect() {
        let mut app = App::new();
        let effects = app.update(key(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert_eq!(effects, vec![Effect::Quit]);
    }

    #[test]
    fn quit_effect_sets_should_quit() {
        let mut app = App::new();
        let effects = app.update(key(KeyCode::Char('q'), KeyModifiers::CONTROL));
        super::super::effects::perform(effects, &mut app);
        assert!(app.should_quit);
    }

    #[test]
    fn f1_toggles_the_help_overlay() {
        let mut app = App::new();
        assert!(!app.help_visible());

        app.update(key(KeyCode::F(1), KeyModifiers::NONE));
        assert!(app.help_visible());

        app.update(key(KeyCode::F(1), KeyModifiers::NONE));
        assert!(!app.help_visible());
    }

    #[test]
    fn ctrl_r_toggles_raw_view_and_clears_the_cache() {
        let mut app = App::new();
        app.cache_markdown(1, 80, Text::raw("rendered"));
        assert!(!app.raw_view());
        assert_eq!(app.cached_entries(), 1);

        app.update(key(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert!(app.raw_view());
        assert_eq!(app.cached_entries(), 0);

        app.update(key(KeyCode::Char('R'), KeyModifiers::CONTROL));
        assert!(!app.raw_view());
    }

    #[test]
    fn scrolling_clamps_to_the_content() {
        let mut app = App::new();
        app.set_max_scroll_back(50);

        app.update(key(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 0);

        app.update(key(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 1);

        app.update(key(KeyCode::PageUp, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 17);

        app.update(key(KeyCode::PageDown, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 1);

        // A page is the visible conversation height, not a fixed count.
        app.update(Event::Resize(80, 40));
        app.update(key(KeyCode::PageUp, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 33);

        app.update(Event::Resize(80, 5));
        app.update(key(KeyCode::PageUp, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 34);

        app.update(key(KeyCode::Home, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 50);

        // Home must not leave a hidden overshoot that makes Down look stuck.
        app.update(key(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 49);

        app.update(key(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 50);

        app.update(key(KeyCode::End, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 0);

        app.set_max_scroll_back(20);
        app.update(key(KeyCode::Home, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 20);

        app.update(key(KeyCode::PageUp, KeyModifiers::NONE));
        assert_eq!(app.scroll_back(), 20);
    }

    #[test]
    fn key_releases_are_ignored() {
        let mut app = App::new();
        let release = KeyEvent::new_with_kind(
            KeyCode::Char('q'),
            KeyModifiers::CONTROL,
            ratatui::crossterm::event::KeyEventKind::Release,
        );

        assert_eq!(app.update(Event::Key(release)), Vec::new());
        assert!(!app.should_quit);
    }

    #[test]
    fn resize_requests_a_redraw_and_drops_cached_renderings() {
        let mut app = App::new();
        app.cache_markdown(1, 80, Text::raw("rendered"));
        app.needs_redraw = false;

        assert_eq!(app.update(Event::Resize(80, 24)), Vec::new());
        assert!(app.needs_redraw);
        assert_eq!(app.cached_entries(), 0);
    }

    #[test]
    fn unmapped_key_presses_do_nothing() {
        let mut app = App::new();
        assert_eq!(
            app.update(key(KeyCode::Char('x'), KeyModifiers::NONE)),
            Vec::new()
        );
        assert!(!app.should_quit);
        assert!(!app.help_visible());
    }
}
