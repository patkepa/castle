import AVFoundation
import Foundation
import Speech

// GPUI calls these functions on the main thread. The audio tap only feeds the
// analyzer. All events, including the final release of the Rust sender, are
// serialized on the main actor.
typealias SendEvent = @convention(c) (UnsafeMutableRawPointer, Int32, UnsafePointer<CChar>?) -> Void

@_cdecl("castle_dictation_available")
func available() -> Bool {
    if #available(macOS 26, iOS 26, *) { return true }
    return false
}

@MainActor @_cdecl("castle_dictation_start")
func start(_ context: UnsafeMutableRawPointer, _ send: @escaping SendEvent,
           _ language: UnsafePointer<CChar>, _ hints: UnsafePointer<CChar>) -> UnsafeMutableRawPointer? {
    guard #available(macOS 26, iOS 26, *) else { return nil }
    let session = Dictation(context, send)
    let locale = language.pointee == 0 ? Locale.current : Locale(identifier: String(cString: language))
    let words = String(cString: hints).split(separator: "\n").map(String.init)
    session.task = Task { await session.run(locale, words) }
    return Unmanaged.passRetained(session).toOpaque()
}

@MainActor @_cdecl("castle_dictation_finish")
func finish(_ handle: UnsafeMutableRawPointer) {
    if #available(macOS 26, iOS 26, *) {
        Unmanaged<Dictation>.fromOpaque(handle).takeUnretainedValue().finish()
    }
}

@MainActor @_cdecl("castle_dictation_release")
func release(_ handle: UnsafeMutableRawPointer) {
    if #available(macOS 26, iOS 26, *) {
        Unmanaged<Dictation>.fromOpaque(handle).takeRetainedValue().cancel()
    }
}

private struct Failure: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

@available(macOS 26, iOS 26, *)
@MainActor private final class Dictation {
    private let context: UnsafeMutableRawPointer
    private let send: SendEvent
    private var active = true
    private var engine: AVAudioEngine?
    private var analyzer: SpeechAnalyzer?
    private var input: AsyncStream<AnalyzerInput>.Continuation?
    private var observers: [NSObjectProtocol] = []
    private var finishing = false
    private var segments: [(CMTime, String)] = []
    var task: Task<Void, Never>?

    init(_ context: UnsafeMutableRawPointer, _ send: @escaping SendEvent) {
        self.context = context
        self.send = send
    }

    private func event(_ kind: Int32, _ message: String) {
        if active { message.withCString { send(context, kind, $0) } }
    }

    func run(_ locale: Locale, _ words: [String]) async {
        do {
            try Task.checkCancellation()
            if SpeechTranscriber.isAvailable,
               let match = await SpeechTranscriber.supportedLocale(equivalentTo: locale) {
                let module = SpeechTranscriber(locale: match, preset: .progressiveTranscription)
                try await listen(module, words)
                for try await result in module.results {
                    update(result.range, result.text)
                }
            } else if let match = await DictationTranscriber.supportedLocale(equivalentTo: locale) {
                let module = DictationTranscriber(locale: match, preset: .progressiveLongDictation)
                try await listen(module, words)
                for try await result in module.results {
                    update(result.range, result.text)
                }
            } else {
                throw Failure("No on-device model for \(locale.identifier). Try keyboard dictation or change the language in Settings.")
            }
            if finishing {
                event(3, transcript)
            } else {
                event(4, "Dictation was interrupted.")
            }
        } catch {
            event(4, error.localizedDescription)
        }
        stopAudio()
    }

    private var transcript: String { segments.map { $0.1 }.joined() }

    // Volatile results revise a time span. They aren't deltas to append.
    private func update(_ range: CMTimeRange, _ text: AttributedString) {
        while let last = segments.last, CMTimeCompare(last.0, range.start) >= 0 { segments.removeLast() }
        segments.append((range.start, String(text.characters)))
        event(2, transcript)
    }

