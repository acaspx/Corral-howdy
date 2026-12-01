import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { McpServers } from "./McpServers";
import type { McpAgentView, McpApi, McpServerView } from "./mcpServersApi";

// TP-MCP-60..65: the main window's MCP server settings. The core starts and checks the servers,
// keeps their secrets in the Keychain and decides every call; this shows them and sends changes.

const notes = (over: Partial<McpServerView> = {}): McpServerView => ({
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
      description: "Search notes.",
      readOnlyHint: true,
      own: "allow",
      rule: "allow",
      default: "ask",
    },
    {
      id: "notes/create_note",
      name: "create_note",
      description: "",
      readOnlyHint: null,
      own: null,
      rule: "ask",
      default: "ask",
    },
  ],
  ...over,
});

const grok = (servers: McpServerView[] = [notes()], problem: string | null = null): McpAgentView => ({
  agent: "grok",
  agentName: "Grok",
  servers,
  remotes: [],
  problem,
});

const claude = (): McpAgentView => ({ agent: "claude", agentName: "Claude", servers: [], remotes: [], problem: null });

function fakeApi(views: McpAgentView[] = [grok(), claude()], over: Partial<McpApi> = {}): McpApi {
  return {
    list: vi.fn(async () => views),
    add: vi.fn(async () => views),
    addRemote: vi.fn(async () => views),
    signIn: vi.fn(async () => views),
    signOut: vi.fn(async () => views),
    remove: vi.fn(async () => views),
    approve: vi.fn(async () => views),
    setRule: vi.fn(async () => views),
    setTrusted: vi.fn(async () => views),
    ...over,
  };
}

async function show(api: McpApi) {
  render(<McpServers api={api} />);
  await act(async () => {});
}

describe("McpServers", () => {
  it("TP-MCP-60 shows each server: running, its program, its secrets by name and its tools' rules", async () => {
    await show(fakeApi());
    expect(screen.getByRole("heading", { level: 2, name: "MCP servers" })).toBeInTheDocument();
    const server = screen.getByRole("group", { name: "notes" });
    expect(within(server).getByText("Running")).toBeInTheDocument();
    expect(within(server).getByText("/usr/local/bin/notes-mcp")).toBeInTheDocument();
    expect(within(server).getByText("NOTES_TOKEN")).toBeInTheDocument();
    expect(within(server).getByText("Search notes.")).toBeInTheDocument();
    expect(within(server).getByText(/says it only reads/i)).toBeInTheDocument();
    expect(within(server).getByRole("combobox", { name: "search" })).toHaveValue("allow");
    expect(within(server).getByRole("combobox", { name: "create_note" })).toHaveValue("default");
  });

  it("TP-MCP-61 a tool's rule is sent by its full name, and Default clears it", async () => {
    const api = fakeApi();
    await show(api);
    fireEvent.change(screen.getByRole("combobox", { name: "create_note" }), { target: { value: "deny" } });
    await act(async () => {});
    expect(api.setRule).toHaveBeenCalledWith("grok", "notes/create_note", "deny");
    fireEvent.change(screen.getByRole("combobox", { name: "search" }), { target: { value: "default" } });
    await act(async () => {});
    expect(api.setRule).toHaveBeenCalledWith("grok", "notes/search", null);
  });

  it("TP-MCP-62 trusting a server's output is a switch, off by default", async () => {
    const api = fakeApi();
    await show(api);
    const trust = screen.getByRole("switch", { name: /trust notes/i });
    expect(trust).not.toBeChecked();
    fireEvent.click(trust);
    await act(async () => {});
    expect(api.setTrusted).toHaveBeenCalledWith("grok", "notes", true);
  });

  it("TP-MCP-63 adding a server sends its name, program, arguments and secrets, then forgets the secrets", async () => {
    const api = fakeApi([grok([]), claude()]);
    await show(api);
    expect(screen.getByText(/no MCP servers yet/i)).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "notes" } });
    fireEvent.change(screen.getByLabelText("Program"), { target: { value: "/usr/local/bin/notes-mcp" } });
    fireEvent.change(screen.getByLabelText(/arguments/i), { target: { value: "--stdio\n\n--verbose\n" } });
    fireEvent.click(screen.getByRole("button", { name: "Add a secret" }));
    fireEvent.change(screen.getByLabelText("Variable"), { target: { value: "NOTES_TOKEN" } });
    const value = screen.getByLabelText("Value");
    expect(value).toHaveAttribute("type", "password");
    fireEvent.change(value, { target: { value: "made-up-notes-token" } }); // gitleaks:allow
    fireEvent.click(screen.getByRole("button", { name: "Add server" }));
    await act(async () => {});
    expect(api.add).toHaveBeenCalledWith("grok", {
      name: "notes",
      program: "/usr/local/bin/notes-mcp",
      args: ["--stdio", "--verbose"],
      secrets: [{ var: "NOTES_TOKEN", value: "made-up-notes-token" }], // gitleaks:allow
    });
    expect(screen.queryByDisplayValue("made-up-notes-token")).not.toBeInTheDocument();
  });

  it("TP-MCP-63 a refused add says why and keeps the form", async () => {
    const api = fakeApi([grok([]), claude()], {
      add: vi.fn(async () => Promise.reject("There's already a server called \"notes\".")),
    });
    await show(api);
    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "notes" } });
    fireEvent.change(screen.getByLabelText("Program"), { target: { value: "/usr/local/bin/notes-mcp" } });
    fireEvent.click(screen.getByRole("button", { name: "Add server" }));
    await act(async () => {});
    expect(screen.getByRole("alert")).toHaveTextContent("already a server");
    expect(screen.getByLabelText("Name")).toHaveValue("notes");
  });

  it("TP-MCP-64 a server that didn't start says why and can be approved again or removed", async () => {
    const api = fakeApi([
      grok([notes({ running: false, tools: [], problem: "/usr/local/bin/notes-mcp changed since it was added, so Corral won't run it" })]),
    ]);
    await show(api);
    const server = screen.getByRole("group", { name: "notes" });
    expect(within(server).getByText(/changed since it was added/)).toBeInTheDocument();
    fireEvent.click(within(server).getByRole("button", { name: "Approve the program as it is now" }));
    await act(async () => {});
    expect(api.approve).toHaveBeenCalledWith("grok", "notes");
    fireEvent.click(within(server).getByRole("button", { name: "Remove notes" }));
    await act(async () => {});
    expect(api.remove).toHaveBeenCalledWith("grok", "notes");
  });

  it("TP-MCP-65 a list that can't be used says why, and each agent has its own", async () => {
    await show(fakeApi([grok([], "/data/mcp-servers/grok.toml can't be used: bad name"), claude()]));
    expect(screen.getByRole("alert")).toHaveTextContent("grok.toml");
    fireEvent.change(screen.getByRole("combobox", { name: "Agent" }), { target: { value: "claude" } });
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByText(/Claude has no MCP servers yet/)).toBeInTheDocument();
  });
});
