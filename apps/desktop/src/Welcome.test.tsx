import { act, fireEvent, render, screen, within } from "@testing-library/react";
import type { OnboardingStatus } from "./bindings";
import {
  claudeCodeApi,
  customAgentsApi,
  grokFirst,
  keyApi,
  onboardingApi,
  planApi,
} from "./fixtures/apis";
import type { KeyApi } from "./keys";
import { FIRST_TASK, type OnboardingApi } from "./onboardingApi";
import { Welcome } from "./Welcome";

// TP-ONB-07..10: the welcome flow (M8 item 4; decided 2026-12-02). Until onboarding is done, the
// main window shows this instead of the settings page: pick an agent, connect it, give it a first
// task. Adding a custom agent is the last choice. The core keeps whether it's done and sends the
// one first task (apps/desktop/src-tauri/src/onboarding.rs).

const empty: OnboardingStatus = { done: false, agents: [] };

async function show(
  over: { onboarding?: OnboardingApi; keys?: KeyApi; onDone?: () => void } = {},
) {
  render(
    <Welcome
      onboardingApi={over.onboarding ?? onboardingApi()}
      keyApi={over.keys ?? keyApi()}
      planApi={planApi()}
      claudeCodeApi={claudeCodeApi()}
      customApi={customAgentsApi()}
      onDone={over.onDone ?? (() => {})}
    />,
  );
  await act(async () => {});
}

// The choices are a radio group (UI review 2026-12-08): one Tab stop, arrows move, and the whole
// row, name and description, picks.
function agents() {
  return screen.getByRole("radiogroup", { name: "Agents" });
}

function choices() {
  return within(agents()).getAllByRole("radio");
}

/** A radio's name: the label it's tied to. */
function nameOf(radio: HTMLElement) {
  return document.getElementById(radio.getAttribute("aria-labelledby") ?? "")?.textContent;
}

function pick(name: string) {
  fireEvent.click(within(agents()).getByRole("radio", { name }));
}

