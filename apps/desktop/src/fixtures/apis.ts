/**
 * Fake core APIs for the stories (M4 item 7): each component takes its API as a prop, so a
 * story is one component, a fake that answers the way the core would in that state, and no
 * Tauri. The trace viewer's runs come from real event streams (traces.json, written by
 * src-tauri/tests/story_fixtures.rs from runs played through the supervisor and the store).
 */
import type { AgentEditorApi, AgentEditorView } from "../agentEditorApi";
import type {
  AgentPolicyView,
  Connected,
  CorralSettingsView,
  KeyStatus,
  PolicyClassView,
  Provider,
  ProviderToolsView,
  RunListItem,
  RunTrace,
} from "../bindings";
import type { ChatGptApi, ChatGptStatus } from "../chatgptApi";
import type { ClaudeCodeApi, ClaudeCodeStatus } from "../claudeCodeApi";
import type {
  CustomAgentsApi,
  CustomAgentView,
  ManifestPreview,
} from "../customAgentsApi";
import type {
  McpAgentView,
  McpApi,
  McpRemoteView,
  McpServerView,
} from "../mcpServersApi";
import type { CorralSettingsApi } from "../corralSettingsApi";
import type { KeyApi } from "../keys";
import type {
  FirstAgent,
  OnboardingApi,
  OnboardingStatus,
} from "../onboardingApi";
import type { UpdatesApi, UpdateView } from "../updatesApi";
import type { PolicyApi } from "../policyApi";
import type { ProviderToolsApi } from "../providerToolsApi";
import type { TracesApi } from "../tracesApi";
import recorded from "./traces.json";

/** A promise that never settles: the component stays loading. */
export function never<T>(): Promise<T> {
  return new Promise<T>(() => {});
}

// ---- Keys -----------------------------------------------------------------------------------

const PROVIDERS: Provider[] = ["xai", "openai", "anthropic", "meta"];

export function keyApi(
  connected: Partial<Record<Provider, string>> = {},
  over: Partial<KeyApi> = {},
): KeyApi {
  const status = (provider: Provider): KeyStatus => ({
    provider,
    configured: connected[provider] !== undefined,
    last4: connected[provider] ?? null,
  });
  return {
    status: async (provider) => status(provider),
    identify: async (key) =>
      key.startsWith("xai-")
        ? "xai"
        : key.startsWith("sk-ant-")
          ? "anthropic"
          : null,
    connect: async (provider, key): Promise<Connected> => ({
      status: { provider, configured: true, last4: key.slice(-4) },
      checked: true,
    }),
    remove: async (provider) => ({ provider, configured: false, last4: null }),
    ...over,
  };
}

export const allProviders = PROVIDERS;

// ---- Provider tools -------------------------------------------------------------------------

export function toolsView(
  on = false,
  over: Partial<ProviderToolsView> = {},
): ProviderToolsView {
  return {
    choices: [
      {
        agent: "grok",
        agentName: "Grok",
        tool: "web_search",
        runsOn: "xAI",
        costMicroUsd: 5_000,
        perTurn: 5,
        on,
      },
      {
        agent: "claude",
        agentName: "Claude",
        tool: "web_search",
        runsOn: "Anthropic",
        costMicroUsd: 10_000,
        perTurn: 5,
        on: false,
      },
    ],
    problem: null,
    ...over,
  };
}

export function toolsApi(
  view: ProviderToolsView = toolsView(),
): ProviderToolsApi {
  let current = view;
  return {
    list: async () => current,
    set: async (agent, tool, on) => {
      current = {
        ...current,
        choices: current.choices.map((c) =>
          c.agent === agent && c.tool === tool ? { ...c, on } : c,
        ),
      };
      return current;
    },
  };
}

// ---- Corral settings ------------------------------------------------------------------------

export function corralView(
  over: Partial<CorralSettingsView> = {},
): CorralSettingsView {
  return {
    agents: [
      { id: "grok", name: "Grok", shown: true },
      { id: "claude", name: "Claude", shown: true },
      { id: "gpt", name: "GPT", shown: true },
      { id: "muse-spark", name: "Muse Spark", shown: true },
    ],
    keepFixed: false,
    needsChoice: false,
    maxShown: 8,
    ...over,
  };
}

