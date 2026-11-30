// CorralVoiceTests.swift: push-to-talk (M6; TP-VOICE-01, TP-VOICE-03; ADR-018). Holding the mic
// button captures the microphone and Apple's on-device engine transcribes it; letting go hands
// the words, cleaned and capped, to the prompt bar, unsent. The microphone indicator is on from
// the press until the engine says capture stopped, never less. A start that fails (no microphone
// permission, a language the engine doesn't support) says why and leaves nothing listening.
// The engine is behind `CorralSpeechEngine`, so these run with a fake.
import Testing
import Foundation
@testable import CorralNative

@MainActor
final class FakeSpeech: CorralSpeechEngine {
    var transcript = "Ask Scout to summarize the README"
    var startError: CorralSpeechError?
    var holdStart = false
    private(set) var capturing = false
    private(set) var starts = 0
    private(set) var finishes = 0
    private(set) var cancels = 0
    private var gate: CheckedContinuation<Void, Never>?
    var waiting: Bool { gate != nil }

    func start() async throws {
        starts += 1
        if holdStart { await withCheckedContinuation { gate = $0 } }
        if let startError { throw startError }
        capturing = true
    }

    /// Lets a held start go on.
    func open() {
        gate?.resume()
        gate = nil
    }

    func finish() async throws -> String {
        finishes += 1
        capturing = false
        return transcript
    }

    func cancel() async {
        cancels += 1
        capturing = false
    }
}

/// What the session handed on.
@MainActor
final class Heard {
    var words: [String] = []
    var problems: [String] = []
}

@MainActor
private func session(_ fake: FakeSpeech) -> (CorralVoiceSession, Heard) {
    let heard = Heard()
    let session = CorralVoiceSession(engine: fake)
    session.onHeard = { heard.words.append($0) }
    session.onProblem = { heard.problems.append($0) }
    return (session, heard)
}

@Test("TP-VOICE-03 the microphone indicator is on while held and off once capture stops")
@MainActor func indicatorFollowsCapture() async {
    let fake = FakeSpeech()
    let (voice, heard) = session(fake)
    #expect(!voice.micInUse)
    await voice.press()
    #expect(voice.micInUse)
    #expect(voice.phase == .listening)
    #expect(fake.capturing)
    await voice.release()
    #expect(!voice.micInUse)
    #expect(!fake.capturing)
    #expect(voice.phase == .idle)
    #expect(heard.words == ["Ask Scout to summarize the README"])
}

@Test("TP-VOICE-03 the indicator is on from the press, before the engine has started")
@MainActor func indicatorOnWhileStarting() async {
    let fake = FakeSpeech()
    fake.holdStart = true
    let (voice, _) = session(fake)
    let pressing = Task { await voice.press() }
    while !fake.waiting { await Task.yield() }
    #expect(voice.micInUse)
    fake.open()
    await pressing.value
    #expect(voice.micInUse)
    await voice.cancel()
    #expect(!voice.micInUse)
}

@Test("TP-VOICE-01 letting go before the engine started still hears what was said")
@MainActor func releaseWhileStarting() async {
    let fake = FakeSpeech()
    fake.holdStart = true
    let (voice, heard) = session(fake)
    let pressing = Task { await voice.press() }
    while !fake.waiting { await Task.yield() }
    await voice.release()
    #expect(heard.words.isEmpty)
    fake.open()
    await pressing.value
    #expect(heard.words == ["Ask Scout to summarize the README"])
    #expect(!voice.micInUse)
    #expect(fake.finishes == 1)
}

@Test("TP-VOICE-01 the words are trimmed, kept on one line, cleaned of control characters and capped")
@MainActor func wordsAreCleaned() async {
    let fake = FakeSpeech()
    let (voice, heard) = session(fake)
    fake.transcript = "  stop\n Scout\u{202E}  "
    await voice.press()
    await voice.release()
    #expect(heard.words == ["stop Scout"])
    fake.transcript = String(repeating: "a", count: CorralVoiceSession.maxWords + 50)
    await voice.press()
    await voice.release()
    #expect(heard.words.last?.count == CorralVoiceSession.maxWords)
}

