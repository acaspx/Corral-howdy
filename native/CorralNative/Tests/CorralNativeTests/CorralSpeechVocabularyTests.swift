// CorralSpeechVocabularyTests.swift: the words push-to-talk tells the speech engine to expect
// (M6; TP-VOICE-07; ADR-018). Apple's engine misheard agent names in the first voice eval
// ("Grok" as "grock", "Claude" as "claw"), so the engine is given Corral's command words and the
// corral's agent names. The names come from the roster, untrusted: cleaned, deduped and bounded.
import Testing
import Foundation
@testable import CorralNative

@Test("TP-VOICE-07 the engine expects the command words, then each agent's name")
func vocabularyHasCommandsAndNames() {
    let words = CorralSpeechVocabulary.strings(names: ["Grok", "Claude", "GPT", "Claude Code"])
    for verb in ["stop", "pause", "approve", "deny", "ask", "tell", "deploy", "everyone"] {
        #expect(words.contains(verb), "\(verb)")
    }
    #expect(Array(words.suffix(4)) == ["Grok", "Claude", "GPT", "Claude Code"])
}

@Test("TP-VOICE-07 names are trimmed, cleaned and kept once, whatever their case")
func vocabularyCleansNames() {
    let words = CorralSpeechVocabulary.strings(
        names: ["  Grok ", "grok", "Sc\u{0007}out", "\u{202E}Claude", "", "   ", "Stop", "Scout"])
    let names = Array(words.dropFirst(CorralSpeechVocabulary.commandWords.count))
    #expect(names == ["Grok", "Scout", "Claude"])
    #expect(words.allSatisfy { word in
        word.unicodeScalars.allSatisfy { !CharacterSet.controlCharacters.contains($0) }
    })
}

@Test("TP-VOICE-07 a name that's too long is left out, and there's a most names")
func vocabularyIsBounded() {
    let long = String(repeating: "a", count: CorralSpeechVocabulary.maxNameLength + 1)
    #expect(!CorralSpeechVocabulary.strings(names: [long]).contains(long))
    let many = (0..<200).map { "Agent \($0)" }
    let words = CorralSpeechVocabulary.strings(names: many)
    #expect(words.count == CorralSpeechVocabulary.commandWords.count + CorralSpeechVocabulary.maxNames)
    #expect(words.last == "Agent \(CorralSpeechVocabulary.maxNames - 1)")
}

/// An engine that records the words it was told to expect.
@MainActor
final class ListeningSpeech: CorralSpeechEngine {
    private(set) var vocabularies: [[String]] = []

    func use(vocabulary: [String]) { vocabularies.append(vocabulary) }
    func start() async throws {}
    func finish() async throws -> String { "" }
    func cancel() async {}
}

@Test("TP-VOICE-07 the session tells the engine the corral's names, once per change")
@MainActor func sessionTellsTheEngine() {
    let engine = ListeningSpeech()
    let voice = CorralVoiceSession(engine: engine)
    voice.use(names: ["Grok", "Claude"])
    voice.use(names: ["Grok", "Claude"])
    #expect(engine.vocabularies == [CorralSpeechVocabulary.strings(names: ["Grok", "Claude"])])
    voice.use(names: ["Grok"])
    #expect(engine.vocabularies.count == 2)
    #expect(engine.vocabularies.last == CorralSpeechVocabulary.strings(names: ["Grok"]))
}
