//! Copies text through OSC 52 so no clipboard daemon is required.
//!
//! This module never shells out to a platform clipboard tool.

use std::io::{self, Write};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

/// Put `text` on the terminal's clipboard.
pub(crate) fn copy(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout();
    stdout.write_all(osc52(text).as_bytes())?;
    stdout.flush()
}

/// The OSC 52 sequence that selects the clipboard and carries `text`.
///
/// The payload is standard base64 with no line breaks. BEL ends the sequence,
/// which terminals accept more widely than ST.
fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", STANDARD.encode(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sequence_carries_base64_between_the_osc_markers() {
        assert_eq!(osc52("hi"), "\x1b]52;c;aGk=\x07");
    }

    #[test]
    fn long_text_has_no_line_breaks() {
        let text = "x".repeat(200);
        let encoded = STANDARD.encode(&text);
        let sequence = osc52(&text);
        assert!(sequence.contains(&encoded), "encoded payload missing");
        assert!(!encoded.contains('\n'));
    }
}
