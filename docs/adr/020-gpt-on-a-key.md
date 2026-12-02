# ADR-020: GPT on an OpenAI API key through Corral's own loop, not the Agents API

Status: **Proposed** 2026-12-01 (owner's choice); accepted when the owner merges it.

## Context
M5 item 3 planned a `managed` adapter for OpenAI's Agents API (Spike S3, R4). That API runs
OpenAI's Codex harness: OpenAI drives the agent loop, keeps every session on its servers (no
zero-retention option), and makes its own model calls inside a turn. With no sandbox (the only
setup Corral would allow by default, R3 and R4), every action still comes back to Corral as a
function call. But the spend cap could only be checked at a tool call or between turns, and the
conversation would be stored at OpenAI.

Every other agent Corral runs itself is capped before each request is sent (SK-5, T9) and keeps
nothing at the provider (`store: false`). GPT ran only on a ChatGPT plan (ADR-017), so an OpenAI
API key gave the corral a drop that couldn't take tasks.

## Decision
- GPT runs on an OpenAI API key through Corral's own agent loop over the Responses API, the same
  loop as Grok and Muse Spark: function tools through the gate, the budget meter before every
  request, `store: false`.
- While a ChatGPT plan is signed in, GPT uses the plan, which is already paid for. Without it,
  GPT uses the key, at OpenAI's list prices for the models Corral offers, under its monthly cap.
  Each run goes by the sign-in as it is when the run starts.
- GPT keeps a model for each: the plan's (`model`) and the key's (`key_model`).
- No Agents API adapter. Revisit only if it gains per-request budget control and a way to keep
  sessions off OpenAI's servers, or if a feature only it has is wanted, with its gaps shown on the
  agent's card like Claude Code's (TP-ACP-16).

## Consequences
- An OpenAI key now makes GPT useful without a plan, and spends dollars.
- Imported agents can name `provider = "openai"`, on the key only.
- OpenAI's hosted sandboxes, hosted browser and harness features (compaction, subagents) aren't
  available in Corral. The `managed` row in the system design's adapter table is not built.
