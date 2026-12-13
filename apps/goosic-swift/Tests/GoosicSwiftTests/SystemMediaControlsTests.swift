import XCTest

@testable import GoosicSwift

final class SystemMediaProjectionTests: XCTestCase {
    private let track = GoosicTrack(
        id: "track",
        title: "Afterglow",
        subtitle: "Song",
        artist: "Signal Fires",
        artistID: nil,
        album: "Night Windows",
        albumID: nil,
        duration: "3:42",
        videoID: "video",
        explicit: false,
        thumbnail: "https://example.test/art.jpg"
    )

    private func snapshot(
        owner: GoosicOwner = .officialWebView,
        paused: Bool = false,
        advertisement: Bool = false,
        queue: Bool = true,
        transition: PlaybackTransition = .idle,
        time: Double = 42,
        duration: Double = 222,
        ready: Bool = true
    ) -> SystemMediaPlaybackSnapshot {
        SystemMediaPlaybackSnapshot(
            track: track,
            currentTime: time,
            duration: duration,
            isPaused: paused,
            owner: owner,
            isAdvertisement: advertisement,
            hasQueue: queue,
            transition: transition,
            volume: 1,
            isMuted: false,
            isReady: ready
        )
    }

    func testProjectionUsesConfirmedPositionAndTrackMetadata() {
        let projection = SystemMediaNowPlayingProjection.make(from: snapshot())
        XCTAssertEqual(projection.title, "Afterglow")
        XCTAssertEqual(projection.artist, "Signal Fires")
        XCTAssertEqual(projection.album, "Night Windows")
        XCTAssertEqual(projection.artworkURL?.absoluteString, "https://example.test/art.jpg")
        XCTAssertEqual(projection.elapsedTime, 42)
        XCTAssertEqual(projection.duration, 222)
        XCTAssertEqual(projection.playbackRate, 1)
        XCTAssertEqual(projection.playbackState, .playing)
        XCTAssertTrue(projection.isActive)
    }

    func testProjectionClampsImpossibleConfirmedTimesAndStopsWhenReleased() {
        let clamped = SystemMediaNowPlayingProjection.make(from: snapshot(time: 999, duration: 30))
        XCTAssertEqual(clamped.elapsedTime, 30)
        XCTAssertEqual(clamped.duration, 30)

        let released = SystemMediaNowPlayingProjection.make(from: snapshot(owner: .none))
        XCTAssertFalse(released.isActive)
        XCTAssertNil(released.title)
        XCTAssertEqual(released.playbackState, .stopped)
        XCTAssertEqual(released.playbackRate, 0)
    }

    func testProjectionAndCommandsStayClearedBeforeTheFirstConfirmedSample() {
        let loading = SystemMediaNowPlayingProjection.make(from: snapshot(ready: false))
        XCTAssertFalse(loading.isActive)
        XCTAssertNil(loading.title)
        XCTAssertEqual(loading.playbackState, .stopped)

        let availability = SystemMediaCommandAvailability.make(from: snapshot(ready: false))
        XCTAssertFalse(availability.play)
        XCTAssertFalse(availability.pause)
        XCTAssertFalse(availability.togglePlayPause)
        XCTAssertFalse(availability.next)
        XCTAssertFalse(availability.previous)
        XCTAssertFalse(availability.changePosition)
        XCTAssertFalse(availability.stop)
        XCTAssertFalse(availability.changeVolume)
    }

    func testAdvertisementsAllowPauseAndVolumeButDisableContentCommands() {
        let availability = SystemMediaCommandAvailability.make(from: snapshot(paused: true, advertisement: true))
        XCTAssertTrue(availability.play)
        XCTAssertTrue(availability.pause == false)
        XCTAssertTrue(availability.togglePlayPause)
        XCTAssertFalse(availability.next)
        XCTAssertFalse(availability.previous)
        XCTAssertFalse(availability.changePosition)
        XCTAssertTrue(availability.stop)
        XCTAssertTrue(availability.changeVolume)

        let playingAd = SystemMediaCommandAvailability.make(from: snapshot(advertisement: true))
        XCTAssertFalse(playingAd.play)
        XCTAssertTrue(playingAd.pause)
        XCTAssertTrue(playingAd.stop)
    }

    func testNoCommandsAreAvailableDuringAPlaybackTransition() {
        let availability = SystemMediaCommandAvailability.make(from: snapshot(transition: .claiming))
        XCTAssertFalse(availability.play)
        XCTAssertFalse(availability.pause)
        XCTAssertFalse(availability.togglePlayPause)
        XCTAssertFalse(availability.next)
        XCTAssertFalse(availability.changePosition)
        XCTAssertFalse(availability.stop)
    }

