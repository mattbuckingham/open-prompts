#!/usr/bin/env bash
# Tests path-guard.sh: which branch roles may change which paths.
# Run by .github/workflows/workflow-checks.yml and by hand.
#
# The guard reads BASE_SHA, HEAD_SHA and HEAD_REF and diffs a git repo, so the
# test builds a throwaway repo and runs the real script against it.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

git -C "$work" init -q
git -C "$work" config user.email path-guard-test@example.com
git -C "$work" config user.name path-guard-test
git -C "$work" config commit.gpgsign false
cp "$here/path-guard.sh" "$work/path-guard.sh"
git -C "$work" add -A
git -C "$work" commit -qm "base"
base=$(git -C "$work" rev-parse HEAD)

failures=0

# check NAME EXPECTED_EXIT BRANCH PATH
# EXPECTED_EXIT: 0 = the guard allows the change, 1 = the guard rejects it.
check() {
  local name=$1
  local want=$2
  local branch=$3
  local path=$4
  local got=0

  git -C "$work" checkout -q -B "$branch" "$base"
  mkdir -p "$work/$(dirname "$path")"
  echo "probe" >> "$work/$path"
  git -C "$work" add -A
  git -C "$work" commit -qm "$name"

  local head
  head=$(git -C "$work" rev-parse HEAD)
  ( cd "$work" \
    && BASE_SHA=$base HEAD_SHA=$head HEAD_REF=$branch bash ./path-guard.sh >/dev/null 2>&1 ) \
    || got=1

  if [ "$got" -ne "$want" ]; then
    echo "FAIL $name: guard exited $got, expected $want"
    failures=$((failures + 1))
  else
    echo "ok   $name"
  fi
}

# T1 has to create rust-toolchain.toml on an agent/ branch (AGENTS.md, "How to work").
check "agent may add rust-toolchain.toml"      0 agent/probe  rust-toolchain.toml
# The file is neither under docs/ nor *.md, so a docs/ branch has no claim on it.
check "docs may not add rust-toolchain.toml"   1 docs/probe   rust-toolchain.toml
check "agent may add code"                     0 agent/code   src/main.rs
# human_only() paths stay closed to agent/ as well: the allow-list is checked
# from both sides, not just for the path this PR opens up.
check "agent may not change opencode.json"     1 agent/config opencode.json
# A .github/ path that is neither human_only() nor *.md, so only the .github/*
# clause in the agent branch rejects it.
check "agent may not touch .github/"           1 agent/github .github/dependabot.yml
# The task PR records itself; that one file is the only doc open to agent/.
check "agent may update docs/TASKS.md"         0 agent/tasks docs/TASKS.md
check "agent may not update another doc"       1 agent/spec  docs/PRODUCT_SPEC.md
check "agent may not touch markdown"           1 agent/md     AGENTS.md
check "docs may edit docs"                     0 docs/docs    docs/TASKS.md
check "human may change anything"              0 human/any    rust-toolchain.toml
check "unknown branch prefix is rejected"      1 feature/x    src/main.rs

if [ "$failures" -ne 0 ]; then
  echo "$failures path guard test(s) failed"
  exit 1
fi
echo "Path guard tests passed."
