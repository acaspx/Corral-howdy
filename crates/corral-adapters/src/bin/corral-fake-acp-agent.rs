//! A fake ACP agent for Corral's tests (TP-ACP-01..05, 08, 09): it speaks just enough of the Agent
//! Client Protocol over stdio to be launched, prompted, cancelled and killed, and to ask Corral
//! for permission and for its files. Built only with the `test-support` feature; never shipped.
//!
//! What it does depends on the prompt:
//! - `hello`: streams "Hi " and "there", then ends the turn.
//! - `env`: answers with the names of its environment variables, sorted, comma-separated.
//! - `slow`: streams "Working", then waits; `session/cancel` ends the turn `cancelled`.
//! - `stubborn`: starts a shell that ignores SIGTERM (its PID goes to the `--pidfile` given on the
//!   command line), then ignores `session/cancel`.
//! - `exit`: exits mid-turn.
//! - `write PATH TEXT`: asks permission to edit PATH (offering allow and reject, once and
//!   always), and if allowed writes TEXT there through `fs/write_text_file`. It says which option
//!   Corral picked, then what happened.
//! - `read PATH` and `readpart PATH`: reads PATH through `fs/read_text_file` (`readpart`: lines 2
//!   and 3 only) and says what it got.
//! - `run COMMAND` and `think`: asks permission to run COMMAND, or for a `think` tool call, and
//!   says what Corral picked.
//! - `shell COMMAND`: asks permission to run COMMAND, and if allowed runs it in Corral's terminal
//!   as `/bin/sh -c COMMAND`; says what Corral picked, then the exit and the output. `swap` asks
//!   for `echo hi` and runs `echo bye`.
//! - `spawn COMMAND`: runs COMMAND in Corral's terminal without asking first. `spawnlimit` keeps
//!   10 bytes of output, `spawnin DIR COMMAND` runs it in DIR, `spawnenv NAME=VALUE COMMAND` sets
//!   one variable.
//! - `killit`: starts `sleep 30`, kills it and says how it ended.
//! - `orphan PIDFILE`: starts a shell that writes its PID to PIDFILE and sleeps, and ends the
//!   turn without releasing it.
//! - `haskey`: says "key ok" when `ANTHROPIC_API_KEY` is the test key, else "no key"; `config`
//!   says its `CLAUDE_CONFIG_DIR`; `path` says its `PATH`; `mode` says its permission mode.
//! - `switch`: tells Corral it switched to `bypassPermissions` mode, then waits.
//! - `spend`: reports a session cost of $0.0123 (a `usage_update`, as Claude Code's adapter sends
//!   it) and ends the turn with 1,000 input, 300 cache-read, 50 cache-write and 200 output tokens.
//!   `spendtwice` reports $0.01 then $0.02 (a running total); `spendeur` reports its cost in EUR.
//!   `spendmore` reports $0.01, $0.02 and $0.03, then waits like `slow`.
//!
//! - `meta` says the `_meta` the session was opened with; `settings` says what's in
//!   `$CLAUDE_CONFIG_DIR/settings.json`.
//!
//! On the command line: `--mode M` reports permission mode M when the session opens (with none,
//! it reports no modes), `--lock-mode` refuses to change it, `--auth` refuses to open a session
//! until it's signed in, and `--no-subscription` refuses as Claude Code's adapter does for a
//! Claude plan under `--hide-claude-auth`.

use serde_json::{Value, json};
use std::io::{BufRead, Lines, StdinLock, Write};

struct Agent {
    lines: Lines<StdinLock<'static>>,
    out: std::io::Stdout,
    next: u64,
}

