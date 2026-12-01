import { useEffect, useId, useState } from "react";
import { Alert, AlertDescription } from "@/components/glaze/ui/alert";
import { Button } from "@/components/glaze/ui/button";
import { Card, CardContent, CardFooter } from "@/components/glaze/ui/card";
import { DataList, DataListItem, DataListLabel, DataListValue } from "@/components/glaze/ui/data-list";
import { Field, FieldContent, FieldDescription, FieldLabel } from "@/components/glaze/ui/field";
import { Input } from "@/components/glaze/ui/input";
import { NativeSelect } from "@/components/glaze/ui/select";
import { Status } from "@/components/glaze/ui/status";
import { Switch } from "@/components/glaze/ui/switch";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  cellClassName,
} from "@/components/glaze/ui/table";
import { Textarea } from "@/components/glaze/ui/textarea";
import { cn } from "@/lib/glaze/utils";
import { errorText } from "./keys";
import {
  mcpApi,
  type McpAgentView,
  type McpApi,
  type McpServerView,
  type McpToolView,
  type RuleChoice,
} from "./mcpServersApi";

/** A rule as a word, most permissive first. */
const WORDS: Record<RuleChoice, string> = { allow: "Allow", ask: "Ask", deny: "Block" };
const MOST_FIRST: RuleChoice[] = ["allow", "ask", "deny"];

interface SecretRow {
  key: number;
  var: string;
  value: string;
}

interface Draft {
  name: string;
  program: string;
  args: string;
  secrets: SecretRow[];
}

const EMPTY: Draft = { name: "", program: "", args: "", secrets: [] };

/**
 * The MCP server settings (M5 item 6, TP-MCP-60..65): for each agent, its MCP servers (running
 * or why not, the program, the secrets by name), each server's tools with their rules, whether
 * its output is trusted, and a form to add one. The core starts and checks the servers, keeps
 * the secrets in the Keychain and decides every call; this only shows them and sends changes.
 */
