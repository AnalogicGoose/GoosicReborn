import XCTest

final class GoosicSidebarUITests: XCTestCase {
    private let fixturePlaylist = "Fixture playlist 40"

    override func setUpWithError() throws {
        continueAfterFailure = false
    }

    func testPinnedAccountRemainsUsableAfterScrollingToFinalPlaylist() throws {
        let app = launchFixture(appearance: "dark")

        let account = app.descendants(matching: .any).matching(identifier: "sidebar.account").firstMatch
        XCTAssertTrue(account.waitForExistence(timeout: 5))

        let finalPlaylist = app.buttons["sidebar.playlist.ui-test-playlist-40"]
        for _ in 0..<12 where !finalPlaylist.exists {
            app.windows.firstMatch.swipeUp()
        }
        XCTAssertTrue(finalPlaylist.waitForExistence(timeout: 2))

        account.click()
        XCTAssertTrue(app.menuItems["Settings…"].firstMatch.waitForExistence(timeout: 3))
    }

    func testFixtureRendersInLightAppearance() throws {
        let app = launchFixture(appearance: "light")
        XCTAssertTrue(app.descendants(matching: .any).matching(identifier: "sidebar.account").firstMatch.waitForExistence(timeout: 5))
    }

    func testCollectionWithInspectorKeepsPlaybackAndQueueEditingReachable() throws {
        let app = XCUIApplication()
        app.launchEnvironment = ["GOOSIC_UI_FIXTURE": "quality", "GOOSIC_DIAGNOSTICS": "0",
                                 "GOOSIC_UI_APPEARANCE": "light"]
        app.launch()
        let play = app.buttons["Play"].firstMatch
        XCTAssertTrue(play.waitForExistence(timeout: 5))
        XCTAssertTrue(play.isHittable)
        let clear = app.buttons["Clear Up Next"]
        XCTAssertTrue(clear.isHittable)
        clear.click()
        let undo = app.buttons["Undo clearing Up Next"]
        XCTAssertTrue(undo.waitForExistence(timeout: 2))
        undo.click()
        XCTAssertFalse(undo.exists)
        let attachment = XCTAttachment(screenshot: app.windows.firstMatch.screenshot())
        attachment.name = "Collection with Up Next"
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    func testFullPlayerReopensWithLyricsAndReachableWindowControls() {
        let app = XCUIApplication()
        app.launchEnvironment = ["GOOSIC_UI_FIXTURE": "quality", "GOOSIC_DIAGNOSTICS": "0"]
        app.launch()
        let open = app.buttons["Open full-screen player"].firstMatch
        let close = app.buttons["Close full-screen player"].firstMatch
        let line = app.staticTexts["Fixture lyric line 1"].firstMatch
        for _ in 0..<2 {
            XCTAssertTrue(open.waitForExistence(timeout: 5))
            open.click()
            XCTAssertTrue(close.waitForExistence(timeout: 3))
            XCTAssertTrue(close.isHittable)
            XCTAssertTrue(line.waitForExistence(timeout: 3))
            XCTAssertFalse(app.buttons["Clear Up Next"].exists)
            close.click()
            XCTAssertTrue(close.waitForNonExistence(timeout: 3))
            XCTAssertTrue(app.buttons["Clear Up Next"].waitForExistence(timeout: 3))
        }
    }

    func testPlaylistSubmenuStaysOpen() {
        let app = XCUIApplication()
        app.launchEnvironment = ["GOOSIC_UI_FIXTURE": "quality", "GOOSIC_DIAGNOSTICS": "0"]
        app.launchEnvironment["GOOSIC_TEST_MENU_TICKS"] = "1"
        app.launch()
        checkPlaylistHover(app, identifier: "player.more")
        app.buttons["Open full-screen player"].firstMatch.click()
        checkPlaylistHover(app, identifier: "fullPlayer.more")
    }

    private func checkPlaylistHover(_ app: XCUIApplication, identifier: String) {
        let more = app.descendants(matching: .any).matching(identifier: identifier).firstMatch
        XCTAssertTrue(more.waitForExistence(timeout: 5))
        more.click()
        let add = app.menuItems["Add to Playlist"].firstMatch
        XCTAssertTrue(add.waitForExistence(timeout: 3))
        add.hover()
        let destination = app.menuItems["Fixture playlist 03"].firstMatch
        XCTAssertTrue(destination.waitForExistence(timeout: 3))
        destination.hover()
        XCTAssertFalse(destination.waitForNonExistence(timeout: 2))
        app.typeKey(.escape, modifierFlags: [])
        app.typeKey(.escape, modifierFlags: [])
    }

    func testSettingsWindowExposesAllThemeChoices() throws {
        let app = launchFixture(appearance: "light")
        // Settings is a window of its own, reached by ⌘, or the account menu, not a sidebar row.
        XCTAssertFalse(app.buttons["sidebar.route.settings"].exists)
        app.typeKey(",", modifierFlags: .command)
        // The window reopens on whichever tab was last chosen, so pick General explicitly.
        let general = app.toolbars.buttons["General"].firstMatch
        XCTAssertTrue(general.waitForExistence(timeout: 3))
        general.click()
        let theme = app.popUpButtons["settings.theme"]
        XCTAssertTrue(theme.waitForExistence(timeout: 3))
        theme.click()
        XCTAssertTrue(app.menuItems["System"].exists)
        XCTAssertTrue(app.menuItems["Light"].exists)
        XCTAssertTrue(app.menuItems["Dark"].exists)
        app.typeKey(.escape, modifierFlags: [])
    }

    private func launchFixture(appearance: String) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchEnvironment = ["GOOSIC_UI_FIXTURE": "sidebar", "GOOSIC_DIAGNOSTICS": "0", "GOOSIC_UI_APPEARANCE": appearance]
        app.launch()
        return app
    }

    override func tearDown() {
        guard (testRun?.failureCount ?? 0) > 0 else { return }
        let attachment = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        attachment.name = "Sidebar failure"
        attachment.lifetime = .keepAlways
        add(attachment)
    }
}
