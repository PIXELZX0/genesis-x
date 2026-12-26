import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// `GET /api/orgs/{org}/speech`: the organization's speech-to-text model (servers from
/// 0.7.5). Every member reads `enabled` and `live`; the rest is for admins.
public struct SpeechConfig: Codable, Hashable, Sendable {
    public struct ProviderRef: Codable, Hashable, Sendable {
        public let id: ID
        public let name: String?
        public let kind: String?
    }

    public struct Defaults: Codable, Hashable, Sendable {
        public let model: String?
        public let live_model: String?
    }

    /// The voice replies are read in, and agents speak in (servers from 1.1.1).
    public struct Voice: Codable, Hashable, Sendable {
        public let enabled: Bool
    }

    public let enabled: Bool
    public let voice: Voice?
    public var canSpeak: Bool { voice?.enabled ?? false }
    /// Whether the provider transcribes as people speak (ElevenLabs, OpenAI, Gemini).
    public let live: Bool
    public let credential_id: ID?
    public let model: String?
    public let live_model: String?
    public let language: String?
    public let provider: ProviderRef?
    public let defaults: [String: Defaults]?
    public let sample_rates: [Int]?

    public init(enabled: Bool, live: Bool) {
        self.enabled = enabled
        self.live = live
        credential_id = nil
        model = nil
        live_model = nil
        language = nil
        provider = nil
        defaults = nil
        sample_rates = nil
        voice = nil
    }

    /// The setting of a server without speech to text.
    public static let off = SpeechConfig(enabled: false, live: false)
}

/// What a recording said.
public struct Transcript: Codable, Hashable, Sendable {
    public let text: String
    public let language: String?
}

/// The text of a live dictation: what is final, plus the segment being spoken, which
/// the next partial replaces. Feed it the messages of `/api/orgs/{org}/speech/live`.
public struct LiveDictation: Hashable, Sendable {
    /// Finished segments, joined with spaces.
    public private(set) var committed = ""
    /// The segment being spoken now.
    public private(set) var partial = ""
    public private(set) var ready = false
    public private(set) var error: String?

    public init() {}

    /// Everything heard so far.
    public var text: String { Self.join(committed, partial) }

    /// Applies one message from the server.
    public mutating func apply(_ message: JSONValue) {
        switch message["type"]?.string {
        case "ready":
            ready = true
        case "partial":
            partial = message["text"]?.string ?? ""
        case "final":
            committed = Self.join(committed, message["text"]?.string ?? "")
            partial = ""
        case "error":
            error = message["error"]?.string ?? "speech to text failed"
        default:
            break
        }
    }

    /// Applies one message from the server, as it arrived on the socket.
    public mutating func apply(text: String) {
        if let v = try? JSONDecoder().decode(JSONValue.self, from: Data(text.utf8)) { apply(v) }
    }

    /// Joins two pieces of dictated text: one space between, none around.
    public static func join(_ a: String, _ b: String) -> String {
        let a = a.trimmingCharacters(in: .whitespacesAndNewlines), b = b.trimmingCharacters(in: .whitespacesAndNewlines)
        if a.isEmpty { return b }
        if b.isEmpty { return a }
        return a + " " + b
    }
}

/// Converts audio to what live dictation takes: 16-bit little-endian mono PCM.
public enum PCM {
    /// Float samples in -1...1 as 16-bit little-endian bytes.
    public static func int16(_ samples: [Float]) -> Data {
        var d = Data(capacity: samples.count * 2)
        for s in samples {
            let v = Int16(max(-1, min(1, s)) * Float(Int16.max))
            d.append(UInt8(truncatingIfNeeded: v))
            d.append(UInt8(truncatingIfNeeded: v >> 8))
        }
        return d
    }

