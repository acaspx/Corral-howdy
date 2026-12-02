import { act, render, screen } from "@testing-library/react";
import { App } from "./App";
import { keyApi, onboardingApi } from "./fixtures/apis";

// TP-ONB-10: until onboarding is done the window shows the welcome flow, not the settings page;
// once it's done, or if the core can't say, the settings page shows as before.

async function renderApp(onboarding: Parameters<typeof App>[0]["onboardingApi"]) {
  render(<App keyApi={keyApi()} onboardingApi={onboarding} />);
  await act(async () => {});
}

describe("App and onboarding", () => {
  it("TP-ONB-10 a first launch shows the welcome flow instead of the settings", async () => {
    await renderApp(onboardingApi());
    expect(screen.getByRole("heading", { level: 1, name: "Welcome to Corral" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { level: 2, name: "Traces" })).not.toBeInTheDocument();
  });

  it("TP-ONB-10 once onboarding is done, the settings show", async () => {
    await renderApp(onboardingApi({ done: true, agents: [] }));
    expect(screen.getByRole("heading", { level: 1, name: "Corral" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 2, name: "Traces" })).toBeInTheDocument();
  });

  it("TP-ONB-10 if the core can't say, the settings show", async () => {
    await renderApp(onboardingApi(undefined, { status: async () => Promise.reject("not yet") }));
    expect(screen.getByRole("heading", { level: 2, name: "Traces" })).toBeInTheDocument();
  });

  it("TP-ONB-10 skipping moves to the settings", async () => {
    await renderApp(onboardingApi());
    await act(async () => {
      screen.getByRole("button", { name: "Skip setup" }).click();
    });
    expect(screen.getByRole("heading", { level: 2, name: "Traces" })).toBeInTheDocument();
  });
});
