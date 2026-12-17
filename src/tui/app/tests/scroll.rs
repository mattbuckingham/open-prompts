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
fn arrows_step_through_a_message_that_fits_in_the_pane() {
    use super::super::history::{ArrowMove, arrow_move};

    let span = (10, 12);
    assert_eq!(arrow_move(true, span, 8, 20, true), ArrowMove::Step);
    assert_eq!(arrow_move(false, span, 8, 20, true), ArrowMove::Step);
    // The first message cannot step up; the last cannot step down.
    assert_eq!(arrow_move(true, span, 8, 20, false), ArrowMove::Stay);
    assert_eq!(arrow_move(false, span, 8, 20, false), ArrowMove::Stay);
}

#[test]
fn arrows_scroll_through_a_tall_message_then_step_past_it() {
    use super::super::history::{ArrowMove, arrow_move};

    let span = (10, 50);
    assert_eq!(arrow_move(false, span, 10, 20, true), ArrowMove::Scroll(13));
    assert_eq!(
        arrow_move(false, span, 29, 20, true),
        ArrowMove::Scroll(30),
        "one row short of the last line"
    );
    assert_eq!(
        arrow_move(false, span, 28, 20, true),
        ArrowMove::Scroll(30),
        "the last line lands on the bottom row"
    );
    assert_eq!(arrow_move(false, span, 30, 20, true), ArrowMove::Step);
    assert_eq!(arrow_move(false, span, 30, 20, false), ArrowMove::Stay);

    assert_eq!(arrow_move(true, span, 30, 20, true), ArrowMove::Scroll(27));
    assert_eq!(
        arrow_move(true, span, 11, 20, true),
        ArrowMove::Scroll(10),
        "the first line lands on the top row"
    );
    assert_eq!(arrow_move(true, span, 10, 20, true), ArrowMove::Step);
    assert_eq!(arrow_move(true, span, 10, 20, false), ArrowMove::Stay);
}

#[test]
fn revealing_an_off_screen_selection_uses_the_edge_in_the_direction_of_travel() {
    use super::super::history::{RevealDirection, reveal_offset};

    // Tall message above the window: read it from its end when moving up.
    let tall = (100, 160);
    assert_eq!(reveal_offset(tall, 200, 20, RevealDirection::Up), Some(140));
    assert_eq!(
        reveal_offset(tall, 200, 20, RevealDirection::Down),
        Some(100)
    );
    assert_eq!(
        reveal_offset(tall, 200, 20, RevealDirection::Nearest),
        Some(140)
    );

    // Short message below the window: its first line goes to the top row.
    let short = (200, 202);
    assert_eq!(
        reveal_offset(short, 30, 20, RevealDirection::Down),
        Some(200)
    );
    assert_eq!(
        reveal_offset(short, 30, 20, RevealDirection::Nearest),
        Some(200)
    );

    // First message at the top of the chat clamps without underflow.
    assert_eq!(reveal_offset((0, 2), 20, 20, RevealDirection::Up), Some(0));
}

#[test]
fn a_selection_already_on_screen_never_moves_the_view() {
    use super::super::history::{RevealDirection, reveal_offset};

    let span = (100, 120);
    assert_eq!(reveal_offset(span, 90, 20, RevealDirection::Up), None);
    assert_eq!(reveal_offset(span, 90, 20, RevealDirection::Down), None);
    assert_eq!(reveal_offset(span, 90, 20, RevealDirection::Nearest), None);
    assert_eq!(reveal_offset(span, 100, 20, RevealDirection::Up), None);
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
