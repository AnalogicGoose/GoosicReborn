import Foundation

/// Where the queue is kept between launches: `Application Support/Goosic/queue.json`.
///
/// What the file says, which of its rows are trusted, how much of a long queue is kept and whose
/// queue it is are the shared rules in `goosic_shell_support::saved_queue`, reached through
/// `SharedRules`. This is only the storage. It lives in Application Support rather than Caches,
/// since clearing a cache must not lose the queue. The GTK and Windows shells keep the same file
/// in their own data folders.
struct SavedQueueStore {
    let file: URL?

    init(file: URL? = nil) {
        self.file = file ?? FileManager.default
            .urls(for: .applicationSupportDirectory, in: .userDomainMask).first?
            .appendingPathComponent("Goosic", isDirectory: true)
            .appendingPathComponent("queue.json", isDirectory: false)
    }

    /// The saved queue's text, if there is one.
    func read() -> String? {
        guard let file, let data = try? Data(contentsOf: file) else { return nil }
        return String(data: data, encoding: .utf8)
    }

    /// Replaces the saved queue, or removes it for `nil`. An atomic write goes to a staged file
    /// that is renamed over the old one, so a crash mid-write leaves the previous queue.
    @discardableResult
    func write(_ text: String?) -> Bool {
        guard let file else { return false }
        let manager = FileManager.default
        guard let text else {
            if !manager.fileExists(atPath: file.path) { return true }
            return (try? manager.removeItem(at: file)) != nil
        }
        do {
            try manager.createDirectory(
                at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try Data(text.utf8).write(to: file, options: .atomic)
            return true
        } catch {
            return false
        }
    }
}

/// What a saved file puts back: the rows, the row the queue is on, and where it came from.
struct SavedQueueRestore: Decodable {
    let tracks: [SavedQueueRow]
    let current: Int
    let sourceTitle: String?
    let sourceKey: String?
}

/// A row of a saved queue, in the file's shape. The shared rules have already checked it.
struct SavedQueueRow: Decodable {
    let id: String
    let title: String
    let subtitle: String?
    let artist: String?
    let artistId: String?
    let album: String?
    let albumId: String?
    let duration: String?
    let videoId: String
    let explicit: Bool?
    let thumbnail: String?

    var track: GoosicTrack {
        GoosicTrack(
            id: id, title: title, subtitle: subtitle ?? "", artist: artist ?? "",
            artistID: artistId, album: album ?? "", albumID: albumId,
            duration: duration ?? "", videoID: videoId, explicit: explicit ?? false,
            thumbnail: thumbnail)
    }

    /// `track` as a saved queue keeps it: catalog metadata only.
    static func json(_ track: GoosicTrack) -> [String: Any] {
        [
            "id": track.id, "title": track.title, "subtitle": track.subtitle,
            "artist": track.artist, "artistId": track.artistID ?? NSNull(),
            "album": track.album, "albumId": track.albumID ?? NSNull(),
            "duration": track.duration, "videoId": track.videoID, "explicit": track.explicit,
            "thumbnail": track.thumbnail ?? NSNull(),
        ]
    }
}
