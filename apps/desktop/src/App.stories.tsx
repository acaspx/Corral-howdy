import type { Meta, StoryObj } from "@storybook/react-vite";
import { App } from "./App";
import {
  agentApi,
  claudeCodeAdded,
  claudeCodeApi,
  corralApi,
  customAgent,
  customAgentsApi,
  keyApi,
  mcpApi,
  mcpServer,
  mcpViews,
  onboardingApi,
  planApi,
  planSignedIn,
  policyApi,
  toolsApi,
  toolsView,
  tracesApi,
  updatesApi,
} from "./fixtures/apis";

// The whole main window, every section with its fixtures: what axe checks as a page, landmarks
// included (TP-A11Y-04), and what Tab walks through (TP-A11Y-05).
const meta = {
  title: "Main window/Everything",
  component: App,
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof App>;
export default meta;
type Story = StoryObj<typeof meta>;

/** Two keys connected, runs in the trace viewer, every section filled. */
export const MainWindow: Story = {
  args: {
    keyApi: keyApi({ xai: "7Qx2", anthropic: "Kd2r" }),
    toolsApi: toolsApi(toolsView(true)),
    tracesApi: tracesApi(),
    corralApi: corralApi(),
    policyApi: policyApi(),
    agentApi: agentApi(),
    planApi: planApi(planSignedIn),
    claudeCodeApi: claudeCodeApi(claudeCodeAdded()),
    mcpApi: mcpApi(mcpViews([mcpServer()])),
    customApi: customAgentsApi([customAgent()]),
    updatesApi: updatesApi(),
  },
};

/** A fresh install: no keys, no runs. */
export const FreshInstall: Story = {
  args: {
    keyApi: keyApi(),
    toolsApi: toolsApi(),
    tracesApi: tracesApi([]),
    corralApi: corralApi(),
    policyApi: policyApi(),
    agentApi: agentApi(),
    planApi: planApi(),
    claudeCodeApi: claudeCodeApi(),
    mcpApi: mcpApi(mcpViews([])),
    customApi: customAgentsApi(),
    updatesApi: updatesApi(),
  },
};

/** One agent's run open, its trace on show. */
export const RunOpen: Story = {
  args: { ...MainWindow.args, tracesApi: tracesApi(undefined, { open: "run-tidy" }) },
};

/** A first launch: the welcome flow instead of the settings (TP-ONB-10). */
export const FirstLaunch: Story = {
  args: { keyApi: keyApi(), onboardingApi: onboardingApi() },
};
