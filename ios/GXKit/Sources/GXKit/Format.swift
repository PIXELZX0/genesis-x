import Foundation

/// Times, sizes and counts as the panel shows them (ports of web/src/format.ts).
public enum Fmt {
    /// Parses the server's RFC 3339 timestamps, with any number of fractional digits.
    public static func date(_ iso: String?) -> Date? {
        guard var s = iso, !s.isEmpty else { return nil }
        // Drop fractional seconds: ISO8601DateFormatter only takes exactly three digits.
        if let dot = s.firstIndex(of: "."), let end = s[dot...].firstIndex(where: { !$0.isNumber && $0 != "." }) {
            s.removeSubrange(dot..<end)
        }
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f.date(from: s)
    }

    static func secondsSince(_ iso: String?, now: Date) -> Double? {
        date(iso).map { now.timeIntervalSince($0) }
    }

    public static func ago(_ iso: String?, now: Date = Date()) -> String {
        guard let s0 = secondsSince(iso, now: now) else { return "—" }
        let s = max(0, s0)
        if s < 60 { return L.t("time.s", ["n": Int(s)]) }
        if s < 3600 { return L.t("time.m", ["n": Int(s / 60)]) }
        if s < 86400 { return L.t("time.h", ["n": Int(s / 3600)]) }
        return L.t("time.d", ["n": Int(s / 86400)])
    }

    public static func until(_ iso: String?, now: Date = Date()) -> String {
        guard let d = date(iso) else { return "—" }
        let s = d.timeIntervalSince(now)
        if s <= 0 { return L.t("time.now") }
        if s < 3600 { return L.t("time.inM", ["n": Int((s / 60).rounded(.up))]) }
        if s < 86400 { return L.t("time.inHM", ["h": Int(s / 3600), "m": Int(s.truncatingRemainder(dividingBy: 3600) / 60)]) }
        return L.t("time.inD", ["n": Int(s / 86400)])
    }

    /// "09:41" today, "Yesterday", otherwise "Dec 7".
    public static func clock(_ iso: String?, now: Date = Date()) -> String {
        guard let d = date(iso) else { return "—" }
        var cal = Calendar.current
        cal.locale = L.locale
        if cal.isDate(d, inSameDayAs: now) {
            let f = DateFormatter()
            f.locale = L.locale
            f.dateFormat = "HH:mm"
            return f.string(from: d)
        }
        if let y = cal.date(byAdding: .day, value: -1, to: now), cal.isDate(d, inSameDayAs: y) { return L.t("time.yesterday") }
        let f = DateFormatter()
        f.locale = L.locale
        f.setLocalizedDateFormatFromTemplate("MMMd")
        return f.string(from: d)
    }

    public static func dateTime(_ iso: String?) -> String {
        guard let d = date(iso) else { return "—" }
        let f = DateFormatter()
        f.locale = L.locale
        f.setLocalizedDateFormatFromTemplate("MMMd HH:mm:ss")
        return f.string(from: d)
    }

    /// 1234 → "1.2K", 1240000 → "1.24M".
    public static func compact(_ n: Int) -> String {
        let d = Double(n)
        if d >= 1e6 { return trim(String(format: "%.2f", d / 1e6)) + "M" }
        if d >= 1e3 {
            let s = String(format: "%.1f", d / 1e3)
            return (s.hasSuffix(".0") ? String(s.dropLast(2)) : s) + "K"
        }
        return String(n)
    }

    private static func trim(_ s: String) -> String {
        guard s.contains(".") else { return s }
        var t = s
        while t.hasSuffix("0") { t.removeLast() }
        if t.hasSuffix(".") { t.removeLast() }
        return t
    }

    /// Megabytes as "512 MB" or "8 GB".
    public static func mem(_ mb: Int) -> String {
        mb >= 1024 ? trim(String(format: "%.1f", Double(mb) / 1024)) + " GB" : "\(mb) MB"
    }

    public static func bytes(_ b: Int) -> String {
        if b < 1024 { return "\(b) B" }
        if b < 1024 * 1024 { return "\(Int((Double(b) / 1024).rounded())) KB" }
        if b < 1024 * 1024 * 1024 { return trim(String(format: "%.1f", Double(b) / 1048576)) + " MB" }
        return trim(String(format: "%.1f", Double(b) / 1073741824)) + " GB"
    }

    public static func duration(_ ms: Int?) -> String {
        guard let ms else { return "" }
        if ms < 60000 { return String(format: "%.1fs", Double(ms) / 1000) }
        return L.t("time.minSec", ["m": ms / 60000, "s": Int((Double(ms % 60000) / 1000).rounded())])
    }

