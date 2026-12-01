// CorralSpeechVocabulary.swift
// The words push-to-talk tells the speech engine to expect (M6; TP-VOICE-07; ADR-018): the
// command words the core listens for, then the corral's agent names. The first voice eval
// showed Apple's engine hearing "Grok" as "grock" and "Claude" as "claw"; given these words,
// the engine favours them. The names come from the roster and are untrusted: control and format
// characters (bidi overrides among them) removed, trimmed, kept once whatever their case, a name
// over `maxNameLength` left out, and at most `maxNames` of them.

import Foundation

public enum CorralSpeechVocabulary {
    /// The words `corral_core::voice` starts a command with, and "everyone".
    public static let commandWords = ["stop", "pause", "approve", "deny", "ask", "tell", "deploy", "everyone"]
    /// The most names given to the engine.
    public static let maxNames = 32
    /// The longest name given to the engine, in characters.
    public static let maxNameLength = 64

    /// The command words, then each of `names` once, cleaned, in order, bounded.
    public static func strings(names: [String]) -> [String] {
        var seen = Set(commandWords.map { $0.lowercased() })
        var kept: [String] = []
        for name in names {
            guard kept.count < maxNames else { break }
            let clean = cleaned(name)
            guard !clean.isEmpty, clean.count <= maxNameLength,
                  seen.insert(clean.lowercased()).inserted else { continue }
            kept.append(clean)
        }
        return commandWords + kept
    }

    /// `name` without control or format characters, its spaces collapsed and trimmed.
    static func cleaned(_ name: String) -> String {
        var scalars = String.UnicodeScalarView()
        scalars.append(contentsOf: name.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) })
        return String(scalars)
            .split(whereSeparator: \.isWhitespace)
            .joined(separator: " ")
    }
}
