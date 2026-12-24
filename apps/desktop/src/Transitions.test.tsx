import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import type { OnboardingStatus } from "./bindings";
import {
  claudeCodeApi,
  customAgentsApi,
  grokFirst,
  keyApi,
  onboardingApi,
  planApi,
} from "./fixtures/apis";
import { KeyIntake } from "./KeyIntake";
import type { KeyApi, Provider } from "./keys";
import type { OnboardingApi } from "./onboardingApi";
import { Welcome } from "./Welcome";

// TP-ONB-12..14, TP-SETUP-07: the transitions adapted from transitions.dev (src/motion.css).
// jsdom runs no animations, so these check the hooks the CSS keys on: the class that starts a
// shake, the check's state, and the side a step comes in from. Reduce Motion is the CSS's job:
// Glaze zeroes the duration tokens every rule reads, which the last test holds it to.

const empty: OnboardingStatus = { done: false, agents: [] };
const KEY = "xai-Q7v2LmN9pRt4sWx8yZa3bCd5eFg6hJk1"; // gitleaks:allow (made-up test key)

async function welcome(over: { onboarding?: OnboardingApi; keys?: KeyApi } = {}) {
  render(
    <Welcome
      onboardingApi={over.onboarding ?? onboardingApi()}
      keyApi={over.keys ?? keyApi()}
      planApi={planApi()}
      claudeCodeApi={claudeCodeApi()}
      customApi={customAgentsApi()}
      onDone={() => {}}
    />,
  );
  await act(async () => {});
}

function pick(name: string) {
  const agents = screen.getByRole("radiogroup", { name: "Agents" });
  fireEvent.click(within(agents).getByRole("radio", { name }));
}

/** The element that shakes: the field's own box. */
function shaker(field: HTMLElement) {
  const box = field.closest(".corral-shake");
  if (!box) throw new Error("the field isn't inside a .corral-shake box");
  return box;
}

/** The ok line's glyph, if it's the drawn check. */
function check(alert: HTMLElement) {
  return alert.querySelector(".corral-check");
}

async function connectIn(step: HTMLElement, label: string) {
  fireEvent.change(within(step).getByLabelText(label), { target: { value: "xai-abcd1234" } });
  await act(async () => {});
  await act(async () => {
    fireEvent.click(within(step).getByRole("button", { name: "Connect" }));
  });
}

