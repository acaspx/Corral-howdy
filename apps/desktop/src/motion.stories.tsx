import type { Meta, StoryObj } from "@storybook/react-vite";
import { useEffect } from "react";
import { Alert, AlertDescription } from "@/components/glaze/ui/alert";
import { Button } from "@/components/glaze/ui/button";
import { Card, CardContent } from "@/components/glaze/ui/card";
import { Field, FieldLabel } from "@/components/glaze/ui/field";
import { Input } from "@/components/glaze/ui/input";
import { ConnectedCheck, Step, useShake, type StepSide } from "./motion";

/** A key field that was just refused: it shakes once, and Shake again replays it. */
function RefusedField() {
  const { props, shake } = useShake();
  useEffect(() => shake(), [shake]);
  return (
    <div className="flex max-w-sm flex-col gap-3">
      <Field>
        <FieldLabel>xAI API key</FieldLabel>
        <div {...props}>
          <Input mode="password" autoComplete="off" aria-invalid defaultValue="" />
        </div>
      </Field>
      <Alert status="fail">
        <AlertDescription>xAI didn't accept this key.</AlertDescription>
      </Alert>
      <div>
        <Button variant="secondary" size="sm" onClick={shake}>
          Shake again
        </Button>
      </div>
    </div>
  );
}

/** A welcome step coming in from one side. */
function StepFrom({ from }: { from: StepSide }) {
  return (
    <Step from={from}>
      <Card>
        <CardContent>
          <p className="type-body">Connect Grok: paste an xAI key from console.x.ai.</p>
        </CardContent>
      </Card>
    </Step>
  );
}

const meta = {
  title: "Main window/Transitions",
  component: Step,
  args: { from: "end", children: null },
} satisfies Meta<typeof Step>;
export default meta;
type Story = StoryObj<typeof meta>;

/** transitions.dev "Error state shake": a refused key shakes its field once (TP-ONB-12). */
export const KeyRefused: Story = { render: () => <RefusedField /> };

/** transitions.dev "Success check": an agent's connected line opens with the check (TP-ONB-13). */
export const Connected: Story = {
  render: () => (
    <div className="max-w-sm">
      <Alert status="ok" icon={<ConnectedCheck />}>
        <AlertDescription>xAI connected.</AlertDescription>
      </Alert>
    </div>
  ),
};

/** transitions.dev "Page side-by-side": a choice further down the list comes in from the end (TP-ONB-14). */
export const StepFromEnd: Story = { render: () => <StepFrom from="end" /> };

/** A choice further up the list comes in from the start. */
export const StepFromStart: Story = { render: () => <StepFrom from="start" /> };
