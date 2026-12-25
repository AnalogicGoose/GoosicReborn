import Foundation
import GoosicShellSupportFFI

/// When Goosic says Merry Christmas. The dates are `goosic-shell-support`'s, which Windows asks
/// too; this brings it the listener's own calendar and remembers the year.
struct ChristmasGreeting {
    static let greetedKey = "goosic.christmas.greeted"

    let year: Int32
    let month: UInt8
    let day: UInt8

    /// Today, or the day `GOOSIC_TODAY=2026-12-25` names, for development.
    static func today(
        _ now: Date = Date(),
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) -> ChristmasGreeting {
        let named = environment["GOOSIC_TODAY"]?.split(separator: "-").compactMap { Int($0) } ?? []
        if named.count == 3, let year = Int32(exactly: named[0]),
           let month = UInt8(exactly: named[1]), let day = UInt8(exactly: named[2]) {
            return ChristmasGreeting(year: year, month: month, day: day)
        }
        // Christmas is a date of this calendar, whichever one the Mac is set to show.
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .current
        let parts = calendar.dateComponents([.year, .month, .day], from: now)
        return ChristmasGreeting(
            year: Int32(parts.year ?? 0), month: UInt8(parts.month ?? 1), day: UInt8(parts.day ?? 1))
    }

    /// Whether the settings offer the greeting.
    var isOffered: Bool { goosic_christmas_greeting_offered(year, month, day) }

    /// Whether the greeting should open by itself now.
    func isDue(in defaults: UserDefaults = .standard) -> Bool { yearDue(in: defaults) != 0 }

    /// Keeps the greeting from opening by itself again this year.
    func remember(in defaults: UserDefaults = .standard) {
        let year = yearDue(in: defaults)
        if year != 0 { defaults.set(Int(year), forKey: Self.greetedKey) }
    }

    private func yearDue(in defaults: UserDefaults) -> Int32 {
        let greeted = Int32(exactly: defaults.integer(forKey: Self.greetedKey)) ?? 0
        return goosic_christmas_greeting_due(year, month, day, greeted)
    }
}
