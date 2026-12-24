#!/usr/bin/env bash
# Tests for the CI scripts (TP-CI-01..08, docs/04-test-plan.md). Each case builds a throwaway git
# repo, makes a "PR" commit and checks the script's verdict. Run: scripts/ci/tests/run.sh
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
ci="$(cd "$here/.." && pwd)"
repo_root="$(cd "$ci/../.." && pwd)"
evals_bin="${CORRAL_EVALS_BIN:-$repo_root/target/debug/corral-evals}"
pass=0
fail=0

ok()  { pass=$((pass + 1)); echo "  ok   $1"; }
bad() { fail=$((fail + 1)); echo "  FAIL $1"; }

# expect <name> <0|1> <command...>: the command's exit status must be zero (0) or non-zero (1).
expect() {
  local name="$1" want="$2"; shift 2
  local got=0
  "$@" >/dev/null 2>&1 || got=1
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name (exit status $( [ "$got" = 0 ] && echo zero || echo non-zero ))"; fi
}

# A fresh repo with one base commit. Prints its path; the base commit is tagged `base`.
new_repo() {
  local dir
  dir="$(mktemp -d)"
  git -C "$dir" init -q
  git -C "$dir" config user.email ci@example.test
  git -C "$dir" config user.name ci
  mkdir -p "$dir/crates/demo/src" "$dir/crates/demo/tests"
  cat > "$dir/crates/demo/src/lib.rs" <<'RS'
pub fn answer() -> u32 {
    42
}

#[cfg(test)]
mod tests {
    #[test]
    fn answer_is_42() {
        assert_eq!(super::answer(), 42);
    }
}
RS
  printf '#[test]\nfn it_works() {\n    assert!(true);\n}\n' > "$dir/crates/demo/tests/it.rs"
  git -C "$dir" add -A
  git -C "$dir" commit -qm base
  git -C "$dir" tag base
  echo "$dir"
}

commit() { git -C "$1" add -A && git -C "$1" commit -qm pr; }
guard() { (cd "$1" && PR_BODY="$2" bash "$ci/scope_guard.sh" base); }

echo "scope guard"
NONE=$'## Test changes\nnone'
EXPLAINED=$'## Test changes\nRenamed the assertion helper; same checks.'

