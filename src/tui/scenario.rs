//! Scenario harness for TUI tests: the real app on a `TestBackend`, driven by
//! key and mouse events, with wiremock as every provider.
//!
//! A scenario feeds keys through `App::update`, runs the effects and draws a
//! frame, the same way `tui::run` does. It never touches a terminal or the
//! network, so it needs neither keys nor a TTY.
//!
//! ```ignore
//! let mut scenario = Scenario::with_chats(&[("Chat", "anthropic", "claude-opus-5-5")]).await;
//! scenario.mock_stream(ProviderType::Anthropic, include_str!("../../tests/fixtures/sse/anthropic_text.txt")).await;
//! scenario.keys("enter tab");
//! scenario.type_text("hello");
//! scenario.keys("enter");
//! scenario.wait_idle().await;
//! insta::assert_snapshot!("send", scenario.screen());
//! ```

use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::style::Style;
use tempfile::TempDir;
use tokio::sync::mpsc::{self, UnboundedReceiver};
use wiremock::MockServer;

use crate::config::{Config, Settings};
use crate::engine::{self, AppEvent};
use crate::storage::{ChatId, NewChat, Store};

use super::app::App;
use super::effects::{self, Context, Effect, UiEvent};
use super::view;

mod mock;

/// How long `wait_until` waits for background work before failing the test.
const WAIT_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct Scenario {
    app: App,
    context: Context,
    terminal: Terminal<TestBackend>,
    pub(super) server: MockServer,
    ui_events: UnboundedReceiver<UiEvent>,
    generation_events: UnboundedReceiver<AppEvent>,
    pending: Vec<Effect>,
    recorded: Vec<Effect>,
    chat_ids: Vec<ChatId>,
    // Keeps the prompts and export directories alive for the whole test.
    _directory: TempDir,
}

impl Scenario {
    /// A 120×40 scenario with these `(title, provider, model)` chats created.
    pub(crate) async fn with_chats(chats: &[(&str, &str, &str)]) -> Scenario {
        Scenario::new(120, 40, chats, |_| {}).await
    }

    /// A 120×40 scenario whose settings `adjust` changes before the app starts.
    pub(crate) async fn with_settings(
        chats: &[(&str, &str, &str)],
        adjust: impl FnOnce(&mut Settings),
    ) -> Scenario {
        Scenario::new(120, 40, chats, adjust).await
    }

    /// An empty scenario for another terminal size.
    pub(crate) async fn with_size(width: u16, height: u16) -> Scenario {
        Scenario::new(width, height, &[], |_| {}).await
    }

    /// A scenario of another size with these `(title, provider, model)` chats.
    pub(crate) async fn with_size_and_chats(
        width: u16,
        height: u16,
        chats: &[(&str, &str, &str)],
    ) -> Scenario {
        Scenario::new(width, height, chats, |_| {}).await
    }

    async fn new(
        width: u16,
        height: u16,
        chats: &[(&str, &str, &str)],
        adjust: impl FnOnce(&mut Settings),
    ) -> Scenario {
        let server = MockServer::start().await;
        let directory = match tempfile::tempdir() {
            Ok(directory) => directory,
            Err(error) => panic!("failed to create the scenario directory: {error}"),
        };

        let mut config = Config::with_defaults(&directory.path().join("config"));
        adjust(&mut config.settings);
        for provider in config.providers.values_mut() {
            provider.base_url = server.uri();
            provider.api_key = Some("test-key-0123456789".to_string());
            provider.api_key_env = None;
            provider.local = false;
            provider.enabled = true;
        }
        let prompts_dir = directory.path().join("prompts");
        config.settings.default_prompt_file = prompts_dir.join("default.md");
        config.settings.prompts_dir = prompts_dir;

        let mut store = match Store::open_in_memory() {
            Ok(store) => store,
            Err(error) => panic!("failed to open the scenario store: {error}"),
        };
        let mut chat_ids = Vec::new();
        for (title, provider, model) in chats {
            let id = store
                .create_chat(&NewChat {
                    title: title.to_string(),
                    provider: provider.to_string(),
                    model: model.to_string(),
                    ..NewChat::default()
                })
                .unwrap_or_else(|error| panic!("failed to create the scenario chat: {error}"));
            chat_ids.push(id);
        }

        let mut app = App::test_app_with(config, store, directory.path().to_path_buf());
        app.set_screen_size(width, height);

        let client = match engine::new_client() {
            Ok(client) => client,
            Err(error) => panic!("failed to build the scenario HTTP client: {error}"),
        };
        let (ui_events, ui_receiver) = mpsc::unbounded_channel();
        let (generation_events, generation_receiver) = mpsc::unbounded_channel();
        let context = Context {
            client,
            events: ui_events,
            generation_events,
        };

        let terminal = match Terminal::new(TestBackend::new(width, height)) {
            Ok(terminal) => terminal,
            Err(error) => panic!("failed to create the scenario terminal: {error}"),
        };

        let mut scenario = Scenario {
            app,
            context,
            terminal,
            server,
            ui_events: ui_receiver,
            generation_events: generation_receiver,
            pending: Vec::new(),
            recorded: Vec::new(),
            chat_ids,
            _directory: directory,
        };
        scenario.draw();
        scenario
    }

