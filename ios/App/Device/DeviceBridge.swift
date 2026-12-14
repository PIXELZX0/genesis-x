#if os(iOS)
import Foundation
import GXKit
import UIKit

/// Lets agents that work for the signed-in person use what the person shares from this
/// iPhone or iPad: calendar, reminders, location, contacts, Apple Music and health.
///
/// While the app is open (and for the short while iOS keeps it running after), it holds
/// a connection to `/api/orgs/{org}/devices/connect` for the organization it is in, tells
/// the server which services are on, and answers the agents' calls. Each service is off
/// until the person turns it on under Account › Agent access, which also asks iOS for
/// the permission it needs. Nothing connects while every service is off. The choices are
/// kept per server.
@Observable @MainActor
final class DeviceBridge {
    static let shared = DeviceBridge()

    enum Status: Equatable {
        /// Nothing is shared, or the app is not signed in.
        case off
        case connecting
        case connected
        /// The server is older than 0.8.0 and has no device connection.
        case unsupported
        case failed(String)
    }

    private(set) var status: Status = .off
    /// The services turned on for the current server.
    private(set) var services: Set<DeviceService> = []
    /// What agents asked for since the app started, newest first, for the screen.
    private(set) var recent: [(tool: String, action: String, at: Date, ok: Bool)] = []

    @ObservationIgnored let handlers = DeviceHandlers()
    @ObservationIgnored private var client: GXClient?
    @ObservationIgnored private var org: String?
    @ObservationIgnored private var server: String?
    @ObservationIgnored private var active = true
    @ObservationIgnored private var loop: Task<Void, Never>?
    @ObservationIgnored private var socket: GXSocket?
    @ObservationIgnored private var background: UIBackgroundTaskIdentifier = .invalid

    private func storageKey(_ server: String) -> String { "gx.device.services.\(server)" }

    // MARK: What the app tells it

    /// Called when the app signs in, launches signed in, or changes organization.
    func update(_ app: AppModel) {
        guard app.phase == .ready, let s = app.current, let c = app.client, let org = app.orgId else { return stop() }
        let id = s.id.uuidString
        if id != server {
            let saved = UserDefaults.standard.stringArray(forKey: storageKey(id)) ?? []
            services = Set(saved.compactMap(DeviceService.init(rawValue:)))
        }
        let changed = c !== client || org != self.org || id != server
        client = c
        self.org = org
        server = id
        if changed { disconnect() }
        ensure()
    }

    /// Signed out, or left the server.
    func stop() {
        disconnect()
        client = nil
        org = nil
        server = nil
        services = []
        status = .off
    }

    /// The app came to the front or went to the background. In the background it keeps
    /// answering for as long as iOS lets it run.
    func setActive(_ on: Bool) {
        guard on != active else { return }
        active = on
        if on {
            endBackground()
            ensure()
        } else if loop != nil {
            background = UIApplication.shared.beginBackgroundTask(withName: "Agent access") { [weak self] in
                Task { @MainActor in
                    self?.disconnect()
                    self?.endBackground()
                }
            }
        }
    }

    private func endBackground() {
        if background != .invalid {
            UIApplication.shared.endBackgroundTask(background)
            background = .invalid
        }
    }

    /// Turns a service on or off. Turning one on asks iOS for its permission first and
    /// throws, with the reason, when the person does not give it.
    func set(_ service: DeviceService, on: Bool) async throws {
        if on { try await handlers.authorize(service) }
        if on { services.insert(service) } else { services.remove(service) }
        if let server {
            UserDefaults.standard.set(services.map(\.rawValue).sorted(), forKey: storageKey(server))
        }
        if let socket, status == .connected, !services.isEmpty {
            try? await socket.send(text: hello())
        }
        ensure()
    }

    // MARK: The connection

    private var wanted: Bool {
        client != nil && org != nil && !services.isEmpty && (active || background != .invalid)
    }

