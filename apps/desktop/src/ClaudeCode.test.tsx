import { act, fireEvent, render, screen, within } from "@testing-library/react";
import type { ClaudeCodeStatus } from "./bindings";
import { ClaudeCode } from "./ClaudeCode";
import type { ClaudeCodeApi } from "./claudeCodeApi";
import { claudeCodeAdapter, claudeCodeAdded, claudeCodeGaps, claudeCodeStatus } from "./fixtures/apis";

// TP-ACP-16: the main window's Claude Code section (ADR-017). The core finds the adapter, keeps
// its path and SHA-256 and runs it on the Anthropic key (apps/desktop/src-tauri/src/claude_code.rs).
// This says it runs on a key and never a Claude plan, shows how to install the adapter, and shows
// what Corral can't see or stop before anything is added.

function fakeApi(start: ClaudeCodeStatus, overrides: Partial<ClaudeCodeApi> = {}): ClaudeCodeApi {
  return {
    status: vi.fn(async () => start),
    add: vi.fn(async (program: string) =>
      claudeCodeAdded({ added: { program, sha256: "a".repeat(64) } }),
    ),
    remove: vi.fn(async () => claudeCodeStatus({ found: start.found })),
    ...overrides,
  };
}

async function renderSection(api: ClaudeCodeApi) {
  render(<ClaudeCode api={api} />);
  await act(async () => {});
  return screen.getByRole("region", { name: "Claude Code" });
}

function pathField(section: HTMLElement) {
  return within(section).getByRole("textbox", { name: "Adapter path" });
}

describe("ClaudeCode", () => {
  it("TP-ACP-16 says it runs on an Anthropic key, never a Claude plan", async () => {
    const section = await renderSection(fakeApi(claudeCodeStatus()));
    expect(section).toHaveTextContent("Anthropic API key");
    expect(section).toHaveTextContent("Claude Pro or Max");
  });

  it("TP-ACP-16 with nothing installed, it shows how to install the adapter and waits for a path", async () => {
    const section = await renderSection(fakeApi(claudeCodeStatus()));
    expect(section).toHaveTextContent("npm install -g @agentclientprotocol/claude-agent-acp");
    expect(within(section).getByRole("button", { name: "Copy command" })).toBeInTheDocument();
    expect(pathField(section)).toHaveValue("");
    expect(within(section).getByRole("button", { name: "Review and add" })).toBeDisabled();
    fireEvent.change(pathField(section), { target: { value: "/usr/local/bin/claude-agent-acp" } });
    expect(within(section).getByRole("button", { name: "Review and add" })).toBeEnabled();
  });

  it("TP-ACP-16 Look again asks the core to look for the adapter again", async () => {
    const api = fakeApi(claudeCodeStatus(), {
      status: vi
        .fn<ClaudeCodeApi["status"]>()
        .mockResolvedValueOnce(claudeCodeStatus())
        .mockResolvedValueOnce(claudeCodeStatus({ found: [claudeCodeAdapter] })),
    });
    const section = await renderSection(api);
    await act(async () => {
      fireEvent.click(within(section).getByRole("button", { name: "Look again" }));
    });
    expect(api.status).toHaveBeenCalledTimes(2);
    expect(pathField(section)).toHaveValue(claudeCodeAdapter);
  });

  it("TP-ACP-16 shows the path and what Corral can't see before adding, and adds only on confirm", async () => {
    const api = fakeApi(claudeCodeStatus({ found: [claudeCodeAdapter] }));
    const section = await renderSection(api);
    expect(pathField(section)).toHaveValue(claudeCodeAdapter);
    await act(async () => {
      fireEvent.click(within(section).getByRole("button", { name: "Review and add" }));
    });
    const dialog = screen.getByRole("dialog", { name: "Add Claude Code?" });
    expect(dialog).toHaveTextContent(claudeCodeAdapter);
    for (const gap of claudeCodeGaps) expect(dialog).toHaveTextContent(gap);
    expect(api.add).not.toHaveBeenCalled();
    await act(async () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "Add Claude Code" }));
    });
    expect(api.add).toHaveBeenCalledWith(claudeCodeAdapter);
    expect(section).toHaveTextContent("In the corral");
  });

  it("TP-ACP-16 cancelling adds nothing", async () => {
    const api = fakeApi(claudeCodeStatus({ found: [claudeCodeAdapter] }));
    const section = await renderSection(api);
    await act(async () => {
      fireEvent.click(within(section).getByRole("button", { name: "Review and add" }));
    });
    const dialog = screen.getByRole("dialog", { name: "Add Claude Code?" });
    await act(async () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    });
    expect(api.add).not.toHaveBeenCalled();
  });

  it("TP-ACP-16 a path the core refuses says why and adds nothing", async () => {
    const api = fakeApi(claudeCodeStatus({ found: [claudeCodeAdapter] }), {
      add: vi.fn(async () => Promise.reject("/opt/homebrew/bin/claude-agent-acp isn't a file.")),
    });
    const section = await renderSection(api);
    await act(async () => {
      fireEvent.click(within(section).getByRole("button", { name: "Review and add" }));
    });
    const dialog = screen.getByRole("dialog", { name: "Add Claude Code?" });
    await act(async () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "Add Claude Code" }));
    });
    expect(dialog).toHaveTextContent("isn't a file.");
    expect(section).not.toHaveTextContent("In the corral");
  });

  it("TP-ACP-16 added, it shows the path and its fingerprint, and Remove takes it out", async () => {
    const api = fakeApi(claudeCodeAdded());
    const section = await renderSection(api);
    expect(section).toHaveTextContent("In the corral");
    expect(section).toHaveTextContent(claudeCodeAdapter);
    expect(section).toHaveTextContent("3f9a1c0be47d");
    for (const gap of claudeCodeGaps) expect(section).toHaveTextContent(gap);
    await act(async () => {
      fireEvent.click(within(section).getByRole("button", { name: "Remove" }));
    });
    expect(api.remove).toHaveBeenCalledTimes(1);
    expect(section).not.toHaveTextContent("In the corral");
    expect(within(section).getByRole("button", { name: "Review and add" })).toBeInTheDocument();
  });

  it("TP-ACP-16 added without the Anthropic key, it says to connect it", async () => {
    const section = await renderSection(fakeApi(claudeCodeAdded({ keyConnected: false })));
    expect(section).toHaveTextContent("Connect your Anthropic key");
    expect(section).not.toHaveTextContent("In the corral");
  });

  it("TP-ACP-16 a setup the core couldn't read says so", async () => {
    const section = await renderSection(
      fakeApi(claudeCodeStatus({ problem: "Claude Code's setup couldn't be read: expected value" })),
    );
    expect(section).toHaveTextContent("Claude Code's setup couldn't be read");
  });

  it("TP-ACP-16 a status the core can't give says so", async () => {
    const section = await renderSection(
      fakeApi(claudeCodeStatus(), { status: async () => Promise.reject("The Keychain refused.") }),
    );
    expect(section).toHaveTextContent("The Keychain refused.");
  });
});
