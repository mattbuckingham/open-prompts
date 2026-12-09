# GitHub setup

One-off settings for the review process. Most can't be stored as files, so tick them off here.

## How the review process works

| Check | Runs on | What it does |
|---|---|---|
| **CI** (`Rust (fmt, clippy, test)`) | every PR and push to `main` | `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --locked`. Skips until `Cargo.toml` exists. |
| **AI Review** | PRs targeting `main` | [mattbuckingham/ai-review](https://github.com/mattbuckingham/ai-review), pinned by SHA, applies `.github/review/standards.md`. Drafts use DeepSeek, ready PRs use Claude. Fails on blockers. |
| **Path guard** | every PR | Branch must start with `docs/` (Claude: docs and markdown), `agent/` (OpenCode: code only) or `human/` (you: anything). |
| **Risk tier labels** | every PR | Labels the PR `risk: high`, `medium` or `low` from its paths (`.github/labeler.yml`). |
| **Workflow checks** | every PR | Makes sure the AI review pin, fork guard, `fail-on-blocker` and path guard haven't been weakened. |

## Secrets (Settings > Secrets and variables > Actions)

- [ ] `DEEPSEEK_API_KEY`: used for draft PRs.
- [ ] `ANTHROPIC_API_KEY`: used for ready-for-review PRs.

## Actions access

- [ ] In **mattbuckingham/ai-review**: Settings > Actions > General > Access, allow access from repositories owned by you (already done if menstrual-cycle-tracker's review runs).

## Labels

- [ ] `risk: high`, `risk: medium` and `risk: low`. The labeler workflow creates them on its first run.

## Rulesets on `main`

GitHub Free doesn't offer rulesets or branch protection for private repositories. Until the repo is public or on GitHub Pro, the checks are advisory: don't merge a PR with a red check, and don't push straight to `main`.

When available, use two rulesets so that bypassing review never bypasses the checks:

- [ ] **`main: checks`** (no bypass list): require a PR; require the status checks **Rust (fmt, clippy, test)**, **AI Review**, **Path guard**, **Risk tier labels** and **Workflow checks** (they appear in the picker after running once); block force pushes and deletions.
- [ ] **`main: reviews`** (bypass: repository admin): require 1 approval and review from code owners. The bypass lets you self-merge.

## Security

- [ ] Secret scanning and push protection on (needs public repo or GitHub Pro for private repos).
- [ ] Dependabot alerts on.

## Working copies

- [ ] Run OpenCode in `~/Projects/open-prompts` on `agent/<task>` branches.
- [ ] If Claude edits docs on your machine, give it a separate worktree on a `docs/` branch so it never sees the code checkout:
  ```
  git -C ~/Projects/open-prompts worktree add ../open-prompts-docs -b docs/working
  ```
