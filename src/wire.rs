//! The wire request: masked views, attachment placeholder expansion and curl export.
//!
//! This module describes and transforms a request. It must not perform HTTP;
//! `engine::send` does that. It is also never the source of truth for a body
//! that is sent: only `engine::assemble_request` produces one, so later code
//! cannot build a hidden request here.
