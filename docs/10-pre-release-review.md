# 10 · Pre-release code review (v1.0.0-rc.1)

Reviewed 2026-12-14, on `main` at `b4e4b5b`, before the signing secrets went in. It follows the [security review](09-security-review.md): that one checked each threat against its control; this one reads the code that ships.

**Verdict: rc.1 can go ahead.** Nothing in the code blocks it. Three things outside the code need doing first: two are settings only the owner can see, and one is a choice about which commit the tag points at.

## What was checked

| Area | Result |
|---|---|
| Format, lint, types | `cargo fmt --check`, clippy (`-D warnings`), `tsc` and `pnpm lint` all exit 0 |
| Tests | 1032 Rust tests and 337 vitest tests pass; the eval gate passes |
| Dependencies | `pnpm audit --prod`: no known vulnerabilities. `cargo deny` passes in CI's `security` job on `b4e4b5b` |
| Secrets | `gitleaks git .` (all history): none. `gitleaks dir .`: one hit, a false positive in the local Storybook build, which is gitignored |
| Tauri shell | 46 commands, each with its own permission in `capabilities/default.json` and none of the updater or dialog plugins' own. The CSP allows only the app's own scripts and IPC. `/usr/bin/open` gets only fixed URLs or a checked sign-in URL |
| `unsafe` | Only in `native.rs`, the C ABI into Swift (ADR-001), each block with a `SAFETY` note. Intents from Swift are checked for null and size, copied, and can't unwind into Swift |
| Panics | One `expect`, on Tauri's `run` at startup (lib.rs:372) |
| Child processes | ACP agents, their terminals, MCP servers and the reaper all start with `env_clear()` and an allowlist. Agent terminals are an `ExecShell` action through the gate |
| Approvals | Touch ID, voice and click answers all go through `corral-policy`'s `approve`, which checks the gesture against the risk |
| Secrets in code | `Secret` is `Zeroizing` and its `Debug` hides it. Events are redacted before they're hashed and stored. No `eprintln!` prints a key |
| File sandbox | `cap-std`, no `..` or `~`, links checked with `symlink_metadata`, case-insensitive matches handled |
| MCP sign-in | Loopback listener on 127.0.0.1, PKCE S256, `state` and `iss` checked. Every address from the server's metadata must be HTTPS, or HTTP to this Mac for a local server |
| Store | Parameterized queries only; the one `format!` builds a column list from a constant |
| Ignored results | Every `let _ =` on a `Result` has a comment saying why |
| Swift | Every payload from Rust has a byte limit, and text and IDs are bounded and deduped. No `try!`, `as!` or `fatalError`. Untrusted text is shown as plain `Text`, never parsed as Markdown |
| Web UI | No `dangerouslySetInnerHTML`, `eval` or links built from data. Seven runtime dependencies |
| Release | Actions are pinned by SHA. The workflow's permissions are read-only, with write only on the job that needs it. Event values reach scripts through `env`, never through `${{ }}` in a script. Every step runs bash with pipefail. The checks fail closed: team ID, Developer ID, hardened runtime, no `get-task-allow`, Gatekeeper, notarization |
| Updates | The updater checks each update's signature against the built-in key. It installs only once no agent is working, and checks that again after the download. The feeds' URLs are constants |
| Entitlements | The microphone only. `Info.plist` has the microphone and speech recognition usage strings |

## Before the release run

1. **The `release` environment's protection (owner, in GitHub settings).**
   - The release run of 2026-12-10 (48663342318) started without anyone approving it, so the environment seems to have no required reviewer. This review can't read that setting.
   - Before adding the secrets, set Required reviewers to `acaspx`, and Deployment branches and tags to Selected, with the tag rule `v*`.
   - Without this, any `v*` tag pushed by someone with write access signs and notarizes with the team's certificate.
2. **Which commit the tag points at (owner's choice).**
   - `v1.0.0-rc.1` is on `b6eb44c`. Since then, `main` has four dependency bumps: #243–#246, including rusqlite 0.44.
   - This review and CI cover `main`, not the tag.
   - Nothing is published yet, so moving the tag is safe. Recommended: move it to `main` once this review's PR is merged, so the release candidate is the code that was reviewed.
3. **This PR's doc fix.**
   - `08-releasing.md` described a personal membership with Team ID `66X6Y8P7K9`, and a way to make the certificate that only works for an Account Holder in Xcode.
   - It now describes Custoria Labs, team `Y4G4NF5SBX`, and the website and openssl steps that were used.
   - Its secrets table was also split by a blank line, so the two update-key rows didn't render.

## Notes, not blocking

- **The docs site.** Pages isn't turned on (Settings > Pages > Source: GitHub Actions), so `docs.yml` fails on every push to `main`. It doesn't affect the release.
- **Security review sign-off.** The two boxes in [09](09-security-review.md#sign-off) are still unticked. Open items 1–3 are done, so they can be ticked before v1.0.
- **`publish-updates.yml` doesn't check the update's signature** before writing the feeds. A bad signature can't install, because the app refuses it, but it would stop that update from reaching anyone. Checking it with the public key in the workflow would catch this before publishing.
- **The CSP allows inline styles** (`style-src 'unsafe-inline'`). Scripts can't be inline, so this only lets injected markup change how things look, and nothing renders HTML from data.
- **Hidden stderr in one release check.** `release.yml` hides `codesign -d --entitlements`'s stderr. The step still fails if the command fails, because bash runs with `-e`; only the error message is lost.

## Still to do before v1.0

These are unchanged from the release checklist:
- the clean-Mac install;
- rc.2, to test updating;
- the 72-hour soak;
- FZ-02's hour of fuzzing on a Mac;
- EV-COST-04 and EV-COST-05 with real provider recordings;
- EV-UX-02;
- the security review sign-off.
