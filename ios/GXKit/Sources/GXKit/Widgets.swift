import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// A custom widget an agent made for the signed-in person (crates/gx-server/src/widgets.rs):
/// a layout in the widget format and the data its `{{bindings}}` read.
public struct CustomWidget: Codable, Hashable, Sendable, Identifiable {
    public struct Agent: Codable, Hashable, Sendable {
        public let id: ID
        public let name: String?
        public let character: String?
        public let character_color: String?
    }

    public struct Refresh: Codable, Hashable, Sendable {
        public struct Computer: Codable, Hashable, Sendable {
            public let id: ID
            public let name: String?
        }

        public let command: String
        /// nil while paused.
        public let every_minutes: Int?
        public let next_at: String?
        public let computer: Computer?
    }

    public let id: ID
    public let org_id: ID
    public let name: String
    public let description: String
    public let layout: JSONValue
    public let data: JSONValue
    public let agent: Agent?
    public let session_id: ID?
    public let refresh: Refresh?
    public let data_updated_at: String
    public let last_error: String?
    public let created_at: String
    public let updated_at: String

    /// The sizes it was made for, in the order the agent gave them.
    public var families: [WidgetFamilyName] { WidgetFamilyName.of(layout) }
}

/// The sizes of the widget format, by their names in layouts.
public enum WidgetFamilyName: String, Codable, Sendable, CaseIterable {
    case small, medium, large, extra_large, circular, rectangular, inline

    /// Width and height in points on an iPhone, as the guide gives them to agents.
    public var size: (width: Double, height: Double) {
        switch self {
        case .small: (158, 158)
        case .medium: (338, 158)
        case .large: (338, 354)
        case .extra_large: (715, 354)
        case .circular: (76, 76)
        case .rectangular: (172, 76)
        case .inline: (234, 22)
        }
    }

    /// On the Lock Screen, drawn in one tint over the wallpaper.
    public var isAccessory: Bool { [.circular, .rectangular, .inline].contains(self) }

    /// A layout's `families`; small, medium and large when it names none.
    public static func of(_ layout: JSONValue) -> [WidgetFamilyName] {
        let named = layout["families"]?.array?.compactMap { $0.string.flatMap(WidgetFamilyName.init(rawValue:)) } ?? []
        return named.isEmpty ? [.small, .medium, .large] : named
    }
}

/// What the Home Screen and Lock Screen widgets that are not custom show: one call.
public struct WidgetHome: Codable, Hashable, Sendable {
    public struct Approvals: Codable, Hashable, Sendable {
        public let count: Int
        public let items: [Item]
    }

    public struct Item: Codable, Hashable, Sendable, Identifiable {
        public let id: ID
        public let agent: String?
        public let character: String?
        public let character_color: String?
        /// "bash · rm -rf ./build"
        public let summary: String
        public let kind: String?
        public let session_id: ID?
        public let created_at: String?
    }

    public struct Agent: Codable, Hashable, Sendable, Identifiable {
        public struct Chat: Codable, Hashable, Sendable {
            public let id: ID
            public let title: String?
            public let updated_at: String?
        }

        public let id: ID
        public let name: String
        public let description: String?
        public let character: String?
        public let character_color: String?
        public let working: Bool
        public let last_chat: Chat?
    }

    public let org: String
    public let approvals: Approvals
    public let agents: [Agent]
    public let widgets: Int
}

public extension GXClient {
    /// The signed-in person's custom widgets in the organization.
    func widgets(org: ID) async throws -> [CustomWidget] { try await get("/api/orgs/\(org)/widgets") }

    func widget(_ id: ID) async throws -> CustomWidget { try await get("/api/widgets/\(id)") }

    func widgetHome(org: ID) async throws -> WidgetHome { try await get("/api/orgs/\(org)/widgets/home") }

    /// Runs its refresh command now and returns it with the new data.
    @discardableResult
    func refreshWidget(_ id: ID) async throws -> CustomWidget { try await post("/api/widgets/\(id)/refresh") }

    /// Renames it.
    @discardableResult
    func renameWidget(_ id: ID, name: String) async throws -> CustomWidget { try await patch("/api/widgets/\(id)", ["name": name]) }

    /// How often its refresh command runs; nil pauses it.
    @discardableResult
    func setWidgetRefresh(_ id: ID, everyMinutes: Int?) async throws -> CustomWidget {
        try await patch("/api/widgets/\(id)", ["every_minutes": everyMinutes.map { JSONValue.number(Double($0)) } ?? .null] as JSONValue)
    }

    func deleteWidget(_ id: ID) async throws { _ = try await send("DELETE", "/api/widgets/\(id)") }
}

/// The parts of the widget format every renderer shares: bindings, conditions, numbers and dates.
/// The SwiftUI renderer is ios/Shared/Widgets/WidgetRenderer.swift; the panel's is
/// web/src/components/widget/Widget.tsx.
public enum WidgetTemplate {
    /// The value at a dotted path: `city`, `hourly.0`, `item.name`.
    public static func lookup(_ data: JSONValue, _ path: String) -> JSONValue? {
        var v: JSONValue? = data
        for part in path.split(separator: ".", omittingEmptySubsequences: false).map(String.init) {
            switch v {
            case .array(let a)?:
                guard let i = Int(part), a.indices.contains(i) else { return nil }
                v = a[i]
            case .object(let o)?:
                v = o[part]
            default:
                return nil
            }
        }
        return v
    }

