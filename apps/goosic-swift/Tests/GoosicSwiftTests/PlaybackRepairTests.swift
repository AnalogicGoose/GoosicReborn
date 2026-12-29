import XCTest
@testable import GoosicSwift

final class OfficialSampleSequenceTests: XCTestCase {
    func testSameLeaseContinuesAcrossPageLoads() {
        var sequence = OfficialSampleSequence()
        sequence.begin(generation: 9)
        XCTAssertEqual(sequence.issue(for: 9), 1)
        XCTAssertEqual(sequence.issue(for: 9), 2)
        sequence.begin(generation: 9)
        XCTAssertEqual(sequence.issue(for: 9), 3)
    }

    func testNewLeaseStartsAtOneAndOldLeaseCannotIssue() {
        var sequence = OfficialSampleSequence()
        sequence.begin(generation: 9)
        XCTAssertEqual(sequence.issue(for: 9), 1)
        sequence.begin(generation: 10)
        XCTAssertNil(sequence.issue(for: 9))
        XCTAssertEqual(sequence.issue(for: 10), 1)
    }
}

#if canImport(JavaScriptCore)
import JavaScriptCore

final class PlaybackJavaScriptTests: XCTestCase {
    private func context() throws -> JSContext {
        try XCTUnwrap(JSContext())
    }

    func testActiveMediaPrefersPausedContentOverAnEndedAdvertisement() throws {
        let js = try context()
        js.evaluateScript("""
        var candidates = [
          {id:'ad', paused:true, ended:true, readyState:4},
          {id:'content', paused:true, ended:false, readyState:4}
        ];
        var document = {getElementsByTagName: name => name === 'video' ? candidates : []};
        """)
        XCTAssertEqual(js.evaluateScript(OfficialBridge.activeMediaElementScript)?.forProperty("id")?.toString(), "content")
        js.evaluateScript("candidates.unshift({id:'playing', paused:false, ended:false, readyState:4});")
        XCTAssertEqual(js.evaluateScript(OfficialBridge.activeMediaElementScript)?.forProperty("id")?.toString(), "playing")
        js.evaluateScript("candidates = [];")
        XCTAssertTrue(js.evaluateScript(OfficialBridge.activeMediaElementScript)?.isNull == true)
        XCTAssertNil(js.exception)
    }

    /// Video alone is read from the engine's live list; audio, which the page does not use, is
    /// still placed among the video in document order by the selector.
    func testActiveMediaKeepsDocumentOrderWhenAudioExists() throws {
        let js = try context()
        js.evaluateScript("""
        var video = {id:'video', paused:true, ended:false, readyState:4};
        var audio = {id:'audio', paused:true, ended:false, readyState:4};
        var document = {
          getElementsByTagName: name => name === 'video' ? [video] : [audio],
          querySelectorAll: selector => selector === 'audio, video' ? [audio, video] : []
        };
        """)
        XCTAssertEqual(js.evaluateScript(OfficialBridge.activeMediaElementScript)?.forProperty("id")?.toString(), "audio")
        js.evaluateScript("video.paused = false;")
        XCTAssertEqual(js.evaluateScript(OfficialBridge.activeMediaElementScript)?.forProperty("id")?.toString(), "video")
        XCTAssertNil(js.exception)
    }

