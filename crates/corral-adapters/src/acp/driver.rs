//! A CLI agent as a Corral agent (TP-ACP-01..05): each run starts the agent in its own process
//! group, opens an ACP session, sends the run's prompt and turns the turn into events. Stop sends
//! `session/cancel`, gives the turn half of the grace period to end, then stops the process group
//! with the other half (EV-STOP: 2 s). If even that overruns, the supervisor drops this future,
//! and dropping the process kills its group.
//!
//! There's no dollar spend: a CLI agent bills its own plan. What it does with files and commands
//! is gated only as far as the ACP session lets Corral see it (TP-ACP-06, 10).

use super::AcpError;
use super::host::{AcpHost, Gated, Refusing};
use super::pin::sha256_file;
use super::process::{AgentCommand, AgentProcess, scrubbed_env};
use super::session::{AcpSession, AcpUpdate, StopReason, TurnUsage};
use super::terminal::Terminals;
use crate::agent::ToolSetup;
use corral_core::domain::ActionClass;
use corral_core::event::{
    EventBody, FailureReason, ModelDelta, ModelRequest, ModelResponse, PlanStep, PlanUpdated,
    RunCompleted, RunFailed, UsageReported,
};
use corral_core::supervisor::{CancelToken, EventSink, RunDriver, RunFuture, RunRequest};
use corral_secrets::{Provider, SecretStore};
use corral_tools::ToolRunner;
use corral_tools::child::Reaper;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Runs one ACP agent.
pub struct AcpDriver {
    launch: Launch,
    tools: Option<ToolSetup>,
    terminals: Option<Arc<Terminals>>,
}

/// The least room an ACP task needs under its run's cap and the monthly caps to start: a cent
/// (TP-ACP-18). The agent makes its own model calls, so Corral can't refuse one ahead; it refuses
/// to start a task with nothing left, and stops one whose reported spend crosses a cap (TP-ACP-19).
pub const START_ROOM_MICRO_USD: u64 = 10_000;

/// How each run starts the agent.
#[derive(Clone)]
struct Launch {
    command: AgentCommand,
    grace: Duration,
    /// The program's SHA-256, as it was when it was added (T23).
    pin: Option<String>,
    /// A key the agent gets in its environment, read when the run starts.
    key: Option<KeyVar>,
    /// The permission mode that asks, which the agent must stay in (TP-ACP-06).
    mode: Option<String>,
    /// What to check when the agent says it isn't signed in.
    sign_in: Option<String>,
    /// The session's `_meta`: options the agent takes from its host.
    session_meta: Option<serde_json::Value>,
    /// Files of Corral's the agent reads its settings from, written before each run.
    config_files: Vec<(PathBuf, String)>,
    /// A folder put first on the agent's `PATH`.
    path_prefix: Option<PathBuf>,
    /// Whether the cost the agent reports counts: it bills by the token (TP-ACP-17).
    reported_cost: bool,
    /// What takes the agent down if Corral dies (TP-ACP-07).
    reaper: Option<Reaper>,
}

#[derive(Clone)]
struct KeyVar {
    var: String,
    provider: Provider,
    store: Arc<dyn SecretStore>,
}

impl AcpDriver {
    /// The agent `command` starts, stopped within 2 s.
    pub fn new(command: AgentCommand) -> Self {
        Self {
            launch: Launch {
                command,
                grace: Duration::from_secs(2),
                pin: None,
                key: None,
                mode: None,
                sign_in: None,
                session_meta: None,
                config_files: Vec::new(),
                path_prefix: None,
                reported_cost: false,
                reaper: None,
            },
            tools: None,
            terminals: None,
        }
    }

    /// The same, with Corral serving the agent's files and deciding its permission requests
    /// through `tools`: its policy, its gateway (`fs.read`, `fs.write` and
    /// [`super::permission_tools`]) and the checkpoint desk. Each run gets a fresh gate
    /// (TP-POL-04).
    #[must_use]
    pub fn with_tools(mut self, tools: ToolSetup) -> Self {
        self.tools = Some(tools);
        self
    }