    /// Percent with no decimals: 0.913 → "91%".
    public static func percent(_ x: Double) -> String { "\(Int((x * 100).rounded()))%" }

    public static func number(_ n: Int) -> String {
        let f = NumberFormatter()
        f.numberStyle = .decimal
        f.locale = L.locale
        return f.string(from: NSNumber(value: n)) ?? String(n)
    }

    /// The image name without registry and tag noise, as the panel shows it.
    public static func shortImage(_ image: String?, default def: String?) -> String {
        let full = image ?? def ?? ""
        return full.split(separator: "/").last.map(String.init) ?? full
    }
}

/// Where a run stands, in words ("Working", "Needs approval").
public func runState(_ status: String) -> String {
    L.has("run.\(status)") ? L.tr("run", status) : L.tr("status", status)
}

/// What the agent wants, as the question the person answers ("Send this email?").
public func approvalQuestion(_ a: Approval) -> String {
    if a.asksPerson || a.isQuestion { return L.tr("human.needs", a.kind ?? "") }
    if L.has("approval.ask.\(a.tool)") { return L.tr("approval.ask", a.tool) }
    return t("approval.ask", ["tool": a.tool.hasPrefix("mcp__") ? String(a.tool.dropFirst(5)) : a.tool])
}

/// The code a call would run, when that is all there is to it.
public func callCode(_ tool: String, _ input: [String: JSONValue]) -> String? {
    switch tool {
    case "bash": return input["command"]?.string
    case "script": return input["code"]?.string
    default: return nil
    }
}

/// Everything a call would do, as named fields: who and what come first, the long text
/// last. Empty ones are left out; nothing is cut off.
public func callFields(_ input: [String: JSONValue]) -> [(name: String, value: String)] {
    let first = ["to", "cc", "bcc", "subject", "name", "path", "url", "action"]
    func rank(_ k: String) -> Int { first.firstIndex(of: k) ?? (k == "body" || k == "content" ? 99 : 50) }
    func words(_ v: JSONValue) -> String {
        if v.isNull { return "" }
        if let a = v.array { return a.contains { $0.array != nil || $0.object != nil } ? v.compactText : a.map(\.display).joined(separator: ", ") }
        if let o = v.object { return o.isEmpty ? "" : v.compactText }
        return v.display
    }
    return input.map { (name: $0.key, value: words($0.value)) }
        .filter { !$0.value.isEmpty }
        .sorted { (rank($0.name), $0.name) < (rank($1.name), $1.name) }
}

/// One line saying what a tool call does, for headers and lists (port of web/src/toolSummary.ts).
public func toolSummary(_ name: String, _ input: [String: JSONValue]) -> String {
    func s(_ k: String) -> String { input[k]?.string ?? "" }
    func join(_ parts: [String], _ sep: String = " ") -> String { parts.filter { !$0.isEmpty }.joined(separator: sep) }
    switch name {
    case "bash": return s("command")
    case "mcp": return join([s("command"), input["args"].map { $0.compactText } ?? ""])
    case "memory": return join([s("action"), s("name").isEmpty ? s("query") : s("name")])
    case "long_term_memory": return s("action")
    case "session_history": return join([s("action"), s("query").isEmpty ? s("session_id") : s("query")])
    case "read_file", "write_file", "edit_file": return s("path")
    case "send_email":
        let to = ["to", "cc", "bcc"].flatMap { input[$0]?.array?.compactMap(\.string) ?? [] }
        return join([to.joined(separator: ", "), s("subject")], " · ")
    case "read_email":
        let filter = [s("from"), s("subject"), s("text")].first { !$0.isEmpty } ?? ""
        return join([s("action").isEmpty ? "list" : s("action"), s("folder"), input["uid"]?.number.map { String(Int($0)) } ?? "", filter,
                     input["unread"]?.bool == true ? "unread" : ""])
    case "create_computer", "destroy_computer": return s("name").isEmpty ? s("computer") : s("name")
    case "glob", "grep": return s("pattern")
    case "browser", "computer":
        var target = s("url")
        if target.isEmpty { target = s("selector") }
        if target.isEmpty { target = s("text") }
        if target.isEmpty { target = s("keys") }
        if target.isEmpty, let x = input["x"], !x.isNull { target = "\(x.display),\(input["y"]?.display ?? "")" }
        return join([s("action"), target])
    case "delegate_task": return s("task")
    case "skill": return s("name")
    case "ask_user": return join(AskedQuestion.all(in: input).map(\.question), " · ")
    case "update_plan":
        let steps = input["steps"]?.array ?? []
        let done = steps.filter { $0["status"]?.string == "done" }.count
        return join([s("goal"), steps.isEmpty ? "" : "\(done)/\(steps.count)"], " · ")
    default: return ""
    }
}
