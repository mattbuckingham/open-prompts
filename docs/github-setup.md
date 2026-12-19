# GitHub setup

One-off settings for the review process. Most can't be stored as files, so tick them off here.

## How the review process works

All checks except AI review run as steps of one job, **CI / Checks** (`.github/workflows/ci.yml`). GitHub bills each job in whole minutes, so separate seconds-long workflows each cost a full minute per push. Each step runs even if an earlier one failed.

| Check | Runs on | What it does |
|---|---|---|
| **Path guard** step | every PR | Branch must start with `docs/` (Claude: docs and markdown), `agent/` (OpenCode: code only) or `human/` (you: anything). |
| **Workflow checks** step | every PR | Makes sure the AI review pin, fork guard, `fail-on-blocker` and the path guard steps haven't been weakened. |
| **Risk tier labels** step | every PR | Labels the PR `risk: high`, `medium` or `low` from its paths (`.github/labeler.yml`). |
| **Rust** steps | ready PRs that change more than docs, and pushes to `main` that change more than docs | `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --locked`. Skipped on drafts (they run when the PR is marked ready) and until `Cargo.toml` exists. |
| **AI Review** | PRs targeting `main` | [mattbuckingham/ai-review](https://github.com/mattbuckingham/ai-review), pinned by SHA, applies `.github/review/standards.md`. Drafts use DeepSeek, ready PRs use Claude. Fails on blockers. Its own job, because a reusable workflow can't be a step. |

## Secrets (Settings > Secrets and variables > Actions)

- [ ] `DEEPSEEK_API_KEY`: used for draft PRs.
- [ ] `ANTHROPIC_API_KEY`: used for ready-for-review PRs.

## Actions access

- [ ] **mattbuckingham/ai-review must be public.** A public repo can't call a reusable workflow that lives in a private repo, so AI Review fails until ai-review is public too. Check it for keys and personal details first.
- [ ] Settings > Actions > General > **Fork pull request workflows from outside collaborators**: require approval for all outside collaborators, so a stranger's PR can't run workflows until you've read it.

Fork PRs never get the API keys: both workflows use `pull_request` (not `pull_request_target`), and AI Review skips forks. Their Path guard and Risk tier labels steps fail (wrong branch prefix, read-only token). CONTRIBUTING.md says outside PRs are not accepted, so close them unreviewed.

## Labels

- [ ] `risk: high`, `risk: medium` and `risk: low`. The labeler workflow creates them on its first run.

## Rulesets on `main`

Rulesets are free now that the repo is public. Use two so that bypassing review never bypasses the checks:

- [ ] **`main: checks`** (no bypass list): require a PR; require the status checks **Checks** and **AI Review** (they appear in the picker after running once); block force pushes and deletions.
- [ ] **`main: reviews`** (bypass: repository admin): require 1 approval and review from code owners. The bypass lets you self-merge.

## Security

- [ ] Secret scanning and push protection on.
- [ ] Private vulnerability reporting on (SECURITY.md points reporters to it).
- [ ] Dependabot alerts on.

## Your commit email

- [ ] At github.com/settings/emails, tick **Keep my email addresses private** and **Block command line pushes that expose my email**, and commit with your `@users.noreply.github.com` address (`git config --global user.email`).

## Working copies

- [ ] Run OpenCode in `~/Projects/open-prompts` on `agent/<task>` branches.
- [ ] If Claude edits docs on your machine, give it a separate worktree on a `docs/` branch so it never sees the code checkout:
  ```
  git -C ~/Projects/open-prompts worktree add ../open-prompts-docs -b docs/working
  ```
