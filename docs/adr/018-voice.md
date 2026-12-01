# ADR-018: Voice runs on Apple's on-device speech engine

Status: **Proposed** 2026-11-29 (owner's choice); accepted when the owner merges it. Replaces
the build plan's "reuse Handy's approach" for M6.

## Context
Push-to-talk needs on-device speech to text: audio must never leave the Mac (product brief,
system design §10). The plan was Handy's approach: Whisper-family or Parakeet models run from
Rust, with voice activity detection and a download manager for a few hundred megabytes of
models. Since then Corral has settled on macOS 26 only (ADR-011), and macOS 26 ships its own
on-device engine, `SpeechAnalyzer` with the `SpeechTranscriber` module, which in published
tests matches or beats Whisper Small in English and runs much faster.

## Decision
- **Engine.** Push-to-talk uses `SpeechAnalyzer` and `SpeechTranscriber` in the Swift layer
  (CorralNative). The system manages the model; Corral ships and downloads none, and runs no
  speech model in Rust. Audio stays in memory on the Mac and is never written or sent.
- **Only text crosses.** The Swift layer captures the microphone while the talk shortcut (⌃⌥V
  by default, a Carbon hot key like the summon shortcut, so no Accessibility permission) or the
  prompt bar's mic button is held, and
  hands the core the final transcript, as untrusted text (deduped, bounded). It shows the
  microphone indicator whenever audio is captured (TP-VOICE-03).
- **The core decides.** `corral_core::voice::hear` turns the transcript into a command (stop,
  pause, a task, approve, deny) or dictation for the prompt bar, unsent (TP-VOICE-01, 02). A
  name the corral doesn't know makes it dictation, so a misheard name never acts. A spoken
  approve reaches the policy as the voice gesture, which can't approve a high or critical action
  (TP-POL-09, TP-VOICE-04, ADR-008, T5).
- **No `corral-voice` crate.** The grammar is a core module; the engine lives in Swift.

## Amendment 2026-11-30: `DictationTranscriber`, told what to expect
The first voice eval on a real Mac failed: `SpeechTranscriber` scored 15.3% word error rate on
the command phrase set, against a limit of 5%. 14 of its 20 errors were agent names ("Grok"
heard as "grock", "Claude" as "claw", "clot" or "clog"). `SpeechTranscriber` can't be told what
words to expect; `DictationTranscriber`, the other transcriber `SpeechAnalyzer` offers, can,
through the analyzer's contextual strings (Apple's developer forums, threads 801877 and 811083).
So push-to-talk uses `DictationTranscriber` with the `shortDictation` preset and gives it Corral's
command words and the corral's agent names (`CorralSpeechVocabulary`, TP-VOICE-07), names from
the roster cleaned and bounded like any text crossing into Swift. Everything else above stands:
on-device, nothing shipped or downloaded by Corral, only text crosses, the core decides. The
voice eval scores both transcribers so the choice stays measured.

## Amendment 2026-11-30 (later): back to `SpeechTranscriber`
The next eval run heard nothing at all with `DictationTranscriber` (100% word error rate; every
phrase empty), while `SpeechTranscriber` scored 15.3% again. Push-to-talk is back on
`SpeechTranscriber`. The vocabulary plumbing stays (the engine ignores it), and the eval keeps
trying `DictationTranscriber`, now with the audio converted to the format the analyzer asks for,
for comparison. M6's exit is still open.

## Amendment 2026-11-30 (owner's choice): sound-alike names
With converted audio, `DictationTranscriber` still heard nothing, so it's out. Instead the core
places misheard names: in stop, pause, deny and a task, a word that sounds like exactly one
agent's name names that agent (TP-VOICE-08). This replaces "a misheard name never acts" for
those verbs. Approve still needs the name itself: deny only ever stops an action, approve lets
one go ahead. A word that sounds like two agents, or like none closely enough, still makes the
phrase dictation, and the bar's line always says who was stopped, paused, denied or sent to. The
voice eval scores the words as the core took them (`voice::understood`). Replayed through the
core, the last run scores 5.3%, just over the limit; the owner chose to leave M6's exit open
rather than change the scoring or let approve take sound-alikes.

## Consequences
- Nothing to download or update for speech; the language a user can speak is the system's.
- Speech recognition is Apple's: Corral can't tune the model, and only the command phrase set's
  word error rate (≤ 5%, M6's exit) shows how well it hears Corral's commands.
- The microphone permission prompt is the system's, shown the first time push-to-talk is used
  (TP-VOICE-05, M6 item 4). When it's denied, the bar links to the Microphone pane.

## Rejected
- **Whisper or Parakeet from Rust (Handy's way).** More control over the model, but a download
  manager, model files and a Rust speech pipeline for no gain on macOS 26.
- **Cloud speech to text.** Audio would leave the Mac.

## Sources
- Apple Developer Forums, "Improving Speech Analyzer Transcription for technical terms": https://developer.apple.com/forums/thread/801877
- Apple Developer Forums, "SpeechAnalyzer > AnalysisContext lack of documentation": https://developer.apple.com/forums/thread/811083
- MacRumors on MacStories' speed test (2025-06-18): https://macrumors.com/2025/06/18/apple-transcription-api-faster-than-whisper
- Inscribe's benchmark against Whisper, as reported by Gigazine (2026-07-14): https://www.gigazine.net/gsc_news/en/20260714-apple-speech-analyzer-benchmark/
