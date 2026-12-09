## What and why

<!-- One task per PR. What changed, and why. Name the task (T…) and spec features (F…) it covers. -->

**Task:** T…
**Spec:** `docs/PRODUCT_SPEC.md` features covered: F…

## Evidence

<!-- Commands run and their output. -->

```
cargo fmt --all --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo test --all-features --locked
```

## Checklist

- [ ] A test was written or updated first, and fails without this change
- [ ] Behaviour matches the spec, and spec gaps are reported, not worked around (agent/ PRs)
- [ ] The branch prefix matches the work: `docs/` for docs, `agent/` for code, `human/` for config
- [ ] No new crate, or it's listed here with a reason and a link, and I've confirmed it exists on crates.io
- [ ] Nothing is sent to a provider that the request preview doesn't show
- [ ] No API key appears in logs, errors, test output or stored data

## High-risk sign-off (required when labelled `risk: high`)

- [ ] I have reviewed every line of this diff myself, against the spec and AGENTS.md
