import Foundation
import GXKit
import Security
import SwiftUI
#if canImport(WidgetKit)
import WidgetKit
#endif

/// Credentials live in the Keychain, one item per saved server.
enum Keychain {
    static let service = "io.genesisx.app.auth"

    static func save(_ auth: GXAuth, for id: UUID) {
        guard let data = try? JSONEncoder().encode(auth) else { return }
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: id.uuidString]
        SecItemDelete(q as CFDictionary)
        var add = q
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        SecItemAdd(add as CFDictionary, nil)
    }

    static func load(for id: UUID) -> GXAuth? {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: id.uuidString,
                                kSecReturnData as String: true, kSecMatchLimit as String: kSecMatchLimitOne]
        var out: AnyObject?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { return nil }
        return try? JSONDecoder().decode(GXAuth.self, from: d)
    }

    static func delete(for id: UUID) {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service, kSecAttrAccount as String: id.uuidString]
        SecItemDelete(q as CFDictionary)
    }
}

/// A control plane the app knows. Secrets are kept in the Keychain, not here.
struct SavedServer: Codable, Identifiable, Hashable {
    var id = UUID()
    var url: URL
    /// "yuchan · Acme", once signed in.
    var label: String?
    var lastUsed = Date()
    var orgId: String?

    var host: String { GXClient.displayHost(url) }
}

/// The oldest server release the app is written against.
let minimumServerVersion = "0.3.0"

/// Which server the app is on, who is signed in, and in which organization.
@Observable @MainActor
final class AppModel {
    enum Phase: Equatable {
        case launching
        case connect
        case signIn(URL, ServerOptions)
        case ready
    }

    private(set) var phase: Phase = .launching
    private(set) var servers: [SavedServer] = []
    private(set) var current: SavedServer?
    private(set) var client: GXClient? { didSet { if let client { lastClient = client } } }
    private(set) var me: Me? { didSet { if let me { lastMe = me } } }
    /// Who was signed in last. Signing out or an expired session clears `client` and `me`
    /// while screens (and sheets over them) may still draw or load once more.
    @ObservationIgnored private var lastClient: GXClient?
    @ObservationIgnored private var lastMe: Me?
    private(set) var orgId: String?
    /// Approvals waiting for the signed-in person, for badges.
    var pendingApprovals = 0
    /// Chats with people (servers from 0.4.0), newest first, for the chat list and badges.
    private(set) var rooms: [Room] = []
    /// The character of each agent, for lists that know an agent only by its id.
    private(set) var characters: [ID: CharacterLook] = [:]
    /// The organization's agents by name, for messages that name an agent.
    private(set) var agentIDs: [String: ID] = [:]
    /// Bumped for a room on each of its events, so an open room fetches what is new.
    private(set) var roomVersions: [ID: Int] = [:]
    /// Unread messages from people, for the Chat badge.
    var unreadRooms: Int { rooms.reduce(0) { $0 + $1.unread } }
    /// Bumped when the language changes, so every screen redraws.
    private(set) var lang: L.Lang = L.current
    /// Set when a session expired, to explain why sign-in shows again.
    var notice: String?
    /// Whether the vault is open for this sign-in (nil until asked). It opens with the
    /// person's password or a passkey and closes on the server after a while unused.
    var vaultOpen: Bool?
    /// The organization's speech-to-text setting, for the microphone in message boxes
    /// (nil until loaded; set to nil to load it again).
    var speech: SpeechConfig?

    private let defaults = UserDefaults.standard
    private let storageKey = "gx.servers"
    private let lastKey = "gx.lastServer"

    init() {
        // UI tests start from an empty server list.
        if ProcessInfo.processInfo.arguments.contains("-gx-reset") {
            defaults.removeObject(forKey: storageKey)
            defaults.removeObject(forKey: lastKey)
        }
        if let d = defaults.data(forKey: storageKey), let s = try? JSONDecoder().decode([SavedServer].self, from: d) {
            servers = s.sorted { $0.lastUsed > $1.lastUsed }
        }
    }

    /// The signed-in client, for screens shown in the `.ready` phase. On their way out they
    /// get the one they had.
    var api: GXClient { client ?? lastClient! }

