import Foundation
import GoosicShellSupportFFI

/// Keeps a song paused for sleep paused after the Mac wakes: `SleepHold` in goosic-shell-support,
/// which Windows and Linux ask too.
///
/// Pausing as the Mac goes to sleep is a request the renderer handles later, and sleep does not
/// wait for it, so WebKit could still resume the song on wake; and headphones reconnecting on wake
/// send Play through Now Playing as if the listener had pressed it. While the hold stands, a sample
/// that says the song is playing is paused again, and a Play from Now Playing or a media key is
/// turned down until a little after the wake. Goosic's own Play, or choosing a song, ends it.
struct SleepHold {
    private var state = GoosicSleepHold(
        held: false, woke: false, woke_at: 0, has_repaused: false, repaused_at: 0
    )

    /// Seconds on a clock that only moves forward. It stands still while the Mac sleeps, which
    /// the rule never needs to measure.
    static func now() -> Double { ProcessInfo.processInfo.systemUptime }

    var isHeld: Bool { state.held }

    mutating func sleeping(hasTrack: Bool) {
        goosic_sleep_hold_sleeping(&state, hasTrack)
    }

    mutating func woke(at now: Double = SleepHold.now()) {
        goosic_sleep_hold_woke(&state, now)
    }

    mutating func release() {
        goosic_sleep_hold_release(&state)
    }

    /// Whether a confirmed sample shows the renderer playing on its own, so it must be paused.
    mutating func shouldRepause(state sampleState: String, at now: Double = SleepHold.now()) -> Bool {
        goosic_sleep_hold_should_repause(&state, sampleState, now)
    }

    /// Whether a Play from Now Playing or a media key is honoured.
    mutating func allowsSystemPlay(at now: Double = SleepHold.now()) -> Bool {
        goosic_sleep_hold_allows_system_play(&state, now)
    }
}
