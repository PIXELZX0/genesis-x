import AVFoundation
import GXKit
import SwiftUI

/// Dictation into a message box with the organization's speech-to-text model
/// (Providers › Speech to text). With a live model the microphone streams 16 kHz PCM
/// to `/api/orgs/{org}/speech/live` and words appear while people speak; otherwise
/// the recording is transcribed when they stop.
@Observable @MainActor
final class Dictation {
    enum State: Equatable { case idle, starting, listening, transcribing }

    private(set) var state: State = .idle
    /// What is being spoken now; the next finished piece replaces it.
    private(set) var partial = ""
    var error: String?

    private var engine: AVAudioEngine?
    private var socket: GXSocket?
    private var recorder: AVAudioRecorder?
    private var recording: URL?
    private var reader: Task<Void, Never>?
    private var sender: Task<Void, Never>?
    private var feed: AsyncStream<Data>.Continuation?
    private var onText: ((String) -> Void)?

    static let rate = 16000.0

    var active: Bool { state != .idle }

    func toggle(app: AppModel, live: Bool, onText: @escaping (String) -> Void) {
        switch state {
        case .idle: start(app: app, live: live, onText: onText)
        case .listening: stop(app: app)
        default: break
        }
    }

    private func start(app: AppModel, live: Bool, onText: @escaping (String) -> Void) {
        guard let org = app.org?.id else { return }
        self.onText = onText
        error = nil
        partial = ""
        state = .starting
        // Or the microphone would hear what is being read out.
        Speaker.shared.stop()
        Task {
            do {
                guard await Self.permission() else { throw GXError(status: 0, message: t("ios.dictation.denied")) }
                #if os(iOS)
                let s = AVAudioSession.sharedInstance()
                try s.setCategory(.playAndRecord, mode: .measurement, options: [.duckOthers, .defaultToSpeaker, .allowBluetooth])
                try s.setActive(true, options: .notifyOthersOnDeactivation)
                #endif
                if live { try startLive(api: app.api, org: org) } else { try startRecording() }
            } catch {
                self.error = error.localizedDescription
                cleanUp()
            }
        }
    }

    static func permission() async -> Bool {
        #if os(iOS)
        await AVAudioApplication.requestRecordPermission()
        #else
        await AVCaptureDevice.requestAccess(for: .audio)
        #endif
    }

    // MARK: Live

    private func startLive(api: GXClient, org: String) throws {
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0 else { throw GXError(status: 0, message: t("ios.dictation.noMic")) }
        let socket = api.liveDictation(org: org, sampleRate: Int(Self.rate))
        let from = format.sampleRate, to = Self.rate
        // One sender keeps the pieces in order.
        let (audio, feed) = AsyncStream<Data>.makeStream()
        input.installTap(onBus: 0, bufferSize: 2048, format: format) { buffer, _ in
            guard let ch = buffer.floatChannelData?[0] else { return }
            let samples = Array(UnsafeBufferPointer(start: ch, count: Int(buffer.frameLength)))
            feed.yield(PCM.int16(PCM.resample(samples, from: from, to: to)))
        }
        sender = Task.detached {
            for await piece in audio { try? await socket.send(data: piece) }
            // Sent everything: the last words arrive before the server closes.
            try? await socket.stopDictation()
        }
        self.feed = feed
        self.engine = engine
        self.socket = socket
        reader = Task { [weak self] in
            var said = LiveDictation()
            do {
                for try await m in socket.messages() {
                    guard case .text(let s) = m else { continue }
                    let before = said.committed
                    said.apply(text: s)
                    guard let self else { return }
                    if said.ready && self.state == .starting {
                        try? engine.start()
                        self.state = .listening
                    }
                    if said.committed != before {
                        // The newly finished piece.
                        let piece = String(said.committed.dropFirst(before.count)).trimmingCharacters(in: .whitespaces)
                        if !piece.isEmpty { self.onText?(piece) }
                    }
                    self.partial = said.partial
                    if let e = said.error { self.error = e }
                }
            } catch {
                if let self, self.state != .transcribing { self.error = socket.closeReason ?? error.localizedDescription }
            }
            self?.cleanUp()
        }
        engine.prepare()
    }

