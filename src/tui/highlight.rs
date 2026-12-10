//! Lazily loaded syntect support for fenced code blocks.
//!
//! Highlighting data loads off the startup path; until it is ready, code
//! blocks render unhighlighted.
