//! The wire request: masked views, attachment placeholder expansion and curl export.
//!
//! This module describes and transforms a request. It must not perform HTTP;
//! `engine::send` does that.
