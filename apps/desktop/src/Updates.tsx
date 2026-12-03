import { useEffect, useId, useState } from "react";
import { Alert, AlertDescription } from "@/components/glaze/ui/alert";
import { Button } from "@/components/glaze/ui/button";
import { Card, CardContent } from "@/components/glaze/ui/card";
import {
  Field,
  FieldContent,
  FieldDescription,
  FieldLabel,
} from "@/components/glaze/ui/field";
import { Switch } from "@/components/glaze/ui/switch";
import { errorText } from "./keys";
import {
  updatesApi as defaultApi,
  type UpdatesApi,
  type UpdateView,
} from "./updatesApi";

/** "2 are working now", "1 is working now". */
function workingNow(n: number): string {
  return `${n} ${n === 1 ? "is" : "are"} working now.`;
}

/**
 * The main window's Updates section (M8 item 2; decided 2026-12-03, TP-UPD-11): the version
 * running, what the last check found, and "Update and restart", only when no agent is working.
 * Corral checks on launch and once a day by itself. Beta updates are a switch.
 */
export function Updates({ api = defaultApi }: { api?: UpdatesApi }) {
  const [view, setView] = useState<UpdateView | null>(null);
  const [busy, setBusy] = useState<"check" | "beta" | "install" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const headingId = useId();

  useEffect(() => {
    let live = true;
    let asked: Promise<UpdateView>;
    try {
      asked = api.status();
    } catch (e: unknown) {
      asked = Promise.reject(e);
    }
    asked.then(
      (v) => live && setView(v),
      (e: unknown) => live && setError(errorText(e)),
    );
    return () => {
      live = false;
    };
  }, [api]);

  async function run(
    kind: "check" | "beta" | "install",
    ask: () => Promise<UpdateView | null>,
  ) {
    setBusy(kind);
    setError(null);
    try {
      const next = await ask();
      if (next) setView(next);
    } catch (e: unknown) {
      setError(errorText(e));
    } finally {
      setBusy(null);
    }
  }

  const checked =
    view?.checkedAtMs != null
      ? `Checked ${new Date(view.checkedAtMs).toLocaleString()}.`
      : "Not checked yet.";

  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3">
      <div className="flex flex-col gap-1">
        <h2 id={headingId} className="type-heading">
          Updates
        </h2>
        <p className="type-body-sm text-text-2">
          Corral checks once a day and asks before installing. It never restarts
          while an agent is working.
        </p>
      </div>
      {view && !view.enabled && (
        <p className="type-body-sm text-text-2">
          This build of Corral doesn't update itself. Releases from GitHub do.
        </p>
      )}
      {view?.enabled && (
        <Card>
          <CardContent className="gap-4">
            {view.available ? (
              <div className="flex flex-col gap-3">
                <p className="type-body">
                  Corral {view.available.version} is out. You have{" "}
                  {view.current}.
                </p>
                {view.available.notes && (
                  <p className="max-w-measure whitespace-pre-line type-body-sm text-text-2">
                    {view.available.notes}
                  </p>
                )}
                <div className="flex flex-wrap items-center gap-3">
                  <Button
                    size="sm"
                    disabled={
                      !view.canInstall || (busy !== null && busy !== "install")
                    }
                    pending={busy === "install"}
                    pendingLabel="Installing"
                    onClick={() =>
                      void run("install", async () => {
                        await api.install();
                        return null;
                      })
                    }
                  >
                    Update and restart
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    pending={busy === "check"}
                    pendingLabel="Checking"
                    disabled={busy !== null && busy !== "check"}
                    onClick={() => void run("check", () => api.check())}
                  >
                    Check now
                  </Button>
                </div>
                {view.working > 0 && (
                  <p className="type-body-sm text-text-2">
                    Corral restarts to update once no agent is working.{" "}
                    {workingNow(view.working)}
                  </p>
                )}
              </div>
            ) : (
              <div className="flex flex-wrap items-center gap-3">
                <p className="me-auto type-body">
                  Corral {view.current} is up to date.{" "}
                  <span className="type-body-sm text-text-2">{checked}</span>
                </p>
                <Button
                  size="sm"
                  variant="secondary"
                  pending={busy === "check"}
                  pendingLabel="Checking"
                  disabled={busy !== null && busy !== "check"}
                  onClick={() => void run("check", () => api.check())}
                >
                  Check now
                </Button>
              </div>
            )}
            <Field orientation="horizontal">
              <Switch
                checked={view.beta}
                disabled={busy !== null}
                onCheckedChange={() =>
                  void run("beta", () => api.setBeta(!view.beta))
                }
              />
              <FieldContent>
                <FieldLabel>Get beta updates</FieldLabel>
                <FieldDescription>
                  New features a little early. Betas can have rough edges;
                  turning this off waits for the next release rather than going
                  back.
                </FieldDescription>
              </FieldContent>
            </Field>
          </CardContent>
        </Card>
      )}
      {(error ?? view?.error) && (
        <Alert status="fail">
          <AlertDescription>{error ?? view?.error}</AlertDescription>
        </Alert>
      )}
    </section>
  );
}