describe("Transitions", () => {
  it("TP-ONB-12 a rejected key shakes its field once and marks it until you type", async () => {
    const connect = vi.fn(async () => Promise.reject("xAI didn't accept this key."));
    await welcome({ keys: keyApi({}, { connect }) });
    pick("Grok");
    const step = screen.getByRole("region", { name: "Connect Grok" });
    const field = within(step).getByLabelText("xAI API key");
    expect(shaker(field)).not.toHaveClass("is-shaking");
    await connectIn(step, "xAI API key");
    await act(async () => {
      await new Promise((r) => requestAnimationFrame(r));
    });
    expect(shaker(field)).toHaveClass("is-shaking");
    expect(field).toHaveAttribute("aria-invalid", "true");
    expect(within(step).getByRole("alert")).toHaveTextContent("xAI didn't accept this key.");
    // The shake ends on its own; the mark stays until the key is typed again.
    fireEvent.animationEnd(shaker(field));
    expect(shaker(field)).not.toHaveClass("is-shaking");
    expect(field).toHaveAttribute("aria-invalid", "true");
    fireEvent.change(field, { target: { value: "x" } });
    await act(async () => {});
    expect(field).not.toHaveAttribute("aria-invalid", "true");
  });

  it("TP-ONB-13 when an agent connects, its line opens with the drawn check", async () => {
    let status = empty;
    const onboarding = onboardingApi(empty, { status: vi.fn(async () => status) });
    const connect = vi.fn(async (provider: "xai", key: string) => {
      status = { done: false, agents: [grokFirst] };
      return { status: { provider, configured: true, last4: key.slice(-4) }, checked: true };
    });
    await welcome({ onboarding, keys: keyApi({}, { connect }) });
    pick("Grok");
    const step = screen.getByRole("region", { name: "Connect Grok" });
    await connectIn(step, "xAI API key");
    const line = within(step).getByRole("status");
    expect(line).toHaveTextContent("xAI connected.");
    const glyph = check(line);
    expect(glyph).toHaveAttribute("data-state", "in");
    expect(glyph).toHaveAttribute("aria-hidden", "true");
    // A refusal keeps Glaze's own glyph: the check is for success only.
    expect(shaker(within(step).getByLabelText("xAI API key"))).not.toHaveClass("is-shaking");
  });

  it("TP-ONB-14 each step slides in from the side it comes from", async () => {
    let status = empty;
    const onboarding = onboardingApi(empty, { status: vi.fn(async () => status) });
    await welcome({ onboarding });
    const sideOf = (name: string) => screen.getByRole("region", { name }).closest(".corral-step");
    pick("Claude");
    expect(sideOf("Connect Claude")).toHaveAttribute("data-from", "end");
    pick("GPT"); // further down the list
    expect(sideOf("Connect GPT")).toHaveAttribute("data-from", "end");
    pick("Grok"); // further up
    expect(sideOf("Connect Grok")).toHaveAttribute("data-from", "start");
    status = { done: false, agents: [grokFirst] };
    await act(async () => {
      await new Promise((r) => setTimeout(r, 1_600));
    });
    expect(sideOf("Give Grok a first task")).toHaveAttribute("data-from", "end");
  });

  it("TP-SETUP-07 in the settings, a rejected key shakes and a connected one gets the check", async () => {
    let refuse = true;
    const api: KeyApi = {
      status: vi.fn(async (provider: Provider) => ({ provider, configured: false, last4: null })),
      identify: vi.fn(async (key: string) => (key.startsWith("xai-") ? "xai" : null)),
      connect: vi.fn(async (provider: Provider) => {
        if (refuse) throw "xAI didn't accept this key.";
        return { status: { provider, configured: true, last4: "hJk1" }, checked: true };
      }),
      remove: vi.fn(async (provider: Provider) => ({ provider, configured: false, last4: null })),
    };
    render(<KeyIntake api={api} />);
    await act(async () => {});
    const field = screen.getByLabelText("API key");
    const paste = async () => {
      await act(async () => {
        fireEvent.change(field, { target: { value: KEY } });
      });
      await act(async () => {
        fireEvent.click(screen.getByRole("button", { name: "Connect" }));
      });
      await act(async () => {
        await new Promise((r) => requestAnimationFrame(r));
      });
    };
    await paste();
    expect(shaker(field)).toHaveClass("is-shaking");
    expect(field).toHaveAttribute("aria-invalid", "true");
    fireEvent.animationEnd(shaker(field));
    refuse = false;
    await paste();
    expect(field).not.toHaveAttribute("aria-invalid", "true");
    expect(shaker(field)).not.toHaveClass("is-shaking");
    expect(check(screen.getByRole("status"))).toHaveAttribute("data-state", "in");
  });

  it("TP-SETUP-07 the transitions read only Glaze's tokens, and stand still under Reduce Motion", () => {
    const css = readFileSync(resolve(__dirname, "motion.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    // No raw durations or lengths: each comes from a Glaze token, which Reduce Motion zeroes.
    expect(css.match(/\b\d+(\.\d+)?m?s\b/g)).toBeNull();
    expect((css.match(/\b\d+(\.\d+)?px\b/g) ?? []).filter((v) => v !== "0px")).toEqual([]);
    expect(css).toMatch(/@media \(prefers-reduced-motion: reduce\)[\s\S]*animation: none/);
    // Nothing springs (Glaze foundations: motion).
    expect(css).not.toMatch(/cubic-bezier/);
  });
});
