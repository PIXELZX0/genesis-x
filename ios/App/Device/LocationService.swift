#if os(iOS)
import Contacts
import CoreLocation
import Foundation
import GXKit

/// The `location` tool: where the phone is, and addresses to and from coordinates.
@MainActor
final class LocationService: NSObject, CLLocationManagerDelegate {
    private let manager = CLLocationManager()
    private var authWaiters: [CheckedContinuation<Void, Never>] = []
    private var fixWaiters: [CheckedContinuation<CLLocation, Error>] = []

    override init() {
        super.init()
        manager.delegate = self
        manager.desiredAccuracy = kCLLocationAccuracyBest
    }

    private var allowed: Bool {
        [.authorizedWhenInUse, .authorizedAlways].contains(manager.authorizationStatus)
    }

    func authorize() async throws {
        if manager.authorizationStatus == .notDetermined {
            await withCheckedContinuation { c in
                authWaiters.append(c)
                manager.requestWhenInUseAuthorization()
            }
        }
        guard allowed else { throw notAllowed("Location Services") }
    }

    nonisolated func locationManagerDidChangeAuthorization(_ m: CLLocationManager) {
        Task { @MainActor in
            guard self.manager.authorizationStatus != .notDetermined else { return }
            let w = self.authWaiters
            self.authWaiters = []
            w.forEach { $0.resume() }
        }
    }

    nonisolated func locationManager(_ m: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard let l = locations.last else { return }
        Task { @MainActor in
            let w = self.fixWaiters
            self.fixWaiters = []
            w.forEach { $0.resume(returning: l) }
        }
    }

    nonisolated func locationManager(_ m: CLLocationManager, didFailWithError error: Error) {
        // Still looking: another update follows.
        if (error as? CLError)?.code == .locationUnknown { return }
        Task { @MainActor in
            let w = self.fixWaiters
            self.fixWaiters = []
            w.forEach { $0.resume(throwing: error) }
        }
    }

    private func fix() async throws -> CLLocation {
        if let l = manager.location, -l.timestamp.timeIntervalSinceNow < 15, l.horizontalAccuracy <= 100 { return l }
        return try await withCheckedThrowingContinuation { c in
            fixWaiters.append(c)
            if fixWaiters.count == 1 { manager.requestLocation() }
        }
    }

    func run(_ action: String, _ a: DeviceArgs) async throws -> JSONValue {
        switch action {
        case "current":
            guard allowed else { throw notAllowed("Location Services") }
            let l = try await fix()
            var o: [String: JSONValue] = [
                "latitude": .number(l.coordinate.latitude),
                "longitude": .number(l.coordinate.longitude),
                "accuracy_m": .number(l.horizontalAccuracy.rounded()),
                "at": .string(DeviceDates.format(l.timestamp)),
                "time_zone": .string(TimeZone.current.identifier),
                "precise": .bool(manager.accuracyAuthorization == .fullAccuracy),
            ]
            if l.verticalAccuracy >= 0 { o["altitude_m"] = .number(l.altitude.rounded()) }
            if l.speed >= 0 { o["speed_mps"] = .number((l.speed * 10).rounded() / 10) }
            if l.course >= 0 { o["course_deg"] = .number(l.course.rounded()) }
            if let p = try? await CLGeocoder().reverseGeocodeLocation(l).first { o["address"] = address(p) }
            return .object(o)
        case "geocode":
            let q = try a.require("address")
            let found = try await CLGeocoder().geocodeAddressString(q)
            return .array(found.prefix(5).compactMap { p in
                guard let c = p.location?.coordinate else { return nil }
                return ["latitude": .number(c.latitude), "longitude": .number(c.longitude), "address": address(p)]
            })
        case "reverse_geocode":
            guard let lat = a.double("latitude"), let lon = a.double("longitude") else { throw DeviceError("latitude and longitude are required") }
            let found = try await CLGeocoder().reverseGeocodeLocation(CLLocation(latitude: lat, longitude: lon))
            guard let p = found.first else { return ["address": .null] }
            return ["address": address(p)]
        default:
            throw unknownAction("location", action)
        }
    }

    private func address(_ p: CLPlacemark) -> JSONValue {
        var o: [String: JSONValue] = [:]
        let parts: [(String, String?)] = [
            ("name", p.name), ("street", [p.subThoroughfare, p.thoroughfare].compactMap { $0 }.joined(separator: " ")),
            ("district", p.subLocality), ("city", p.locality), ("region", p.administrativeArea),
            ("postal_code", p.postalCode), ("country", p.country), ("country_code", p.isoCountryCode),
            ("area", p.areasOfInterest?.first),
        ]
        for (k, v) in parts { if let v, !v.isEmpty { o[k] = .string(v) } }
        if let postal = p.postalAddress {
            o["formatted"] = .string(CNPostalAddressFormatter.string(from: postal, style: .mailingAddress).replacingOccurrences(of: "\n", with: ", "))
        }
        return .object(o)
    }
}
#endif