    func testNowPlayingStateOffersOnlyTheActionsTheSnapshotAllows() {
        let playing = WebKitNowPlayingState.make(from: snapshot())
        XCTAssertTrue(playing.active)
        XCTAssertEqual(playing.title, "Afterglow")
        XCTAssertEqual(playing.artist, "Signal Fires")
        XCTAssertEqual(playing.album, "Night Windows")
        XCTAssertEqual(playing.artworkURL, "https://example.test/art.jpg")
        XCTAssertEqual(playing.playbackState, "playing")
        XCTAssertEqual(playing.position, 42)
        XCTAssertEqual(playing.duration, 222)
        XCTAssertEqual(playing.actions, ["nexttrack", "previoustrack", "seekto", "seekbackward", "seekforward"])

        XCTAssertEqual(WebKitNowPlayingState.make(from: snapshot(paused: true)).playbackState, "paused")
        XCTAssertEqual(WebKitNowPlayingState.make(from: snapshot(advertisement: true)).actions, [])
        XCTAssertEqual(WebKitNowPlayingState.make(from: snapshot(queue: false)).actions,
                       ["seekto", "seekbackward", "seekforward"])
        XCTAssertEqual(WebKitNowPlayingState.make(from: snapshot(transition: .claiming)).actions, [])
    }

    func testNowPlayingStateIsClearedBeforeTheFirstConfirmedSample() {
        let loading = WebKitNowPlayingState.make(from: snapshot(ready: false))
        XCTAssertFalse(loading.active)
        XCTAssertEqual(loading.title, "")
        XCTAssertNil(loading.artworkURL)
        XCTAssertEqual(loading.playbackState, "none")
        XCTAssertEqual(loading.actions, [])
    }

    func testNowPlayingArgumentCarriesOnlyPropertyListValues() {
        let argument = WebKitNowPlayingState.make(from: snapshot()).scriptArgument
        XCTAssertTrue(PropertyListSerialization.propertyList(argument, isValidFor: .binary))
        XCTAssertEqual(argument["actions"] as? [String], ["nexttrack", "previoustrack", "seekto", "seekbackward", "seekforward"])
    }

    func testNowPlayingCommandsAcceptOnlyTheShapesTheIsolatedScriptPosts() {
        XCTAssertEqual(WebKitNowPlayingCommand.parse(["command": "play"]), .play)
        XCTAssertEqual(WebKitNowPlayingCommand.parse(["command": "pause"]), .pause)
        XCTAssertEqual(WebKitNowPlayingCommand.parse(["command": "stop"]), .stop)
        XCTAssertEqual(WebKitNowPlayingCommand.parse(["command": "nexttrack"]), .next)
        XCTAssertEqual(WebKitNowPlayingCommand.parse(["command": "previoustrack"]), .previous)
        XCTAssertEqual(WebKitNowPlayingCommand.parse(["command": "seekto", "position": 12.5]), .seekTo(12.5))
        XCTAssertEqual(WebKitNowPlayingCommand.parse(["command": "seekby", "offset": -10]), .seekBy(-10))

        XCTAssertNil(WebKitNowPlayingCommand.parse("nexttrack"))
        XCTAssertNil(WebKitNowPlayingCommand.parse(["command": "skipad"]))
        XCTAssertNil(WebKitNowPlayingCommand.parse(["command": "nexttrack", "extra": 1]))
        XCTAssertNil(WebKitNowPlayingCommand.parse(["command": "seekto"]))
        XCTAssertNil(WebKitNowPlayingCommand.parse(["command": "seekto", "position": -1]))
        XCTAssertNil(WebKitNowPlayingCommand.parse(["command": "seekto", "position": "12"]))
        XCTAssertNil(WebKitNowPlayingCommand.parse(["command": "seekto", "position": true]))
        XCTAssertNil(WebKitNowPlayingCommand.parse(["command": "seekby", "offset": 0]))
        XCTAssertNil(WebKitNowPlayingCommand.parse(["command": "seekby", "offset": 99_999]))
        XCTAssertNil(WebKitNowPlayingCommand.parse(["command": String(repeating: "x", count: 400)]))
    }

    func testPageLockNeverWritesTheSessionItself() {
        let script = WebKitNowPlaying.pageLockScript
        XCTAssertTrue(script.contains("lock('metadata', null)"))
        XCTAssertTrue(script.contains("lock('playbackState', 'none')"))
        XCTAssertTrue(script.contains("'setActionHandler', 'setPositionState'"))
        // Both worlds share one session: a write here would erase what Goosic published.
        XCTAssertFalse(script.contains("session.metadata ="))
        XCTAssertFalse(script.contains("setActionHandler("))
    }

    func testIsolatedScriptAlwaysRelaysPlayPauseAndStop() {
        let script = WebKitNowPlaying.isolatedScript
        XCTAssertTrue(script.contains("const always = ['play', 'pause', 'stop'];"))
        XCTAssertTrue(script.contains("messageHandlers.\(WebKitNowPlaying.commandHandlerName).postMessage"))
        XCTAssertTrue(WebKitNowPlaying.applyBody.contains("goosicNowPlaying.apply(state)"))
    }
}