    var org: Me.Org? { org(in: me) }
    /// The organization for screens shown in the `.ready` phase: on their way out the one
    /// they had, and one without an id for a person who is in none.
    var screenOrg: Me.Org { org ?? org(in: lastMe) ?? Me.Org(id: "", name: "", role: .member, teams: []) }

    private func org(in m: Me?) -> Me.Org? { m?.orgs.first { $0.id == orgId } ?? m?.orgs.first }
    var isAdmin: Bool { org?.isAdmin ?? false }
    var isSuperadmin: Bool { me?.is_superadmin ?? false }
    var usesAPIKey: Bool { client?.auth?.isAPIKey ?? false }

    private func persist() {
        if let d = try? JSONEncoder().encode(servers) { defaults.set(d, forKey: storageKey) }
    }

    private func upsert(_ s: SavedServer) {
        servers.removeAll { $0.id == s.id }
        servers.insert(s, at: 0)
        persist()
    }

    // MARK: Launch and connect

    /// Opens the last server used, if its credentials still work.
    func launch() async {
        guard let idString = defaults.string(forKey: lastKey), let id = UUID(uuidString: idString),
              let s = servers.first(where: { $0.id == id }), let auth = Keychain.load(for: id) else {
            phase = .connect
            return
        }
        await open(s, auth: auth)
    }

    /// Checks that an address is a Genesis X server and returns its sign-in options.
    func probe(_ input: String) async throws -> (URL, ServerOptions) {
        guard let url = GXClient.normalize(input) else { throw GXError(status: -1, message: t("ios.connect.invalid")) }
        do {
            return (url, try await GXClient(baseURL: url, auth: nil).options())
        } catch let e as GXError where e.status == -1 || e.status == 404 {
            throw GXError(status: e.status, message: t("ios.connect.notGx"))
        } catch let e as GXError where e.isNetwork && input.range(of: "://") == nil && url.scheme == "https" {
            // Without a scheme, try plain HTTP before giving up.
            var c = URLComponents(url: url, resolvingAgainstBaseURL: false)!
            c.scheme = "http"
            if let http = c.url, let o = try? await GXClient(baseURL: http, auth: nil).options() { return (http, o) }
            throw e
        }
    }

    func showSignIn(_ url: URL, _ options: ServerOptions) {
        phase = .signIn(url, options)
    }

    /// Back to the server list.
    func showConnect() {
        phase = .connect
    }

    /// Opens a saved server: signs straight in when its credentials work.
    func select(_ s: SavedServer) async throws {
        if let auth = Keychain.load(for: s.id) {
            await open(s, auth: auth)
            if phase == .ready { return }
        }
        let options = try await GXClient(baseURL: s.url, auth: nil).options()
        phase = .signIn(s.url, options)
    }

    func signIn(_ url: URL, email: String, password: String) async throws {
        let token = try await GXClient(baseURL: url, auth: nil).login(email: email, password: password)
        try await finishSignIn(url, auth: .session(token))
    }

    func register(_ url: URL, email: String, name: String, password: String, invite: String?) async throws {
        let token = try await GXClient(baseURL: url, auth: nil).register(email: email, name: name, password: password, invite: invite)
        try await finishSignIn(url, auth: .session(token))
    }

    func resetPassword(_ url: URL, token: String, password: String) async throws {
        let session = try await GXClient(baseURL: url, auth: nil).resetPassword(token: token, password: password)
        try await finishSignIn(url, auth: .session(session))
    }

    /// Signs in with a session token from a passkey or the server's app sign-in page.
    func signIn(_ url: URL, token: String) async throws {
        try await finishSignIn(url, auth: .session(token))
    }

    /// Asks the server whether the vault is open for this sign-in.
    func checkVault() async {
        guard let c = client else { return }
        do {
            vaultOpen = try await c.vaultLock().unlocked
        } catch {
            check(error)
            if vaultOpen == nil { vaultOpen = false }
        }
    }

    func signIn(_ url: URL, apiKey: String) async throws {
        try await finishSignIn(url, auth: .apiKey(apiKey.trimmingCharacters(in: .whitespacesAndNewlines)))
    }

    private func finishSignIn(_ url: URL, auth: GXAuth) async throws {
        let c = GXClient(baseURL: url, auth: auth)
        let me: Me = try await c.get("/api/me")
        var s = servers.first { $0.url == url } ?? SavedServer(url: url)
        s.lastUsed = Date()
        Keychain.save(auth, for: s.id)
        adopt(s, client: c, me: me)
    }

