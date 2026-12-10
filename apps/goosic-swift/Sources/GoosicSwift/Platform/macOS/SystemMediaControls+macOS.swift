#if os(macOS)
import AppKit
import Foundation

/// Bridges confirmed Goosic playback to macOS Now Playing and the media keys.
///
/// It publishes through the playback renderer's Media Session rather than
/// `MPNowPlayingInfoCenter`, because WebKit registers a Now Playing player for the renderer that
/// cannot be turned off; see `WebKitNowPlaying`. Commands call the model only; the adapter never
/// reaches either playback host directly.
///
/// System sleep is one more command source. WebKit treats sleep as an interruption of the
/// renderer's media and resumes whatever was playing when the Mac wakes, including the dark
/// wakes of Power Nap, so a song left playing at lid close would start again on its own. Pausing
/// through the model before the Mac sleeps records the listener's pause, which leaves WebKit
/// nothing to resume and keeps a late playing sample from undoing it.
@MainActor
final class SystemMediaControls {
    private weak var model: GoosicAppModel?
    private let publish: (WebKitNowPlayingState) -> Void
    /// Kept for the adapter's lifetime, which is the app's; the closure holds `self` weakly.
    private var sleepObserver: NSObjectProtocol?

    init(model: GoosicAppModel, publish: @escaping (WebKitNowPlayingState) -> Void) {
        self.model = model
        self.publish = publish
        sleepObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.willSleepNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.systemWillSleep() }
        }
    }

    private func systemWillSleep() {
        guard let model else { return }
        let paused = model.pauseForSystemSleep()
        Diagnostics.note(.officialPlayback, "system-sleep", ["paused": "\(paused)"])
    }

    func update(snapshot: SystemMediaPlaybackSnapshot) {
        publish(WebKitNowPlayingState.make(from: snapshot))
    }

    /// Performs a command from Now Playing or a media key, if the model's *current* snapshot
    /// allows it. Returns whether it reached the model.
    @discardableResult
    func perform(_ command: WebKitNowPlayingCommand) -> Bool {
        guard let model else { return false }
        let availability = SystemMediaCommandAvailability.make(from: model.mediaSnapshot)
        switch command {
        case .play:
            guard model.isPaused, availability.play else { return false }
            model.togglePause()
        case .pause:
            guard !model.isPaused, availability.pause else { return false }
            model.togglePause()
        case .stop:
            guard availability.stop else { return false }
            model.releasePlayback()
        case .next:
            guard availability.next else { return false }
            model.next()
        case .previous:
            guard availability.previous else { return false }
            model.previous()
        case .seekTo(let position):
            guard availability.changePosition else { return false }
            model.seek(to: position)
        case .seekBy(let offset):
            guard availability.changePosition else { return false }
            model.seek(to: model.currentTime + offset)
        }
        return true
    }
}
#endif