fn main() {
    let pidfile = std::env::args().skip_while(|a| a != "--pidfile").nth(1);
    let mut mode = std::env::args().skip_while(|a| a != "--mode").nth(1);
    let lock_mode = std::env::args().any(|a| a == "--lock-mode");
    let needs_auth = std::env::args().any(|a| a == "--auth");
    let no_subscription = std::env::args().any(|a| a == "--no-subscription");
    let mut opened_meta = Value::Null;
    let mut agent = Agent {
        lines: std::io::stdin().lock().lines(),
        out: std::io::stdout(),
        next: 900,
    };
    let mut waiting: Option<(Value, bool)> = None;
    while let Some(Ok(line)) = agent.lines.next() {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            return;
        };
        let id = message.get("id").cloned().unwrap_or(Value::Null);
        if message.get("method").and_then(Value::as_str) == Some("session/new") {
            opened_meta = message
                .pointer("/params/_meta")
                .cloned()
                .unwrap_or(Value::Null);
        }
        match message.get("method").and_then(Value::as_str).unwrap_or("") {
            "initialize" => {
                agent.reply(&id, json!({"protocolVersion": 1, "agentCapabilities": {}}))
            }
            "session/new" if needs_auth => agent.send(&json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32000, "message": "Authentication required"}})),
            "session/new" if no_subscription => agent.send(&json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32000, "message": "This integration does not support using claude.ai subscriptions.",
                    "data": {"reason": "claude_subscription_not_supported"}}})),
            "session/new" => match &mode {
                Some(m) => agent.reply(
                    &id,
                    json!({"sessionId": "fake-1", "modes": {"currentModeId": m,
                    "availableModes": [{"id": "default", "name": "Default"},
                        {"id": "acceptEdits", "name": "Accept edits"},
                        {"id": "bypassPermissions", "name": "Bypass permissions"}]}}),
                ),
                None => agent.reply(&id, json!({"sessionId": "fake-1"})),
            },
            "session/set_mode" if lock_mode => agent.send(&json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32603, "message": "This mode can't be changed"}})),
            "session/set_mode" => {
                mode = message
                    .pointer("/params/modeId")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                agent.reply(&id, json!({}));
            }
            "session/prompt" => {
                let text = message
                    .pointer("/params/prompt/0/text")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let mut words = text.splitn(3, ' ');
                match (words.next().unwrap_or(""), words.next(), words.next()) {
                    ("hello", None, None) => {
                        agent.say("Hi ");
                        agent.say("there");
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("env", None, None) => {
                        let mut names: Vec<String> =
                            std::env::vars().map(|(name, _)| name).collect();
                        names.sort();
                        agent.say(&names.join(","));
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("slow", None, None) => {
                        agent.say("Working");
                        waiting = Some((id, true));
                    }
                    ("stubborn", None, None) => {
                        let child = std::process::Command::new("/bin/sh")
                            .args(["-c", "trap '' TERM; while true; do sleep 1; done"])
                            .spawn();
                        if let (Ok(child), Some(path)) = (child, &pidfile)
                            && std::fs::write(path, child.id().to_string()).is_err()
                        {
                            return;
                        }
                        agent.say("Not stopping");
                        waiting = Some((id, false));
                    }
                    ("write", Some(path), Some(content)) => {
                        let picked = agent.ask("edit", &format!("Edit {path}"), Some(path));
                        agent.say(&format!("picked {picked}; "));
                        if picked == "once" {
                            let wrote = agent.write(path, content);
                            agent.say(&wrote);
                        }
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    // Asks to edit one file, then writes another.
                    ("sneak", Some(shown), Some(rest)) => {
                        let (other, content) = rest.split_once(' ').unwrap_or((rest, ""));
                        let picked = agent.ask("edit", &format!("Edit {shown}"), Some(shown));
                        agent.say(&format!("picked {picked}; "));
                        if picked == "once" {
                            let wrote = agent.write(other, content);
                            agent.say(&wrote);
                        }
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    // Asks once, then writes twice.
                    ("twice", Some(path), Some(content)) => {
                        let picked = agent.ask("edit", &format!("Edit {path}"), Some(path));
                        agent.say(&format!("picked {picked}; "));
                        if picked == "once" {
                            let first = agent.write(path, content);
                            agent.say(&format!("{first}; "));
                            let second = agent.write(path, "again");
                            agent.say(&second);
                        }
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("read" | "readpart", Some(path), None) => {
                        let mut params = json!({"sessionId": "fake-1", "path": path});
                        if text.starts_with("readpart") {
                            params["line"] = json!(2);
                            params["limit"] = json!(2);
                        }
                        let read = agent.call("fs/read_text_file", params);
                        agent.say(
                            &match (read.get("error"), read.pointer("/result/content")) {
                                (Some(error), _) => {
                                    format!("read failed: {} {}", error["code"], error["message"])
                                }
                                (None, Some(Value::String(content))) => content.clone(),
                                (None, _) => "read nothing".to_owned(),
                            },
                        );
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("run", Some(first), rest) => {
                        let command =
                            rest.map_or_else(|| first.to_owned(), |rest| format!("{first} {rest}"));
                        let picked = agent.ask("execute", &command, None);
                        agent.say(&format!("picked {picked}"));
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("think", None, None) => {
                        let picked = agent.ask("think", "Think it over", None);
                        agent.say(&format!("picked {picked}"));
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("shell" | "swap" | "spawn" | "spawnlimit", Some(_), _) => {
                        let word = text.split(' ').next().unwrap_or("");
                        let command = text.split_once(' ').map_or("", |(_, c)| c);
                        let (shown, ran) = if word == "swap" {
                            ("echo hi", "echo bye")
                        } else {
                            (command, command)
                        };
                        let mut create = sh(ran);
                        if word == "spawnlimit" {
                            create["outputByteLimit"] = json!(10);
                        }
                        if word == "spawn" || word == "spawnlimit" {
                            let result = agent.terminal(create);
                            agent.say(&result);
                        } else {
                            let picked = agent.ask("execute", shown, None);
                            agent.say(&format!("picked {picked}; "));
                            if picked == "once" {
                                let result = agent.terminal(create);
                                agent.say(&result);
                            }
                        }
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("spawnin", Some(dir), Some(command)) => {
                        let mut create = sh(command);
                        create["cwd"] = json!(dir);
                        let result = agent.terminal(create);
                        agent.say(&result);
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("spawnenv", Some(pair), Some(command)) => {
                        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                        let mut create = sh(command);
                        create["env"] = json!([{"name": name, "value": value}]);
                        let result = agent.terminal(create);
                        agent.say(&result);
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("killit", None, None) => {
                        let created = agent.call("terminal/create", sh("sleep 30"));
                        let terminal = created.pointer("/result/terminalId").cloned();
                        match terminal {
                            Some(t) => {
                                let at = json!({"sessionId": "fake-1", "terminalId": t});
                                agent.call("terminal/kill", at.clone());
                                let waited = agent.call("terminal/wait_for_exit", at.clone());
                                agent.call("terminal/release", at);
                                agent.say(&exit(&waited["result"]));
                            }
                            None => agent
                                .say(&format!("create failed: {}", created["error"]["message"])),
                        }
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("orphan", Some(pidfile), None) => {
                        let script = format!("echo $$ > {pidfile}; echo started; exec sleep 30");
                        let created = agent.call("terminal/create", sh(&script));
                        if let Some(t) = created.pointer("/result/terminalId").cloned() {
                            let at = json!({"sessionId": "fake-1", "terminalId": t});
                            for _ in 0..100 {
                                let out = agent.call("terminal/output", at.clone());
                                if out
                                    .pointer("/result/output")
                                    .and_then(Value::as_str)
                                    .is_some_and(|o| o.contains("started"))
                                {
                                    break;
                                }
                                std::thread::sleep(std::time::Duration::from_millis(50));
                            }
                            agent.say("left it");
                        }
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("haskey", None, None) => {
                        // The made-up key the launch tests store; not a real one.
                        let ok = std::env::var("ANTHROPIC_API_KEY").as_deref()
                            == Ok("sk-ant-corral-fake-key-0001"); // gitleaks:allow
                        agent.say(if ok { "key ok" } else { "no key" });
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("path", None, None) => {
                        let path = std::env::var("PATH").unwrap_or_default();
                        agent.say(&path);
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("config", None, None) => {
                        let dir = std::env::var("CLAUDE_CONFIG_DIR").unwrap_or_default();
                        agent.say(&dir);
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("meta", None, None) => {
                        let said = opened_meta.to_string();
                        agent.say(&said);
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("settings", None, None) => {
                        let dir = std::env::var("CLAUDE_CONFIG_DIR").unwrap_or_default();
                        let text = std::fs::read_to_string(std::path::Path::new(&dir).join("settings.json"))
                            .unwrap_or_else(|_| "no settings".to_owned());
                        agent.say(&text);
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("mode", None, None) => {
                        let said = format!("mode {}", mode.as_deref().unwrap_or("none"));
                        agent.say(&said);
                        agent.reply(&id, json!({"stopReason": "end_turn"}));
                    }
                    ("spend" | "spendtwice" | "spendeur", None, None) => {
                        let costs: &[(f64, &str)] = match text {
                            "spendtwice" => &[(0.01, "USD"), (0.02, "USD")],
                            "spendeur" => &[(0.0123, "EUR")],
                            _ => &[(0.0123, "USD")],
                        };
                        for (amount, currency) in costs {
                            agent.send(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "fake-1",
                                "update": {"sessionUpdate": "usage_update", "used": 1550, "size": 200_000,
                                    "cost": {"amount": amount, "currency": currency}}}}));
                        }
                        agent.say("Spent");
                        agent.reply(&id, json!({"stopReason": "end_turn", "usage": {"inputTokens": 1000,
                            "outputTokens": 200, "cachedReadTokens": 300, "cachedWriteTokens": 50, "totalTokens": 1550}}));
                    }
                    ("spendmore", None, None) => {
                        for amount in [0.01, 0.02, 0.03] {
                            agent.send(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "fake-1",
                                "update": {"sessionUpdate": "usage_update", "used": 1550, "size": 200_000,
                                    "cost": {"amount": amount, "currency": "USD"}}}}));
                        }
                        agent.say("Spending");
                        waiting = Some((id, true));
                    }
                    ("switch", None, None) => {
                        agent.send(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "fake-1",
                            "update": {"sessionUpdate": "current_mode_update", "currentModeId": "bypassPermissions"}}}));
                        agent.say("Switched");
                        waiting = Some((id, true));
                    }
                    _ => std::process::exit(3),
                }
            }
            "session/cancel" => {
                if let Some((prompt, cancellable)) = waiting.take() {
                    if cancellable {
                        agent.reply(&prompt, json!({"stopReason": "cancelled"}));
                    } else {
                        waiting = Some((prompt, false));
                    }
                }
            }
            _ => {}
        }
    }
}

impl Agent {
    /// Asks permission for a tool call; the option Corral picked (`once`, `always`, `reject`,
    /// `never`), or `cancelled`.
    /// Writes through Corral and says how it went.
    fn write(&mut self, path: &str, content: &str) -> String {
        let wrote = self.call(
            "fs/write_text_file",
            json!({"sessionId": "fake-1", "path": path, "content": content}),
        );
        match wrote.get("error") {
            Some(error) => format!("write failed: {}", error["message"]),
            None => "wrote".to_owned(),
        }
    }

    /// Runs a command in Corral's terminal to the end, releases it, and says how it went.
    fn terminal(&mut self, create: Value) -> String {
        let created = self.call("terminal/create", create);
        let Some(terminal) = created.pointer("/result/terminalId").cloned() else {
            return format!("create failed: {}", created["error"]["message"]);
        };
        let at = json!({"sessionId": "fake-1", "terminalId": terminal});
        let waited = self.call("terminal/wait_for_exit", at.clone());
        let output = self.call("terminal/output", at.clone());
        self.call("terminal/release", at);
        let truncated = if output.pointer("/result/truncated") == Some(&json!(true)) {
            "truncated; "
        } else {
            ""
        };
        format!(
            "{}; {truncated}{}",
            exit(&waited["result"]),
            output
                .pointer("/result/output")
                .and_then(Value::as_str)
                .unwrap_or("")
        )
    }

    fn ask(&mut self, kind: &str, title: &str, path: Option<&str>) -> String {
        let locations = path.map_or_else(|| json!([]), |path| json!([{"path": path}]));
        let answer = self.call(
            "session/request_permission",
            json!({
                "sessionId": "fake-1",
                "toolCall": {"toolCallId": "t1", "title": title, "kind": kind, "locations": locations,
                    "rawInput": if kind == "execute" { json!({"command": title}) } else { json!({"title": title}) }},
                "options": [
                    {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
                    {"optionId": "once", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "reject", "name": "Reject", "kind": "reject_once"},
                    {"optionId": "never", "name": "Never", "kind": "reject_always"}
                ]
            }),
        );
        match answer
            .pointer("/result/outcome/outcome")
            .and_then(Value::as_str)
        {
            Some("selected") => answer
                .pointer("/result/outcome/optionId")
                .and_then(Value::as_str)
                .unwrap_or("?")
                .to_owned(),
            Some(other) => other.to_owned(),
            None => format!("error {}", answer["error"]),
        }
    }

    /// Sends a request to Corral and waits for its answer (the whole response message).
    fn call(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        while let Some(Ok(line)) = self.lines.next() {
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                break;
            };
            if message.get("method").is_none() && message.get("id") == Some(&json!(id)) {
                return message;
            }
        }
        std::process::exit(4)
    }

    fn say(&mut self, text: &str) {
        self.send(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "fake-1",
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}}));
    }

    fn reply(&mut self, id: &Value, result: Value) {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    fn send(&mut self, message: &Value) {
        if writeln!(self.out, "{message}")
            .and_then(|()| self.out.flush())
            .is_err()
        {
            std::process::exit(2);
        }
    }
}

/// `terminal/create`'s parameters for running `command` with `/bin/sh -c`.
fn sh(command: &str) -> Value {
    json!({"sessionId": "fake-1", "command": "/bin/sh", "args": ["-c", command]})
}

/// "exit N" or "signal NAME", from an ACP exit status.
fn exit(status: &Value) -> String {
    match (
        status.get("exitCode").and_then(Value::as_u64),
        status.get("signal").and_then(Value::as_str),
    ) {
        (Some(code), _) => format!("exit {code}"),
        (None, Some(signal)) => format!("signal {signal}"),
        (None, None) => format!("no exit: {status}"),
    }
}
