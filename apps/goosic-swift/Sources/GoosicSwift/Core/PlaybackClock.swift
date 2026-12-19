import Combine
import Foundation

/// The playing position the renderer last confirmed, published on its own.
///
/// The position changes once a second for as long as anything plays. Published by the app
/// model, every tick invalidated every view that reads the model, and each one was a dropped
/// frame or more on a scrolling page. Kept here, a tick reaches only the views that show time
/// (the timelines), which observe this object directly.
@MainActor
final class PlaybackClock: ObservableObject {
    @Published var position: Double = 0
}

/// The shared presentation clock and active-line follower for all lyrics views.
///
/// Updated synchronously on every accepted sample, seek, pause, buffering, or track change so
/// neither the side panel nor the full player ever renders a frame behind or triggers a full-list
/// SwiftUI diff on intermediate clock ticks. Only actual line, rest, running-state, or document
/// changes publish to observers; the single active line's `TimelineView` reads `positionMs(at:)`
/// smoothly at display cadence.
@MainActor
final class LyricsClock: ObservableObject {
    /// The last confirmed position (or pending seek target), in seconds. Not `@Published` so
    /// intermediate bridge samples slew the clock silently without invalidating every lyric row.
    private(set) var position: Double = 0
    /// The line currently drawn as active, or `nil` before the first line / for unsynced lyrics.
    @Published private(set) var activeIndex: Int?
    /// Whether the current line has reached its supplied end and the next has not begun.
    @Published private(set) var resting = false
    /// Whether the interpolated presentation clock is actively running.
    @Published private(set) var isRunning = false
    /// Incremented whenever the displayed lyrics document changes (new track, lookup, or import).
    @Published private(set) var documentRevision: UInt64 = 0
    /// Incremented on explicit seeks so seeking within the same line while paused redraws its sweep.
    @Published private(set) var seekRevision: UInt64 = 0

    private var follower = LyricsFollower()
    private var scheduledTask: Task<Void, Never>?

    func positionMs(at date: Date) -> Double {
        follower.positionMs(at: date)
    }

    func load(_ lyrics: GoosicLyrics?, position: Double, frozen: Bool, now: Date = Date()) {
        cancelSchedule()
        self.position = max(0, position)
        if let lyrics {
            follower.load(lines: lyrics.lines, synced: lyrics.synced)
            if lyrics.synced {
                follower.confirm(seconds: self.position, frozen: frozen, now: now, isSeek: true)
            }
        } else {
            follower.clear()
        }
        documentRevision &+= 1
        publishState()
        scheduleNext()
    }

    func confirm(
        position: Double, frozen: Bool, sampledAtMs: Double? = nil,
        isSeek: Bool = false, now: Date = Date()
    ) {
        let clamped = max(0, position)
        let age = isSeek ? 0 : LyricsTiming.sampleAge(now: now, sampledAtMs: sampledAtMs, frozen: frozen)
        let adjusted = clamped + age
        self.position = adjusted
        guard follower.synced, !follower.lines.isEmpty else {
            publishState()
            return
        }
        follower.confirm(seconds: adjusted, frozen: frozen, now: now, isSeek: isSeek)
        if isSeek { seekRevision &+= 1 }
        publishState()
        scheduleNext()
    }

    func freeze(now: Date = Date()) {
        cancelSchedule()
        follower.freeze(at: now)
        if follower.synced {
            position = follower.positionMs(at: now) / 1_000
        }
        publishState()
    }

    func reset() {
        cancelSchedule()
        position = 0
        follower.clear()
        documentRevision &+= 1
        publishState()
    }

    private func publishState() {
        if activeIndex != follower.index { activeIndex = follower.index }
        if resting != follower.resting { resting = follower.resting }
        if isRunning != follower.isRunning { isRunning = follower.isRunning }
    }

    private func cancelSchedule() {
        scheduledTask?.cancel()
        scheduledTask = nil
    }

    private func scheduleNext() {
        cancelSchedule()
        guard let due = follower.nextChange else { return }
        scheduledTask = Task { @MainActor [weak self] in
            guard let self else { return }
            let wait = due.timeIntervalSinceNow
            if wait > 0 {
                try? await Task.sleep(for: .seconds(wait), tolerance: .milliseconds(8))
            }
            guard !Task.isCancelled else { return }
            let now = Date()
            if self.follower.advance(to: now) {
                self.publishState()
            } else if let next = self.follower.nextChange, next <= now.addingTimeInterval(0.002) {
                if self.follower.advance(to: next) {
                    self.publishState()
                }
            }
            self.scheduleNext()
        }
    }
}
