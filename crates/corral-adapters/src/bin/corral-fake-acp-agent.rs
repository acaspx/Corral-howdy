//! A fake ACP agent for Corral's tests (TP-ACP-01..05): it speaks just enough of the Agent Client
//! Protocol over stdio to be launched, prompted, cancelled and killed. Built only with the
//! `test-support` feature; never shipped.
//!
//! What it does depends on the prompt:
//! - `hello`: streams "Hi " and "there", then ends the turn.
//! - `env`: answers with the names of its environment variables, sorted, comma-separated.
//! - `slow`: streams "Working", then waits; `session/cancel` ends the turn `cancelled`.
//! - `stubborn`: starts a shell that ignores SIGTERM (its PID goes to the `--pidfile` given on the
//!   command line), then ignores `session/cancel`.
//! - `exit`: exits mid-turn.

use serde_json::{Value, json};
use std::io::{BufRead, Write};

fn main() {
    let pidfile = std::env::args().skip_while(|a| a != "--pidfile").nth(1);
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    let mut waiting: Option<(Value, bool)> = None;
    for line in stdin.lock().lines() {
        let Ok(line) = line else { return };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            return;
        };
        let id = message.get("id").cloned().unwrap_or(Value::Null);
        match message.get("method").and_then(Value::as_str).unwrap_or("") {
            "initialize" => reply(
                &mut out,
                &id,
                json!({"protocolVersion": 1, "agentCapabilities": {}}),
            ),
            "session/new" => reply(&mut out, &id, json!({"sessionId": "fake-1"})),
            "session/prompt" => {
                let text = message
                    .pointer("/params/prompt/0/text")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                match text {
                    "hello" => {
                        say(&mut out, "Hi ");
                        say(&mut out, "there");
                        reply(&mut out, &id, json!({"stopReason": "end_turn"}));
                    }
                    "env" => {
                        let mut names: Vec<String> =
                            std::env::vars().map(|(name, _)| name).collect();
                        names.sort();
                        say(&mut out, &names.join(","));
                        reply(&mut out, &id, json!({"stopReason": "end_turn"}));
                    }
                    "slow" => {
                        say(&mut out, "Working");
                        waiting = Some((id, true));
                    }
                    "stubborn" => {
                        let child = std::process::Command::new("/bin/sh")
                            .args(["-c", "trap '' TERM; while true; do sleep 1; done"])
                            .spawn();
                        if let (Ok(child), Some(path)) = (child, &pidfile)
                            && std::fs::write(path, child.id().to_string()).is_err()
                        {
                            return;
                        }
                        say(&mut out, "Not stopping");
                        waiting = Some((id, false));
                    }
                    _ => std::process::exit(3),
                }
            }
            "session/cancel" => {
                if let Some((prompt, cancellable)) = waiting.take() {
                    if cancellable {
                        reply(&mut out, &prompt, json!({"stopReason": "cancelled"}));
                    } else {
                        waiting = Some((prompt, false));
                    }
                }
            }
            _ => {}
        }
    }
}

fn say(out: &mut impl Write, text: &str) {
    send(
        out,
        &json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "fake-1",
        "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}}),
    );
}

fn reply(out: &mut impl Write, id: &Value, result: Value) {
    send(out, &json!({"jsonrpc": "2.0", "id": id, "result": result}));
}

fn send(out: &mut impl Write, message: &Value) {
    if writeln!(out, "{message}")
        .and_then(|()| out.flush())
        .is_err()
    {
        std::process::exit(2);
    }
}
