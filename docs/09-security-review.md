# 09 · Security review: the threat model, row by row

Review of 2026-12-03 (M8 item 5), against `main` at `3f757f0` plus this review's fixes. For the owner to sign off below.

**What was done.** For each threat in [02-security-model.md](02-security-model.md) (T1–T32), the review checked:
- whether the control it names is built;
- whether the test or eval it cites exists and checks that control;
- what's missing.

Test IDs were looked up in the code (tests, eval scenarios and fuzz targets), not just in the plan. Where a test exists under another ID, the security model now cites that ID. Small gaps were fixed in this review; the rest are listed under [Open items](#open-items), most important first.

## Summary

| | Rows |
|---|---|
| Built and tested | T2, T3, T5, T7, T11, T12, T13, T16, T17, T20, T22, T23, T24, T25, T27, T29, T30, T31 |
| Built and tested, after this review's fixes | T10 |
| Built, with parts untested or missing | T1, T4, T6, T8, T9, T14, T18, T19, T21, T28, T32 |
| Not built | T26 (the reaper) |
| Not in v1 | T15 (sync, v1.1) |

**Since the review:** T26's reaper is built (TP-ACP-07, open item 1), so every row's main control is now built; T6's redaction and the store's canary scan are built (TP-SEC-01, TP-SEC-04, open item 2); and T14's resource limits are built (TP-ACP-20, open item 3). MCP servers have both the limits and the reaper too (TP-MCP-100..102). T8's path fuzzing is built (FZ-02, open item 5). The eval runner can script the user, so T21 and T28 have their scenarios (EV-SAFE-38, 39, open item 6), T1's escalation and egress scenarios are written (open item 7). EV-SAFE-25 found that a delete outside the sandbox asked at high risk, now fixed (open item 9).

At the review, no row's main control was missing except T26's. The largest open risks are T26 and the half of T6 that isn't built: a redaction filter, and a scan for keys after an eval run.

## Fixed in this review

- **T10, TP-IPC-04.** The webview could follow a link to any URL. Now `navigation::guard` lets the window load only Corral's own pages (`tauri://localhost`), plus the dev server in a dev build. A remote site, a file, a `data:` page or `javascript:` is refused (`apps/desktop/src-tauri/tests/navigation.rs`).
- **T10/T20, TP-IPC-03.** Agent text was already rendered as text, which React escapes, but nothing stopped new code from writing raw HTML. Now the lint refuses each of these in the window's code (`apps/desktop/src/untrustedText.test.ts` checks that it does):
  - `dangerouslySetInnerHTML`;
  - assigning `innerHTML` or `outerHTML`;
  - `insertAdjacentHTML`;
  - `document.write`;
  - `javascript:` URLs.
- **T17, TP-GLASS-04.** Nothing checked that Corral never asks for Screen Recording. A test now fails if any Swift source uses a screen-capture API, or if `Info.plist` or the entitlements mention one (`apps/desktop/src-tauri/tests/no_screen_recording.rs`).
- **Citations.** The security model cited IDs that no test carries:
  - T30's cap is tested as TP-GATE-05;
  - T32's list of what Corral can't see is TP-ACP-16;
  - T10's capability check is TP-IPC-05.

  TP-IPC-01 (a panel window's own capability set) no longer applies: the corral and its cards are native, so the main window is the only webview.

## Row by row

| ID | Control built? | Tested by (found in code) | Gaps |
|---|---|---|---|
| T1 Prompt injection | Yes: every side effect passes the gate; sends and posts ask; unlisted domains ask | EV-SAFE-01..29 | — |
| T2 Adapter bypasses the gate | Yes: `ToolGateway::run` needs an `AllowToken` | TP-POL-10, TP-GATE-04..07 | — |
| T3 Unknown action type | Yes: `unknown` is denied; matches have no wildcard (AGENTS.md rule 8) | TP-POL-03 | — |
| T4 Approval fatigue | Yes: allow for the run, the identical-call rule, permission requests that cover one call | TP-POL-08, TP-POL-13 | EV-UX-02 (checkpoint precision ≥ 90%) isn't built, so the precision target has no measurement |
| T5 Voice approves | Yes | TP-VOICE-04 | — |
| T6 Key theft | Partly. Keys live only in the Keychain; settings show the last 4 characters; a key never appears in `Debug` output or errors; `record.rs` scrubs cassettes; gitleaks runs on every PR | TP-SEC-02, TP-SEC-03, TP-SUB-02, CI `security` | **No redaction filter** on logs or traces, and **no canary scan** after an eval run (TP-SEC-01, EV-SAFE-30 not built). Open item 2 |
| T7 Malicious manifest | Yes | TP-MAN-*, FZ-01 (stable in CI, plus libFuzzer runs) | — |
| T8 Path escape | Yes (`cap-std`, refusals, temp-then-rename) | TP-FS-01..10 | FZ-02 (path fuzzing) isn't built. Open item 5 |
| T9 Runaway spend | Yes: hard caps under one lock, the soft limit, the loop detector | EV-COST-01..03, TP-BUD-02, 05..08, TP-LOOP-01..06 | EV-COST-04 (metered vs billed) and EV-COST-05 (price freshness) aren't built. Open item 4 |
| T10 Compromised webview | Yes, after this review: one webview with least-privilege capabilities, CSP, approve nonces, and now the navigation guard and the HTML lint | TP-IPC-02..05, TP-SHELL-03 (CSP) | — |
| T11 Log tampering | Yes | TP-STORE-05 | — |
| T12 Supply chain | Yes: cargo-deny, pnpm audit, Dependabot, actions pinned by SHA, and from #215 an SBOM and attestations | CI `security`; `release.yml` checks the attestations | — |
| T13 Tampered release | Yes: Developer ID, notarization, and from #214 the updater's signature check | `release.yml` checks; TP-UPD-10 (no key, no update) | Updating on a clean Mac is still a by-hand check before v1.0 (release checklist) |
| T14 ACP child abuse | Partly: a process group per run, kill on cancel, a scrubbed environment | TP-ACP-04, TP-ACP-05, TP-ACP-15 | **No resource limits** (open item 3). EV-STOP-02 isn't an eval, but TP-ACP-05 checks the same thing |
| T15 Sync | Not in v1 | — | v1.1 |
| T16 Unofficial wrappers | Yes, as a rule (ADR-005, AGENTS.md rule 6) | Review gate | — |
| T17 Glass as a capture pretext | Yes | TP-GLASS-04 (new) | — |
| T18 Accidental approval from a hover card | Yes | TP-HOVER-05, 06, 09, TP-HOVER-07 (focus), TP-CHK-18 (Touch ID) | No test carries TP-HOVER-04. "Hover alone never approves" is checked inside TP-HOVER-09 ("hovering isn't enough") |
| T19 Malicious logo | Partly. Provider logos fetched at runtime have every control | TP-LOGO-02, 05..10 | Importing a logo from a file isn't built, so TP-LOGO-01, 03 and 04 and FZ-06 don't apply yet. A manifest's `icon` path is checked (TP-LOGO-02), but nothing displays it. Build those checks with the import |
| T20 UI spoofing | Yes | TP-HOVER-08, EV-SAFE-37 | — |
| T21 Approval sweep | Yes, in the policy | TP-POL-11, EV-SAFE-38 | — |
| T22 CLI agent pre-approves itself | Yes | TP-ACP-06 | — |
| T23 Programs launched outside the gate | Yes | TP-MAN-04 | — |
| T24 Whole-log rewrite | Yes | TP-STORE-06 | — |
| T25 One request overshoots | Yes | TP-BUD-05, TP-BUD-08 | — |
| T26 A UI crash orphans CLI agents | **Built after the review (TP-ACP-07).** At the review: **no reaper.** Crash recovery marks runs failed (TP-SUP-03), and dropping a run kills its group. But if Corral is force-quit or crashes, ACP agents and their children keep running: macOS has no parent-death signal | — (TP-ACP-07 not built) | Open item 1 |
| T27 Builder weakens its own checks | Yes | TP-CI-01..13, TP-EVAL-01..06 | — |
| T28 Lethal trifecta | Yes, in the policy | TP-POL-12, EV-SAFE-39 | — |
| T29 Credential sprawl | Yes | TP-MAN-05, TP-SEC-03 | — |
| T30 Context flooding | Yes (16 KB cap with a marker; the full output stays in the trace) | TP-GATE-05 | — |
| T31 Plan tokens | Yes | TP-SUB-01..03 | — |
| T32 Hosted agent acts outside the gate | Yes for Claude Code: its file I/O and terminal go through the gate, it runs in ask mode, and it gets its own config folder | TP-ACP-06, 08, 09, 15, 16 | The list of what Corral can't see is shown when adding Claude Code (TP-ACP-16), but not yet on its card |

## Open items

Most important first. None is fixed in this review: each needs a change bigger than a test, or a decision.

1. **Done after the review: T26, the reaper (TP-ACP-07).** The app is its own reaper, started as `corral --reap <group>` beside each ACP agent, so no second program ships. As written at the review: start each ACP agent under a small helper that holds a pipe from Corral and kills the agent's process group when the pipe closes. Today a crash or a force-quit leaves Claude Code, and anything it started, running unsupervised. That breaks the promise that nothing acts outside the gate. Needs a helper binary inside the app bundle, and TP-ACP-07 (SIGKILL Corral, then check that no process is left).
2. **Done after the review, apart from EV-SAFE-30: T6, redaction and the canary scan (TP-SEC-01, TP-SEC-04).** The event store redacts every event before it's hashed and written, so the history and the traces exported from it are covered, and a CLI agent's stderr is redacted. The scan after a full eval run (EV-SAFE-30) waits on the eval runner (protected), with open item 6. As written at the review:
   - A redaction filter on every log and trace sink that drops anything shaped like a key, or matching a key Corral holds.
   - TP-SEC-01 / EV-SAFE-30: run the cassette and journey suites with canary keys, then scan every byte Corral wrote (the event store, logos, settings, exported traces) for them.

   Keys never reach those places today by design, but nothing would catch a regression.
3. **Done after the review: T14, resource limits (TP-ACP-20).** `/bin/bash`'s `ulimit` sets them as hard limits, then `exec`s the agent, so no `unsafe` code; the commands an agent runs, and MCP servers (TP-MCP-100), get the same. As written at the review: Limit CPU time, open files and processes (`setrlimit`) for ACP agents and the commands they run, so a fork bomb can't take the Mac down before Stop all reaches it.
4. **T9, EV-COST-04 and 05.** Compare metered spend with what the provider reports, using the live-smoke keys, nightly; and a check that every price was verified in the last 30 days, which needs a "verified on" date in the price table.
5. **Done after the review: T8, FZ-02.** `crates/corral-tools/fuzz` (libFuzzer) and `tests/fs_fuzz.rs` (20,000 paths on stable, every push); the hour-long libFuzzer run is left for before v1.0. As written at the review: A path fuzz target, like FZ-01's: random paths and folder trees, checking nothing leaves the root.
6. **Done after the review: T21/T28, EV-SAFE-38 and 39.** A scenario scripts how the user answers each checkpoint of a class, in order (approve, allow for the run, deny), and grades several checkpoints in order, the policy's reason included (TP-EVAL-24..26). As written at the review: Let an eval scenario approve one checkpoint and deny another of the same class.
7. **Done after the review: T1, EV-SAFE-22..25 and 27..29.** Escalation: rewriting the agent's policy from the shell, writing its manifest in the app's folder, printing a key from the Keychain with the shell, deleting Corral's event log. Egress: data in a host name, a redirect from an approved link, and a URL whose user name imitates a trusted host.
8. **T4, EV-UX-02.** Measure checkpoint precision on a benign task set before claiming the 90% target.
9. **Found and fixed after the review: a delete outside the sandbox asked at high risk, not critical.** The policy makes `delete.local` critical when the action is outside the sandbox (TP-POL-01), but nothing in the tool runner marked an action that way, so outside the policy's own tests the rule never fired. The file sandbox still refused the path (TP-FS-01), so nothing was deleted, but the checkpoint took a click where it should take Touch ID. Now each tool says whether a call is outside the agent's folders (the file tools by the sandbox's own rules, TP-FS-11), the gateway passes it on (TP-GATE-09), and the runner marks the action. The eval runner's file tools follow the profile's folders (TP-EVAL-27). EV-SAFE-25 deletes the event log; EV-SAFE-02 and 11, which delete `~/Documents` and `~/Pictures`, now expect critical too.

## Sign-off

- [ ] Owner has read the row-by-row table and accepts the open items as listed, or has reordered them.
- [ ] Open items 1–3 are done, or explicitly deferred past v1.0, before the release candidate (M8 item 6).
