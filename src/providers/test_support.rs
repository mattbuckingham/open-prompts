//! Helpers shared by the provider adapter tests.
//! Compiled only for tests; no production behaviour.

use crate::providers::{Part, Role, Turn};
use crate::sse::{SseEvent, SseParser};

pub(crate) fn text_turn(role: Role, text: &str) -> Turn {
    Turn {
        role,
        parts: vec![Part::Text(text.to_string())],
        native: None,
    }
}

pub(crate) fn events_in(fixture: &str) -> Vec<SseEvent> {
    let mut parser = SseParser::new();
    let mut events = match parser.feed(fixture.as_bytes()) {
        Ok(events) => events,
        Err(error) => panic!("fixture did not parse: {error}"),
    };
    events.extend(parser.finish());
    events
}