    /// The same, with Corral serving the agent's terminal through `terminals`, whose
    /// [`Terminals::tool`] is in the `tools` gateway: each command starts only through the gate
    /// (TP-ACP-08, 15). Needs [`Self::with_tools`].
    #[must_use]
    pub fn with_terminals(mut self, terminals: Arc<Terminals>) -> Self {
        self.terminals = Some(terminals);
        self
    }

    /// The same, with `reaper` watching each run's agent, so it's taken down if Corral dies
    /// (T26, TP-ACP-07). The app passes [`Reaper::this_executable`].
    #[must_use]
    pub fn with_reaper(mut self, reaper: Reaper) -> Self {
        self.launch.reaper = Some(reaper);
        self
    }

    /// The same, stopped within `grace`.
    #[must_use]
    pub fn with_grace(mut self, grace: Duration) -> Self {
        self.launch.grace = grace;
        self
    }

    /// The same, started with `args` instead.
    #[must_use]
    pub fn with_args(mut self, args: Vec<String>) -> Self {
        self.launch.command.args = args;
        self
    }

    /// The same, started only while its program still has SHA-256 `sha256` (lowercase hex), as
    /// when it was added (TP-MAN-04, T23). Corral runs the program's resolved path, the file it
    /// hashed.
    #[must_use]
    pub fn with_pin(mut self, sha256: impl Into<String>) -> Self {
        self.launch.pin = Some(sha256.into());
        self
    }

    /// The same, with `provider`'s key from `store` in the agent's environment as `var`. It's
    /// read when each run starts and goes only to the agent's process, never to its commands; a
    /// run without one doesn't start.
    #[must_use]
    pub fn with_key(
        mut self,
        var: impl Into<String>,
        provider: Provider,
        store: Arc<dyn SecretStore>,
    ) -> Self {
        self.launch.key = Some(KeyVar {
            var: var.into(),
            provider,
            store,
        });
        self
    }

    /// The same, kept in permission mode `mode`, the one that asks (TP-ACP-06): a session that
    /// opens in another mode is switched to it, an agent that won't switch doesn't run, and one
    /// that switches away mid-run is stopped.
    #[must_use]
    pub fn with_mode(mut self, mode: impl Into<String>) -> Self {
        self.launch.mode = Some(mode.into());
        self
    }

    /// The same, opening each session with `meta` as its `_meta`.
    #[must_use]
    pub fn with_session_meta(mut self, meta: serde_json::Value) -> Self {
        self.launch.session_meta = Some(meta);
        self
    }

    /// The same, writing `contents` to `path` (a file in a folder of Corral's) before each run,
    /// so the agent starts with Corral's settings whatever was left there. A run whose file
    /// can't be written doesn't start.
    #[must_use]
    pub fn with_config_file(
        mut self,
        path: impl Into<PathBuf>,
        contents: impl Into<String>,
    ) -> Self {
        self.launch
            .config_files
            .push((path.into(), contents.into()));
        self
    }

    /// The same, with `dir` first on the agent's `PATH`: the folder its program was installed in,
    /// so a script's `#!/usr/bin/env node` finds the runtime installed beside it even when Corral
    /// was opened with the system's short `PATH`.
    #[must_use]
    pub fn with_path_prefix(mut self, dir: &std::path::Path) -> Self {
        self.launch.path_prefix = Some(dir.to_path_buf());
        self
    }

    /// The same, counting the running cost the agent reports, in USD, as the run's spend: for an
    /// agent that bills by the token on the user's key (Claude Code). It's counted when the turn
    /// ends (TP-ACP-17), and checked against the caps as it arrives: once it crosses one, the turn
    /// is cancelled and the run fails `budget_hard_cap` (TP-ACP-19).
    #[must_use]
    pub fn with_reported_cost(mut self) -> Self {
        self.launch.reported_cost = true;
        self
    }

    /// The same, saying `hint` when the agent says it isn't signed in.
    #[must_use]
    pub fn with_sign_in_hint(mut self, hint: impl Into<String>) -> Self {
        self.launch.sign_in = Some(hint.into());
        self
    }
}

