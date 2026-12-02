//! Real exchanges, recorded on the owner's Mac by `examples/record.rs` (M5 exit: the clients
//! checked against what each provider really sends; EV-PROV). Each provider's
//! `tests/cassettes/<provider>/recorded/` may hold:
//!
//! - `text-<model>.json`: a short answer. Its decoder streams text, reports usage and completes.
//! - `tool-call-<model>.json`: a turn offered one tool. Its tool decoder finds the call, by its
//!   wire name, with the arguments the prompt asked for.
//! - `unauthorized.json`: a made-up key, refused with 401 or 403.
//!
//! A provider with nothing recorded yet is skipped, and says so: recording needs a real key.

use corral_adapters::agent::ToolProtocol;
use corral_adapters::cassette::Cassette;
use corral_adapters::messages::MessagesConfig;
use corral_adapters::responses::ResponsesConfig;
use corral_adapters::sse::SseParser;
use corral_adapters::stream::StreamDecoder;
use corral_core::event::EventBody;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The recordings of one provider, by file name.
fn recordings(provider: &str) -> Vec<(String, Cassette)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/cassettes")
        .join(provider)
        .join("recorded");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("{provider}: nothing recorded yet ({})", dir.display());
        return Vec::new();
    };
    let mut found: Vec<(String, Cassette)> = entries
        .map(|entry| entry.expect("dir entry").path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("json"))
        .map(|path: PathBuf| {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_owned();
            let cassette = Cassette::load(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, cassette)
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// What `decoder` makes of the cassette's first response.
fn decode(cassette: &Cassette, decoder: &mut impl StreamDecoder) -> Vec<EventBody> {
    let response = cassette.responses.first().expect("a response");
    let mut parser = SseParser::default();
    let mut out = Vec::new();
    for event in parser
        .push(&response.body_bytes())
        .expect("a readable stream")
    {
        out.extend(decoder.on_event(&event));
    }
    out
}

fn check<P: ToolProtocol>(provider: &str, config: &P) {
    for (name, cassette) in recordings(provider) {
        let status = cassette.responses.first().expect("a response").status;
        if name.starts_with("unauthorized") {
            assert!(matches!(status, 401 | 403), "{provider}/{name}: {status}");
        } else if name.starts_with("text-") {
            assert_eq!(status, 200, "{provider}/{name}");
            let kinds: Vec<&str> = decode(&cassette, &mut config.decoder())
                .iter()
                .map(|b| b.kind().as_str())
                .collect();
            assert!(
                kinds.contains(&"model.delta"),
                "{provider}/{name}: {kinds:?}"
            );
            assert!(
                kinds.contains(&"usage.reported"),
                "{provider}/{name}: {kinds:?}"
            );
            assert_eq!(
                kinds.last(),
                Some(&"run.completed"),
                "{provider}/{name}: {kinds:?}"
            );
        } else if name.starts_with("tool-call-") {
            assert_eq!(status, 200, "{provider}/{name}");
            let mut decoder = config.tool_decoder();
            let events = decode(&cassette, &mut decoder);
            assert!(
                !events.iter().any(|b| matches!(b, EventBody::RunFailed(_))),
                "{provider}/{name}: {events:?}"
            );
            let (_, calls) = P::take_turn(&mut decoder);
            let call = calls
                .iter()
                .find(|c| c.name == "fs_read")
                .unwrap_or_else(|| panic!("{provider}/{name}: no fs_read call in {calls:?}"));
            let args: Value = serde_json::from_str(&call.arguments).expect("JSON arguments");
            assert_eq!(args["path"], "notes.md", "{provider}/{name}");
        } else {
            panic!("{provider}/{name}: a recording this test doesn't know");
        }
    }
}

#[test]
fn recorded_xai_exchanges_decode() {
    check("xai", &ResponsesConfig::xai("recorded"));
}

#[test]
fn recorded_anthropic_exchanges_decode() {
    check("anthropic", &MessagesConfig::anthropic("recorded"));
}

#[test]
fn recorded_meta_exchanges_decode() {
    check("meta", &ResponsesConfig::meta("recorded"));
}

#[test]
fn recorded_openai_exchanges_decode() {
    check("openai", &ResponsesConfig::openai("recorded"));
}
