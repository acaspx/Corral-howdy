import type { Meta, StoryObj } from "@storybook/react-vite";
import { Updates } from "./Updates";
import { never, updateOut, updatesApi, upToDate } from "./fixtures/apis";

const meta = {
  title: "Main window/Updates",
  component: Updates,
  args: { api: updatesApi() },
} satisfies Meta<typeof Updates>;
export default meta;
type Story = StoryObj<typeof meta>;

/** Up to date, with when it was checked. */
export const UpToDate: Story = {};

/** Still asking the core. */
export const Loading: Story = {
  args: { api: updatesApi(upToDate, { status: () => never() }) },
};

/** An update is out: what changed, and Update and restart. */
export const UpdateOut: Story = { args: { api: updatesApi(updateOut) } };

/** An update is out while two agents work: it waits. */
export const WaitingForAgents: Story = {
  args: { api: updatesApi({ ...updateOut, working: 2, canInstall: false }) },
};

/** Beta updates on. */
export const Beta: Story = {
  args: { api: updatesApi({ ...upToDate, beta: true }) },
};

/** Not checked yet. */
export const NotChecked: Story = {
  args: { api: updatesApi({ ...upToDate, checkedAtMs: null }) },
};

/** The last check failed. */
export const CheckFailed: Story = {
  args: {
    api: updatesApi({
      ...upToDate,
      error:
        "Couldn't check for updates: GitHub and studioacas.com couldn't be reached.",
    }),
  },
};

/** A build without the update key, such as `just dev`. */
export const NoUpdates: Story = {
  args: { api: updatesApi({ ...upToDate, enabled: false, checkedAtMs: null }) },
};
