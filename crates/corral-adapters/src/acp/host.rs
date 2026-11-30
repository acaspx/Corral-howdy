//! What Corral serves an ACP agent (Spike S4 steps 3 and 4; TP-ACP-08, 09): its file reads and
//! writes, and its permission requests. [`Refusing`] serves nothing and permits nothing. The
//! driver's host, [`Gated`], takes every one of them through the run's [`ToolRunner`]: the
//! agent's policy decides, a checkpoint asks the user when it says ask, and the sandbox bounds
//! the files. Nothing here decides anything itself (AGENTS.md rule 3).

use super::rpc::RpcError;
use super::terminal::Terminals;
use corral_core::domain::ActionClass;
use corral_core::supervisor::{CancelToken, EventSink};
use corral_tools::{BoxFuture, Tool, ToolAnswer, ToolError, ToolRunner};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// A tool call the agent asked permission for. Everything in it is the agent's own description:
/// untrusted text.
#[derive(Debug, Clone, PartialEq)]
pub struct PermissionAsk {
    /// The agent's kind for the call (`read`, `edit`, `execute`, …).
    pub kind: String,
    /// What the agent says it's doing.
    pub title: String,
    /// The files it names.
    pub locations: Vec<String>,
    /// Its raw input, as the agent sent it.
    pub input: Value,
}

/// Corral's answer to a permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permit {
    /// Allowed, this once.
    Once,
    /// Refused.
    Reject,
    /// No answer: the run is ending, or Corral can't decide these.
    Cancel,
}

/// The agent's terminal requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalCall {
    /// `terminal/create`: start a command.
    Create,
    /// `terminal/output`: its output so far.
    Output,
    /// `terminal/wait_for_exit`: how it ended.
    Wait,
    /// `terminal/kill`: kill it, keeping its output.
    Kill,
    /// `terminal/release`: kill it if running, and forget it.
    Release,
}

impl TerminalCall {
    /// The ACP method, or `None` for one that isn't a terminal request.
    pub fn of(method: &str) -> Option<Self> {
        match method {
            "terminal/create" => Some(Self::Create),
            "terminal/output" => Some(Self::Output),
            "terminal/wait_for_exit" => Some(Self::Wait),
            "terminal/kill" => Some(Self::Kill),
            "terminal/release" => Some(Self::Release),
            _ => None,
        }
    }

    /// Its ACP method name.
    pub fn method(self) -> &'static str {
        match self {
            Self::Create => "terminal/create",
            Self::Output => "terminal/output",
            Self::Wait => "terminal/wait_for_exit",
            Self::Kill => "terminal/kill",
            Self::Release => "terminal/release",
        }
    }
}

/// What Corral serves an agent.
pub trait AcpHost: Send + Sync + 'static {
    /// Whether Corral serves the agent's file reads and writes.
    fn serves_files(&self) -> bool;
    /// Decides a permission request.
    fn permit(&self, ask: PermissionAsk) -> BoxFuture<'static, Permit>;
    /// The text of the file at `path`.
    fn read(&self, path: String) -> BoxFuture<'static, Result<String, RpcError>>;
    /// Writes `content` to the file at `path`.
    fn write(&self, path: String, content: String) -> BoxFuture<'static, Result<(), RpcError>>;
    /// Whether Corral serves the agent's terminal.
    fn serves_terminal(&self) -> bool {
        false
    }
    /// Answers a terminal request.
    fn terminal(
        &self,
        call: TerminalCall,
        params: Value,
    ) -> BoxFuture<'static, Result<Value, RpcError>> {
        let _ = params; // Not served by default.
        Box::pin(async move { Err(RpcError::method_not_found(call.method())) })
    }
    /// The run is over: let go of anything still running.
    fn finish(&self) {}
}

/// Serves nothing and permits nothing: every permission request is cancelled.
pub struct Refusing;

impl AcpHost for Refusing {
    fn serves_files(&self) -> bool {
        false
    }