    private func listen(_ module: any SpeechModule, _ words: [String]) async throws {
        try Task.checkCancellation()
        guard await AVCaptureDevice.requestAccess(for: .audio) else {
            throw Failure("Allow microphone access for Castle in Privacy & Security.")
        }
        try Task.checkCancellation()
        if let assets = try await AssetInventory.assetInstallationRequest(supporting: [module]) {
            try Task.checkCancellation()
            event(0, "Downloading speech model…")
            try await assets.downloadAndInstall()
        }
        try Task.checkCancellation()
        event(0, "Preparing microphone…")
        let analyzer = SpeechAnalyzer(modules: [module])
        self.analyzer = analyzer
        if !words.isEmpty {
            let context = AnalysisContext()
            context.contextualStrings[.general] = words
            try await analyzer.setContext(context)
        }
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [module]) else {
            throw Failure("No compatible speech format is available.")
        }
        try await analyzer.prepareToAnalyze(in: format)
        let (stream, continuation) = AsyncStream<AnalyzerInput>.makeStream(bufferingPolicy: .bufferingOldest(64))
        try await analyzer.start(inputSequence: stream)
        try Task.checkCancellation()
        #if os(iOS)
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.playAndRecord, mode: .default, options: [.defaultToSpeaker, .allowBluetoothHFP])
        try session.setActive(true)
        observe(AVAudioSession.interruptionNotification, session)
        #endif
        input = continuation
        let engine = AVAudioEngine()
        let mic = engine.inputNode
        let source = mic.outputFormat(forBus: 0)
        guard source.channelCount > 0, source.sampleRate > 0,
              let converter = AVAudioConverter(from: source, to: format) else {
            throw Failure("No compatible microphone is available.")
        }
        converter.primeMethod = .none
        observe(.AVAudioEngineConfigurationChange, engine)
        mic.installTap(onBus: 0, bufferSize: 2048, format: source) { @Sendable [weak self] buffer, _ in
            guard let audio = converted(buffer, converter),
                  case .enqueued = continuation.yield(AnalyzerInput(buffer: audio)) else {
                Task { @MainActor in self?.interrupted() }
                return
            }
        }
        self.engine = engine
        try engine.start()
        event(1, "")
    }

    private func observe(_ name: Notification.Name, _ object: AnyObject) {
        observers.append(NotificationCenter.default.addObserver(forName: name, object: object, queue: .main) {
            [weak self] _ in Task { @MainActor in self?.interrupted() }
        })
    }

    private func interrupted() {
        if !finishing && engine != nil {
            stopAudio()
            event(4, "Audio input changed. Start dictation again.")
        }
    }

    private func stopAudio() {
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
        observers.removeAll()
        if let engine {
            engine.stop()
            engine.inputNode.removeTap(onBus: 0)
            self.engine = nil
        }
        if let input {
            input.finish()
            self.input = nil
            #if os(iOS)
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
            #endif
        }
    }

    func finish() {
        guard !finishing, let analyzer, engine != nil else { return }
        finishing = true
        stopAudio()
        Task {
            do { try await analyzer.finalizeAndFinishThroughEndOfInput() }
            catch { event(4, error.localizedDescription) }
        }
    }

    func cancel() {
        active = false
        task?.cancel()
        task = nil
        stopAudio()
        if let analyzer { Task { await analyzer.cancelAndFinishNow() } }
        send(context, -1, nil)
    }
}

// The converter and its output belong to the tap, never the main actor. Each
// hardware buffer must be offered exactly once to the resampler.
private func converted(_ buffer: AVAudioPCMBuffer, _ converter: AVAudioConverter) -> AVAudioPCMBuffer? {
    let format = converter.outputFormat
    let frames = ceil(Double(buffer.frameLength) * format.sampleRate / buffer.format.sampleRate)
    guard let output = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames)) else {
        return nil
    }
    var supplied = false
    let status = converter.convert(to: output, error: nil) { _, flag in
        if supplied {
            flag.pointee = .noDataNow
            return nil
        }
        supplied = true
        flag.pointee = .haveData
        return buffer
    }
    return status == .error ? nil : output
}
