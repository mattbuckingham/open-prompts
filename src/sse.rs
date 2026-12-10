//! A line-based Server-Sent Events parser.
//!
//! The parser only splits frames into `event:` and `data:` fields. It must not
//! interpret provider-specific JSON; the provider accumulators do that.
//!
//! Bytes are fed as they arrive, so a line or a `\r\n` split across network
//! chunks is still one line, and a split multibyte character is buffered with
//! its line. Decoding is lossy per line: invalid UTF-8 inside a line becomes the
//! replacement character instead of stopping the stream.

use thiserror::Error;

/// The largest buffer the parser holds before giving up.
///
/// A provider that streams megabytes without a line terminator is broken; the
/// cap keeps a bad stream from consuming all memory. It bounds the buffered
/// bytes, so a held-back `\r` counts too.
pub const MAX_BUFFER_BYTES: usize = 8 * 1024 * 1024;

/// Why a stream could not be parsed.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SseError {
    /// No line terminator arrived before the buffer limit.
    #[error("an SSE line exceeded {limit} bytes")]
    BufferLimit {
        /// The limit that was exceeded.
        limit: usize,
    },
}

/// One complete Server-Sent Events frame, dispatched by a blank line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// The `event:` field as sent; `None` means the SSE default, `message`.
    pub event: Option<String>,
    /// Every `data:` line joined with `\n`, with no trailing newline.
    pub data: String,
    /// The `id:` field sent with this frame, if any.
    pub id: Option<String>,
}

impl SseEvent {
    /// The event type, applying the SSE default of `message`.
    pub fn event_type(&self) -> &str {
        self.event.as_deref().unwrap_or("message")
    }

    /// Whether this frame is OpenAI's `data: [DONE]` terminator.
    ///
    /// The parser reports it as an ordinary event; stopping is the caller's
    /// decision.
    pub fn is_done(&self) -> bool {
        self.data.trim() == "[DONE]"
    }
}

/// An incremental SSE parser: feed bytes, collect complete frames.
#[derive(Debug, Default)]
pub struct SseParser {
    /// Bytes received but not yet a complete line.
    pending: Vec<u8>,
    /// The `event:` field of the frame being built.
    event: Option<String>,
    /// The `data:` fields of the frame being built.
    data: Vec<String>,
    /// The `id:` field of the frame being built.
    id: Option<String>,
    /// Whether any line has been handled yet, so a leading BOM is stripped once.
    started: bool,
}

impl SseParser {
    /// A parser with no buffered bytes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed a network chunk and return the frames it completed.
    ///
    /// Events completed earlier keep their order, and several events in one
    /// chunk come back together. A line longer than [`MAX_BUFFER_BYTES`] is
    /// refused and the parser resets, so a broken stream cannot exhaust memory.
    /// On that error the buffered bytes and any in-progress frame are discarded.
    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, SseError> {
        // Refuse before buffering, so one huge chunk cannot allocate past the
        // cap. Network chunks are far below this size, so a chunk this large is
        // already a broken stream.
        if chunk.len() > MAX_BUFFER_BYTES.saturating_sub(self.pending.len()) {
            self.pending.clear();
            self.started = false;
            self.clear_frame();
            return Err(SseError::BufferLimit {
                limit: MAX_BUFFER_BYTES,
            });
        }
        self.pending.extend_from_slice(chunk);
        let mut events = Vec::new();

        while let Some((line_end, terminator_len)) = next_line_end(&self.pending) {
            let text = String::from_utf8_lossy(&self.pending[..line_end]).into_owned();
            self.pending.drain(..line_end + terminator_len);
            self.handle_line(&text, &mut events);
        }

        Ok(events)
    }

    /// Flush the final line and any event that had no closing blank line.
    ///
    /// A final `\r` is treated as that line's terminator. The provider should
    /// end the stream with a blank line; this keeps a truncated response from
    /// silently dropping a complete frame.
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let mut events = Vec::new();

        if !self.pending.is_empty() {
            let mut line = std::mem::take(&mut self.pending);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let text = String::from_utf8_lossy(&line).into_owned();
            self.handle_line(&text, &mut events);
        }

