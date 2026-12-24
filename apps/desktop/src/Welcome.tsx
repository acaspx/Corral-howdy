import { useCallback, useEffect, useId, useState, type FormEvent } from "react";
import { External, Icon } from "@/components/glaze/icon";
import { Alert, AlertAction, AlertDescription } from "@/components/glaze/ui/alert";
import { Button } from "@/components/glaze/ui/button";
import { Card, CardContent } from "@/components/glaze/ui/card";
import { Field, FieldDescription, FieldLabel } from "@/components/glaze/ui/field";
import { Input } from "@/components/glaze/ui/input";
import { RadioGroup, RadioGroupOption } from "@/components/glaze/ui/radio-group";
import { NativeSelect } from "@/components/glaze/ui/select";
import { Textarea } from "@/components/glaze/ui/textarea";
import { ClaudeCode } from "./ClaudeCode";
import type { ChatGptApi } from "./chatgptApi";
import type { ClaudeCodeApi } from "./claudeCodeApi";
import { CustomAgents } from "./CustomAgents";
import type { CustomAgentsApi } from "./customAgentsApi";
import { KeyIntake } from "./KeyIntake";
import { ConnectedCheck, Step, useShake, type StepSide } from "./motion";
import { errorText, providerName, type KeyApi, type Provider } from "./keys";
import {
  CHOICES,
  FIRST_TASK,
  type Choice,
  type OnboardingApi,
  type OnboardingStatus,
} from "./onboardingApi";

/** How often the flow looks for the agent that just connected, until it's in the corral. */
const LOOK_AGAIN_MS = 1_500;

/** "an xAI key", "a Meta key". */
function aKey(provider: Provider): string {
  const name = providerName(provider);
  return `${/^[AEIOU]|^xAI/.test(name) ? "an" : "a"} ${name} key`;
}

/**
 * The welcome flow (M8 item 4; decided 2026-12-02, TP-ONB-07..10): until onboarding is done, the
 * main window shows this instead of the settings page. Pick an agent, connect it, give it a first
 * task, and watch it work in the corral. Connecting uses the same commands as the settings page;
 * the core sends the one first task and keeps that onboarding is done.
 */
