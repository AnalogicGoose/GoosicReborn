import Foundation
import GoosicShellSupportFFI

/// What to do about a requested track that has not been heard playing yet.
enum StartWatchAction: Equatable {
    /// Keep waiting; the page may still be loading.
    case wait
    /// Ask the page to play, once, as the listener's click already did.
    case nudge
    /// The page will not play it: say so and let the queue move on.
    case giveUp
    /// Nothing more to watch for.
    case done
}

/// `start_watch` in goosic-shell-support, which Windows asks too.
///
/// The official page sometimes loads a track and never starts it -- a `play()` the page
/// interrupted, a swapped-in version with an empty media element, something only the page can
/// show -- and reports "paused" for all of them, as it does for a track the listener paused.
/// Without a deadline the player sat silent and the click looked like it did nothing.
enum StartWatch {
    static func decide(
        sinceLoaded: TimeInterval, heardPlaying: Bool, listenerTookOver: Bool, nudged: Bool
    ) -> StartWatchAction {
        switch goosic_start_watch(sinceLoaded, heardPlaying, listenerTookOver, nudged) {
        case 1: return .nudge
        case 2: return .giveUp
        case 3: return .done
        default: return .wait
        }
    }
}

/// `shows_loading` in goosic-shell-support, which Windows asks too: a requested track not yet
/// heard, or one the page reports buffering, shows as loading unless the listener paused.
enum PlayerLoading {
    static func shows(awaitingStart: Bool, buffering: Bool, listenerPaused: Bool) -> Bool {
        goosic_player_shows_loading(awaitingStart, buffering, listenerPaused)
    }
}

/// What the shared play script concluded; see `OfficialBridge.listenerPlayScript`.
enum PlayOutcome: Equatable {
    case played
    case noMedia
    /// A newer play or a pause was made while this one was still trying.
    case superseded
    /// The script has not finished yet.
    case pending
    /// The media element refused, with the name of the error the page gave.
    case failed(String)

    init(_ answer: String) {
        switch answer {
        case "played": self = .played
        case "no-media": self = .noMedia
        case "superseded": self = .superseded
        case "pending": self = .pending
        default:
            let prefix = "failed:"
            let name = answer.hasPrefix(prefix) ? String(answer.dropFirst(prefix.count)) : ""
            self = .failed(name.isEmpty ? "Error" : name)
        }
    }
}

/// What `StallWatch` asks of the host after a sample.
enum StallAction: Equatable {
    case nothing
    /// Seek to where the song stalled, so the page asks for that part of its stream again.
    case reseek(Double)
    /// Load the same song again, and once it plays seek back to `resumeAt` when there is one.
    case reload(resumeAt: Double?)
    /// Recovery failed or the page stopped on its own: say so, and stop showing it as loading.
    case sayStopped
    /// The song is back; take the sentence away.
    case recovered
}

/// `PlaybackWatch` and `StallRecovery` in goosic-shell-support, which Windows and Linux use too.
///
/// The official page sometimes stops getting its stream partway through a song: it says it is
/// playing while its clock stands still, and the spinner used to turn forever. The watch notices,
/// seeks in place, then reloads the song where it stopped, and only then says it stopped.
final class StallWatch {
    private let raw: OpaquePointer

    init() {
        raw = goosic_stall_watch_new()
    }

    deinit {
        goosic_stall_watch_free(raw)
    }

    /// A new load: `newSong` is false only for the reload this watch asked for.
    func beginLoad(newSong: Bool) {
        goosic_stall_watch_begin_load(raw, newSong)
    }

    func observe(
        state: String, position: Double, duration: Double, isAdvertisement: Bool,
        listenerPaused: Bool, pauseRequested: Bool
    ) -> StallAction {
        var target = 0.0
        let answer = state.withCString { pointer in
            goosic_stall_watch_observe(
                raw, pointer, position, duration, isAdvertisement, listenerPaused, pauseRequested,
                &target)
        }
        switch answer {
        case 1: return .reseek(target)
        case 2: return .reload(resumeAt: target > 0 ? target : nil)
        case 3: return .sayStopped
        case 4: return .recovered
        default: return .nothing
        }
    }

    /// The sentence to show while the page has stopped delivering the song, if any.
    func message(isAdvertisement: Bool) -> String? {
        guard let text = goosic_stall_watch_message(raw, isAdvertisement) else { return nil }
        defer { goosic_string_free(text) }
        return String(cString: text)
    }
}
