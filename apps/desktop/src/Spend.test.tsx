import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { agentApi, agentView, gptOnPlanView } from "./fixtures/apis";
import { Spend } from "./Spend";

// TP-SPEND-01..02: the main window's Spend section (UI review 2026-12-08, finding 2). What each
// agent has spent this month against its monthly cap, from the same view as the agent editor.

async function show(api = agentApi()) {
  render(<Spend api={api} />);
  await act(async () => {});
}

function row(name: string) {
  return screen.getByRole("row", { name: new RegExp(`^${name}\\b`) });
}

describe("Spend", () => {
  it("TP-SPEND-01 lists each agent's spend this month against its cap, own or default", async () => {
    await show(
      agentApi([
        agentView(),
        agentView({ agent: "grok", name: "Grok", monthlyCapMicroUsd: 7_500_000, spentMicroUsd: 1_250_000 }),
      ]),
    );
    expect(screen.getByRole("heading", { level: 2, name: "Spend" })).toBeInTheDocument();
    expect(row("Claude")).toHaveTextContent("$3.42");
    expect(row("Claude")).toHaveTextContent("$25.00");
    expect(row("Grok")).toHaveTextContent("$1.25");
    expect(row("Grok")).toHaveTextContent("$7.50");
    expect(screen.getByText("All agents together: $4.67 of $100.00 this month.")).toBeInTheDocument();
  });

  it("TP-SPEND-01 an agent on the ChatGPT plan has no dollar cap, and spend not counted yet says so", async () => {
    await show(agentApi([agentView({ spentMicroUsd: null }), gptOnPlanView()]));
    expect(row("Claude")).toHaveTextContent("Not counted yet");
    expect(row("GPT")).toHaveTextContent("On your ChatGPT plan");
    expect(within(row("GPT")).queryByText(/\$/)).not.toBeInTheDocument();
  });

  it("TP-SPEND-02 a failed load says so, and Refresh loads again", async () => {
    let fail = true;
    const list = vi.fn(async () => {
      if (fail) throw "The corral isn't open yet.";
      return [agentView()];
    });
    await show(agentApi([], { list }));
    expect(screen.getByText("Couldn't load spend: The corral isn't open yet.")).toBeInTheDocument();
    fail = false;
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    });
    expect(list).toHaveBeenCalledTimes(2);
    expect(row("Claude")).toHaveTextContent("$3.42");
    expect(screen.queryByText(/Couldn't load spend/)).not.toBeInTheDocument();
  });
});
