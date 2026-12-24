#!/usr/bin/env bash
# Scope fence for PRs (AGENTS.md rule 2; docs/06-loop-engineering.md §3; TP-CI-14..16; issue #21).
#
# A PR may change only the paths its linked issue lists under "## Allowed paths", plus tests,
# fixtures and docs/04-test-plan.md, and the docs sidebar when it lists a doc the fence allows. Anything else fails, listing the files. With no linked issue,
# or one with no Allowed paths, it fails closed. The owner can let a PR through anyway with the
# `scope: wide` label and a reason under "## Scope change" in the PR description.
#
# The allowed paths come from the issue on GitHub, never from the PR body, so a PR can't widen
# its own fence. CI fetches the PR and its issues live (so a re-run sees a new label), checks that
# each issue is an issue written by the owner or a collaborator, and runs the BASE commit's copy
# of this script.
#
# Usage:
#   scope_fence.sh linked         prints the issue numbers $PR_BODY links, one per line
#   scope_fence.sh check <base>   judges the diff base...HEAD
# Environment for `check`:
#   ISSUE_BODIES   the linked issues' bodies, one after another (empty: no linked issue)
#   PR_BODY        the PR description (only its "Scope change" section is read)
#   PR_LABELS      the PR's labels, one per line
#   PR_AUTHOR      the PR author's login
set -euo pipefail

OVERRIDE_LABEL="scope: wide"
SIDEBAR="apps/docs/.vitepress/config.mts"

# The issue numbers a PR body links with a closing keyword or "Issue:"/"Refs", one per line.
# A Dependabot PR's description is upstream changelogs, which quote other projects' issue
# numbers ("Fixes #12"), so it never links one of ours (TP-CI-16).
linked() {
  if [ "${PR_AUTHOR:-}" = "dependabot[bot]" ]; then return 0; fi
  printf '%s\n' "${PR_BODY:-}" | awk '
    {
      line = tolower($0)
      while (match(line, /(^|[^a-z])(close[sd]?|fix(e[sd])?|resolve[sd]?|issue|refs?)[ \t]*:?[ \t]*#[0-9]+/)) {
        found = substr(line, RSTART, RLENGTH)
        sub(/.*#/, "", found)
        print found
        line = substr(line, RSTART + RLENGTH)
      }
    }' | sort -un
}

# Tests and fixtures may change under any fence (AGENTS.md rule 2), and so may the test plan.
always_allowed() {
  case "$1" in
    */tests/*|tests/*|*_test.rs|*.test.ts|*.test.tsx|*.spec.ts|*.spec.tsx|*Tests.swift|*/Tests/*) return 0 ;;
    */fixtures/*|*/Fixtures/*|*/cassettes/*) return 0 ;;
    evals/scenarios/*|evals/safety/*) return 0 ;;
    docs/04-test-plan.md) return 0 ;;
    *) return 1 ;;
  esac
}

# What Dependabot changes: manifests, lockfiles, and pinned actions in workflows.
dependency_file() {
  case "$1" in
    Cargo.lock|Cargo.toml|*/Cargo.toml|pnpm-lock.yaml|package.json|*/package.json) return 0 ;;
    */Package.resolved|.github/workflows/*.yml) return 0 ;;
    *) return 1 ;;
  esac
}

# The paths listed under "## Allowed paths" in the issue bodies on stdin: each `code span`, or a
# bare word that looks like a path. Prose like "spike branch" is ignored.
allowed_paths() {
  local line rest word span='`([^`]+)`'
  awk '
    /^##[[:space:]]+Allowed paths/ { on = 1; next }
    /^##[[:space:]]/ { on = 0 }
    on { print }
  ' | sed -e 's/<!--.*-->//g' | while IFS= read -r line; do
    if [[ "$line" == *'`'* ]]; then
      rest="$line"
      while [[ "$rest" =~ $span ]]; do
        printf '%s\n' "${BASH_REMATCH[1]}"
        rest="${rest#*"${BASH_REMATCH[0]}"}"
      done
    else
      word="$(sed -E 's/^[[:space:]]*[-*][[:space:]]+//; s/[[:space:]]+$//' <<<"$line")"
      if [[ -n "$word" && "$word" != *" "* && "$word" == */* ]]; then printf '%s\n' "$word"; fi
    fi
  done
}

# Whether `path` is inside one allowed `pattern`: `dir/**` and `dir/` cover everything below dir,
# `*` matches within the pattern's text, and anything else must match exactly.
inside() {
  local path="$1" pattern="$2"
  pattern="${pattern#./}"
  case "$pattern" in
    */\*\*) [[ "$path" == "${pattern%\*\*}"* ]] ;;
    */) [[ "$path" == "$pattern"* ]] ;;
    *\**) # shellcheck disable=SC2053 # the pattern is a glob on purpose
          [[ "$path" == $pattern ]] ;;
    *) [[ "$path" == "$pattern" ]] ;;
  esac
}

