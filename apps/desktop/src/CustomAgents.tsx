import { useEffect, useId, useState } from "react";
import { Alert, AlertDescription } from "@/components/glaze/ui/alert";
import { Button } from "@/components/glaze/ui/button";
import { Card, CardContent, CardFooter } from "@/components/glaze/ui/card";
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
import { Status } from "@/components/glaze/ui/status";
import type { ChangeView, CustomAgentView, ManifestPreview, PreviewItem, PreviewServer } from "./bindings";
import { customAgentsApi, type CustomAgentsApi } from "./customAgentsApi";
import { errorText } from "./keys";

/** How much of a SHA-256 shows: enough to tell two builds apart at a glance. */
const FINGERPRINT_CHARS = 12;

/** How a line of an update compares with the agent it replaces. */
const CHANGE_WORDS: Record<ChangeView, string> = {
  added: "New",
  wider: "More",
  narrower: "Less",
  unchanged: "Same",
  removed: "Gone",
};

/**
 * Imported agents (M5 item 5, TP-MAN-10): agents from a manifest file. The core opens the Open
 * panel and sums up what the agent could do; nothing is added until the user confirms. An
 * imported agent runs exactly as its manifest says, so it shows here read-only: to change one,
 * import its manifest again and review what changed.
 */
export function CustomAgents({ api = customAgentsApi }: { api?: CustomAgentsApi }) {
  const [agents, setAgents] = useState<CustomAgentView[] | null>(null);
  const [preview, setPreview] = useState<ManifestPreview | null>(null);
  const [reviewing, setReviewing] = useState(false);
  const [removing, setRemoving] = useState<CustomAgentView | null>(null);
  const [confirmingRemove, setConfirmingRemove] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const headingId = useId();

  useEffect(() => {
    let live = true;
    api.list().then(
      (list) => live && setAgents(list),
      (e: unknown) => live && setError(`Couldn't read the imported agents: ${errorText(e)}`),
    );
    return () => {
      live = false;
    };
  }, [api]);

  async function choose() {
    setChoosing(true);
    setError(null);
    try {
      const picked = await api.choose();
      if (picked) {
        setPreview(picked);
        setReviewing(true);
      }
    } catch (e: unknown) {
      setError(`Couldn't use that manifest: ${errorText(e)}`);
    } finally {
      setChoosing(false);
    }
  }

  async function importIt() {
    if (!preview) return;
    try {
      setAgents(await api.import(preview.ticket));
    } catch (e: unknown) {
      // The summary stays open and shows why.
      throw new Error(errorText(e), { cause: e });
    }
  }

  async function remove() {
    if (!removing) return;
    try {
      setAgents(await api.remove(removing.agent));
    } catch (e: unknown) {
      throw new Error(errorText(e), { cause: e });
    }
  }

  const verb = preview?.replaces ? "Update" : "Import";

  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-1">
          <h2 id={headingId} className="type-heading">
            Imported agents
          </h2>
          <p className="max-w-measure type-body-sm text-text-2">
            Agents from a manifest file run exactly as it says. You see what an agent could do before
            it's added, and to change one you import its manifest again.
          </p>
        </div>
        <Button size="sm" pending={choosing} onClick={() => void choose()}>
          Import a manifest
        </Button>
      </div>
      {agents && agents.length === 0 && <p className="type-body-sm text-text-2">No imported agents yet.</p>}
      {agents?.map((agent) => (
        <ImportedAgent
          key={agent.agent}
          agent={agent}
          onRemove={() => {
            setRemoving(agent);
            setConfirmingRemove(true);
          }}
        />
      ))}
      {error && (
        <Alert status="fail">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      <Dialog open={reviewing} onOpenChange={setReviewing}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>
              {verb} {preview?.name}?
            </DialogTitle>
            <DialogDescription>
              {preview?.replaces
                ? `This replaces the ${preview.name} you imported before. Each line says how it changes.`
                : "What this agent could do once it's in the corral. Nothing is added until you import it."}
            </DialogDescription>
          </DialogHeader>
          {preview && (
            <DialogBody className="flex flex-col gap-3">
              {preview.widens && (
                <Alert status="warn" announce={false}>
                  <AlertDescription>
                    {preview.replaces
                      ? `This lets ${preview.name} do more than before.`
                      : `This lets ${preview.name} do more than a new agent can by default.`}
                  </AlertDescription>
                </Alert>
              )}
              <Facts provider={preview.provider} model={preview.model} persona={preview.persona} />
              <Items items={preview.items} changes={preview.replaces} />
              <Servers servers={preview.servers} />
              {preview.missingSecrets.length > 0 && (
                <div className="flex flex-col gap-1">
                  <p className="type-label">Keychain items it needs that aren't there yet</p>
                  <ul className="flex flex-col gap-1">
                    {preview.missingSecrets.map((item) => (
                      <li key={item} className="mono [overflow-wrap:anywhere]">
                        {item}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
              {preview.notes.map((note) => (
                <p key={note} className="type-body-sm text-text-2">
                  {note}
                </p>
              ))}
            </DialogBody>
          )}
          <DialogFooter>
            <DialogClose>Cancel</DialogClose>
            <DialogAction onAction={importIt}>
              {verb} {preview?.name}
            </DialogAction>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      <Dialog open={confirmingRemove} onOpenChange={setConfirmingRemove}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Remove {removing?.name}?</DialogTitle>
            <DialogDescription>
              It leaves the corral, and Corral forgets its manifest, its MCP servers and its icon. Its
              folder <span className="mono">~/Corral/{removing?.name}</span> and what's in it stay.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <DialogClose>Cancel</DialogClose>
            <DialogAction onAction={remove}>Remove {removing?.name}</DialogAction>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </section>
  );
}

/** One imported agent, read-only. */
function ImportedAgent({ agent, onRemove }: { agent: CustomAgentView; onRemove: () => void }) {
  const nameId = useId();
  return (
    <Card role="article" aria-labelledby={nameId}>
      <CardContent>
        <div className="flex flex-col gap-1">
          <h3 id={nameId} className="type-heading-sm">
            {agent.name}
          </h3>
          {agent.keyConnected ? (
            <Status status="ok" size="sm">
              In the corral
            </Status>
          ) : (
            <Status status="warn" size="sm">
              Connect your {agent.provider} key under API keys to use it
            </Status>
          )}
        </div>
        <Facts provider={agent.provider} model={agent.model} persona={agent.persona} />
        <Items items={agent.items} changes={false} />
        <Servers servers={agent.servers} />
        <p className="type-caption text-text-2">To change {agent.name}, import its manifest again.</p>
      </CardContent>
      <CardFooter>
        <Button variant="secondary" size="sm" aria-label={`Remove ${agent.name}`} onClick={onRemove}>
          Remove
        </Button>
      </CardFooter>
    </Card>
  );
}

function Facts({ provider, model, persona }: { provider: string; model: string; persona: string }) {
  return (
    <DataList>
      <DataListItem>
        <DataListLabel>Runs on</DataListLabel>
        <DataListValue>{provider}</DataListValue>
      </DataListItem>
      <DataListItem>
        <DataListLabel>Model</DataListLabel>
        <DataListValue mono>{model}</DataListValue>
      </DataListItem>
      {persona !== "" && (
        <DataListItem>
          <DataListLabel>Persona</DataListLabel>
          <DataListValue className="type-body-sm">{persona}</DataListValue>
        </DataListItem>
      )}
    </DataList>
  );
}

/** What the agent could do, line by line; for an update, how each line changes. */
function Items({ items, changes }: { items: PreviewItem[]; changes: boolean }) {
  const labelId = useId();
  return (
    <div className="flex flex-col gap-1">
      <p id={labelId} className="type-label">
        What it can do
      </p>
      <ul aria-labelledby={labelId} className="flex flex-col gap-1">
        {items.map((item) => (
          <li key={item.text} className="flex items-baseline justify-between gap-3 type-body-sm">
            <span className="min-w-0 [overflow-wrap:anywhere]">{item.text}</span>
            {changes && <span className="shrink-0 type-caption text-text-2">{CHANGE_WORDS[item.change]}</span>}
          </li>
        ))}
      </ul>
    </div>
  );
}

/** The programs it launches, each with the fingerprint Corral pinned. */
function Servers({ servers }: { servers: PreviewServer[] }) {
  if (servers.length === 0) return null;
  return (
    <DataList>
      {servers.map((server) => (
        <DataListItem key={server.name}>
          <DataListLabel>MCP server {server.name}</DataListLabel>
          <DataListValue mono>
            {server.program} · {server.sha256.slice(0, FINGERPRINT_CHARS)}
          </DataListValue>
        </DataListItem>
      ))}
    </DataList>
  );
}
