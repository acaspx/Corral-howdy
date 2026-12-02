import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { CustomAgents } from "./CustomAgents";
import { customAgent, customAgentsApi, manifestPreview, never } from "./fixtures/apis";

const meta = {
  title: "Main window/Imported agents",
  component: CustomAgents,
} satisfies Meta<typeof CustomAgents>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Loading: Story = { args: { api: customAgentsApi([], null, { list: () => never() }) } };

/** None imported yet: the import button and nothing else. */
export const NoneImported: Story = { args: { api: customAgentsApi() } };

/** Scout imported and in the corral, shown as its manifest says. */
export const Imported: Story = { args: { api: customAgentsApi([customAgent()]) } };

/** Scout imported, but the Anthropic key it runs on isn't connected. */
export const KeyNotConnected: Story = {
  args: { api: customAgentsApi([customAgent({ keyConnected: false })]) },
};

/** A new manifest picked: what Scout could do, before anything is added. */
export const ReviewingNew: Story = {
  args: {
    api: customAgentsApi(
      [],
      manifestPreview({
        missingSecrets: ["notes-mcp"],
        notes: ["Its MCP servers won't start until their secrets are in the Keychain."],
      }),
    ),
  },
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Import a manifest" }));
    await expect(within(document.body).findByRole("dialog", { name: "Import Scout?" })).resolves.toBeTruthy();
  },
};

/** Scout's manifest again, asking for more: each line says how it changes. */
export const ReviewingUpdate: Story = {
  args: {
    api: customAgentsApi(
      [customAgent()],
      manifestPreview({
        replaces: true,
        items: [
          { text: "Runs on Anthropic, model claude-haiku-5-5", change: "unchanged" },
          { text: "Deletes files without asking", change: "wider" },
          { text: "Spends up to $0.05 a run", change: "removed" },
        ],
      }),
    ),
  },
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Import a manifest" }));
    await expect(within(document.body).findByRole("dialog", { name: "Update Scout?" })).resolves.toBeTruthy();
  },
};

/** The core refused the manifest it read. */
export const Refused: Story = {
  args: {
    api: customAgentsApi([], null, {
      choose: async () => {
        throw "There's already an agent called Grok.";
      },
    }),
  },
  play: async ({ canvasElement }) => {
    await userEvent.click(within(canvasElement).getByRole("button", { name: "Import a manifest" }));
    await expect(within(canvasElement).findByRole("alert")).resolves.toBeTruthy();
  },
};
