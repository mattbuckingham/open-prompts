//! Request preview tests that only need the app state.

use ratatui::crossterm::event::KeyCode;

use super::super::{App, Screen};
use super::key;

#[test]
fn f5_previews_the_request_without_sending() {
    let mut app = App::with_conversation(Vec::new());
    app.update(key(KeyCode::F(5)));

    assert!(matches!(app.screen(), Some(Screen::Preview(_))));
    assert!(app.update(key(KeyCode::Esc)).is_empty());
    assert!(app.screen().is_none());
}
