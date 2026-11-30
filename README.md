# Corral

![Status: in development](https://img.shields.io/badge/status-in%20development-9EB8D1) ![macOS 26+](https://img.shields.io/badge/macOS-26%2B-lightgrey) ![License: MIT](https://img.shields.io/badge/license-MIT-blue)

**One place on your Mac desktop to deploy, watch and approve all your AI agents.**

![An 8-bit wooden corral at dusk holding five glass drops lettered G, C, M, D and O, with an empty spot waiting for one more](docs/assets/corral-8bit.png)

Corral is a pool of liquid glass at the bottom of your screen that holds your agents. Pick one, give it a task, and watch it work. Anything risky stops and asks you first.

## Why Corral?

- **You decide:** anything that sends, posts, deletes, runs a command or spends past your limit waits for your approval.
- **Private:** keys stay in your Keychain, and run history stays on your Mac.
- **Your subscriptions, the official way:** Corral connects through each vendor's own door and never uses unofficial wrappers or borrowed sign-ins.
- **Open source:** every line that touches your keys or approves an action is readable.

## How it works

1. **Pick** a drop in the corral, or several.
2. **Prompt** it by typing (voice is coming).
3. **Watch** its cards rise above the corral: the task, the current step, time and spend.
4. **Decide.** When the agent wants to do something risky, its card shows exactly what: Approve, Deny or Edit.
5. **Finish:** read the result, ask a follow-up, or send the agent back.

The corral's shape follows your headcount, from a circle for one agent to an octagon for eight.

![The corral at 0–8 agents](native/CorralNative/preview-shapes.png)

## Agents

| Agent | How it connects | What Corral can stop |
|---|---|---|
| Grok, Claude | Your API key; Corral runs the agent | Every tool call |
| GPT | Your ChatGPT Plus or Pro plan; Corral runs the agent | Every tool call |
| Claude Code *(in progress)* | Your Anthropic API key, over the [Agent Client Protocol](https://agentclientprotocol.com) | Each edit and command it asks about |
| Codex CLI, Grok Build, Gemini CLI *(planned)* | Your own plan or key, over the Agent Client Protocol | Each edit and command |
| Muse, ChatGPT dots | Open-in-app shortcuts | Nothing: there's no official API |

Claude Pro and Max plans can't be used: Anthropic doesn't allow third-party apps to use them. See [ADR-017](docs/adr/017-subscriptions.md).

## Getting started

There's no release yet. To run Corral from source you need macOS 26, Xcode 26, Rust, Node.js with pnpm, and [`just`](https://github.com/casey/just):

```bash
git clone https://github.com/acaspx/Corral-howdy.git
cd Corral-howdy
just dev
```

To see the glass corral with fake agents, without any keys, follow [`native/CorralNative/README.md`](native/CorralNative/README.md#try-it-on-your-desktop).

## Architecture

Corral is a [Tauri 2](https://tauri.app) app in three layers. Every decision is made in the Rust core; the interfaces show state and send your choices back.

- **Core (Rust):** agent lifecycle, the deny-by-default policy engine, budgets, the event log and Keychain access.
- **Corral and cards (Swift + Metal):** the glass corral, hover cards, the trace tree and notifications.
- **Main window (React + TypeScript):** setup, the trace viewer, agent and policy editors, and settings.

## Known limitations

- Corral is pre-release and unsigned. Expect rough edges.
- macOS 26 or later only.
- CLI agents run their own tools. For Claude Code, Corral approves each edit and command before it happens, but what it reads and searches doesn't ask. Each agent's gaps are listed before you deploy it.

## Contributing

Most of Corral is written by coding agents, one issue at a time, and a person reviews every change.

1. Read [`AGENTS.md`](AGENTS.md). Its rules apply to everyone.
2. Pick an issue labeled `ready`. It names the tests that define "done".
3. Commit those tests first, failing, then make them pass.
4. Run `just check`, then open a pull request.

Changes to safety-critical code need the maintainer's review. Report security issues privately; see [`SECURITY.md`](SECURITY.md).

Design docs: [product brief](docs/00-product-brief.md) · [system design](docs/01-system-design.md) · [security model](docs/02-security-model.md) · [build plan](docs/03-build-plan.md) · [test plan](docs/04-test-plan.md)

## Acknowledgments

- [Handy](https://github.com/cjpais/Handy) by CJ Pais, the model for this project's candor and forkability
- [Tauri](https://tauri.app) and the [Agent Client Protocol](https://agentclientprotocol.com)
- [Emil Kowalski](https://github.com/emilkowalski)'s [skills](https://github.com/emilkowalski/skills) (MIT), vendored in [`.claude/skills/`](.claude/skills/)

## License

MIT. See [LICENSE](LICENSE). The license covers the code. The Corral name, logo and visual identity, including the glass corral and the 8-bit corral, are not open source; forks are welcome under their own name and look.
