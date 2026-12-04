# Getting started

Corral keeps your AI agents on your Mac's desktop. Each agent is a drop in the corral, a glass shape at the bottom of your screen. You give agents tasks, watch them work, and approve anything risky before it happens.

Corral is free. It needs **macOS 26 or later on a Mac with Apple silicon**.

## Install

With [Homebrew](https://brew.sh):

```
brew install --cask acaspx/corral/corral
```

Or download `Corral-<version>-macos-arm64.dmg` from the [latest release](https://github.com/acaspx/Corral-howdy/releases/latest), open it, and drag Corral to Applications. Every release is signed and notarized by Apple. To check a download yourself, see [Checking a download](../08-releasing.md#checking-a-download).

## The first launch

The first time Corral opens, it walks you through adding an agent:

1. **Pick an agent:** Grok, Claude, Muse Spark, GPT or Claude Code, or add a custom agent.
2. **Connect it.** Paste an API key from the provider's site; Corral links to the right page. For GPT you can use your ChatGPT Plus or Pro plan instead: choose **Continue with ChatGPT** and sign in in your browser. Claude Code runs on your Anthropic key.
3. **Give it a first task.** Corral suggests one, and you can change it. Then watch the agent work in the corral.

You can skip this and add agents later in the main window. To open the main window, click Corral's icon in the Dock.

## Keys

- A key is checked with its provider before it's saved, and Corral tells you if a key belongs to another provider.
- Keys are kept only in your Mac's Keychain. The main window shows at most a key's last 4 characters.
- Each provider's own site is where you make, limit and revoke keys. A key with a spending limit at the provider is a good backstop to Corral's own limits.

## Next

- [The corral](the-corral.md): giving tasks, the cards, and stopping agents
- [Checkpoints](checkpoints.md): what asks first, and how to answer
- [Spend limits](spend.md): what an agent may spend
