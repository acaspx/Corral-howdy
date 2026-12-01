// CorralSpeechEngine.swift
// What push-to-talk needs from a speech engine (ADR-018): start capturing the microphone and
// transcribing, finish with the words heard, or cancel and drop them. `CorralAppleSpeech` is
// Apple's on-device engine; tests use a fake. Audio never leaves the engine: only text does.

import Foundation

@MainActor
public protocol CorralSpeechEngine: AnyObject {
    /// Starts capturing the microphone and transcribing. When it throws, nothing is capturing.
    func start() async throws
    /// Stops capturing and returns everything heard. Capture has stopped when it returns.
    func finish() async throws -> String
    /// Stops capturing and drops what was heard. Capture has stopped when it returns.
    func cancel() async
    /// The words to expect from the next start on (`CorralSpeechVocabulary`). An engine that
    /// can't use them ignores them.
    func use(vocabulary: [String])
}

extension CorralSpeechEngine {
    public func use(vocabulary: [String]) {}
}

/// Why push-to-talk couldn't listen, in words the bar can show.
public enum CorralSpeechError: Error, Equatable, Sendable {
    /// The microphone isn't allowed for Corral.
    case microphoneDenied
    /// The engine has no model for this language.
    case languageUnsupported(String)
    /// The engine couldn't agree an audio format with the microphone.
    case noAudioFormat
    /// Anything else, with the system's words.
    case failed(String)

    /// Where to fix it, when the user can: the Microphone pane of System Settings.
    public var settings: URL? {
        switch self {
        case .microphoneDenied:
            URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
        case .languageUnsupported, .noAudioFormat, .failed:
            nil
        }
    }

    public var message: String {
        switch self {
        case .microphoneDenied:
            "Corral can't hear you: allow the microphone for Corral in System Settings > Privacy & Security > Microphone."
        case .languageUnsupported(let language):
            "Corral can't transcribe \(language) on this Mac yet."
        case .noAudioFormat:
            "Corral couldn't use this microphone for speech."
        case .failed(let why):
            "Corral couldn't listen: \(why)"
        }
    }
}
