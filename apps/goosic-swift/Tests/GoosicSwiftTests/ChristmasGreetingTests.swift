import XCTest
@testable import GoosicSwift

final class ChristmasGreetingTests: XCTestCase {
    private func day(_ text: String) -> ChristmasGreeting {
        ChristmasGreeting.today(environment: ["GOOSIC_TODAY": text])
    }

    func testItOpensOnceAYearFromChristmasEve() throws {
        let suite = "goosic.tests.christmas"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defaults.removePersistentDomain(forName: suite)
        defer { defaults.removePersistentDomain(forName: suite) }

        XCTAssertFalse(day("2026-12-23").isDue(in: defaults))
        XCTAssertTrue(day("2026-12-24").isDue(in: defaults))
        // A day it is not due on leaves nothing behind.
        day("2026-12-23").remember(in: defaults)
        XCTAssertTrue(day("2026-12-25").isDue(in: defaults))
        day("2026-12-25").remember(in: defaults)
        XCTAssertFalse(day("2026-12-26").isDue(in: defaults))
        XCTAssertTrue(day("2027-12-25").isDue(in: defaults))
    }

    func testTheSettingsOfferItUntilTwelfthNight() {
        XCTAssertFalse(day("2026-11-30").isOffered)
        XCTAssertTrue(day("2026-12-01").isOffered)
        XCTAssertTrue(day("2027-01-06").isOffered)
        XCTAssertFalse(day("2027-01-07").isOffered)
    }

    func testTheDateIsTheGregorianOneAndABadOverrideIsIgnored() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .current
        let noon = try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: 12, day: 25, hour: 12)))
        for environment in [[:], ["GOOSIC_TODAY": "Christmas"], ["GOOSIC_TODAY": "2026-12"]] {
            let today = ChristmasGreeting.today(noon, environment: environment)
            XCTAssertEqual([Int(today.year), Int(today.month), Int(today.day)], [2026, 12, 25])
        }
    }

    func testThePictureIsBundled() {
        XCTAssertNotNil(GoosicResources.bundle.url(forResource: "Christmas", withExtension: "heic"))
    }
}