impl RunDriver for AcpDriver {
    fn run(&self, request: RunRequest, sink: EventSink, cancel: CancelToken) -> RunFuture {
        let launch = self.launch.clone();
        let host: Arc<dyn AcpHost> = match &self.tools {
            Some(tools) => {
                let files = tools.gateway.class_of("fs.read").is_some()
                    && tools.gateway.class_of("fs.write").is_some();
                let runner = ToolRunner::new(
                    tools.policy.clone(),
                    Arc::clone(&tools.gateway),
                    Arc::clone(&tools.desk),
                    Arc::clone(&tools.ids),
                );
                let gated = Gated::new(Arc::new(runner), sink.clone(), cancel.clone(), files);
                let served = tools.gateway.class_of("acp.terminal") == Some(ActionClass::ExecShell);
                match &self.terminals {
                    Some(terminals) if served => {
                        Arc::new(gated.with_terminals(Arc::clone(terminals)))
                    }
                    Some(_) | None => Arc::new(gated),
                }
            }
            None => Arc::new(Refusing),
        };
        Box::pin(async move { drive(launch, request.prompt, sink, cancel, host).await })
    }
}

async fn drive(
    launch: Launch,
    prompt: String,
    sink: EventSink,
    cancel: CancelToken,
    host: Arc<dyn AcpHost>,
) {
    // Whatever the run started stops with it, however it ends (dropped futures included).
    let _finish = Finish(Arc::clone(&host));
    // Nothing starts without room under every cap (TP-ACP-18); a refusal has failed the run.
    let asked = ModelRequest {
        provider: launch
            .key
            .as_ref()
            .map_or("acp", |key| key.provider.id())
            .to_owned(),
        model: launch.command.program.file_name().map_or_else(
            || "agent".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        ),
    };
    if sink
        .begin_unmetered_turn(asked, START_ROOM_MICRO_USD)
        .is_err()
    {
        return;
    }
    let grace = launch.grace;
    let (command, env) = match prepare(&launch) {
        Ok(prepared) => prepared,
        Err(message) => {
            fail(&sink, FailureReason::Adapter, message);
            return;
        }
    };
    let (mut process, stdout, stdin) =
        match AgentProcess::spawn_with(&command, env, launch.reaper.as_ref()) {
            Ok(started) => started,
            Err(e) => {
                fail(
                    &sink,
                    FailureReason::Adapter,
                    format!("The agent didn't start: {e}"),
                );
                return;
            }
        };
    let opened = tokio::select! {
        opened = AcpSession::open_with_meta(stdout, stdin, command.cwd.clone(), host, launch.session_meta.clone()) => opened,
        () = cancel.cancelled() => {
            process.stop(grace).await;
            return;
        }
    };
    let (mut session, mut updates) = match opened {
        Ok(opened) => opened,
        // ACP's "authentication required" (Claude Code's adapter also sends it for a Claude plan
        // it won't bill).
        Err(AcpError::Agent {
            code: -32000,
            message,
        }) => {
            let hint = launch
                .sign_in
                .as_deref()
                .unwrap_or("Sign in to it in its own app, then try again.");
            fail(
                &sink,
                FailureReason::Adapter,
                format!("The agent says it isn't signed in ({message}). {hint}"),
            );
            process.stop(grace).await;
            return;
        }
        Err(e) => {
            fail(
                &sink,
                FailureReason::Adapter,
                format!("The agent didn't open a session: {e}"),
            );
            process.stop(grace).await;
            return;
        }
    };
    if let Some(want) = &launch.mode
        && let Some(now) = session.mode().map(str::to_owned)
        && now != *want
        && let Err(e) = session.set_mode(want).await
    {
        fail(
            &sink,
            FailureReason::Adapter,
            format!(
                "The agent opened in its {now} permission mode and wouldn't switch to {want}, the one that asks, so Corral didn't run it ({e})."
            ),
        );
        process.stop(grace).await;
        return;
    }
    let mut text = String::new();
    // The session's latest running cost, in micro-USD.
    let mut cost: Option<u64> = None;
    // The cap the turn's running cost crossed, if it did (TP-ACP-19).
    let mut over: Option<String> = None;
    let turn = session.prompt_turn(&prompt);
    tokio::pin!(turn);
    let ended = loop {
        tokio::select! {
            ended = &mut turn => break Some(ended),
            Some(update) = updates.recv() => {
                if let (AcpUpdate::ModeChanged { mode }, Some(want)) = (&update, &launch.mode)
                    && mode != want
                {
                    fail(
                        &sink,
                        FailureReason::Adapter,
                        format!("The agent switched to its {mode} permission mode, which doesn't ask, so Corral stopped it."),
                    );
                    break None;
                }
                let was = cost;
                note_cost(&update, &mut cost);
                if !forward(&sink, update, &mut text) {
                    break None;
                }
                // A cost that counts is checked against the caps as it comes in; once one is
                // crossed, the turn is stopped and what it spent is counted below.
                if launch.reported_cost
                    && cost != was
                    && let Some(running) = cost
                {
                    match sink.spend_over_caps(running) {
                        Ok(None) => {}
                        Ok(Some(refusal)) => over = Some(refusal.to_string()),
                        Err(e) => over = Some(format!("Corral couldn't check this run's spend, so it stopped it: {e}")),
                    }
                    if over.is_some() {
                        if let Err(e) = session.cancel().await {
                            eprintln!("corral: couldn't ask an ACP agent to cancel; stopping it: {e}");
                        }
                        let ended = tokio::time::timeout(grace / 2, &mut turn).await;
                        let usage = match ended {
                            Ok(Ok((_, usage))) => usage,
                            Ok(Err(_)) | Err(_) => None,
                        };
                        break Some(Ok((StopReason::Cancelled, usage)));
                    }
                }
            }
            () = cancel.cancelled() => {
                if let Err(e) = session.cancel().await {
                    eprintln!("corral: couldn't ask an ACP agent to cancel; stopping it: {e}");
                }
                // The turn ending, or not, decides nothing: the run is cancelled either way.
                let _ = tokio::time::timeout(grace / 2, &mut turn).await;
                break None;
            }
        }
    };
    while let Ok(update) = updates.try_recv() {
        note_cost(&update, &mut cost);
        if !forward(&sink, update, &mut text) {
            break;
        }
    }
    let ended = ended.map(|ended| {
        ended.map(|(reason, usage)| {
            if reason != StopReason::Cancelled || !cancel.is_cancelled() {
                report_usage(&sink, usage, launch.reported_cost.then_some(cost).flatten());
            }
            reason
        })
    });
    process.stop(grace / 2).await;
    if let Some(message) = over {
        // Its spend is counted above; the run ends on the cap it crossed.
        fail(&sink, FailureReason::BudgetHardCap, message);
        return;
    }
    match ended {
        // Cancelled, or the log refused an event: the supervisor closes the run out.
        None => {}
        Some(Ok(StopReason::EndTurn)) => {
            let answered = sink
                .emit(EventBody::ModelResponse(ModelResponse {
                    text,
                    finish_reason: Some("end_turn".into()),
                }))
                .is_ok();
            if answered {
                // The run is over either way; a refused event is the log's to report.
                let _ = sink.emit(EventBody::RunCompleted(RunCompleted { summary: None }));
            }
        }
        Some(Ok(StopReason::Cancelled)) if cancel.is_cancelled() => {}
        Some(Ok(reason)) => fail(
            &sink,
            FailureReason::Provider,
            format!("The agent stopped: {}", said(reason)),
        ),
        Some(Err(e)) => fail(
            &sink,
            FailureReason::Adapter,
            format!("The agent's session broke: {e}"),
        ),
    }
}

