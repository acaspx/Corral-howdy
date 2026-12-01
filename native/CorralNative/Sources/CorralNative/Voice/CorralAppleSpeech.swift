// CorralAppleSpeech.swift
// Apple's on-device speech engine for push-to-talk (ADR-018): the microphone through
// AVAudioEngine, converted to the format `SpeechAnalyzer` asks for, transcribed by
// `DictationTranscriber`, told to expect Corral's command words and the corral's agent names
// (`CorralSpeechVocabulary`, TP-VOICE-07). `SpeechTranscriber` ignores such words, and without
// them it heard "Grok" as "grock" and "Claude" as "claw" in the first voice eval. Audio stays in
// memory and is never written or sent; only the final words come out. The first time a language
// is used, macOS may download its speech model; Corral asks the system to, and ships none itself.

@preconcurrency import AVFoundation
import Foundation
@preconcurrency import Speech

@MainActor
public final class CorralAppleSpeech: CorralSpeechEngine {
    private let locale: Locale
    private let audio = AVAudioEngine()
    private var analyzer: SpeechAnalyzer?
    private var input: AsyncStream<AnalyzerInput>.Continuation?
    private var words: Task<String, any Error>?
    /// The words to expect, from the next start on.
    private var vocabulary = CorralSpeechVocabulary.strings(names: [])

    public init(locale: Locale = .current) {
        self.locale = locale
    }

    public func use(vocabulary: [String]) {
        self.vocabulary = vocabulary
    }

    /// Which of Apple's transcribers: push-to-talk uses `.dictation`; the voice eval also runs
    /// `.speech` to compare.
    public enum Model: String, Sendable, CaseIterable {
        /// `DictationTranscriber`, which uses the words it's told to expect.
        case dictation
        /// `SpeechTranscriber`, which ignores them.
        case speech
    }

    /// A transcriber for push-to-talk's short commands in `language`.
    public nonisolated static func dictation(_ language: Locale) -> DictationTranscriber {
        let preset = DictationTranscriber.Preset.shortDictation
        return DictationTranscriber(
            locale: language,
            contentHints: preset.contentHints,
            transcriptionOptions: preset.transcriptionOptions,
            reportingOptions: [],
            attributeOptions: [])
    }

    /// `vocabulary` as the analyzer's context.
    nonisolated static func context(_ vocabulary: [String]) -> AnalysisContext {
        let context = AnalysisContext()
        context.contextualStrings = [AnalysisContext.ContextualStringsTag("corral"): vocabulary]
        return context
    }

