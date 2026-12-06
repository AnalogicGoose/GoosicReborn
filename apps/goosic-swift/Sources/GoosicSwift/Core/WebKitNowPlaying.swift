import Foundation

/// macOS Now Playing, published through the playback renderer's own Media Session.
///
/// WebKit registers a Now Playing player for any page whose media element plays, and it offers
/// no switch to turn that off: clearing the page's metadata and handlers leaves the player in
/// place with WebKit's defaults. Goosic used to publish a second player of its own through
/// `MPNowPlayingInfoCenter`, so macOS showed two rows for one song, and the media keys went to
/// whichever had started playing last. When that was WebKit's, Play and Pause acted on the media
/// element directly, outside the model, and Next and Previous did nothing at all.
///
/// So there is one player, WebKit's, and Goosic decides everything it shows and does. The page's
/// own writes to `navigator.mediaSession` are locked out in the page world (`pageLockScript`).
/// Goosic writes from an isolated content world, which the page's scripts cannot see, and its
/// action handlers post to a message handler registered only in that world. Every command that
/// arrives is still checked against `SystemMediaCommandAvailability` before it reaches the model.
enum WebKitNowPlaying {
    /// The isolated content world that owns the session's metadata and action handlers.
    static let worldName = "goosicNowPlaying"
    /// The message handler, registered only in `worldName`, that action handlers post to.
    static let commandHandlerName = "goosicMediaCommand"
    /// A command message larger than this is refused before it is parsed.
    static let maxCommandBytes = 256

    /// Runs in the page world at document start, before the page's own scripts, and makes its
    /// writes to the session do nothing. Unlike the shared guard used on Windows, it never writes
    /// to the session itself: that would erase what the isolated world set, because both worlds
    /// share the one underlying session. The script contains no Goosic state, URLs, or credentials.
    static let pageLockScript = """
    (() => {
      try {
        const session = navigator.mediaSession;
        if (!session) return;
        const lock = (name, value) => {
          try { Object.defineProperty(session, name, {
            configurable: false, enumerable: true, get: () => value, set: () => {}
          }); } catch (_) {}
        };
        lock('metadata', null);
        lock('playbackState', 'none');
        ['setActionHandler', 'setPositionState', 'setMicrophoneActive', 'setCameraActive']
          .forEach(name => {
            try { Object.defineProperty(session, name, {
              configurable: false, writable: false, value: () => {}
            }); } catch (_) {}
          });
      } catch (_) {}
    })();
    """

    /// Runs in `worldName` at document start. It relays Play, Pause and Stop from the first moment
    /// the document exists, because an action without a handler is one WebKit performs on the
    /// media element itself, outside the model. `goosicNowPlaying.apply` then sets what the
    /// session shows and which of the remaining actions it offers.
    static let isolatedScript = """
    (() => {
      const session = navigator.mediaSession;
      if (!session || globalThis.goosicNowPlaying) return;
      const post = message => {
        try { globalThis.webkit.messageHandlers.\(commandHandlerName).postMessage(message); } catch (_) {}
      };
      const finite = value => typeof value === 'number' && Number.isFinite(value);
      const relays = {
        play: () => post({ command: 'play' }),
        pause: () => post({ command: 'pause' }),
        stop: () => post({ command: 'stop' }),
        nexttrack: () => post({ command: 'nexttrack' }),
        previoustrack: () => post({ command: 'previoustrack' }),
        seekto: details => {
          if (details && finite(details.seekTime)) post({ command: 'seekto', position: details.seekTime });
        },
        seekbackward: details => {
          post({ command: 'seekby', offset: -(details && finite(details.seekOffset) ? details.seekOffset : 10) });
        },
        seekforward: details => {
          post({ command: 'seekby', offset: details && finite(details.seekOffset) ? details.seekOffset : 10 });
        }
      };
      const set = (action, handler) => { try { session.setActionHandler(action, handler); } catch (_) {} };
      const always = ['play', 'pause', 'stop'];
      const optional = ['nexttrack', 'previoustrack', 'seekto', 'seekbackward', 'seekforward'];
      always.forEach(action => set(action, relays[action]));
      optional.forEach(action => set(action, null));
      Object.defineProperty(globalThis, 'goosicNowPlaying', { value: Object.freeze({
        apply(state) {
          try {
            session.metadata = state.active ? new MediaMetadata({
              title: state.title, artist: state.artist, album: state.album,
              artwork: state.artwork ? [{ src: state.artwork }] : []
            }) : null;
          } catch (_) {}
          try { session.playbackState = state.playbackState; } catch (_) {}
          try {
            if (state.active && state.duration > 0) {
              session.setPositionState({
                duration: state.duration, playbackRate: 1,
                position: Math.min(Math.max(state.position, 0), state.duration)
              });
            } else {
              session.setPositionState();
            }
          } catch (_) {}
          always.forEach(action => set(action, relays[action]));
          optional.forEach(action => set(action, state.actions.includes(action) ? relays[action] : null));
          return 'applied';
        }
      }) });
    })();
    """

