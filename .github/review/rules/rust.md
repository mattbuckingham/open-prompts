---
applies_to: "**/*.rs, **/Cargo.toml"
---

- Errors: library modules return typed errors (`thiserror`); `anyhow` only at the binary edge. No `unwrap`/`expect` outside tests unless the invariant is explained in a comment.
- No `unsafe`.
- Prefer plain structs, enums and functions over generic abstractions and macros.
- Async: never block inside an async task (no `std::thread::sleep`, blocking file or SQLite calls without `spawn_blocking`).
- Secrets: types holding API keys must not derive or implement a `Debug`/`Display` that prints the key.
- Tests use a mock HTTP server, never a real provider endpoint.
