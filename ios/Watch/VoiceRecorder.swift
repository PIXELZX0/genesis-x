import AVFoundation
import Foundation
import GXKit

/// Records what someone says on the watch and has the server transcribe it with the
/// organization's model (ElevenLabs Scribe, for instance). The watch sends a recording
/// rather than streaming: watchOS keeps WebSockets for audio-streaming apps.
@Observable @MainActor
final class VoiceRecorder {
    enum State: Equatable { case idle, recording, transcribing }

    private(set) var state: State = .idle
    private(set) var started: Date?
    var error: String?
    private var recorder: AVAudioRecorder?
    private var file: URL?

    /// Starts recording; false (with `error`) when the microphone is not allowed.
    func start() async -> Bool {
        error = nil
        guard await AVAudioApplication.requestRecordPermission() else {
            error = t("ios.dictation.denied")
            return false
        }
        do {
            let s = AVAudioSession.sharedInstance()
            try s.setCategory(.record, mode: .default)
            try s.setActive(true)
            let url = FileManager.default.temporaryDirectory.appendingPathComponent("voice-\(UUID().uuidString).m4a")
            let r = try AVAudioRecorder(url: url, settings: [
                AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 16000.0, AVNumberOfChannelsKey: 1,
                AVEncoderAudioQualityKey: AVAudioQuality.medium.rawValue,
            ])
            guard r.record() else { throw GXError(status: 0, message: t("ios.dictation.noMic")) }
            recorder = r
            file = url
            started = Date()
            state = .recording
            return true
        } catch {
            self.error = error.localizedDescription
            finish()
            return false
        }
    }

    /// Stops recording and returns what was said; nil when nothing was heard or it failed.
    func stop(api: GXClient, org: ID, language: String? = nil) async -> String? {
        guard state == .recording, let url = file else { return nil }
        recorder?.stop()
        recorder = nil
        state = .transcribing
        defer {
            try? FileManager.default.removeItem(at: url)
            finish()
        }
        do {
            let heard = try await api.transcribe(org: org, file: url, contentType: "audio/mp4", language: language)
            let text = heard.text.trimmingCharacters(in: .whitespacesAndNewlines)
            return text.isEmpty ? nil : text
        } catch {
            self.error = error.localizedDescription
            return nil
        }
    }

    func cancel() {
        recorder?.stop()
        if let f = file { try? FileManager.default.removeItem(at: f) }
        finish()
    }

    private func finish() {
        recorder = nil
        file = nil
        started = nil
        state = .idle
        try? AVAudioSession.sharedInstance().setActive(false)
    }
}
