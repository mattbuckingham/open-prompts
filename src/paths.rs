//! Config, data and state directories (XDG on Unix, known folders on Windows).
//!
//! This module resolves and creates paths. It must not read configuration
//! values or decide which files the app uses; `config.rs` and `storage/` do that.
