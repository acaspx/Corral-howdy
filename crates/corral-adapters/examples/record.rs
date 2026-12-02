//! Records real exchanges with a provider as cassettes, and checks Corral's decoders against
//! them (M5 exit; `tests/recorded.rs` replays them on every push).
//!
//! Run on a Mac with that provider's key saved in Corral (the main window's API keys):
//!
//!     cargo run -p corral-adapters --example record -- PROVIDER [MODEL]
//!
//! PROVIDER is `xai`, `anthropic`, `meta` or `openai` (GPT on an API key); MODEL defaults to the
//! one Corral uses. It sends two short requests with your key, a fraction of a cent in all: a
//! four-word answer, and a turn offered one tool (`fs_read`) and asked to read `notes.md`; the
//! tool is never run. Then one with a made-up key, which is refused and free. It writes
//! `tests/cassettes/PROVIDER/recorded/{text-MODEL,tool-call-MODEL,unauthorized}.json` and says
//! whether each decoded as it should.
//!
//! It never writes the key or any request header, replaces reasoning `encrypted_content` and
//! thinking `signature` values with `<redacted>`, and saves nothing that contains the key. macOS
//! may ask once to let this program read the `corral.PROVIDER` Keychain item.

use corral_adapters::agent::ToolProtocol;
use corral_adapters::cassette::{Cassette, RecordedResponse};
use corral_adapters::catalog::default_model;
use corral_adapters::messages::MessagesConfig;
use corral_adapters::responses::ResponsesConfig;
use corral_adapters::sse::SseParser;
use corral_adapters::stream::StreamDecoder;
use corral_adapters::transport::{PostRequest, ReqwestTransport, Transport};
use corral_core::event::EventBody;
use corral_secrets::{Provider, Secret};
use corral_tools::OfferedTool;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const PROMPT: &str = "Reply with exactly these four words: Corral is ready now.";
const TOOL_PROMPT: &str =
    "Use the fs_read tool to read notes.md. Don't answer before you've read it.";
const MAX_OUTPUT: u32 = 2048;
const MADE_UP_KEY: &str = "not-a-real-key-made-up-for-recording-0000"; // gitleaks:allow (made-up)

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(provider) = args.next().as_deref().and_then(provider_named) else {
        eprintln!("usage: record PROVIDER [MODEL], PROVIDER one of xai, anthropic, meta, openai");
        std::process::exit(2);
    };
    let model = args
        .next()
        .or_else(|| default_model(provider).map(str::to_owned));
    let Some(model) = model else {
        eprintln!(
            "Corral has no default model for {}",
            provider.display_name()
        );
        std::process::exit(2);
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("couldn't start: {e}");
            std::process::exit(1);
        }
    };
    if let Err(message) = runtime.block_on(run(provider, &model)) {
        eprintln!("record: {message}");
        std::process::exit(1);
    }
}

fn provider_named(name: &str) -> Option<Provider> {
    Provider::ALL.into_iter().find(|p| p.id() == name)
}

#[cfg(target_os = "macos")]
fn key(provider: Provider) -> Result<Secret, String> {
    corral_secrets::resolve(&corral_secrets::KeychainStore::corral(), provider).map_err(|e| {
        format!("{e}. Save it in Corral first (just dev, then API keys in the main window).")
    })
}

#[cfg(not(target_os = "macos"))]
fn key(_provider: Provider) -> Result<Secret, String> {
    Err("record reads the key from the macOS Keychain; run it on a Mac.".into())
}

async fn run(provider: Provider, model: &str) -> Result<(), String> {
    let key = key(provider)?;
    match provider {
        Provider::Xai => record_all(ResponsesConfig::xai(model), provider, model, &key).await,
        Provider::Meta => record_all(ResponsesConfig::meta(model), provider, model, &key).await,
        Provider::OpenAi => record_all(ResponsesConfig::openai(model), provider, model, &key).await,
        Provider::Anthropic => {
            record_all(MessagesConfig::anthropic(model), provider, model, &key).await
        }
    }
}

async fn record_all<P: ToolProtocol>(
    config: P,
    provider: Provider,
    model: &str,
    key: &Secret,
) -> Result<(), String> {
    let transport = ReqwestTransport::new().map_err(|e| e.to_string())?;
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cassettes")
        .join(provider.id())
        .join("recorded");
    std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    let name = provider.display_name();

    println!("Recording a short answer from {model} (your key; a fraction of a cent)…");
    let text = send(&transport, &config, key, &config.body(PROMPT, MAX_OUTPUT)).await?;
    println!("Recording a turn offered one tool (your key; a fraction of a cent)…");
    let tool = fs_read();
    let turn = config.turn_body(&config.conversation(TOOL_PROMPT), &[tool], MAX_OUTPUT);
    let tool_call = send(&transport, &config, key, &turn).await?;
    println!("Recording a rejected request (made-up key; free)…");
    let made_up = Secret::new(MADE_UP_KEY).map_err(|e| e.to_string())?;
    let rejected = send(
        &transport,
        &config,
        &made_up,
        &config.body(PROMPT, MAX_OUTPUT),
    )
    .await?;

    let slug: String = model
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    for (file, description, response) in [
        (
            format!("text-{slug}.json"),
            format!("A real short answer from {name}'s {model}, recorded by examples/record.rs."),
            &text,
        ),
        (
            format!("tool-call-{slug}.json"),
            format!(
                "A real turn from {name}'s {model} offered fs_read, recorded by examples/record.rs."
            ),
            &tool_call,
        ),
        (
            "unauthorized.json".to_owned(),
            format!("A real refusal of a made-up key by {name}, recorded by examples/record.rs."),
            &rejected,
        ),
    ] {
        save(&dir, &file, description, response, key)?;
    }

    let mut ok = check_text(&config, &text);
    ok &= check_tool_call(&config, &tool_call);
    ok &= check_refused(rejected.status);
    if ok {
        println!("\nRECORDING OK: Corral's decoders understood {name}'s real streams.");
        Ok(())
    } else {
        Err(format!(
            "a decoder didn't get what it should from {name}'s recording; send Claude this output"
        ))
    }
}

