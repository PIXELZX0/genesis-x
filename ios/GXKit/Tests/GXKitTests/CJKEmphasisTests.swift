import XCTest
@testable import GXKit

/// Where `CJKEmphasis.prepare` puts its marker (shown as `|` here) before the app parses
/// a message's Markdown.
final class CJKEmphasisTests: XCTestCase {
    func p(_ s: String) -> String { CJKEmphasis.prepare(s).replacingOccurrences(of: CJKEmphasis.marker, with: "|") }

    func testMarksRunsBetweenPunctuationAndCJK() {
        // The message in issue #1's screenshot.
        XCTAssertEqual(p("디자인을 **Genesis X 패널의 실제 렌더러(Widget.tsx)**로 띄워"), "디자인을 **Genesis X 패널의 실제 렌더러(Widget.tsx)|**로 띄워")
        XCTAssertEqual(p("이것은**(중요)**이다"), "이것은**|(중요)|**이다")
        XCTAssertEqual(p("**「인용」**이다"), "**「인용」|**이다")
        XCTAssertEqual(p("**`code`**는"), "**`code`|**는")
        XCTAssertEqual(p("~~취소(예)~~됨"), "~~취소(예)|~~됨")
        XCTAssertEqual(p("「**強調**」です、**重要!**です"), "「|**強調**|」です、|**重要!|**です")
    }

    func testLeavesEverythingElse() {
        for s in ["**굵게**는", "plain **bold**.", "2 * 3) * 4", "**(a)**b", "한글만 있는 문장", "", "**값** (설명)", "* 목록"] {
            XCTAssertEqual(p(s), s)
        }
        // Escaped delimiters and code spans are not touched.
        XCTAssertEqual(p("\\*\\*(값)\\*\\*은"), "\\*\\*(값)\\*\\*은")
        XCTAssertEqual(p("`a)**b` 그리고 ``x`)**y`` 끝)**로"), "`a)**b` 그리고 ``x`)**y`` 끝)|**로")
        // An unclosed code span is just backticks.
        XCTAssertEqual(p("`열림 **(값)**은"), "`열림 **(값)|**은")
    }
}
