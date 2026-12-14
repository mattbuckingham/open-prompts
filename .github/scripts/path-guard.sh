#!/usr/bin/env bash
# Path guard: fails a PR if it changes paths its branch's role doesn't own.
#   docs/*   Claude (docs agent): specs, docs, markdown, review standards, PR template
#   agent/*  coding agents: code, plus docs/TASKS.md to record the task
#   human/*  you: anything
# Needs BASE_SHA, HEAD_SHA and HEAD_REF in the environment.
set -euo pipefail

# rust-toolchain.toml is deliberately not listed: the branch-prefix table under
# "How to work" in AGENTS.md gives agent/ branches that path. What protects it
# instead: a change still needs CODEOWNERS (@mattbuckingham) review and is
# labelled risk: high by labeler.yml.
human_only() {
  case "$1" in
    .github/workflows/*|.github/scripts/*|.github/CODEOWNERS|.github/labeler.yml|opencode.json|opencode.jsonc|deny.toml|.cargo/*) return 0 ;;
    *) return 1 ;;
  esac
}

docs_path() {
  case "$1" in
    specs/*|docs/*|*.md|.github/review/*) return 0 ;;
    *) return 1 ;;
  esac
}

# A coding agent's task PR ticks the task and adds its Done log line here.
# No other doc or markdown file is open to agent/ branches.
agent_task_file() {
  [ "$1" = "docs/TASKS.md" ]
}

case "$HEAD_REF" in
  docs/*)  role=docs ;;
  agent/*) role=agent ;;
  human/*) role=human ;;
  *)
    echo "::error::Branch '$HEAD_REF' must start with docs/, agent/ or human/."
    exit 1
    ;;
esac

echo "Branch role: $role"
failed=0
while IFS= read -r f; do
  [ -z "$f" ] && continue
  case "$role" in
    docs)
      if human_only "$f" || ! docs_path "$f"; then
        echo "::error file=$f::docs/ branches may only change specs, docs, markdown and review standards."
        failed=1
      fi
      ;;
    agent)
      if human_only "$f" || [[ "$f" == .github/* ]]; then
        echo "::error file=$f::agent/ branches may not change .github/ config or another human-only path."
        failed=1
      elif docs_path "$f" && ! agent_task_file "$f"; then
        echo "::error file=$f::agent/ branches may only change docs/TASKS.md, not other specs, docs or markdown."
        failed=1
      fi
      ;;
    human) ;;
  esac
# --no-renames lists a moved file as a delete plus an add, so moving a protected
# file (for example a spec) out of its folder is still caught.
done < <(git diff --no-renames --name-only "$BASE_SHA"..."$HEAD_SHA")

if [ "$failed" -ne 0 ]; then
  exit 1
fi
echo "Path guard passed."