    private func open(_ s: SavedServer, auth: GXAuth) async {
        let c = GXClient(baseURL: s.url, auth: auth)
        do {
            let me: Me = try await c.get("/api/me")
            var s = s
            s.lastUsed = Date()
            adopt(s, client: c, me: me)
        } catch let e as GXError where e.isUnauthorized {
            Keychain.delete(for: s.id)
            notice = t("ios.signIn.expired")
            if let o = try? await GXClient(baseURL: s.url, auth: nil).options() {
                phase = .signIn(s.url, o)
            } else {
                phase = .connect
            }
        } catch {
            // Offline or the server is down: show the list, with the reason.
            notice = error.localizedDescription
            phase = .connect
        }
    }

    private func adopt(_ s: SavedServer, client c: GXClient, me m: Me) {
        var s = s
        let org = m.orgs.first { $0.id == s.orgId } ?? m.orgs.first
        s.orgId = org?.id
        s.label = [m.name, org?.name].compactMap { $0 }.joined(separator: " · ")
        upsert(s)
        defaults.set(s.id.uuidString, forKey: lastKey)
        current = s
        client = c
        me = m
        orgId = org?.id
        notice = nil
        pendingApprovals = 0
        vaultOpen = nil
        rooms = []
        characters = [:]
        roomVersions = [:]
        speech = nil
        phase = .ready
        shareWithAutoFill()
        WatchBridge.shared.update(self)
        #if os(iOS)
        DeviceBridge.shared.update(self)
        #endif
    }

    /// AutoFill (passwords and passkeys from the vault) and the widgets use the server and
    /// organization the app is on.
    private func shareWithAutoFill() {
        guard let s = current, let auth = client?.auth, let org = orgId else { return }
        SharedAccount(url: s.url, auth: auth, orgId: org, label: s.label).save()
        reloadWidgets()
    }

    /// Asks the Home Screen, Lock Screen and desktop widgets to load again.
    func reloadWidgets() {
        #if canImport(WidgetKit)
        WidgetCenter.shared.reloadAllTimelines()
        #endif
    }

    /// Loads whether dictation works in this organization, once per organization.
    func loadSpeech() async {
        guard speech == nil, let c = client, let org = orgId else { return }
        speech = (try? await c.speechConfig(org: org)) ?? .off
    }

    func reloadMe() async {
        guard let c = client else { return }
        if let m: Me = try? await c.get("/api/me") { me = m }
    }

    func setOrg(_ id: String) {
        orgId = id
        speech = nil
        if var s = current {
            s.orgId = id
            s.label = [me?.name, org?.name].compactMap { $0 }.joined(separator: " · ")
            current = s
            upsert(s)
        }
        shareWithAutoFill()
        WatchBridge.shared.update(self)
        #if os(iOS)
        DeviceBridge.shared.update(self)
        #endif
    }

    func signOut() async {
        if let c = client, case .session = c.auth { await c.logout() }
        if let s = current { Keychain.delete(for: s.id) }
        WatchBridge.shared.signedOut()
        #if os(iOS)
        DeviceBridge.shared.stop()
        #endif
        let url = current?.url
        // The main screens go at once, not when the server has answered.
        phase = .launching
        if SharedAccount.load()?.url == url {
            SharedAccount.clear()
            reloadWidgets()
        }
        client = nil
        me = nil
        current = nil
        defaults.removeObject(forKey: lastKey)
        if let url, let o = try? await GXClient(baseURL: url, auth: nil).options() {
            phase = .signIn(url, o)
        } else {
            phase = .connect
        }
    }

    /// Leaves the server without signing out, to pick another.
    func switchServer() {
        #if os(iOS)
        DeviceBridge.shared.stop()
        #endif
        client = nil
        me = nil
        current = nil
        defaults.removeObject(forKey: lastKey)
        phase = .connect
    }

    func forget(_ s: SavedServer) {
        Keychain.delete(for: s.id)
        servers.removeAll { $0.id == s.id }
        persist()
    }