/** Nine linked agents: the corral holds eight, so it asks which to show. */
export function crowdedCorral(): CorralSettingsView {
  const names = [
    "Grok",
    "Claude",
    "GPT",
    "Muse Spark",
    "Notes",
    "Mail",
    "Calendar",
    "Files",
    "Music",
  ];
  return corralView({
    agents: names.map((name, i) => ({
      id: name.toLowerCase().replace(" ", "-"),
      name,
      shown: i < 8,
    })),
    needsChoice: true,
  });
}

export function corralApi(
  view: CorralSettingsView = corralView(),
): CorralSettingsApi {
  let current = view;
  return {
    load: async () => current,
    choose: async (ids) => {
      current = {
        ...current,
        needsChoice: false,
        agents: current.agents.map((a) => ({
          ...a,
          shown: ids.includes(a.id),
        })),
      };
      return current;
    },
    keepFixed: async (keep) => {
      current = { ...current, keepFixed: keep };
      return current;
    },
  };
}

// ---- Policies -------------------------------------------------------------------------------

const cls = (over: Partial<PolicyClassView>): PolicyClassView => ({
  class: "write.local",
  title: "Changing a file in its folder",
  rule: "ask",
  origin: "default",
  default: "ask",
  ceiling: "allow",
  own: null,
  editable: true,
  ...over,
});

export function policyView(
  over: Partial<AgentPolicyView> = {},
): AgentPolicyView {
  return {
    agent: "grok",
    agentName: "Grok",
    classes: [
      cls({
        class: "read.local",
        title: "Reading a file in its folder",
        rule: "allow",
        default: "allow",
      }),
      cls({}),
      cls({ class: "delete.local", title: "Deleting a file in its folder" }),
      cls({ class: "net.read", title: "Reading a web page", rule: "ask" }),
      cls({
        class: "comms.send",
        title: "Sending a message or email",
        ceiling: "ask",
      }),
      cls({ class: "money.spend", title: "Spending money", ceiling: "ask" }),
      cls({
        class: "provider_tools",
        title: "A tool on the provider's servers",
        rule: "deny",
        default: "deny",
        editable: false,
      }),
      cls({
        class: "unknown",
        title: "An action Corral doesn't know",
        rule: "deny",
        origin: "fixed",
        default: "deny",
        ceiling: "deny",
        editable: false,
      }),
    ],
    netAllow: ["*.wikipedia.org"],
    checkpointTimeout: "30m",
    onTimeout: "deny",
    loopLimit: 5,
    problem: null,
    ...over,
  };
}

/** Grok with its own rules: writes allowed, sending blocked. */
export function customizedPolicy(): AgentPolicyView {
  const base = policyView();
  return {
    ...base,
    classes: base.classes.map((c) =>
      c.class === "write.local"
        ? { ...c, rule: "allow", origin: "agent", own: "allow" }
        : c.class === "comms.send"
          ? { ...c, rule: "deny", origin: "agent", own: "deny" }
          : c,
    ),
    netAllow: ["*.wikipedia.org", "arxiv.org"],
    onTimeout: "cancelRun",
    loopLimit: 8,
  };
}

export function policyApi(
  views: AgentPolicyView[] = [policyView()],
  over: Partial<PolicyApi> = {},
): PolicyApi {
  return {
    list: async () => views,
    save: async (agent) => views.find((v) => v.agent === agent) ?? policyView(),
    ...over,
  };
}

// ---- Agents ---------------------------------------------------------------------------------