        self.dispatch(&mut events);
        events
    }

    /// Apply one complete line (without its terminator) to the frame state.
    fn handle_line(&mut self, line: &str, events: &mut Vec<SseEvent>) {
        // A stream may start with a BOM; the spec says to ignore it.
        let line = if self.started {
            line
        } else {
            self.started = true;
            line.strip_prefix('\u{feff}').unwrap_or(line)
        };
        if line.is_empty() {
            // Only an exactly empty line dispatches; a whitespace-only line is
            // an unknown field and is ignored below.
            self.dispatch(events);
            return;
        }
        if line.starts_with(':') {
            return; // A comment, often a keep-alive.
        }

        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            // A line without a colon is a field with an empty value.
            None => (line, ""),
        };

        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => self.data.push(value.to_string()),
            "id" => self.id = Some(value.to_string()),
            // `retry:` and unknown fields do not affect what we send.
            _ => {}
        }
    }

    /// Drop the frame being built without emitting it.
    fn clear_frame(&mut self) {
        self.event = None;
        self.data.clear();
        self.id = None;
    }

    /// Emit the frame being built, unless its data buffer is empty.
    ///
    /// The SSE spec dispatches no event for a frame whose whole data is empty
    /// (a keep-alive or a single empty `data:` line), and resets the event
    /// type either way.
    fn dispatch(&mut self, events: &mut Vec<SseEvent>) {
        let data = self.data.join("\n");
        // `take` clears the event type and id, which is what the SSE spec does
        // at the end of every dispatch, including a data-less keep-alive.
        let event = self.event.take();
        let id = self.id.take();
        self.data.clear();
        if !data.is_empty() {
            events.push(SseEvent { event, data, id });
        }
    }
}

