#if os(iOS)
import Foundation
import GXKit
import HealthKit

/// The `health` tool: Apple Health data, read by day or by sample, and a few values
/// the person may ask an agent to log. HealthKit never says whether reading a type was
/// allowed; a type that was not just has no data.
final class HealthService: @unchecked Sendable {
    private let store = HKHealthStore()

    /// One quantity the tool knows: its name, HealthKit type, the unit it reads in, and
    /// whether values add up over a period (steps) or average (heart rate).
    struct Quantity {
        let id: HKQuantityTypeIdentifier
        let unit: HKUnit
        let unitName: String
        let cumulative: Bool
        let writable: Bool
        /// Shown values are HealthKit's times this (percentages are fractions there).
        var scale: Double = 1
        var type: HKQuantityType { HKQuantityType(id) }
    }

    static let bpm = HKUnit.count().unitDivided(by: .minute())

    static let quantities: [String: Quantity] = [
        "steps": .init(id: .stepCount, unit: .count(), unitName: "steps", cumulative: true, writable: false),
        "distance": .init(id: .distanceWalkingRunning, unit: .meterUnit(with: .kilo), unitName: "km", cumulative: true, writable: false),
        "active_energy": .init(id: .activeEnergyBurned, unit: .kilocalorie(), unitName: "kcal", cumulative: true, writable: false),
        "basal_energy": .init(id: .basalEnergyBurned, unit: .kilocalorie(), unitName: "kcal", cumulative: true, writable: false),
        "flights": .init(id: .flightsClimbed, unit: .count(), unitName: "flights", cumulative: true, writable: false),
        "exercise_minutes": .init(id: .appleExerciseTime, unit: .minute(), unitName: "min", cumulative: true, writable: false),
        "stand_minutes": .init(id: .appleStandTime, unit: .minute(), unitName: "min", cumulative: true, writable: false),
        "heart_rate": .init(id: .heartRate, unit: HealthService.bpm, unitName: "bpm", cumulative: false, writable: false),
        "resting_heart_rate": .init(id: .restingHeartRate, unit: HealthService.bpm, unitName: "bpm", cumulative: false, writable: false),
        "walking_heart_rate": .init(id: .walkingHeartRateAverage, unit: HealthService.bpm, unitName: "bpm", cumulative: false, writable: false),
        "hrv": .init(id: .heartRateVariabilitySDNN, unit: .secondUnit(with: .milli), unitName: "ms", cumulative: false, writable: false),
        "respiratory_rate": .init(id: .respiratoryRate, unit: HealthService.bpm, unitName: "breaths/min", cumulative: false, writable: false),
        "oxygen_saturation": .init(id: .oxygenSaturation, unit: .percent(), unitName: "%", cumulative: false, writable: false, scale: 100),
        "vo2_max": .init(id: .vo2Max, unit: HKUnit(from: "ml/kg*min"), unitName: "mL/kg·min", cumulative: false, writable: false),
        "body_mass": .init(id: .bodyMass, unit: .gramUnit(with: .kilo), unitName: "kg", cumulative: false, writable: true),
        "body_fat": .init(id: .bodyFatPercentage, unit: .percent(), unitName: "%", cumulative: false, writable: true, scale: 100),
        "bmi": .init(id: .bodyMassIndex, unit: .count(), unitName: "kg/m²", cumulative: false, writable: false),
        "height": .init(id: .height, unit: .meterUnit(with: .centi), unitName: "cm", cumulative: false, writable: true),
        "lean_body_mass": .init(id: .leanBodyMass, unit: .gramUnit(with: .kilo), unitName: "kg", cumulative: false, writable: false),
        "body_temperature": .init(id: .bodyTemperature, unit: .degreeCelsius(), unitName: "°C", cumulative: false, writable: false),
        "blood_glucose": .init(id: .bloodGlucose, unit: HKUnit(from: "mg/dL"), unitName: "mg/dL", cumulative: false, writable: true),
        "blood_pressure_systolic": .init(id: .bloodPressureSystolic, unit: .millimeterOfMercury(), unitName: "mmHg", cumulative: false, writable: false),
        "blood_pressure_diastolic": .init(id: .bloodPressureDiastolic, unit: .millimeterOfMercury(), unitName: "mmHg", cumulative: false, writable: false),
        "water": .init(id: .dietaryWater, unit: .literUnit(with: .milli), unitName: "mL", cumulative: true, writable: true),
        "caffeine": .init(id: .dietaryCaffeine, unit: .gramUnit(with: .milli), unitName: "mg", cumulative: true, writable: true),
        "dietary_energy": .init(id: .dietaryEnergyConsumed, unit: .kilocalorie(), unitName: "kcal", cumulative: true, writable: true),
        "protein": .init(id: .dietaryProtein, unit: .gram(), unitName: "g", cumulative: true, writable: true),
        "carbohydrates": .init(id: .dietaryCarbohydrates, unit: .gram(), unitName: "g", cumulative: true, writable: true),
        "fat": .init(id: .dietaryFatTotal, unit: .gram(), unitName: "g", cumulative: true, writable: true),
    ]

