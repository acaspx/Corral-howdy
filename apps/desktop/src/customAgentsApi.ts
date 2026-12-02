import { invoke } from "@tauri-apps/api/core";
import type { ChangeView, CustomAgentView, ManifestPreview, PreviewItem, PreviewServer } from "./bindings";

/**
 * Imported agents (M5 item 5, TP-MAN-08..10). The core opens the macOS Open panel, reads and
 * checks the manifest and sums up what the agent could do; the window never names a path. An
 * imported agent runs exactly as its manifest says, so the window only shows it.
 */
export type { ChangeView, CustomAgentView, ManifestPreview, PreviewItem, PreviewServer };

export interface CustomAgentsApi {
  list(): Promise<CustomAgentView[]>;
  /** Opens the Open panel and previews the manifest picked; null when the user cancels. */
  choose(): Promise<ManifestPreview | null>;
  /** Imports what `ticket`'s preview showed. */
  import(ticket: string): Promise<CustomAgentView[]>;
  remove(agent: string): Promise<CustomAgentView[]>;
}

/** The core's commands (apps/desktop/src-tauri/src/manifest_import.rs). */
export const customAgentsApi: CustomAgentsApi = {
  list: () => invoke<CustomAgentView[]>("custom_agents"),
  choose: () => invoke<ManifestPreview | null>("choose_agent_manifest"),
  import: (ticket) => invoke<CustomAgentView[]>("import_agent_manifest", { ticket }),
  remove: (agent) => invoke<CustomAgentView[]>("remove_custom_agent", { agent }),
};
