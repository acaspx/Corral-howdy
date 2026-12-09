import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { Welcome } from "./Welcome";
import {
  claudeCodeApi,
  customAgentsApi,
  grokFirst,
  keyApi,
  never,
  onboardingApi,
  planApi,
} from "./fixtures/apis";

const meta = {
  title: "Main window/Welcome",
  component: Welcome,
  args: {
    onboardingApi: onboardingApi(),
    keyApi: keyApi(),
    planApi: planApi(),
    claudeCodeApi: claudeCodeApi(),
    customApi: customAgentsApi([], null),
    onDone: () => {},
  },
} satisfies Meta<typeof Welcome>;
export default meta;
type Story = StoryObj<typeof meta>;

/** A first launch: the agents to pick from, nothing picked yet. */
export const FirstLaunch: Story = {};

/** Still asking the core. */
export const Loading: Story = { args: { onboardingApi: onboardingApi(undefined, { status: () => never() }) } };

/** Grok picked: where to get an xAI key, and the field. */
export const ConnectGrok: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("radio", { name: "Grok" }));
    await expect(canvas.getByRole("button", { name: "Get a key at console.x.ai" })).toBeInTheDocument();
  },
};

/** Claude picked, with an xAI key pasted: called out, and Connect stays off. */
export const WrongProvidersKey: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("radio", { name: "Claude" }));
    await userEvent.type(canvas.getByLabelText("Anthropic API key"), "xai-not-a-real-key-0000");
    await expect(await canvas.findByText("That looks like an xAI key, not an Anthropic key.")).toBeInTheDocument();
  },
};

/** GPT picked: the ChatGPT plan first, an OpenAI key second. */
export const ConnectGpt: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("radio", { name: "GPT" }));
    await expect(canvas.getByRole("button", { name: "Sign in with ChatGPT" })).toBeInTheDocument();
  },
};

/** Claude Code picked: its adapter's setup and the Anthropic key. */
export const ConnectClaudeCode: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("radio", { name: "Claude Code" }));
    await expect(await canvas.findByRole("heading", { name: "Claude Code" })).toBeInTheDocument();
  },
};

/** A custom agent: import its manifest, and connect its provider's key. */
export const AddCustomAgent: Story = {
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("radio", { name: "Add a custom agent" }));
    await expect(await canvas.findByRole("heading", { name: "Imported agents" })).toBeInTheDocument();
  },
};

/** Grok is in the corral: the suggested first task, ready to send. */
export const FirstTask: Story = {
  args: { onboardingApi: onboardingApi({ done: false, agents: [grokFirst] }) },
};

/** Two agents in the corral: the first task asks which. */
export const FirstTaskWhichAgent: Story = {
  args: {
    onboardingApi: onboardingApi({ done: false, agents: [grokFirst, { agent: "claude", name: "Claude" }] }),
  },
};

/** The first task sent: where to watch it. */
export const Sent: Story = {
  args: { onboardingApi: onboardingApi({ done: false, agents: [grokFirst] }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "Send task" }));
    await expect(await canvas.findByRole("status")).toHaveTextContent("Sent to Grok.");
  },
};

/** The first task refused, with an error the core really returns: why, and the step stays. */
export const TaskRefused: Story = {
  args: {
    onboardingApi: onboardingApi(
      { done: false, agents: [grokFirst] },
      { firstTask: async () => Promise.reject("Grok is still working. Stop it or wait for it to finish.") },
    ),
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByRole("button", { name: "Send task" }));
    await expect(await canvas.findByText("Grok is still working. Stop it or wait for it to finish.")).toBeInTheDocument();
  },
};

/** The core couldn't say: the flow still offers the agents, and Try again asks once more. */
export const CouldntCheck: Story = {
  args: { onboardingApi: onboardingApi(undefined, { status: async () => Promise.reject("The corral isn't open yet.") }) },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await expect(await canvas.findByRole("button", { name: "Try again" })).toBeInTheDocument();
  },
};
