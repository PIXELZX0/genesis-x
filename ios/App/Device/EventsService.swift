#if os(iOS)
import EventKit
import Foundation
import GXKit

/// The `calendar` and `reminders` tools, through EventKit.
final class EventsService: @unchecked Sendable {
    private let store = EKEventStore()
    private var tz: TimeZone { .current }

    private func allowed(_ type: EKEntityType) -> Bool {
        EKEventStore.authorizationStatus(for: type) == .fullAccess
    }

    func authorize(_ type: EKEntityType) async throws {
        if allowed(type) { return }
        let granted: Bool
        if type == .event {
            granted = try await store.requestFullAccessToEvents()
        } else {
            granted = try await store.requestFullAccessToReminders()
        }
        guard granted else { throw notAllowed(type == .event ? "Calendars" : "Reminders") }
    }

    // MARK: Calendar

    func calendar(_ action: String, _ a: DeviceArgs) async throws -> JSONValue {
        guard allowed(.event) else { throw notAllowed("Calendars") }
        switch action {
        case "list_calendars":
            let def = store.defaultCalendarForNewEvents?.calendarIdentifier
            return .array(store.calendars(for: .event).map { c in
                ["id": .string(c.calendarIdentifier), "title": .string(c.title), "account": .string(c.source.title),
                 "writable": .bool(c.allowsContentModifications), "default": .bool(c.calendarIdentifier == def)]
            })
        case "list_events":
            let start = try a.date("start", in: tz)?.date ?? Calendar.current.startOfDay(for: Date())
            var end = try a.date("end", in: tz).map { $0.dateOnly ? endOfDay($0.date) : $0.date }
                ?? Calendar.current.date(byAdding: .day, value: 8, to: Calendar.current.startOfDay(for: Date()))!
            if end <= start { end = endOfDay(start) }
            let cals = try a.string("calendar_id").map { [try findCalendar($0, .event)] }
            var events = store.events(matching: store.predicateForEvents(withStart: start, end: end, calendars: cals))
                .sorted { $0.startDate < $1.startDate }
            if let q = a.string("query")?.lowercased() {
                events = events.filter { e in [e.title, e.location, e.notes].contains { $0?.lowercased().contains(q) ?? false } }
            }
            let limit = a.limit(default: 100)
            var out: [String: JSONValue] = [
                "time_zone": .string(tz.identifier), "from": .string(DeviceDates.format(start, in: tz)), "to": .string(DeviceDates.format(end, in: tz)),
                "events": .array(events.prefix(limit).map(json)),
            ]
            if events.count > limit { out["more"] = .number(Double(events.count - limit)) }
            return .object(out)
        case "create_event":
            let e = EKEvent(eventStore: store)
            e.title = try a.require("title")
            guard let start = try a.date("start", in: tz) else { throw DeviceError("start is required") }
            e.isAllDay = a.bool("all_day") ?? start.dateOnly
            e.startDate = start.date
            if let end = try a.date("end", in: tz) {
                e.endDate = end.date
            } else {
                e.endDate = e.isAllDay ? start.date : start.date.addingTimeInterval(3600)
            }
            if let id = a.string("calendar_id") {
                e.calendar = try findCalendar(id, .event)
            } else if let c = store.defaultCalendarForNewEvents {
                e.calendar = c
            } else {
                throw DeviceError("there is no default calendar; pass calendar_id from list_calendars")
            }
            try apply(a, to: e)
            try store.save(e, span: .thisEvent, commit: true)
            return json(e)
        case "update_event":
            let e = try event(a.require("id"))
            if let t = a.string("title") { e.title = t }
            let duration = e.endDate.timeIntervalSince(e.startDate)
            if let all = a.bool("all_day") { e.isAllDay = all }
            if let s = try a.date("start", in: tz) {
                e.startDate = s.date
                if !a.has("end") { e.endDate = s.date.addingTimeInterval(duration) }
            }
            if let end = try a.date("end", in: tz) { e.endDate = end.date }
            if let id = a.string("calendar_id") { e.calendar = try findCalendar(id, .event) }
            try apply(a, to: e)
            try store.save(e, span: span(a), commit: true)
            return json(e)
        case "delete_event":
            let e = try event(a.require("id"))
            let title = e.title ?? ""
            try store.remove(e, span: span(a), commit: true)
            return ["deleted": .string(title)]
        default:
            throw unknownAction("calendar", action)
        }
    }

