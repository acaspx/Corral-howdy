//! A CLI agent as a Corral agent (TP-ACP-01..05): each run starts the agent in its own process
//! group, opens an ACP session, sends the run's prompt and turns the turn into events. Stop sends
//! `session/cancel`, gives the turn half of the grace period to end, then stops the process group
//! with the other half (EV-STOP: 2 s). If even that overruns, the supervisor drops this future,
//! and dropping the process kills its group.
//!
//! There's no dollar spend: a CLI agent bills its own plan. What it does with files and commands
//! is gated only as far as the ACP session lets Corral see it (TP-ACP-06, 10).

use super::host::{AcpHost, Gated, Refusing};
use super::process::{AgentCommand, AgentProcess, scrubbed_env};
use super::session::{AcpSession, AcpUpdate, StopReason};
use super::terminal::Terminals;
use crate::agent::ToolSetup;
use corral_core::domain::ActionClass;
use corral_core::event::{
    EventBody, FailureReason, ModelDelta, ModelResponse, PlanStep, PlanUpdated, RunCompleted,
    RunFailed,
};
use corral_core::supervisor::{CancelToken, EventSink, RunDriver, RunFuture, RunRequest};
use corral_tools::ToolRunner;
use std::sync::Arc;
use std::time::Duration;

/// Runs one ACP agent.
pub struct AcpDriver {
    command: AgentCommand,
    grace: Duration,
    tools: Option<ToolSetup>,
    terminals: Option<Arc<Terminals>>,
}

impl AcpDriver {
    /// The agent `command` starts, stopped within 2 s.
    pub fn new(command: AgentCommand) -> Self {
        Self {
            command,
            grace: Duration::from_secs(2),
            tools: None,
            terminals: None,
        }
    }

    /// The same, with Corral serving the agent's terminal through `terminals`, whose
    /// [`Terminals::tool`] is in the `tools` gateway: each command starts only through the gate
    /// (TP-ACP-08, 15). Needs [`Self::with_tools`].
    #[must_use]
    pub fn with_terminals(mut self, terminals: Arc<Terminals>) -> Self {
        self.terminals = Some(terminals);
        self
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

    /// The same, stopped within `grace`.
    #[must_use]
    pub fn with_grace(mut self, grace: Duration) -> Self {
        self.grace = grace;
        self
    }
}

impl RunDriver for AcpDriver {
    fn run(&self, request: RunRequest, sink: EventSink, cancel: CancelToken) -> RunFuture {
        let (command, grace) = (self.command.clone(), self.grace);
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
        Box::pin(async move { drive(command, grace, request.prompt, sink, cancel, host).await })
    }
}

async fn drive(
    command: AgentCommand,
    grace: Duration,
    prompt: String,
    sink: EventSink,
    cancel: CancelToken,
    host: Arc<dyn AcpHost>,
) {
    // Whatever the run started stops with it, however it ends (dropped futures included).
    let _finish = Finish(Arc::clone(&host));
    let env = scrubbed_env(&command, std::env::vars());
    let (mut process, stdout, stdin) = match AgentProcess::spawn(&command, env) {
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
        opened = AcpSession::open_with(stdout, stdin, command.cwd.clone(), host) => opened,
        () = cancel.cancelled() => {
            process.stop(grace).await;
            return;
        }
    };
    let (session, mut updates) = match opened {
        Ok(opened) => opened,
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
    let mut text = String::new();
    let turn = session.prompt(&prompt);
    tokio::pin!(turn);
    let ended = loop {
        tokio::select! {
            ended = &mut turn => break Some(ended),
            Some(update) = updates.recv() => {
                if !forward(&sink, update, &mut text) {
                    break None;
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
        if !forward(&sink, update, &mut text) {
            break;
        }
    }
    process.stop(grace / 2).await;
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
        | AcpUpdate::Skipped { .. } => true,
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
