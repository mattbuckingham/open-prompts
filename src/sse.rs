//! A line-based Server-Sent Events parser.
//!
//! The parser only splits frames into `event:` and `data:` fields. It must not
//! interpret provider-specific JSON; the provider accumulators do that.