    pub(crate) fn app(&self) -> &App {
        &self.app
    }

    pub(crate) fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    /// The chat created at `index`, in creation order.
    pub(crate) fn chat_id(&self, index: usize) -> ChatId {
        match self.chat_ids.get(index) {
            Some(id) => *id,
            None => panic!("the scenario has no chat {index}"),
        }
    }

    /// Effects that needed the terminal or the OS, in the order they were asked for.
    pub(crate) fn recorded_effects(&self) -> &[Effect] {
        &self.recorded
    }

    /// Feed each key name in `spec` (space separated) and act on the effects.
    ///
    /// Names: `enter`, `esc`, `tab`, `up`, `pgup`, `f5`, `ctrl+n`, `shift+enter`
    /// and single characters.
    pub(crate) fn keys(&mut self, spec: &str) {
        for name in spec.split_whitespace() {
            self.feed(Event::Key(parse_key(name)));
            self.run_effects();
        }
    }

    /// Type `text` one character at a time, spaces included.
    pub(crate) fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            self.feed(Event::Key(KeyEvent::new(
                KeyCode::Char(character),
                KeyModifiers::NONE,
            )));
            self.run_effects();
        }
    }

    /// Click at a screen cell, as a press and a release do.
    pub(crate) fn click(&mut self, column: u16, row: u16) {
        self.feed_mouse(MouseEventKind::Down(MouseButton::Left), column, row);
        self.run_effects();
        self.feed_mouse(MouseEventKind::Up(MouseButton::Left), column, row);
        self.run_effects();
    }

    /// Turn the wheel up one step over a screen cell.
    pub(crate) fn wheel_up(&mut self, column: u16, row: u16) {
        self.feed_mouse(MouseEventKind::ScrollUp, column, row);
        self.run_effects();
    }

    /// Turn the wheel down one step over a screen cell.
    pub(crate) fn wheel_down(&mut self, column: u16, row: u16) {
        self.feed_mouse(MouseEventKind::ScrollDown, column, row);
        self.run_effects();
    }

    /// Click the first cell of `text` on the current screen and return that
    /// cell.
    ///
    /// Tests name what they click instead of hard-coding cells that move with
    /// the layout; a missing text panics with the screen.
    pub(crate) fn click_text(&mut self, text: &str) -> (u16, u16) {
        let cell = self.find_text(text);
        self.click(cell.0, cell.1);
        cell
    }

    /// The 0-based cell where `text` first appears on the current screen.
    pub(crate) fn find_text(&self, text: &str) -> (u16, u16) {
        let height = self.terminal.backend().buffer().area.height;
        for row in 0..height {
            let line = self.row(row);
            if let Some(byte) = line.find(text) {
                let column = u16::try_from(line[..byte].chars().count()).unwrap_or(u16::MAX);
                return (column, row);
            }
        }
        panic!("`{text}` is not on the screen:\n{}", self.screen());
    }

    fn feed_mouse(&mut self, kind: MouseEventKind, column: u16, row: u16) {
        self.feed(Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }));
    }

    /// Run every effect the last `update` returned, then draw a frame.
    pub(crate) fn run_effects(&mut self) {
        let effects = std::mem::take(&mut self.pending);
        effects::perform_recording(effects, &mut self.app, &self.context, &mut self.recorded);
        self.draw();
    }

    /// Draw the current state, for a test that changed the app directly.
    pub(crate) fn redraw(&mut self) {
        self.draw();
    }

    /// Pump background reports until `condition` holds.
    pub(crate) async fn wait_until(&mut self, condition: impl Fn(&App) -> bool) {
        let deadline = tokio::time::Instant::now() + WAIT_TIMEOUT;
        while !condition(&self.app) {
            let arrived = match tokio::time::timeout_at(deadline, self.next_event()).await {
                Ok(arrived) => arrived,
                Err(_) => panic!("timed out waiting for the app; screen:\n{}", self.screen()),
            };
            match arrived {
                Arrived::Stream(event) => self.app.handle_stream_event(event),
                Arrived::Ui(event) => self.apply_ui_event(event),
            }
            self.draw();
        }
        self.draw();
    }

    /// Wait until no chat is streaming.
    pub(crate) async fn wait_idle(&mut self) {
        let chat_ids = self.chat_ids.clone();
        self.wait_until(move |app| {
            chat_ids.iter().all(|id| !app.is_streaming(*id))
                && app.chats().iter().all(|chat| !app.is_streaming(chat.id))
        })
        .await;
    }

    /// The frame as text, followed by the cursor, focus and status lines.
    ///
    /// The mock server's URL is replaced with `http://mock`: its port changes
    /// on every run, and snapshots must not.
    pub(crate) fn screen(&self) -> String {
        let backend = self.terminal.backend();
        let cursor = if backend.cursor_visible() {
            let position = backend.cursor_position();
            format!("cursor: ({}, {})", position.x, position.y)
        } else {
            "cursor: hidden".to_string()
        };
        let status = self.app.status().unwrap_or("none");
        let text = backend
            .to_string()
            .replace(&self.server.uri(), "http://mock");
        format!(
            "{text}\n{cursor}\nfocus: {:?}\nstatus: {status}",
            self.app.focus()
        )
    }

    pub(crate) fn cell_style(&self, x: u16, y: u16) -> Style {
        self.terminal.backend().buffer()[(x, y)].style()
    }

    /// A compact dump of every distinct cell colour in the current frame.
    pub(crate) fn style_summary(&self) -> String {
        view::style_summary(self.terminal.backend().buffer())
    }

    /// One screen row as text, trailing spaces included.
    pub(crate) fn row(&self, y: u16) -> String {
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect()
    }

    fn feed(&mut self, event: Event) {
        self.pending.extend(self.app.update(event));
    }

    fn apply_ui_event(&mut self, event: UiEvent) {
        match event {
            UiEvent::Models { provider, result } => self.app.models_loaded(provider, result),
            UiEvent::Exported { result } => self.app.export_finished(result),
        }
    }

    fn draw(&mut self) {
        let app = &self.app;
        if let Err(error) = self.terminal.draw(|frame| view::draw(frame, app)) {
            panic!("failed to draw the scenario frame: {error}");
        }
    }

    async fn next_event(&mut self) -> Arrived {
        tokio::select! {
            Some(event) = self.generation_events.recv() => Arrived::Stream(event),
            Some(event) = self.ui_events.recv() => Arrived::Ui(event),
        }
    }
}

