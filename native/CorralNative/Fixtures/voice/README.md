# Voice command phrases

`command-phrases.txt` is the command phrase set for M6's exit check: word error rate ≤ 5%
(ADR-018, docs/03 M6). One phrase per line, each a command the core hears as one
(`crates/corral-core/tests/voice_phrases.rs`, with the agents Grok, Claude, GPT and Claude Code).

The voice eval (`Support/voice-eval.sh`, the `CorralVoiceEval` executable) speaks each phrase
with macOS's `say`, transcribes it with Apple's on-device engine, the one push-to-talk uses, and
scores the words against the phrase. Run it on a real Mac: the engine reports itself unsupported
on a virtual machine, GitHub's hosted macOS runners included. A synthetic voice is a stand-in for
people: it shows whether the engine hears Corral's command words and agent names, not how it
copes with accents or a noisy room.

`heard-2026-11-30.tsv` is what the engine heard for each phrase on a real Mac (one
`phrase<TAB>heard` line each), kept so the core is tested against real transcripts: capitals,
full stops, a comma after the verb, "grock" for Grok, "claw code" for Claude Code.