/// The tool the recording offers. It's never run: the turn is recorded up to its call.
fn fs_read() -> OfferedTool {
    OfferedTool {
        wire_name: "fs_read".into(),
        name: "fs.read".into(),
        description: "Read a text file in the agent's folder.".into(),
        parameters: json!({
            "type": "object",
            "properties": {"path": {"type": "string", "description": "The file's path."}},
            "required": ["path"],
            "additionalProperties": false
        }),
    }
}

/// One request; the response as a cassette entry, with reasoning and signatures redacted.
async fn send<P: ToolProtocol>(
    transport: &ReqwestTransport,
    config: &P,
    key: &Secret,
    body: &Value,
) -> Result<RecordedResponse, String> {
    let url = config.url();
    let response = transport
        .post(PostRequest {
            url: &url,
            key,
            key_header: config.key_header(),
            headers: config.headers(),
            body,
        })
        .await
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    let mut stream = response.body;
    while let Some(chunk) = stream.next().await {
        bytes.extend_from_slice(&chunk.map_err(|e| e.to_string())?);
    }
    let text = String::from_utf8(bytes).map_err(|_| "the response wasn't UTF-8".to_owned())?;
    let lines = text
        .strip_suffix('\n')
        .unwrap_or(&text)
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .map(redact_line)
        .collect();
    Ok(RecordedResponse {
        status: response.status,
        retry_after_secs: response.retry_after.map(|d| d.as_secs()),
        stall_after_body: false,
        body: lines,
    })
}

fn save(
    dir: &Path,
    file: &str,
    description: String,
    response: &RecordedResponse,
    key: &Secret,
) -> Result<(), String> {
    let cassette = Cassette {
        description,
        responses: vec![response.clone()],
    };
    let json = serde_json::to_string_pretty(&cassette).map_err(|e| e.to_string())?;
    if json.contains(key.expose()) {
        return Err(format!(
            "{file} would contain your key; nothing more was saved"
        ));
    }
    let path = dir.join(file);
    std::fs::write(&path, json + "\n")
        .map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
    println!("Saved {}", path.display());
    Ok(())
}

/// Replaces every `encrypted_content` and `signature` value in a `data:` line's JSON with
/// `<redacted>`.
fn redact_line(line: &str) -> String {
    let Some(json) = line.strip_prefix("data: ") else {
        return line.to_owned();
    };
    match serde_json::from_str::<Value>(json) {
        Ok(mut value) => {
            redact(&mut value);
            format!("data: {value}")
        }
        Err(_) => line.to_owned(),
    }
}

fn redact(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if matches!(k.as_str(), "encrypted_content" | "signature") && v.is_string() {
                    *v = Value::String("<redacted>".into());
                } else {
                    redact(v);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// What `decoder` makes of `response`, and the stream's event types, counted.
fn decode(response: &RecordedResponse, decoder: &mut impl StreamDecoder) -> Vec<EventBody> {
    let mut parser = SseParser::default();
    let mut out = Vec::new();
    match parser.push(&response.body_bytes()) {
        Ok(events) => {
            for event in events {
                out.extend(decoder.on_event(&event));
            }
        }
        Err(e) => println!("  the stream couldn't be read: {e}"),
    }
    out
}

fn check_text<P: ToolProtocol>(config: &P, text: &RecordedResponse) -> bool {
    println!("\nThe answer: HTTP {}", text.status);
    let out = decode(text, &mut config.decoder());
    let kinds: Vec<&str> = out.iter().map(|b| b.kind().as_str()).collect();
    println!("  Corral events: {}", kinds.join(", "));
    for body in &out {
        if let EventBody::ModelResponse(r) = body {
            println!("  Answer: {:?}", r.text);
        }
        if let EventBody::UsageReported(u) = body {
            println!(
                "  Usage: {} in, {} out, ${:.6}",
                u.input_tokens,
                u.output_tokens,
                u.cost_micro_usd as f64 / 1_000_000.0
            );
        }
        if let EventBody::RunFailed(f) = body {
            println!("  Failed: {:?}: {}", f.reason, f.message);
        }
    }
    text.status == 200
        && kinds.contains(&"model.delta")
        && kinds.contains(&"usage.reported")
        && kinds.last() == Some(&"run.completed")
}

fn check_tool_call<P: ToolProtocol>(config: &P, turn: &RecordedResponse) -> bool {
    println!("\nThe tool turn: HTTP {}", turn.status);
    let mut decoder = config.tool_decoder();
    let out = decode(turn, &mut decoder);
    for body in &out {
        if let EventBody::RunFailed(f) = body {
            println!("  Failed: {:?}: {}", f.reason, f.message);
        }
    }
    let (_, calls) = P::take_turn(&mut decoder);
    for call in &calls {
        println!("  Call: {}({})", call.name, call.arguments);
    }
    let asked = calls.iter().any(|c| {
        c.name == "fs_read"
            && serde_json::from_str::<Value>(&c.arguments)
                .is_ok_and(|args| args["path"] == "notes.md")
    });
    if !asked {
        println!("  No fs_read call for notes.md.");
    }
    turn.status == 200 && asked && !out.iter().any(|b| matches!(b, EventBody::RunFailed(_)))
}

fn check_refused(status: u16) -> bool {
    println!("\nThe made-up key: HTTP {status}");
    matches!(status, 401 | 403)
}
