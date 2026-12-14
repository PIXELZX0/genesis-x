import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// What the iPhone or iPad app can let agents use (servers from 0.8.0). Each is off until
/// the person turns it on in the app; the app tells the server which are on.
public enum DeviceService: String, CaseIterable, Codable, Hashable, Sendable {
    case calendar
    case reminders
    case location
    case contacts
    case music
    case health

    /// The tool agents call it with.
    public var tool: String { self == .music ? "apple_music" : rawValue }
}

/// `GET /api/orgs/{org}/devices`: the signed-in person's devices connected in the
/// organization, newest first.
public struct DeviceInfo: Codable, Hashable, Sendable, Identifiable {
    public let id: Int
    public let name: String
    public let model: String
    public let services: [String]
    public let connected_at: String
}

/// A call from an agent, sent over `/api/orgs/{org}/devices/connect`:
/// `{"type":"call","id":N,"service":…,"action":…,"args":{…}}`.
public struct DeviceCall: Sendable, Hashable {
    public let id: Int
    public let service: DeviceService?
    /// The service as the server named it, for an error when the app does not know it.
    public let serviceName: String
    public let action: String
    public let args: DeviceArgs

    public init?(_ message: JSONValue) {
        guard message["type"]?.string == "call", let id = message["id"]?.number else { return nil }
        self.id = Int(id)
        serviceName = message["service"]?.string ?? ""
        service = DeviceService(rawValue: serviceName)
        action = message["action"]?.string ?? ""
        args = DeviceArgs(message["args"]?.object ?? [:])
    }
}

/// What the app sends back over the device connection.
public enum DeviceMessage {
    /// Who the device is and what it shares; sent first, and again when that changes.
    public static func hello(name: String, model: String, services: [DeviceService]) -> String {
        let v: JSONValue = ["type": "hello", "name": .string(name), "model": .string(model),
                            "services": .array(services.map { .string($0.rawValue) })]
        return v.compactText
    }

    public static func result(_ id: Int, _ value: JSONValue) -> String {
        let v: JSONValue = ["type": "result", "id": .number(Double(id)), "result": value]
        return v.compactText
    }

    public static func error(_ id: Int, _ message: String) -> String {
        let v: JSONValue = ["type": "result", "id": .number(Double(id)), "error": .string(message)]
        return v.compactText
    }
}

/// An error the app reports to the agent, in words the agent can act on.
public struct DeviceError: Error, LocalizedError, Hashable, Sendable {
    public let message: String
    public init(_ message: String) { self.message = message }
    public var errorDescription: String? { message }
}

/// A call's arguments, read the way the tools' schemas describe them.
public struct DeviceArgs: Sendable, Hashable {
    public let raw: [String: JSONValue]

    public init(_ raw: [String: JSONValue]) { self.raw = raw }

    /// Whether the agent passed the key at all (null included: it clears a field).
    public func has(_ key: String) -> Bool { raw[key] != nil }

    public func isNull(_ key: String) -> Bool { raw[key]?.isNull ?? false }

    /// A non-empty string, trimmed.
    public func string(_ key: String) -> String? {
        guard let s = raw[key]?.string?.trimmingCharacters(in: .whitespacesAndNewlines), !s.isEmpty else { return nil }
        return s
    }

    public func require(_ key: String) throws -> String {
        guard let s = string(key) else { throw DeviceError("\(key) is required") }
        return s
    }

    public func double(_ key: String) -> Double? {
        if let n = raw[key]?.number { return n }
        return raw[key]?.string.flatMap { Double($0) }
    }

    public func int(_ key: String) -> Int? { double(key).map { Int($0) } }

    /// A limit between 1 and `max`, or the default.
    public func limit(default d: Int, max m: Int = 500) -> Int { Swift.min(Swift.max(int("limit") ?? d, 1), m) }

    public func bool(_ key: String) -> Bool? { raw[key]?.bool }

    public func strings(_ key: String) -> [String]? {
        raw[key]?.array.map { $0.compactMap(\.string) }
    }

    public func ints(_ key: String) -> [Int]? {
        raw[key]?.array.map { $0.compactMap { $0.number.map { Int($0) } } }
    }