    /// A page with one playing video, a clock the test moves by hand, and a record of every
    /// listener, report and search the observer makes.
    private static let observerPage = """
    var activeAd = false, events = [], poll, listeners = {}, searches = 0, now = 0;
    var window = this;
    var performance = {now: () => now};
    window.location = {search:'?v=requested'};
    class URLSearchParams { get() { return 'requested'; } }
    window.webkit = {messageHandlers:{goosicBridge:{postMessage:event => events.push(event)}}};
    window.setInterval = (callback, interval) => { poll = callback; window.pollInterval = interval; };
    var media = {paused:false, ended:false, readyState:4, currentTime:10, duration:180,
      volume:0.2, muted:false};
    var videos = [media];
    // The engine's live lists: read at install, current at every later read.
    var adShowing = { get 0() { return activeAd ? {} : undefined; }, get length() { return activeAd ? 1 : 0; } };
    var document = {
      getElementsByTagName: name => name === 'video' ? videos : [],
      getElementsByClassName: name =>
        name === 'ad-showing' ? adShowing : name === 'ytp-ad-text' ? [{}] : [],
      querySelectorAll: () => { searches++; return videos; },
      querySelector: () => { searches++; return null; },
      addEventListener: (name, listener, options) => {
        (listeners[name] = listeners[name] || []).push({listener, options});
      }
    };
    function fire(name) { (listeners[name] || []).forEach(entry => entry.listener({type: name})); }
    """

    func testObserverDoesNotTreatRetainedAdTextAsAnActiveAdvertisement() throws {
        let js = try context()
        js.evaluateScript(Self.observerPage)
        js.evaluateScript(OfficialBridge.observerScript(token: "token", generation: 1, videoID: "requested"))
        XCTAssertFalse(js.evaluateScript("events[events.length - 1].isAdvertisement")?.toBool() == true)
        js.evaluateScript("activeAd = true; now += 500; poll();")
        XCTAssertTrue(js.evaluateScript("events[events.length - 1].isAdvertisement")?.toBool() == true)
        js.evaluateScript("activeAd = false; now += 500; poll();")
        XCTAssertFalse(js.evaluateScript("events[events.length - 1].isAdvertisement")?.toBool() == true)
        XCTAssertEqual(js.evaluateScript("events.length")?.toInt32(), 3)
        XCTAssertNil(js.exception)
    }

    /// A change of state goes out the moment it happens; the position alone goes out at the
    /// report cadence, whether `timeupdate` or the timer asks; and none of it searches the page.
    func testObserverReportsChangesAtOnceAndThePositionAtItsCadence() throws {
        let js = try context()
        js.evaluateScript(Self.observerPage)
        js.evaluateScript(OfficialBridge.observerScript(token: "token", generation: 1, videoID: "requested"))
        XCTAssertEqual(js.evaluateScript("events.length")?.toInt32(), 1)
        XCTAssertEqual(js.evaluateScript("window.pollInterval")?.toInt32(), 500)
        // Every listener is on the document, in the capture phase, where media events arrive.
        XCTAssertEqual(js.evaluateScript("""
        Object.values(listeners).every(list => list.every(entry => entry.options.capture === true))
        """)?.toBool(), true)
        XCTAssertEqual(js.evaluateScript("['play', 'pause', 'ended', 'seeked', 'volumechange', 'waiting', 'timeupdate'].every(name => listeners[name])")?.toBool(), true)

        // Playing media fires `timeupdate` about every quarter second; only every other one reports.
        js.evaluateScript("now += 250; media.currentTime = 10.25; fire('timeupdate');")
        XCTAssertEqual(js.evaluateScript("events.length")?.toInt32(), 1)
        js.evaluateScript("now += 250; media.currentTime = 10.5; fire('timeupdate');")
        XCTAssertEqual(js.evaluateScript("events.length")?.toInt32(), 2)
        XCTAssertEqual(js.evaluateScript("events[1].currentTime")?.toDouble(), 10.5)
        js.evaluateScript("poll();")
        XCTAssertEqual(js.evaluateScript("events.length")?.toInt32(), 2)

        // A pause is reported at once, with no wait for the cadence.
        js.evaluateScript("now += 10; media.paused = true; fire('pause');")
        XCTAssertEqual(js.evaluateScript("events.length")?.toInt32(), 3)
        XCTAssertEqual(js.evaluateScript("events[2].state")?.toString(), "paused")

        // Nothing plays, so nothing fires `timeupdate`: the timer keeps the reports coming.
        js.evaluateScript("now += 500; poll(); now += 500; poll();")
        XCTAssertEqual(js.evaluateScript("events.length")?.toInt32(), 5)

        // An element the page puts in later is heard without being looked for.
        js.evaluateScript("""
        videos.unshift({paused:false, ended:false, readyState:4, currentTime:42, duration:200,
          volume:1, muted:false});
        now += 10; fire('play');
        """)
        XCTAssertEqual(js.evaluateScript("events[events.length - 1].currentTime")?.toDouble(), 42)
        XCTAssertEqual(js.evaluateScript("events[events.length - 1].state")?.toString(), "playing")

        XCTAssertEqual(js.evaluateScript("events.map(event => event.sequence).join()")?.toString(), "1,2,3,4,5,6")
        XCTAssertEqual(js.evaluateScript("searches")?.toInt32(), 0)
        XCTAssertNil(js.exception)
    }

