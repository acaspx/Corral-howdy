// Generated from the Rust types by apps/desktop/src-tauri/src/bindings.rs (TP-IPC-06).
// Don't edit: change the Rust type, then run
//   CORRAL_WRITE_BINDINGS=1 cargo test -p corral-desktop --test bindings

export type Provider = "xai" | "openai" | "anthropic" | "meta";

export type KeyStatus = {
/**
 * The provider.
 */
provider: Provider,
/**
 * True when a key is stored.
 */
configured: boolean,
/**
 * Its last 4 characters, when there is one.
 */
last4: string | null, };

export type Connected = {
/**
 * The provider's key status.
 */
status: KeyStatus,
/**
 * Whether the provider accepted the key (`false`: there's no check for it yet).
 */
checked: boolean, };

export type ProviderTool = "web_search";

export type ProviderToolChoice = {
/**
 * The agent's ID, e.g. `claude`.
 */
agent: string,
/**
 * Its name, e.g. `Claude`.
 */
agentName: string,
/**
 * The tool.
 */
tool: ProviderTool,
/**
 * Whose servers it runs on, e.g. `Anthropic`.
 */
runsOn: string,
/**
 * What one use costs, in micro-USD. A JSON number: far below 2^53.
 */
costMicroUsd: number,
/**
 * The most uses in one turn.
 */
perTurn: number,
/**
 * Whether it's on.
 */
on: boolean, };

export type ProviderToolsView = {
/**
 * Each tool an agent can be given, in the catalog's order.
 */
choices: Array<ProviderToolChoice>,
/**
 * Why every tool is off despite the file, in plain words.
 */
problem: string | null, };

export type RunListItem = {
/**
 * The run.
 */
runId: string,
/**
 * Its agent's name, e.g. "Grok", or its ID when Corral doesn't know it.
 */
agentName: string,
/**
 * The prompt, cleaned and capped.
 */
prompt: string,
/**
 * When it was queued, in ms since the epoch.
 */
queuedMs: number,
/**
 * When it ended, if it has.
 */
endedMs: number | null,
/**
 * How it ended, or that it hasn't.
 */
outcome: RunListOutcome,
/**
 * What it cost, in micro-USD.
 */
costMicroUsd: number, };

export type RunListOutcome = "running" | "completed" | "failed" | "cancelled";

export type RunTrace = {
/**
 * The span tree.
 */
view: TraceView,
/**
 * The run's events, as the log holds them, indented.
 */
json: string, };

export type CorralSettingsView = {
/**
 * Every agent.
 */
agents: Array<CorralAgentChoice>,
/**
 * "Keep order fixed" is on.
 */
keepFixed: boolean,
/**
 * An agent was added to a full corral and the user hasn't chosen which 8 show.
 */
needsChoice: boolean,
/**
 * The most agents the corral shows.
 */
maxShown: number, };

export type CorralAgentChoice = {
/**
 * The agent.
 */
id: string,
/**
 * Its name, e.g. "Grok".
 */
name: string,
/**
 * Whether the corral shows it.
 */
shown: boolean, };

export type TraceView = {
/**
 * The run.
 */
runId: string,
/**
 * When its first event was logged, in ms since the epoch.
 */
startMs: number,
/**
 * When it ended, or none while it's going.
 */
endMs: number | null,
/**
 * Its spans.
 */
spans: Array<Span>, };

export type Span = {
/**
 * Unique in the run: `run`, `model-1`, `tool-<call>`, `checkpoint-<id>`, `mark-<n>`.
 */
id: string,
/**
 * The span it's under, or none for the run.
 */
parent: string | null,
/**
 * What it is.
 */
kind: SpanKind,
/**
 * Its name, e.g. "chat claude-sonnet-5-5".
 */
name: string,
/**
 * When it began, in ms since the epoch.
 */
startMs: number,
/**
 * When it ended, or none while it's open.
 */
endMs: number | null,
/**
 * How it went.
 */
status: SpanStatus,
/**
 * What the side panel shows, in order.
 */
attributes: Array<Attribute>, };

