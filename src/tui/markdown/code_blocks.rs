//! Extracts code blocks from stored Markdown for copying.
//! Finds both fenced and indented blocks; the body is the raw text without
//! fences.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeBlock {
    pub(crate) language: String,
    pub(crate) text: String,
}

impl CodeBlock {
    /// The language token, or `text` when the fence names none.
    pub(crate) fn language_label(&self) -> &str {
        if self.language.is_empty() {
            "text"
        } else {
            &self.language
        }
    }

    /// The first non-blank line, trimmed, for the pick list.
    pub(crate) fn first_line(&self) -> &str {
        self.text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("")
    }
}

pub(crate) fn code_blocks(markdown: &str) -> Vec<CodeBlock> {
    let mut blocks = Vec::new();
    let mut current: Option<CodeBlock> = None;
    for event in Parser::new_ext(markdown, Options::empty()) {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                current = Some(CodeBlock {
                    language,
                    text: String::new(),
                });
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(mut block) = current.take() {
                    if let Some(stripped) = block.text.strip_suffix('\n') {
                        let stripped = stripped.strip_suffix('\r').unwrap_or(stripped);
                        block.text = stripped.to_string();
                    }
                    blocks.push(block);
                }
            }
            Event::Text(text) => {
                if let Some(block) = &mut current {
                    block.text.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(block) = &mut current {
                    block.text.push('\n');
                }
            }
            _ => {}
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_fenced_blocks_without_fences() {
        let blocks = code_blocks("before\n\n```rust\nfn main() {}\n```\n\nafter");
        assert_eq!(
            blocks,
            vec![CodeBlock {
                language: "rust".to_string(),
                text: "fn main() {}".to_string(),
            }]
        );
    }

    #[test]
    fn extracts_several_blocks_with_their_languages() {
        let blocks = code_blocks("```\nplain\n```\n\n```sh\nls -la\n```");
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].language, "");
        assert_eq!(blocks[0].language_label(), "text");
        assert_eq!(blocks[0].text, "plain");
        assert_eq!(blocks[1].language, "sh");
        assert_eq!(blocks[1].text, "ls -la");
    }

    #[test]
    fn extracts_indented_blocks_too() {
        let blocks = code_blocks("Example:\n\n    let x = 1;\n    let y = 2;");
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].language, "");
        assert_eq!(blocks[0].text, "let x = 1;\nlet y = 2;");
    }

    #[test]
    fn text_without_blocks_returns_none() {
        assert!(code_blocks("just prose and `inline` code").is_empty());
    }

    #[test]
    fn the_pick_list_uses_the_first_non_blank_line() {
        let block = CodeBlock {
            language: "rust".to_string(),
            text: "\n\n  fn main() {\n    work();\n  }".to_string(),
        };
        assert_eq!(block.first_line(), "fn main() {");
    }
}
