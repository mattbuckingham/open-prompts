//! Performs the effects returned by `App::update`.
//!
//! This is where generation tasks are spawned, the editor runs and the
//! clipboard is written. It must not render.

use super::app::App;

/// Work that must happen outside the pure `App::update` state change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Leave the event loop after the current iteration.
    Quit,
}

/// Apply `effects` in order.
pub(crate) fn perform(effects: Vec<Effect>, app: &mut App) {
    for effect in effects {
        match effect {
            Effect::Quit => app.should_quit = true,
        }
    }
}