    private func apply(_ a: DeviceArgs, to e: EKEvent) throws {
        if a.has("location") { e.location = a.string("location") }
        if a.has("notes") { e.notes = a.string("notes") }
        if a.has("url") { e.url = a.string("url").flatMap(URL.init(string:)) }
        if let alerts = a.ints("alerts") {
            e.alarms = alerts.map { EKAlarm(relativeOffset: TimeInterval(-$0 * 60)) }
        }
        if e.endDate < e.startDate { throw DeviceError("end is before start") }
    }

    private func span(_ a: DeviceArgs) -> EKSpan { a.string("span") == "future" ? .futureEvents : .thisEvent }

    private func endOfDay(_ d: Date) -> Date {
        Calendar.current.date(byAdding: .day, value: 1, to: Calendar.current.startOfDay(for: d))!
    }

    private func findCalendar(_ id: String, _ type: EKEntityType) throws -> EKCalendar {
        guard let c = store.calendar(withIdentifier: id), c.allowedEntityTypes.contains(type == .event ? .event : .reminder) else {
            throw DeviceError("no \(type == .event ? "calendar" : "reminder list") with id \(id)")
        }
        return c
    }

    /// An event id: the event's identifier, and for an occurrence of a repeating event
    /// `|` and when that occurrence starts (seconds since 1970), so a change can be for
    /// that one occurrence.
    private func eventID(_ e: EKEvent) -> String {
        let id = e.eventIdentifier ?? e.calendarItemIdentifier
        guard e.hasRecurrenceRules, let at = e.occurrenceDate else { return id }
        return "\(id)|\(Int(at.timeIntervalSince1970))"
    }

    private func event(_ id: String) throws -> EKEvent {
        let parts = id.split(separator: "|", maxSplits: 1).map(String.init)
        if parts.count == 2, let secs = Double(parts[1]) {
            let at = Date(timeIntervalSince1970: secs)
            let pred = store.predicateForEvents(withStart: at.addingTimeInterval(-86400), end: at.addingTimeInterval(86400), calendars: nil)
            if let e = store.events(matching: pred).first(where: { $0.eventIdentifier == parts[0] && abs(($0.occurrenceDate ?? $0.startDate).timeIntervalSince(at)) < 1 }) {
                return e
            }
        }
        guard let e = store.event(withIdentifier: parts[0]) else { throw DeviceError("no event with id \(id); list_events gives the ids") }
        return e
    }

    private func json(_ e: EKEvent) -> JSONValue {
        var o: [String: JSONValue] = [
            "id": .string(eventID(e)),
            "title": .string(e.title ?? ""),
            "start": .string(e.isAllDay ? DeviceDates.day(e.startDate, in: tz) : DeviceDates.format(e.startDate, in: tz)),
            "end": .string(e.isAllDay ? DeviceDates.day(e.endDate, in: tz) : DeviceDates.format(e.endDate, in: tz)),
            "all_day": .bool(e.isAllDay),
            "calendar": .string(e.calendar?.title ?? ""),
            "calendar_id": .string(e.calendar?.calendarIdentifier ?? ""),
        ]
        if let l = e.location, !l.isEmpty { o["location"] = .string(l) }
        if let n = e.notes, !n.isEmpty { o["notes"] = .string(String(n.prefix(2000))) }
        if let u = e.url { o["url"] = .string(u.absoluteString) }
        if e.hasRecurrenceRules { o["repeats"] = true }
        if let people = e.attendees, !people.isEmpty {
            o["attendees"] = .array(people.map { p in
                .string(p.name ?? p.url.absoluteString.replacingOccurrences(of: "mailto:", with: ""))
            })
        }
        if let alarms = e.alarms, !alarms.isEmpty {
            o["alerts"] = .array(alarms.filter { $0.absoluteDate == nil }.map { .number(Double(Int(-$0.relativeOffset / 60))) })
        }
        return .object(o)
    }

    // MARK: Reminders

