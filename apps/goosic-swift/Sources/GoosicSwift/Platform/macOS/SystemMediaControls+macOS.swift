#if os(macOS)
import Foundation

/// Bridges confirmed Goosic playback to macOS Now Playing and the media keys.
///
/// It publishes through the playback renderer's Media Session rather than
/// `MPNowPlayingInfoCenter`, because WebKit registers a Now Playing player for the renderer that
/// cannot be turned off; see `WebKitNowPlaying`. Commands call the model only; the adapter never
/// reaches either playback host directly.
@MainActor
final class SystemMediaControls {
    private weak var model: GoosicAppModel?
    private let publish: (WebKitNowPlayingState) -> Void

    init(model: GoosicAppModel, publish: @escaping (WebKitNowPlayingState) -> Void) {
        self.model = model
        self.publish = publish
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
