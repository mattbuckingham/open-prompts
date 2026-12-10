//! Per-chat streaming tasks and their registry.
//!
//! Generation tasks report results as events. This module must not touch
//! SQLite; the UI loop persists finished generations.
