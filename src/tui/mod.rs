//! Terminal setup, restore, panic hook and the main event loop.
//!
//! This module owns the terminal and drives `App::update` and `view::draw`. It
//! must not build requests or touch SQLite outside the event loop.

use std::io::{self, Stdout};
use std::panic;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use ratatui::Terminal;
use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, Event, EventStream, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
    supports_keyboard_enhancement,
};
use tokio::time::{MissedTickBehavior, interval};

mod action;
mod app;
mod clipboard;
mod editor;
mod effects;
mod highlight;
mod keymap;
mod markdown;
pub(crate) mod screens;
pub(crate) mod view;

use app::App;

/// The terminal type the event loop draws to.
type TuiTerminal = Terminal<CrosstermBackend<Stdout>>;

/// How often a pending redraw may happen, in milliseconds.
///
/// Stream deltas and key presses only set `App::needs_redraw`; this tick draws
/// them in one frame instead of one frame per event.
const REDRAW_INTERVAL: Duration = Duration::from_millis(16);

/// Whether this process pushed the kitty keyboard flags and must pop them.
///
/// The panic hook reads this flag too, so a panic restores only what was
/// actually enabled. Sending a pop for flags another program set would corrupt
/// the terminal after exit.
static KEYBOARD_FLAGS_PUSHED: AtomicBool = AtomicBool::new(false);

/// Guards the one panic-hook installation per process.
static PANIC_HOOK: Once = Once::new();

/// Run the terminal UI until the user quits.
///
/// Returns an error if the terminal cannot be set up, drawn to, or restored.
/// The terminal is restored on every exit path, including panics.
pub(crate) async fn run() -> io::Result<()> {
    let mut terminal = setup_terminal()?;
    let result = event_loop(&mut terminal).await;
    restore_terminal();
    result
}

/// Wait for terminal events, apply them to `App`, and draw pending frames.
async fn event_loop(terminal: &mut TuiTerminal) -> io::Result<()> {
    let mut app = App::new();
    let mut events = EventStream::new();
    let mut redraw = interval(REDRAW_INTERVAL);
    redraw.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            event = events.next() => {
                if !apply_event(&mut app, event)? {
                    break;
                }
            }
            _ = redraw.tick() => {
                draw_pending(terminal, &mut app)?;
            }
        }

        if app.should_quit {
            break;
        }
    }

    Ok(())
}

/// Apply one terminal event. Returns false when the event stream ended.
fn apply_event(app: &mut App, event: Option<io::Result<Event>>) -> io::Result<bool> {
    match event {
        Some(Ok(event)) => {
            let effects = app.update(event);
            effects::perform(effects, app);
            Ok(true)
        }
        Some(Err(error)) => Err(error),
        None => Ok(false),
    }
}

/// Draw the pending frame, if any.
fn draw_pending<B: Backend>(terminal: &mut Terminal<B>, app: &mut App) -> Result<(), B::Error> {
    if app.needs_redraw {
        terminal.draw(|frame| view::draw(frame, app))?;
        app.needs_redraw = false;
    }
    Ok(())
}

/// Enter raw mode and the alternate screen, then enable the extra input modes.
fn setup_terminal() -> io::Result<TuiTerminal> {
    install_panic_hook();
    enable_raw_mode()?;

    if let Err(error) = enable_input_modes() {
        restore_terminal();
        return Err(error);
    }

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

/// Enable bracketed paste and, when the terminal supports it, the kitty
/// keyboard protocol so Shift+Enter is distinguishable from Enter.
fn enable_input_modes() -> io::Result<()> {
    execute!(io::stdout(), EnterAlternateScreen, EnableBracketedPaste)?;

    if supports_keyboard_enhancement().unwrap_or(false) {
        execute!(
            io::stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
        KEYBOARD_FLAGS_PUSHED.store(true, Ordering::SeqCst);
    }

    Ok(())
}

/// Undo every terminal change made by [`setup_terminal`].
///
/// Cleanup errors are ignored: there is nothing useful to do with them while
/// leaving, and a half-restored terminal is still better than a panic loop.
fn restore_terminal() {
    if KEYBOARD_FLAGS_PUSHED.swap(false, Ordering::SeqCst) {
        let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
    }
    let _ = execute!(io::stdout(), DisableBracketedPaste);
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), LeaveAlternateScreen);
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

    fn result_bool(result: io::Result<bool>) -> bool {
        result.unwrap_or_else(|error| panic!("unexpected event result: {error}"))
    }

    #[test]
    fn ctrl_q_stops_the_loop() {
        let mut app = App::new();
        let event = key_event(KeyCode::Char('q'), KeyModifiers::CONTROL);

        assert!(result_bool(apply_event(&mut app, Some(Ok(event)))));
        assert!(app.should_quit);
    }

    #[test]
    fn a_stream_end_stops_the_loop() {
        let mut app = App::new();
        assert!(!result_bool(apply_event(&mut app, None)));
    }

    #[test]
    fn a_stream_error_is_returned() {
        let mut app = App::new();
        match apply_event(&mut app, Some(Err(io::Error::other("reader failed")))) {
            Ok(_) => panic!("a stream error should stop the loop with an error"),
            Err(error) => assert_eq!(error.kind(), io::ErrorKind::Other),
        }
    }

    #[test]
    fn a_draw_error_is_returned() {
        let mut app = App::new();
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
        let mut app = App::new();
        let mut terminal = test_terminal();
        draw_pending(&mut terminal, &mut app)
            .unwrap_or_else(|error| panic!("failed to draw the first frame: {error}"));
        assert!(!app.needs_redraw);
        assert!(!terminal.backend().to_string().contains("Help"));

        let help = key_event(KeyCode::F(1), KeyModifiers::NONE);
        assert!(result_bool(apply_event(&mut app, Some(Ok(help)))));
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
