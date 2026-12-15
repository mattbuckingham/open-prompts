//! Terminal setup, restore, panic hook and the main event loop.
//!
//! This module owns the terminal and drives `App::update` and `view::draw`. It
//! must not build requests or touch SQLite outside the event loop.

use std::fs::{File, OpenOptions};
use std::io::{self, IsTerminal, Stdout, Write};
use std::panic;
use std::path::Path;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use ratatui::Terminal;
use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    EventStream, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
    supports_keyboard_enhancement,
};
use tokio::time::{Instant, MissedTickBehavior, interval_at};

use crate::config::Config;
use crate::engine;
use crate::paths::Paths;
use crate::storage::Store;

mod action;
mod app;
mod clipboard;
mod editor;
mod effects;
mod highlight;
mod keymap;
mod markdown;
#[cfg(test)]
mod scenario;
pub(crate) mod screens;
mod theme;
pub(crate) mod view;

use app::App;

/// The terminal type the event loop draws to.
type TuiTerminal = Terminal<CrosstermBackend<Stdout>>;

/// How often a pending redraw may happen, in milliseconds.
///
/// Stream deltas and key presses only set `App::needs_redraw`; this tick draws
/// them in one frame instead of one frame per event.
const REDRAW_INTERVAL: Duration = Duration::from_millis(16);

/// Whether this process has raw mode enabled.
static RAW_MODE: AtomicBool = AtomicBool::new(false);
/// Whether this process entered the alternate screen.
static ALTERNATE_SCREEN: AtomicBool = AtomicBool::new(false);
/// Whether this process enabled bracketed paste.
static BRACKETED_PASTE: AtomicBool = AtomicBool::new(false);
/// Whether this process captures the mouse.
static MOUSE_CAPTURE: AtomicBool = AtomicBool::new(false);
/// Whether the loaded settings ask for mouse capture.
///
/// The flag outlives a temporary restore (the external editor), so
/// `enable_terminal_modes` can turn capture back on without the config.
static MOUSE_WANTED: AtomicBool = AtomicBool::new(true);
/// Whether this process pushed the kitty keyboard flags and must pop them.
///
/// The panic hook reads this flag too, so a panic restores only what was
/// actually enabled. Sending a pop for flags another program set would corrupt
/// the terminal after exit.
static KEYBOARD_FLAGS_PUSHED: AtomicBool = AtomicBool::new(false);

/// Guards the one panic-hook installation per process.
static PANIC_HOOK: Once = Once::new();

