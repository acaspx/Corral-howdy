import type { Meta, StoryObj } from "@storybook/react-vite";
import { agentApi, agentView, gptOnPlanView, never } from "./fixtures/apis";
import { Spend } from "./Spend";

const meta = {
  title: "Main window/Spend",
  component: Spend,
  args: { api: agentApi() },
} satisfies Meta<typeof Spend>;
export default meta;
type Story = StoryObj<typeof meta>;

/** Each agent's spend this month against its cap, own or default, and the total. */
export const ThisMonth: Story = {
  args: {
    api: agentApi([
      agentView(),
      agentView({ agent: "grok", name: "Grok", monthlyCapMicroUsd: 7_500_000, spentMicroUsd: 1_250_000 }),
      gptOnPlanView(),
    ]),
  },
};

/** Before the corral has run: spend not counted yet. */
export const NotCountedYet: Story = {
  args: { api: agentApi([agentView({ spentMicroUsd: null })]) },
};

/** Still loading. */
export const Loading: Story = { args: { api: agentApi([], { list: () => never() }) } };

/** No agents yet. */
export const NoAgents: Story = { args: { api: agentApi([]) } };

/** The list couldn't load: why, and Refresh. */
export const CouldntLoad: Story = {
  args: { api: agentApi([], { list: async () => Promise.reject("The corral isn't open yet.") }) },
};