export function Welcome({
  onboardingApi,
  keyApi,
  planApi,
  claudeCodeApi,
  customApi,
  onDone,
}: {
  onboardingApi: OnboardingApi;
  keyApi: KeyApi;
  planApi: ChatGptApi;
  claudeCodeApi: ClaudeCodeApi;
  customApi: CustomAgentsApi;
  /** Onboarding is over: show the settings page. */
  onDone: () => void;
}) {
  const [status, setStatus] = useState<OnboardingStatus | null>(null);
  const [choice, setChoice] = useState<Choice | null>(null);
  const [skipping, setSkipping] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** The corral couldn't be checked: Try again asks once more (TP-ONB-11). */
  const [checkFailed, setCheckFailed] = useState(false);
  /** The side the next step comes in from (TP-ONB-14). */
  const [side, setSide] = useState<StepSide>("end");
  const titleId = useId();
  const pickId = useId();

  const look = useCallback(async () => {
    try {
      setStatus(await onboardingApi.status());
    } catch (e: unknown) {
      setError(`Couldn't check the corral: ${errorText(e)}`);
      setCheckFailed(true);
    }
  }, [onboardingApi]);

  async function tryAgain() {
    setError(null);
    setCheckFailed(false);
    await look();
  }

  useEffect(() => {
    let live = true;
    onboardingApi.status().then(
      (s) => live && setStatus(s),
      (e: unknown) => {
        if (!live) return;
        setError(`Couldn't check the corral: ${errorText(e)}`);
        setCheckFailed(true);
      },
    );
    return () => {
      live = false;
    };
  }, [onboardingApi]);

  // Until an agent is in the corral, look again now and then: connecting Claude Code or a custom
  // agent happens in their own sections.
  const waiting = choice !== null && status !== null && status.agents.length === 0;
  useEffect(() => {
    if (!waiting) return;
    const timer = setInterval(() => void look(), LOOK_AGAIN_MS);
    return () => clearInterval(timer);
  }, [waiting, look]);

  async function skip() {
    setSkipping(true);
    setError(null);
    try {
      await onboardingApi.finish();
      onDone();
    } catch (e: unknown) {
      setError(`Couldn't skip setup: ${errorText(e)}`);
      setCheckFailed(false);
      setSkipping(false);
    }
  }

  return (
    <div className="flex flex-col gap-10">
      <header aria-labelledby={titleId} className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-1">
          <h1 id={titleId} className="type-title">
            Welcome to Corral
          </h1>
          <p className="max-w-measure type-body text-text-2">
            Your agents live in the corral at the bottom of your screen. Pick one, connect it and
            give it a first task. It takes a few minutes.
          </p>
        </div>
        <Button variant="secondary" size="sm" pending={skipping} pendingLabel="Skipping" onClick={() => void skip()}>
          Skip setup
        </Button>
      </header>

      {error && (
        <Alert status="fail">
          <AlertDescription>{error}</AlertDescription>
          {checkFailed && (
            <AlertAction>
              <Button variant="secondary" size="sm" onClick={() => void tryAgain()}>
                Try again
              </Button>
            </AlertAction>
          )}
        </Alert>
      )}

      <section aria-labelledby={pickId} className="flex flex-col gap-3">
        <h2 id={pickId} className="type-heading">
          Pick an agent
        </h2>
        {/* One choice of six: a radio group, so the whole row picks, the arrows move between
            choices and one Tab moves on (UI review 2026-12-08). */}
        <RadioGroup
          aria-label="Agents"
          value={choice?.id ?? null}
          onValueChange={(id) => {
            const next = CHOICES.find((c) => c.id === id) ?? null;
            // A choice further up the list comes in from the start side (TP-ONB-14).
            const up = choice !== null && next !== null && CHOICES.indexOf(next) < CHOICES.indexOf(choice);
            setSide(up ? "start" : "end");
            setChoice(next);
          }}
        >
          {CHOICES.map((c) => (
            <RadioGroupOption key={c.id} value={c.id} label={c.name} description={c.runsOn} />
          ))}
        </RadioGroup>
      </section>

      {choice && (
        <Step key={choice.id} from={side}>
          <Connect
            choice={choice}
            onboardingApi={onboardingApi}
            keyApi={keyApi}
            planApi={planApi}
            claudeCodeApi={claudeCodeApi}
            customApi={customApi}
            onConnected={() => void look()}
          />
        </Step>
      )}

      {status && status.agents.length > 0 && (
        <Step from="end">
          <FirstTask status={status} onboardingApi={onboardingApi} onDone={onDone} />
        </Step>
      )}
    </div>
  );
}

/** Step two: connect the agent picked, its own way. */
function Connect({
  choice,
  onboardingApi,
  keyApi,
  planApi,
  claudeCodeApi,
  customApi,
  onConnected,
}: {
  choice: Choice;
  onboardingApi: OnboardingApi;
  keyApi: KeyApi;
  planApi: ChatGptApi;
  claudeCodeApi: ClaudeCodeApi;
  customApi: CustomAgentsApi;
  onConnected: () => void;
}) {
  const headingId = useId();
  const title = choice.id === "custom" ? choice.name : `Connect ${choice.name}`;
  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3">
      <h2 id={headingId} className="type-heading">
        {title}
      </h2>
      {choice.id === "gpt" && <PlanSignIn planApi={planApi} onConnected={onConnected} />}
      {choice.id === "claude-code" && <ClaudeCode api={claudeCodeApi} />}
      {choice.id === "custom" ? (
        <>
          <CustomAgents api={customApi} />
          <KeyIntake api={keyApi} />
        </>
      ) : (
        choice.provider && (
          <KeyForm
            choice={choice}
            provider={choice.provider}
            onboardingApi={onboardingApi}
            keyApi={keyApi}
            onConnected={onConnected}
          />
        )
      )}
    </section>
  );
}