    func testRadioUsesOnlyPanelRowsAndPanelContinuation() throws {
        let js = try context()
        let source = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Sources/GoosicSwift/Resources/PersonalCatalog.js")
        js.evaluateScript(try String(contentsOf: source, encoding: .utf8))
        let answer = js.evaluateScript("""
        (() => {
          const row = id => ({ playlistPanelVideoRenderer: {videoId: id, title: {simpleText: id}} });
          const off = row('ddddddddddd');
          off.playlistPanelVideoRenderer.unplayableText = {simpleText: 'Song unavailable'};
          const panel = {contents: [row('aaaaaaaaaaa'), off, row('bbbbbbbbbbb'),
            {playlistPanelVideoWrapperRenderer: {primaryRenderer: row('ccccccccccc')}},
            row('bbbbbbbbbbb')], continuations: [{nextContinuationData:{continuation:'owned'}}]};
          return JSON.stringify(GoosicPersonalCatalog.parseRadio({
            unrelated: {nextContinuationData:{continuation:'wrong'}},
            continuationContents: {playlistPanelContinuation: panel}
          }, 'aaaaaaaaaaa'));
        })()
        """)
        XCTAssertNil(js.exception)
        let data = try XCTUnwrap(answer?.toString()?.data(using: .utf8))
        let page = try JSONDecoder().decode(GoosicCatalogPage.self, from: data)
        XCTAssertEqual((page.tracks ?? []).map(\.id), ["bbbbbbbbbbb", "ccccccccccc"])
        XCTAssertEqual(page.nextCursor, "owned")
    }

    func testRadioRowsKeepTheirArtistAndAlbumLinks() throws {
        let js = try context()
        let source = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Sources/GoosicSwift/Resources/PersonalCatalog.js")
        js.evaluateScript(try String(contentsOf: source, encoding: .utf8))
        let answer = js.evaluateScript("""
        (() => {
          const link = (text, id, type) => ({text, navigationEndpoint: {browseEndpoint: {browseId: id,
            browseEndpointContextSupportedConfigs: {browseEndpointContextMusicConfig: {pageType: type}}}}});
          const linked = {playlistPanelVideoRenderer: {videoId: 'bbbbbbbbbbb', title: {simpleText: 'Linked'},
            shortBylineText: {runs: [{text: 'Signal Fires'}]},
            longBylineText: {runs: [link('Signal Fires', 'UCartist', 'MUSIC_PAGE_TYPE_ARTIST'), {text: ' • '},
              link('Night Windows', 'MPREalbum', 'MUSIC_PAGE_TYPE_ALBUM'), {text: ' • '}, {text: '2024'}]}}};
          const plain = {playlistPanelVideoRenderer: {videoId: 'ccccccccccc', title: {simpleText: 'Plain'},
            shortBylineText: {runs: [{text: 'Somebody'}]}, longBylineText: {runs: [{text: 'Somebody'}]}}};
          return JSON.stringify(GoosicPersonalCatalog.parseRadio({
            continuationContents: {playlistPanelContinuation: {contents: [linked, plain]}}
          }, 'aaaaaaaaaaa'));
        })()
        """)
        XCTAssertNil(js.exception)
        let data = try XCTUnwrap(answer?.toString()?.data(using: .utf8))
        let page = try JSONDecoder().decode(GoosicCatalogPage.self, from: data)
        let tracks = page.tracks ?? []
        XCTAssertEqual(tracks.count, 2)
        XCTAssertEqual(tracks[0].artist, "Signal Fires")
        XCTAssertEqual(tracks[0].artistId, "UCartist")
        XCTAssertEqual(tracks[0].album, "Night Windows")
        XCTAssertEqual(tracks[0].albumId, "MPREalbum")
        // A byline without links keeps the name it shows and claims no destination.
        XCTAssertEqual(tracks[1].artist, "Somebody")
        XCTAssertNil(tracks[1].artistId)
        XCTAssertNil(tracks[1].albumId)
    }