export function agentView(
  over: Partial<AgentEditorView> = {},
): AgentEditorView {
  return {
    agent: "claude",
    name: "Claude",
    catalogName: "Claude",
    folder: "~/Corral/Claude",
    models: [
      {
        id: "claude-sonnet-5-5",
        name: "Claude Sonnet 5.5",
        price: "$2.00 in and $10.00 out per million tokens",
      },
      {
        id: "claude-opus-5-5",
        name: "Claude Opus 5.5",
        price: "$4.00 in and $20.00 out per million tokens",
      },
      {
        id: "claude-haiku-5-5",
        name: "Claude Haiku 5.5",
        price:
          "$0.10 in and $0.50 out per million tokens; $0.50 and $2.50 from 100,001 prompt tokens",
      },
    ],
    model: "claude-sonnet-5-5",
    monthlyCapMicroUsd: null,
    defaultCapMicroUsd: 25_000_000,
    maxCapMicroUsd: 100_000_000,
    spentMicroUsd: 3_420_000,
    problem: null,
    ...over,
  };
}

export function gptView(): AgentEditorView {
  return agentView({
    agent: "gpt",
    name: "GPT",
    catalogName: "GPT",
    folder: "~/Corral/GPT",
    models: [],
    model: null,
    spentMicroUsd: 0,
  });
}

/** GPT on the ChatGPT plan (TP-SUB-08): the plan's models, no prices, no dollar cap. */
export function gptOnPlanView(
  over: Partial<AgentEditorView> = {},
): AgentEditorView {
  return {
    ...gptView(),
    models: [
      { id: "gpt-5-5", name: "GPT-5.5", price: "Uses your ChatGPT plan" },
      {
        id: "gpt-5-5-thinking",
        name: "GPT-5.5 Thinking",
        price: "Uses your ChatGPT plan",
      },
      {
        id: "gpt-5-5-mini",
        name: "GPT-5.5 mini",
        price: "Uses your ChatGPT plan",
      },
    ],
    model: "gpt-5-5",
    chatgptPlan: { state: "signedIn" },
    ...over,
  };
}

export function agentApi(
  views: AgentEditorView[] = [agentView(), gptView()],
  over: Partial<AgentEditorApi> = {},
): AgentEditorApi {
  return {
    list: async () => views,
    save: async (agent, edit) => {
      const view = views.find((v) => v.agent === agent) ?? agentView();
      const name = edit.name ?? view.catalogName;
      return {
        ...view,
        name,
        folder: `~/Corral/${name}`,
        model: edit.model,
        monthlyCapMicroUsd: edit.monthlyCapMicroUsd,
      };
    },
    ...over,
  };
}

// ---- Traces ---------------------------------------------------------------------------------

/** Runs played by the FakeAdapter through the supervisor into the store, as the core reads them. */
export const fixtureRuns = recorded.runs as RunListItem[];
const fixtureTraces = recorded.traces as Record<string, RunTrace>;

export function tracesApi(
  runs: RunListItem[] = fixtureRuns,
  {
    open = null,
    over = {},
  }: { open?: string | null; over?: Partial<TracesApi> } = {},
): TracesApi {
  let toOpen = open;
  return {
    runs: async () => runs,
    trace: async (runId) => {
      const trace = fixtureTraces[runId];
      if (!trace) throw `No run ${runId}`;
      return trace;
    },
    copy: async () => {},
    takeOpenRun: async () => {
      const run = toOpen;
      toOpen = null;
      return run;
    },
    ...over,
  };
}

// ---- ChatGPT plan ---------------------------------------------------------------------------

export const planSignedOut: ChatGptStatus = {
  signedIn: false,
  email: null,
  showWelcome: false,
};
export const planSignedIn: ChatGptStatus = {
  signedIn: true,
  email: "anton@example.test",
  showWelcome: false,
};

/** The ChatGPT plan's sign-in, starting at `status`; signing in succeeds as `after`. */
export function planApi(
  status: ChatGptStatus = planSignedOut,
  over: Partial<ChatGptApi> = {},
  after: ChatGptStatus = { ...planSignedIn, showWelcome: true },
): ChatGptApi {
  return {
    status: async () => status,
    signIn: async () => after,
    cancel: async () => {},
    signOut: async () => ({ revoked: true, status: planSignedOut }),
    welcomed: async () => planSignedIn,
    manageUsage: async () => {},
    ...over,
  };
}

// ---- Claude Code ----------------------------------------------------------------------------

