import XCTest
@testable import GXKit

/// The widget format's bindings, conditions and values, as the server, the panel and the
/// widgets read them. The samples are design/widgets/samples.json, which the server's tests
/// check against its own rules.
final class WidgetTests: XCTestCase {
    let data: JSONValue = ["city": "Seoul", "temp": 21, "hourly": [19, 20, 21], "rain": "10%", "ok": false, "items": [["name": "web"]]]

    func testLookupAndBindings() {
        XCTAssertEqual(WidgetTemplate.lookup(data, "city"), "Seoul")
        XCTAssertEqual(WidgetTemplate.lookup(data, "hourly.1"), 20)
        XCTAssertEqual(WidgetTemplate.lookup(data, "items.0.name"), "web")
        XCTAssertNil(WidgetTemplate.lookup(data, "hourly.9"))
        XCTAssertNil(WidgetTemplate.lookup(data, "city.name"))
        // One binding keeps its value's type; text around bindings makes a string.
        XCTAssertEqual(WidgetTemplate.resolve("{{hourly}}", data), [19, 20, 21])
        XCTAssertEqual(WidgetTemplate.resolve(" {{ temp }} ", data), 21)
        XCTAssertEqual(WidgetTemplate.resolve("{{temp}}° in {{city}}", data), "21° in Seoul")
        XCTAssertEqual(WidgetTemplate.fill("{{missing}}!", data), "!")
        XCTAssertEqual(WidgetTemplate.resolve(.number(3), data), 3)
        XCTAssertEqual(WidgetTemplate.whole("{{a.b}}"), "a.b")
        XCTAssertNil(WidgetTemplate.whole("x {{a}}"))
    }

    func testConditionsAndNumbers() {
        XCTAssertTrue(WidgetTemplate.truthy(WidgetTemplate.resolve("{{city}}", data)))
        XCTAssertFalse(WidgetTemplate.truthy(WidgetTemplate.resolve("{{ok}}", data)))
        XCTAssertFalse(WidgetTemplate.truthy(WidgetTemplate.resolve("{{missing}}", data)))
        XCTAssertFalse(WidgetTemplate.truthy(.number(0)))
        XCTAssertFalse(WidgetTemplate.truthy(.array([])))
        XCTAssertEqual(WidgetTemplate.fraction(value: 0.68), 0.68, accuracy: 1e-9)
        XCTAssertEqual(WidgetTemplate.fraction(value: 150, min: 0, max: 100), 1)
        XCTAssertEqual(WidgetTemplate.fraction(value: "25", min: 0, max: 100), 0.25, accuracy: 1e-9)
        XCTAssertEqual(WidgetTemplate.fraction(value: nil), 0)
    }

    func testColorsAndDates() {
        XCTAssertEqual(WidgetTemplate.hex("green", tint: nil), "#22C55E")
        XCTAssertEqual(WidgetTemplate.hex("accent", tint: "#93C5FD"), "#93C5FD")
        XCTAssertEqual(WidgetTemplate.hex("accent", tint: nil), "#FAFAFA")
        XCTAssertNil(WidgetTemplate.hex("#12345", tint: nil))
        let c = WidgetTemplate.rgba("#FF000080")!
        XCTAssertEqual(c.0, 1)
        XCTAssertEqual(c.3, 128.0 / 255, accuracy: 1e-9)
        XCTAssertNotNil(WidgetTemplate.date("2026-12-18T09:30:00Z"))
        XCTAssertNotNil(WidgetTemplate.date("2026-12-18T09:30:00.123+09:00"))
        XCTAssertNotNil(WidgetTemplate.date("2026-12-30"))
        XCTAssertEqual(WidgetTemplate.date(.number(1_800_000_000))?.timeIntervalSince1970, 1_800_000_000)
    }

    func testFamilies() {
        XCTAssertEqual(WidgetFamilyName.of(["families": ["medium", "circular", "nope"]]), [.medium, .circular])
        XCTAssertEqual(WidgetFamilyName.of([:]), [.small, .medium, .large])
        let layout: JSONValue = ["body": ["type": "text", "text": "a"], "circular": ["type": "gauge", "value": 1]]
        XCTAssertEqual(WidgetTemplate.body(layout, .circular)?["type"], "gauge")
        XCTAssertEqual(WidgetTemplate.body(layout, .small)?["type"], "text")
    }

    /// Every sample decodes as the server sends widgets, and every binding it draws has data.
    func testSamples() throws {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { root.deleteLastPathComponent() }
        let samples = try JSONDecoder().decode([JSONValue].self, from: Data(contentsOf: root.appendingPathComponent("design/widgets/samples.json")))
        XCTAssertFalse(samples.isEmpty)
        for s in samples {
            let name = s["name"]?.string ?? "?"
            let layout = try XCTUnwrap(s["layout"], name)
            let data = s["data"] ?? [:]
            for f in WidgetFamilyName.of(layout) {
                let body = try XCTUnwrap(WidgetTemplate.body(layout, f), "\(name) \(f)")
                walk(body, data, name)
            }
            let w: JSONValue = ["id": "x", "org_id": "o", "name": .string(name), "description": "", "layout": layout, "data": data,
                                "data_updated_at": "2026-12-18T09:30:00Z", "created_at": "", "updated_at": ""]
            XCTAssertNoThrow(try w.decode(CustomWidget.self), name)
        }
    }

    private func walk(_ n: JSONValue, _ scope: JSONValue, _ name: String) {
        if n["type"] == "list" {
            let items = WidgetTemplate.resolve(n["items"], scope)?.array ?? []
            XCTAssertFalse(items.isEmpty, "\(name): list without items")
            if var o = scope.object, let item = n["item"] {
                o["item"] = items.first ?? .null
                o["index"] = 1
                walk(item, .object(o), name)
            }
            return
        }
        for key in ["text", "value", "values", "name", "at", "label"] {
            guard let s = n[key]?.string else { continue }
            let ns = NSString(string: s)
            let re = try! NSRegularExpression(pattern: #"\{\{\s*([A-Za-z0-9_.-]+)\s*\}\}"#)
            for m in re.matches(in: s, range: NSRange(location: 0, length: ns.length)) {
                let path = ns.substring(with: m.range(at: 1))
                XCTAssertNotNil(WidgetTemplate.lookup(scope, path), "\(name): no data for {{\(path)}}")
            }
        }
        for c in n["children"]?.array ?? [] { walk(c, scope, name) }
    }
}
