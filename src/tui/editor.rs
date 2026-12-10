//! Suspends the terminal, runs `$VISUAL`/`$EDITOR`, then restores it.
//!
//! Blocking is intentional; the UI is suspended while the editor runs.
