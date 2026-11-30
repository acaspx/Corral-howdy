import { useCallback, useEffect, useId, useState } from "react";
import { Alert, AlertDescription } from "@/components/glaze/ui/alert";
import { Button } from "@/components/glaze/ui/button";
import { Card, CardContent, CardFooter } from "@/components/glaze/ui/card";
import { CopyButton } from "@/components/glaze/ui/copy-button";
import { DataList, DataListItem, DataListLabel, DataListValue } from "@/components/glaze/ui/data-list";
import {
  Dialog,
  DialogAction,
  DialogBody,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/glaze/ui/dialog";
import { Field, FieldDescription, FieldLabel } from "@/components/glaze/ui/field";
import { Input } from "@/components/glaze/ui/input";
import { Status } from "@/components/glaze/ui/status";
import type { ClaudeCodeStatus } from "./bindings";
import { claudeCodeApi, type ClaudeCodeApi } from "./claudeCodeApi";
import { errorText } from "./keys";

/** How much of the SHA-256 the section shows: enough to tell two builds apart at a glance. */
const FINGERPRINT_CHARS = 12;

/**
 * Claude Code (ADR-017, TP-ACP-16): install Anthropic's adapter, add it, and see what Corral can
 * and can't stop before it joins the corral. It runs on the Anthropic API key; Anthropic doesn't
 * let other apps use a Claude plan, so the section never offers one.
 */
export function ClaudeCode({ api = claudeCodeApi }: { api?: ClaudeCodeApi }) {
  const [status, setStatus] = useState<ClaudeCodeStatus | null>(null);
  const [path, setPath] = useState("");
  const [reviewing, setReviewing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const headingId = useId();
  const gapsId = useId();

  const show = useCallback((next: ClaudeCodeStatus) => {
    setStatus(next);
    // Offer the adapter the core found, unless the user already typed a path.
    if (next.added === null) setPath((typed) => (typed.trim() === "" ? (next.found[0] ?? "") : typed));
  }, []);

  useEffect(() => {
    let live = true;
    api.status().then(
      (s) => live && show(s),
      (e: unknown) => live && setError(`Couldn't check Claude Code: ${errorText(e)}`),
    );
    return () => {
      live = false;
    };
  }, [api, show]);

  /** Look again: the core looks for the adapter where npm installs it. */
  async function load() {
    setError(null);
    try {
      show(await api.status());
    } catch (e: unknown) {
      setError(`Couldn't check Claude Code: ${errorText(e)}`);
    }
  }

  async function add() {
    try {
      show(await api.add(path.trim()));
    } catch (e: unknown) {
      // The dialog stays open and shows why.
      throw new Error(errorText(e), { cause: e });
    }
  }

  async function remove() {
    setBusy(true);
    setError(null);
    try {
      const next = await api.remove();
      setPath("");
      show(next);
    } catch (e: unknown) {
      setError(`Couldn't remove Claude Code: ${errorText(e)}`);
    } finally {
      setBusy(false);
    }
  }

  const gaps = status?.gaps ?? [];
  const gapList = (
    <ul aria-labelledby={gapsId} className="flex list-disc flex-col gap-1 ps-4 type-body-sm text-text-2">
      {gaps.map((gap) => (
        <li key={gap}>{gap}</li>
      ))}
    </ul>
  );

  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3">
      <div className="flex flex-col gap-1">
        <h2 id={headingId} className="type-heading">
          Claude Code
        </h2>
        <p className="type-body-sm text-text-2">
          Run Claude Code from the corral on your Anthropic API key. Anthropic doesn't let other apps
          use a Claude Pro or Max plan, so Corral never asks for one. Each edit and command it asks
          about waits for you.
        </p>
      </div>
      {status && (
        <Card>
          {status.added ? (
            <>
              <CardContent>
                {status.keyConnected ? (
                  <Status status="ok" size="sm">
                    In the corral
                  </Status>
                ) : (
                  <Status status="warn" size="sm">
                    Connect your Anthropic key under API keys to use it
                  </Status>
                )}
                <DataList>
                  <DataListItem>
                    <DataListLabel>Adapter</DataListLabel>
                    <DataListValue mono>{status.added.program}</DataListValue>
                  </DataListItem>
                  <DataListItem>
                    <DataListLabel>Fingerprint</DataListLabel>
                    <DataListValue mono>{status.added.sha256.slice(0, FINGERPRINT_CHARS)}</DataListValue>
                  </DataListItem>
                </DataList>
                <div className="flex flex-col gap-1">
                  <p id={gapsId} className="type-label">
                    What Corral can't see or stop
                  </p>
                  {gapList}
                </div>
              </CardContent>
              <CardFooter>
                <Button variant="secondary" size="sm" pending={busy} onClick={() => void remove()}>
                  Remove
                </Button>
              </CardFooter>
            </>
          ) : (
            <>
              <CardContent>
                <div className="flex flex-col gap-1">
                  <p className="type-body-sm text-text-2">
                    Install Anthropic's adapter for Claude Code in Terminal, then add it here.
                  </p>
                  <div className="flex items-center gap-2">
                    <code className="mono min-w-0 [overflow-wrap:anywhere]">{status.install}</code>
                    <CopyButton value={status.install} label="command" />
                  </div>
                </div>
                <Field>
                  <FieldLabel>Adapter path</FieldLabel>
                  <Input mono autoComplete="off" spellCheck={false} value={path} onValueChange={setPath} />
                  {status.found.length > 0 && (
                    <FieldDescription>Corral found the adapter where npm installs it.</FieldDescription>
                  )}
                </Field>
              </CardContent>
              <CardFooter>
                <Button variant="secondary" size="sm" onClick={() => void load()}>
                  Look again
                </Button>
                <Button size="sm" disabled={path.trim() === ""} onClick={() => setReviewing(true)}>
                  Review and add
                </Button>
              </CardFooter>
            </>
          )}
        </Card>
      )}
      {status?.problem && (
        <Alert status="warn">
          <AlertDescription>{status.problem}</AlertDescription>
        </Alert>
      )}
      {error && (
        <Alert status="fail">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      <Dialog open={reviewing} onOpenChange={setReviewing}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Add Claude Code?</DialogTitle>
            <DialogDescription>
              Corral will run the adapter at <span className="mono [overflow-wrap:anywhere]">{path.trim()}</span>{" "}
              on your Anthropic key, and only while that file stays the same.
            </DialogDescription>
          </DialogHeader>
          <DialogBody className="flex flex-col gap-1">
            <p id={`${gapsId}-review`} className="type-label">
              What Corral can't see or stop
            </p>
            <ul
              aria-labelledby={`${gapsId}-review`}
              className="flex list-disc flex-col gap-1 ps-4 type-body-sm text-text-2"
            >
              {gaps.map((gap) => (
                <li key={gap}>{gap}</li>
              ))}
            </ul>
          </DialogBody>
          <DialogFooter>
            <DialogClose>Cancel</DialogClose>
            <DialogAction onAction={add}>Add Claude Code</DialogAction>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}