    fn permit(&self, _ask: PermissionAsk) -> BoxFuture<'static, Permit> {
        Box::pin(async { Permit::Cancel })
    }

    fn read(&self, _path: String) -> BoxFuture<'static, Result<String, RpcError>> {
        Box::pin(async { Err(RpcError::method_not_found("fs/read_text_file")) })
    }

    fn write(&self, _path: String, _content: String) -> BoxFuture<'static, Result<(), RpcError>> {
        Box::pin(async { Err(RpcError::method_not_found("fs/write_text_file")) })
    }
}

/// Everything through the run's gate.
pub struct Gated {
    runner: Arc<ToolRunner>,
    sink: EventSink,
    cancel: CancelToken,
    files: bool,
    terminals: Option<Arc<Terminals>>,
    /// The terminals this run started; it can reach no others.
    started: Arc<Mutex<Vec<String>>>,
}

impl Gated {
    /// A host over one run's `runner`. It serves files when `files` (the agent has `fs.read` and
    /// `fs.write`).
    pub fn new(runner: Arc<ToolRunner>, sink: EventSink, cancel: CancelToken, files: bool) -> Self {
        Self {
            runner,
            sink,
            cancel,
            files,
            terminals: None,
            started: Arc::default(),
        }
    }

    /// The same, serving the agent's terminal through `terminals` (whose `acp.terminal` tool is
    /// in the agent's gateway).
    #[must_use]
    pub fn with_terminals(mut self, terminals: Arc<Terminals>) -> Self {
        self.terminals = Some(terminals);
        self
    }
}

impl Drop for Gated {
    fn drop(&mut self) {
        self.finish();
    }
}

/// `-32000` with `message`.
fn failed(message: String) -> RpcError {
    RpcError {
        code: -32000,
        message,
    }
}

impl AcpHost for Gated {
    fn serves_files(&self) -> bool {
        self.files
    }

    fn permit(&self, ask: PermissionAsk) -> BoxFuture<'static, Permit> {
        let (runner, sink, cancel) = (self.runner.clone(), self.sink.clone(), self.cancel.clone());
        Box::pin(async move {
            let args = json!({"title": ask.title, "locations": ask.locations, "input": ask.input});
            match runner
                .call(permission_tool(&ask.kind), args, &sink, &cancel)
                .await
            {
                ToolAnswer::Ran { .. } => Permit::Once,
                ToolAnswer::Failed { .. } | ToolAnswer::Denied { .. } => Permit::Reject,
                ToolAnswer::Stopped => Permit::Cancel,
            }
        })
    }

    fn read(&self, path: String) -> BoxFuture<'static, Result<String, RpcError>> {
        let (runner, sink, cancel) = (self.runner.clone(), self.sink.clone(), self.cancel.clone());
        Box::pin(async move {
            runner
                .call_full("fs.read", json!({"path": path}), &sink, &cancel)
                .await
                .map_err(|answer| refused(&answer))
        })
    }

    fn write(&self, path: String, content: String) -> BoxFuture<'static, Result<(), RpcError>> {
        let (runner, sink, cancel) = (self.runner.clone(), self.sink.clone(), self.cancel.clone());
        Box::pin(async move {
            match runner
                .call(
                    "fs.write",
                    json!({"path": path, "content": content}),
                    &sink,
                    &cancel,
                )
                .await
            {
                ToolAnswer::Ran { .. } => Ok(()),
                answer @ (ToolAnswer::Failed { .. }
                | ToolAnswer::Denied { .. }
                | ToolAnswer::Stopped) => Err(refused(&answer)),
            }
        })
    }

    fn serves_terminal(&self) -> bool {
        self.terminals.is_some()
    }

    fn terminal(
        &self,
        call: TerminalCall,
        params: Value,
    ) -> BoxFuture<'static, Result<Value, RpcError>> {
        let Some(terminals) = self.terminals.clone() else {
            return Box::pin(async move { Err(RpcError::method_not_found(call.method())) });
        };
        let (runner, sink, cancel) = (self.runner.clone(), self.sink.clone(), self.cancel.clone());
        let started = self.started.clone();
        Box::pin(async move {
            if call == TerminalCall::Create {
                // Refuse what can't run before asking anyone about it.
                terminals.check(&params).map_err(failed)?;
                let mut args = params;
                if let Some(map) = args.as_object_mut() {
                    map.remove("sessionId");
                }
                let id = runner
                    .call_full("acp.terminal", args, &sink, &cancel)
                    .await
                    .map_err(|answer| refused(&answer))?;
                started
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(id.clone());
                return Ok(json!({"terminalId": id}));
            }
            let id = params
                .get("terminalId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let ours = started
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(&id);
            if !ours {
                return Err(failed(format!("There's no terminal {id}.")));
            }
            match call {
                TerminalCall::Create => Err(failed("Already started.".into())),
                TerminalCall::Output => terminals.output(&id).map_err(failed),
                TerminalCall::Wait => terminals.wait(&id).await.map_err(failed),
                TerminalCall::Kill => terminals.kill(&id).map(|()| json!({})).map_err(failed),
                TerminalCall::Release => {
                    started
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .retain(|t| *t != id);
                    terminals.release(&id).map(|()| json!({})).map_err(failed)
                }
            }
        })
    }

    fn finish(&self) {
        let Some(terminals) = &self.terminals else {
            return;
        };
        let left: Vec<String> = self
            .started
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain(..)
            .collect();
        for id in left {
            if let Err(e) = terminals.release(&id) {
                eprintln!("corral: couldn't release a terminal at the run's end: {e}");
            }
        }
    }
}

