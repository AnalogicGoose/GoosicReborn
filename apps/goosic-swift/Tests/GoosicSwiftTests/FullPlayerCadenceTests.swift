#if os(macOS)
import XCTest
@testable import GoosicSwift

/// The line being sung redraws at most sixty times a second, without ever stalling for a
/// third frame on a 120 Hz display. A `TimelineView` with a minimum interval could either keep
/// a fixed grid of due times or count from its last redraw; both are simulated here, with the
/// frame timing jitter a real display has.
final class FullPlayerCadenceTests: XCTestCase {
    private enum Schedule { case grid, sinceLastRedraw }

    /// The redraw times in one second of frames at `hertz`, each up to `jitter` seconds early.
    private func redraws(hertz: Double, jitter: Double, schedule: Schedule) -> [Double] {
        let interval = NativeMacLyricMotion.sweepInterval
        var generator = SystemRandomNumberGenerator()
        var fired: [Double] = []
        var due = -Double.infinity
        for frame in 0..<Int(hertz) {
            let time = Double(frame) / hertz - Double.random(in: 0...jitter, using: &generator)
            guard time >= due else { continue }
            fired.append(time)
            switch schedule {
            case .grid:
                // Due times every `interval` from the first redraw, the next one still ahead.
                let origin = fired[0]
                due = origin + ((time - origin) / interval).rounded(.down) * interval + interval
            case .sinceLastRedraw:
                due = time + interval
            }
        }
        return fired
    }

    func testProMotionDrawsTheSweepAboutSixtyTimesASecondAndNeverWaitsThreeFrames() {
        for schedule in [Schedule.grid, .sinceLastRedraw] {
            let fired = redraws(hertz: 120, jitter: 0.0004, schedule: schedule)
            XCTAssertGreaterThanOrEqual(fired.count, 59, "\(schedule)")
            XCTAssertLessThanOrEqual(fired.count, 65, "\(schedule)")
            let longest = zip(fired, fired.dropFirst()).map { $1 - $0 }.max() ?? 0
            // Two 120 Hz frames plus jitter, never three.
            XCTAssertLessThan(longest, 2.5 / 120, "\(schedule)")
        }
    }

    func testASixtyHertzDisplayStillDrawsTheSweepOnEveryFrame() {
        for schedule in [Schedule.grid, .sinceLastRedraw] {
            XCTAssertEqual(redraws(hertz: 60, jitter: 0.0004, schedule: schedule).count, 60, "\(schedule)")
        }
    }
}
#endif
