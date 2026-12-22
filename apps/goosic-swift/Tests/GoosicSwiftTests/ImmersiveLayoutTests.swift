import XCTest
@testable import GoosicSwift

/// The same cases as the `immersive` tests in `goosic-shell-support`.
final class ImmersiveLayoutTests: XCTestCase {
    func testTheControlsStandOverTheFootOfTheCover() {
        let size = CGSize(width: 1000, height: 750)
        let at = ImmersiveLayout.layout(size: size, aspect: 1, controls: 230, paneOpen: true)
        XCTAssertEqual(at.cover_x, 0)
        XCTAssertEqual(at.cover_width, 470, accuracy: 1e-9)
        XCTAssertEqual(at.controls_y, 456.05, accuracy: 1e-9)
        XCTAssertGreaterThan(at.pane_x, at.cover_width)
        XCTAssertEqual(at.continues, 282, accuracy: 1e-9)
    }

    func testACoverAloneIsInTheMiddle() {
        let size = CGSize(width: 1280, height: 800)
        let at = ImmersiveLayout.layout(size: size, aspect: 1, controls: 230, paneOpen: false)
        XCTAssertEqual(at.cover_x * 2 + at.cover_width, 1280, accuracy: 1e-9)
    }
}
