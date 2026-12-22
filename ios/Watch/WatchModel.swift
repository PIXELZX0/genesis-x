import Foundation
import GXKit
import Security
import WatchConnectivity

/// The watch's link to a server: what the iPhone app gave it (`WatchLink`), kept in the
/// watch's keychain.
enum LinkStore {
    static let service = "io.genesisx.watch.link"

    static func save(_ link: WatchLink?) {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: "link"]
        SecItemDelete(q as CFDictionary)
        guard let data = link?.encoded() else { return }
        var add = q
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        SecItemAdd(add as CFDictionary, nil)
    }

    static func load() -> WatchLink? {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: "link",
                                kSecReturnData as String: true, kSecMatchLimit as String: kSecMatchLimitOne]
        var out: AnyObject?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess else { return nil }
        return WatchLink.decode(out as? Data)
    }
}

/// Which server the watch talks to, and what it knows about it.
@Observable @MainActor
final class WatchModel {
    private(set) var link: WatchLink?
    private(set) var client: GXClient?
    /// Asking the iPhone for a sign-in.
    private(set) var asking = false
    /// Why the last request for a sign-in failed.
    var linkError: String?
    private(set) var speech: SpeechConfig = .off
    /// Requests the person can answer, newest first.
    private(set) var waiting: [Approval] = []

    @ObservationIgnored private let phone = PhoneLink()

    init() {
        adopt(LinkStore.load())
        phone.onContext = { [weak self] context in self?.received(context) }
        phone.onActive = { [weak self] in
            if self?.link == nil { self?.askPhone() }
        }
        phone.activate()
    }

    var org: ID? { link?.orgId }

    private func adopt(_ l: WatchLink?) {
        link = l
        client = l.map { GXClient(baseURL: $0.server, auth: $0.auth) }
        speech = .off
        waiting = []
        if l != nil { Task { await refresh() } }
    }

    /// Takes a link from the iPhone (or its removal, when it signed out).
    fileprivate func received(_ context: [String: Any]) {
        guard let data = context[WatchLink.contextKey] as? Data else { return }
        if data.isEmpty {
            // Signed out on the iPhone: end this sign-in too.
            if let c = client, case .session? = c.auth { Task { await c.logout() } }
            LinkStore.save(nil)
            adopt(nil)
            return
        }
        guard let l = WatchLink.decode(data), l != link else { return }
        LinkStore.save(l)
        adopt(l)
    }

    /// Asks the iPhone for a new sign-in (the app must be reachable: installed, and the
    /// phone nearby and unlocked).
    func askPhone() {
        guard WCSession.default.activationState == .activated else { return }
        guard WCSession.default.isReachable else {
            linkError = t("watch.link.unreachable")
            return
        }
        asking = true
        linkError = nil
        WCSession.default.sendMessage(["want": "link"], replyHandler: { reply in
            let data = reply[WatchLink.contextKey] as? Data
            Task { @MainActor in
                self.asking = false
                if let data, !data.isEmpty { self.received([WatchLink.contextKey: data]) } else { self.linkError = t("watch.link.signInOnPhone") }
            }
        }, errorHandler: { error in
            Task { @MainActor in
                self.asking = false
                self.linkError = error.localizedDescription
            }
        })
    }

    /// Settings the screens need: speech to text and the approvals badge.
    func refresh() async {
        guard let c = client, let org else { return }
        if let s = try? await c.speechConfig(org: org) { speech = s }
        await refreshApprovals()
    }

    func refreshApprovals() async {
        guard let c = client, let org else { return }
        if let a: [Approval] = try? await c.get("/api/orgs/\(org)/approvals") { waiting = a.filter { $0.status == "pending" && $0.can_decide } }
    }

    /// Call with any error from the API: a sign-in that stopped working asks the iPhone
    /// for a new one.
    func check(_ error: Error) {
        guard let e = error as? GXError, e.isUnauthorized else { return }
        LinkStore.save(nil)
        adopt(nil)
        askPhone()
    }
}

/// The watch's end of WatchConnectivity: hands what the iPhone sends to the model.
final class PhoneLink: NSObject, WCSessionDelegate, @unchecked Sendable {
    @MainActor var onContext: (([String: Any]) -> Void)?
    @MainActor var onActive: (() -> Void)?

    func activate() {
        guard WCSession.isSupported() else { return }
        WCSession.default.delegate = self
        WCSession.default.activate()
    }

    func session(_ session: WCSession, activationDidCompleteWith state: WCSessionActivationState, error: Error?) {
        let box = ContextBox(session.receivedApplicationContext)
        Task { @MainActor in
            if !box.value.isEmpty { self.onContext?(box.value) }
            self.onActive?()
        }
    }

    func session(_ session: WCSession, didReceiveApplicationContext context: [String: Any]) {
        let box = ContextBox(context)
        Task { @MainActor in self.onContext?(box.value) }
    }
}

/// Lets an application context cross to the main actor.
private struct ContextBox: @unchecked Sendable {
    let value: [String: Any]
    init(_ v: [String: Any]) { value = v }
}
