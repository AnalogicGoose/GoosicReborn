import XCTest
@testable import GoosicSwift

/// The saved queue's rules are `goosic_shell_support::saved_queue`'s and are tested in Rust.
/// These check the Mac's side: that the model writes its queue through them and puts it back
/// positioned on its song without playing.
final class SavedQueueTests: XCTestCase {
    private static func track(_ id: String) -> GoosicTrack {
        // A saved row needs a real, eleven-character video id.
        let videoID = String(repeating: "_", count: max(0, 11 - id.count)) + id
        return GoosicTrack(id: videoID, title: id, subtitle: "", artist: "Artist", artistID: nil,
                           album: "", albumID: nil, duration: "3:00", videoID: videoID,
                           explicit: false)
    }

    private static func store() -> SavedQueueStore {
        SavedQueueStore(file: FileManager.default.temporaryDirectory
            .appendingPathComponent("goosic-saved-queue-\(UUID().uuidString).json"))
    }

    func testAQueueComesBackOnItsSongWithoutPlaying() async {
        await MainActor.run {
            let store = Self.store()
            defer { store.write(nil) }
            let rows = [Self.track("a"), Self.track("b"), Self.track("c")]
            let first = GoosicAppModel(debugSidebarFixture: true, savedQueueStore: store)
            first.restoreSavedQueue()
            first.adoptFixtureQueue(rows, current: 1)
            first.saveQueueNow()
            XCTAssertNotNil(store.read())

            let next = GoosicAppModel(debugSidebarFixture: true, savedQueueStore: store)
            next.restoreSavedQueue()
            XCTAssertEqual(next.queue.tracks.map(\.videoID), rows.map(\.videoID))
            XCTAssertEqual(next.queue.currentIndex, 1)
            XCTAssertEqual(next.queue.tracks[1].artist, "Artist", "the full row comes back")
            XCTAssertNil(next.currentTrack, "restoring is not playing")
            XCTAssertTrue(next.canPlayOrResume, "Play can start the restored entry")
            XCTAssertTrue(next.isPaused)
        }
    }

    func testNothingIsWrittenBeforeLastRunsQueueIsRestored() async {
        await MainActor.run {
            let store = Self.store()
            defer { store.write(nil) }
            store.write("kept")
            let model = GoosicAppModel(debugSidebarFixture: true, savedQueueStore: store)
            model.adoptFixtureQueue([Self.track("a")], current: 0)
            model.saveQueueNow()
            XCTAssertEqual(store.read(), "kept")
        }
    }
}