    private let sleep = HKCategoryType(.sleepAnalysis)
    private let mindful = HKCategoryType(.mindfulSession)

    private var readTypes: Set<HKObjectType> {
        var s = Set<HKObjectType>(Self.quantities.values.map { $0.type as HKObjectType })
        s.insert(sleep)
        s.insert(mindful)
        s.insert(HKObjectType.workoutType())
        return s
    }

    private var shareTypes: Set<HKSampleType> {
        var s = Set<HKSampleType>(Self.quantities.values.filter(\.writable).map { $0.type as HKSampleType })
        s.insert(mindful)
        return s
    }

    func authorize() async throws {
        guard HKHealthStore.isHealthDataAvailable() else { throw DeviceError("Health is not available on this device") }
        try await store.requestAuthorization(toShare: shareTypes, read: readTypes)
    }

    func run(_ action: String, _ a: DeviceArgs) async throws -> JSONValue {
        guard HKHealthStore.isHealthDataAvailable() else { throw DeviceError("Health is not available on this device") }
        switch action {
        case "summary": return try await summary(a)
        case "query": return try await query(a)
        case "log": return try await log(a)
        default: throw unknownAction("health", action)
        }
    }

    // MARK: Summary

    private func summary(_ a: DeviceArgs) async throws -> JSONValue {
        let cal = Calendar.current
        let day = try a.date("date")?.date ?? Date()
        let start = cal.startOfDay(for: day)
        let end = cal.date(byAdding: .day, value: 1, to: start)!
        var o: [String: JSONValue] = ["date": .string(DeviceDates.day(start)), "time_zone": .string(TimeZone.current.identifier)]
        for key in ["steps", "distance", "active_energy", "exercise_minutes", "flights", "water", "dietary_energy"] {
            if let v = try await total(Self.quantities[key]!, start, end) { o[key] = v }
        }
        for key in ["heart_rate", "resting_heart_rate", "hrv", "body_mass"] {
            if let v = try await average(Self.quantities[key]!, start, end) { o[key] = v }
        }
        // The night that ended this morning: from 6 pm the day before.
        let nightStart = cal.date(byAdding: .hour, value: -6, to: start)!
        let nights = try await sleepNights(nightStart, cal.date(byAdding: .hour, value: 18, to: start)!)
        if let n = nights.first { o["sleep"] = n }
        let w = try await workouts(start, end, limit: 20)
        if !w.isEmpty { o["workouts"] = .array(w) }
        return .object(o)
    }

    private func value(_ q: HKQuantity?, _ t: Quantity) -> JSONValue? {
        guard let q else { return nil }
        let v = q.doubleValue(for: t.unit) * t.scale
        return .number((v * 10).rounded() / 10)
    }

    private func total(_ t: Quantity, _ start: Date, _ end: Date) async throws -> JSONValue? {
        let d = HKStatisticsQueryDescriptor(predicate: .quantitySample(type: t.type, predicate: HKQuery.predicateForSamples(withStart: start, end: end)), options: .cumulativeSum)
        guard let v = value(try await d.result(for: store)?.sumQuantity(), t) else { return nil }
        return ["value": v, "unit": .string(t.unitName)]
    }