/// Whether the terminal supports the kitty keyboard protocol.
static KEYBOARD_ENHANCEMENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Run the terminal UI until the user quits.
///
/// Returns an error if the process is not attached to a terminal, if the
/// database cannot be opened, or if the terminal cannot be set up, drawn to, or
/// restored. The terminal is restored on every exit path, including panics.
///
/// When `bench_startup` is set, one frame is drawn, the terminal is restored,
/// and the time from `started_at` to that drawn frame is printed to stderr.
pub(crate) async fn run(
    paths: Paths,
    config: Config,
    bench_startup: bool,
    started_at: std::time::Instant,
) -> io::Result<()> {
    require_interactive(io::stdin().is_terminal(), io::stdout().is_terminal())?;
    MOUSE_WANTED.store(config.settings.mouse, Ordering::SeqCst);

    let database = paths.data_dir.join("chats.db");
    let store_name = database.display().to_string();
    let store = tokio::task::spawn_blocking(move || Store::open(&database))
        .await
        .map_err(io::Error::other)?
        .map_err(|error| io::Error::other(format!("opening {store_name}: {error}")))?;

    // Terminal setup is blocking, so keep it off the async runtime.
    let mut terminal = tokio::task::spawn_blocking(setup_terminal)
        .await
        .map_err(io::Error::other)??;
    let result = event_loop(
        &mut terminal,
        paths.data_dir,
        config,
        store,
        bench_startup,
        started_at,
    )
    .await;
    restore_terminal();

    // Print after restoring so the measurement lands on the normal screen and
    // excludes the restore work itself.
    match result {
        Ok(Some(elapsed)) => {
            eprintln!(
                "first drawn frame: {:.1} ms",
                elapsed.as_secs_f64() * 1000.0
            );
            Ok(())
        }
        Ok(None) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Refuse to start when stdin or stdout is not a terminal.
fn require_interactive(stdin_is_terminal: bool, stdout_is_terminal: bool) -> io::Result<()> {
    if stdin_is_terminal && stdout_is_terminal {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::NotConnected,
        "open-prompts needs an interactive terminal on stdin and stdout",
    ))
}

/// Build the app and draw the first frame.
///
/// The draw happens before the keyboard probe, the shared HTTP client and the
/// event stream: the probe can wait up to two seconds for a terminal that never
/// answers, and none of the other work is needed to show the first frame.
fn new_app(
    terminal: &mut TuiTerminal,
    data_dir: std::path::PathBuf,
    config: Config,
    store: Store,
) -> io::Result<App> {
    let mut app = App::new(data_dir, config, store);
    let size = terminal.size()?;
    app.set_screen_size(size.width, size.height);
    draw_pending(terminal, &mut app)?;
    Ok(app)
}

/// Wait for the terminal to answer the keyboard probe, then start the stream.
async fn terminal_events() -> io::Result<EventStream> {
    tokio::task::spawn_blocking(enable_keyboard_enhancement)
        .await
        .map_err(io::Error::other)??;
    Ok(EventStream::new())
}

/// Wait for terminal events, apply them to `App`, and draw pending frames.
///
/// Returns the elapsed time when `bench_startup` stops the loop after the first
/// frame, and `None` when the user quits.
async fn event_loop(
    terminal: &mut TuiTerminal,
    data_dir: std::path::PathBuf,
    config: Config,
    store: Store,
    bench_startup: bool,
    started_at: std::time::Instant,
) -> io::Result<Option<Duration>> {
    let mut app = new_app(terminal, data_dir, config, store)?;
    if bench_startup {
        return Ok(Some(started_at.elapsed()));
    }
    let mut events = terminal_events().await?;

    // Background jobs report through this channel; one shared client serves
    // model lists and, later, generation tasks.
    let client = engine::new_client().map_err(io::Error::other)?;
    let (ui_sender, mut ui_events) = tokio::sync::mpsc::unbounded_channel();
    let (generation_sender, mut generation_events) = tokio::sync::mpsc::unbounded_channel();
    let context = effects::Context {
        client,
        events: ui_sender,
        generation_events: generation_sender,
    };

    // The periodic tick handles pending redraws, so it does not need to fire
    // immediately.
    let mut redraw = interval_at(Instant::now() + REDRAW_INTERVAL, REDRAW_INTERVAL);
    redraw.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            // Process pending input before the redraw tick so a key burst can
            // never starve input handling. The redraw tick comes next so a fast
            // stream cannot starve the frame either.
            biased;

            event = events.next() => {
                if !apply_event(&mut app, event, &context)? {
                    break;
                }
            }
            _ = redraw.tick() => {
                app.refresh_due_search(std::time::Instant::now());
                draw_pending(terminal, &mut app)?;
            }
            Some(event) = generation_events.recv() => {
                app.handle_stream_event(event);
            }
            Some(event) = ui_events.recv() => {
                match event {
                    effects::UiEvent::Models { provider, result } => {
                        app.models_loaded(provider, result);
                    }
                    effects::UiEvent::Exported { result } => {
                        app.export_finished(result);
                    }
                }
            }
        }

        if app.should_quit {
            break;
        }
    }

    Ok(None)
}

/// Apply one terminal event. Returns false when the event stream ended.
fn apply_event(
    app: &mut App,
    event: Option<io::Result<Event>>,
    context: &effects::Context,
) -> io::Result<bool> {
    match event {
        Some(Ok(event)) => {
            let effects = app.update(event);
            effects::perform(effects, app, context);
            Ok(true)
        }
        Some(Err(error)) => Err(error),
        None => Ok(false),
    }
}