    public func start() async throws {
        try await Self.allowMicrophone()
        guard let language = await DictationTranscriber.supportedLocale(equivalentTo: locale) else {
            throw CorralSpeechError.languageUnsupported(locale.identifier)
        }
        let transcriber = Self.dictation(language)
        try await Self.installModel(for: transcriber, in: language)
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcriber])
        else {
            throw CorralSpeechError.noAudioFormat
        }
        let analyzer = SpeechAnalyzer(modules: [transcriber])
        try await analyzer.setContext(Self.context(vocabulary))
        try await analyzer.prepareToAnalyze(in: format)
        let (stream, input) = AsyncStream.makeStream(of: AnalyzerInput.self)
        // The final results, joined, once the input ends.
        words = Task {
            var text = ""
            for try await result in transcriber.results where result.isFinal {
                text += String(result.text.characters)
            }
            return text
        }
        self.analyzer = analyzer
        self.input = input
        do {
            try await analyzer.start(inputSequence: stream)
            try startCapture(into: input, as: format)
        } catch {
            // Nothing stays running after a failed start.
            await cancel()
            throw CorralSpeechError.failed(error.localizedDescription)
        }
    }

    public func finish() async throws -> String {
        stopCapture()
        input?.finish()
        input = nil
        defer {
            analyzer = nil
            words = nil
        }
        try await analyzer?.finalizeAndFinishThroughEndOfInput()
        return try await words?.value ?? ""
    }

    public func cancel() async {
        stopCapture()
        input?.finish()
        input = nil
        words?.cancel()
        words = nil
        if let analyzer {
            do {
                try await analyzer.finalizeAndFinishThroughEndOfInput()
            } catch {
                // Dropping the words anyway; the analyzer has ended either way.
            }
        }
        analyzer = nil
    }

    /// Makes sure the system has the speech model for `language`, downloading it the first time.
    /// The language is reserved for Corral first: the system keeps models per app.
    static func installModel(for transcriber: any SpeechModule, in language: Locale) async throws {
        if await AssetInventory.status(forModules: [transcriber]) == .installed { return }
        if !(await AssetInventory.reservedLocales).contains(language) {
            // False when Corral already holds the most languages it may; the install below then
            // says why it can't go on.
            let reserved = try await AssetInventory.reserve(locale: language)
            if !reserved { NSLog("CorralNative: couldn't reserve speech for %@", language.identifier) }
        }
        if let install = try await AssetInventory.assetInstallationRequest(supporting: [transcriber]) {
            try await install.downloadAndInstall()
        }
    }

    // MARK: A file (the voice eval)

    /// The words in an audio file, from the engine push-to-talk uses (`.dictation`, expecting
    /// `vocabulary`) or, to compare, `.speech`. For the voice eval (`CorralVoiceEval`), which
    /// speaks each command phrase into a file with `say`.
    public static func transcribe(file url: URL, model: Model = .dictation,
                                  vocabulary: [String] = CorralSpeechVocabulary.strings(names: []),
                                  locale: Locale = Locale(identifier: "en-US")) async throws -> String {
        switch model {
        case .dictation:
            guard let language = await DictationTranscriber.supportedLocale(equivalentTo: locale) else {
                throw CorralSpeechError.languageUnsupported(locale.identifier)
            }
            let transcriber = dictation(language)
            try await installModel(for: transcriber, in: language)
            let analyzer = SpeechAnalyzer(modules: [transcriber])
            try await analyzer.setContext(context(vocabulary))
            let words = Task {
                var text = ""
                for try await result in transcriber.results where result.isFinal {
                    text += String(result.text.characters)
                }
                return text
            }
            return try await analyze(url, with: analyzer, words: words)
        case .speech:
            guard let language = await SpeechTranscriber.supportedLocale(equivalentTo: locale) else {
                throw CorralSpeechError.languageUnsupported(locale.identifier)
            }
            let transcriber = SpeechTranscriber(
                locale: language, transcriptionOptions: [], reportingOptions: [], attributeOptions: [])
            try await installModel(for: transcriber, in: language)
            let analyzer = SpeechAnalyzer(modules: [transcriber])
            let words = Task {
                var text = ""
                for try await result in transcriber.results where result.isFinal {
                    text += String(result.text.characters)
                }
                return text
            }
            return try await analyze(url, with: analyzer, words: words)
        }
    }

    /// Runs `analyzer` over the file at `url` and returns the final `words`.
    private static func analyze(_ url: URL, with analyzer: SpeechAnalyzer,
                                words: Task<String, any Error>) async throws -> String {
        let audio = try AVAudioFile(forReading: url)
        if let last = try await analyzer.analyzeSequence(from: audio) {
            try await analyzer.finalizeAndFinish(through: last)
        } else {
            await analyzer.cancelAndFinishNow()
        }
        return try await words.value
    }

    // MARK: The microphone

    private func startCapture(into input: AsyncStream<AnalyzerInput>.Continuation,
                              as format: AVAudioFormat) throws {
        let node = audio.inputNode
        let from = node.outputFormat(forBus: 0)
        let converter = from == format ? nil : AVAudioConverter(from: from, to: format)
        node.removeTap(onBus: 0)
        node.installTap(onBus: 0, bufferSize: 4_096, format: from,
                        block: Self.tap(into: input, converter: converter, to: format))
        audio.prepare()
        try audio.start()
    }

    private func stopCapture() {
        audio.stop()
        audio.inputNode.removeTap(onBus: 0)
    }

    /// The tap runs on the audio thread, so it's made outside the main actor.
    nonisolated private static func tap(into input: AsyncStream<AnalyzerInput>.Continuation,
                                        converter: AVAudioConverter?,
                                        to format: AVAudioFormat) -> AVAudioNodeTapBlock {
        { @Sendable buffer, _ in
            guard let converted = convert(buffer, with: converter, to: format) else { return }
            input.yield(AnalyzerInput(buffer: converted))
        }
    }

    /// `buffer` in the analyzer's format: a mismatched one transcribes nothing, silently.
    nonisolated private static func convert(_ buffer: AVAudioPCMBuffer,
                                            with converter: AVAudioConverter?,
                                            to format: AVAudioFormat) -> AVAudioPCMBuffer? {
        guard let converter else { return buffer }
        let ratio = format.sampleRate / buffer.format.sampleRate
        let capacity = AVAudioFrameCount((Double(buffer.frameLength) * ratio).rounded(.up))
        guard capacity > 0, let out = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: capacity)
        else { return nil }
        let given = Given()
        var error: NSError?
        let status = converter.convert(to: out, error: &error) { _, status in
            if given.done {
                status.pointee = .noDataNow
                return nil
            }
            given.done = true
            status.pointee = .haveData
            return buffer
        }
        return status == .error ? nil : out
    }

    /// Whether the one input buffer was given to the converter yet.
    private final class Given: @unchecked Sendable {
        var done = false
    }

    private static func allowMicrophone() async throws {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized:
            return
        case .notDetermined:
            guard await AVCaptureDevice.requestAccess(for: .audio) else {
                throw CorralSpeechError.microphoneDenied
            }
        case .denied, .restricted:
            throw CorralSpeechError.microphoneDenied
        @unknown default:
            throw CorralSpeechError.microphoneDenied
        }
    }
}
