import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, userEvent, within } from "storybook/test";
import { McpServers } from "./McpServers";
import { mcpApi, mcpServer, mcpViews, never } from "./fixtures/apis";

const meta = {
  title: "Main window/MCP servers",
  component: McpServers,
} satisfies Meta<typeof McpServers>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Loading: Story = {
  args: { api: { ...mcpApi(), list: () => never() } },
};

/** No servers yet: the add form. */
export const NoServers: Story = { args: { api: mcpApi(mcpViews([])) } };

/** Grok's notes server running: search allowed, create_note at the default. */
export const Running: Story = { args: { api: mcpApi() } };

/** A trusted server: its output doesn't make the agent ask again. */
export const Trusted: Story = { args: { api: mcpApi(mcpViews([mcpServer({ trusted: true })])) } };

/** The program changed since it was added, so it won't run until approved again. */
export const ProgramChanged: Story = {
  args: {
    api: mcpApi(
      mcpViews([
        mcpServer({
          running: false,
          tools: [],
          problem: "/usr/local/bin/notes-mcp changed since it was added, so Corral won't run it",
        }),
      ]),
    ),
  },
};

/** The saved list can't be used: Grok has no MCP servers until it's fixed. */
export const BrokenList: Story = {
  args: {
    api: mcpApi(
      mcpViews(
        [],
        "~/Library/Application Support/Corral/mcp-servers/grok.toml can't be used: \"No tes\" isn't a server name Corral can use",
      ),
    ),
  },
};

/** A refused add: the core says why, and the form stays. */
export const AddRefused: Story = {
  args: {
    api: mcpApi(mcpViews([]), {
      add: async () => Promise.reject("Couldn't read /usr/local/bin/notes-mcp: No such file or directory"),
    }),
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    await userEvent.type(await canvas.findByLabelText("Name"), "notes");
    await userEvent.type(canvas.getByLabelText("Program"), "/usr/local/bin/notes-mcp");
    await userEvent.click(canvas.getByRole("button", { name: "Add server" }));
    await expect(await canvas.findByRole("alert")).toHaveTextContent("Couldn't read");
  },
};
