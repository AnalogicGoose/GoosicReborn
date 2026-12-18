@testable import GoosicSwift
import XCTest

/// The Mac's side of `SleepHold`; the rule's own cases live beside it in goosic-shell-support.
final class SleepHoldTests: XCTestCase {
    func testASongThatStartsByItselfAfterWakingIsPausedAgain() {
        var hold = SleepHold()
        hold.sleeping(hasTrack: true)
        hold.woke(at: 100)
        XCTAssertTrue(hold.shouldRepause(state: "playing", at: 100.5))
        XCTAssertFalse(hold.shouldRepause(state: "playing", at: 100.9))
        XCTAssertFalse(hold.shouldRepause(state: "paused", at: 102))
    }

    func testHeadphonesReconnectingOnWakeCannotStartIt() {
        var hold = SleepHold()
        hold.sleeping(hasTrack: true)
        XCTAssertFalse(hold.allowsSystemPlay(at: 50), "still asleep")
        hold.woke(at: 100)
        XCTAssertFalse(hold.allowsSystemPlay(at: 103))
        XCTAssertTrue(hold.isHeld)
        XCTAssertTrue(hold.allowsSystemPlay(at: 116))
        XCTAssertFalse(hold.isHeld)
    }

    func testTheListenersOwnPlayEndsTheHold() {
        var hold = SleepHold()
        hold.sleeping(hasTrack: true)
        hold.woke(at: 100)
        hold.release()
        XCTAssertFalse(hold.shouldRepause(state: "playing", at: 101))
        XCTAssertTrue(hold.allowsSystemPlay(at: 101))
    }

    func testNothingIsHeldWhenNoSongWasLoaded() {
        var hold = SleepHold()
        hold.sleeping(hasTrack: false)
        hold.woke(at: 100)
        XCTAssertFalse(hold.shouldRepause(state: "playing", at: 101))
        XCTAssertTrue(hold.allowsSystemPlay(at: 101))
    }
}