    private static let binding = try! NSRegularExpression(pattern: #"\{\{\s*([A-Za-z0-9_.-]+)\s*\}\}"#)

    /// The path of a string that is one binding and nothing else.
    public static func whole(_ s: String) -> String? {
        let t = s.trimmingCharacters(in: .whitespaces)
        let r = NSRange(t.startIndex..., in: t)
        guard let m = binding.firstMatch(in: t, range: r), m.range == r, let p = Range(m.range(at: 1), in: t) else { return nil }
        return String(t[p])
    }

    /// A value with its bindings filled in. A string that is one binding keeps the value's
    /// type, so `"{{hourly}}"` gives the array.
    public static func resolve(_ v: JSONValue?, _ scope: JSONValue) -> JSONValue? {
        guard case .string(let s)? = v else { return v }
        if let p = whole(s) { return lookup(scope, p) }
        return .string(fill(s, scope))
    }

    /// A string with each binding replaced by its value's text; a missing value is empty.
    public static func fill(_ s: String, _ scope: JSONValue) -> String {
        let ns = NSString(string: s)
        var out = "", last = 0
        for m in binding.matches(in: s, range: NSRange(location: 0, length: ns.length)) {
            out += ns.substring(with: NSRange(location: last, length: m.range.location - last))
            out += text(lookup(scope, ns.substring(with: m.range(at: 1))))
            last = m.range.location + m.range.length
        }
        return out + ns.substring(from: last)
    }

    /// How a value reads in a text node.
    public static func text(_ v: JSONValue?) -> String {
        switch v {
        case nil, .null?: ""
        case let v?: v.display
        }
    }

    /// Whether `if` shows the node: everything but nothing, null, false, 0, "" and [].
    public static func truthy(_ v: JSONValue?) -> Bool {
        switch v {
        case nil, .null?: false
        case .bool(let b)?: b
        case .number(let n)?: n != 0
        case .string(let s)?: !s.isEmpty
        case .array(let a)?: !a.isEmpty
        case .object?: true
        }
    }

    public static func number(_ v: JSONValue?) -> Double? {
        switch v {
        case .number(let n)?: n.isFinite ? n : nil
        case .string(let s)?: Double(s.trimmingCharacters(in: .whitespaces))
        default: nil
        }
    }

    /// How full a gauge or progress bar is, 0 to 1.
    public static func fraction(value: JSONValue?, min lo: Double = 0, max hi: Double = 1) -> Double {
        guard let v = number(value), hi != lo else { return 0 }
        return Swift.min(1, Swift.max(0, (v - lo) / (hi - lo)))
    }

    /// The node drawn for a family: the layout's own for it, or `body`.
    public static func body(_ layout: JSONValue, _ family: WidgetFamilyName) -> JSONValue? {
        layout[family.rawValue] ?? layout["body"]
    }

    /// An ISO 8601 time, with or without fractional seconds, or a date alone.
    public static func date(_ v: JSONValue?) -> Date? {
        if let n = v?.number { return Date(timeIntervalSince1970: n > 1e11 ? n / 1000 : n) }
        guard let s = v?.string else { return nil }
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = f.date(from: s) { return d }
        f.formatOptions = [.withInternetDateTime]
        if let d = f.date(from: s) { return d }
        f.formatOptions = [.withFullDate]
        return f.date(from: s)
    }

    /// The colours of the format; `accent` is the layout's tint.
    public static let colors: [String: String] = [
        "primary": "#FAFAFA", "secondary": "#A3A3A3", "tertiary": "#6B6B6B", "green": "#22C55E", "red": "#EF4444",
        "orange": "#F97316", "yellow": "#EAB308", "blue": "#3B82F6", "purple": "#A855F7", "pink": "#EC4899", "teal": "#14B8A6",
    ]

    /// `#rrggbb` or `#rrggbbaa` for a colour name or hex value; nil for one it does not know.
    public static func hex(_ name: String, tint: String?) -> String? {
        if name == "accent" { return tint.flatMap { hex($0, tint: nil) } ?? colors["primary"] }
        if let c = colors[name] { return c }
        let ok = name.hasPrefix("#") && (name.count == 7 || name.count == 9) && name.dropFirst().allSatisfy(\.isHexDigit)
        return ok ? name : nil
    }

    /// Red, green, blue and alpha of `#rrggbb` or `#rrggbbaa`, 0 to 1.
    public static func rgba(_ hex: String) -> (Double, Double, Double, Double)? {
        guard hex.hasPrefix("#"), let v = UInt64(hex.dropFirst(), radix: 16) else { return nil }
        switch hex.count {
        case 7: return (Double((v >> 16) & 255) / 255, Double((v >> 8) & 255) / 255, Double(v & 255) / 255, 1)
        case 9: return (Double((v >> 24) & 255) / 255, Double((v >> 16) & 255) / 255, Double((v >> 8) & 255) / 255, Double(v & 255) / 255)
        default: return nil
        }
    }
}