/// Find the next line terminator (`\n`, `\r` or `\r\n`).
///
/// A trailing `\r` is held back: the next chunk may start with `\n`, and the
/// pair must count as one terminator.
fn next_line_end(bytes: &[u8]) -> Option<(usize, usize)> {
    for (index, byte) in bytes.iter().enumerate() {
        match byte {
            b'\n' => return Some((index, 1)),
            b'\r' => {
                if index + 1 == bytes.len() {
                    return None;
                }
                if bytes[index + 1] == b'\n' {
                    return Some((index, 2));
                }
                return Some((index, 1));
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_ok(parser: &mut SseParser, chunk: &[u8]) -> Vec<SseEvent> {
        match parser.feed(chunk) {
            Ok(events) => events,
            Err(error) => panic!("unexpected SSE error: {error}"),
        }
    }

    fn parse_all(chunks: &[&[u8]]) -> Vec<SseEvent> {
        let mut parser = SseParser::new();
        let mut events = Vec::new();
        for chunk in chunks {
            events.extend(feed_ok(&mut parser, chunk));
        }
        events.extend(parser.finish());
        events
    }

    #[test]
    fn a_leading_bom_is_ignored() {
        let events = parse_all(&[b"\xef\xbb\xbfdata: one\n\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "one");
    }

    #[test]
    fn reads_an_event_type_and_its_data() {
        let events = parse_all(&[b"event: content_block_delta\ndata: {\"i\":0}\n\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event.as_deref(), Some("content_block_delta"));
        assert_eq!(events[0].event_type(), "content_block_delta");
        assert_eq!(events[0].data, "{\"i\":0}");
        assert!(!events[0].is_done());
    }

    #[test]
    fn the_event_type_defaults_to_message() {
        let events = parse_all(&[b"data: hello\n\n"]);
        assert_eq!(events[0].event, None);
        assert_eq!(events[0].event_type(), "message");
    }

    #[test]
    fn joins_multiple_data_lines_with_a_newline() {
        let events = parse_all(&[b"data: first\ndata: second\ndata: third\n\n"]);
        assert_eq!(events[0].data, "first\nsecond\nthird");
    }

    #[test]
    fn strips_one_leading_space_after_the_colon_only() {
        let events = parse_all(&[b"data:  two spaces \n\n"]);
        assert_eq!(events[0].data, " two spaces ");
    }

    #[test]
    fn ignores_comments_and_unknown_fields() {
        let events = parse_all(&[b": keep-alive\nretry: 500\nfoo: bar\ndata: kept\n\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "kept");
    }

    #[test]
    fn a_frame_without_data_produces_no_event() {
        let events = parse_all(&[b": ping\n\nevent: ping\n\n"]);
        assert!(events.is_empty());
    }

    #[test]
    fn handles_crlf_line_endings() {
        let events = parse_all(&[b"event: x\r\ndata: one\r\n\r\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event.as_deref(), Some("x"));
        assert_eq!(events[0].data, "one");
    }

    #[test]
    fn handles_cr_only_line_endings() {
        let events = parse_all(&[b"data: one\r\r"]);
        assert_eq!(events[0].data, "one");
    }

    #[test]
    fn keeps_an_event_split_across_chunks() {
        let events = parse_all(&[b"event: x\nda", b"ta: split ac", b"ross\n", b"\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event.as_deref(), Some("x"));
        assert_eq!(events[0].data, "split across");
    }

    #[test]
    fn keeps_a_crlf_split_between_chunks() {
        let events = parse_all(&[b"data: one\r", b"\n\r", b"\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "one");
    }

    #[test]
    fn returns_several_events_from_one_chunk() {
        let events = parse_all(&[b"data: one\n\ndata: two\n\n"]);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data, "one");
        assert_eq!(events[1].data, "two");
    }

    #[test]
    fn recognizes_done_without_stopping() {
        let events = parse_all(&[b"data: {}\n\ndata: [DONE]\n\n"]);
        assert_eq!(events.len(), 2);
        assert!(!events[0].is_done());
        assert!(events[1].is_done());
    }

    #[test]
    fn done_with_extra_data_is_not_done() {
        let events = parse_all(&[b"data: [DONE]\ndata: extra\n\n"]);
        assert_eq!(events[0].data, "[DONE]\nextra");
        assert!(!events[0].is_done());
    }

    #[test]
    fn a_complete_crlf_frame_dispatches_in_feed_and_finish_is_empty() {
        let mut parser = SseParser::new();
        let events = feed_ok(&mut parser, b"data: one\r\n\r\n");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "one");
        assert!(parser.finish().is_empty());
    }

    #[test]
    fn finish_flushes_a_frame_without_a_closing_blank_line() {
        let mut parser = SseParser::new();
        assert!(feed_ok(&mut parser, b"data: last").is_empty());
        let events = parser.finish();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "last");
        assert!(parser.finish().is_empty());
    }

    #[test]
    fn an_empty_data_line_produces_no_event() {
        let events = parse_all(&[b"data:\n\ndata\n\n"]);
        assert!(events.is_empty());
    }

    #[test]
    fn finish_dispatches_a_line_terminated_without_a_blank_line() {
        let mut parser = SseParser::new();
        assert!(feed_ok(&mut parser, b"data: one\n").is_empty());
        let events = parser.finish();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "one");
    }

    #[test]
    fn finish_dispatches_a_crlf_line_without_a_blank_line() {
        let mut parser = SseParser::new();
        assert!(feed_ok(&mut parser, b"data: one\r\n").is_empty());
        let events = parser.finish();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "one");
    }

    #[test]
    fn finish_keeps_lines_separated_by_a_lone_cr_in_one_event() {
        // No blank line between them, so both data lines belong to one frame.
        let mut parser = SseParser::new();
        assert!(feed_ok(&mut parser, b"data: one\rdata: two").is_empty());
        let events = parser.finish();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "one\ntwo");
    }

    #[test]
    fn finish_on_a_fresh_parser_returns_nothing() {
        assert!(SseParser::new().finish().is_empty());
    }

    #[test]
    fn finish_treats_a_final_cr_as_a_line_terminator() {
        let mut parser = SseParser::new();
        assert!(feed_ok(&mut parser, b"data: last\r").is_empty());
        let events = parser.finish();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "last");
    }

    #[test]
    fn a_trailing_empty_data_line_keeps_its_newline() {
        // The spec joins each value with `\n` and strips only the final one.
        let events = parse_all(&[b"data: one\ndata:\n\n"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "one\n");
    }

    #[test]
    fn the_buffer_limit_is_inclusive() {
        let mut parser = SseParser::new();
        assert!(parser.feed(&vec![b'a'; MAX_BUFFER_BYTES]).is_ok());
        let result = parser.feed(b"a");
        assert_eq!(
            result,
            Err(SseError::BufferLimit {
                limit: MAX_BUFFER_BYTES
            })
        );
    }

    #[test]
    fn a_line_that_never_ends_is_refused() {
        let mut parser = SseParser::new();
        let result = parser.feed(&vec![b'a'; MAX_BUFFER_BYTES + 1]);
        assert_eq!(
            result,
            Err(SseError::BufferLimit {
                limit: MAX_BUFFER_BYTES
            })
        );
        // The parser recovers for the next stream.
        assert_eq!(feed_ok(&mut parser, b"data: ok\n\n").len(), 1);
    }

    #[test]
    fn a_split_multibyte_character_survives() {
        let events = parse_all(&[b"data: \xe2\x82", b"\xac\n\n"]);
        assert_eq!(events[0].data, "€");
    }

    #[test]
    fn records_the_id_sent_with_a_frame() {
        let events = parse_all(&[b"id: 42\ndata: one\n\n"]);
        assert_eq!(events[0].id.as_deref(), Some("42"));
    }
}