    func testBootstrapGuardsFirstPlayReplacementResetAndAdHandoff() throws {
        let js = try context()
        js.evaluateScript("""
        var ad = false, writes = [], media = [], observer;
        var window = this;
        var document = { querySelector: () => ad ? {} : null,
          getElementsByTagName: name => name === 'video' ? media : [], addEventListener: () => {} };
        class MutationObserver { constructor(fn) { observer = fn; } observe() {} }
        class HTMLMediaElement {
          constructor() { this.v = 1; this.m = false; }
          get volume() { return this.v; }
          set volume(v) { writes.push(['volume', v]); this.v = v; }
          get muted() { return this.m; }
          set muted(m) { writes.push(['muted', m]); this.m = m; }
          play() { writes.push(['play', this.v, this.m]); }
        }
        """)
        js.evaluateScript(OfficialVolumeBootstrap.script(volume: 0.2, muted: false))
        js.evaluateScript("var first = new HTMLMediaElement(); media.push(first); first.play();")
        XCTAssertEqual(js.evaluateScript("JSON.stringify(writes)")?.toString(),
                       "[[\"volume\",0.2],[\"play\",0.2,false]]")
        // A level change while playing touches only the level: no mute, which was audible.
        js.evaluateScript("writes = []; goosicSetVolumePreference(0.3, false); goosicSetVolumePreference(0.2, false);")
        XCTAssertEqual(js.evaluateScript("JSON.stringify(writes)")?.toString(),
                       "[[\"volume\",0.3],[\"volume\",0.2]]")
        js.evaluateScript("first.volume = 1; first.muted = false;")
        XCTAssertEqual(js.evaluateScript("first.volume")?.toDouble(), 0.2)
        js.evaluateScript("var replacement = new HTMLMediaElement(); media.push(replacement); replacement.play();")
        XCTAssertEqual(js.evaluateScript("replacement.volume")?.toDouble(), 0.2)
        js.evaluateScript("ad = true; first.volume = 1; observer();")
        XCTAssertEqual(js.evaluateScript("first.volume")?.toDouble(), 0.2)
        js.evaluateScript("goosicSetVolumePreference(0.25, true);")
        XCTAssertEqual(js.evaluateScript("first.volume")?.toDouble(), 0.25)
        XCTAssertEqual(js.evaluateScript("replacement.volume")?.toDouble(), 0.25)
        XCTAssertEqual(js.evaluateScript("first.muted")?.toBool(), true)
        js.evaluateScript("ad = false; observer(); first.play();")
        XCTAssertEqual(js.evaluateScript("first.volume")?.toDouble(), 0.25)
        js.evaluateScript("goosicSetVolumePreference(0.4, true); first.volume = 1; first.muted = false;")
        XCTAssertEqual(js.evaluateScript("first.volume")?.toDouble(), 0.4)
        XCTAssertEqual(js.evaluateScript("first.muted")?.toBool(), true)
        XCTAssertNil(js.exception)
    }
}
#endif
