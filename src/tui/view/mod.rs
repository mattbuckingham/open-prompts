//! Pure rendering from `App` state.
//!
//! Views only read state; all mutations happen in `App::update`.

pub(crate) mod attachments;
pub(crate) mod conversation;
pub(crate) mod footer;
pub(crate) mod header;
pub(crate) mod prompt;
pub(crate) mod sidebar;