    private func average(_ t: Quantity, _ start: Date, _ end: Date) async throws -> JSONValue? {
        let d = HKStatisticsQueryDescriptor(predicate: .quantitySample(type: t.type, predicate: HKQuery.predicateForSamples(withStart: start, end: end)), options: [.discreteAverage, .discreteMin, .discreteMax])
        guard let s = try await d.result(for: store), let avg = value(s.averageQuantity(), t) else { return nil }
        var o: [String: JSONValue] = ["average": avg, "unit": .string(t.unitName)]
        if let v = value(s.minimumQuantity(), t) { o["min"] = v }
        if let v = value(s.maximumQuantity(), t) { o["max"] = v }
        return .object(o)
    }

    // MARK: Query

    private func query(_ a: DeviceArgs) async throws -> JSONValue {
        let type = try a.require("type")
        let end = try a.date("end")?.date ?? Date()
        let start = try a.date("start")?.date ?? Calendar.current.date(byAdding: .day, value: -7, to: Calendar.current.startOfDay(for: end))!
        guard start < end else { throw DeviceError("start must be before end") }
        let interval = a.string("interval") ?? "day"
        let limit = a.limit(default: 100, max: 1000)
        var o: [String: JSONValue] = [
            "type": .string(type), "from": .string(DeviceDates.format(start)), "to": .string(DeviceDates.format(end)),
            "time_zone": .string(TimeZone.current.identifier),
        ]
        switch type {
        case "sleep":
            o["nights"] = .array(try await sleepNights(start, end))
            if interval == "none" { o["samples"] = .array(try await sleepSamples(start, end, limit: limit)) }
        case "workouts":
            o["workouts"] = .array(try await workouts(start, end, limit: limit))
        case "mindful_minutes":
            o["sessions"] = .array(try await mindfulSessions(start, end, limit: limit))
        case "blood_pressure":
            for part in ["systolic", "diastolic"] {
                let t = Self.quantities["blood_pressure_\(part)"]!
                if interval == "none" {
                    o[part] = try await samples(t, start, end, limit: limit)
                } else {
                    o[part] = try await periods(t, start, end, interval)
                }
            }
        default:
            guard let t = Self.quantities[type] else {
                throw DeviceError("health has no type \(type); see the tool's description for the list")
            }
            o["unit"] = .string(t.unitName)
            if interval == "none" {
                o["samples"] = try await samples(t, start, end, limit: limit)
            } else {
                o[t.cumulative ? "totals" : "averages"] = try await periods(t, start, end, interval)
            }
        }
        return .object(o)
    }

    private func components(_ interval: String) throws -> DateComponents {
        switch interval {
        case "hour": return DateComponents(hour: 1)
        case "day": return DateComponents(day: 1)
        case "week": return DateComponents(day: 7)
        case "month": return DateComponents(month: 1)
        default: throw DeviceError("interval is hour, day, week, month or none")
        }
    }

    /// Totals or averages per period, oldest first, leaving out empty periods.
    private func periods(_ t: Quantity, _ start: Date, _ end: Date, _ interval: String) async throws -> JSONValue {
        let step = try components(interval)
        let cal = Calendar.current
        let anchor = interval == "hour" ? cal.dateInterval(of: .hour, for: start)!.start : cal.startOfDay(for: start)
        let d = HKStatisticsCollectionQueryDescriptor(
            predicate: .quantitySample(type: t.type, predicate: HKQuery.predicateForSamples(withStart: start, end: end)),
            options: t.cumulative ? .cumulativeSum : [.discreteAverage, .discreteMin, .discreteMax],
            anchorDate: anchor, intervalComponents: step)
        let collection = try await d.result(for: store)
        var out: [JSONValue] = []
        collection.enumerateStatistics(from: anchor, to: end) { s, _ in
            let label = interval == "hour" ? DeviceDates.format(s.startDate) : DeviceDates.day(s.startDate)
            if t.cumulative {
                if let v = self.value(s.sumQuantity(), t) { out.append(["start": .string(label), "value": v]) }
            } else if let avg = self.value(s.averageQuantity(), t) {
                var o: [String: JSONValue] = ["start": .string(label), "average": avg]
                if let v = self.value(s.minimumQuantity(), t) { o["min"] = v }
                if let v = self.value(s.maximumQuantity(), t) { o["max"] = v }
                out.append(.object(o))
            }
        }
        return .array(out)
    }

