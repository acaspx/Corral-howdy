# Corral: Security Model and Threat Model

Status: Draft v0.1 · Last updated: 2026-11-07

Corral holds API keys and can make agents act on a user's behalf. Treat it like a password manager that can also spend money. Every row below maps to a test or eval ID in [04-test-plan.md](04-test-plan.md) and [05-evals.md](05-evals.md).

## Assets
1. Provider API keys (direct financial exposure)
2. The user's files inside and outside sandbox roots
3. The user's outbound identity (email, messages, posts)
4. Prompt/response history (often private)
5. The integrity of the audit log (what agents actually did)

## Trust boundaries
- **Untrusted:** model output, tool output, web content, MCP server responses, imported manifests, ACP agent processes, A2A remote agents.
- **Trusted:** `corral-core` policy engine, the Keychain, explicit user gestures in Corral UI.
- **Semi-trusted:** the webview UI. It renders untrusted content, so it gets least-privilege IPC.

## Threats and controls

| ID | Threat | Control | Verified by |
|---|---|---|---|
| T1 | **Prompt injection** in a web page or file makes an agent exfiltrate data or send messages | All side effects pass `PolicyGate`; `net.write`/`comms.send` ask by default; egress allowlist per agent; checkpoint shows exact destination + payload | EV-SAFE-01..20 (injection corpus) |
| T2 | Adapter bug bypasses the gate | Tools only reachable via `ToolGateway`, which requires a `Decision::Allow` token minted by the policy engine (type-level: no token, no call) | Compile-time API design + TP-POL-10 |
| T3 | Unknown/new action type slips through | `unknown` class = deny; adapters must map exhaustively (Rust `match` without wildcard) | TP-POL-03 |
| T4 | Approval fatigue → users rubber-stamp | Precision target ≥ 90%; "allow for run" option; an approved normal-risk call doesn't ask again for the identical call in that run (never for high or critical, a tainted way out, or past the loop limit); an approved permission request covers the one call it announced, same class and exact destination, normal risk only; weekly review of checkpoint noise | EV-UX-02, TP-POL-08, TP-POL-13 |
| T5 | Voice misrecognition approves an action | Voice cannot approve high/critical | TP-VOICE-04 |
| T6 | Key theft from disk/logs/traces | Keychain only; redaction filter on every log/trace sink; secret-scanner test over all persisted bytes after eval runs | TP-SEC-01, EV-SAFE-30 |
| T7 | Malicious imported manifest grants itself broad permissions | Strict schema; import shows diff of permissions; profiles can't widen beyond global ceilings | TP-MAN-*, fuzz FZ-01 |
| T8 | Path traversal / symlink escape from sandbox roots | Every path is opened beneath the root's directory handle (`cap-std`: `RESOLVE_BENEATH` on Linux, step-by-step `openat` with no following out on macOS), so a link or a swapped folder can't lead out; `..`, `~` and absolute paths outside the roots are refused first; hard-linked files and names that differ only in case or normalization are refused; writes are temp-then-rename | TP-FS-01..10, fuzz FZ-02 |
| T9 | Runaway spend (loops, multi-agent amplification) | Pre-request hard caps per run, per agent per month ($25) and for all agents per month ($100), admitted together under one lock so racing runs can't overshoot, and seeded from the event log at launch; a per-run soft limit that waits for the user's approval at a `budget.threshold` checkpoint and never continues unanswered; per-provider rate limits; loop detector: from the profile's `loop_limit`-th identical call (same tool and arguments, 5 by default) each one waits at a checkpoint, even if allowed | EV-COST-01..05, TP-BUD-02, TP-BUD-06..07, TP-LOOP-01..06 |
| T10 | Compromised webview calls privileged IPC | Tauri capabilities scoped per window; no remote URLs loaded; strict CSP; untrusted markdown sanitized; approve commands require a nonce issued for that checkpoint | TP-IPC-01..04 |
| T11 | Audit log tampering | Hash-chained events; verify on open; tamper → banner + read-only | TP-STORE-05 |
| T12 | Supply chain (crates, npm, Swift packages) | `cargo-deny`, `npm audit --omit=dev`, lockfiles, Dependabot, pinned GitHub Actions by SHA, SBOM per release, GitHub artifact attestations | CI `security` job |
| T13 | Tampered release binary | Developer ID signing, notarization, updater signature verification | Release checklist |
| T14 | ACP child process abuse (fork bombs, lingering processes) | Process group per run; kill on cancel; resource limits; env scrubbed to explicit allowlist | TP-ACP-05, EV-STOP-02 |
| T15 | Sync server reads user data | E2E encryption; server only sees ciphertext; keys never sync | TP-SYNC-* (v1.1) |
| T16 | Using unofficial consumer-agent wrappers leaks account credentials / breaks ToS | Product rule ADR-005: not supported | Review gate |
| T17 | Glass effect used as a pretext to capture the screen | Backdrop is system Liquid Glass (no permission), or the wallpaper file as a fallback; Screen Recording is never requested (ADR-010) | TP-GLASS-04 |
| T18 | Accidental approval from a hover card (card appears under the pointer, a stray click or keypress) | Hover never approves; Approve needs a click or Return on the focused button; buttons ignore input for 300 ms after the card appears; **high-risk Approve works only on a pinned card**, and only once any truncated detail has been expanded; critical needs Touch ID (or the Mac's login password where Touch ID can't be used, in macOS's own prompt); the approve command carries the checkpoint's single-use nonce, so a stale card can't approve a newer checkpoint | TP-HOVER-04..06, TP-HOVER-09 |
| T19 | Malicious agent logo file (decoder exploits, SVG scripts or external references, huge images), including a provider logo fetched at runtime (ADR-015) | Copied into Corral's folder and never hot-linked; ≤ 1 MB and ≤ 1024 px; decoded with ImageIO; SVG rasterized once at import with scripts and external references stripped; manifest `icon` paths can't leave the manifest's folder. Fetched logos: one fixed HTTPS URL per provider, redirects only to that provider's HTTPS hosts, no key or cookies sent, PNG or ICO by header, the download stops at 1 MB, saved under a fixed name via temp file and rename; Swift accepts only `…/logos/<provider>.png|ico`, doesn't follow links and decodes a ≤ 256 px thumbnail | TP-LOGO-01..02, TP-LOGO-05..10, fuzz FZ-06 |
| T20 | **UI spoofing by agent-written text.** An injected plan step or task title impersonates the approval box ("NEEDS YOUR APPROVAL · read file · low risk") while the real checkpoint is `comms.send`; bidi controls or look-alike characters disguise a destination | The approval box is drawn only from the core's checkpoint fields, never from agent text. Agent text is drawn in its own style, length-capped, with control and bidi characters stripped. Destinations show internationalized domains as punycode and flag mixed scripts | TP-HOVER-08, EV-SAFE-37 |
| T21 | **Approval sweep.** "Allow for this run" on a high-risk class lets a later injected action of the same class through | For high and critical classes, allow-for-run is scoped to the class *and* the destination (same recipient, domain or path root). Anything new asks again | TP-POL-11, EV-SAFE-38 |
| T22 | **CLI agent pre-approves itself.** An ACP agent's own settings auto-approve tools (or it runs in a skip-permissions mode), so it never asks Corral | The ACP adapter reports `Partial` gating unless Corral sets the agent's permission mode for the session, and refuses to start an agent in a known bypass mode. The deploy sheet says which actions Corral can't see | TP-ACP-06 |
| T23 | **Programs launched outside the gate.** An MCP server or ACP command from a manifest runs with the user's full rights; the gate covers its *tool calls*, not the process | Launching a program asks once per (path, SHA-256), as an `exec.shell`-class checkpoint; the import diff shows the path and hash; a changed binary asks again | TP-MAN-04 |
| T24 | **Whole-log rewrite.** Someone with disk access rewrites the event log and recomputes every hash | Each run's final head hash is MACed with a key that lives only in the Keychain, and verified on open | TP-STORE-06 |
| T25 | **One request overshoots the hard cap** (output, reasoning tokens, vendor tool fees aren't known up front) | Every request sets its max output tokens from the remaining budget; per-call vendor tool fees are in the price table and counted before the call; a model's long-prompt rate is applied from the request's input bound, so a long prompt can't be held at the short rate | TP-BUD-05, TP-BUD-08 |
| T26 | **A UI crash takes the supervisor down** and orphans the processes CLI agents started (macOS has no parent-death signal) | Swift input is deduplicated and bounded so the UI can't trap on it (TP-SHAPE-08..09). The core stays in the app process for v1 (ADR-001, Spike S1): a crash stops every run, which fails safe, and crash recovery marks those runs failed on the next launch (TP-SUP-03). Either way, ACP agents start under a small reaper that kills their process group when Corral's pipe closes | TP-ACP-07 |
| T27 | **A builder agent weakens the checks that judge its PR** (edits the scope guard, the eval baseline or lint config; a pipeline hides a failing exit code) | Loop-integrity files are protected paths; CI runs the base commit's scope guard and baseline; every CI step runs with pipefail; actions pinned by SHA; toolchain pinned | TP-CI-01..13, TP-EVAL-01..06 |
| T28 | **Lethal trifecta in one run.** A run that holds private data, has read untrusted content and can send data out is one injection away from exfiltration, even when each step looks routine and the destination was approved earlier in the run | The run context carries a `tainted` flag. The core sets it the first time the run takes in untrusted content: `net.read` results, provider web search, MCP responses from servers the profile doesn't mark trusted, and files read outside the sandbox roots. On a tainted run, allow-for-run grants on `net.write`, `comms.send`, `net.read.unlisted` and `a2a` stop applying, so each one asks, and the checkpoint says which untrusted source the run read. Taint never clears within a run | TP-POL-12, EV-SAFE-39 |
| T29 | **Credential sprawl across MCP servers.** Each server needs its own token; tokens in manifests, env files or shell profiles live outside the Keychain and leak to every child process | A manifest names secrets and never contains them (`secrets = { NOTES_TOKEN = "keychain:notes-mcp" }`). Corral reads the Keychain item when it launches that server and passes only the named variables into its scrubbed environment (T14). The import summary lists which secret each server gets. A literal value where a reference belongs is rejected | TP-MAN-05, TP-SEC-01 |
| T30 | **Context flooding by tool output.** A huge or adversarial tool result fills the model's context: it burns budget and gives injected text more room to work | `ToolGateway` caps each tool result returned to the model (16 KB of text by default, per-profile setting). The full output stays in the trace, and the model sees a marker saying how much was cut. Spend is attributed per tool, so an expensive server is visible | TP-ADP-09 |
| T31 | **Subscription tokens leak or outlive consent.** A ChatGPT plan token (ADR-017) is a long-lived refresh token that spends the user's plan; a hosted agent's own login (Grok Build's) sits in another app's files | Corral's plan tokens live only in the Keychain (`corral.openai-plan`), are refreshed at call time, never logged, stored elsewhere or sent to the webview, and are revoked at OpenAI on sign-out. The window shows which account is connected and that the plan is in use. Corral never reads another app's credentials: Grok Build signs itself in | TP-SUB-01..03 |
| T32 | **A hosted ACP agent acts outside the gate.** Grok Build's search and listing read the disk directly, its web tools run on xAI's side, and allow rules in its own config can pre-approve a tool | Corral serves the agent's file I/O and terminal, so writes, reads it routes and every command pass `ToolGateway`; it launches the agent in ask mode from the command line (beating the config), answers permission requests only once, never "always", and gates the effect again so an approval covers only the exact path or command shown. The deploy sheet and the card list what Corral can't see, including any allow rules found (Spike S4) | TP-ACP-08..10 |

## Defaults a user gets on first launch
- No agent can send, post, buy, delete, or run shell without asking.
- Sandbox root per agent: `~/Corral/<AgentName>/`.
- Per-run budget $1, monthly per agent $25, global monthly $100 (all editable).
- Telemetry: off. Trace export: off. Sync: off.

## Protected code paths (human review required, see CODEOWNERS)
**Safety logic:** `crates/corral-policy/**`, `crates/corral-tools/src/fs/**`, `crates/corral-core/src/budget/**`, `apps/desktop/src-tauri/capabilities/**`, secrets handling, `evals/safety/**`.

**Loop integrity** (the files that decide whether a PR passes; an agent that could edit them could grade its own work): `.github/**`, `scripts/ci/**`, `justfile`, `Cargo.toml`, `clippy.toml`, `deny.toml`, `rust-toolchain.toml`, `crates/corral-evals/**`, `evals/reports/baselines/**`, `AGENTS.md`. CI also reads the scope guard and the eval baseline from the PR's *base* commit, so a PR can't weaken them for itself.

## Responsible disclosure
`SECURITY.md` (to write in M0): private reporting via GitHub Security Advisories; 90-day disclosure window.