export const claudeCodeGaps = [
  "Claude Code reads, searches and lists your files without asking.",
  "An edit or command you approve is carried out by Claude Code itself, not in Corral's sandbox or terminal.",
  "Its web searches and fetches are made by Claude Code itself.",
  "A project's own .claude settings can pre-approve some of its tools.",
  "Corral stops a task once what Claude Code reports it has spent crosses a cap. It reports as it works, so a task can go a little past a cap first. Keep a spend limit on your Anthropic key in the Claude Console.",
];

export const claudeCodeAdapter = "/opt/homebrew/bin/claude-agent-acp";

/** Claude Code not added, with nothing found. */
export function claudeCodeStatus(
  over: Partial<ClaudeCodeStatus> = {},
): ClaudeCodeStatus {
  return {
    added: null,
    found: [],
    keyConnected: true,
    install: "npm install -g @agentclientprotocol/claude-agent-acp",
    gaps: claudeCodeGaps,
    problem: null,
    ...over,
  };
}

/** Claude Code added from Homebrew's folder. */
export function claudeCodeAdded(
  over: Partial<ClaudeCodeStatus> = {},
): ClaudeCodeStatus {
  return claudeCodeStatus({
    added: {
      program: claudeCodeAdapter,
      sha256:
        "3f9a1c0be47d22f8a6c1e5b0d9f47a2c81e6b3d5f0a9c4e7b2d8f1a6c3e5b7d9",
    },
    found: [claudeCodeAdapter],
    ...over,
  });
}

/** Claude Code's commands, starting at `status`; adding succeeds as added. */
export function claudeCodeApi(
  status: ClaudeCodeStatus = claudeCodeStatus(),
  over: Partial<ClaudeCodeApi> = {},
): ClaudeCodeApi {
  return {
    status: async () => status,
    add: async (program) =>
      claudeCodeAdded({
        added: { program, sha256: claudeCodeAdded().added?.sha256 ?? "" },
      }),
    remove: async () => claudeCodeStatus({ found: status.found }),
    ...over,
  };
}

// ---- MCP servers ----------------------------------------------------------------------------

/** Grok's notes server, running, one tool allowed and one at the default. */
export function mcpServer(over: Partial<McpServerView> = {}): McpServerView {
  return {
    name: "notes",
    program: "/usr/local/bin/notes-mcp",
    args: ["--stdio"],
    secrets: ["NOTES_TOKEN"],
    trusted: false,
    running: true,
    problem: null,
    tools: [
      {
        id: "notes/search",
        name: "search",
        description: "Search your notes by words in their title or text.",
        readOnlyHint: true,
        own: "allow",
        rule: "allow",
        default: "ask",
      },
      {
        id: "notes/create_note",
        name: "create_note",
        description: "Create a note with a title and text.",
        readOnlyHint: null,
        own: null,
        rule: "ask",
        default: "ask",
      },
    ],
    ...over,
  };
}

/** A remote server, connected, with a token in the Keychain and one tool. */
export function mcpRemote(over: Partial<McpRemoteView> = {}): McpRemoteView {
  return {
    name: "docs",
    url: "https://mcp.example.com/mcp",
    hasToken: true,
    signedIn: false,
    trusted: false,
    running: true,
    problem: null,
    tools: [
      {
        id: "docs/lookup",
        name: "lookup",
        description: "Look up a page in the team's docs.",
        readOnlyHint: true,
        own: null,
        rule: "ask",
        default: "ask",
      },
    ],
    ...over,
  };
}

/** Grok with `servers` and `remotes`, Claude and GPT with none. */
export function mcpViews(
  servers: McpServerView[] = [mcpServer()],
  problem: string | null = null,
  remotes: McpRemoteView[] = [],
): McpAgentView[] {
  return [
    { agent: "grok", agentName: "Grok", servers, remotes, problem },
    {
      agent: "claude",
      agentName: "Claude",
      servers: [],
      remotes: [],
      problem: null,
    },
    { agent: "gpt", agentName: "GPT", servers: [], remotes: [], problem: null },
  ];
}