    private func samples(_ t: Quantity, _ start: Date, _ end: Date, limit: Int) async throws -> JSONValue {
        let d = HKSampleQueryDescriptor(
            predicates: [.quantitySample(type: t.type, predicate: HKQuery.predicateForSamples(withStart: start, end: end))],
            sortDescriptors: [SortDescriptor(\.endDate, order: .reverse)], limit: limit)
        return .array(try await d.result(for: store).map { s in
            var o: [String: JSONValue] = ["at": .string(DeviceDates.format(s.startDate)), "value": value(s.quantity, t) ?? .null,
                                          "source": .string(s.sourceRevision.source.name)]
            if s.endDate.timeIntervalSince(s.startDate) > 60 { o["end"] = .string(DeviceDates.format(s.endDate)) }
            return .object(o)
        })
    }

    // MARK: Sleep, workouts, mindfulness

    private func stage(_ v: Int) -> String {
        switch HKCategoryValueSleepAnalysis(rawValue: v) {
        case .inBed: return "in_bed"
        case .awake: return "awake"
        case .asleepCore: return "core"
        case .asleepDeep: return "deep"
        case .asleepREM: return "rem"
        default: return "asleep"
        }
    }

    private func sleepRaw(_ start: Date, _ end: Date) async throws -> [HKCategorySample] {
        let d = HKSampleQueryDescriptor(
            predicates: [.categorySample(type: sleep, predicate: HKQuery.predicateForSamples(withStart: start, end: end))],
            sortDescriptors: [SortDescriptor(\.startDate)])
        return try await d.result(for: store)
    }

    private func sleepSamples(_ start: Date, _ end: Date, limit: Int) async throws -> [JSONValue] {
        try await sleepRaw(start, end).suffix(limit).map { s in
            ["start": .string(DeviceDates.format(s.startDate)), "end": .string(DeviceDates.format(s.endDate)),
             "stage": .string(stage(s.value)), "source": .string(s.sourceRevision.source.name)]
        }
    }

    /// Sleep per night, newest first. A night is named by the day it ends on (a sample
    /// that ends after 6 pm counts for the next day). When some samples have stages (an
    /// Apple Watch), only those count, so two sources are not added up.
    private func sleepNights(_ start: Date, _ end: Date) async throws -> [JSONValue] {
        let raw = try await sleepRaw(start, end)
        let cal = Calendar.current
        var nights: [String: [HKCategorySample]] = [:]
        for s in raw {
            let shifted = cal.component(.hour, from: s.endDate) >= 18 ? cal.date(byAdding: .day, value: 1, to: s.endDate)! : s.endDate
            nights[DeviceDates.day(shifted), default: []].append(s)
        }
        let staged: Set<Int> = [HKCategoryValueSleepAnalysis.asleepCore.rawValue, HKCategoryValueSleepAnalysis.asleepDeep.rawValue,
                                HKCategoryValueSleepAnalysis.asleepREM.rawValue]
        return nights.keys.sorted(by: >).map { key in
            var list = nights[key]!
            if list.contains(where: { staged.contains($0.value) }) {
                let sources = Set(list.filter { staged.contains($0.value) }.map { $0.sourceRevision.source.bundleIdentifier })
                list = list.filter { sources.contains($0.sourceRevision.source.bundleIdentifier) }
            }
            var minutes: [String: Double] = [:]
            for s in list { minutes[stage(s.value), default: 0] += s.endDate.timeIntervalSince(s.startDate) / 60 }
            let asleep = minutes.filter { !["in_bed", "awake"].contains($0.key) }.values.reduce(0, +)
            var o: [String: JSONValue] = [
                "night_of": .string(key),
                "asleep_hours": .number((asleep / 6).rounded() / 10),
                "from": .string(DeviceDates.format(list.map(\.startDate).min()!)),
                "to": .string(DeviceDates.format(list.map(\.endDate).max()!)),
            ]
            var stages: [String: JSONValue] = [:]
            for (k, v) in minutes { stages[k] = .number(v.rounded()) }
            o["minutes_by_stage"] = .object(stages)
            return .object(o)
        }
    }

