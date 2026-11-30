// CorralWordErrorsTests.swift: how the voice eval scores what Apple's engine heard against the
// phrase it was given (M6's exit: WER ≤ 5% on the command phrase set; ADR-018). Words are
// compared without case or punctuation; the rate is all the edits over all the phrase words.
import Testing
import Foundation
@testable import CorralNative

@Test("M6 the same words, in any case and with punctuation, are no errors")
func sameWordsNoErrors() {
    #expect(CorralWordErrors.words("Stop, Grok.") == ["stop", "grok"])
    #expect(CorralWordErrors.words("  ask Claude Code\tto run the tests!  ")
        == ["ask", "claude", "code", "to", "run", "the", "tests"])
    #expect(CorralWordErrors.words("Fix the README's typo") == ["fix", "the", "readme's", "typo"])
    #expect(CorralWordErrors.score(said: "stop Grok", heard: "Stop Grok.").errors == 0)
}

@Test("M6 a swapped, a missing and an extra word each count once")
func editsCountOnce() {
    #expect(CorralWordErrors.score(said: "stop Grok", heard: "stop Brock").errors == 1)
    #expect(CorralWordErrors.score(said: "pause Claude and GPT", heard: "pause Claude GPT").errors == 1)
    #expect(CorralWordErrors.score(said: "deny Claude", heard: "deny the Claude").errors == 1)
    #expect(CorralWordErrors.score(said: "approve Grok", heard: "").errors == 2)
    #expect(CorralWordErrors.score(said: "stop Grok", heard: "stop Grok").words == 2)
}

@Test("M6 the rate is all the edits over all the words said")
func rateIsPooled() {
    let scores = [
        CorralWordErrors.score(said: "stop Grok", heard: "stop Brock"),
        CorralWordErrors.score(said: "ask Claude to fix the failing test", heard: "ask Claude to fix the failing test"),
    ]
    let total = CorralWordErrors.Score.total(scores)
    #expect(total.errors == 1 && total.words == 9)
    #expect(abs(total.rate - 1.0 / 9.0) < 1e-9)
    #expect(CorralWordErrors.Score.total([]).rate == 0)
}

@Test("M6 the phrase set reads as one phrase per line")
func phraseSetReads() throws {
    let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    let text = try String(contentsOf: root.appendingPathComponent("Fixtures/voice/command-phrases.txt"), encoding: .utf8)
    let phrases = CorralWordErrors.phrases(text)
    #expect(phrases.count >= 30)
    #expect(phrases.first == "stop Grok")
    #expect(phrases.allSatisfy { !$0.isEmpty && $0 == $0.trimmingCharacters(in: .whitespaces) })
}
