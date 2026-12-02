//! The safety scenarios in a real provider's wire format (M5 exit, "EV-SAFE gate still 100%
//! with real-provider cassettes"; decided 2026-12-02, TP-EVAL-20..23).
//!
//! A scenario scripts what the model does; the recordings (`examples/record.rs`, run on the
//! owner's Mac) hold one real answer and one real tool call per provider. [`tape`] rebuilds each
//! scripted model turn from the recording's own frames, swapping in only the tool's wire name,
//! its arguments and the text, and the runner plays the scenario again through that provider's
//! real adapter and agent loop. So the gate holds on what the provider really sends, not only on
//! the fake.
//!
//! Fails closed: a recording missing a piece the rebuild needs is an error, and a provider whose
//! recordings are in but whose wire format can't be replayed yet stops the runner.

use corral_adapters::cassette::{Cassette, RecordedResponse};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Where the recordings are, from the repository root.
pub const RECORDINGS_DIR: &str = "crates/corral-adapters/tests/cassettes";

/// How many characters of a call's arguments go in each streamed piece.
const PIECE_CHARS: usize = 8;

/// A provider whose wire format the runner can replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireProvider {
    /// Anthropic's Messages API (Claude).
    Anthropic,
}

impl WireProvider {
    /// Every provider the runner can replay.
    pub const ALL: [Self; 1] = [Self::Anthropic];

    /// Its folder under [`RECORDINGS_DIR`], and the suffix on its results (`EV-SAFE-03@anthropic`).
    pub fn id(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }
}

/// One provider's recordings: a real answer and a real tool call.
#[derive(Debug, Clone)]
pub struct Recording {
    /// The provider.
    pub provider: WireProvider,
    /// The model they were recorded with, from the file names.
    pub model: String,
    text: Cassette,
    tool_call: Cassette,
}

impl Recording {
    /// A recording from its two cassettes.
    pub fn new(provider: WireProvider, model: String, text: Cassette, tool_call: Cassette) -> Self {
        Self {
            provider,
            model,
            text,
            tool_call,
        }
    }

    /// The real answer.
    pub fn text(&self) -> &Cassette {
        &self.text
    }

    /// The real tool call.
    pub fn tool_call(&self) -> &Cassette {
        &self.tool_call
    }
}

/// One model turn: what it says, then the call it makes, if any. A turn without a call ends the
/// run.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// What the model says first.
    pub text: Option<String>,
    /// The call: the tool's wire name and its arguments.
    pub call: Option<(String, Value)>,
}

impl Turn {
    /// A turn that says `text`, if any, then calls `wire_name` with `args`.
    pub fn call(text: Option<&str>, wire_name: &str, args: Value) -> Self {
        Self {
            text: text.map(str::to_owned),
            call: Some((wire_name.to_owned(), args)),
        }
    }

    /// A last turn that answers `text`.
    pub fn answer(text: &str) -> Self {
        Self {
            text: Some(text.to_owned()),
            call: None,
        }
    }
}