/// Turns an update into an event. False when the log refused it.
fn forward(sink: &EventSink, update: AcpUpdate, text: &mut String) -> bool {
    match update {
        AcpUpdate::Text(more) => {
            text.push_str(&more);
            sink.emit(EventBody::ModelDelta(ModelDelta { text: more }))
                .is_ok()
        }
        AcpUpdate::Plan(steps) => {
            let steps = steps
                .into_iter()
                .map(|(title, status)| PlanStep { title, status })
                .collect();
            sink.emit(EventBody::PlanUpdated(PlanUpdated { steps }))
                .is_ok()
        }
        // Shown on the card once permissions go through checkpoints (TP-ACP-09, 10).
        AcpUpdate::ToolCall { .. }
        | AcpUpdate::PermissionRefused { .. }
        | AcpUpdate::ModeChanged { .. }
        | AcpUpdate::Cost { .. }
        | AcpUpdate::Skipped { .. } => true,
    }
}

/// The command to run and its environment, or why the run doesn't start: a program that no
/// longer matches its pin, or a key that isn't there.
fn prepare(launch: &Launch) -> Result<(AgentCommand, Vec<(String, String)>), String> {
    let mut command = launch.command.clone();
    if let Some(pin) = &launch.pin {
        let resolved = std::fs::canonicalize(&command.program).map_err(|e| {
            format!(
                "Corral can't find the agent's program at {}: {e}",
                command.program.display()
            )
        })?;
        let now = sha256_file(&resolved)
            .map_err(|e| format!("Corral couldn't read {}: {e}", resolved.display()))?;
        if !now.eq_ignore_ascii_case(pin) {
            return Err(format!(
                "The agent's program at {} has changed since it was added, so Corral didn't start it. Add it again to approve the new one.",
                resolved.display()
            ));
        }
        command.program = resolved;
    }
    for (path, contents) in &launch.config_files {
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, contents));
        if let Err(e) = written {
            return Err(format!(
                "Corral couldn't write the agent's settings to {}, so it didn't start it: {e}",
                path.display()
            ));
        }
    }
    let mut env = scrubbed_env(&command, std::env::vars());
    if let Some(dir) = &launch.path_prefix {
        let dir = dir.to_string_lossy();
        let path = match env.iter().position(|(var, _)| var == "PATH") {
            Some(i) => {
                let (_, rest) = env.remove(i);
                format!("{dir}:{rest}")
            }
            None => dir.into_owned(),
        };
        env.push(("PATH".to_owned(), path));
    }
    if let Some(key) = &launch.key {
        let name = key.provider.display_name();
        let secret = match key.store.get(key.provider) {
            Ok(Some(secret)) => secret,
            Ok(None) => {
                return Err(format!(
                    "There's no {name} key in Settings, and this agent runs on one, so Corral didn't start it."
                ));
            }
            Err(e) => return Err(format!("Corral couldn't read the {name} key: {e}")),
        };
        env.retain(|(var, _)| *var != key.var);
        env.push((key.var.clone(), secret.expose().to_owned()));
    }
    Ok((command, env))
}

