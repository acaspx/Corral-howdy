import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { updateOut, updatesApi, upToDate } from "./fixtures/apis";
import { Updates } from "./Updates";
import type { UpdatesApi } from "./updatesApi";

// TP-UPD-11: the main window's Updates section (M8 item 2; decided 2026-12-03). It shows the
// version running, what the last check found, and offers "Update and restart" only when no agent
// is working. Beta updates are a switch. The core checks, decides and installs
// (apps/desktop/src-tauri/src/updates.rs).

async function show(api: UpdatesApi) {
  render(<Updates api={api} />);
  await act(async () => {});
  return screen.getByRole("region", { name: "Updates" });
}

describe("Updates", () => {
  it("TP-UPD-11 up to date: the version, when it was checked, and Check now", async () => {
    const api = updatesApi(upToDate, { check: vi.fn(async () => upToDate) });
    const section = await show(api);
    expect(section).toHaveTextContent("Corral 0.1.0 is up to date.");
    expect(section).toHaveTextContent("Checked");
    await act(async () => {
      fireEvent.click(
        within(section).getByRole("button", { name: "Check now" }),
      );
    });
    expect(api.check).toHaveBeenCalled();
    expect(
      within(section).queryByRole("button", { name: /Update and restart/ }),
    ).not.toBeInTheDocument();
  });

  it("TP-UPD-11 an update that's out: its version, what changed, and Update and restart", async () => {
    const api = updatesApi(updateOut, { install: vi.fn(async () => {}) });
    const section = await show(api);
    expect(section).toHaveTextContent("Corral 0.2.0 is out. You have 0.1.0.");
    expect(section).toHaveTextContent("The corral can live on any display.");
    await act(async () => {
      fireEvent.click(
        within(section).getByRole("button", { name: "Update and restart" }),
      );
    });
    expect(api.install).toHaveBeenCalled();
  });

  it("TP-UPD-11 while an agent is working, it waits and says why", async () => {
    const section = await show(
      updatesApi({ ...updateOut, working: 2, canInstall: false }),
    );
    expect(
      within(section).getByRole("button", { name: "Update and restart" }),
    ).toBeDisabled();
    expect(section).toHaveTextContent(
      "Corral restarts to update once no agent is working. 2 are working now.",
    );
  });

  it("TP-UPD-11 a refused install says why", async () => {
    const section = await show(
      updatesApi(updateOut, {
        install: async () =>
          Promise.reject("The update didn't install: no network"),
      }),
    );
    await act(async () => {
      fireEvent.click(
        within(section).getByRole("button", { name: "Update and restart" }),
      );
    });
    expect(section).toHaveTextContent("The update didn't install: no network");
  });

  it("TP-UPD-11 beta updates are a switch", async () => {
    const api = updatesApi(upToDate, {
      setBeta: vi.fn(async (on: boolean) => ({ ...upToDate, beta: on })),
    });
    const section = await show(api);
    const beta = within(section).getByRole("switch", {
      name: "Get beta updates",
    });
    expect(beta).not.toBeChecked();
    await act(async () => {
      fireEvent.click(beta);
    });
    expect(api.setBeta).toHaveBeenCalledWith(true);
    expect(
      within(section).getByRole("switch", { name: "Get beta updates" }),
    ).toBeChecked();
  });

  it("TP-UPD-11 a check that failed says why", async () => {
    const section = await show(
      updatesApi({ ...upToDate, error: "Couldn't check for updates: offline" }),
    );
    expect(section).toHaveTextContent("Couldn't check for updates: offline");
  });

  it("TP-UPD-11 a build that doesn't update itself says so, with nothing to press", async () => {
    const section = await show(
      updatesApi({ ...upToDate, enabled: false, checkedAtMs: null }),
    );
    expect(section).toHaveTextContent(
      "This build of Corral doesn't update itself.",
    );
    expect(within(section).queryByRole("button")).not.toBeInTheDocument();
    expect(within(section).queryByRole("switch")).not.toBeInTheDocument();
  });
});
