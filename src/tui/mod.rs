//! Terminal setup, restore, panic hook and the main event loop.
//!
//! This module owns the terminal and drives `App::update` and `view::draw`. It
//! must not build requests or touch SQLite outside the event loop.

use std::io::{self, Stdout};
use std::panic;
use std::time::Duration;

use futures_util::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, EventStream, KeyboardEnhancementFlags,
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
                match event {
                    Some(Ok(event)) => {
                        let effects = app.update(event);
                        effects::perform(effects, &mut app);
                    }
                    Some(Err(error)) => return Err(error),
                    // The terminal stream ended; there is nothing left to read.
                    None => break,
                }
            }
            _ = redraw.tick() => {
                if app.needs_redraw {
                    terminal.draw(|frame| view::draw(frame, &app))?;
                    app.needs_redraw = false;
                }
            }
        }

        if app.should_quit {
            break;
        }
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
    }

    Ok(())
}

/// Undo every terminal change made by [`setup_terminal`].
///
/// Cleanup errors are ignored: there is nothing useful to do with them while
/// leaving, and a half-restored terminal is still better than a panic loop.
fn restore_terminal() {
    let _ = execute!(
        io::stdout(),
        PopKeyboardEnhancementFlags,
        DisableBracketedPaste
    );
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), LeaveAlternateScreen);
}

/// Restore the terminal before the previous panic hook prints the message.
fn install_panic_hook() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous(info);
    }));
}