/// `-32000`, with Corral's reason in plain words.
fn refused(answer: &ToolAnswer) -> RpcError {
    let message = match answer {
        ToolAnswer::Ran { .. } => "It ran.".to_owned(),
        ToolAnswer::Failed { message } => message.clone(),
        ToolAnswer::Denied { reason, note } => match note {
            Some(note) => format!("{reason} The user said: {note}"),
            None => reason.clone(),
        },
        ToolAnswer::Stopped => "The run has ended.".to_owned(),
    };
    RpcError {
        code: -32000,
        message,
    }
}

/// The permission tool for an agent's kind of call. A kind Corral doesn't know has no tool, so
/// the policy sees it as `unknown` and denies it.
pub fn permission_tool(kind: &str) -> &'static str {
    match kind {
        "read" | "search" => "acp.read",
        "edit" | "move" => "acp.edit",
        "delete" => "acp.delete",
        "execute" => "acp.execute",
        "fetch" => "acp.fetch",
        _ => "acp.other",
    }
}

/// The tools a permission request is decided as, to register in an ACP agent's gateway. Each is
/// classed by what the agent said it would do, and does nothing when it runs: answering the agent
/// "allow once" is its only effect. An approval covers the one call it announced (the write to
/// exactly the path it showed, TP-POL-13); anything else the agent then does is decided on its
/// own.
pub fn permission_tools() -> Vec<Arc<dyn Tool>> {
    [
        ("acp.read", ActionClass::ReadLocal),
        ("acp.edit", ActionClass::WriteLocal),
        ("acp.delete", ActionClass::DeleteLocal),
        ("acp.execute", ActionClass::ExecShell),
        ("acp.fetch", ActionClass::NetRead),
    ]
    .into_iter()
    .map(|(name, class)| Arc::new(Permission { name, class }) as Arc<dyn Tool>)
    .collect()
}

struct Permission {
    name: &'static str,
    class: ActionClass,
}

impl Tool for Permission {
    fn name(&self) -> &str {
        self.name
    }

    fn class(&self) -> ActionClass {
        self.class
    }

    /// The command it would run, or the file it names, or its title: an approval "for the rest
    /// of the run" of a high-risk class stays pinned to it, and an approval once covers the call
    /// to exactly it (TP-POL-13).
    fn destination(&self, args: &Value) -> Option<String> {
        args.pointer("/input/command")
            .and_then(Value::as_str)
            .or_else(|| args.pointer("/locations/0").and_then(Value::as_str))
            .or_else(|| args.get("title").and_then(Value::as_str))
            .map(str::to_owned)
    }

    /// The agent carries the effect out itself, through Corral, in the call that follows: an
    /// approved edit of `plan.md` covers the one write to exactly that path (TP-POL-13).
    fn covers_next(&self) -> bool {
        true
    }

    fn call<'a>(&'a self, _args: &'a Value) -> BoxFuture<'a, Result<String, ToolError>> {
        Box::pin(async { Ok("Corral allowed it once.".to_owned()) })
    }
}
