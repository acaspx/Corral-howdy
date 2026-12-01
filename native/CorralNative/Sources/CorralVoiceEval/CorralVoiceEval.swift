// CorralVoiceEval.swift
// The voice eval's listening half (M6's exit: word error rate ≤ 5% on the command phrase set;
// ADR-018), run on a real Mac with Support/voice-eval.sh: the engine doesn't run on a virtual
// machine. Speaks each phrase in Fixtures/voice/command-phrases.txt into a file with macOS's
// `say`, transcribes it with Apple's on-device engine as push-to-talk uses it
// (`SpeechTranscriber`), and writes what it heard, one `phrase<TAB>heard` line per phrase. The
// core scores it (`crates/corral-core/examples/voice_eval.rs`): the words as Corral took them,
// sound-alike names placed (TP-VOICE-08), decide. Exits non-zero when anything fails: a check
// that can't run fails.
//
//     Support/voice-eval.sh

import CorralNative
import Foundation
import Speech

@main
struct CorralVoiceEval {
    static func main() async {
        let arguments = CommandLine.arguments
        guard arguments.count == 3 else {
            print("usage: CorralVoiceEval <phrase file> <heard file>")
            exit(2)
        }
        do {
            try await run(phraseFile: arguments[1], heardFile: arguments[2])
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

    static func run(phraseFile: String, heardFile: String) async throws {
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
        var lines: [String] = []
        for (index, phrase) in phrases.enumerated() {
            let file = folder.appendingPathComponent("\(index).aiff")
            try say(phrase, into: file)
            let heard = try await CorralAppleSpeech.transcribe(file: file)
            lines.append("\(oneLine(phrase))\t\(oneLine(heard))")
        }
        try (lines.joined(separator: "\n") + "\n").write(toFile: heardFile, atomically: true, encoding: .utf8)
        print("Speech: heard \(phrases.count) phrases")
    }

    /// `text` on one line without tabs, so each phrase is one line of the heard file.
    static func oneLine(_ text: String) -> String {
        text.components(separatedBy: .newlines).joined(separator: " ")
            .replacingOccurrences(of: "\t", with: " ")
            .trimmingCharacters(in: .whitespaces)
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

    struct Failure: Error, CustomStringConvertible {
        let description: String
        init(_ description: String) { self.description = description }
    }
}
