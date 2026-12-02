import { invoke } from "@tauri-apps/api/core";
import type { FirstAgent, OnboardingStatus, Provider } from "./bindings";

/**
 * Onboarding (M8 item 4, TP-ONB-*): whether it's done, the corral's agents, the one first task
 * and each provider's key page. The core decides; this only asks
 * (apps/desktop/src-tauri/src/onboarding.rs).
 */
export type { FirstAgent, OnboardingStatus };

export interface OnboardingApi {
  status(): Promise<OnboardingStatus>;
  /** Skip the rest: onboarding is done for good. */
  finish(): Promise<OnboardingStatus>;
  /** The first task, once; after it, tasks go from the corral. */
  firstTask(agent: string, prompt: string): Promise<OnboardingStatus>;
  /** Opens the provider's key page in the browser. */
  openKeyPage(provider: Provider): Promise<void>;
}

export const onboardingApi: OnboardingApi = {
  status: () => invoke<OnboardingStatus>("onboarding_status"),
  finish: () => invoke<OnboardingStatus>("finish_onboarding"),
  firstTask: (agent, prompt) => invoke<OnboardingStatus>("first_task", { agent, prompt }),
  openKeyPage: async (provider) => {
    await invoke("open_key_page", { provider });
  },
};

/** The first task Corral suggests: quick, cheap, and touches nothing. */
export const FIRST_TASK = "Tell me what you can do in Corral, in three lines.";

/** An agent the welcome flow offers, in the order it lists them. */
export interface Choice {
  id: "grok" | "claude" | "muse" | "gpt" | "claude-code" | "custom";
  name: string;
  /** Who makes it, or null for a custom agent. */
  maker: string | null;
  /** What it runs on, for its row. */
  runsOn: string;
  /** The provider whose key it needs, if it needs one. */
  provider: Provider | null;
  /** Where that key comes from, as the link says it. */
  site: string | null;
}

/** The agents to pick from; adding a custom agent comes last (decided 2026-12-02). */
export const CHOICES: readonly Choice[] = [
  { id: "grok", name: "Grok", maker: "xAI", runsOn: "Runs on an xAI API key.", provider: "xai", site: "console.x.ai" },
  {
    id: "claude",
    name: "Claude",
    maker: "Anthropic",
    runsOn: "Runs on an Anthropic API key.",
    provider: "anthropic",
    site: "platform.claude.com",
  },
  {
    id: "muse",
    name: "Muse Spark",
    maker: "Meta",
    runsOn: "Runs on a Meta Model API key.",
    provider: "meta",
    site: "dev.meta.ai",
  },
  {
    id: "gpt",
    name: "GPT",
    maker: "OpenAI",
    runsOn: "Runs on your ChatGPT plan or an OpenAI API key.",
    provider: "openai",
    site: "platform.openai.com",
  },
  {
    id: "claude-code",
    name: "Claude Code",
    maker: "Anthropic",
    runsOn: "Runs Anthropic's coding agent on an Anthropic API key.",
    provider: "anthropic",
    site: "platform.claude.com",
  },
  {
    id: "custom",
    name: "Add a custom agent",
    maker: null,
    runsOn: "From a manifest: its persona, model, tools and limits.",
    provider: null,
    site: null,
  },
];