/// Draw the pending frame, if any.
///
/// The flag is cleared before drawing so an event that arrives during the draw
/// marks the frame dirty again instead of being lost. A draw failure restores
/// the flag so the next tick retries.
fn draw_pending<B: Backend>(terminal: &mut Terminal<B>, app: &mut App) -> Result<(), B::Error> {
    // The one-time highlighting load finishes on its own thread; draw one more
    // frame so code blocks switch from plain to coloured text.
    if highlight::take_ready_notice() {
        app.clear_render_cache();
        app.needs_redraw = true;
    }

    // Leaving and re-entering the alternate screen (external editor) wipes the
    // cells ratatui thinks it already drew. `Terminal::clear` would ask the
    // terminal for its cursor position, and the event stream can consume that
    // reply, which fails the whole app; a same-size resize clears and resets
    // the buffers without reading the cursor.
    if app.take_full_redraw() {
        let area = terminal.size()?.into();
        terminal.resize(area)?;
        app.needs_redraw = true;
    }

    if !app.needs_redraw {
        return Ok(());
    }

    app.needs_redraw = false;
    if let Err(error) = terminal.draw(|frame| view::draw(frame, app)) {
        app.needs_redraw = true;
        return Err(error);
    }
    Ok(())
}

/// Enter raw mode and the alternate screen, then enable the extra input modes.
fn setup_terminal() -> io::Result<TuiTerminal> {
    if let Err(error) = enable_terminal_modes() {
        restore_terminal();
        return Err(error);
    }
    // Install the hook only after the modes it restores are actually enabled.
    install_panic_hook();

    // `Terminal::new` may fail after the screen has already changed; restore in
    // that case too so a failed launch never leaves the shell in raw mode.
    match Terminal::new(CrosstermBackend::new(io::stdout())) {
        Ok(terminal) => Ok(terminal),
        Err(error) => {
            restore_terminal();
            Err(error)
        }
    }
}

/// Enter raw mode, the alternate screen, bracketed paste and, when the setting
/// asks for it, mouse capture.
///
/// Each mode gets its own flag only after it is enabled, so a failure part-way
/// through leaves the restore path with an accurate list of what to undo. The
/// kitty keyboard protocol is enabled separately, after the first frame.
fn enable_terminal_modes() -> io::Result<()> {
    enable_raw_mode()?;
    RAW_MODE.store(true, Ordering::SeqCst);

    execute!(io::stdout(), EnterAlternateScreen)?;
    ALTERNATE_SCREEN.store(true, Ordering::SeqCst);

    execute!(io::stdout(), EnableBracketedPaste)?;
    BRACKETED_PASTE.store(true, Ordering::SeqCst);

    if MOUSE_WANTED.load(Ordering::SeqCst) {
        execute!(io::stdout(), EnableMouseCapture)?;
        MOUSE_CAPTURE.store(true, Ordering::SeqCst);
    }

    Ok(())
}

/// Push the kitty keyboard flags when the terminal supports them, so
/// Shift+Enter is distinguishable from Enter.
///
/// The support probe waits for the terminal's reply and can block for up to two
/// seconds, so the first frame is drawn before this runs. A failed probe is
/// treated as "unsupported" and is not retried; later re-entries (after the
/// external editor) reuse the cached answer and only re-push the flags.
///
/// Crossterm queues events that do not match the probe's filter instead of
/// dropping them, so a key typed while the terminal answers still reaches the
/// event stream afterwards.
fn enable_keyboard_enhancement() -> io::Result<()> {
    let supported =
        *KEYBOARD_ENHANCEMENT.get_or_init(|| supports_keyboard_enhancement().unwrap_or(false));
    if supported {
        execute!(
            io::stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
        KEYBOARD_FLAGS_PUSHED.store(true, Ordering::SeqCst);
    }
    Ok(())
}

/// Undo every terminal change made by [`enable_terminal_modes`].
///
/// Only modes recorded as enabled are undone, so this is safe to call from both
/// the normal exit path and the panic hook.
fn restore_terminal() {
    let mut writer = restore_writer(Path::new(terminal_device_path()));
    restore_modes(&mut writer);
}

/// Where restore sequences are written.
enum RestoreWriter {
    /// The controlling terminal, independent of stdout and stderr redirection.
    Terminal(File),
    /// Fallback when the controlling terminal cannot be opened. `run` has
    /// already checked that stdout is a terminal.
    Stdout(Stdout),
}

impl Write for RestoreWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            RestoreWriter::Terminal(file) => file.write(buffer),
            RestoreWriter::Stdout(stdout) => stdout.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            RestoreWriter::Terminal(file) => file.flush(),
            RestoreWriter::Stdout(stdout) => stdout.flush(),
        }
    }
}

