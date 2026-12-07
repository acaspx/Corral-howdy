//! An ACP agent's terminal, served by Corral (Spike S4 step 4; TP-ACP-08, 09, 15; security model
//! T32). Starting a command is the only effect, and it happens only inside [`Terminals::tool`]'s
//! call, which runs only with an allow token from the gate: the agent's policy decides, a
//! checkpoint shows the exact command, and only then does it start. It runs in its own process
//! group, in the agent's folder (or below it), with Corral's scrubbed environment plus any
//! variables the agent set, which the checkpoint shows; variables that would load code into it
//! are refused. Reading its output, waiting for it, killing and releasing it act only on a
//! command that was approved. The folder check is a bound on where it starts, not a sandbox: an
//! approved command can do anything the user can, which is why every one asks (T32).

use super::limits::{Limits, find, limited};
use super::process::signal_group;
use corral_core::domain::ActionClass;
use corral_tools::{BoxFuture, Tool, ToolError};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::sync::watch;

/// The most output Corral keeps for one command, from the end, whatever the agent asks for.
pub const OUTPUT_KEPT: usize = 1024 * 1024;

/// Variables an agent may not set, because they make a program load or run code it didn't name.
const LOADER_PREFIXES: &[&str] = &["DYLD_", "LD_"];
const LOADERS: &[&str] = &[
    "BASH_ENV",
    "ENV",
    "ZDOTDIR",
    "PROMPT_COMMAND",
    "SHELLOPTS",
    "BASHOPTS",
    "PS4",
    "IFS",
    "PERL5OPT",
    "PYTHONSTARTUP",
    "NODE_OPTIONS",
    "RUBYOPT",
];

/// Shells whose `-c SCRIPT` is shown as the script itself, so an approved request to run `npm test`
/// matches starting `/bin/sh -c "npm test"`.
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash"];

/// The commands Corral started for an agent, and how it starts them.
pub struct Terminals {
    root: PathBuf,
    env: Vec<(String, String)>,
    next: AtomicU64,
    running: Mutex<HashMap<String, Arc<Term>>>,
}

/// A command `terminal/create` asked for, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The program.
    pub program: String,
    /// Its arguments.
    pub args: Vec<String>,
    /// Variables the agent set, on top of Corral's.
    pub env: Vec<(String, String)>,
    /// Where it runs: the agent's folder or below it.
    pub cwd: PathBuf,
    /// How much output to keep, from the end.
    pub limit: usize,
}

struct Term {
    group: Option<u32>,
    output: Arc<Mutex<Kept>>,
    exit: watch::Receiver<Option<Value>>,
}

#[derive(Default)]
struct Kept {
    bytes: Vec<u8>,
    truncated: bool,
    limit: usize,
}

impl Terminals {
    /// Commands that start in `root` (the agent's folder) or below it, with `env` (Corral's
    /// scrubbed environment for the agent).
    pub fn new(root: PathBuf, env: Vec<(String, String)>) -> Self {
        // Kept as given if it can't be resolved: every command's folder is resolved before it's
        // compared, so then none matches and every command is refused (fails closed).
        let root = match std::fs::canonicalize(&root) {
            Ok(resolved) => resolved,
            Err(e) => {
                eprintln!(
                    "corral: the agent's folder can't be resolved, so no command will run: {e}"
                );
                root
            }
        };
        Self {
            root,
            env,
            next: AtomicU64::new(0),
            running: Mutex::default(),
        }
    }

    /// The gated tool that starts a command: `acp.terminal`, `exec.shell`. Register it in the
    /// agent's gateway.
    pub fn tool(self: &Arc<Self>) -> Arc<dyn Tool> {
        Arc::new(TerminalTool {
            terminals: Arc::clone(self),
        })
    }

