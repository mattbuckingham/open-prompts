//! Application state and the Elm-style `update` function.
//!
//! `update` is pure: it changes state and returns effects. All I/O happens in
//! `effects.rs`.

use ratatui::crossterm::event::{Event, KeyEvent, KeyEventKind};

use super::action::Action;
use super::effects::Effect;
use super::keymap;

/// State the views read and `update` changes.
pub(crate) struct App {
    /// Set when the event loop should stop after the current iteration.
    pub(crate) should_quit: bool,
    /// Set when the stored state no longer matches the last drawn frame.
    pub(crate) needs_redraw: bool,
    help_visible: bool,
}

impl App {
    /// A fresh app with an empty layout and no open chat.
    pub(crate) fn new() -> App {
        App {
            should_quit: false,
            needs_redraw: true,
            help_visible: false,
        }
    }

    /// Whether the placeholder help overlay is showing.
    pub(crate) fn help_visible(&self) -> bool {
        self.help_visible
    }

    /// Apply one terminal event, returning the effects it requires.
    ///
    /// Only key presses are acted on; repeats and releases are ignored so a
    /// held key does not repeat a command.
    pub(crate) fn update(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.handle_key(key),
            Event::Resize(_, _) => {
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
        match action {
            Action::Quit => vec![Effect::Quit],
            Action::ToggleHelp => {
                self.help_visible = !self.help_visible;
                self.needs_redraw = true;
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
    fn resize_requests_a_redraw() {
        let mut app = App::new();
        app.needs_redraw = false;

        assert_eq!(app.update(Event::Resize(80, 24)), Vec::new());
        assert!(app.needs_redraw);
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