    /// Call with any error from the API: an expired session goes back to sign-in.
    func check(_ error: Error) {
        if let e = error as? GXError, e.isVaultLocked { vaultOpen = false }
        guard let e = error as? GXError, e.isUnauthorized, let s = current else { return }
        Keychain.delete(for: s.id)
        notice = t("ios.signIn.expired")
        #if os(iOS)
        DeviceBridge.shared.stop()
        #endif
        let url = s.url
        // The main screens go at once, not when the server has answered.
        phase = .launching
        client = nil
        me = nil
        current = nil
        Task {
            if let o = try? await GXClient(baseURL: url, auth: nil).options() {
                phase = .signIn(url, o)
            } else {
                phase = .connect
            }
        }
    }

    func setLanguage(_ l: L.Lang?) {
        if let l { L.current = l } else { L.resetToSystem() }
        lang = L.current
    }

    /// Keeps the approvals badge current while the app is open.
    func pollApprovals() async {
        while !Task.isCancelled {
            await refreshApprovalCount()
            try? await Task.sleep(for: .seconds(15))
        }
    }

    func refreshApprovalCount() async {
        guard let c = client, let o = org else { return }
        if let list: [Approval] = try? await c.get("/api/orgs/\(o.id)/approvals") {
            pendingApprovals = list.filter { $0.status == "pending" && $0.can_decide }.count
        }
    }

    /// Fetches what each agent looks like; keeps what it has when that fails.
    func reloadCharacters() async {
        guard let c = client, let o = org, let list: [Agent] = try? await c.get("/api/orgs/\(o.id)/agents") else { return }
        characters = Dictionary(list.compactMap { a in a.character.map { (a.id, CharacterLook(id: $0, color: a.character_color)) } }, uniquingKeysWith: { a, _ in a })
        agentIDs = Dictionary(list.map { ($0.name, $0.id) }, uniquingKeysWith: { a, _ in a })
    }

    /// Keeps chats with people current while the app is open: the list, and the
    /// organization's chat events. Servers without people chats stop it at once.
    func followRooms() async {
        guard await reloadRooms() else { return }
        while !Task.isCancelled {
            guard let c = client, let o = org else { return }
            let socket = c.socket("/api/orgs/\(o.id)/rooms/events")
            do {
                for try await msg in socket.messages() {
                    guard case .text(let s) = msg, let v = try? JSONDecoder().decode(JSONValue.self, from: Data(s.utf8)),
                          let ev = RoomEvent(v) else { continue }
                    if let r = ev.roomId {
                        roomVersions[r, default: 0] += 1
                    } else {
                        for k in roomVersions.keys { roomVersions[k, default: 0] += 1 }
                    }
                    await reloadRooms()
                }
            } catch {}
            socket.close()
            if Task.isCancelled { return }
            try? await Task.sleep(for: .seconds(3))
            await reloadRooms()
        }
    }

    /// Your conversation with an agent: its latest session, made when there is none.
    /// Servers before the one conversation per agent have no `/chat`: there the latest
    /// chat you started is reopened, or a new one made.
    func openChat(agent: ID) async throws -> ID {
        if let s: Created = try? await api.post("/api/agents/\(agent)/chat") { return s.id }
        let past: [SessionListItem] = (try? await api.get("/api/orgs/\(screenOrg.id)/sessions", query: ["agent": agent, "limit": "30"])) ?? []
        if let mine = past.first(where: { $0.kind == "chat" && $0.mine == true && $0.agent_id == agent }) { return mine.id }
        let s: Created = try await api.post("/api/agents/\(agent)/sessions")
        return s.id
    }

    /// Fetches the chats with people; false when the server has none to offer.
    @discardableResult
    func reloadRooms() async -> Bool {
        guard let c = client, let o = org else { return false }
        do {
            rooms = try await c.get("/api/orgs/\(o.id)/rooms")
            return true
        } catch let e as GXError where e.status == 404 || e.status == 405 {
            rooms = []
            return false
        } catch {
            check(error)
            return !Task.isCancelled
        }
    }

    static func isOlder(_ v: String?, than min: String) -> Bool {
        guard let v else { return true }
        let a = v.split(separator: ".").compactMap { Int($0.prefix { $0.isNumber }) }
        let b = min.split(separator: ".").compactMap { Int($0) }
        for i in 0..<max(a.count, b.count) {
            let x = i < a.count ? a[i] : 0, y = i < b.count ? b[i] : 0
            if x != y { return x < y }
        }
        return false
    }
}