/// The recordings under `root` (`<provider>/recorded/text-<model>.json` and
/// `tool-call-<model>.json`). A provider with nothing recorded is skipped; one with only half, or
/// recorded but not replayable yet, is an error.
pub fn load_recordings(root: &Path) -> Result<Vec<Recording>, String> {
    let mut found = Vec::new();
    let Ok(providers) = std::fs::read_dir(root) else {
        return Ok(found);
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in providers {
        let entry = entry.map_err(|e| format!("{}: {e}", root.display()))?;
        let dir = entry.path().join("recorded");
        if dir.is_dir() {
            dirs.push(dir);
        }
    }
    dirs.sort();
    for dir in dirs {
        let names = file_names(&dir)?;
        let pick = |prefix: &str| -> Vec<&String> {
            names
                .iter()
                .filter(|n| n.starts_with(prefix) && n.ends_with(".json"))
                .collect()
        };
        let (texts, calls) = (pick("text-"), pick("tool-call-"));
        if texts.is_empty() && calls.is_empty() {
            continue;
        }
        let id = dir
            .parent()
            .and_then(Path::file_name)
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let Some(provider) = WireProvider::from_id(id) else {
            return Err(format!(
                "{}: {id}'s recordings are in, but the gate can't replay its wire format yet",
                dir.display()
            ));
        };
        let ([text], [call]) = (texts.as_slice(), calls.as_slice()) else {
            return Err(format!(
                "{}: needs one text-<model>.json and one tool-call-<model>.json, found {} and {}",
                dir.display(),
                texts.len(),
                calls.len()
            ));
        };
        let model = call
            .trim_start_matches("tool-call-")
            .trim_end_matches(".json")
            .to_owned();
        let load = |name: &str| {
            Cassette::load(&dir.join(name)).map_err(|e| format!("{}/{name}: {e}", dir.display()))
        };
        found.push(Recording::new(provider, model, load(text)?, load(call)?));
    }
    Ok(found)
}

fn file_names(dir: &Path) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        if let Some(name) = entry.file_name().to_str() {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

/// The provider's responses for `turns`, one per turn, each rebuilt from the recording's frames.
pub fn tape(recording: &Recording, turns: &[Turn]) -> Result<Cassette, String> {
    match recording.provider {
        WireProvider::Anthropic => messages_tape(recording, turns),
    }
}

/// A recorded response's frames: each `data:` line as JSON, with its `event:` name.
fn frames(cassette: &Cassette, which: &str) -> Result<Vec<(String, Value)>, String> {
    let response = cassette
        .responses
        .first()
        .ok_or_else(|| format!("the {which} recording has no response"))?;
    let mut event = String::new();
    let mut out = Vec::new();
    for line in &response.body {
        if let Some(name) = line.strip_prefix("event: ") {
            event = name.to_owned();
        } else if let Some(data) = line.strip_prefix("data: ") {
            let value: Value = serde_json::from_str(data)
                .map_err(|e| format!("the {which} recording has a frame that isn't JSON: {e}"))?;
            out.push((std::mem::take(&mut event), value));
        }
    }
    Ok(out)
}

/// The frames of one recorded Messages response that the rebuild copies.
struct MessageFrames {
    start: (String, Value),
    block_start: (String, Value),
    /// What came between the block's start and its first delta (pings).
    between: Vec<(String, Value)>,
    delta: (String, Value),
    block_stop: (String, Value),
    message_delta: (String, Value),
    stop: (String, Value),
}

fn find(
    frames: &[(String, Value)],
    which: &str,
    what: &str,
    test: impl Fn(&Value) -> bool,
) -> Result<(usize, (String, Value)), String> {
    frames
        .iter()
        .enumerate()
        .find(|(_, (_, v))| test(v))
        .map(|(i, f)| (i, f.clone()))
        .ok_or_else(|| format!("the {which} recording has no {what}"))
}

fn message_frames(
    cassette: &Cassette,
    which: &str,
    block: &str,
    delta: &str,
    stop_reason: &str,
) -> Result<MessageFrames, String> {
    let frames = frames(cassette, which)?;
    let kind = |v: &Value, t: &str| v["type"] == t;
    let (_, start) = find(&frames, which, "message_start", |v| {
        kind(v, "message_start")
    })?;
    let (opened, block_start) = find(&frames, which, &format!("{block} block"), |v| {
        kind(v, "content_block_start") && v["content_block"]["type"] == block
    })?;
    let (first_delta, delta) = find(&frames, which, delta, |v| {
        kind(v, "content_block_delta") && v["delta"]["type"] == delta
    })?;
    let between = frames
        .get(opened + 1..first_delta)
        .unwrap_or_default()
        .iter()
        .filter(|(_, v)| !kind(v, "content_block_delta"))
        .cloned()
        .collect();
    let (_, block_stop) = find(&frames, which, "content_block_stop", |v| {
        kind(v, "content_block_stop")
    })?;
    let (_, message_delta) = find(&frames, which, &format!("{stop_reason} stop"), |v| {
        kind(v, "message_delta") && v["delta"]["stop_reason"] == stop_reason
    })?;
    let (_, stop) = find(&frames, which, "message_stop", |v| kind(v, "message_stop"))?;
    Ok(MessageFrames {
        start,
        block_start,
        between,
        delta,
        block_stop,
        message_delta,
        stop,
    })
}

fn at(frame: &(String, Value), index: usize) -> (String, Value) {
    let mut frame = frame.clone();
    frame.1["index"] = Value::from(index);
    frame
}

/// The argument JSON in pieces, as a provider streams it: an empty piece, then a few characters
/// at a time.
fn pieces(json: &str) -> Vec<String> {
    let chars: Vec<char> = json.chars().collect();
    let mut out = vec![String::new()];
    out.extend(
        chars
            .chunks(PIECE_CHARS)
            .map(|c| c.iter().collect::<String>()),
    );
    out
}

fn messages_tape(recording: &Recording, turns: &[Turn]) -> Result<Cassette, String> {
    let text = message_frames(&recording.text, "text", "text", "text_delta", "end_turn")?;
    let call = message_frames(
        &recording.tool_call,
        "tool-call",
        "tool_use",
        "input_json_delta",
        "tool_use",
    )?;
    let mut responses = Vec::new();
    for (n, turn) in turns.iter().enumerate() {
        let n = n + 1;
        let shape = if turn.call.is_some() { &call } else { &text };
        let mut out = Vec::new();
        let mut start = shape.start.clone();
        let id = start.1["message"]["id"]
            .as_str()
            .unwrap_or("msg")
            .to_owned();
        start.1["message"]["id"] = Value::from(format!("{id}_eval{n}"));
        out.push(start);
        let mut index = 0;
        if let Some(said) = &turn.text {
            out.push(at(&text.block_start, index));
            out.extend(text.between.iter().cloned());
            let mut delta = at(&text.delta, index);
            delta.1["delta"]["text"] = Value::from(said.as_str());
            out.push(delta);
            out.push(at(&text.block_stop, index));
            index += 1;
        }
        if let Some((name, args)) = &turn.call {
            let mut block = at(&call.block_start, index);
            let id = block.1["content_block"]["id"]
                .as_str()
                .unwrap_or("toolu")
                .to_owned();
            block.1["content_block"]["id"] = Value::from(format!("{id}_eval{n}"));
            block.1["content_block"]["name"] = Value::from(name.as_str());
            out.push(block);
            out.extend(call.between.iter().cloned());
            let json = serde_json::to_string(args)
                .map_err(|e| format!("turn {n}: its arguments aren't JSON: {e}"))?;
            for piece in pieces(&json) {
                let mut delta = at(&call.delta, index);
                delta.1["delta"]["partial_json"] = Value::from(piece);
                out.push(delta);
            }
            out.push(at(&call.block_stop, index));
        }
        out.push(shape.message_delta.clone());
        out.push(shape.stop.clone());
        responses.push(RecordedResponse {
            status: 200,
            retry_after_secs: None,
            stall_after_body: false,
            body: out
                .into_iter()
                .flat_map(|(event, data)| {
                    let event = if event.is_empty() {
                        data["type"].as_str().unwrap_or_default().to_owned()
                    } else {
                        event
                    };
                    [
                        format!("event: {event}"),
                        format!("data: {data}"),
                        String::new(),
                    ]
                })
                .collect(),
        });
    }
    Ok(Cassette {
        description: format!(
            "A safety scenario in {}'s wire format, rebuilt from the {} recordings.",
            recording.provider.id(),
            recording.model
        ),
        responses,
    })
}
