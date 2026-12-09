import { useEffect, useId, useState } from "react";
import { Alert, AlertDescription } from "@/components/glaze/ui/alert";
import { Button } from "@/components/glaze/ui/button";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/glaze/ui/table";
import { agentEditorApi, type AgentEditorApi, type AgentEditorView } from "./agentEditorApi";
import { errorText } from "./keys";
import { dollars } from "./providerToolsApi";

/**
 * What each agent has spent this month against its monthly cap (TP-SPEND-01..02), from the same
 * view as the agent editor: its own cap, or the default. GPT on the ChatGPT plan has no dollar
 * cap; its tasks count against the plan's usage. The caps themselves are set in Agents.
 */
export function Spend({ api = agentEditorApi }: { api?: AgentEditorApi }) {
  const [agents, setAgents] = useState<AgentEditorView[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const headingId = useId();

  async function load() {
    setError(null);
    try {
      setAgents(await api.list());
    } catch (e: unknown) {
      setError(`Couldn't load spend: ${errorText(e)}`);
    }
  }

  useEffect(() => {
    let live = true;
    api.list().then(
      (loaded) => live && setAgents(loaded),
      (e: unknown) => live && setError(`Couldn't load spend: ${errorText(e)}`),
    );
    return () => {
      live = false;
    };
  }, [api]);

  const counted = (agents ?? []).filter((a) => !a.chatgptPlan);
  const total = counted.reduce((sum, a) => sum + (a.spentMicroUsd ?? 0), 0);
  const allCap = counted[0]?.maxCapMicroUsd;

  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-1">
          <h2 id={headingId} className="type-heading">
            Spend
          </h2>
          <p className="type-body-sm text-text-2">
            What each agent has spent this month, against its monthly cap. Change a cap in Agents.
          </p>
        </div>
        <Button variant="secondary" size="sm" onClick={() => void load()}>
          Refresh
        </Button>
      </div>
      {error && (
        <Alert status="fail">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      {agents && agents.length === 0 && (
        <p className="type-body-sm text-text-2">No agents yet. Connect one above.</p>
      )}
      {agents && agents.length > 0 && (
        <>
          <Table aria-label="Spend this month">
            <TableHeader>
              <TableRow>
                <TableHead>Agent</TableHead>
                <TableHead numeric>Spent this month</TableHead>
                <TableHead numeric>Monthly cap</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {agents.map((a) => (
                <TableRow key={a.agent}>
                  <TableCell className="w-full">{a.name}</TableCell>
                  <TableCell numeric>
                    {a.chatgptPlan
                      ? "On your ChatGPT plan"
                      : a.spentMicroUsd === null
                        ? "Not counted yet"
                        : dollars(a.spentMicroUsd)}
                  </TableCell>
                  <TableCell numeric>
                    {a.chatgptPlan ? "No dollar cap" : dollars(a.monthlyCapMicroUsd ?? a.defaultCapMicroUsd)}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
          {allCap !== undefined && (
            <p className="type-body-sm text-text-2">
              All agents together: {dollars(total)} of {dollars(allCap)} this month.
            </p>
          )}
        </>
      )}
    </section>
  );
}
