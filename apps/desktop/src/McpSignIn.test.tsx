import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { McpServers } from "./McpServers";
import type { McpAgentView, McpApi, McpRemoteView } from "./mcpServersApi";

// TP-MCP-98..99: signing in to a remote MCP server from the settings (ADR-019). The sign-in runs
// in the browser and the core keeps it in the Keychain; this shows whether a server is signed
// in, never a token, and sends Sign in and Sign out.

const docs = (over: Partial<McpRemoteView> = {}): McpRemoteView => ({
  name: "docs",
  url: "https://mcp.example.com/mcp",
  hasToken: false,
  signedIn: false,
  trusted: false,
  running: false,
  problem: "docs needs a sign-in. Sign in from its settings.",
  tools: [],
  ...over,
});

const grok = (remotes: McpRemoteView[]): McpAgentView => ({
  agent: "grok",
  agentName: "Grok",
  servers: [],
  remotes,
  problem: null,
});

function fakeApi(views: McpAgentView[], over: Partial<McpApi> = {}): McpApi {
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

describe("McpServers, signing in", () => {
  it("TP-MCP-98 a server that needs a sign-in offers Sign in, and says to finish in the browser", async () => {
    let finish: (views: McpAgentView[]) => void = () => {};
    const api = fakeApi([grok([docs()])], {
      signIn: vi.fn(
        () =>
          new Promise<McpAgentView[]>((resolve) => {
            finish = resolve;
          }),
      ),
    });
    await show(api);
    const server = screen.getByRole("group", { name: "docs" });
    expect(within(server).getByText("Not signed in")).toBeInTheDocument();
    fireEvent.click(within(server).getByRole("button", { name: "Sign in to docs" }));
    await act(async () => {});
    expect(api.signIn).toHaveBeenCalledWith("grok", "docs");
    expect(screen.getByText(/finish signing in in your browser/i)).toBeInTheDocument();
    await act(async () => finish([grok([docs({ signedIn: true, running: true, problem: null })])]));
    expect(within(screen.getByRole("group", { name: "docs" })).getByText("Signed in")).toBeInTheDocument();
  });

  it("TP-MCP-98 a refused sign-in says why", async () => {
    const api = fakeApi([grok([docs()])], {
      signIn: vi.fn(async () => Promise.reject("The sign-in wasn't finished in time. Try again.")),
    });
    await show(api);
    fireEvent.click(screen.getByRole("button", { name: "Sign in to docs" }));
    await act(async () => {});
    expect(screen.getByRole("alert")).toHaveTextContent("in time");
  });

  it("TP-MCP-99 a signed-in server offers Sign out; one with a token offers neither", async () => {
    const api = fakeApi([
      grok([
        docs({ signedIn: true, running: true, problem: null }),
        docs({ name: "notes", hasToken: true, running: true, problem: null }),
      ]),
    ]);
    await show(api);
    const signedIn = screen.getByRole("group", { name: "docs" });
    expect(within(signedIn).getByText("Signed in")).toBeInTheDocument();
    expect(within(signedIn).queryByRole("button", { name: /^Sign in/ })).not.toBeInTheDocument();
    fireEvent.click(within(signedIn).getByRole("button", { name: "Sign out of docs" }));
    await act(async () => {});
    expect(api.signOut).toHaveBeenCalledWith("grok", "docs");

    const withToken = screen.getByRole("group", { name: "notes" });
    expect(within(withToken).getByText("In the Keychain")).toBeInTheDocument();
    expect(within(withToken).queryByRole("button", { name: /sign (in|out)/i })).not.toBeInTheDocument();
  });
});