    /// The body `callAsyncJavaScript` runs in `worldName`, with `state` as its one argument.
    static let applyBody = "return globalThis.goosicNowPlaying ? globalThis.goosicNowPlaying.apply(state) : 'missing';"
}

/// What the renderer's Media Session should show, built only from the confirmed snapshot.
struct WebKitNowPlayingState: Equatable {
    var active: Bool
    var title: String
    var artist: String
    var album: String
    var artworkURL: String?
    var playbackState: String
    var position: Double
    var duration: Double
    /// Optional Media Session actions to offer, in a fixed order. Play, Pause and Stop are
    /// always relayed, so WebKit never performs them on the element itself.
    var actions: [String]

    static func make(from snapshot: SystemMediaPlaybackSnapshot) -> WebKitNowPlayingState {
        let projection = SystemMediaNowPlayingProjection.make(from: snapshot)
        let availability = SystemMediaCommandAvailability.make(from: snapshot)
        var actions: [String] = []
        if availability.next { actions.append("nexttrack") }
        if availability.previous { actions.append("previoustrack") }
        if availability.changePosition {
            actions.append(contentsOf: ["seekto", "seekbackward", "seekforward"])
        }
        let artwork = projection.artworkURL.flatMap { url -> String? in
            guard let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http" else {
                return nil
            }
            return url.absoluteString
        }
        let playbackState: String
        switch projection.playbackState {
        case .playing: playbackState = "playing"
        case .paused: playbackState = "paused"
        case .stopped: playbackState = "none"
        }
        return WebKitNowPlayingState(
            active: projection.isActive,
            title: projection.title ?? "",
            artist: projection.artist ?? "",
            album: projection.album ?? "",
            artworkURL: projection.isActive ? artwork : nil,
            playbackState: playbackState,
            position: projection.elapsedTime,
            duration: projection.duration,
            actions: actions
        )
    }

    /// The argument dictionary for `callAsyncJavaScript`; only plist-compatible values.
    var scriptArgument: [String: Any] {
        [
            "active": active,
            "title": title,
            "artist": artist,
            "album": album,
            "artwork": artworkURL ?? "",
            "playbackState": playbackState,
            "position": position,
            "duration": duration,
            "actions": actions,
        ]
    }
}

/// A command one of the isolated world's action handlers posted. It is a request: the receiver
/// rechecks it against the current availability before it reaches the model.
enum WebKitNowPlayingCommand: Equatable {
    case play
    case pause
    case stop
    case next
    case previous
    case seekTo(Double)
    case seekBy(Double)

    /// Accepts only the exact shapes `WebKitNowPlaying.isolatedScript` posts.
    static func parse(_ body: Any) -> WebKitNowPlayingCommand? {
        guard let object = body as? [String: Any],
              JSONSerialization.isValidJSONObject(object),
              let data = try? JSONSerialization.data(withJSONObject: object),
              data.count <= WebKitNowPlaying.maxCommandBytes,
              let command = object["command"] as? String else { return nil }
        let number: (String) -> Double? = { key in
            guard let value = object[key] as? NSNumber,
                  CFGetTypeID(value) != CFBooleanGetTypeID() else { return nil }
            let double = value.doubleValue
            return double.isFinite ? double : nil
        }
        switch (command, object.count) {
        case ("play", 1): return .play
        case ("pause", 1): return .pause
        case ("stop", 1): return .stop
        case ("nexttrack", 1): return .next
        case ("previoustrack", 1): return .previous
        case ("seekto", 2):
            guard let position = number("position"), position >= 0 else { return nil }
            return .seekTo(position)
        case ("seekby", 2):
            guard let offset = number("offset"), offset != 0, abs(offset) <= 3600 else { return nil }
            return .seekBy(offset)
        default:
            return nil
        }
    }
}
