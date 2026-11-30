import { invoke } from "@tauri-apps/api/core";
import type { ClaudeCodeAdded, ClaudeCodeStatus } from "./bindings";

/**
 * Claude Code (ADR-017, TP-ACP-16). The core finds the adapter, keeps its path and SHA-256, and
 * runs it on the Anthropic key; the window only asks and shows what adding it means.
 */
export type { ClaudeCodeAdded, ClaudeCodeStatus };

export interface ClaudeCodeApi {
  status(): Promise<ClaudeCodeStatus>;
  /** Adds the adapter at `program`, an absolute path. */
  add(program: string): Promise<ClaudeCodeStatus>;
  remove(): Promise<ClaudeCodeStatus>;
}

/** The core's commands (apps/desktop/src-tauri/src/claude_code.rs). */
export const claudeCodeApi: ClaudeCodeApi = {
  status: () => invoke<ClaudeCodeStatus>("claude_code_status"),
  add: (program) => invoke<ClaudeCodeStatus>("add_claude_code", { program }),
  remove: () => invoke<ClaudeCodeStatus>("remove_claude_code"),
};