/** The MCP commands over `views`; every change answers with them as they are. */
export function mcpApi(
  views: McpAgentView[] = mcpViews(),
  over: Partial<McpApi> = {},
): McpApi {
  return {
    list: async () => views,
    add: async () => views,
    addRemote: async () => views,
    signIn: async () => views,
    signOut: async () => views,
    remove: async () => views,
    approve: async () => views,
    setRule: async () => views,
    setTrusted: async () => views,
    ...over,
  };
}

// ---- Imported agents ------------------------------------------------------------------------

/** Scout, imported from a manifest: an Anthropic researcher with one MCP server. */
export function customAgent(
  over: Partial<CustomAgentView> = {},
): CustomAgentView {
  return {
    agent: "custom-scout",
    name: "Scout",
    provider: "Anthropic",
    model: "claude-haiku-5-5",
    persona: "You research topics and return cited summaries.",
    items: [
      { text: "Runs on Anthropic, model claude-haiku-5-5", change: "added" },
      { text: "Writes files in its folder without asking", change: "wider" },
      {
        text: "Launches MCP server notes: /opt/homebrew/bin/notes-mcp",
        change: "added",
      },
      { text: "Spends up to $0.05 a run", change: "added" },
    ],
    servers: [
      {
        name: "notes",
        program: "/opt/homebrew/bin/notes-mcp",
        sha256:
          "9c2e4f1a7b3d5e8c0a6f2b4d9e1c7a3f5b8d0e2c4a6f8b1d3e5c7a9f0b2d4e6c",
      },
    ],
    hasIcon: true,
    keyConnected: true,
    ...over,
  };
}

/** What importing Scout's manifest would add. */
export function manifestPreview(
  over: Partial<ManifestPreview> = {},
): ManifestPreview {
  const scout = customAgent();
  return {
    ticket: "preview-1",
    agent: scout.agent,
    name: scout.name,
    provider: scout.provider,
    model: scout.model,
    persona: scout.persona,
    replaces: false,
    widens: true,
    items: scout.items,
    servers: scout.servers,
    hasIcon: true,
    missingSecrets: [],
    notes: [],
    ...over,
  };
}

/** The imported agents' commands, starting with `agents`; choosing gives `preview`. */
export function customAgentsApi(
  agents: CustomAgentView[] = [],
  preview: ManifestPreview | null = manifestPreview(),
  over: Partial<CustomAgentsApi> = {},
): CustomAgentsApi {
  return {
    list: async () => agents,
    choose: async () => preview,
    import: async () => [customAgent()],
    remove: async (agent) => agents.filter((a) => a.agent !== agent),
    ...over,
  };
}

// ---- Onboarding -----------------------------------------------------------------------------

export const grokFirst: FirstAgent = { agent: "grok", name: "Grok" };

/** Onboarding, starting at `status`; each call returns what the core would. */
export function onboardingApi(
  status: OnboardingStatus = { done: false, agents: [] },
  over: Partial<OnboardingApi> = {},
): OnboardingApi {
  return {
    status: async () => status,
    finish: async () => ({ ...status, done: true }),
    firstTask: async () => ({ ...status, done: true }),
    openKeyPage: async () => {},
    ...over,
  };
}

// ---- Updates --------------------------------------------------------------------------------

export const upToDate: UpdateView = {
  current: "0.1.0",
  enabled: true,
  beta: false,
  available: null,
  checkedAtMs: 1_794_744_000_000,
  error: null,
  working: 0,
  canInstall: false,
};

export const updateOut: UpdateView = {
  ...upToDate,
  available: {
    version: "0.2.0",
    notes:
      "Shortcuts: Open Corral, Stop all agents and Get an agent's status.\nThe corral can live on any display.",
  },
  canInstall: true,
};

/** Updates, starting at `view`; each call returns what the core would. */
export function updatesApi(
  view: UpdateView = upToDate,
  over: Partial<UpdatesApi> = {},
): UpdatesApi {
  return {
    status: async () => view,
    check: async () => view,
    setBeta: async (on) => ({ ...view, beta: on }),
    install: async () => {},
    ...over,
  };
}
