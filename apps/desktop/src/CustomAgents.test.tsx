import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { CustomAgents } from "./CustomAgents";
import type { CustomAgentsApi } from "./customAgentsApi";
import { customAgent, customAgentsApi, manifestPreview } from "./fixtures/apis";

// TP-MAN-10: the main window's imported agents (M5 item 5). The core opens the macOS Open panel,
// reads and checks the manifest, and sums up what the agent could do; the window shows that
// summary and imports only on confirm. An imported agent is shown read-only, as its manifest
// says: to change one, import its manifest again (apps/desktop/src-tauri/src/manifest_import.rs).

function spied(api: CustomAgentsApi): CustomAgentsApi {
  return {
    list: vi.fn(api.list),
    choose: vi.fn(api.choose),
    import: vi.fn(api.import),
    remove: vi.fn(api.remove),
  };
}

async function renderSection(api: CustomAgentsApi) {
  render(<CustomAgents api={api} />);
  await act(async () => {});
  return screen.getByRole("region", { name: "Imported agents" });
}

async function choose(section: HTMLElement) {
  await act(async () => {
    fireEvent.click(within(section).getByRole("button", { name: "Import a manifest" }));
  });
}

describe("CustomAgents", () => {
  it("TP-MAN-10 with none imported, it says so and offers the import", async () => {
    const section = await renderSection(spied(customAgentsApi()));
    expect(section).toHaveTextContent("No imported agents yet");
    expect(within(section).getByRole("button", { name: "Import a manifest" })).toBeEnabled();
  });

  it("TP-MAN-10 a cancelled Open panel changes nothing", async () => {
    const api = spied(customAgentsApi([], null));
    const section = await renderSection(api);
    await choose(section);
    expect(api.choose).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("TP-MAN-10 shows what the agent could do and imports only on confirm", async () => {
    const preview = manifestPreview({
      missingSecrets: ["notes-mcp"],
      notes: ["Its MCP servers won't start until their secrets are in the Keychain."],
    });
    const api = spied(customAgentsApi([], preview));
    const section = await renderSection(api);
    await choose(section);
    const dialog = screen.getByRole("dialog", { name: "Import Scout?" });
    expect(dialog).toHaveTextContent("Anthropic");
    expect(dialog).toHaveTextContent("claude-haiku-5-5");
    expect(dialog).toHaveTextContent(preview.persona);
    for (const item of preview.items) expect(dialog).toHaveTextContent(item.text);
    expect(dialog).toHaveTextContent("/opt/homebrew/bin/notes-mcp");
    for (const server of preview.servers) expect(dialog).toHaveTextContent(server.sha256.slice(0, 12));
    expect(dialog).toHaveTextContent("notes-mcp");
    expect(dialog).toHaveTextContent("won't start until their secrets are in the Keychain");
    expect(api.import).not.toHaveBeenCalled();
    await act(async () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "Import Scout" }));
    });
    expect(api.import).toHaveBeenCalledWith("preview-1");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(within(section).getByRole("heading", { name: "Scout" })).toBeInTheDocument();
  });

  it("TP-MAN-10 an update says what changed from the agent it replaces", async () => {
    const preview = manifestPreview({
      replaces: true,
      items: [
        { text: "Runs on Anthropic, model claude-haiku-5-5", change: "unchanged" },
        { text: "Deletes files without asking", change: "wider" },
        { text: "Spends up to $0.05 a run", change: "removed" },
      ],
    });
    const section = await renderSection(spied(customAgentsApi([customAgent()], preview)));
    await choose(section);
    const dialog = screen.getByRole("dialog", { name: "Update Scout?" });
    expect(dialog).toHaveTextContent("lets Scout do more than before");
    const rows = within(dialog).getAllByRole("listitem").map((row) => row.textContent);
    expect(rows).toContain("Deletes files without askingMore");
    expect(rows).toContain("Spends up to $0.05 a runGone");
    expect(within(dialog).getByRole("button", { name: "Update Scout" })).toBeEnabled();
  });

  it("TP-MAN-10 a manifest the core refuses says why", async () => {
    const api = spied(
      customAgentsApi([], null, {
        choose: async () => {
          throw "There's already an agent called Grok.";
        },
      }),
    );
    const section = await renderSection(api);
    await choose(section);
    expect(within(section).getByRole("alert")).toHaveTextContent("There's already an agent called Grok.");
  });

  it("TP-MAN-10 an import that fails keeps the summary open and says why", async () => {
    const api = spied(
      customAgentsApi([], manifestPreview(), {
        import: async () => {
          throw "The manifest changed since you reviewed it. Choose it again to review the new one.";
        },
      }),
    );
    const section = await renderSection(api);
    await choose(section);
    const dialog = screen.getByRole("dialog", { name: "Import Scout?" });
    await act(async () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "Import Scout" }));
    });
    expect(screen.getByRole("dialog", { name: "Import Scout?" })).toHaveTextContent(
      "The manifest changed since you reviewed it.",
    );
  });

  it("TP-MAN-10 an imported agent shows read-only, as its manifest says", async () => {
    const scout = customAgent({ keyConnected: false });
    const section = await renderSection(spied(customAgentsApi([scout])));
    const card = within(section).getByRole("article", { name: "Scout" });
    expect(card).toHaveTextContent("Anthropic");
    expect(card).toHaveTextContent("claude-haiku-5-5");
    expect(card).toHaveTextContent(scout.persona);
    for (const item of scout.items) expect(card).toHaveTextContent(item.text);
    expect(card).toHaveTextContent("Connect your Anthropic key under API keys to use it");
    expect(card).toHaveTextContent("import its manifest again");
    expect(within(card).queryByRole("textbox")).not.toBeInTheDocument();
    expect(within(card).queryByRole("switch")).not.toBeInTheDocument();
    expect(within(card).queryByRole("combobox")).not.toBeInTheDocument();
  });

  it("TP-MAN-10 removing asks first, then removes it", async () => {
    const api = spied(customAgentsApi([customAgent()]));
    const section = await renderSection(api);
    const card = within(section).getByRole("article", { name: "Scout" });
    await act(async () => {
      fireEvent.click(within(card).getByRole("button", { name: "Remove Scout" }));
    });
    const dialog = screen.getByRole("dialog", { name: "Remove Scout?" });
    expect(dialog).toHaveTextContent("~/Corral/Scout");
    expect(api.remove).not.toHaveBeenCalled();
    await act(async () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "Remove Scout" }));
    });
    expect(api.remove).toHaveBeenCalledWith("custom-scout");
    expect(section).toHaveTextContent("No imported agents yet");
  });
});