export function McpServers({ api = mcpApi }: { api?: McpApi }) {
  const [views, setViews] = useState<McpAgentView[] | null>(null);
  const [agent, setAgent] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft>(EMPTY);
  const [nextKey, setNextKey] = useState(1);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const headingId = useId();

  useEffect(() => {
    let live = true;
    api.list().then(
      (loaded) => {
        if (!live) return;
        setViews(loaded);
        setAgent((current) => current ?? loaded[0]?.agent ?? null);
      },
      (e: unknown) => live && setError(`Couldn't load the MCP servers: ${errorText(e)}`),
    );
    return () => {
      live = false;
    };
  }, [api]);

  const view = views?.find((v) => v.agent === agent) ?? null;

  /** Runs a change; the core answers with every agent's servers as they are now. */
  async function change(send: () => Promise<McpAgentView[]>): Promise<boolean> {
    setBusy(true);
    setError(null);
    try {
      setViews(await send());
      return true;
    } catch (e: unknown) {
      setError(errorText(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function add(current: McpAgentView) {
    const added = await change(() =>
      api.add(current.agent, {
        name: draft.name.trim(),
        program: draft.program.trim(),
        args: draft.args
          .split("\n")
          .map((arg) => arg.trim())
          .filter((arg) => arg.length > 0),
        secrets: draft.secrets.map((s) => ({ var: s.var.trim(), value: s.value })),
      }),
    );
    // The secrets are in the Keychain now; the window keeps none of them.
    if (added) setDraft(EMPTY);
  }

  function pick(next: string) {
    setAgent(next);
    setDraft(EMPTY);
    setError(null);
  }

  function addSecretRow() {
    setDraft((d) => ({ ...d, secrets: [...d.secrets, { key: nextKey, var: "", value: "" }] }));
    setNextKey((n) => n + 1);
  }

  function editSecret(key: number, edit: Partial<SecretRow>) {
    setDraft((d) => ({ ...d, secrets: d.secrets.map((s) => (s.key === key ? { ...s, ...edit } : s)) }));
  }

  const alert = error ?? view?.problem ?? null;
  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3">
      <div className="flex flex-col gap-1">
        <h2 id={headingId} className="type-heading">
          MCP servers
        </h2>
        <p className="type-body-sm text-text-2">
          Tools from MCP servers on your Mac. Each call asks for your approval until you set that
          tool's rule, and what a server sends back counts as untrusted unless you trust it.
        </p>
      </div>
      {views && view && (
        <>
          <Field>
            <FieldLabel>Agent</FieldLabel>
            <NativeSelect value={view.agent} disabled={busy} onChange={(e) => pick(e.target.value)}>
              {views.map((v) => (
                <option key={v.agent} value={v.agent}>
                  {v.agentName}
                </option>
              ))}
            </NativeSelect>
          </Field>
          {view.servers.length === 0 && !view.problem && (
            <p className="type-body-sm text-text-2">{view.agentName} has no MCP servers yet.</p>
          )}
          {view.servers.map((server) => (
            <Server
              key={server.name}
              server={server}
              busy={busy}
              onRule={(tool, rule) => void change(() => api.setRule(view.agent, tool.id, rule))}
              onTrust={(trusted) => void change(() => api.setTrusted(view.agent, server.name, trusted))}
              onApprove={() => void change(() => api.approve(view.agent, server.name))}
              onRemove={() => void change(() => api.remove(view.agent, server.name))}
            />
          ))}
          {!view.problem && (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void add(view);
              }}
            >
              <Card>
                <CardContent>
                  <p className="type-label">Add a server to {view.agentName}</p>
                  <Field>
                    <FieldLabel>Name</FieldLabel>
                    <Input
                      autoComplete="off"
                      spellCheck={false}
                      value={draft.name}
                      disabled={busy}
                      onValueChange={(name) => setDraft((d) => ({ ...d, name }))}
                    />
                    <FieldDescription>Lowercase letters, digits, - and _. Its tools are named after it.</FieldDescription>
                  </Field>
                  <Field>
                    <FieldLabel>Program</FieldLabel>
                    <Input
                      mono
                      autoComplete="off"
                      spellCheck={false}
                      placeholder="/usr/local/bin/notes-mcp"
                      value={draft.program}
                      disabled={busy}
                      onValueChange={(program) => setDraft((d) => ({ ...d, program }))}
                    />
                    <FieldDescription>
                      Its full path. Adding it approves this program: if it changes, it won't run until
                      you approve it again.
                    </FieldDescription>
                  </Field>
                  <Field>
                    <FieldLabel>Arguments, one a line</FieldLabel>
                    <Textarea
                      rows={2}
                      value={draft.args}
                      disabled={busy}
                      onChange={(e) => setDraft((d) => ({ ...d, args: e.target.value }))}
                    />
                  </Field>
                  {draft.secrets.map((secret) => (
                    <div key={secret.key} role="group" aria-label="Secret" className="flex flex-wrap gap-3">
                      <Field className="min-w-0 flex-1 basis-40">
                        <FieldLabel>Variable</FieldLabel>
                        <Input
                          mono
                          autoComplete="off"
                          spellCheck={false}
                          placeholder="NOTES_TOKEN"
                          value={secret.var}
                          disabled={busy}
                          onValueChange={(v) => editSecret(secret.key, { var: v })}
                        />
                      </Field>
                      <Field className="min-w-0 flex-1 basis-40">
                        <FieldLabel>Value</FieldLabel>
                        <Input
                          type="password"
                          autoComplete="off"
                          spellCheck={false}
                          value={secret.value}
                          disabled={busy}
                          onValueChange={(value) => editSecret(secret.key, { value })}
                        />
                      </Field>
                    </div>
                  ))}
                  <p className="type-caption text-text-2">
                    Each secret goes to the Keychain and reaches only this server, in the variable you
                    name.
                  </p>
                </CardContent>
                <CardFooter>
                  <Button type="button" variant="secondary" size="sm" disabled={busy} onClick={addSecretRow}>
                    Add a secret
                  </Button>
                  <Button
                    type="submit"
                    size="sm"
                    pending={busy}
                    pendingLabel="Adding"
                    disabled={draft.name.trim() === "" || draft.program.trim() === ""}
                  >
                    Add server
                  </Button>
                </CardFooter>
              </Card>
            </form>
          )}
        </>
      )}
      {alert && (
        <Alert status="fail">
          <AlertDescription>{alert}</AlertDescription>
        </Alert>
      )}
    </section>
  );
}

/** One server: its state, program and secrets, trust, and its tools' rules. */
function Server({
  server,
  busy,
  onRule,
  onTrust,
  onApprove,
  onRemove,
}: {
  server: McpServerView;
  busy: boolean;
  onRule: (tool: McpToolView, rule: RuleChoice | null) => void;
  onTrust: (trusted: boolean) => void;
  onApprove: () => void;
  onRemove: () => void;
}) {
  const nameId = useId();
  return (
    <div role="group" aria-labelledby={nameId}>
      <Card>
        <CardContent>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p id={nameId} className="type-label mono">
              {server.name}
            </p>
            {server.running ? (
              <Status status="ok" size="sm">
                Running
              </Status>
            ) : server.problem ? (
              <Status status="fail" size="sm">
                Not running
              </Status>
            ) : (
              <Status status="queued" size="sm">
                Starting
              </Status>
            )}
          </div>
          {server.problem && <p className="type-body-sm text-fail-text">{server.problem}</p>}
          <DataList>
            <DataListItem>
              <DataListLabel>Program</DataListLabel>
              <DataListValue mono>{server.program}</DataListValue>
            </DataListItem>
            {server.args.length > 0 && (
              <DataListItem>
                <DataListLabel>Arguments</DataListLabel>
                <DataListValue mono>{server.args.join(" ")}</DataListValue>
              </DataListItem>
            )}
            <DataListItem>
              <DataListLabel>Secrets</DataListLabel>
              <DataListValue mono>{server.secrets.length > 0 ? server.secrets.join(", ") : "None"}</DataListValue>
            </DataListItem>
          </DataList>
          <Field orientation="horizontal">
            <Switch checked={server.trusted} disabled={busy} onCheckedChange={(on) => onTrust(on)} />
            <FieldContent>
              <FieldLabel>Trust {server.name}'s output</FieldLabel>
              <FieldDescription>
                Untrusted output makes the agent ask again before anything that can send data out.
                Trust only a server you control.
              </FieldDescription>
            </FieldContent>
          </Field>
        </CardContent>
        {server.tools.length > 0 && (
          <CardContent flush>
            <Table frame="none" aria-label={`${server.name}'s tools`}>
              <TableHeader>
                <TableRow>
                  <TableHead>Tool</TableHead>
                  <TableHead>Rule</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {server.tools.map((tool) => (
                  <TableRow key={tool.id}>
                    <th scope="row" className={cn(cellClassName, "text-start whitespace-normal")}>
                      <div className="type-label mono">{tool.name}</div>
                      {tool.description && <div className="type-caption text-text-2">{tool.description}</div>}
                      {tool.readOnlyHint && (
                        <div className="type-caption text-text-2">
                          The server says it only reads. That's a hint, not a rule.
                        </div>
                      )}
                    </th>
                    <TableCell>
                      <NativeSelect
                        size="sm"
                        aria-label={tool.name}
                        value={tool.own ?? "default"}
                        disabled={busy}
                        onChange={(e) =>
                          onRule(tool, e.target.value === "default" ? null : (e.target.value as RuleChoice))
                        }
                      >
                        <option value="default">Default ({WORDS[tool.default]})</option>
                        {MOST_FIRST.map((r) => (
                          <option key={r} value={r}>
                            {WORDS[r]}
                          </option>
                        ))}
                      </NativeSelect>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </CardContent>
        )}
        <CardFooter>
          {server.problem && (
            <Button variant="secondary" size="sm" disabled={busy} onClick={onApprove}>
              Approve the program as it is now
            </Button>
          )}
          <Button variant="secondary" size="sm" disabled={busy} aria-label={`Remove ${server.name}`} onClick={onRemove}>
            Remove
          </Button>
        </CardFooter>
      </Card>
    </div>
  );
}