    private func ensure() {
        if !wanted {
            disconnect()
        } else if loop == nil {
            status = .connecting
            let (c, org) = (client!, org!)
            loop = Task { [weak self] in await self?.run(c, org) }
        }
    }

    private func disconnect() {
        loop?.cancel()
        loop = nil
        socket?.close()
        socket = nil
        if status != .unsupported { status = .off }
    }

    private func hello() -> String {
        let d = UIDevice.current
        return DeviceMessage.hello(name: d.name, model: d.model, services: DeviceService.allCases.filter(services.contains))
    }

    private func run(_ c: GXClient, _ org: String) async {
        var delay: Double = 2
        while !Task.isCancelled {
            do {
                // Servers before 0.8.0 have no device connection.
                _ = try await c.devices(org: org)
                let s = c.deviceSocket(org: org)
                socket = s
                let stream = s.messages()
                try await s.send(text: hello())
                status = .connected
                delay = 2
                for try await m in stream {
                    guard case .text(let text) = m,
                          let v = try? JSONDecoder().decode(JSONValue.self, from: Data(text.utf8)),
                          let call = DeviceCall(v) else { continue }
                    Task { await self.answer(call, on: s) }
                }
                s.close()
            } catch let e as GXError where e.status == 404 || e.status == 405 {
                status = .unsupported
                loop = nil
                return
            } catch {
                if Task.isCancelled { return }
                status = .failed(error.localizedDescription)
            }
            socket = nil
            if Task.isCancelled { return }
            try? await Task.sleep(nanoseconds: UInt64(delay * 1e9))
            delay = min(delay * 2, 30)
            if !Task.isCancelled, status == .connected { status = .connecting }
        }
    }

    private func answer(_ call: DeviceCall, on s: GXSocket) async {
        let tool = call.service?.tool ?? call.serviceName
        var ok = true
        let reply: String
        do {
            guard let service = call.service else { throw DeviceError("this version of the app does not know \(call.serviceName)") }
            guard services.contains(service) else { throw DeviceError("\(tool) is turned off on this device") }
            reply = DeviceMessage.result(call.id, try await handlers.run(service, call.action, call.args))
        } catch {
            ok = false
            reply = DeviceMessage.error(call.id, error.localizedDescription)
        }
        recent.insert((tool, call.action, Date(), ok), at: 0)
        if recent.count > 20 { recent.removeLast() }
        try? await s.send(text: reply)
    }
}

/// Runs each service's calls, and asks iOS for its permission.
@MainActor
final class DeviceHandlers {
    let events = EventsService()
    let location = LocationService()
    let contacts = ContactsService()
    let music = MusicService()
    let health = HealthService()

    func authorize(_ s: DeviceService) async throws {
        switch s {
        case .calendar: try await events.authorize(.event)
        case .reminders: try await events.authorize(.reminder)
        case .location: try await location.authorize()
        case .contacts: try await contacts.authorize()
        case .music: try await music.authorize()
        case .health: try await health.authorize()
        }
    }

    func run(_ s: DeviceService, _ action: String, _ args: DeviceArgs) async throws -> JSONValue {
        switch s {
        case .calendar: return try await events.calendar(action, args)
        case .reminders: return try await events.reminders(action, args)
        case .location: return try await location.run(action, args)
        case .contacts: return try await contacts.run(action, args)
        case .music: return try await music.run(action, args)
        case .health: return try await health.run(action, args)
        }
    }
}

/// An action the service does not have.
func unknownAction(_ tool: String, _ action: String) -> DeviceError {
    DeviceError("\(tool) has no action \(action.isEmpty ? "(none given)" : action)")
}

/// The text for a permission iOS was not given, saying where to give it.
func notAllowed(_ what: String) -> DeviceError {
    DeviceError("\(what) access for Genesis X is off in iOS Settings › Privacy & Security › \(what). The person can turn it on there.")
}
#endif
