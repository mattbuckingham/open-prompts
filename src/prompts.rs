//! System prompt files: creation, on-demand reads and file info.
//!
//! Prompt contents are never cached; `engine::assemble_request` reads the file
//! on every send.