/// The path of the controlling terminal on this platform.
fn terminal_device_path() -> &'static str {
    if cfg!(windows) { "CONOUT$" } else { "/dev/tty" }
}

/// Open `path` for restore writes, falling back to stdout.
fn restore_writer(path: &Path) -> RestoreWriter {
    match OpenOptions::new().write(true).open(path) {
        Ok(file) => RestoreWriter::Terminal(file),
        Err(_) => RestoreWriter::Stdout(io::stdout()),
    }
}

/// Write the pending restore commands to `writer`.
///
/// The separate writer keeps the panic path from waiting on the stdout lock
/// held by a draw, and keeps cleanup working when stderr is redirected.
fn restore_modes<W: Write>(writer: &mut W) {
    if KEYBOARD_FLAGS_PUSHED.swap(false, Ordering::SeqCst) {
        let _ = execute!(writer, PopKeyboardEnhancementFlags);
    }
    if MOUSE_CAPTURE.swap(false, Ordering::SeqCst) {
        let _ = execute!(writer, DisableMouseCapture);
    }
    if BRACKETED_PASTE.swap(false, Ordering::SeqCst) {
        let _ = execute!(writer, DisableBracketedPaste);
    }
    if ALTERNATE_SCREEN.swap(false, Ordering::SeqCst) {
        let _ = execute!(writer, LeaveAlternateScreen);
    }
    // Leave raw mode last: the exit sequences above should be written while the
    // terminal is still not line-processing them.
    if RAW_MODE.swap(false, Ordering::SeqCst) {
        let _ = disable_raw_mode();
    }
    let _ = writer.flush();
}