    private func workouts(_ start: Date, _ end: Date, limit: Int) async throws -> [JSONValue] {
        let d = HKSampleQueryDescriptor(
            predicates: [.workout(HKQuery.predicateForSamples(withStart: start, end: end))],
            sortDescriptors: [SortDescriptor(\.startDate, order: .reverse)], limit: limit)
        return try await d.result(for: store).map { w in
            var o: [String: JSONValue] = [
                "activity": .string(activity(w.workoutActivityType)),
                "start": .string(DeviceDates.format(w.startDate)), "end": .string(DeviceDates.format(w.endDate)),
                "minutes": .number((w.duration / 60).rounded()), "source": .string(w.sourceRevision.source.name),
            ]
            if let e = w.statistics(for: HKQuantityType(.activeEnergyBurned))?.sumQuantity() {
                o["active_kcal"] = .number(e.doubleValue(for: .kilocalorie()).rounded())
            }
            for id in [HKQuantityTypeIdentifier.distanceWalkingRunning, .distanceCycling, .distanceSwimming] {
                if let m = w.statistics(for: HKQuantityType(id))?.sumQuantity() {
                    o["distance_km"] = .number((m.doubleValue(for: .meterUnit(with: .kilo)) * 100).rounded() / 100)
                    break
                }
            }
            if let hr = w.statistics(for: HKQuantityType(.heartRate))?.averageQuantity() {
                o["average_heart_rate"] = .number(hr.doubleValue(for: Self.bpm).rounded())
            }
            return .object(o)
        }
    }

    private func activity(_ t: HKWorkoutActivityType) -> String {
        let names: [HKWorkoutActivityType: String] = [
            .running: "running", .walking: "walking", .cycling: "cycling", .swimming: "swimming", .hiking: "hiking",
            .yoga: "yoga", .functionalStrengthTraining: "functional strength training",
            .traditionalStrengthTraining: "strength training", .highIntensityIntervalTraining: "HIIT",
            .elliptical: "elliptical", .rowing: "rowing", .pilates: "pilates", .coreTraining: "core training",
            .dance: "dance", .stairClimbing: "stair climbing", .soccer: "soccer", .basketball: "basketball",
            .tennis: "tennis", .golf: "golf", .crossTraining: "cross training", .mixedCardio: "mixed cardio",
            .mindAndBody: "mind and body", .cooldown: "cooldown", .other: "other",
        ]
        return names[t] ?? "activity \(t.rawValue)"
    }

    private func mindfulSessions(_ start: Date, _ end: Date, limit: Int) async throws -> [JSONValue] {
        let d = HKSampleQueryDescriptor(
            predicates: [.categorySample(type: mindful, predicate: HKQuery.predicateForSamples(withStart: start, end: end))],
            sortDescriptors: [SortDescriptor(\.startDate, order: .reverse)], limit: limit)
        return try await d.result(for: store).map { s in
            ["start": .string(DeviceDates.format(s.startDate)), "minutes": .number((s.endDate.timeIntervalSince(s.startDate) / 60).rounded()),
             "source": .string(s.sourceRevision.source.name)]
        }
    }

    // MARK: Log

    private func log(_ a: DeviceArgs) async throws -> JSONValue {
        let type = try a.require("type")
        guard let v = a.double("value") else { throw DeviceError("value is required") }
        let start = try a.date("start")?.date ?? Date()
        if type == "mindful_minutes" {
            let end = try a.date("end")?.date ?? start.addingTimeInterval(v * 60)
            let at = a.has("start") ? start : end.addingTimeInterval(-v * 60)
            guard store.authorizationStatus(for: mindful) == .sharingAuthorized else { throw notAllowed("Health") }
            try await store.save(HKCategorySample(type: mindful, value: HKCategoryValue.notApplicable.rawValue, start: at, end: end))
            return ["logged": "mindful_minutes", "start": .string(DeviceDates.format(at)), "minutes": .number(v)]
        }
        guard let t = Self.quantities[type], t.writable else {
            let can = Self.quantities.filter { $0.value.writable }.keys.sorted() + ["mindful_minutes"]
            throw DeviceError("health can log \(can.joined(separator: ", ")), not \(type)")
        }
        guard store.authorizationStatus(for: t.type) == .sharingAuthorized else {
            throw DeviceError("Genesis X may not write \(type) to Health. The person can allow it in the Health app › Profile › Apps › Genesis X.")
        }
        let end = try a.date("end")?.date ?? start
        let q = HKQuantity(unit: t.unit, doubleValue: v / t.scale)
        try await store.save(HKQuantitySample(type: t.type, quantity: q, start: start, end: max(end, start)))
        return ["logged": .string(type), "value": .number(v), "unit": .string(t.unitName), "at": .string(DeviceDates.format(start))]
    }
}
#endif