export type Attribute = {
/**
 * The label, e.g. "input tokens".
 */
key: string,
/**
 * The value, as text.
 */
value: string, };

export type SpanKind = "run" | "model" | "tool" | "checkpoint" | "mark";

export type SpanStatus = "running" | "ok" | "error" | "denied" | "cancelled";

export type AgentPolicyView = {
/**
 * The agent's ID, e.g. `grok`.
 */
agent: string,
/**
 * Its name, e.g. `Grok`.
 */
agentName: string,
/**
 * Every class, in the editor's order.
 */
classes: Array<PolicyClassView>,
/**
 * Domains `net.read` may reach without asking.
 */
netAllow: Array<string>,
/**
 * How long a checkpoint waits, like `30m`.
 */
checkpointTimeout: string,
/**
 * What happens when it isn't answered.
 */
onTimeout: TimeoutChoice,
/**
 * From this many identical calls in a run on, each asks.
 */
loopLimit: number,
/**
 * Why the saved policy can't be used, in plain words; the defaults are shown instead.
 */
problem: string | null, };

export type PolicyClassView = {
/**
 * The class as the policy names it, e.g. `write.local`.
 */
class: string,
/**
 * What it does, e.g. `Changing a file in its folder`.
 */
title: string,
/**
 * What the policy decides.
 */
rule: RuleChoice,
/**
 * Why.
 */
origin: RuleOrigin,
/**
 * What it would be without the agent's own rule.
 */
default: RuleChoice,
/**
 * The most any agent may have.
 */
ceiling: RuleChoice,
/**
 * The agent's own rule, if it has one.
 */
own: RuleChoice | null,
/**
 * Whether the editor changes it.
 */
editable: boolean, };

export type AgentPolicyEdit = {
/**
 * Rules to set or clear; the others stay.
 */
rules: Array<PolicyRuleChange>,
/**
 * Domains `net.read` may reach without asking.
 */
netAllow: Array<string>,
/**
 * Like `30m`, `90s` or `2h`.
 */
checkpointTimeout: string,
/**
 * What an unanswered checkpoint does.
 */
onTimeout: TimeoutChoice,
/**
 * From this many identical calls in a run on, each asks.
 */
loopLimit: number, };

export type PolicyRuleChange = {
/**
 * The class as the policy names it.
 */
class: string,
/**
 * Its new rule; `null` goes back to the default.
 */
rule: RuleChoice | null, };

export type RuleChoice = "deny" | "ask" | "allow";

export type RuleOrigin = "default" | "agent" | "ceiling" | "fixed";

export type TimeoutChoice = "deny" | "cancelRun";

export type AgentEditorView = {
/**
 * The agent's ID, e.g. `claude`.
 */
agent: string,
/**
 * Its name now.
 */
name: string,
/**
 * Its catalog name, which an empty name goes back to.
 */
catalogName: string,
/**
 * Its folder, like `~/Corral/Claude`.
 */
folder: string,
/**
 * The models it can be given, its default first; none for an agent Corral can't run yet.
 */
models: Array<ModelView>,
/**
 * Its model.
 */
model: string | null,
/**
 * Its own monthly cap, or `null` for the default.
 */
monthlyCapMicroUsd: number | null,
/**
 * The default monthly cap.
 */
defaultCapMicroUsd: number,
/**
 * The most a cap can be: the cap for all agents together.
 */
maxCapMicroUsd: number,
/**
 * What it spent this month, once the corral is running.
 */
spentMicroUsd: number | null,
/**
 * Why its saved settings or name can't be used, in plain words.
 */
problem: string | null,
/**
 * Set for an agent that runs on the user's ChatGPT plan (GPT): its models are the plan's,
 * and it has no dollar cap or spend to show.
 */
chatgptPlan?: PlanState, };

export type ModelView = {
/**
 * The model ID the provider's API takes.
 */
id: string,
/**
 * Its name.
 */
name: string,
/**
 * Its list price, in words.
 */
price: string, };

