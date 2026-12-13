//! Conversation scrolling through `App::update`.

use ratatui::crossterm::event::{Event, KeyCode};

use super::super::{App, Focus};
use super::key;

#[test]
fn scrolling_clamps_to_the_content() {
    let mut app = App::test_app();
    app.focus = Focus::Conversation;
    app.set_max_scroll_back(50);

    app.update(key(KeyCode::PageDown));
    assert_eq!(app.scroll_back(), 0);

    app.update(key(KeyCode::PageUp));
    assert_eq!(app.scroll_back(), 16);

    app.update(key(KeyCode::PageDown));
    assert_eq!(app.scroll_back(), 0);

    // A page is the visible conversation height, not a fixed count.
    app.update(Event::Resize(80, 40));
    app.update(key(KeyCode::PageUp));
    assert_eq!(app.scroll_back(), 32);

    app.update(key(KeyCode::Home));
    assert_eq!(app.scroll_back(), 50);

    app.update(key(KeyCode::End));
    assert_eq!(app.scroll_back(), 0);
}

#[test]
fn the_prompt_box_grows_with_its_lines_up_to_a_third() {
    use super::super::{non_conversation_rows, prompt_box_height_for};

    assert_eq!(prompt_box_height_for(0, 24), 3);
    assert_eq!(prompt_box_height_for(1, 24), 3);
    assert_eq!(prompt_box_height_for(3, 24), 5);
    assert_eq!(prompt_box_height_for(20, 24), 8);
    assert_eq!(prompt_box_height_for(1, 6), 3);

    assert_eq!(non_conversation_rows(3), 8);
    assert_eq!(non_conversation_rows(8), 13);
}
