import type { Meta, StoryObj } from "@storybook/react-vite";
import { ClaudeCode } from "./ClaudeCode";
import {
  claudeCodeAdapter,
  claudeCodeAdded,
  claudeCodeApi,
  claudeCodeStatus,
  never,
} from "./fixtures/apis";

const meta = {
  title: "Main window/Claude Code",
  component: ClaudeCode,
} satisfies Meta<typeof ClaudeCode>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Loading: Story = { args: { api: claudeCodeApi(undefined, { status: () => never() }) } };

/** Nothing installed yet: the npm command to copy, and a path to type. */
export const NotInstalled: Story = { args: { api: claudeCodeApi() } };

/** The adapter found where npm installs it, offered in the field. */
export const Found: Story = {
  args: { api: claudeCodeApi(claudeCodeStatus({ found: [claudeCodeAdapter] })) },
};

/** Added and in the corral: the adapter, its fingerprint and what Corral can't see. */
export const Added: Story = { args: { api: claudeCodeApi(claudeCodeAdded()) } };

/** Added, but the Anthropic key it runs on isn't connected. */
export const AddedWithoutKey: Story = {
  args: { api: claudeCodeApi(claudeCodeAdded({ keyConnected: false })) },
};

/** The saved setup couldn't be read, so nothing is added. */
export const SetupUnreadable: Story = {
  args: {
    api: claudeCodeApi(
      claudeCodeStatus({
        found: [claudeCodeAdapter],
        problem: "Claude Code's setup couldn't be read: expected value at line 1 column 3",
      }),
    ),
  },
};

export const CouldntLoad: Story = {
  args: { api: claudeCodeApi(undefined, { status: async () => Promise.reject("The Keychain refused.") }) },
};
