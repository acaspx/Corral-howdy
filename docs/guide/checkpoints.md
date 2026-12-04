# Checkpoints

Anything that leaves your Mac, changes your files or spends money asks you first. Out of the box, no agent can send, post, buy, delete or run a command without asking.

When an agent reaches one of these, it waits. Its drop pulses, and its card shows the exact action: what it will do, where, and with what. Corral writes that part of the card itself, never the agent, so the action shown is the one that will run.

## Answering

- **Approve** lets that one action run. **Deny** stops it, and you can add a note saying why.
- **Allow for this run** lets the same kind of action through for the rest of the task, for normal-risk actions. For a high-risk action, such as sending a message, it covers only the same recipient, site or folder. Anything new asks again.
- **Higher risk needs more from you.** A high-risk action can be approved only from a pinned card, after any shortened detail is shown in full. A critical one needs Touch ID, or your Mac's password where Touch ID can't be used.
- **No accidental clicks.** Hovering never approves. A card's buttons ignore clicks for a moment after it appears.

## After an agent reads the web

Once an agent has read something it can't trust, such as a web page or a tool's answer, every send or post asks again for the rest of that task, even to a recipient you allowed earlier. The checkpoint names what it read. This is how Corral stops a page from telling an agent to send your data out.

## Voice

You can approve by voice, but voice can never approve a high- or critical-risk action.

## What Corral can't see

Corral gates every action that goes through it. Some agents also do things on their own servers, or inside the app they come from. Before you add such an agent, Corral lists what it can't see or stop, and the main window keeps showing that list. See the [security model](../02-security-model.md) for the full picture.
