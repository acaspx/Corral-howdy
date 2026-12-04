# The corral

The corral sits at the bottom of your screen. Its shape is its headcount: one agent is a circle, two a dumbbell, three a triangle, and so on up to eight. With more than eight agents, choose which show in the main window's **Corral** section; the others stay connected.

## Giving a task

- **Click a drop**, then type in its card's task field and press Return.
- **Open the prompt bar** with ⌃⌥Space, a double-click on the corral, or by dragging a drop upward. Name one agent, several, or all of them.

An agent stays in the corral while it works. A working drop wears a turning ring, and a column of cards rises above it showing its task and current step.

## Its card

Hover over a drop to see what it's doing, how far along it is, how long it's taken and what it has spent. Click to pin the card open. What the card offers depends on the agent's state:

| State | The card offers |
|---|---|
| Idle | New task, Settings |
| Working | Pause (for agents that can stop at a safe point), Stop, Trace |
| Paused | Resume, Stop, Trace |
| Needs you | Approve, Deny, Edit, Trace |
| Done | Send back, New task, Trace |
| Error | Retry, Send back, Trace |

On a done card you can ask a follow-up, and the agent keeps what it was doing in mind. **Send back** closes the task.

## Traces

**Trace** opens the run in the main window: every model call, tool call, checkpoint and result, in order. You can show only the tool calls, or copy the run's events.

## Stopping

- **Stop** on an agent's card stops that agent.
- **Stop all agents**, in the corral's right-click menu, stops every agent that's working or waiting on you. It's also an action in Shortcuts.

## The right-click menu

- **Where the corral sits:** on the desktop (the default, behind your windows), or above other windows.
- **Show the corral on:** follow the menu bar, or a display you pick. If that display is unplugged, the corral moves to the menu bar's display until it's back.
- **Linked apps:** Muse and your dot. Corral can't control these apps, but you can keep them in the corral and set their status yourself, so you can see them alongside your other agents.
- **Stop all agents**, and the shortcuts for the prompt bar and for talking.
