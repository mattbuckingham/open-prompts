//! Message queries: positions, truncation, renumbering and in-place edits.
//!
//! Positions stay contiguous within a chat. This module must not call a
//! provider or build requests.