/// Restore the terminal before the previous panic hook prints the message.
///
/// Installed once per process, even if `run` is called again.
fn install_panic_hook() {
    PANIC_HOOK.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            restore_terminal();
            previous(info);
        }));
    });
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use ratatui::Terminal;
    use ratatui::backend::{ClearType, TestBackend, WindowSize};
    use ratatui::buffer::Cell;
    use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ratatui::layout::{Position, Size};

    use super::*;

    fn test_terminal() -> Terminal<TestBackend> {
        Terminal::new(TestBackend::new(80, 24))
            .unwrap_or_else(|error| panic!("failed to create the test terminal: {error}"))
    }

    fn key_event(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new(code, modifiers))
    }

    fn test_context() -> effects::Context {
        effects::Context {
            client: engine::new_client()
                .unwrap_or_else(|error| panic!("failed to build the test client: {error}")),
            events: tokio::sync::mpsc::unbounded_channel().0,
            generation_events: tokio::sync::mpsc::unbounded_channel().0,
        }
    }

    fn result_bool(result: io::Result<bool>) -> bool {
        result.unwrap_or_else(|error| panic!("unexpected event result: {error}"))
    }

    #[test]
    fn a_non_tty_is_refused() {
        assert!(require_interactive(true, true).is_ok());

        match require_interactive(false, true) {
            Ok(()) => panic!("stdin without a tty should be refused"),
            Err(error) => {
                assert_eq!(error.kind(), io::ErrorKind::NotConnected);
                assert!(error.to_string().contains("interactive terminal"));
            }
        }
        assert!(require_interactive(true, false).is_err());
    }

    #[test]
    fn the_terminal_device_path_matches_the_platform() {
        let expected = if cfg!(windows) { "CONOUT$" } else { "/dev/tty" };
        assert_eq!(terminal_device_path(), expected);
    }

    #[test]
    fn a_missing_terminal_device_falls_back_to_stdout() {
        let writer = restore_writer(std::path::Path::new("/definitely/not/a/tty"));
        assert!(matches!(writer, RestoreWriter::Stdout(_)));
    }

    #[test]
    fn ctrl_q_stops_the_loop() {
        let mut app = App::test_app();
        let event = key_event(KeyCode::Char('q'), KeyModifiers::CONTROL);

        assert!(result_bool(apply_event(
            &mut app,
            Some(Ok(event)),
            &test_context()
        )));
        assert!(app.should_quit);
    }

    #[test]
    fn a_stream_end_stops_the_loop() {
        let mut app = App::test_app();
        assert!(!result_bool(apply_event(&mut app, None, &test_context())));
    }

    #[test]
    fn a_stream_error_is_returned() {
        let mut app = App::test_app();
        match apply_event(
            &mut app,
            Some(Err(io::Error::other("reader failed"))),
            &test_context(),
        ) {
            Ok(_) => panic!("a stream error should stop the loop with an error"),
            Err(error) => assert_eq!(error.kind(), io::ErrorKind::Other),
        }
    }

    #[test]
    fn a_draw_error_is_returned() {
        let mut app = App::test_app();
        let backend = FailingBackend {
            inner: TestBackend::new(80, 24),
        };
        let mut terminal = Terminal::new(backend)
            .unwrap_or_else(|error| panic!("failed to create the failing terminal: {error}"));

        match draw_pending(&mut terminal, &mut app) {
            Ok(()) => panic!("a draw error should be returned"),
            Err(error) => assert_eq!(error.kind(), io::ErrorKind::Other),
        }
        assert!(app.needs_redraw, "a failed draw must stay pending");
    }

    #[test]
    fn an_event_marks_the_frame_dirty_and_the_tick_draws_it() {
        let mut app = App::test_app();
        let mut terminal = test_terminal();
        draw_pending(&mut terminal, &mut app)
            .unwrap_or_else(|error| panic!("failed to draw the first frame: {error}"));
        assert!(!app.needs_redraw);
        assert!(!terminal.backend().to_string().contains("Help"));

        let help = key_event(KeyCode::F(1), KeyModifiers::NONE);
        assert!(result_bool(apply_event(
            &mut app,
            Some(Ok(help)),
            &test_context()
        )));
        assert!(app.needs_redraw);
        // Handling the event must not draw; the next tick does that.
        assert!(!terminal.backend().to_string().contains("Help"));

        draw_pending(&mut terminal, &mut app)
            .unwrap_or_else(|error| panic!("failed to draw the help frame: {error}"));
        assert!(!app.needs_redraw);
        assert!(terminal.backend().to_string().contains("Help"));
    }

    /// A backend whose draw step always fails, to cover the propagation path.
    struct FailingBackend {
        inner: TestBackend,
    }

    /// Turn a `TestBackend` result that can never fail into its value.
    fn infallible<T>(result: Result<T, Infallible>) -> T {
        match result {
            Ok(value) => value,
            Err(never) => match never {},
        }
    }

    impl Backend for FailingBackend {
        type Error = io::Error;

        fn draw<'a, I>(&mut self, _content: I) -> io::Result<()>
        where
            I: Iterator<Item = (u16, u16, &'a Cell)>,
        {
            Err(io::Error::other("draw failed"))
        }

        fn hide_cursor(&mut self) -> io::Result<()> {
            infallible(self.inner.hide_cursor());
            Ok(())
        }

        fn show_cursor(&mut self) -> io::Result<()> {
            infallible(self.inner.show_cursor());
            Ok(())
        }

        fn get_cursor_position(&mut self) -> io::Result<Position> {
            Ok(infallible(self.inner.get_cursor_position()))
        }

        fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
            infallible(self.inner.set_cursor_position(position));
            Ok(())
        }

        fn clear(&mut self) -> io::Result<()> {
            infallible(self.inner.clear());
            Ok(())
        }

        fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
            infallible(self.inner.clear_region(clear_type));
            Ok(())
        }

        fn size(&self) -> io::Result<Size> {
            Ok(infallible(self.inner.size()))
        }

        fn window_size(&mut self) -> io::Result<WindowSize> {
            Ok(infallible(self.inner.window_size()))
        }

        fn flush(&mut self) -> io::Result<()> {
            infallible(self.inner.flush());
            Ok(())
        }
    }
}
