//! SQLite storage: opening, migrations and transactions.
//!
//! Only the UI loop (or the CLI) calls into this module. It must not perform
//! HTTP or render anything.

pub mod chats;
pub mod exchanges;
pub mod export;
pub mod messages;
pub mod schema;