export type PlanState = { "state": "signedOut" } | { "state": "signedIn" } | { "state": "unavailable",
/**
 * Why, in plain words.
 */
message: string, };

export type AgentEdit = {
/**
 * Its name; `null` or blank goes back to its catalog name.
 */
name: string | null,
/**
 * Its model; `null` is its default.
 */
model: string | null,
/**
 * Its own monthly cap; `null` is the default.
 */
monthlyCapMicroUsd: number | null, };

export type ChatGptStatus = {
/**
 * Signed in now.
 */
signedIn: boolean,
/**
 * The account's email, while signed in.
 */
email: string | null,
/**
 * Show the one-time welcome (after the first sign-in, until Got it).
 */
showWelcome: boolean, };

export type ChatGptSignedOut = {
/**
 * False when ChatGPT didn't confirm the revocation; the tokens are gone from this Mac anyway.
 */
revoked: boolean,
/**
 * The status after.
 */
status: ChatGptStatus, };

export type ClaudeCodeStatus = {
/**
 * The adapter added, if any.
 */
added: ClaudeCodeAdded | null,
/**
 * Adapters found where npm puts them, to offer.
 */
found: Array<string>,
/**
 * Whether the Anthropic key it runs on is connected.
 */
keyConnected: boolean,
/**
 * How to install the adapter.
 */
install: string,
/**
 * What Corral can't see or stop for it.
 */
gaps: Array<string>,
/**
 * Why the saved setup couldn't be read, if it couldn't.
 */
problem: string | null, };

export type ClaudeCodeAdded = {
/**
 * Its path as installed.
 */
program: string,
/**
 * Its SHA-256, lowercase hex.
 */
sha256: string, };

export type McpAgentView = {
/**
 * The agent's ID.
 */
agent: string,
/**
 * Its name.
 */
agentName: string,
/**
 * Its servers on this Mac, in the list's order.
 */
servers: Array<McpServerView>,
/**
 * Its remote servers, in the list's order.
 */
remotes: Array<McpRemoteView>,
/**
 * Why its list can't be used, if it can't.
 */
problem: string | null, };

export type McpServerView = {
/**
 * Its name.
 */
name: string,
/**
 * Its program, by full path.
 */
program: string,
/**
 * Its arguments.
 */
args: Array<string>,
/**
 * The variables its secrets go in. Never their values.
 */
secrets: Array<string>,
/**
 * Whether its output is trusted (it doesn't taint the run).
 */
trusted: boolean,
/**
 * Whether it's running.
 */
running: boolean,
/**
 * Why it didn't start, if it didn't (a changed program says so).
 */
problem: string | null,
/**
 * Its tools while it runs.
 */
tools: Array<McpToolView>, };

export type McpRemoteView = {
/**
 * Its name.
 */
name: string,
/**
 * Its address: the only place its token is sent.
 */
url: string,
/**
 * Whether it has a token in the Keychain. Never the token.
 */
hasToken: boolean,
/**
 * Whether it's signed in (its sign-in is in the Keychain). Never a token.
 */
signedIn: boolean,
/**
 * Whether its output is trusted (it doesn't taint the run).
 */
trusted: boolean,
/**
 * Whether it's connected.
 */
running: boolean,
/**
 * Why it didn't connect, if it didn't.
 */
problem: string | null,
/**
 * Its tools while it's connected.
 */
tools: Array<McpToolView>, };

export type McpRemoteForm = {
/**
 * Its name: 1 to 64 of a-z, 0-9, - and _.
 */
name: string,
/**
 * Its address: HTTPS, or plain HTTP only to this Mac.
 */
url: string,
/**
 * Its token, if it needs one: sent as a bearer token to `url` only, kept in the Keychain.
 */
token: string | null, };

export type McpToolView = {
/**
 * `<server>/<tool>`: the name its rule is saved under.
 */
id: string,
/**
 * Its title, or its name on the server.
 */
name: string,
/**
 * What the server says it does. Untrusted, cleaned.
 */
description: string,
/**
 * The server's `readOnlyHint`: a hint only, it decides nothing.
 */
readOnlyHint: boolean | null,
/**
 * The agent's own rule for it, if it has one.
 */
own: RuleChoice | null,
/**
 * What the policy does with a call to it.
 */
rule: RuleChoice,
/**
 * What it would do without the tool's own rule: the agent's `mcp.call` rule.
 */
default: RuleChoice, };