    /// Resamples mono audio from `from` Hz to `to` Hz by linear interpolation; good
    /// enough for speech, which carries little above 4 kHz.
    public static func resample(_ samples: [Float], from: Double, to: Double) -> [Float] {
        guard from != to, !samples.isEmpty, from > 0, to > 0 else { return samples }
        let ratio = from / to
        let n = Int((Double(samples.count) / ratio).rounded(.down))
        var out = [Float](repeating: 0, count: n)
        for i in 0..<n {
            let x = Double(i) * ratio
            let j = Int(x)
            let f = Float(x - Double(j))
            let a = samples[j], b = samples[min(j + 1, samples.count - 1)]
            out[i] = a + (b - a) * f
        }
        return out
    }
}

public extension GXClient {
    /// The providers agents can run on (not Voyage AI or ElevenLabs).
    func chatProviders(org: ID) async throws -> [Provider] {
        (try await get("/api/orgs/\(org)/providers") as [Provider]).filter(\.canChat)
    }

    /// The organization's speech-to-text setting; `.off` on servers before 0.7.5.
    func speechConfig(org: ID) async throws -> SpeechConfig {
        do {
            return try await get("/api/orgs/\(org)/speech")
        } catch let e as GXError where e.status == 404 || e.status == 405 {
            return .off
        }
    }

    /// Transcribes a recording (an `.m4a` from the microphone, for instance).
    func transcribe(org: ID, audio: Data, contentType: String, language: String? = nil) async throws -> Transcript {
        try await upload("/api/orgs/\(org)/speech/transcribe", query: ["language": language], data: audio, contentType: contentType)
    }

    /// Transcribes a recording on disk without reading it into memory.
    func transcribe(org: ID, file: URL, contentType: String, language: String? = nil) async throws -> Transcript {
        try await upload("/api/orgs/\(org)/speech/transcribe", query: ["language": language], file: file, contentType: contentType)
    }

    /// The audio of `text` in the organization's voice.
    func synthesize(org: ID, text: String) async throws -> Data {
        var req = makeRequest("POST", "/api/orgs/\(org)/speech/synthesize", query: [:], body: try JSONEncoder().encode(["text": text]))
        // A long reply takes a while to speak.
        req.timeoutInterval = 600
        let (d, resp) = try await perform(req)
        guard (200..<300).contains(resp.statusCode) else { throw Self.error(resp.statusCode, d) }
        return d
    }

    /// Opens live dictation. Send 16-bit little-endian mono PCM at `sampleRate` as data
    /// messages, `{"type":"commit"}` to end a segment, `{"type":"stop"}` to finish; read
    /// the answers into a `LiveDictation`.
    func liveDictation(org: ID, sampleRate: Int = 16000, language: String? = nil) -> GXSocket {
        socket("/api/orgs/\(org)/speech/live", query: ["sample_rate": String(sampleRate), "language": language])
    }
}

public extension GXSocket {
    /// Ends the current segment of a live dictation.
    func commitDictation() async throws { try await send(text: #"{"type":"commit"}"#) }
    /// Finishes a live dictation; the last segment arrives before the server closes.
    func stopDictation() async throws { try await send(text: #"{"type":"stop"}"#) }
}

/// What the iPhone gives its watch so the watch app can use the same server and
/// sign-in (through WatchConnectivity; the watch keeps it in its own keychain).
public struct WatchLink: Codable, Hashable, Sendable {
    public let server: URL
    public let auth: GXAuth
    public let orgId: ID?
    /// "yuchan · Acme".
    public let label: String?

    public init(server: URL, auth: GXAuth, orgId: ID?, label: String?) {
        self.server = server
        self.auth = auth
        self.orgId = orgId
        self.label = label
    }

    /// The key of the application context entry that carries it.
    public static let contextKey = "gx.link"

    public func encoded() -> Data? { try? JSONEncoder().encode(self) }
    public static func decode(_ data: Data?) -> WatchLink? { data.flatMap { try? JSONDecoder().decode(WatchLink.self, from: $0) } }
}