    // MARK: Recording

    private func startRecording() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("dictation-\(UUID().uuidString).m4a")
        let settings: [String: Any] = [
            AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: Self.rate, AVNumberOfChannelsKey: 1,
            AVEncoderAudioQualityKey: AVAudioQuality.medium.rawValue,
        ]
        let r = try AVAudioRecorder(url: url, settings: settings)
        guard r.record() else { throw GXError(status: 0, message: t("ios.dictation.noMic")) }
        recorder = r
        recording = url
        state = .listening
    }

    // MARK: Stop

    func stop(app: AppModel) {
        guard state == .listening else { return }
        state = .transcribing
        if socket != nil {
            // The sender says stop once the audio already heard has gone out.
            stopEngine()
            return
        }
        recorder?.stop()
        recorder = nil
        guard let url = recording, let org = app.org?.id else { return cleanUp() }
        Task {
            defer {
                try? FileManager.default.removeItem(at: url)
                cleanUp()
            }
            do {
                let tr = try await app.api.transcribe(org: org, file: url, contentType: "audio/mp4")
                if !tr.text.isEmpty { onText?(tr.text) }
            } catch {
                app.check(error)
                self.error = error.localizedDescription
            }
        }
    }

    /// Stops everything at once, without waiting for the last words (leaving the screen).
    func cancel() {
        reader?.cancel()
        sender?.cancel()
        socket?.close()
        recorder?.stop()
        if let r = recording { try? FileManager.default.removeItem(at: r) }
        cleanUp()
    }

    private func stopEngine() {
        engine?.inputNode.removeTap(onBus: 0)
        engine?.stop()
        engine = nil
        feed?.finish()
        feed = nil
    }

    private func cleanUp() {
        stopEngine()
        socket = nil
        reader = nil
        sender = nil
        recorder = nil
        recording = nil
        partial = ""
        state = .idle
        #if os(iOS)
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        #endif
    }
}

/// The microphone button of a message box; nothing when speech to text is off.
struct MicButton: View {
    let dictation: Dictation
    let onText: (String) -> Void
    @Environment(AppModel.self) private var app

    var body: some View {
        Group { button }
            .task(id: app.orgId) { await app.loadSpeech() }
            .onDisappear { dictation.cancel() }
    }

    @ViewBuilder var button: some View {
        if let cfg = app.speech, cfg.enabled {
            Button { dictation.toggle(app: app, live: cfg.live, onText: onText) } label: {
                Group {
                    switch dictation.state {
                    case .starting, .transcribing: ProgressView().controlSize(.small)
                    case .listening: Image(systemName: "mic.fill").foregroundStyle(GX.err).symbolEffect(.pulse)
                    case .idle: Image(systemName: "mic").foregroundStyle(GX.text2)
                    }
                }
                .font(.system(size: 17))
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(dictation.state == .starting || dictation.state == .transcribing)
            .accessibilityLabel(dictation.state == .listening ? t("chat.dictateStop") : t("chat.dictate"))
            .accessibilityIdentifier("dictate")
        }
    }
}

/// What the microphone hears, above the message box.
struct DictationStatus: View {
    let dictation: Dictation

    var body: some View {
        if dictation.state == .listening || dictation.state == .transcribing {
            HStack(spacing: 6) {
                Text(dictation.state == .transcribing ? t("chat.transcribing") : t("chat.listening")).foregroundStyle(GX.text3)
                if !dictation.partial.isEmpty { Text(dictation.partial).foregroundStyle(GX.text2).lineLimit(2) }
                Spacer(minLength: 0)
            }
            .font(.mono(11.5))
            .padding(.horizontal, 8)
        }
    }
}