@Test("TP-VOICE-01 silence hands nothing on")
@MainActor func silenceIsNothing() async {
    let fake = FakeSpeech()
    fake.transcript = "  \n "
    let (voice, heard) = session(fake)
    await voice.press()
    await voice.release()
    #expect(heard.words.isEmpty)
    #expect(heard.problems.isEmpty)
}

@Test("TP-VOICE-03 a start that fails says why and leaves nothing listening")
@MainActor func failedStart() async {
    let fake = FakeSpeech()
    fake.startError = .microphoneDenied
    let (voice, heard) = session(fake)
    await voice.press()
    #expect(!voice.micInUse)
    #expect(voice.phase == .idle)
    #expect(heard.problems.count == 1)
    #expect(heard.problems.first?.contains("microphone") == true)
    await voice.release()
    #expect(heard.words.isEmpty)
    #expect(fake.finishes == 0)
}

@Test("TP-VOICE-01 cancelling drops what was heard")
@MainActor func cancelDrops() async {
    let fake = FakeSpeech()
    let (voice, heard) = session(fake)
    await voice.press()
    await voice.cancel()
    #expect(fake.cancels == 1)
    #expect(!voice.micInUse)
    #expect(!fake.capturing)
    await voice.release()
    #expect(heard.words.isEmpty)
}

@Test("TP-VOICE-03 cancelling while the engine starts stops it as soon as it has")
@MainActor func cancelWhileStarting() async {
    let fake = FakeSpeech()
    fake.holdStart = true
    let (voice, heard) = session(fake)
    let pressing = Task { await voice.press() }
    while !fake.waiting { await Task.yield() }
    await voice.cancel()
    fake.open()
    await pressing.value
    #expect(fake.cancels == 1)
    #expect(!fake.capturing)
    #expect(!voice.micInUse)
    #expect(heard.words.isEmpty)
}

@Test("TP-VOICE-01 a second press while listening starts nothing new")
@MainActor func onePressAtATime() async {
    let fake = FakeSpeech()
    let (voice, _) = session(fake)
    await voice.press()
    await voice.press()
    #expect(fake.starts == 1)
    await voice.release()
}

@Test("TP-VOICE-01 the words go into the prompt bar at the cursor, unsent")
func barTakesWords() {
    var bar = CorralPromptBarState()
    _ = bar.open(naming: nil)
    #expect(bar.heard("stop Scout") == .edited)
    #expect(bar.text == "stop Scout")
    #expect(bar.cursor == "stop Scout".utf16.count)
    _ = bar.edit(text: "@Grok ", cursor: 6)
    #expect(bar.heard("plan the trip") == .edited)
    #expect(bar.text == "@Grok plan the trip")
    _ = bar.edit(text: "@Grokplan", cursor: 5)
    #expect(bar.heard("now") == .edited)
    #expect(bar.text == "@Grok now plan", "spaced from the words on both sides")
    #expect(!bar.sending, "never sent")
}

@Test("TP-VOICE-01 words heard while a send waits, or none, change nothing")
func barIgnoresWordsWhileSending() {
    var bar = CorralPromptBarState()
    _ = bar.open(naming: nil)
    _ = bar.edit(text: "@Grok go", cursor: 8)
    #expect(bar.heard("") == .none)
    _ = bar.key(.enter, suggestions: [])
    #expect(bar.heard("more") == .none)
    #expect(bar.text == "@Grok go")
}

@Test("TP-VOICE-03 a voice problem shows in the bar's line until the next edit")
func barShowsVoiceProblem() {
    var bar = CorralPromptBarState()
    _ = bar.open(naming: nil)
    bar.voiceProblem("Corral can't hear you.")
    #expect(bar.message == .refused("Corral can't hear you."))
    _ = bar.edit(text: "x", cursor: 1)
    #expect(bar.message == nil)
}

@Test("TP-VOICE-03 the speech errors say what to do")
func speechErrorsSayWhatToDo() {
    #expect(CorralSpeechError.microphoneDenied.message.contains("Privacy & Security"))
    #expect(CorralSpeechError.languageUnsupported("tlh").message.contains("tlh"))
}
