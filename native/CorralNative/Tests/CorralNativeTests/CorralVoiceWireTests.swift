// CorralVoiceWireTests.swift: voice commands (M6 item 3; TP-VOICE-01, 02; ADR-018). What
// push-to-talk heard goes to Rust, which decides: dictation comes back for the bar, unsent; a
// command acts, and Rust says what happened (a note) or why nothing did (refused) for the bar's
// line. Rust's answer is untrusted here: bounded, cleaned, and rejected whole when it can't be
// read.
import Testing
import Foundation
@testable import CorralNative

private func fixture(_ name: String) throws -> Data {
    let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    return try Data(contentsOf: root.appendingPathComponent("Fixtures/bridge/\(name)"))
}

private func json(_ data: Data) throws -> NSDictionary? {
    try JSONSerialization.jsonObject(with: data) as? NSDictionary
}

private func answer(_ body: String) -> CorralVoiceAnswer? {
    CorralVoiceAnswer.decode(Data(body.utf8))
}

@Test("TP-VOICE-01 what was heard encodes as the fixture Rust decodes")
func heardMatchesFixture() throws {
    let heard = try #require(CorralIntentWire.encode(.voiceHeard(text: "ask Grok to plan the trip")))
    #expect(try json(heard) == json(fixture("intent-voice-heard-v1.json")))
}

@Test("TP-VOICE-01 Rust's answers decode from the fixtures it sends")
func answersDecode() throws {
    #expect(CorralVoiceAnswer.decode(try fixture("voice-answer-v1.json")) == .note("Sent to Grok."))
    #expect(CorralVoiceAnswer.decode(try fixture("voice-answer-dictation-v1.json"))
        == .dictation("summarize the README"))
    #expect(answer(#"{"v":1,"kind":"refused","text":"Grok isn't waiting on you."}"#)
        == .refused("Grok isn't waiting on you."))
}

@Test("TP-VOICE-01 a bad answer is rejected whole, and never traps")
func badAnswersRejected() {
    let bad = [
        "",
        "{}",
        #"{"v":2,"kind":"note","text":"x"}"#,
        #"{"v":1,"kind":"shout","text":"x"}"#,
        #"{"v":1,"kind":"note"}"#,
        #"{"v":1,"kind":"note","text":"x","id":"grok"}"#,
        #"{"v":1,"kind":"dictation","text":"   "}"#,
        #"{"v":1,"kind":"note","text":5}"#,
    ]
    for body in bad {
        #expect(answer(body) == nil, "\(body)")
    }
}

@Test("TP-VOICE-01 Rust's text is cleaned and capped like what was heard")
func answersAreBounded() throws {
    #expect(answer(#"{"v":1,"kind":"dictation","text":"stop\n Scout‮"}"#) == .dictation("stop Scout"))
    let long = String(repeating: "a", count: CorralVoiceSession.maxWords + 10)
    let capped = try #require(answer(#"{"v":1,"kind":"note","text":"\#(long)"}"#))
    #expect(capped == .note(String(repeating: "a", count: CorralVoiceSession.maxWords)))
}

@Test("TP-VOICE-01 dictation opens the bar when it's closed, with the words in it, unsent")
func dictationOpensTheBar() {
    var bar = CorralPromptBarState()
    #expect(!bar.isOpen)
    #expect(bar.heard("plan the trip") == .edited)
    #expect(bar.isOpen)
    #expect(bar.text == "plan the trip")
    #expect(!bar.sending)
}

@Test("TP-VOICE-02 what a spoken command did shows in the bar's line until the next edit")
func commandNoteShows() {
    var bar = CorralPromptBarState()
    _ = bar.open(naming: nil)
    _ = bar.edit(text: "draft", cursor: 5)
    bar.voiceNote("Stopped Scout.")
    #expect(bar.message == .note("Stopped Scout."))
    #expect(bar.text == "draft", "a command leaves the draft alone")
    _ = bar.edit(text: "drafts", cursor: 6)
    #expect(bar.message == nil)
}
