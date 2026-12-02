import { useId, useState } from "react";
import { ChatGptPlan } from "./ChatGptPlan";
import { chatgptApi as defaultPlanApi, type ChatGptApi } from "./chatgptApi";
import { ClaudeCode } from "./ClaudeCode";
import { claudeCodeApi as defaultClaudeCodeApi, type ClaudeCodeApi } from "./claudeCodeApi";
import { CorralSettings } from "./CorralSettings";
import { CustomAgents } from "./CustomAgents";
import { customAgentsApi as defaultCustomApi, type CustomAgentsApi } from "./customAgentsApi";
import { corralSettingsApi as defaultCorralApi, type CorralSettingsApi } from "./corralSettingsApi";
import { KeyIntake } from "./KeyIntake";
import { McpServers } from "./McpServers";
import { mcpApi as defaultMcpApi, type McpApi } from "./mcpServersApi";
import { keyApi as defaultKeyApi, type KeyApi } from "./keys";
import { PolicyEditor } from "./PolicyEditor";
import { policyApi as defaultPolicyApi, type PolicyApi } from "./policyApi";
import { AgentEditor } from "./AgentEditor";
import { agentEditorApi as defaultAgentApi, type AgentEditorApi } from "./agentEditorApi";
import { providerToolsApi as defaultToolsApi, type ProviderToolsApi } from "./providerToolsApi";
import { TraceViewer } from "./TraceViewer";
import { tracesApi as defaultTracesApi, type TracesApi } from "./tracesApi";

/**
 * The main window: Corral's deep-work surface (traces, agent and policy editors, spend, settings),
 * built with Glaze (ADR-016). The corral, hover cards and trace tree are native Swift
 * (docs/07-brand-and-corral-surface.md). Spend arrives in M4.
 */
export function App({
  keyApi = defaultKeyApi,
  toolsApi = defaultToolsApi,
  tracesApi = defaultTracesApi,
  corralApi = defaultCorralApi,
  policyApi = defaultPolicyApi,
  agentApi = defaultAgentApi,
  planApi = defaultPlanApi,
  claudeCodeApi = defaultClaudeCodeApi,
  mcpApi = defaultMcpApi,
  customApi = defaultCustomApi,
}: {
  keyApi?: KeyApi;
  toolsApi?: ProviderToolsApi;
  tracesApi?: TracesApi;
  corralApi?: CorralSettingsApi;
  policyApi?: PolicyApi;
  agentApi?: AgentEditorApi;
  planApi?: ChatGptApi;
  claudeCodeApi?: ClaudeCodeApi;
  mcpApi?: McpApi;
  customApi?: CustomAgentsApi;
}) {
  const [planChanges, setPlanChanges] = useState(0);
  return (
    <main className="mx-auto flex w-full max-w-3xl flex-col gap-10 px-6 py-10">
      <header className="flex flex-col gap-1">
        <h1 className="type-title">Corral</h1>
        <p className="type-body text-text-2">
          Your agents live in the corral at the bottom of your screen. This window is for the details.
        </p>
      </header>
      <KeyIntake api={keyApi} />
      <ChatGptPlan api={planApi} onChange={() => setPlanChanges((n) => n + 1)} />
      <ClaudeCode api={claudeCodeApi} />
      {/* After a sign-in or sign-out the agents load again, so GPT's models are the plan's. */}
      <AgentEditor key={planChanges} api={agentApi} toolsApi={toolsApi} />
      <CustomAgents api={customApi} />
      <PolicyEditor api={policyApi} />
      <McpServers api={mcpApi} />
      <CorralSettings api={corralApi} />
      <TraceViewer api={tracesApi} />
      <Spend />
      <p className="type-caption text-text-2" role="status">
        Walking skeleton: connect a key and its agent joins the corral; Grok, Claude and Muse Spark
        take tasks on their keys, and GPT on a ChatGPT plan. Right-click the corral to place it, add
        linked apps, or stop all agents.
      </p>
    </main>
  );
}

/** Spend arrives in M4: what each agent has cost, against its limits. */
function Spend() {
  const headingId = useId();
  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-1">
      <h2 id={headingId} className="type-heading">
        Spend
      </h2>
      <p className="type-body-sm text-text-2">What each agent has cost, against its limits.</p>
    </section>
  );
}