    func reminders(_ action: String, _ a: DeviceArgs) async throws -> JSONValue {
        guard allowed(.reminder) else { throw notAllowed("Reminders") }
        switch action {
        case "list_lists":
            let def = store.defaultCalendarForNewReminders()?.calendarIdentifier
            return .array(store.calendars(for: .reminder).map { c in
                ["id": .string(c.calendarIdentifier), "title": .string(c.title), "account": .string(c.source.title),
                 "default": .bool(c.calendarIdentifier == def)]
            })
        case "list_reminders":
            let cals = try a.string("list_id").map { [try findCalendar($0, .reminder)] }
            let before = try a.date("due_before", in: tz)?.date
            let status = a.string("status") ?? "incomplete"
            let pred: NSPredicate
            switch status {
            case "completed": pred = store.predicateForCompletedReminders(withCompletionDateStarting: nil, ending: nil, calendars: cals)
            case "all": pred = store.predicateForReminders(in: cals)
            default: pred = store.predicateForIncompleteReminders(withDueDateStarting: nil, ending: before, calendars: cals)
            }
            var list = await fetch(pred)
            if let before, status != "incomplete" {
                list = list.filter { r in r.dueDateComponents.flatMap { Calendar.current.date(from: $0) }.map { $0 < before } ?? false }
            }
            list.sort { x, y in
                let dx = x.dueDateComponents.flatMap { Calendar.current.date(from: $0) } ?? .distantFuture
                let dy = y.dueDateComponents.flatMap { Calendar.current.date(from: $0) } ?? .distantFuture
                return dx != dy ? dx < dy : (x.creationDate ?? .distantPast) < (y.creationDate ?? .distantPast)
            }
            let limit = a.limit(default: 100)
            var out: [String: JSONValue] = ["time_zone": .string(tz.identifier), "reminders": .array(list.prefix(limit).map(json))]
            if list.count > limit { out["more"] = .number(Double(list.count - limit)) }
            return .object(out)
        case "create_reminder":
            let r = EKReminder(eventStore: store)
            r.title = try a.require("title")
            if let id = a.string("list_id") {
                r.calendar = try findCalendar(id, .reminder)
            } else if let c = store.defaultCalendarForNewReminders() {
                r.calendar = c
            } else {
                throw DeviceError("there is no default reminder list; pass list_id from list_lists")
            }
            try apply(a, to: r)
            try store.save(r, commit: true)
            return json(r)
        case "update_reminder":
            let r = try reminder(a.require("id"))
            if let t = a.string("title") { r.title = t }
            if let id = a.string("list_id") { r.calendar = try findCalendar(id, .reminder) }
            try apply(a, to: r)
            try store.save(r, commit: true)
            return json(r)
        case "delete_reminder":
            let r = try reminder(a.require("id"))
            let title = r.title ?? ""
            try store.remove(r, commit: true)
            return ["deleted": .string(title)]
        default:
            throw unknownAction("reminders", action)
        }
    }

    private func fetch(_ pred: NSPredicate) async -> [EKReminder] {
        await withCheckedContinuation { c in
            store.fetchReminders(matching: pred) { c.resume(returning: $0 ?? []) }
        }
    }

    private func reminder(_ id: String) throws -> EKReminder {
        guard let r = store.calendarItem(withIdentifier: id) as? EKReminder else {
            throw DeviceError("no reminder with id \(id); list_reminders gives the ids")
        }
        return r
    }

    private func apply(_ a: DeviceArgs, to r: EKReminder) throws {
        if a.has("notes") { r.notes = a.string("notes") }
        if a.has("url") { r.url = a.string("url").flatMap(URL.init(string:)) }
        if let p = a.string("priority") {
            r.priority = ["high": 1, "medium": 5, "low": 9][p] ?? 0
        }
        if let done = a.bool("completed") { r.isCompleted = done }
        if a.has("due") {
            // Alerts at the old due time go with it.
            for alarm in r.alarms ?? [] where alarm.absoluteDate != nil { r.removeAlarm(alarm) }
            if let due = try a.date("due", in: tz) {
                var c = due.dateOnly ? Calendar.current.dateComponents([.year, .month, .day], from: due.date)
                    : Calendar.current.dateComponents([.year, .month, .day, .hour, .minute], from: due.date)
                c.timeZone = due.dateOnly ? nil : tz
                r.dueDateComponents = c
                if !due.dateOnly { r.addAlarm(EKAlarm(absoluteDate: due.date)) }
            } else {
                r.dueDateComponents = nil
            }
        }
    }

    private func json(_ r: EKReminder) -> JSONValue {
        var o: [String: JSONValue] = [
            "id": .string(r.calendarItemIdentifier),
            "title": .string(r.title ?? ""),
            "completed": .bool(r.isCompleted),
            "list": .string(r.calendar?.title ?? ""),
            "list_id": .string(r.calendar?.calendarIdentifier ?? ""),
        ]
        if let c = r.dueDateComponents, let d = Calendar.current.date(from: c) {
            o["due"] = .string(c.hour == nil ? DeviceDates.day(d, in: tz) : DeviceDates.format(d, in: tz))
        }
        if let n = r.notes, !n.isEmpty { o["notes"] = .string(String(n.prefix(2000))) }
        if let u = r.url { o["url"] = .string(u.absoluteString) }
        switch r.priority {
        case 1...4: o["priority"] = "high"
        case 5: o["priority"] = "medium"
        case 6...9: o["priority"] = "low"
        default: break
        }
        if let at = r.completionDate { o["completed_at"] = .string(DeviceDates.format(at, in: tz)) }
        return .object(o)
    }
}
#endif