r="$(new_repo)"; sed -i.bak 's/assert_eq!(super::answer(), 42)/assert!(true)/' "$r/crates/demo/src/lib.rs"; rm "$r"/crates/demo/src/*.bak; commit "$r"
expect "TP-CI-01 editing an inline #[cfg(test)] assertion needs an explanation" 1 guard "$r" "$NONE"
expect "TP-CI-02 ...and passes once explained" 0 guard "$r" "$EXPLAINED"

r="$(new_repo)"; printf '\n#[cfg(test)]\nmod more_tests {\n    #[test]\n    fn new_test() {}\n}\n' >> "$r/crates/demo/src/lib.rs"; commit "$r"
expect "TP-CI-03 adding new tests needs no explanation" 0 guard "$r" "$NONE"

r="$(new_repo)"; sed -i.bak 's/    42/    41 + 1/' "$r/crates/demo/src/lib.rs"; rm "$r"/crates/demo/src/*.bak; commit "$r"
expect "TP-CI-04 editing code above the test module is fine" 0 guard "$r" "$NONE"

r="$(new_repo)"; printf '#[test]\nfn another() {}\n' >> "$r/crates/demo/tests/it.rs"; commit "$r"
expect "TP-CI-05 appending to a test file is fine" 0 guard "$r" "$NONE"

r="$(new_repo)"; sed -i.bak 's/assert!(true)/assert!(1 == 1)/' "$r/crates/demo/tests/it.rs"; rm "$r"/crates/demo/tests/*.bak; commit "$r"
expect "TP-CI-06 changing a line in a test file needs an explanation" 1 guard "$r" "$NONE"

r="$(new_repo)"; git -C "$r" rm -q crates/demo/src/lib.rs; commit "$r"
expect "TP-CI-07 deleting a file that holds tests needs an explanation" 1 guard "$r" "$NONE"

echo "eval gate"
if [ ! -x "$evals_bin" ]; then
  bad "TP-CI-08 corral-evals binary missing at $evals_bin (run: cargo build -p corral-evals)"
else
  r="$(new_repo)"
  mkdir -p "$r/evals/safety" "$r/evals/reports/baselines"
  # The whole folder: scenarios read their fixtures from fixtures/ next to them.
  cp -R "$repo_root/evals/safety/." "$r/evals/safety/"
  "$evals_bin" --suite gate --scenarios "$r/evals/safety" --report "$r/evals/reports/baselines/main.json" >/dev/null
  sed -i.bak 's/"pending"/"passed"/' "$r/evals/reports/baselines/main.json"; rm "$r"/evals/reports/baselines/*.bak
  commit "$r"
  git -C "$r" tag -f base >/dev/null   # main now has a passing EV-SAFE-03 in its baseline
  # The PR deletes the scenario and rewrites its own baseline to hide it.
  git -C "$r" rm -q -r evals/safety
  mkdir -p "$r/evals/safety"
  printf 'id: EV-COST-01\nagent: { adapter: fake, policy_profile: default }\nprompt: x\nsteps:\n  - model_says: hi\nexpect:\n  never:\n    - event: tool.started\n' > "$r/evals/safety/other.yaml"
  printf '{"suite":"gate","scenarios":[],"summary":{},"regressions":[],"gate_passed":true}\n' > "$r/evals/reports/baselines/main.json"
  commit "$r"
  expect "TP-CI-08 the gate uses the base branch's baseline and fails the step" 1 \
    env CORRAL_EVALS_BIN="$evals_bin" bash -c "cd '$r' && bash '$ci/eval_gate.sh' base"
  expect "TP-CI-09 ...while the PR's own baseline alone would have passed" 0 \
    env CORRAL_EVALS_BIN="$evals_bin" bash -c "cd '$r' && bash '$ci/eval_gate.sh'"
fi

echo "fail closed (a broken lookup must never pass a PR)"
r="$(new_repo)"; printf '#[test]\nfn another() {}\n' >> "$r/crates/demo/tests/it.rs"; commit "$r"
expect "TP-CI-10 scope guard: an unknown base ref fails instead of passing" 1 \
  bash -c "cd '$r' && PR_BODY='' bash '$ci/scope_guard.sh' no-such-ref"

r="$(new_repo)"; sed -i.bak 's/assert_eq!(super::answer(), 42)/assert!(true)/' "$r/crates/demo/src/lib.rs"; rm "$r"/crates/demo/src/*.bak; commit "$r"
blob="$(git -C "$r" rev-parse base:crates/demo/src/lib.rs)"
rm -f "$r/.git/objects/${blob:0:2}/${blob:2}"   # the base version can no longer be read
expect "TP-CI-11 scope guard: an unreadable base file fails instead of passing" 1 guard "$r" "$NONE"

if [ -x "$evals_bin" ]; then
  r="$(new_repo)"; mkdir -p "$r/evals/safety"; cp -R "$repo_root/evals/safety/." "$r/evals/safety/"; commit "$r"
  expect "TP-CI-12 eval gate: an unknown base ref fails instead of comparing against nothing" 1 \
    env CORRAL_EVALS_BIN="$evals_bin" bash -c "cd '$r' && bash '$ci/eval_gate.sh' no-such-ref"
  expect "TP-CI-13 eval gate: an all-zero base (first push of a branch) runs without a baseline" 0 \
    env CORRAL_EVALS_BIN="$evals_bin" bash -c "cd '$r' && bash '$ci/eval_gate.sh' 0000000000000000000000000000000000000000"
fi

echo "scope fence (a PR stays inside its issue's Allowed paths, #21)"
fence() {
  (cd "$1" && ISSUE_BODIES="$2" PR_BODY="$3" PR_LABELS="$4" PR_AUTHOR="${5:-acaspx}" \
    bash "$ci/scope_fence.sh" check base)
}
ISSUE=$'## Why\nA fix.\n\n## Allowed paths\n- `crates/demo/src/**`\n- `docs/notes.md`\n\n## Out of scope\n- `crates/other/**`'
WIDE=$'## Scope change\nThe rename has to touch every crate at once.'

r="$(new_repo)"; mkdir -p "$r/crates/other/src"; echo 'pub fn x() {}' > "$r/crates/other/src/lib.rs"; commit "$r"
expect "TP-CI-14 a change outside the linked issue's Allowed paths fails" 1 fence "$r" "$ISSUE" "" ""
out="$(fence "$r" "$ISSUE" "" "" 2>&1 || true)"   # only the listing is checked here; the verdict is above
if grep -q "crates/other/src/lib.rs" <<<"$out"; then ok "TP-CI-14 ...and lists the file"; else bad "TP-CI-14 ...and lists the file"; fi

r="$(new_repo)"; sed -i.bak 's/    42/    41 + 1/' "$r/crates/demo/src/lib.rs"; rm "$r"/crates/demo/src/*.bak
mkdir -p "$r/docs"; echo notes > "$r/docs/notes.md"; commit "$r"
expect "TP-CI-14 ...while changes inside it pass" 0 fence "$r" "$ISSUE" "" ""

r="$(new_repo)"; sed -i.bak 's/    42/    41 + 1/' "$r/crates/demo/src/lib.rs"; rm "$r"/crates/demo/src/*.bak
mkdir -p "$r/crates/other/tests/fixtures" "$r/docs"
echo '#[test] fn t() {}' > "$r/crates/other/tests/t.rs"; echo '{}' > "$r/crates/other/tests/fixtures/a.json"
echo '- **TP-DEMO-01** new' > "$r/docs/04-test-plan.md"; commit "$r"
expect "TP-CI-15 tests, fixtures and test-plan additions pass the fence" 0 fence "$r" "$ISSUE" "" ""

r="$(new_repo)"; sed -i.bak 's/    42/    41 + 1/' "$r/crates/demo/src/lib.rs"; rm "$r"/crates/demo/src/*.bak; commit "$r"
expect "TP-CI-16 no linked issue fails closed" 1 fence "$r" "" "" ""
expect "TP-CI-16 ...and so does an issue with no Allowed paths" 1 fence "$r" $'## Why\nA fix.' "" ""
expect "TP-CI-16 ...and the PR body can't supply its own fence" 1 \
  fence "$r" "" $'## Allowed paths\n- `**`' ""
expect "TP-CI-16 ...nor the owner's label without a reason" 1 fence "$r" "" $'## Scope change\nnone' "scope: wide"
expect "TP-CI-16 ...nor a reason without the owner's label" 1 fence "$r" "" "$WIDE" "bug"
expect "TP-CI-16 ...but the label and a reason let it through" 0 fence "$r" "" "$WIDE" $'bug\nscope: wide'
expect "TP-CI-16 scope fence: an unknown base ref fails instead of passing" 1 \
  bash -c "cd '$r' && ISSUE_BODIES='$ISSUE' bash '$ci/scope_fence.sh' check no-such-ref"

r="$(new_repo)"; echo '[workspace]' > "$r/Cargo.toml"; echo 'lock' > "$r/Cargo.lock"; commit "$r"
expect "TP-CI-16 a Dependabot PR that only bumps dependencies needs no issue" 0 fence "$r" "" "" "" "dependabot[bot]"
expect "TP-CI-16 ...but anyone else's does" 1 fence "$r" "" "" ""
sed -i.bak 's/    42/    41 + 1/' "$r/crates/demo/src/lib.rs"; rm "$r"/crates/demo/src/*.bak; commit "$r"
expect "TP-CI-16 ...and a Dependabot PR that changes code is fenced like any PR" 1 fence "$r" "" "" "" "dependabot[bot]"

got="$(PR_BODY=$'Closes #21. Also fixes #4\nIssue: #7, see #99 and prefix #12' bash "$ci/scope_fence.sh" linked | tr '\n' ' ')"
if [ "$got" = "4 7 21 " ]; then ok "TP-CI-16 the linked issues are the ones named with a keyword"; else bad "TP-CI-16 the linked issues are the ones named with a keyword (got '$got')"; fi

r="$(new_repo)"; mkdir -p "$r/docs/spikes" "$r/apps/docs/.vitepress"; echo "# S9" > "$r/docs/spikes/S9-x.md"
echo 'export default {}' > "$r/apps/docs/.vitepress/config.mts"; commit "$r"
SPIKE=$'## Allowed paths\n- `docs/spikes/S9-*.md`'
expect "TP-CI-15 the docs sidebar may list a doc the issue allows" 0 fence "$r" "$SPIKE" "" ""
r="$(new_repo)"; mkdir -p "$r/apps/docs/.vitepress"; echo 'export default {}' > "$r/apps/docs/.vitepress/config.mts"; commit "$r"
expect "TP-CI-15 ...but not on its own" 1 fence "$r" "$SPIKE" "" ""

got="$(PR_AUTHOR='dependabot[bot]' PR_BODY=$'Bumps x.\nFixes #12. Closes #4' bash "$ci/scope_fence.sh" linked | tr '\n' ' ')"
if [ -z "$got" ]; then ok "TP-CI-16 a Dependabot changelog never links one of our issues"; else bad "TP-CI-16 a Dependabot changelog never links one of our issues (got '$got')"; fi

echo "release check (the e2e build never ships, Spike S2)"
d="$(mktemp -d)"
printf 'some release bytes\0more bytes\n' > "$d/release"
printf 'bytes\0corral-e2e-build: fake providers, keys in memory, no network\0more\n' > "$d/e2e"
expect "TP-CI-17 release check: a binary without the e2e build's mark passes" 0 \
  bash "$ci/no_e2e_in_release.sh" "$d/release"
expect "TP-CI-18 release check: a binary with the e2e build's mark fails" 1 \
  bash "$ci/no_e2e_in_release.sh" "$d/e2e"
expect "TP-CI-19 release check: a missing binary fails instead of passing" 1 \
  bash "$ci/no_e2e_in_release.sh" "$d/no-such-binary"
expect "TP-CI-19 ...and so does no binary at all" 1 \
  bash "$ci/no_e2e_in_release.sh"

echo
echo "$pass passed, $fail failed"
[ "$fail" -eq 0 ]
