# Contributing

Thanks for your interest. open-prompts is built mostly by AI coding agents working through the
tasks in [`docs/TASKS.md`](docs/TASKS.md), under rules in [`AGENTS.md`](AGENTS.md), with one
maintainer reviewing. Small, focused contributions fit best.

## Before you start

- **Bugs:** open an issue with steps to reproduce, your OS and terminal, and the output of
  `open-prompts --version`. Never paste a real API key; the app masks keys, so copy what it shows.
- **Features:** open an issue first. The scope is deliberately narrow (see "Out of scope" in
  `AGENTS.md`), so check before you build.
- **Security problems:** see [`SECURITY.md`](SECURITY.md), not the issue tracker.

## Pull requests

1. Read [`docs/PRODUCT_SPEC.md`](docs/PRODUCT_SPEC.md) and the parts of
   [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) your change touches.
2. Follow the readability rules and hard rules in `AGENTS.md`: plain Rust, no `unsafe`, no new
   dependencies without asking, and never a real network call in tests.
3. Run the same checks as CI:
   ```
   cargo fmt --all --check
   cargo clippy --all-targets --all-features --locked -- -D warnings
   cargo test --all-features --locked
   ```
4. Open the PR against `main` and fill in the template.

### What to expect from CI on a fork

Some checks are built for the maintainer's own branches and will fail or be skipped on a PR
from a fork. That's expected, and it won't count against your PR:

- **Path guard** expects a `docs/`, `agent/` or `human/` branch name. Any name is fine on a fork.
- **Risk tier labels** can't write labels with a fork's read-only token.
- **AI Review** is skipped, because forks don't get the repository's API keys.

`cargo fmt`, `clippy` and the tests are the checks that matter. The maintainer will review the
change and land it.

## License

Unless you explicitly state otherwise, any contribution you intentionally submit for inclusion
in this project, as defined in the Apache-2.0 license, is dual licensed under MIT OR Apache-2.0
as described in the [README](README.md#license), without any additional terms or conditions.
