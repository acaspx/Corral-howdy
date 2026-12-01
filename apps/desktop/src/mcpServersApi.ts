import { invoke } from "@tauri-apps/api/core";
import type {
  McpAgentView,
  McpRemoteForm,
  McpRemoteView,
  McpSecretEntry,
  McpServerForm,
  McpServerView,
  McpToolView,
  RuleChoice,
} from "./bindings";

/**
 * Each agent's MCP servers (M5 item 6). The core starts and checks the servers, keeps their
 * secrets in the Keychain and decides every call; the window only shows them and sends changes.
 */
export type {
  McpAgentView,
  McpRemoteForm,
  McpRemoteView,
  McpSecretEntry,
  McpServerForm,
  McpServerView,
  McpToolView,
  RuleChoice,
};

export interface McpApi {
  list(): Promise<McpAgentView[]>;
  /** Adds a server; its secrets go to the Keychain and are never sent back. */
  add(agent: string, server: McpServerForm): Promise<McpAgentView[]>;
  /** Adds a remote server; its token goes to the Keychain and is never sent back. */
  addRemote(agent: string, remote: McpRemoteForm): Promise<McpAgentView[]>;
  /** Signs in to a remote server in the browser; resolves once the user has finished there. */
  signIn(agent: string, name: string): Promise<McpAgentView[]>;
  /** Signs out of a remote server: its sign-in is deleted. */
  signOut(agent: string, name: string): Promise<McpAgentView[]>;
  remove(agent: string, name: string): Promise<McpAgentView[]>;
  /** Approves a server's program as it is now. */
  approve(agent: string, name: string): Promise<McpAgentView[]>;
  /** Sets a tool's rule, or `null` for the agent's MCP default. */
  setRule(agent: string, tool: string, rule: RuleChoice | null): Promise<McpAgentView[]>;
  setTrusted(agent: string, server: string, trusted: boolean): Promise<McpAgentView[]>;
}

/** The core's commands (apps/desktop/src-tauri/src/mcp_servers.rs). */
export const mcpApi: McpApi = {
  list: () => invoke<McpAgentView[]>("mcp_servers"),
  add: (agent, server) => invoke<McpAgentView[]>("add_mcp_server", { agent, server }),
  addRemote: (agent, remote) => invoke<McpAgentView[]>("add_mcp_remote", { agent, remote }),
  signIn: (agent, name) => invoke<McpAgentView[]>("sign_in_mcp_remote", { agent, name }),
  signOut: (agent, name) => invoke<McpAgentView[]>("sign_out_mcp_remote", { agent, name }),
  remove: (agent, name) => invoke<McpAgentView[]>("remove_mcp_server", { agent, name }),
  approve: (agent, name) => invoke<McpAgentView[]>("approve_mcp_server", { agent, name }),
  setRule: (agent, tool, rule) => invoke<McpAgentView[]>("set_mcp_tool_rule", { agent, tool, rule }),
  setTrusted: (agent, server, trusted) =>
    invoke<McpAgentView[]>("set_mcp_trusted", { agent, server, trusted }),
};