    /// Checks `terminal/create`'s parameters before anything is asked. A refusal says why.
    pub fn check(&self, params: &Value) -> Result<Start, String> {
        let program = params
            .get("command")
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
            .ok_or("There's no command to run.")?
            .to_owned();
        let args = strings(params.get("args"))?;
        let mut env = Vec::new();
        for pair in params
            .get("env")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let name = pair.get("name").and_then(Value::as_str).unwrap_or("");
            let value = pair.get("value").and_then(Value::as_str).unwrap_or("");
            if name.is_empty() || name.contains('=') {
                return Err("A variable needs a name.".into());
            }
            if LOADERS.contains(&name) || LOADER_PREFIXES.iter().any(|p| name.starts_with(p)) {
                return Err(format!(
                    "Corral doesn't let an agent set {name}: it makes a program run code it didn't name."
                ));
            }
            env.push((name.to_owned(), value.to_owned()));
        }
        let cwd = match params.get("cwd").and_then(Value::as_str) {
            Some(dir) => std::fs::canonicalize(dir)
                .map_err(|_| format!("Corral can't find the folder {dir}."))?,
            None => self.root.clone(),
        };
        if !cwd.starts_with(&self.root) {
            return Err(format!(
                "Corral runs the agent's commands in its own folder, {}, and not in {}.",
                self.root.display(),
                cwd.display()
            ));
        }
        let limit = params
            .get("outputByteLimit")
            .and_then(Value::as_u64)
            .map_or(OUTPUT_KEPT, |n| {
                usize::try_from(n).unwrap_or(OUTPUT_KEPT).min(OUTPUT_KEPT)
            });
        Ok(Start {
            program,
            args,
            env,
            cwd,
            limit,
        })
    }

    /// Starts a checked command and returns its terminal's id.
    fn start(&self, start: Start) -> Result<String, String> {
        // The same limits as the agent's (TP-ACP-20).
        let path = start
            .env
            .iter()
            .chain(self.env.iter())
            .find(|(k, _)| k == "PATH")
            .map(|(_, v)| v.as_str());
        let found = find(std::path::Path::new(&start.program), path)
            .map_err(|e| format!("Corral couldn't start {}: {e}", start.program))?;
        let (program, args) = limited(&found, &start.args, &Limits::AGENT);
        let mut child = Command::new(program)
            .args(args)
            .current_dir(&start.cwd)
            .env_clear()
            .envs(self.env.iter().cloned())
            .envs(start.env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("Corral couldn't start {}: {e}", start.program))?;
        let group = child.id();
        let output = Arc::new(Mutex::new(Kept {
            limit: start.limit,
            ..Kept::default()
        }));
        let mut readers = Vec::new();
        if let Some(out) = child.stdout.take() {
            readers.push(tokio::spawn(keep(out, output.clone())));
        }
        if let Some(err) = child.stderr.take() {
            readers.push(tokio::spawn(keep(err, output.clone())));
        }
        let (exited, exit) = watch::channel(None);
        tokio::spawn(async move {
            let status = child.wait().await;
            // What it wrote just before exiting; a process it left behind can hold the pipes
            // open, so don't wait for that.
            let drained = async {
                for reader in readers {
                    if let Err(e) = reader.await {
                        eprintln!("corral: a terminal's output reader stopped: {e}");
                    }
                }
            };
            if tokio::time::timeout(Duration::from_millis(200), drained)
                .await
                .is_err()
            {
                eprintln!("corral: something a command started still holds its output open");
            }
            let status = match status {
                Ok(status) => match (status.code(), status.signal()) {
                    (Some(code), _) => json!({"exitCode": code, "signal": null}),
                    (None, Some(signal)) => {
                        json!({"exitCode": null, "signal": signal_name(signal)})
                    }
                    (None, None) => json!({"exitCode": null, "signal": null}),
                },
                Err(e) => {
                    eprintln!("corral: couldn't wait for a terminal's command: {e}");
                    json!({"exitCode": null, "signal": null})
                }
            };
            if exited.send(Some(status)).is_err() {
                // The terminal was released before its command ended: nobody is waiting.
            }
        });
        let id = format!("term-{}", self.next.fetch_add(1, Ordering::SeqCst) + 1);
        self.lock().insert(
            id.clone(),
            Arc::new(Term {
                group,
                output,
                exit,
            }),
        );
        Ok(id)
    }

    /// Its output so far, whether any was dropped from the start, and how it ended, if it has.
    pub fn output(&self, id: &str) -> Result<Value, String> {
        let term = self.get(id)?;
        let kept = term
            .output
            .lock()
            .map_err(|_| "The terminal's output is unreadable.".to_owned())?;
        let mut answer = json!({
            "output": String::from_utf8_lossy(&kept.bytes),
            "truncated": kept.truncated,
        });
        if let Some(status) = term.exit.borrow().clone() {
            answer["exitStatus"] = status;
        }
        Ok(answer)
    }

    /// How it ended, once it has.
    pub async fn wait(&self, id: &str) -> Result<Value, String> {
        let mut exit = self.get(id)?.exit.clone();
        let status = exit
            .wait_for(Option::is_some)
            .await
            .map_err(|_| "The terminal's command was lost.".to_owned())?
            .clone();
        Ok(status.unwrap_or(Value::Null))
    }

    /// Kills it and everything it started. The terminal stays, for its output.
    pub fn kill(&self, id: &str) -> Result<(), String> {
        let term = self.get(id)?;
        if term.exit.borrow().is_none()
            && let Some(group) = term.group
        {
            signal_group(group, "KILL");
        }
        Ok(())
    }

    /// Kills it if it's still running, and forgets it.
    pub fn release(&self, id: &str) -> Result<(), String> {
        let term = self
            .lock()
            .remove(id)
            .ok_or_else(|| format!("There's no terminal {id}."))?;
        // The whole group, so nothing it started outlives it. Its number can't name another
        // group while any of its processes is alive, and if none is, `kill` fails harmlessly.
        if let Some(group) = term.group {
            signal_group(group, "KILL");
        }
        Ok(())
    }

    fn get(&self, id: &str) -> Result<Arc<Term>, String> {
        self.lock()
            .get(id)
            .cloned()
            .ok_or_else(|| format!("There's no terminal {id}."))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Term>>> {
        self.running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The command as the user should see it and as an approval names it: `NAME=value program args`,
/// with arguments quoted where a shell would need it, and a shell's `-c SCRIPT` as the script.
pub fn command_line(start: &Start) -> String {
    let program = start.program.rsplit('/').next().unwrap_or(&start.program);
    let command = match start.args.as_slice() {
        [flag, script] if SHELLS.contains(&program) && flag == "-c" => script.clone(),
        args => std::iter::once(start.program.as_str())
            .chain(args.iter().map(String::as_str))
            .map(quote)
            .collect::<Vec<_>>()
            .join(" "),
    };
    start
        .env
        .iter()
        .map(|(name, value)| format!("{name}={}", quote(value)))
        .chain(std::iter::once(command))
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:@%+=,".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

fn strings(value: Option<&Value>) -> Result<Vec<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "Every argument must be text.".to_owned())
            })
            .collect(),
        Some(_) => Err("The arguments must be a list.".into()),
    }
}

