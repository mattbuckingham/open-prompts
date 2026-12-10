//! Conversation scrolling through `App::update`.

use ratatui::crossterm::event::{Event, KeyCode};

use super::super::{App, Focus};
use super::key;

#[test]
fn scrolling_clamps_to_the_content() {
    let mut app = App::test_app();
    app.focus = Focus::Conversation;
    app.set_max_scroll_back(50);

    app.update(key(KeyCode::Down));
    assert_eq!(app.scroll_back(), 0);

    app.update(key(KeyCode::Up));
    assert_eq!(app.scroll_back(), 1);

    app.update(key(KeyCode::PageUp));
    assert_eq!(app.scroll_back(), 17);

    app.update(key(KeyCode::PageDown));
    assert_eq!(app.scroll_back(), 1);

    // A page is the visible conversation height, not a fixed count.
    app.update(Event::Resize(80, 40));
    app.update(key(KeyCode::PageUp));
    assert_eq!(app.scroll_back(), 33);

    app.update(key(KeyCode::Home));
    assert_eq!(app.scroll_back(), 50);

    app.update(key(KeyCode::End));
    assert_eq!(app.scroll_back(), 0);
}
