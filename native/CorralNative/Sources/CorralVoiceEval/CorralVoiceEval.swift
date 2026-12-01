// CorralVoiceEval.swift
// The voice eval (M6's exit: word error rate ≤ 5% on the command phrase set; ADR-018), run on a
// real Mac with Support/voice-eval.sh: the engine doesn't run on a virtual machine. Speaks
// each phrase in Fixtures/voice/command-phrases.txt into a file with macOS's `say`, transcribes it
// with Apple's on-device engine as push-to-talk uses it (`SpeechTranscriber`), and scores the
// words. Prints every phrase it missed and the rate, adds them to the GitHub job summary when
// there is one, and exits non-zero over 5% or when anything fails: a check that can't run fails.
// It also scores `DictationTranscriber`, told to expect Corral's command words and the agent
// names the phrases use, for comparison; that rate decides nothing.
//
//     Support/voice-eval.sh

import CorralNative
import Foundation
import Speech

@main
struct CorralVoiceEval {
    /// M6's exit.
    static let limit = 0.05
    /// The agents the phrases name, as the core's phrase test has them
    /// (`crates/corral-core/tests/voice_phrases.rs`).
    static let agents = ["Grok", "Claude", "GPT", "Claude Code"]

    static func main() async {
        let arguments = CommandLine.arguments
        guard arguments.count == 2 else {
            print("usage: CorralVoiceEval <phrase file>")
            exit(2)
        }
        do {
            let passed = try await run(phraseFile: arguments[1])
            exit(passed ? 0 : 1)
        } catch {
            print("The voice eval couldn't run: \(error)")
            exit(1)
        }
    }

    /// The speech model's state, step by step, for the log: a runner without the model shows
    /// where getting it stopped.
    static func prepareModel() async throws {
        guard let language = await SpeechTranscriber.supportedLocale(equivalentTo: Locale(identifier: "en-US")) else {
            throw Failure("the speech engine has no English on this Mac")
        }
        let transcriber = SpeechTranscriber(
            locale: language, transcriptionOptions: [], reportingOptions: [], attributeOptions: [])
        print("Speech: \(language.identifier), bundle \(Bundle.main.bundleIdentifier ?? "none")")
        let before = await AssetInventory.status(forModules: [transcriber])
        print("Speech: model \(before)")
        if before == .unsupported {
            throw Failure("Apple's speech engine doesn't run on this Mac. It needs a real Mac, not a virtual machine such as a hosted CI runner.")
        }
        let reserved = await AssetInventory.reservedLocales.map(\.identifier)
        print("Speech: reserved \(reserved) of \(AssetInventory.maximumReservedLocales)")
        let reserving = try await AssetInventory.reserve(locale: language)
        print("Speech: reserving \(language.identifier): \(reserving)")
        if let install = try await AssetInventory.assetInstallationRequest(supporting: [transcriber]) {
            print("Speech: downloading the model")
            try await install.downloadAndInstall()
        }
        let after = await AssetInventory.status(forModules: [transcriber])
        print("Speech: model \(after)")
    }

    static func run(phraseFile: String) async throws -> Bool {
        try await prepareModel()
        let phrases = CorralWordErrors.phrases(try String(contentsOfFile: phraseFile, encoding: .utf8))
        guard !phrases.isEmpty else { throw Failure("no phrases in \(phraseFile)") }
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("corral-voice-eval-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer {
            do {
                try FileManager.default.removeItem(at: folder)
            } catch {
                print("Couldn't remove \(folder.path): \(error)")
            }
        }
        let vocabulary = CorralSpeechVocabulary.strings(names: agents)
        var scores: [CorralWordErrors.Score] = []
        var compared: [CorralWordErrors.Score] = []
        var comparedSilent = 0
        var misses: [(said: String, heard: String, errors: Int)] = []
        for (index, phrase) in phrases.enumerated() {
            let file = folder.appendingPathComponent("\(index).aiff")
            try say(phrase, into: file)
            let heard = try await CorralAppleSpeech.transcribe(file: file, model: .speech)
            let score = CorralWordErrors.score(said: phrase, heard: heard)
            scores.append(score)
            if score.errors > 0 { misses.append((phrase, heard, score.errors)) }
            let other = try await CorralAppleSpeech.transcribe(file: file, model: .dictation, vocabulary: vocabulary)
            compared.append(CorralWordErrors.score(said: phrase, heard: other))
            if CorralWordErrors.words(other).isEmpty { comparedSilent += 1 }
        }
        let total = CorralWordErrors.Score.total(scores)
        let other = CorralWordErrors.Score.total(compared)
        let passed = total.rate <= limit
        let rate = String(format: "%.1f%%", total.rate * 100)
        var report = [
            "## Voice eval: \(passed ? "passed" : "failed")",
            "",
            "Word error rate \(rate) on \(phrases.count) command phrases (\(total.errors) errors in \(total.words) words; the limit is 5%), with SpeechTranscriber, as push-to-talk uses it.",
            "",
            "For comparison, DictationTranscriber expecting Corral's words: \(String(format: "%.1f%%", other.rate * 100)) (\(other.errors) errors; heard nothing in \(comparedSilent) of \(phrases.count) phrases).",
        ]
        if !misses.isEmpty {
            report += ["", "| Said | Heard | Errors |", "| --- | --- | --- |"]
            report += misses.map { "| \($0.said) | \(cell($0.heard)) | \($0.errors) |" }
        }
        let text = report.joined(separator: "\n")
        print(text)
        if let summary = ProcessInfo.processInfo.environment["GITHUB_STEP_SUMMARY"] {
            try append(text + "\n", to: summary)
        }
        return passed
    }

    /// `phrase`, spoken by the system voice into `file`.
    static func say(_ phrase: String, into file: URL) throws {
        let say = Process()
        say.executableURL = URL(fileURLWithPath: "/usr/bin/say")
        say.arguments = ["-o", file.path, phrase]
        try say.run()
        say.waitUntilExit()
        guard say.terminationStatus == 0 else {
            throw Failure("say exited \(say.terminationStatus) for \"\(phrase)\"")
        }
    }

    /// What was heard, safe in a Markdown table cell.
    static func cell(_ text: String) -> String {
        let flat = CorralWordErrors.words(text).joined(separator: " ")
        return flat.isEmpty ? "(nothing)" : flat.replacingOccurrences(of: "|", with: "/")
    }

    static func append(_ text: String, to path: String) throws {
        let handle = try FileHandle(forWritingTo: URL(fileURLWithPath: path))
        defer {
            do {
                try handle.close()
            } catch {
                print("Couldn't close the job summary: \(error)")
            }
        }
        try handle.seekToEnd()
        try handle.write(contentsOf: Data(text.utf8))
    }

    struct Failure: Error, CustomStringConvertible {
        let description: String
        init(_ description: String) { self.description = description }
    }
}
