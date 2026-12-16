#!/usr/bin/env bash
# Checks the AI review gate wiring. Run by .github/workflows/ci.yml.
set -euo pipefail

workflow=.github/workflows/ai-review.yml
expected=b998b3a7e1b945db4eb459907cca43f9d2c2563e

count=$(grep -cE '^[[:space:]]*uses: mattbuckingham/ai-review/\.github/workflows/reusable-ai-review\.yml@' "$workflow" || true)
if [ "$count" -ne 1 ]; then
  echo "::error::AI review workflow must contain exactly one reusable-ai-review.yml reference (found $count)."
  exit 1
fi
sha=$(grep -E '^[[:space:]]*uses: mattbuckingham/ai-review/\.github/workflows/reusable-ai-review\.yml@[0-9a-f]{40}$' "$workflow" | sed -E 's/.*@//' | head -1)
if [ -z "$sha" ]; then
  echo "::error::AI review workflow is not pinned to a full 40-character commit SHA."
  exit 1
fi
if [ "$sha" != "$expected" ]; then
  echo "::error::AI review pin is $sha; expected $expected. Update this script deliberately when bumping ai-review."
  exit 1
fi
if ! grep -qE 'uses: actions/checkout@[0-9a-f]{40}([[:space:]]|$)' .github/workflows/ci.yml; then
  echo "::error::ci.yml must pin actions/checkout to a full SHA."
  exit 1
fi
if ! grep -q "github.event.pull_request.head.repo.full_name == github.repository" "$workflow"; then
  echo "::error::AI review workflow is missing the fork guard."
  exit 1
fi
if ! grep -q "fail-on-blocker: 'true'" "$workflow"; then
  echo "::error::AI review workflow does not set fail-on-blocker: 'true'."
  exit 1
fi
if ! awk '
  /^on:[[:space:]]*$/ { in_on=1; next }
  in_on && /^  pull_request:[[:space:]]*$/ { in_pr=1; next }
  in_on && /^  [a-zA-Z_]+:/ { in_pr=0; next }
  in_pr && /^[[:space:]]+branches:[[:space:]]*\[/ {
    line=$0
    sub(/^[^[]*\[/, "", line); sub(/\].*$/, "", line)
    n=split(line, a, ",")
    if (n == 1) {
      gsub(/[[:space:]"\047]/, "", a[1])
      if (a[1] == "main") found=1
    }
    next
  }
  in_on && /^[^[:space:]]/ { exit }
  END { exit(found ? 0 : 1) }
' "$workflow"; then
  echo "::error::AI review workflow must run only for pull requests targeting main."
  exit 1
fi
# Draft pushes may be skipped, but a PR must still be reviewed when it opens
# and when it is marked ready, and the skip must apply only to drafts.
if ! grep -qE '^[[:space:]]+types:[[:space:]]*\[.*opened.*ready_for_review.*\]' "$workflow" \
  || ! grep -qE '^[[:space:]]+types:[[:space:]]*\[.*synchronize.*\]' "$workflow"; then
  echo "::error::AI review workflow must run on opened, synchronize and ready_for_review."
  exit 1
fi
if grep -q "synchronize" <(sed -n '/^    if:/,/^    permissions:/p' "$workflow") \
  && ! grep -q "github.event.action == 'synchronize' && github.event.pull_request.draft" "$workflow"; then
  echo "::error::AI review may skip synchronize events only for draft PRs."
  exit 1
fi
if grep -qE '^[[:space:]]+branches-ignore:' "$workflow"; then
  echo "::error::AI review workflow must not set branches-ignore."
  exit 1
fi
# The path guard must run on every PR. This awk exits 0 when it finds a
# branches: filter under pull_request, so the `if` below then fails the check.
if awk '
  /^on:[[:space:]]*$/ { in_on=1; next }
  in_on && /^  pull_request:[[:space:]]*$/ { in_pr=1; next }
  in_on && /^  [a-zA-Z_]+:/ { in_pr=0; next }
  in_pr && /^[[:space:]]+branches:/ { found=1; exit }
  in_on && /^[^[:space:]]/ { exit }
  END { exit(found ? 0 : 1) }
' .github/workflows/ci.yml; then
  echo "::error::ci.yml must run on every PR (remove the branches filter)."
  exit 1
fi
# The path guard and these checks are steps in ci.yml. They must still be there,
# run the guard script from the base branch, and not be skipped for drafts or
# docs-only PRs (only the Rust steps may be).
for needle in \
  'git show "$BASE_SHA:.github/scripts/path-guard.sh"' \
  'bash /tmp/path-guard.sh' \
  'bash .github/scripts/check-workflows.sh' \
  'bash .github/scripts/test-path-guard.sh' \
  'uses: actions/labeler@'; do
  if ! grep -qF "$needle" .github/workflows/ci.yml; then
    echo "::error::ci.yml is missing the PR check step: $needle"
    exit 1
  fi
done
if grep -qE '^[[:space:]]+paths(-ignore)?:' <(sed -n '/^  pull_request:/,/^  [a-z_]*:$/p' .github/workflows/ci.yml | sed '$d'); then
  echo "::error::ci.yml must not filter pull_request events by path; the PR checks run on every PR."
  exit 1
fi

echo "Workflow checks passed: pin $sha, fork guard, fail-on-blocker, AI review main-only and on open/ready, path guard universal."
