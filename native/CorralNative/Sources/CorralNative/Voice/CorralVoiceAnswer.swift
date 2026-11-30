// CorralVoiceAnswer.swift
// Rust's answer to what push-to-talk heard (M6 item 3, ADR-018; voice-answer-v1.json,
// voice-answer-dictation-v1.json): the words for the prompt bar, unsent, or what a spoken
// command did, or why nothing did. The core decides; this only reads the answer. It's untrusted
// here: an unknown kind or field, another version, or empty text rejects it whole, and the text is
// cleaned and capped like what was heard.

import Foundation

public enum CorralVoiceAnswer: Equatable, Sendable {
    /// Not a command: the words go in the prompt bar, unsent.
    case dictation(String)
    /// A command did something: the bar's line says what.
    case note(String)
    /// Nothing happened: the bar's line says why.
    case refused(String)

    /// The largest answer read: the text's characters at four bytes each, and the envelope.
    public static let maxBytes = 4 * CorralVoiceSession.maxWords + 256

    /// The answer, or nil when it can't be read.
    public static func decode(_ data: Data) -> CorralVoiceAnswer? {
        guard data.count <= maxBytes,
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              Set(object.keys) == ["v", "kind", "text"],
              let version = object["v"] as? Int, version == 1,
              let kind = object["kind"] as? String,
              let raw = object["text"] as? String
        else { return nil }
        let text = CorralVoiceSession.cleaned(raw)
        guard !text.isEmpty else { return nil }
        switch kind {
        case "dictation": return .dictation(text)
        case "note": return .note(text)
        case "refused": return .refused(text)
        default: return nil
        }
    }
}