/// Which background channel reported.
enum Arrived {
    Stream(AppEvent),
    Ui(UiEvent),
}

/// Parse one key name, with optional `ctrl+`, `alt+` and `shift+` prefixes.
fn parse_key(spec: &str) -> KeyEvent {
    let mut modifiers = KeyModifiers::NONE;
    let mut name = spec;
    while let Some((prefix, rest)) = name.split_once('+') {
        match prefix {
            "ctrl" | "control" => modifiers |= KeyModifiers::CONTROL,
            "alt" | "option" => modifiers |= KeyModifiers::ALT,
            "shift" => modifiers |= KeyModifiers::SHIFT,
            _ => break,
        }
        name = rest;
    }

    let code = match name {
        "enter" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "backtab" => KeyCode::BackTab,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pgup" | "pageup" => KeyCode::PageUp,
        "pgdn" | "pagedown" => KeyCode::PageDown,
        "delete" | "del" => KeyCode::Delete,
        "backspace" => KeyCode::Backspace,
        "space" => KeyCode::Char(' '),
        _ => {
            if let Some(number) = name.strip_prefix('f')
                && let Ok(number) = number.parse::<u8>()
            {
                return KeyEvent::new(KeyCode::F(number), modifiers);
            }
            let mut characters = name.chars();
            match (characters.next(), characters.next()) {
                (Some(character), None) => KeyCode::Char(character),
                _ => panic!("unknown key `{spec}`"),
            }
        }
    };
    KeyEvent::new(code, modifiers)
}

#[cfg(test)]
mod tests;
