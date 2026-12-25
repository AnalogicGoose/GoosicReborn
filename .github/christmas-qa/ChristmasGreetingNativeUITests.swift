import AppKit
import XCTest

final class ChristmasGreetingNativeUITests: XCTestCase {
    func testForegroundMotionDismissalAndSettingsReplay() throws {
        let app = XCUIApplication()
        app.launchEnvironment = [
            "GOOSIC_TODAY": "2026-12-25", "GOOSIC_DIAGNOSTICS": "0",
            "GOOSIC_SERVICE_PATH": "/tmp/goosic-christmas-qa-service",
            "HTTPS_PROXY": "http://127.0.0.1:9", "HTTP_PROXY": "http://127.0.0.1:9",
        ]
        app.launch()
        app.activate()
        let back = app.buttons["Back to the Music"].firstMatch
        guard back.waitForExistence(timeout: 18) else { XCTFail("Automatic greeting never appeared"); return }
        XCTAssertEqual(app.state, .runningForeground)
        XCTAssertTrue(back.isHittable)
        let sheet = app.sheets.firstMatch
        guard sheet.waitForExistence(timeout: 4) else { XCTFail("No foreground native greeting sheet"); return }
        try expectScene(sheet, name: "automatic", moving: true)
        app.typeKey(.escape, modifierFlags: [])
        XCTAssertTrue(back.waitForNonExistence(timeout: 4), "Escape must dismiss the sheet")
        if back.exists { back.click() }
        attach(app.windows.firstMatch.screenshot(), "after-escape")
        app.typeKey(",", modifierFlags: .command)
        if app.toolbars.buttons["General"].firstMatch.waitForExistence(timeout: 2) {
            app.toolbars.buttons["General"].firstMatch.click()
        }
        let replay = app.buttons["settings.christmasGreeting"].firstMatch
        guard replay.waitForExistence(timeout: 7) else { XCTFail("Settings did not offer View Greeting"); return }
        let reduce = app.checkBoxes["Reduce motion"].firstMatch
        guard reduce.waitForExistence(timeout: 4) else { XCTFail("Settings did not expose Reduce motion"); return }
        if (reduce.value as? String) != "1" { reduce.click() }
        XCTAssertEqual(reduce.value as? String, "1")
        attach(app.windows.firstMatch.screenshot(), "reduce-motion-in-settings")
        replay.click()
        guard back.waitForExistence(timeout: 6) else { XCTFail("Settings did not reopen the greeting"); return }
        XCTAssertEqual(app.state, .runningForeground)
        try expectScene(app.sheets.firstMatch, name: "reduce-motion", moving: false)
        app.typeKey(.return, modifierFlags: [])
        XCTAssertTrue(back.waitForNonExistence(timeout: 4), "Return must dismiss the sheet")
        app.terminate()
        app.launch()
        app.activate()
        Thread.sleep(forTimeInterval: 3.0)
        XCTAssertFalse(back.exists, "A second launch must not repeat the automatic greeting")
        attach(app.windows.firstMatch.screenshot(), "second-launch")
    }

    private func attach(_ shot: XCUIScreenshot, _ name: String) {
        let item = XCTAttachment(screenshot: shot)
        item.name = name
        item.lifetime = .keepAlways
        add(item)
    }
    private func expectScene(_ sheet: XCUIElement, name: String, moving: Bool) throws {
        Thread.sleep(forTimeInterval: 0.75)
        let a = sheet.screenshot()
        attach(a, "\(name)-first")
        Thread.sleep(forTimeInterval: 1.25)
        let b = sheet.screenshot()
        attach(b, "\(name)-later")
        let lhs = try sky(a), rhs = try sky(b)
        let changed = zip(lhs, rhs).reduce(0) { n, v in n + (abs(Int(v.0) - Int(v.1)) > 3 ? 1 : 0) }
        print("\(name): \(changed) significantly changed sky channels of \(lhs.count)")
        if moving { XCTAssertGreaterThan(changed, 25, "Foreground artwork should animate") }
        else { XCTAssertEqual(changed, 0, "Reduced-motion artwork should be still") }
    }
    private func sky(_ shot: XCUIScreenshot) throws -> [UInt8] {
        let raw = try XCTUnwrap(shot.image.tiffRepresentation)
        let cg = try XCTUnwrap(NSBitmapImageRep(data: raw)?.cgImage)
        let w = CGFloat(cg.width), h = CGFloat(cg.height)
        let portion = try XCTUnwrap(cg.cropping(to: CGRect(x: w*0.18, y: h*0.10, width: w*0.64, height: h*0.45).integral))
        // Only the scene, not the button, cursor, window chrome or changing clock.
        let width = 320, height = 150
        var rgba = [UInt8](repeating: 0, count: width * height * 4)
        try rgba.withUnsafeMutableBytes { buf in
            let ctx = try XCTUnwrap(CGContext(data: buf.baseAddress, width: width, height: height,
                bitsPerComponent: 8, bytesPerRow: 4*width, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            ctx.draw(portion, in: CGRect(x: 0, y: 0, width: CGFloat(width), height: CGFloat(height)))
        }
        return rgba
    }
}
