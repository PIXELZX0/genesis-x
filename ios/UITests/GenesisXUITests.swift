import XCTest

/// Drives the app on a simulator. The connect screen needs no server; the sign-in
/// test runs only when a test server is given, e.g.
/// `TEST_RUNNER_GX_UI_SERVER=http://127.0.0.1:18090 TEST_RUNNER_GX_UI_EMAIL=… TEST_RUNNER_GX_UI_PASSWORD=… xcodebuild test …`.
final class GenesisXUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    func launch() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-gx-reset", "-AppleLanguages", "(en)"]
        app.launch()
        return app
    }

    func testConnectScreenShowsFirst() {
        let app = launch()
        XCTAssertTrue(app.textFields["server-address"].waitForExistence(timeout: 10))
        XCTAssertTrue(app.buttons["connect"].exists)
    }

    func testUnreachableServerShowsAnError() {
        let app = launch()
        let field = app.textFields["server-address"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        field.tap()
        field.typeText("http://127.0.0.1:9")
        app.buttons["connect"].tap()
        XCTAssertTrue(app.staticTexts["connect-error"].waitForExistence(timeout: 40))
    }

    func testSignInAndBrowse() throws {
        let env = ProcessInfo.processInfo.environment
        guard let server = env["GX_UI_SERVER"], let email = env["GX_UI_EMAIL"], let password = env["GX_UI_PASSWORD"] else {
            throw XCTSkip("GX_UI_SERVER, GX_UI_EMAIL and GX_UI_PASSWORD are not set")
        }
        let app = launch()
        let field = app.textFields["server-address"]
        XCTAssertTrue(field.waitForExistence(timeout: 10))
        field.tap()
        field.typeText(server)
        app.buttons["connect"].tap()

        let emailField = app.textFields["email"]
        XCTAssertTrue(emailField.waitForExistence(timeout: 20))
        emailField.tap()
        emailField.typeText(email)
        let pw = app.secureTextFields["password"]
        pw.tap()
        pw.typeText(password)
        app.buttons["sign-in"].tap()

        // Signed in: the tabs (iPhone) or the sidebar (iPad) show the sections.
        let agents = app.buttons["Agents"]
        XCTAssertTrue(agents.waitForExistence(timeout: 20))
        agents.tap()
        app.buttons["Approvals"].firstMatch.tap()
        // The iPhone keeps computers under More; the iPad's sidebar lists them.
        let more = app.buttons["More"]
        if more.exists { more.tap() }
        let computers = app.buttons["Computers"].firstMatch
        XCTAssertTrue(computers.waitForExistence(timeout: 10))
        computers.tap()
    }
}