/** GPT on the ChatGPT plan: the sign-in in the browser (ADR-017). */
function PlanSignIn({ planApi, onConnected }: { planApi: ChatGptApi; onConnected: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [email, setEmail] = useState<string | null>(null);

  async function signIn() {
    setBusy(true);
    setError(null);
    try {
      const status = await planApi.signIn();
      setEmail(status.signedIn ? status.email : null);
      onConnected();
    } catch (e: unknown) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Card>
      <CardContent className="flex flex-col gap-3">
        <p className="max-w-measure type-body-sm text-text-2">
          Sign in with your ChatGPT account in the browser, and GPT runs on your plan. Or use an
          OpenAI API key below.
        </p>
        <div>
          <Button pending={busy} pendingLabel="Waiting for the browser" onClick={() => void signIn()}>
            Sign in with ChatGPT
          </Button>
        </div>
        {email && (
          <Alert status="ok" icon={<ConnectedCheck />}>
            <AlertDescription>Signed in as {email}.</AlertDescription>
          </Alert>
        )}
        {error && (
          <Alert status="fail">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}
      </CardContent>
    </Card>
  );
}

/** One provider's key: where to get it, and the field. */
function KeyForm({
  choice,
  provider,
  onboardingApi,
  keyApi,
  onConnected,
}: {
  choice: Choice;
  provider: Provider;
  onboardingApi: OnboardingApi;
  keyApi: KeyApi;
  onConnected: () => void;
}) {
  const [draft, setDraft] = useState("");
  const [other, setOther] = useState<Provider | null>(null);
  const [configured, setConfigured] = useState(false);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** The provider refused the last key: the field stays marked until it's typed again (TP-ONB-12). */
  const [rejected, setRejected] = useState(false);
  const { props: shakeBox, shake } = useShake();
  const name = providerName(provider);
  // GPT's key is the second way in; everywhere else it's the way.
  const second = choice.id === "gpt";

  useEffect(() => {
    let live = true;
    keyApi.status(provider).then(
      (s) => live && setConfigured(s.configured),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [keyApi, provider]);

  async function typed(value: string) {
    setDraft(value);
    setNotice(null);
    setRejected(false);
    if (value.trim() === "") {
      setOther(null);
      return;
    }
    try {
      const found = await keyApi.identify(value);
      setOther(found !== null && found !== provider ? found : null);
    } catch {
      setOther(null);
    }
  }

  async function openPage() {
    try {
      await onboardingApi.openKeyPage(provider);
    } catch (e: unknown) {
      setError(`Couldn't open the browser: ${errorText(e)}`);
    }
  }

  async function connect(event: FormEvent) {
    event.preventDefault();
    const key = draft;
    setDraft("");
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const result = await keyApi.connect(provider, key);
      setConfigured(result.status.configured);
      setNotice(
        result.checked
          ? `${name} connected.`
          : `${name} connected. Corral couldn't check it yet, so it'll find out on the first task.`,
      );
      onConnected();
    } catch (e: unknown) {
      setError(errorText(e));
      setRejected(true);
      shake();
    } finally {
      setBusy(false);
    }
  }

  const hint = other
    ? `That looks like ${aKey(other)}, not ${aKey(provider)}.`
    : `${choice.id === "claude-code" ? "Claude Code" : choice.name} runs on your ${name} API key. Corral keeps it in your macOS Keychain and never shows it again.`;

  return (
    <Card>
      <CardContent className="flex flex-col gap-3">
        {configured && !notice ? (
          <p className="type-body-sm text-text-2">Your {name} key is connected.</p>
        ) : null}
        <div>
          <Button variant="secondary" size="sm" onClick={() => void openPage()}>
            Get a key at {choice.site}
            <Icon icon={External} />
          </Button>
        </div>
        <form onSubmit={(e) => void connect(e)} className="flex flex-wrap items-end gap-3">
          <Field className="min-w-0 flex-1 basis-64">
            <FieldLabel>{name} API key</FieldLabel>
            {/* The box that shakes when the key is refused (TP-ONB-12). */}
            <div {...shakeBox}>
              <Input
                mode="password"
                autoComplete="off"
                value={draft}
                onChange={(e) => void typed(e.target.value)}
                disabled={busy}
                aria-invalid={other !== null || rejected || undefined}
              />
            </div>
            {/* Another provider's key marks the field itself, and says so in its line. */}
            <FieldDescription className={other ? "text-fail-text" : undefined}>{hint}</FieldDescription>
          </Field>
          <Button
            type="submit"
            variant={second ? "secondary" : "primary"}
            pending={busy}
            pendingLabel="Checking"
            disabled={!busy && (draft.trim() === "" || other !== null)}
          >
            Connect
          </Button>
        </form>
        {notice && (
          <Alert status="ok" icon={<ConnectedCheck />}>
            <AlertDescription>{notice}</AlertDescription>
          </Alert>
        )}
        {error && (
          <Alert status="fail">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}
      </CardContent>
    </Card>
  );
}

/** Step three: the one first task, sent by the core. */
function FirstTask({
  status,
  onboardingApi,
  onDone,
}: {
  status: OnboardingStatus;
  onboardingApi: OnboardingApi;
  onDone: () => void;
}) {
  const [agent, setAgent] = useState(status.agents[0]?.agent ?? "");
  const [task, setTask] = useState(FIRST_TASK);
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const headingId = useId();
  const one = status.agents.length === 1 ? status.agents[0] : undefined;
  const nameOf = (id: string) => status.agents.find((a) => a.agent === id)?.name ?? id;

  async function send(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await onboardingApi.firstTask(agent, task);
      setSent(nameOf(agent));
    } catch (e: unknown) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section aria-labelledby={headingId} className="flex flex-col gap-3">
      <h2 id={headingId} className="type-heading">
        {one ? `Give ${one.name} a first task` : "Give an agent a first task"}
      </h2>
      {sent ? (
        <Card>
          <CardContent className="flex flex-wrap items-center gap-3">
            <p role="status" className="me-auto type-body">
              Sent to {sent}. Watch it work in the corral at the bottom of your screen.
            </p>
            <Button size="sm" onClick={onDone}>
              Open settings
            </Button>
          </CardContent>
        </Card>
      ) : (
        <Card>
          <CardContent>
            <form onSubmit={(e) => void send(e)} className="flex flex-col gap-3">
              {!one && (
                <Field className="w-60">
                  <FieldLabel>Agent</FieldLabel>
                  <NativeSelect value={agent} onChange={(e) => setAgent(e.target.value)} disabled={busy}>
                    {status.agents.map((a) => (
                      <option key={a.agent} value={a.agent}>
                        {a.name}
                      </option>
                    ))}
                  </NativeSelect>
                </Field>
              )}
              <Field>
                <FieldLabel>Task</FieldLabel>
                <Textarea rows={2} value={task} onChange={(e) => setTask(e.target.value)} disabled={busy} />
                <FieldDescription>
                  A short one to start. After this, give tasks from the corral: click a drop, or
                  open the prompt bar.
                </FieldDescription>
              </Field>
              <div>
                <Button
                  type="submit"
                  pending={busy}
                  pendingLabel="Sending"
                  disabled={!busy && (task.trim() === "" || agent === "")}
                >
                  Send task
                </Button>
              </div>
              {error && (
                <Alert status="fail">
                  <AlertDescription>{error}</AlertDescription>
                </Alert>
              )}
            </form>
          </CardContent>
        </Card>
      )}
    </section>
  );
}
