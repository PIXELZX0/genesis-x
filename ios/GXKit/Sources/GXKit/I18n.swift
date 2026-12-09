import Foundation

/// Translations. The panel's strings (web/src/i18n) are converted to JSON by
/// ios/scripts/gen-strings.mjs, together with the app's own (ios/strings/*.json), so the
/// app and the panel use the same words. English is the source of truth: a key missing
/// in another language falls back to it.
public enum L {
    public enum Lang: String, CaseIterable, Sendable {
        case en, ko

        public var label: String {
            switch self {
            case .en: return "English"
            case .ko: return "한국어"
            }
        }
    }

    nonisolated(unsafe) private static var dicts: [Lang: [String: String]] = [:]
    nonisolated(unsafe) private static var _current: Lang = detect()
    private static let lock = NSLock()
    public static let storageKey = "gx.lang"

    /// The language in use: the one chosen in the app, else the device's.
    public static var current: Lang {
        get { lock.withLock { _current } }
        set {
            lock.withLock { _current = newValue }
            UserDefaults.standard.set(newValue.rawValue, forKey: storageKey)
        }
    }

    /// Follow the device language again.
    public static func resetToSystem() {
        UserDefaults.standard.removeObject(forKey: storageKey)
        lock.withLock { _current = detect() }
    }

    public static var followsSystem: Bool { UserDefaults.standard.string(forKey: storageKey) == nil }

    static func detect() -> Lang {
        if let s = UserDefaults.standard.string(forKey: storageKey), let l = Lang(rawValue: s) { return l }
        return Locale.preferredLanguages.first?.lowercased().hasPrefix("ko") == true ? .ko : .en
    }

    public static var locale: Locale { Locale(identifier: current == .ko ? "ko_KR" : "en_US") }

    static func dict(_ l: Lang) -> [String: String] {
        lock.lock()
        defer { lock.unlock() }
        if let d = dicts[l] { return d }
        var d: [String: String] = [:]
        if let url = Bundle.module.url(forResource: l.rawValue, withExtension: "json", subdirectory: "strings"),
           let data = try? Data(contentsOf: url),
           let parsed = try? JSONDecoder().decode([String: String].self, from: data) {
            d = parsed
        }
        dicts[l] = d
        return d
    }

    public static func has(_ key: String) -> Bool { dict(.en)[key] != nil }

    static func fill(_ s: String, _ vars: [String: Any]) -> String {
        guard !vars.isEmpty, s.contains("{") else { return s }
        var out = ""
        var i = s.startIndex
        while i < s.endIndex {
            if s[i] == "{", let close = s[i...].firstIndex(of: "}") {
                let name = String(s[s.index(after: i)..<close])
                if !name.isEmpty, name.allSatisfy({ $0.isLetter || $0.isNumber || $0 == "_" }), let v = vars[name] {
                    out += "\(v)"
                    i = s.index(after: close)
                    continue
                }
            }
            out.append(s[i])
            i = s.index(after: i)
        }
        return out
    }

    /// The text for `key`, with `{name}` placeholders filled from `vars`.
    public static func t(_ key: String, _ vars: [String: Any] = [:]) -> String {
        fill(dict(current)[key] ?? dict(.en)[key] ?? key, vars)
    }

    /// Translates a value known only at runtime (a status from the server); unknown
    /// values show as they are.
    public static func tr(_ prefix: String, _ value: String, _ vars: [String: Any] = [:]) -> String {
        let k = "\(prefix).\(value)"
        if let s = dict(current)[k] ?? dict(.en)[k] { return fill(s, vars) }
        return value
    }
}

/// Shorthand for `L.t`.
public func t(_ key: String, _ vars: [String: Any] = [:]) -> String { L.t(key, vars) }