describe("Welcome", () => {
  it("TP-ONB-07 offers each agent, adding a custom one last, with nothing picked yet", async () => {
    await show();
    expect(screen.getByRole("heading", { level: 1, name: "Welcome to Corral" })).toBeInTheDocument();
    expect(choices().map(nameOf)).toEqual([
      "Grok",
      "Claude",
      "Muse Spark",
      "GPT",
      "Claude Code",
      "Add a custom agent",
    ]);
    expect(choices().every((r) => r.getAttribute("aria-checked") === "false")).toBe(true);
    expect(screen.queryByRole("heading", { name: /^Connect/ })).not.toBeInTheDocument();
  });

  it("TP-ONB-07 picking Grok asks for an xAI key and links to where one is made", async () => {
    const onboarding = onboardingApi(empty, { openKeyPage: vi.fn(async () => {}) });
    await show({ onboarding });
    pick("Grok");
    expect(within(agents()).getByRole("radio", { name: "Grok" })).toHaveAttribute("aria-checked", "true");
    const step = screen.getByRole("region", { name: "Connect Grok" });
    fireEvent.click(within(step).getByRole("button", { name: "Get a key at console.x.ai" }));
    expect(onboarding.openKeyPage).toHaveBeenCalledWith("xai");
    expect(within(step).getByLabelText("xAI API key")).toHaveValue("");
  });

  it("TP-ONB-07 a click on a choice's description picks it too, and the description is read with it", async () => {
    await show();
    fireEvent.click(screen.getByText("Runs on an Anthropic API key."));
    const claude = within(agents()).getByRole("radio", { name: "Claude" });
    expect(claude).toHaveAttribute("aria-checked", "true");
    expect(claude).toHaveAccessibleDescription("Runs on an Anthropic API key.");
    expect(screen.getByRole("region", { name: "Connect Claude" })).toBeInTheDocument();
  });

  it("TP-ONB-08 a key connects, the field clears, and the first task follows once Grok joins", async () => {
    let status = empty;
    const onboarding = onboardingApi(empty, { status: vi.fn(async () => status) });
    const connect = vi.fn(async (provider: "xai", key: string) => {
      status = { done: false, agents: [grokFirst] };
      return { status: { provider, configured: true, last4: key.slice(-4) }, checked: true };
    });
    await show({ onboarding, keys: keyApi({}, { connect }) });
    pick("Grok");
    const step = screen.getByRole("region", { name: "Connect Grok" });
    fireEvent.change(within(step).getByLabelText("xAI API key"), { target: { value: "xai-abcd1234" } });
    await act(async () => {});
    await act(async () => {
      fireEvent.click(within(step).getByRole("button", { name: "Connect" }));
    });
    expect(connect).toHaveBeenCalledWith("xai", "xai-abcd1234");
    expect(within(step).getByLabelText("xAI API key")).toHaveValue("");
    expect(step).toHaveTextContent("xAI connected.");
    const task = screen.getByRole("region", { name: "Give Grok a first task" });
    expect(within(task).getByLabelText("Task")).toHaveValue(FIRST_TASK);
  });

  it("TP-ONB-08 a key from another provider is called out and can't connect here", async () => {
    await show();
    pick("Claude");
    const step = screen.getByRole("region", { name: "Connect Claude" });
    fireEvent.change(within(step).getByLabelText("Anthropic API key"), {
      target: { value: "xai-abcd1234" },
    });
    await act(async () => {});
    expect(step).toHaveTextContent("That looks like an xAI key, not an Anthropic key.");
    // The field itself is marked, and says why (UI review 2026-12-08).
    const field = within(step).getByLabelText("Anthropic API key");
    expect(field).toHaveAttribute("aria-invalid", "true");
    expect(field).toHaveAccessibleDescription("That looks like an xAI key, not an Anthropic key.");
    expect(within(step).getByRole("button", { name: "Connect" })).toBeDisabled();
    fireEvent.change(field, { target: { value: "" } });
    await act(async () => {});
    expect(field).not.toHaveAttribute("aria-invalid", "true");
  });

  it("TP-ONB-08 GPT offers a ChatGPT plan or an OpenAI key", async () => {
    await show();
    pick("GPT");
    const step = screen.getByRole("region", { name: "Connect GPT" });
    expect(within(step).getByRole("button", { name: "Sign in with ChatGPT" })).toBeInTheDocument();
    expect(within(step).getByLabelText("OpenAI API key")).toBeInTheDocument();
  });

  it("TP-ONB-08 Claude Code shows its adapter's setup and the Anthropic key", async () => {
    await show();
    pick("Claude Code");
    const step = screen.getByRole("region", { name: "Connect Claude Code" });
    expect(within(step).getByRole("heading", { name: "Claude Code" })).toBeInTheDocument();
    expect(within(step).getByLabelText("Anthropic API key")).toBeInTheDocument();
  });

  it("TP-ONB-08 a custom agent is imported from its manifest, with any provider's key", async () => {
    await show();
    pick("Add a custom agent");
    const step = screen.getByRole("region", { name: "Add a custom agent" });
    expect(within(step).getByRole("heading", { name: "Imported agents" })).toBeInTheDocument();
    expect(within(step).getByRole("heading", { name: "API keys" })).toBeInTheDocument();
  });

  it("TP-ONB-09 the first task goes to the agent, and the flow says where to watch it", async () => {
    const onDone = vi.fn();
    const onboarding = onboardingApi(
      { done: false, agents: [grokFirst] },
      { firstTask: vi.fn(async () => ({ done: true, agents: [grokFirst] })) },
    );
    await show({ onboarding, onDone });
    const task = screen.getByRole("region", { name: "Give Grok a first task" });
    fireEvent.change(within(task).getByLabelText("Task"), { target: { value: "Say hi." } });
    await act(async () => {
      fireEvent.click(within(task).getByRole("button", { name: "Send task" }));
    });
    expect(onboarding.firstTask).toHaveBeenCalledWith("grok", "Say hi.");
    expect(screen.getByRole("status")).toHaveTextContent(
      "Sent to Grok. Watch it work in the corral at the bottom of your screen.",
    );
    fireEvent.click(screen.getByRole("button", { name: "Open settings" }));
    expect(onDone).toHaveBeenCalled();
  });

  it("TP-ONB-09 a refused first task says why and stays", async () => {
    const onboarding = onboardingApi(
      { done: false, agents: [grokFirst] },
      { firstTask: vi.fn(async () => Promise.reject("Grok's key was refused")) },
    );
    await show({ onboarding });
    const task = screen.getByRole("region", { name: "Give Grok a first task" });
    await act(async () => {
      fireEvent.click(within(task).getByRole("button", { name: "Send task" }));
    });
    expect(task).toHaveTextContent("Grok's key was refused");
    expect(within(task).getByRole("button", { name: "Send task" })).toBeEnabled();
  });

  it("TP-ONB-09 with several agents in the corral, the first task asks which", async () => {
    const onboarding = onboardingApi(
      { done: false, agents: [grokFirst, { agent: "claude", name: "Claude" }] },
      { firstTask: vi.fn(async () => ({ done: true, agents: [] })) },
    );
    await show({ onboarding });
    const task = screen.getByRole("region", { name: "Give an agent a first task" });
    fireEvent.change(within(task).getByLabelText("Agent"), { target: { value: "claude" } });
    await act(async () => {
      fireEvent.click(within(task).getByRole("button", { name: "Send task" }));
    });
    expect(onboarding.firstTask).toHaveBeenCalledWith("claude", FIRST_TASK);
  });

  it("TP-ONB-10 Skip setup finishes onboarding and opens the settings", async () => {
    const onDone = vi.fn();
    const onboarding = onboardingApi(empty, { finish: vi.fn(async () => ({ done: true, agents: [] })) });
    await show({ onboarding, onDone });
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Skip setup" }));
    });
    expect(onboarding.finish).toHaveBeenCalled();
    expect(onDone).toHaveBeenCalled();
  });

  it("TP-ONB-11 when the corral can't be checked, Try again asks once more", async () => {
    let fail = true;
    const status = vi.fn(async () => {
      if (fail) throw "The corral isn't open yet.";
      return { done: false, agents: [grokFirst] };
    });
    await show({ onboarding: onboardingApi(empty, { status }) });
    expect(screen.getByText("Couldn't check the corral: The corral isn't open yet.")).toBeInTheDocument();
    fail = false;
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    });
    expect(screen.queryByText(/Couldn't check the corral/)).not.toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Give Grok a first task" })).toBeInTheDocument();
  });
});
