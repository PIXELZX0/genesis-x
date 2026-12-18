import Foundation

/// The `genesisx://` links widgets open the app with (CFBundleURLTypes in project.yml).
enum DeepLink: Equatable {
    case approvals
    case chat(session: String)
    /// A new chat with the agent.
    case ask(agent: String)
    case widgets
    case widget(String)
    /// A layout's `link` to a web page: the app hands it to the browser.
    case web(URL)

    static let scheme = "genesisx"

    var url: URL {
        switch self {
        case .approvals: URL(string: "genesisx://approvals")!
        case .chat(let id): URL(string: "genesisx://chat/\(id)")!
        case .ask(let id): URL(string: "genesisx://agents/\(id)/chat")!
        case .widgets: URL(string: "genesisx://widgets")!
        case .widget(let id): URL(string: "genesisx://widgets/\(id)")!
        case .web(let u): u
        }
    }

    init?(_ url: URL) {
        if url.scheme == "https" || url.scheme == "http" {
            self = .web(url)
            return
        }
        guard url.scheme == Self.scheme, let host = url.host() else { return nil }
        let parts = url.pathComponents.filter { $0 != "/" }
        switch (host, parts.count) {
        case ("approvals", _): self = .approvals
        case ("chat", 1): self = .chat(session: parts[0])
        case ("agents", 2) where parts[1] == "chat": self = .ask(agent: parts[0])
        case ("widgets", 0): self = .widgets
        case ("widgets", 1): self = .widget(parts[0])
        default: return nil
        }
    }

    /// Where a custom widget opens: its own `link` if it has one, else its page in the app.
    static func forWidget(id: String, link: String?) -> URL {
        if let link, let u = URL(string: link), let d = DeepLink(u) { return d.url }
        return DeepLink.widget(id).url
    }
}