fn signal_name(signal: i32) -> String {
    match signal {
        1 => "SIGHUP".into(),
        2 => "SIGINT".into(),
        3 => "SIGQUIT".into(),
        6 => "SIGABRT".into(),
        9 => "SIGKILL".into(),
        11 => "SIGSEGV".into(),
        13 => "SIGPIPE".into(),
        15 => "SIGTERM".into(),
        other => format!("SIG{other}"),
    }
}

/// Appends what `from` writes to `kept`, keeping the last `limit` bytes, cut at a character.
async fn keep(from: impl AsyncRead + Unpin, kept: Arc<Mutex<Kept>>) {
    let mut from = from;
    let mut chunk = [0_u8; 8192];
    loop {
        match from.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                let Ok(mut kept) = kept.lock() else { return };
                kept.bytes.extend_from_slice(chunk.get(..n).unwrap_or(&[]));
                let mut over = kept.bytes.len().saturating_sub(kept.limit);
                if over > 0 {
                    while kept
                        .bytes
                        .get(over)
                        .is_some_and(|b| b & 0b1100_0000 == 0b1000_0000)
                    {
                        over += 1;
                    }
                    let over = over.min(kept.bytes.len());
                    kept.bytes.drain(..over);
                    kept.truncated = true;
                }
            }
        }
    }
}

struct TerminalTool {
    terminals: Arc<Terminals>,
}

impl Tool for TerminalTool {
    fn name(&self) -> &str {
        "acp.terminal"
    }

    fn class(&self) -> ActionClass {
        ActionClass::ExecShell
    }

    /// The exact command, so an approved request to run it covers starting it (TP-POL-13).
    fn destination(&self, args: &Value) -> Option<String> {
        self.terminals.check(args).ok().map(|s| command_line(&s))
    }

    fn call<'a>(&'a self, args: &'a Value) -> BoxFuture<'a, Result<String, ToolError>> {
        Box::pin(async move {
            let start = self.terminals.check(args).map_err(ToolError::Failed)?;
            self.terminals.start(start).map_err(ToolError::Failed)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(program: &str, args: &[&str], env: &[(&str, &str)]) -> Start {
        Start {
            program: program.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            env: env
                .iter()
                .map(|(n, v)| ((*n).to_owned(), (*v).to_owned()))
                .collect(),
            cwd: PathBuf::from("/"),
            limit: OUTPUT_KEPT,
        }
    }

    #[test]
    fn a_shell_script_is_shown_as_the_script() {
        assert_eq!(
            command_line(&start("/bin/sh", &["-c", "npm test"], &[])),
            "npm test"
        );
        assert_eq!(
            command_line(&start("bash", &["-c", "ls -la"], &[])),
            "ls -la"
        );
    }

    #[test]
    fn other_commands_are_quoted_like_a_shell() {
        assert_eq!(
            command_line(&start("npm", &["run", "a b", "it's"], &[])),
            r"npm run 'a b' 'it'\''s'"
        );
        assert_eq!(
            command_line(&start("/bin/sh", &["-c", "x", "extra"], &[])),
            "/bin/sh -c x extra"
        );
    }

    #[test]
    fn variables_come_first() {
        assert_eq!(
            command_line(&start("/bin/sh", &["-c", "env"], &[("A", "1 2")])),
            "A='1 2' env"
        );
    }
}