    /// `[{label, value}]` lists (phones, emails).
    public func labelled(_ key: String) -> [(label: String?, value: String)]? {
        raw[key]?.array.map { items in
            items.compactMap { item in
                guard let v = item["value"]?.string?.trimmingCharacters(in: .whitespaces), !v.isEmpty else { return nil }
                return (item["label"]?.string, v)
            }
        }
    }

    /// A date or date-time argument; throws when it is there but cannot be read.
    public func date(_ key: String, in tz: TimeZone = .current) throws -> DeviceDates.Parsed? {
        guard let s = string(key) else { return nil }
        guard let p = DeviceDates.parse(s, in: tz) else {
            throw DeviceError("\(key) must be an ISO 8601 date-time like 2026-03-01T09:30:00+09:00, or a date YYYY-MM-DD; got \(s)")
        }
        return p
    }
}

/// Dates as the device tools read and write them.
public enum DeviceDates {
    public struct Parsed: Hashable, Sendable {
        public let date: Date
        /// Given as a day (YYYY-MM-DD): the start of that day in the phone's time zone.
        public let dateOnly: Bool
        /// The year, month and day, for dates without a time of day.
        public let components: DateComponents
    }

    /// Reads `2026-03-01T09:30:00+09:00`, `…Z`, with or without seconds and fractions,
    /// without an offset (then in `tz`), or a day `2026-03-01`.
    public static func parse(_ text: String, in tz: TimeZone = .current) -> Parsed? {
        let s = text.trimmingCharacters(in: .whitespaces).replacingOccurrences(of: " ", with: "T")
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = tz
        if s.count == 10, let d = day(s, cal) {
            return Parsed(date: d, dateOnly: true, components: cal.dateComponents([.year, .month, .day], from: d))
        }
        let iso = ISO8601DateFormatter()
        for opts: ISO8601DateFormatter.Options in [[.withInternetDateTime], [.withInternetDateTime, .withFractionalSeconds]] {
            iso.formatOptions = opts
            if let d = iso.date(from: s) { return Parsed(date: d, dateOnly: false, components: cal.dateComponents([.year, .month, .day, .hour, .minute, .second], from: d)) }
        }
        // Without an offset: the phone's time zone. Also with an offset but no seconds.
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.calendar = cal
        f.timeZone = tz
        for format in ["yyyy-MM-dd'T'HH:mm:ss", "yyyy-MM-dd'T'HH:mm", "yyyy-MM-dd'T'HH:mm:ss.SSS", "yyyy-MM-dd'T'HH:mmXXXXX"] {
            f.dateFormat = format
            if let d = f.date(from: s) { return Parsed(date: d, dateOnly: false, components: cal.dateComponents([.year, .month, .day, .hour, .minute, .second], from: d)) }
        }
        return nil
    }

    private static func day(_ s: String, _ cal: Calendar) -> Date? {
        let p = s.split(separator: "-")
        guard p.count == 3, let y = Int(p[0]), let m = Int(p[1]), let d = Int(p[2]) else { return nil }
        let c = DateComponents(year: y, month: m, day: d)
        guard c.isValidDate(in: cal) else { return nil }
        return cal.date(from: c)
    }

    /// `2026-03-01T09:30:00+09:00` in `tz`.
    public static func format(_ d: Date, in tz: TimeZone = .current) -> String {
        let f = ISO8601DateFormatter()
        f.timeZone = tz
        f.formatOptions = [.withInternetDateTime]
        return f.string(from: d)
    }

    /// `2026-03-01` in `tz`.
    public static func day(_ d: Date, in tz: TimeZone = .current) -> String {
        let f = ISO8601DateFormatter()
        f.timeZone = tz
        f.formatOptions = [.withFullDate]
        return f.string(from: d)
    }
}

public extension GXClient {
    /// The signed-in person's devices connected in the organization.
    func devices(org: ID) async throws -> [DeviceInfo] {
        try await get("/api/orgs/\(org)/devices")
    }

    /// The connection that lets agents use this device: see `DeviceCall` and `DeviceMessage`.
    func deviceSocket(org: ID) -> GXSocket {
        socket("/api/orgs/\(org)/devices/connect")
    }
}