/// Keeps the latest running cost the agent reported, in USD only.
fn note_cost(update: &AcpUpdate, cost: &mut Option<u64>) {
    if let AcpUpdate::Cost { amount, currency } = update
        && currency == "USD"
        && amount.is_finite()
        && *amount >= 0.0
    {
        // Rounded up to the micro-USD; `as` saturates at the largest u64.
        *cost = Some((amount * 1_000_000.0).ceil() as u64);
    }
}

/// Logs what the turn used, if the agent said: its tokens, and `cost` when it counts.
fn report_usage(sink: &EventSink, usage: Option<TurnUsage>, cost: Option<u64>) {
    if usage.is_none() && cost.is_none() {
        return;
    }
    let usage = usage.unwrap_or(TurnUsage {
        input_tokens: 0,
        output_tokens: 0,
    });
    let reported = sink.emit(EventBody::UsageReported(UsageReported {
        input_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        cost_micro_usd: cost.unwrap_or(0),
    }));
    if let Err(e) = reported {
        eprintln!("corral: couldn't record what an ACP agent spent: {e}");
    }
}

fn said(reason: StopReason) -> &'static str {
    match reason {
        StopReason::EndTurn => "it finished",
        StopReason::MaxTokens => "it ran out of tokens",
        StopReason::MaxTurnRequests => "it reached its limit on model requests",
        StopReason::Refusal => "the model refused",
        StopReason::Cancelled => "it cancelled the turn itself",
        StopReason::Other => "for a reason Corral doesn't know",
    }
}

fn fail(sink: &EventSink, reason: FailureReason, message: String) {
    // The run is over either way; a refused event is the log's to report.
    let _ = sink.emit(EventBody::RunFailed(RunFailed { reason, message }));
}

/// Lets the host go of what the run left running, when the run ends.
struct Finish(Arc<dyn AcpHost>);

impl Drop for Finish {
    fn drop(&mut self) {
        self.0.finish();
    }
}
