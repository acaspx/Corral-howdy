import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { McpServers } from "./McpServers";
import type { McpAgentView, McpApi, McpRemoteView } from "./mcpServersApi";

// TP-MCP-66..69: remote MCP servers in the main window's settings. The core checks the address,
// keeps the token in the Keychain and decides every call; this shows the servers, never a token,
// and sends changes.

const TOKEN = "made-up-docs-token-4Lq"; // gitleaks:allow (made-up test token)

const docs = (over: Partial<McpRemoteView> = {}): McpRemoteView => ({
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
      description: "Look up a page.",
      readOnlyHint: null,
      own: null,
      rule: "ask",
      default: "ask",
    },
  ],
  ...over,
});

const grok = (remotes: McpRemoteView[] = [docs()]): McpAgentView => ({
  agent: "grok",
  agentName: "Grok",
  servers: [],
  remotes,
  problem: null,
});

function fakeApi(views: McpAgentView[] = [grok()], over: Partial<McpApi> = {}): McpApi {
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

function fillRemote(name: string, url: string, token: string) {
  fireEvent.click(screen.getByRole("radio", { name: "Remote" }));
  fireEvent.change(screen.getByLabelText("Name"), { target: { value: name } });
  fireEvent.change(screen.getByLabelText("Address"), { target: { value: url } });
  fireEvent.change(screen.getByLabelText(/token/i), { target: { value: token } });
}

describe("McpServers, remote", () => {
  it("TP-MCP-66 shows a remote server: connected, its address, that it has a token, and its tools' rules", async () => {
    const api = fakeApi();
    await show(api);
    const server = screen.getByRole("group", { name: "docs" });
    expect(within(server).getByText("Connected")).toBeInTheDocument();
    expect(within(server).getByText("https://mcp.example.com/mcp")).toBeInTheDocument();
    expect(within(server).getByText("In the Keychain")).toBeInTheDocument();
    expect(within(server).getByText("Look up a page.")).toBeInTheDocument();
    expect(within(server).getByRole("combobox", { name: "lookup" })).toHaveValue("default");
    expect(within(server).queryByRole("button", { name: /approve/i })).not.toBeInTheDocument();

    fireEvent.click(within(server).getByRole("switch", { name: /trust docs/i }));
    await act(async () => {});
    expect(api.setTrusted).toHaveBeenCalledWith("grok", "docs", true);
    fireEvent.click(within(server).getByRole("button", { name: "Remove docs" }));
    await act(async () => {});
    expect(api.remove).toHaveBeenCalledWith("grok", "docs");
  });

  it("TP-MCP-67 adding a remote server sends its name, address and token, then forgets the token", async () => {
    const api = fakeApi([grok([])]);
    await show(api);
    fillRemote("docs", " https://mcp.example.com/mcp ", TOKEN);
    const token = screen.getByLabelText(/token/i);
    expect(token).toHaveAttribute("type", "password");
    fireEvent.click(screen.getByRole("button", { name: "Add server" }));
    await act(async () => {});
    expect(api.addRemote).toHaveBeenCalledWith("grok", {
      name: "docs",
      url: "https://mcp.example.com/mcp",
      token: TOKEN,
    });
    expect(api.add).not.toHaveBeenCalled();
    expect(screen.queryByDisplayValue(TOKEN)).not.toBeInTheDocument();
  });

  it("TP-MCP-67 a remote server with no token sends none", async () => {
    const api = fakeApi([grok([])]);
    await show(api);
    fillRemote("docs", "https://mcp.example.com/mcp", "");
    fireEvent.click(screen.getByRole("button", { name: "Add server" }));
    await act(async () => {});
    expect(api.addRemote).toHaveBeenCalledWith("grok", {
      name: "docs",
      url: "https://mcp.example.com/mcp",
      token: null,
    });
  });

  it("TP-MCP-68 a refused remote add says why and keeps the form", async () => {
    const api = fakeApi([grok([])], {
      addRemote: vi.fn(async () =>
        Promise.reject("docs's address has to be HTTPS, or plain HTTP only to this Mac."),
      ),
    });
    await show(api);
    fillRemote("docs", "http://mcp.example.com/mcp", TOKEN);
    fireEvent.click(screen.getByRole("button", { name: "Add server" }));
    await act(async () => {});
    expect(screen.getByRole("alert")).toHaveTextContent("HTTPS");
    expect(screen.getByLabelText("Address")).toHaveValue("http://mcp.example.com/mcp");
    expect(screen.getByLabelText("Name")).toHaveValue("docs");
  });

  it("TP-MCP-69 a remote server that didn't connect says why and can be removed, not approved", async () => {
    const api = fakeApi([
      grok([
        docs({
          running: false,
          tools: [],
          hasToken: false,
          problem: "the MCP server refused the token Corral sent (HTTP 401)",
        }),
      ]),
    ]);
    await show(api);
    const server = screen.getByRole("group", { name: "docs" });
    expect(within(server).getByText("Not connected")).toBeInTheDocument();
    expect(within(server).getByText(/refused the token/)).toBeInTheDocument();
    expect(within(server).getByText("None")).toBeInTheDocument();
    expect(within(server).queryByRole("button", { name: /approve/i })).not.toBeInTheDocument();
    expect(within(server).getByRole("button", { name: "Remove docs" })).toBeEnabled();
  });
});
