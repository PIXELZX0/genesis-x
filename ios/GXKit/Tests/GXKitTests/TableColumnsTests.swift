import XCTest
@testable import GXKit

/// The column widths a Markdown table in a chat message is drawn with.
final class TableColumnsTests: XCTestCase {
    func testColumnsThatFitKeepTheirWidth() {
        XCTAssertEqual(TableColumns.widths(natural: [60, 120], available: 340), [60, 120])
        XCTAssertEqual(TableColumns.widths(natural: [60, 120], available: nil), [60, 120])
        // A long cell is capped even when there is room, and wraps.
        XCTAssertEqual(TableColumns.widths(natural: [60, 900], available: 2000), [60, 280])
        XCTAssertEqual(TableColumns.widths(natural: [60, 900], available: nil), [60, 280])
    }

    func testWideColumnsShareWhatTheNarrowOnesLeave() {
        // The screenshot in issue #1: a short label column and two long ones on a phone.
        XCTAssertEqual(TableColumns.widths(natural: [70, 600, 800], available: 340), [70, 135, 135])
        XCTAssertEqual(TableColumns.widths(natural: [100, 600], available: 340), [100, 240])
        XCTAssertEqual(TableColumns.widths(natural: [300, 300], available: 340), [170, 170])
        let w = TableColumns.widths(natural: [50, 90, 500, 500], available: 400)
        XCTAssertEqual(w, [50, 90, 130, 130])
        XCTAssertEqual(w.reduce(0, +), 400)
    }

    func testNoColumnIsSqueezedBelowTheFloor() {
        // Eight long columns do not fit a phone: each keeps 72 and the table scrolls.
        let w = TableColumns.widths(natural: Array(repeating: 400, count: 8), available: 340)
        XCTAssertEqual(w, Array(repeating: 72, count: 8))
        // A column narrower than the floor keeps its own width.
        XCTAssertEqual(TableColumns.widths(natural: [30, 400, 400, 400, 400, 400], available: 300), [30, 72, 72, 72, 72, 72])
    }

    func testEmptyTable() {
        XCTAssertEqual(TableColumns.widths(natural: [], available: 340), [])
        XCTAssertEqual(TableColumns.widths(natural: [0, 0], available: 340), [0, 0])
    }
}
