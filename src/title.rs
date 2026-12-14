//! Chat titles from the first line of a prompt.
//!
//! The TUI and `ask` share this so a saved chat is titled the same way either
//! way it was created.

/// A title from the prompt's first non-empty line, at most `limit` characters.
///
/// With `cut_at_word`, a title that is too long is cut after its last space
/// that fits, so it does not end mid-word. "…" marks a shortened title.
pub fn from_prompt(prompt: &str, limit: usize, cut_at_word: bool) -> String {
    let first = prompt
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("ask")
        .trim();
    if first.chars().count() <= limit {
        return first.to_string();
    }

    let mut title: String = first.chars().take(limit).collect();
    if cut_at_word && let Some(space) = title.rfind(' ') {
        title.truncate(space);
    }
    title.push('…');
    title
}

#[cfg(test)]
mod tests {
    use super::from_prompt;

    #[test]
    fn a_title_uses_the_first_non_empty_line() {
        assert_eq!(
            from_prompt("\n  hello world  \nsecond", 60, false),
            "hello world"
        );
        assert_eq!(from_prompt("", 60, false), "ask");
    }

    #[test]
    fn a_short_title_is_kept_as_it_is() {
        assert_eq!(from_prompt("hello", 48, true), "hello");
    }

    #[test]
    fn a_long_title_is_cut_at_a_word_and_marked() {
        let prompt = "The quick brown fox jumps over the lazy dog";
        assert_eq!(from_prompt(prompt, 20, true), "The quick brown fox…");
    }

    #[test]
    fn a_long_word_is_cut_at_the_limit() {
        let prompt = "abcdefghijklmnopqrstuvwxyz";
        assert_eq!(from_prompt(prompt, 10, true), "abcdefghij…");
    }

    #[test]
    fn the_limit_can_be_exact() {
        assert_eq!(from_prompt("abcdefghij", 10, true), "abcdefghij");
        assert_eq!(from_prompt("abcdefghijk", 10, true), "abcdefghij…");
    }
}
