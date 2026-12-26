import AVFoundation
import GXKit
import SwiftUI

/// Plays speech, one thing at a time: replies read aloud and voice messages.
@MainActor @Observable
final class Speaker {
    static let shared = Speaker()

    private(set) var key: String?
    private(set) var loading = false
    private(set) var playing = false
    private(set) var position: TimeInterval = 0
    private(set) var duration: TimeInterval = 0
    private(set) var failed: (key: String, message: String)?
    @ObservationIgnored private var player: AVAudioPlayer?
    @ObservationIgnored private var ticker: Task<Void, Never>?

    /// Whether this file is one `AVAudioPlayer` reads (it has no Ogg).
    static func plays(_ type: String) -> Bool {
        ["audio/mpeg", "audio/mp3", "audio/mp4", "audio/x-m4a", "audio/m4a", "audio/aac", "audio/wav", "audio/x-wav", "audio/flac"].contains(type)
    }

    func stop() {
        ticker?.cancel()
        ticker = nil
        #if os(iOS)
        if player != nil { try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation) }
        #endif
        player?.stop()
        player = nil
        key = nil
        loading = false
        playing = false
        position = 0
        duration = 0
    }

    /// Plays what `load` gets, or pauses and resumes it when it is already on.
    func toggle(_ what: String, load: () async throws -> Data) async {
        if key == what {
            guard let player else { return stop() }
            if player.isPlaying { player.pause() } else { player.play() }
            playing = player.isPlaying
            return
        }
        stop()
        failed = nil
        key = what
        loading = true
        do {
            let data = try await load()
            // Something else was started, or this was stopped, while it loaded.
            guard key == what, player == nil else { return }
            #if os(iOS)
            try AVAudioSession.sharedInstance().setCategory(.playback, mode: .spokenAudio)
            try AVAudioSession.sharedInstance().setActive(true)
            #endif
            let p = try AVAudioPlayer(data: data)
            guard p.play() else { throw GXError(status: 0, message: t("chat.listenFailed", ["error": ""])) }
            player = p
            loading = false
            playing = true
            duration = p.duration
            follow()
        } catch {
            guard key == what else { return }
            stop()
            failed = (what, error.localizedDescription)
        }
    }

    /// Keeps the progress current, and lets go of the player when it is done.
    private func follow() {
        ticker = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 200_000_000)
                guard !Task.isCancelled, let self, let player = self.player else { return }
                if self.playing {
                    if !player.isPlaying { return self.stop() }
                    self.position = player.currentTime
                }
            }
        }
    }
}

/// The read-aloud button under a reply.
struct ListenButton: View {
    let id: String
    let text: String
    var compact = true
    @Environment(AppModel.self) private var app

    var body: some View {
        if app.speech?.canSpeak == true, !text.isEmpty, let org = app.org?.id {
            let speaker = Speaker.shared
            let key = "reply/\(id)"
            let mine = speaker.key == key
            Button {
                Task {
                    if mine { speaker.stop() } else { await speaker.toggle(key) { try await app.api.synthesize(org: org, text: text) } }
                }
            } label: {
                if mine && speaker.loading { ProgressView().controlSize(.mini).tint(GX.text2) }
                else { Image(systemName: mine ? "stop.circle" : "speaker.wave.2") }
            }
            .accessibilityLabel(t(mine ? "chat.stopListening" : "chat.listen"))
            if let f = speaker.failed, f.key == key {
                Image(systemName: "exclamationmark.triangle").foregroundStyle(GX.warn)
                    .accessibilityLabel(t("chat.listenFailed", ["error": f.message]))
            }
        }
    }
}

/// A voice message or other audio file: play it where it is.
struct AudioCard: View {
    let file: FileRef
    @Environment(AppModel.self) private var app

    var body: some View {
        let speaker = Speaker.shared
        let key = "file/\(file.id)"
        let mine = speaker.key == key
        let on = mine && speaker.playing
        HStack(spacing: 10) {
            Button {
                Task { await speaker.toggle(key) { try Data(contentsOf: try await localCopy(of: file, app: app)) } }
            } label: {
                Group {
                    if mine && speaker.loading { ProgressView().controlSize(.small).tint(GX.text2) }
                    else { Image(systemName: on ? "pause.fill" : "play.fill").font(.system(size: 15)).foregroundStyle(GX.text1) }
                }
                .frame(width: 40, height: 40)
                .background(Circle().fill(GX.surface))
                .contentShape(Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(t(on ? "chat.pause" : "chat.play"))
            VStack(alignment: .leading, spacing: 5) {
                Text(file.name).font(.gx(14, .medium)).foregroundStyle(GX.text1).lineLimit(1)
                Text(speaker.failed.flatMap { $0.key == key ? $0.message : nil }
                     ?? (mine && speaker.duration > 0 ? "\(clock(speaker.position)) / \(clock(speaker.duration))" : t("chat.voiceMessage")))
                    .font(.mono(11.5)).foregroundStyle(GX.text3).lineLimit(1)
                ProgressView(value: mine && speaker.duration > 0 ? min(1, speaker.position / speaker.duration) : 0).tint(GX.text1)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 10)
        .background(GX.surface.opacity(0.6))
        .clipShape(RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(GX.borderStrong, lineWidth: 1))
    }

    private func clock(_ s: TimeInterval) -> String { String(format: "%d:%02d", Int(s) / 60, Int(s) % 60) }
}