# The "## Scope change" section of the PR body, without comments or space.
scope_change_reason() {
  printf '%s\n' "${PR_BODY:-}" | awk '
    /^##[[:space:]]+Scope change/ { on = 1; next }
    /^##[[:space:]]/ && on { exit }
    on { print }
  ' | sed -e 's/<!--.*-->//g' | tr -d '[:space:]'
}

overridden() {
  grep -qxF "$OVERRIDE_LABEL" <<<"${PR_LABELS:-}" || return 1
  local reason
  reason="$(scope_change_reason)"
  [ -n "$reason" ] && [ "$(tr '[:upper:]' '[:lower:]' <<<"$reason")" != "none" ]
}

check() {
  local base="${1:?usage: scope_fence.sh check <base-ref>}"
  if ! git rev-parse --verify --quiet "$base^{commit}" >/dev/null; then
    echo "scope-fence: base ref '$base' not found. Check out full history (fetch-depth: 0)." >&2
    exit 2
  fi
  local files
  files="$(git diff --no-renames --name-only "$base"...HEAD)"

  if [ "${PR_AUTHOR:-}" = "dependabot[bot]" ]; then
    local other=()
    while IFS= read -r f; do
      if [ -n "$f" ] && ! dependency_file "$f"; then other+=("$f"); fi
    done <<<"$files"
    if [ "${#other[@]}" -eq 0 ]; then
      echo "scope-fence: a Dependabot PR that changes only manifests, lockfiles and pinned actions."
      exit 0
    fi
    echo "scope-fence: a Dependabot PR that changes more than dependencies; judging it like any PR."
  fi

  local patterns
  patterns="$(printf '%s\n' "${ISSUE_BODIES:-}" | allowed_paths)"
  if [ -z "$patterns" ]; then
    if overridden; then
      echo "scope-fence: no linked issue with Allowed paths, let through by the \"$OVERRIDE_LABEL\" label (owner's call)."
      exit 0
    fi
    echo "scope-fence: no linked issue with an \"Allowed paths\" section, so there's no fence to check against."
    echo "Link the issue in the PR description (\"Closes #12\"), or the owner adds the \"$OVERRIDE_LABEL\" label"
    echo "and the PR explains why under \"## Scope change\"."
    exit 1
  fi

  local outside=() f p ok sidebar=0 allowed_doc=0
  while IFS= read -r f; do
    if [ -z "$f" ] || always_allowed "$f"; then continue; fi
    # The docs sidebar is judged after the loop: it's allowed when it lists a doc the fence allows.
    if [ "$f" = "$SIDEBAR" ]; then sidebar=1; continue; fi
    ok=0
    while IFS= read -r p; do
      if [ -n "$p" ] && inside "$f" "$p"; then ok=1; break; fi
    done <<<"$patterns"
    if [ "$ok" = 0 ]; then outside+=("$f"); fi
    if [ "$ok" = 1 ] && [[ "$f" == docs/*.md ]]; then allowed_doc=1; fi
  done <<<"$files"
  # TP-CI-15: the sidebar test (TP-DOCS-01) needs every doc listed, so a PR allowed to add or
  # rename a doc may list it. On its own, the sidebar is outside the fence like any file.
  if [ "$sidebar" = 1 ] && [ "$allowed_doc" = 0 ]; then outside+=("$SIDEBAR"); fi

  if [ "${#outside[@]}" -eq 0 ]; then
    echo "scope-fence: every change is inside the issue's Allowed paths, or is a test or fixture."
    exit 0
  fi
  if overridden; then
    echo "scope-fence: changes outside the Allowed paths, let through by the \"$OVERRIDE_LABEL\" label (owner's call):"
    printf '  - %s\n' "${outside[@]}"
    exit 0
  fi
  echo "scope-fence: these changes are outside the linked issue's Allowed paths:"
  printf '  - %s\n' "${outside[@]}"
  echo "Allowed:"
  printf '%s\n' "$patterns" | sed 's/^/  - /'
  echo "Move them to their own PR, or the owner adds the \"$OVERRIDE_LABEL\" label and the PR explains why"
  echo "under \"## Scope change\"."
  exit 1
}

case "${1:-}" in
  linked) linked ;;
  check) shift; check "$@" ;;
  *) echo "usage: scope_fence.sh linked | check <base-ref>" >&2; exit 2 ;;
esac
