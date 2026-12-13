import Foundation
import GXKit
#if os(iOS)
import WatchConnectivity
#endif

/// Gives the Apple Watch app the server and organization the iPhone is on, with a
/// sign-in of its own (`/api/auth/device-session`), so the watch needs no typing.
/// Signing out on the iPhone signs the watch out too. Nothing on the Mac.
@MainActor
final class WatchBridge: NSObject {
    static let shared = WatchBridge()

    #if os(iOS)
    private weak var app: AppModel?
    private let sentKey = "gx.watch.sent"
    /// The watch's sign-in lasts 14 days; a fresh one goes over after a week.
    private let refreshAfter: TimeInterval = 7 * 86400

    private var session: WCSession? { WCSession.isSupported() ? WCSession.default : nil }

    /// Called when the iPhone signs in, launches signed in, or changes organization.
    func update(_ app: AppModel) {
        self.app = app
        guard let s = session else { return }
        if s.delegate == nil {
            s.delegate = self
            s.activate()
            return  // `activationDidComplete` sends the link.
        }
        Task { await send(force: false) }
    }

    func signedOut() {
        UserDefaults.standard.removeObject(forKey: sentKey)
        guard let s = session, s.activationState == .activated, s.isPaired, s.isWatchAppInstalled else { return }
        try? s.updateApplicationContext([WatchLink.contextKey: Data(), "signedOutAt": Date().timeIntervalSince1970])
    }

    /// What was last sent: which server, organization and when.
    private struct Sent: Codable {
        let server: URL
        let orgId: String?
        let at: Date
    }

    private func send(force: Bool) async {
        guard let s = session, s.activationState == .activated, s.isPaired, s.isWatchAppInstalled,
              let app, let link = await makeLink(app, force: force) else { return }
        guard let data = link.encoded() else { return }
        do {
            try s.updateApplicationContext([WatchLink.contextKey: data])
            if let d = try? JSONEncoder().encode(Sent(server: link.server, orgId: link.orgId, at: Date())) {
                UserDefaults.standard.set(d, forKey: sentKey)
            }
        } catch {
            // The watch gets it the next time the iPhone app runs.
        }
    }

    /// A new sign-in for the watch, unless the watch already has a fresh one for the
    /// same server and organization.
    private func makeLink(_ app: AppModel, force: Bool) async -> WatchLink? {
        guard app.phase == .ready, let server = app.current, let c = app.client else { return nil }
        if !force, let d = UserDefaults.standard.data(forKey: sentKey), let sent = try? JSONDecoder().decode(Sent.self, from: d),
           sent.server == server.url, sent.orgId == app.orgId, Date().timeIntervalSince(sent.at) < refreshAfter {
            return nil
        }
        let auth: GXAuth
        switch c.auth {
        case .session?:
            struct R: Decodable { let token: String }
            guard let r: R = try? await c.post("/api/auth/device-session", ["device": "Apple Watch"]) else { return nil }
            auth = .session(r.token)
        case .apiKey(let key)?:
            // Someone who signed in with an API key gives the watch the same key.
            auth = .apiKey(key)
        case nil:
            return nil
        }
        return WatchLink(server: server.url, auth: auth, orgId: app.orgId, label: server.label)
    }
    #else
    func update(_ app: AppModel) {}
    func signedOut() {}
    #endif
}

#if os(iOS)
extension WatchBridge: WCSessionDelegate {
    nonisolated func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: Error?) {
        Task { @MainActor in await self.send(force: false) }
    }

    nonisolated func sessionDidBecomeInactive(_ session: WCSession) {}

    nonisolated func sessionDidDeactivate(_ session: WCSession) {
        // Switched to another watch: start again with it.
        session.activate()
        Task { @MainActor in
            UserDefaults.standard.removeObject(forKey: self.sentKey)
            await self.send(force: true)
        }
    }

    nonisolated func sessionWatchStateDidChange(_ session: WCSession) {
        Task { @MainActor in await self.send(force: false) }
    }

    /// The watch asks for a sign-in (its own expired or was never given).
    nonisolated func session(_ session: WCSession, didReceiveMessage message: [String: Any], replyHandler: @escaping ([String: Any]) -> Void) {
        guard message["want"] as? String == "link" else { return replyHandler([:]) }
        let reply = UncheckedReply(replyHandler)
        Task { @MainActor in
            guard let app = self.app, let link = await self.makeLink(app, force: true), let data = link.encoded() else {
                return reply.call([:])
            }
            reply.call([WatchLink.contextKey: data])
        }
    }
}

/// Lets the reply handler cross to the main actor.
private struct UncheckedReply: @unchecked Sendable {
    let call: ([String: Any]) -> Void
    init(_ f: @escaping ([String: Any]) -> Void) { call = f }
}
#endif