export type McpServerForm = {
/**
 * Its name: 1 to 64 of a-z, 0-9, - and _.
 */
name: string,
/**
 * Its program, by full path.
 */
program: string,
/**
 * Its arguments.
 */
args: Array<string>,
/**
 * Its secrets.
 */
secrets: Array<McpSecretEntry>, };

export type McpSecretEntry = {
/**
 * The variable, `UPPER_CASE`.
 */
var: string,
/**
 * The secret.
 */
value: string, };

export type CustomAgentView = {
/**
 * Its ID, `custom-<name>`.
 */
agent: string,
/**
 * Its name.
 */
name: string,
/**
 * Who runs its model.
 */
provider: string,
/**
 * Its model.
 */
model: string,
/**
 * What it's told it is.
 */
persona: string,
/**
 * What it can do against the defaults, line by line.
 */
items: Array<PreviewItem>,
/**
 * The programs it launches, as pinned at its import.
 */
servers: Array<PreviewServer>,
/**
 * Whether it has an icon.
 */
hasIcon: boolean,
/**
 * Whether its provider's key is connected, so it's in the corral.
 */
keyConnected: boolean, };

export type ManifestPreview = {
/**
 * Imports this preview, once.
 */
ticket: string,
/**
 * The agent's ID.
 */
agent: string,
/**
 * Its name.
 */
name: string,
/**
 * Who runs its model.
 */
provider: string,
/**
 * Its model.
 */
model: string,
/**
 * What it's told it is.
 */
persona: string,
/**
 * Whether it replaces an imported agent of the same name.
 */
replaces: boolean,
/**
 * Whether it lets the agent do anything more than before.
 */
widens: boolean,
/**
 * What it could do, line by line.
 */
items: Array<PreviewItem>,
/**
 * The programs it would launch.
 */
servers: Array<PreviewServer>,
/**
 * Whether its icon will be imported.
 */
hasIcon: boolean,
/**
 * The Keychain items its servers need that aren't there yet.
 */
missingSecrets: Array<string>,
/**
 * Anything else to know, in plain words.
 */
notes: Array<string>, };

export type PreviewItem = {
/**
 * What it is, in plain words.
 */
text: string,
/**
 * How it compares with before.
 */
change: ChangeView, };

export type PreviewServer = {
/**
 * Its name.
 */
name: string,
/**
 * Its program.
 */
program: string,
/**
 * The program's SHA-256 now, lowercase hex.
 */
sha256: string, };

export type ChangeView = "added" | "wider" | "narrower" | "unchanged" | "removed";

export type OnboardingStatus = {
/**
 * Onboarding is over: skipped, a first task sent, or a task run before.
 */
done: boolean,
/**
 * The corral's agents that take tasks, in the corral's order.
 */
agents: Array<FirstAgent>, };

export type FirstAgent = {
/**
 * Its ID, e.g. `grok`.
 */
agent: string,
/**
 * Its name now.
 */
name: string, };

export type UpdateView = {
/**
 * The version running now.
 */
current: string,
/**
 * Whether this build updates itself (it has the update key built in).
 */
enabled: boolean,
/**
 * Whether beta updates are on.
 */
beta: boolean,
/**
 * What the last check found, if anything.
 */
available: Found | null,
/**
 * When a check last worked, in ms since the epoch.
 */
checkedAtMs: number | null,
/**
 * Why the last check failed, or the settings couldn't be read or saved.
 */
error: string | null,
/**
 * Agents working now.
 */
working: number,
/**
 * Whether the update can install now: there is one, and no agent is working.
 */
canInstall: boolean, };

export type Found = {
/**
 * Its version.
 */
version: string,
/**
 * What changed.
 */
notes: string, };
