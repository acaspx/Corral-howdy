// CorralVoiceSession.swift
// Push-to-talk (M6; TP-VOICE-01, TP-VOICE-03; ADR-018): hold the mic button to talk, let go to
// hand the words to the prompt bar, unsent. What the words do is the core's
// (`corral_core::voice`); this only listens.
//
// - **The microphone indicator** (`micInUse`) is on from the press until the engine says capture
//   stopped: never off while audio is captured, at worst a moment longer.
// - Letting go while the engine is still starting finishes as soon as it has.
// - A cancel (Esc, the bar closing) drops what was heard, also while the engine starts.
// - The words are untrusted text: one line, control and bidi characters removed, trimmed and
//   capped at `maxWords` characters. Silence hands nothing on.
// - A start that fails says why (`onProblem`) and leaves nothing listening.

import Foundation

@MainActor
public final class CorralVoiceSession: ObservableObject {
    public enum Phase: Equatable, Sendable {
        case idle
        /// Pressed; the engine is starting.
        case starting
        /// The engine is capturing.
        case listening
        /// Let go; the engine is finishing the words.
        case transcribing
    }

    /// The most characters handed on from one press.
    public nonisolated static let maxWords = 2_000

    @Published public private(set) var phase: Phase = .idle
    /// Whether the microphone may be capturing: the indicator.
    @Published public private(set) var micInUse = false

    /// The words heard, cleaned, when there are any.
    public var onHeard: (String) -> Void = { _ in }
    /// Why push-to-talk couldn't listen.
    public var onProblem: (String) -> Void = { _ in }
    /// The same, typed, so the bar can offer a way to fix it (TP-VOICE-05).
    public var onFailure: (CorralSpeechError) -> Void = { _ in }

    private let engine: any CorralSpeechEngine
    /// The words last given to the engine.
    private var vocabulary: [String]?
    /// Bumped by each press and each cancel, so a late answer for an earlier one is dropped.
    private var turn = 0
    private var releasedWhileStarting = false

    public init(engine: any CorralSpeechEngine) {
        self.engine = engine
    }

    /// The corral's agents are `names`: the engine expects them, with the command words, from
    /// the next press on (TP-VOICE-07). The same words again change nothing.
    public func use(names: [String]) {
        let words = CorralSpeechVocabulary.strings(names: names)
        guard words != vocabulary else { return }
        vocabulary = words
        engine.use(vocabulary: words)
    }

    /// The mic button went down. Ignored unless idle, so the engine only ever runs once at a time.
    public func press() async {
        guard phase == .idle else { return }
        turn += 1
        let mine = turn
        phase = .starting
        micInUse = true
        releasedWhileStarting = false
        do {
            try await engine.start()
        } catch {
            phase = .idle
            micInUse = false
            if turn == mine { failed(error) }
            return
        }
        guard turn == mine else {
            // Cancelled while starting: stop what just started.
            await engine.cancel()
            phase = .idle
            micInUse = false
            return
        }
        phase = .listening
        if releasedWhileStarting { await finishListening() }
    }

    /// The mic button came up.
    public func release() async {
        switch phase {
        case .starting: releasedWhileStarting = true
        case .listening: await finishListening()
        case .idle, .transcribing: break
        }
    }

    /// Stop listening and drop what was heard. While the engine starts or finishes, its answer is
    /// dropped when it comes, and the session stays busy until then, so a new press can't start
    /// a second engine run.
    public func cancel() async {
        switch phase {
        case .idle:
            return
        case .starting, .transcribing:
            turn += 1
        case .listening:
            turn += 1
            phase = .idle
            await engine.cancel()
            micInUse = false
        }
    }

    private func finishListening() async {
        let mine = turn
        phase = .transcribing
        let heard: Result<String, any Error>
        do {
            heard = .success(try await engine.finish())
        } catch {
            heard = .failure(error)
        }
        phase = .idle
        micInUse = false
        guard turn == mine else { return }
        switch heard {
        case .success(let text):
            let words = Self.cleaned(text)
            if !words.isEmpty { onHeard(words) }
        case .failure(let error):
            failed(error)
        }
    }

    private func failed(_ error: any Error) {
        onFailure(Self.typed(error))
        onProblem(Self.message(error))
    }

    nonisolated static func typed(_ error: any Error) -> CorralSpeechError {
        (error as? CorralSpeechError) ?? .failed(error.localizedDescription)
    }

    /// One line, without control or bidi characters, trimmed and capped.
    nonisolated static func cleaned(_ text: String) -> String {
        var kept = String.UnicodeScalarView()
        for scalar in text.unicodeScalars {
            if CharacterSet.newlines.contains(scalar) || scalar == "\t" {
                kept.append(" ")
            } else if !CharacterSet.controlCharacters.contains(scalar) {
                kept.append(scalar)
            }
        }
        let words = String(kept).split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return String(words.prefix(maxWords))
    }

    nonisolated static func message(_ error: any Error) -> String {
        typed(error).message
    }
}
