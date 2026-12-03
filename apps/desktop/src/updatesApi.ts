import { invoke } from "@tauri-apps/api/core";
import type { UpdateView } from "./bindings";

/**
 * Updates (M8 item 2, TP-UPD-08..11): what the last check found, check now, beta updates, and
 * install. The core checks, decides and installs (apps/desktop/src-tauri/src/updates.rs); this
 * only asks.
 */
export type { UpdateView };

export interface UpdatesApi {
  status(): Promise<UpdateView>;
  /** Checks the feed now. */
  check(): Promise<UpdateView>;
  /** Turns beta updates on or off, then checks that channel. */
  setBeta(on: boolean): Promise<UpdateView>;
  /** Installs the update and restarts Corral; refused while an agent is working. */
  install(): Promise<void>;
}

export const updatesApi: UpdatesApi = {
  status: () => invoke<UpdateView>("update_status"),
  check: () => invoke<UpdateView>("check_for_updates"),
  setBeta: (on) => invoke<UpdateView>("set_beta_updates", { on }),
  install: async () => {
    await invoke("install_update");
  },
};
