import XCTest
@testable import GXKit

final class DeviceTests: XCTestCase {
    let seoul = TimeZone(identifier: "Asia/Seoul")!
    let gmt = TimeZone(identifier: "GMT")!

    func testDatesTheToolsAccept() throws {
        let z = try XCTUnwrap(DeviceDates.parse("2026-03-01T09:30:00+09:00", in: gmt))
        XCTAssertFalse(z.dateOnly)
        XCTAssertEqual(z.date.timeIntervalSince1970, 1_772_325_000)
        XCTAssertEqual(DeviceDates.parse("2026-03-01T00:30:00Z")?.date, z.date)
        XCTAssertEqual(DeviceDates.parse("2026-03-01T00:30:00.250Z")?.date.timeIntervalSince1970, 1_772_325_000.25)
        // Without an offset: the phone's time zone.
        XCTAssertEqual(DeviceDates.parse("2026-03-01T09:30:00", in: seoul)?.date, z.date)
        XCTAssertEqual(DeviceDates.parse("2026-03-01 09:30", in: seoul)?.date, z.date)
        XCTAssertEqual(DeviceDates.parse("2026-03-01T09:30+09:00", in: gmt)?.date, z.date)
        // A day starts at midnight where the phone is.
        let day = try XCTUnwrap(DeviceDates.parse("2026-03-01", in: seoul))
        XCTAssertTrue(day.dateOnly)
        XCTAssertEqual(day.date.timeIntervalSince1970, 1_772_290_800)
        XCTAssertEqual(day.components.day, 1)
        XCTAssertNil(DeviceDates.parse("2026-02-30", in: seoul))
        XCTAssertNil(DeviceDates.parse("tomorrow"))

        XCTAssertEqual(DeviceDates.format(z.date, in: seoul), "2026-03-01T09:30:00+09:00")
        XCTAssertEqual(DeviceDates.format(z.date, in: gmt), "2026-03-01T00:30:00Z")
        XCTAssertEqual(DeviceDates.day(day.date, in: seoul), "2026-03-01")
    }

    func testCallsAndReplies() throws {
        let msg = try JSONDecoder().decode(JSONValue.self, from: Data(#"{"type":"call","id":7,"service":"music","action":"search","args":{"query":"  Jazz ","limit":"3","types":["songs"],"notes":null,"phones":[{"label":"work","value":"010"},{"value":" "}]}}"#.utf8))
        let call = try XCTUnwrap(DeviceCall(msg))
        XCTAssertEqual(call.id, 7)
        XCTAssertEqual(call.service, .music)
        XCTAssertEqual(call.service?.tool, "apple_music")
        XCTAssertEqual(call.action, "search")
        XCTAssertEqual(call.args.string("query"), "Jazz")
        XCTAssertEqual(call.args.limit(default: 10), 3)
        XCTAssertEqual(call.args.strings("types"), ["songs"])
        XCTAssertTrue(call.args.has("notes"))
        XCTAssertTrue(call.args.isNull("notes"))
        XCTAssertNil(call.args.string("notes"))
        XCTAssertFalse(call.args.has("missing"))
        XCTAssertEqual(call.args.labelled("phones")?.count, 1)
        XCTAssertEqual(call.args.labelled("phones")?.first?.label, "work")
        XCTAssertThrowsError(try call.args.require("title"))
        XCTAssertThrowsError(try call.args.date("query"))
        XCTAssertEqual(DeviceArgs(["limit": 9999]).limit(default: 10, max: 25), 25)
        XCTAssertNil(DeviceCall(["type": "hello"]))
        XCTAssertNil(DeviceCall(["type": "call", "id": 1, "service": "fax", "action": "x"])?.service)

        let hello = try JSONDecoder().decode(JSONValue.self, from: Data(DeviceMessage.hello(name: "iPhone", model: "iPhone", services: [.calendar, .health]).utf8))
        XCTAssertEqual(hello["type"], "hello")
        XCTAssertEqual(hello["services"], ["calendar", "health"])
        let ok = try JSONDecoder().decode(JSONValue.self, from: Data(DeviceMessage.result(7, ["n": 1]).utf8))
        XCTAssertEqual(ok["id"]?.number, 7)
        XCTAssertEqual(ok["result"]?["n"]?.number, 1)
        let err = try JSONDecoder().decode(JSONValue.self, from: Data(DeviceMessage.error(8, "no").utf8))
        XCTAssertEqual(err["error"], "no")
        XCTAssertEqual(Set(DeviceService.allCases.map(\.tool)), ["calendar", "reminders", "location", "contacts", "apple_music", "health"])
    }
}
