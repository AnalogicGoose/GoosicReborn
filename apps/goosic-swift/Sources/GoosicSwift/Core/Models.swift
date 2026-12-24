import Foundation
import Combine

enum GoosicRoute: String, CaseIterable, Hashable {
    case home
    case explore
    case search
    case library
    /// What the signed-in account played recently, read in its own profile.
    case history
    case charts
    case moodsAndGenres
    case newReleases
    case settings

    var title: String {
        switch self {
        case .home: return "Home"
        case .explore: return "Explore"
        case .search: return "Search"
        case .library: return "Library"
        case .history: return "History"
        case .charts: return "Charts"
        case .moodsAndGenres: return "Moods & genres"
        case .newReleases: return "New releases"
        case .settings: return "Settings"
        }
    }

    var symbol: String {
        switch self {
        case .home: return "⌂"
        case .explore: return "✦"
        case .search: return "⌕"
        case .library: return "▣"
        case .history: return "↺"
        case .charts: return "▥"
        case .moodsAndGenres: return "♫"
        case .newReleases: return "✚"
        case .settings: return "⚙"
        }
    }

    /// Where this route sits in the sidebar.
    ///
    /// The grouping is here rather than in the view because it is a statement about what the
    /// routes *are* -- browsing the catalog, or reaching your own things -- and the sidebar is
    /// only one place that distinction could be drawn.
    enum Section: String, CaseIterable {
        /// Reached constantly, so it sits above the groups with no header of its own.
        case primary
        case discover
        case collection
        /// Pinned to the bottom, below the spacer.
        case utility

        /// The header shown above the group, or `nil` where the group explains itself.
        var title: String? {
            switch self {
            case .primary, .utility: return nil
            case .discover: return "Discover"
            case .collection: return "Collection"
            }
        }
    }

    var section: Section {
        switch self {
        case .search, .home: return .primary
        case .explore, .charts, .moodsAndGenres, .newReleases: return .discover
        case .library, .history: return .collection
        case .settings: return .utility
        }
    }

    /// The routes of one section, in the order they are shown.
    ///
    /// Stated rather than derived from `allCases`, so that adding a case cannot silently
    /// reorder the sidebar, and so search can sit above home where it is reached for most.
    static func routes(in section: Section) -> [GoosicRoute] {
        let ordered: [GoosicRoute]
        switch section {
        case .primary: ordered = [.search, .home]
        case .discover: ordered = [.explore, .charts, .moodsAndGenres, .newReleases]
        case .collection: ordered = [.library, .history]
        case .utility: ordered = [.settings]
        }
        assert(
            ordered.allSatisfy { $0.section == section },
            "a route is listed under a section it does not belong to"
        )
        return ordered
    }

    /// The `catalog.browse` route name, for routes backed by a live catalog surface.
    ///
    /// Search has its own command; Library, History, and Settings are local surfaces that no
    /// guest catalog read can answer.
    var catalogRoute: String? {
        switch self {
        case .home: return "home"
        case .explore: return "explore"
        case .charts: return "charts"
        case .moodsAndGenres: return "moodsAndGenres"
        case .newReleases: return "newReleases"
        case .search, .library, .history, .settings: return nil
        }
    }
}

enum GoosicEntityReference: Hashable {
    case album(String)
    case artist(String)
    case playlist(String)
    /// A mood or genre, opened with `catalog.category`.
    case category(String)

    var kindLabel: String {
        switch self {
        case .album: return "Album"
        case .artist: return "Artist"
        case .playlist: return "Playlist"
        case .category: return "Moods & genres"
        }
    }
}

/// What happens when the queue reaches its end.
enum RepeatMode: String, CaseIterable, Equatable {
    case off
    case all
    case one

    var label: String {
        switch self {
        case .off: return "Repeat off"
        case .all: return "Repeat all"
        case .one: return "Repeat one"
        }
    }
}

enum PlaybackTransition: String, Equatable {
    case idle
    case claiming
    case releasing
}

/// A playable catalog row. Every track carries a real official-player video id; rows that are
/// not directly playable are cards, never tracks.
struct GoosicTrack: Identifiable, Hashable {
    let id: String
    let title: String
    /// The upstream descriptor, e.g. `Song • Artist • Album • 3:42`.
    let subtitle: String
    let artist: String
    let artistID: String?
    let album: String
    let albumID: String?
    let duration: String
    let videoID: String
    let explicit: Bool
    /// Optional upstream thumbnail URL used by macOS Now Playing artwork.
    let thumbnail: String?
    /// The playlist's own identifier for this row, when the account's reader supplied one.
    /// Removing a row from a playlist needs it; a video id is ambiguous in a playlist holding
    /// the same song twice.
    let entryID: String?
    /// A music video or episode rather than a song, which cards draw wide.
    let isVideo: Bool

    init(
        id: String,
        title: String,
        subtitle: String,
        artist: String,
        artistID: String?,
        album: String,
        albumID: String?,
        duration: String,
        videoID: String,
        explicit: Bool,
        thumbnail: String? = nil,
        entryID: String? = nil,
        isVideo: Bool = false
    ) {
        self.id = id
        self.title = title
        self.subtitle = subtitle
        self.artist = artist
        self.artistID = artistID
        self.album = album
        self.albumID = albumID
        self.duration = duration
        self.videoID = videoID
        self.explicit = explicit
        self.thumbnail = thumbnail
        self.entryID = entryID
        self.isVideo = isVideo
    }

    /// One line under the title.
    ///
    /// Prefers the artist and album the parser resolved. Otherwise it falls back to the upstream
    /// descriptor with the parts the row already shows elsewhere removed, so a row does not read
    /// "Song • 5:21" next to its own "5:21" column.
    var secondaryText: String {
        let known = [artist, album].filter { !$0.isEmpty }
        if !known.isEmpty {
            return known.joined(separator: " · ")
        }
        let redundant: Set<String> = ["Song", "Video", duration]
        let remaining = subtitle
            .split(separator: "•")
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && !redundant.contains($0) }
        return remaining.joined(separator: " · ")
    }
}

enum GoosicCardAction: Hashable {
    case show(GoosicEntityReference)
    case play(GoosicTrack)
}

struct GoosicCard: Identifiable, Hashable {
    let id: String
    let title: String
    let subtitle: String
    let action: GoosicCardAction?
    /// Upstream artwork URL. Fetched and cached by the shell, never rendered from the network
    /// directly, because `Image` loads its source during layout.
    let thumbnail: String?
    /// What the row is, so an artist can be drawn round and a category as a tile.
    let kind: GoosicCatalogKind
    /// A category's stripe colour, `#RRGGBB`.
    let color: String?

    init(
        id: String, title: String, subtitle: String, action: GoosicCardAction?,
        thumbnail: String? = nil, kind: GoosicCatalogKind = .unknown, color: String? = nil
    ) {
        self.id = id
        self.title = title
        self.subtitle = subtitle
        self.action = action
        self.thumbnail = thumbnail
        self.kind = kind
        self.color = color
    }

    var isArtist: Bool { kind == .artist }
}

struct GoosicShelf: Identifiable, Hashable {
    let id: String
    let title: String
    let cards: [GoosicCard]
    /// YouTube Music presents this shelf as song rows rather than artwork cards.
    var isList: Bool = false
}

struct GoosicQueue: Hashable {
    var tracks: [GoosicTrack]
    var currentIndex: Int

    var current: GoosicTrack? {
        guard tracks.indices.contains(currentIndex) else { return nil }
        return tracks[currentIndex]
    }
}

@MainActor
final class GoosicAppModel: Combine.ObservableObject {
    /// Test-only fixture state is selected at launch and never travels over the service wire.
    let usesDebugSidebarFixture: Bool
    @Combine.Published var route: GoosicRoute = .home
    /// Whether the user has chosen a screen since launch. Restoring the last route is startup
    /// state, and startup stops being true the moment somebody navigates.
    private var hasNavigatedSinceLaunch = false
    @Combine.Published var detail: GoosicEntityReference?
    @Combine.Published var query = ""
    @Combine.Published var submittedQuery = ""
    @Combine.Published var searchFilter: CatalogSearchFilter = .all
    @Combine.Published var libraryTab = "Playlists"
    @Combine.Published var status = "Service not connected"
    @Combine.Published var serviceConnected = false
    @Combine.Published var playbackState = GoosicPlaybackState(accountId: nil, owner: .none, generation: 0, sampleSequence: 0)
    /// The listening queue, as `QueueEngine` in `goosic-shell-support` last described it. Every
    /// rule about it — what plays next, shuffle, repeat, radio, Clear and Undo — is the engine's;
    /// this is only what to draw, and it changes only in `applyQueue(_:carrying:)`.
    @Combine.Published private(set) var queue = GoosicQueue(tracks: [], currentIndex: 0)
    /// The engine's last snapshot, for Up Next's sentence, Clear and Undo.
    @Combine.Published private(set) var queueSnapshot: QueueSnapshot = .empty
    /// The engine's id for each entry of `queue.tracks`, position for position. A queue may hold
    /// a song twice, and the one asked for is the one with that id.
    private(set) var queueEntryIDs: [UInt64] = []
    /// The full track behind each entry; the engine knows only video ids and titles.
    private var queueTracks: [UInt64: GoosicTrack] = [:]
    /// Pages a queue was started from, by the string the engine carries for each.
    private var queueSourceKeys: [String: CatalogKey] = [:]
    private let sharedQueue = SharedQueue()
    /// Where the queue is kept between launches; `nil` for a fixture, which must not touch it.
    private let savedQueueStore: SavedQueueStore?
    /// What the file last said, as `queueSaveVersion` counts it. `nil` until last run's queue has
    /// been restored, because writing before then would replace it with an empty one.
    private var writtenQueueVersion: QueueSaveVersion?
    /// The account the queue was built under, or `nil` for the guest. The queue is saved as its
    /// builder's and not at all while another account is active, so one person's rows never
    /// come back in another's queue.
    private var queueOwner: String?
    private var queueSaveTask: Task<Void, Never>?
    @Combine.Published var currentTrack: GoosicTrack?
    @Combine.Published var isPaused = true
    @Combine.Published var queueVisible = false
    /// Confirmed by the player, never assumed from a request. Published by `clock` rather than
    /// by the model, so a position tick redraws only the views that show time.
    let clock = PlaybackClock()
    /// The same position, copied on every accepted sample for the lyrics; see `LyricsClock`.
    let lyricsClock = LyricsClock()
    /// The real length of the loaded recording, from a sample that was not an advertisement.
    private var measuredDuration: (videoID: String, seconds: Double)?
    /// The recording whose wait for a measured length has started, and the one whose wait ran
    /// out. A page that fails to load, or never reports a length, must not leave the lyrics
    /// saying "Looking up…" for ever; after `lyricsLengthWait` the catalog length is used.
    private var lyricsLengthWaitVideoID: String?
    private var lyricsLengthWaitExpired: String?
    private static let lyricsLengthWait: UInt64 = 4_000_000_000
    private(set) var currentTime: Double {
        get { clock.position }
        set { clock.position = newValue }
    }
    @Combine.Published private(set) var duration: Double = 0
    @Combine.Published private(set) var volume: Double = 1
    @Combine.Published private(set) var isMuted = false
    @Combine.Published private(set) var isAdvertisement = false
    /// System media controls stay empty until the active renderer confirms one valid sample.
    @Combine.Published private(set) var hasConfirmedPlaybackSample = false
    /// The player is waiting to hear a requested track, or the page reports it buffering. Shown
    /// as a spinner in Play's place; it never outlives the host's start watch.
    @Combine.Published private(set) var isLoadingTrack = false
    @Combine.Published private(set) var autoplay = true
    @Combine.Published private(set) var shuffle = false
    @Combine.Published private(set) var repeatMode: RepeatMode = .off
    @Combine.Published private(set) var theme: GoosicTheme = .system
    /// Draw the playing track's artwork, blurred, behind the content. Only macOS can draw it;
    /// elsewhere the choice is stored and has no effect.
    @Combine.Published private(set) var artworkBackground = true
    /// Leave explicit tracks out of what is listed. Stored by Rust with the other listening
    /// preferences, so every shell honours the same choice.
    @Combine.Published private(set) var hideExplicit = false
    /// Where Goosic opens: `home`, `library`, `liked`, or `last`.
    @Combine.Published private(set) var startPage = "last"
    /// Skip decorative motion, on top of the system's own setting.
    @Combine.Published private(set) var reduceMotion = false
    /// Which releases the updater offers: `stable`, or `experimental` for pre-releases too.
    @Combine.Published private(set) var updateChannel = "stable"
    /// Told once stored preferences arrive (with the persisted channel), or with `nil` when reading
    /// them fails so the platform updater can still start on its cached fallback.
    var onUpdateChannelLoaded: ((String?) -> Void)?
    /// Told when the listener changes the update channel, so the platform updater can follow it.
    var onUpdateChannelChanged: ((String) -> Void)?
    /// What this account has rated, by video id. The catalog does not say whether a song is
    /// liked, so this is learned from Liked Music and from what the listener rates here. It shows
    /// what YouTube Music accepted, never a click it has not confirmed.
    @Combine.Published private(set) var ratings: [String: TrackRating] = [:]
    /// Channels and playlists this session saw saved or followed, so their buttons read right.
    @Combine.Published private(set) var subscriptions: [String: Bool] = [:]
    @Combine.Published private(set) var savedPlaylists: [String: Bool] = [:]
    /// Where the queue came from, for Up next and for a page's own Play button.
    @Combine.Published private(set) var queueSource: QueueSource?
    /// How the open list is sorted and what its find box holds. Views over the loaded rows
    /// only; a new page starts in its own order, unfiltered.
    @Combine.Published var trackSortOrder: TrackSortOrder = .custom
    @Combine.Published var trackFindText = ""
    /// The last few searches, newest first. Kept in the shell's own storage; never sent anywhere.
    @Combine.Published private(set) var recentSearches: [String] = []
    /// When the sleep timer pauses the music, if it is set to a length of time.
    @Combine.Published private(set) var sleepTimerDeadline: Date?
    /// The sleep timer pauses at the end of the song playing now.
    @Combine.Published private(set) var sleepAtEndOfSong = false
    private var sleepTimerToken: UInt64 = 0
    /// Shows the technical side of what goes wrong: status lines, bridge notices, error codes.
    /// Off, a listener sees one plain sentence; the log records everything either way.
    @Combine.Published private(set) var debugMode = false
    /// Show the playing song on the listener's Discord profile. A shell with no Discord bridge
    /// keeps the choice and ignores it.
    @Combine.Published private(set) var discordStatus = false
    /// The active account's Google session has ended: its profile answers as a guest. The shell
    /// says so and offers to sign in again, instead of showing guest pages under its name.
    @Combine.Published private(set) var sessionExpired = false
    /// A short message about something the listener just did, shown briefly and then gone.
    @Combine.Published private(set) var notice: GoosicNotice?
    private var noticeCounter: UInt64 = 0
    /// Local storage for preferences about this program rather than about listening.
    private let shellDefaults = UserDefaults.standard
    /// The last copy of each page, on disk per account, so a page opens at once and refreshes
    /// behind the listener.
    private let pageStore = CatalogPageStore()
    @Combine.Published var lyricsVisible = false
    /// The immersive full-screen player is showing. It displays lyrics, so it asks for them the
    /// way the lyrics panel does.
    @Combine.Published private(set) var fullPlayerOpen = false
    /// The mini player's Lyrics pane is showing. It asks for lyrics as the panel and the full
    /// player do, so the pane is filled even while both of those are closed.
    @Combine.Published private(set) var miniPlayerLyricsOpen = false
    @Combine.Published private(set) var lyrics: GoosicLyrics?
    @Combine.Published private(set) var lyricsStatus = "Nothing playing."
    /// True while lyrics are being looked up (or waiting for the real track length).
    @Combine.Published private(set) var isLoadingLyrics = false
    /// True when the last lookup failed for a recoverable reason (network/service error),
    /// distinct from "no lyrics found" so the UI can offer Retry.
    @Combine.Published private(set) var lyricsFailed = false
    @Combine.Published private(set) var legacyImportAvailable = false
    @Combine.Published private(set) var legacyImported = false
    @Combine.Published private(set) var playbackTransition: PlaybackTransition = .idle
    @Combine.Published private(set) var playbackTransitionToken: UInt64 = 0
    /// Serializes account/profile operations with every playback selection and control action.
    /// This is set before renderer detachment begins, so no user action can claim a new lease
    /// while a login or account promotion is between quiesce and Rust confirmation.
    @Combine.Published private(set) var accountOperationInProgress = false
    @Combine.Published var playbackLabVideoID = ""
    @Combine.Published private(set) var hostStatus = "No official video loaded."
    @Combine.Published private(set) var hostDiagnostics = "No page loaded."
    @Combine.Published private(set) var accounts: [GoosicAccountSummary] = []
    @Combine.Published private(set) var activeAccountId: String?
    @Combine.Published private(set) var accountSnapshotEpoch: UInt64 = 0
    /// Every catalog page this session has requested, keyed so a late response cannot land on
    /// the wrong screen.
    @Combine.Published private(set) var pages: [CatalogKey: CatalogLoadState] = [:]
    /// Which catalog answers may still be applied. See `CatalogRequestLedger`: a key says which
    /// screen an answer belongs to, and this says whether it is still that screen's answer.
    private var catalogRequests = CatalogRequestLedger()
    @Combine.Published private(set) var continuations: [CatalogKey: CatalogContinuationState] = [:]

    func continuationState(for key: CatalogKey) -> CatalogContinuationState {
        continuations[key] ?? .idle
    }

    /// When each cached page was last confirmed fresh. See `CatalogFreshness`.
    private var pageCachedAt: [CatalogKey: Date] = [:]

    /// Which reader produced each page, so its continuation goes back to the same one. See
    /// `CatalogPageSource`.
    private var pageSources: [CatalogKey: CatalogPageSource] = [:]

    /// The playlists this account owns, for the "Add to playlist" destinations. Loaded on
    /// demand, because most sessions never open the menu.
    @Combine.Published private(set) var userPlaylists: [PersonalPlaylistSummary] = []
    @Combine.Published private(set) var userPlaylistsState: CatalogContinuationState = .idle
    /// A change the account has been asked to make and has not yet confirmed. The menu closes
    /// immediately, so this is what lets a failure be reported after the fact.
    @Combine.Published private(set) var libraryOperationInProgress = false

    /// Pages being shown from cache whose refresh did not succeed. The page is still worth
    /// showing; the screen just should not imply it is current.
    @Combine.Published private(set) var staleRefreshFailed: Set<CatalogKey> = []

    private var client: GoosicServiceClient?
    /// A seek the user asked for but the player has not confirmed yet. Without this the slider
    /// snaps back to the live position between a drag and the next bridge event. `origin` lets
    /// short lyric-line seeks tighten their landed tolerance against stale pre-seek samples.
    private var pendingSeek: (position: Double, origin: Double, requestedAt: Date)?
    /// Whether the active media element reported a stalled buffer or seek on the latest sample.
    private var isBuffering = false
    /// Previous confirmed `currentTime`, used to distinguish real stalls from transient MSE
    /// `readyState < 3` reports while audio is actively advancing.
    private var lastSampledTime: Double?
    /// Catalog duration used when a lyrics lookup ran before the player reported a real length;
    /// if the measured length later differs by >= 2 s (e.g. a video cut), lyrics are re-fetched.
    private var lyricsCatalogFallbackDuration: (videoID: String, seconds: UInt32?)?
    /// When this play's end moves the queue, and whether an advertisement left it paused. Begun
    /// again for every load, so the player's repeated `ended` polls cannot skip several tracks.
    private var endGuard = EndGuard()
    /// Songs the official player refused this session, by video id. They stay listed, dimmed,
    /// but are left out when a list starts playing and when radio adds recommendations, as on
    /// Windows. Kept for the session only: a refusal can be regional or temporary.
    @Combine.Published private(set) var refusedVideoIDs: Set<String> = []

    /// Whether the official player refused this song earlier in the session.
    func isRefused(_ track: GoosicTrack) -> Bool {
        refusedVideoIDs.contains(track.videoID)
    }
    /// The listener paused the current track; a pause at its last second is theirs, not its end.
    private var listenerPaused = false
    /// Keeps a song paused for sleep paused after the Mac wakes, until the listener plays it.
    private var sleepHold = SleepHold()
    /// The next track the queue starts should load paused: a swapped song the listener paused was
    /// refused, and the queue is moving past it. Consumed by that load, inside `play`.
    private var pauseNextLoad = false
    /// `pauseNextLoad`, held for the song radio is still being fetched to continue with. A Play
    /// or Pause press, or a song the listener chooses, drops it: those are fresh choices.
    private var pauseAfterRadio = false
    /// The preferred volume has not been pushed to this load's player yet. The page reports its
    /// own volume, so the preference is applied once per load rather than fought over.
    private var volumeAppliedForLoad = false
    /// A volume pushed into the renderer that it has not echoed back yet. While this is set, the
    /// volume the renderer reports describes the past. See `VolumeSync`.
    private var requestedVolume: Double?
    private var requestedMuted: Bool?
    /// Coalesces preference writes: a volume drag would otherwise queue a file write and a
    /// service round trip per step, on a transport that is strictly serial.
    private var pendingPreferenceSave: GoosicPreferencesPatch?
    private var preferenceSaveToken: UInt64 = 0
    let officialPlaybackHost: OfficialPlaybackHost
    let personalCatalogHost: PersonalCatalogHost
    private var systemMediaControls: SystemMediaControls?
    private var accountLoginHost: AccountLoginHost?
    private var accountTransitionToken: UInt64 = 0
    let artwork = ArtworkCache()
    /// The track the loaded lyrics belong to, so a stale answer cannot land on a new song.
    private var lyricsVideoID: String?
    /// Monotonic token invalidating superseded lyrics lookups and retries across track changes.
    private var lyricsRequestVersion: UInt64 = 0
    /// Bumped when artwork arrives. Views read it so a late thumbnail re-renders its card.
    @Combine.Published private(set) var artworkVersion: UInt64 = 0
    private var lastPublishedArtwork: URL?

    var activeAccount: GoosicAccountSummary? {
        guard let activeAccountId else { return nil }
        return accounts.first { $0.id == activeAccountId }
    }

    var activeAccountLabel: String {
        activeAccount?.displayName ?? "Guest profile"
    }

    /// The local file for a piece of artwork, or `nil` while it is still being fetched.
    ///
    /// Safe to call from a view body: it never blocks and never touches the network inline.
    func artworkFile(for remote: String?) -> URL? {
        artwork.localFile(for: remote)
    }

    init(debugSidebarFixture: Bool = false, savedQueueStore: SavedQueueStore? = nil) {
        self.savedQueueStore = savedQueueStore ?? (debugSidebarFixture ? nil : SavedQueueStore())
        usesDebugSidebarFixture = debugSidebarFixture
        officialPlaybackHost = OfficialPlaybackHost()
        personalCatalogHost = PersonalCatalogHost()
        artwork.onArtworkLoaded = { [weak self] in
            guard let self, let thumbnail = self.currentTrack?.thumbnail,
                  let file = self.artwork.localFile(for: thumbnail),
                  file != self.lastPublishedArtwork else { return }
            self.lastPublishedArtwork = file
            // Individual covers observe their cache. Only the playing track's backdrop and
            // palette require an application-wide refresh.
            self.artworkVersion &+= 1
        }
        officialPlaybackHost.onEvent = { [weak self] event in
            self?.receive(event)
        }
        officialPlaybackHost.onDiagnostics = { [weak self] report in
            self?.hostDiagnostics = report
        }
        officialPlaybackHost.onPageAdvanced = { [weak self] finishedVideoID in
            self?.officialPlayerMovedOn(from: finishedVideoID)
        }
        officialPlaybackHost.onPageSwappedBeforePlaying = { [weak self] swap in
            self?.officialPageSwappedBeforePlaying(swap)
        }
        officialPlaybackHost.onNeverStarted = { [weak self] requestedVideoID in
            self?.officialTrackNeverStarted(requestedVideoID)
        }
        officialPlaybackHost.onStallReload = { [weak self] videoID, adoptions in
            self?.officialTrackStalled(videoID: videoID, adoptions: adoptions)
        }
        officialPlaybackHost.onPlaybackStopped = { [weak self] message in
            guard let self, let message else { return }
            // As on Linux and Windows: the page stopped the song, so it is not shown as paused.
            self.announce(message, isError: true)
        }
        officialPlaybackHost.onLoadingChanged = { [weak self] loading in
            guard let self, self.isLoadingTrack != loading else { return }
            self.isLoadingTrack = loading
        }
        officialPlaybackHost.onStatus = { [weak self] message in
            self?.hostStatus = message
        }
        systemMediaControls = SystemMediaControls(model: self) { [weak self] state in
            self?.officialPlaybackHost.publishNowPlaying(state)
        }
        officialPlaybackHost.onMediaCommand = { [weak self] command in
            self?.systemMediaControls?.perform(command)
        }
        updateSystemMediaControls()
        recentSearches = shellDefaults.stringArray(forKey: ShellDefaultsKey.recentSearches) ?? []
        debugMode = shellDefaults.bool(forKey: ShellDefaultsKey.debugMode)
        discordStatus = shellDefaults.bool(forKey: ShellDefaultsKey.discordStatus)
        if debugSidebarFixture { installDebugSidebarFixture() }
    }

    /// An artist page with a full header, for the hero. Its banner is a real one, so the artwork
    /// cache fetches it anonymously like any cover; the page itself is local. The banner can be
    /// replaced through `GOOSIC_UI_FIXTURE_BANNER`, or removed with an empty value to see the
    /// portrait, and the portrait through `GOOSIC_UI_FIXTURE_PORTRAIT`.
    /// Fills the queue for a fixture without loading anything: the engine's effects are dropped.
    func adoptFixtureQueue(_ tracks: [GoosicTrack], current: Int) {
        let command = QueueCommand.launch(tracks: tracks, start: current, kind: .ordered,
                                          sourceTitle: nil, sourceKey: nil, shuffle: nil)
        applyQueue(sharedQueue.handle(command), carrying: tracks, replacing: true)
    }

    private func installArtistFixture() {
        let environment = ProcessInfo.processInfo.environment
        let banner = environment["GOOSIC_UI_FIXTURE_BANNER"] ?? "https://lh3.googleusercontent.com/Pv9rzAkKxKnCVe0AMsldl2m5vTXw1dJCABk8tuCUZqfDO2JDUVLW5D4mlx6Pb6j0_UYt_PiGgr8juC4=w2880-h1200-p-l90-rj"
        let portrait = environment["GOOSIC_UI_FIXTURE_PORTRAIT"]
        let tracks = (1...5).map { index in
            GoosicTrack(id: "fixture-artist-track-\(index)", title: "Fixture top song \(index)",
                subtitle: "Fixture artist", artist: "Fixture artist",
                artistID: "fixture-artist", album: "Fixture album", albumID: nil, duration: "3:00",
                videoID: "fixture-artist-video-\(index)", explicit: index == 2)
        }
        let key = CatalogKey.entity(.artist("fixture-artist"))
        pages[key] = .loaded(CatalogPageView(id: "fixture-artist", title: "Omar Courtz",
            subtitle: "", shelves: [], tracks: tracks, nextCursor: nil,
            allTracksID: "VLfixture-all", truncated: false,
            artist: GoosicArtistHeader(
                banner: banner.isEmpty ? nil : banner,
                portrait: portrait,
                audience: "28.9M monthly audience",
                description: "A fixture description long enough to wrap onto several lines, so the About popover shows how a real biography reads.",
                subscribers: "1.62M"
            )))
        detail = .artist("fixture-artist")
    }

    /// A dense, local-only sidebar makes visual and accessibility regressions reproducible
    /// without a YouTube request, account login, or Rust child process.
    private func installDebugSidebarFixture() {
        let accountID = "00000000-0000-0000-0000-000000000001"
        accounts = [GoosicAccountSummary(
            id: accountID,
            webkitProfileId: "00000000-0000-0000-0000-000000000002",
            displayName: "UI Test Account",
            email: "ui-test@example.invalid"
        )]
        activeAccountId = accountID
        dispatchQueue(.setRadioAccount(accountID))
        serviceConnected = true
        status = "UI test fixture"
        userPlaylists = (1...40).map { index in
            PersonalPlaylistSummary(
                id: "ui-test-playlist-\(index)",
                title: String(format: "Fixture playlist %02d", index),
                subtitle: "UI test data",
                thumbnail: nil
            )
        }
        userPlaylistsState = .idle
        if ProcessInfo.processInfo.environment["GOOSIC_UI_FIXTURE"] == "quality" {
            let tracks = (1...12).map { index in
                GoosicTrack(id: "fixture-track-\(index)", title: "Fixture song \(index)",
                    subtitle: "A long representative artist and album name", artist: "Fixture artist",
                    artistID: nil, album: "Fixture album", albumID: nil, duration: "3:00",
                    videoID: "fixture-video-\(index)", explicit: index == 3)
            }
            let key = CatalogKey.playlist("ui-quality")
            pages[key] = .loaded(CatalogPageView(id: "ui-quality",
                title: "A representative playlist with a long collection title",
                subtitle: "Playlist • Fixture owner • 2026", shelves: [], tracks: tracks,
                nextCursor: nil, allTracksID: nil, truncated: false))
            detail = .playlist("ui-quality")
            adoptFixtureQueue(Array(tracks.prefix(4)), current: 1)
            currentTrack = tracks[1]
            lyricsVideoID = tracks[1].videoID
            let fixtureLyrics = GoosicLyrics(source: "fixture", synced: true,
                lines: (0..<20).map { GoosicLyricsLine(atMs: Int64($0 * 5000), text: "Fixture lyric line \($0 + 1)") })
            lyrics = fixtureLyrics
            lyricsClock.load(fixtureLyrics, position: 0, frozen: true)
            lyricsStatus = "Synced lyrics"
            queueVisible = true
        }
        if ProcessInfo.processInfo.environment["GOOSIC_UI_FIXTURE"] == "perf" {
            installPerformanceFixture()
        }
        if ProcessInfo.processInfo.environment["GOOSIC_UI_FIXTURE"] == "artist" {
            installArtistFixture()
        }
    }

    /// Pages as large as a real account's, and a clock that publishes the way the official
    /// player's samples do, so scrolling can be measured the same way before and after a change.
    /// Artwork URLs are fixed, so a seeded artwork cache makes the covers real images too.
    private func installPerformanceFixture() {
        func track(_ index: Int, prefix: String) -> GoosicTrack {
            // Every tenth row repeats an earlier song, as a playlist holding it twice does.
            let song = index % 10 == 9 ? index - 7 : index
            return GoosicTrack(id: "perf-\(prefix)-\(song)", title: "Performance song \(song)",
                subtitle: "Song • Fixture artist \(song % 40) • Fixture album \(song % 90)",
                artist: "Fixture artist \(song % 40)", artistID: "perf-artist-\(song % 40)",
                album: "Fixture album \(song % 90)", albumID: "perf-album-\(song % 90)",
                duration: "\(2 + song % 4):\(String(format: "%02d", song % 60))",
                videoID: "perf-\(prefix)-\(song)", explicit: song % 7 == 0,
                thumbnail: "https://i.ytimg.com/vi/goosic-perf-\(song % 600)/hqdefault.jpg")
        }
        let playlist = (0..<1_500).map { track($0, prefix: "list") }
        let key = CatalogKey.playlist("perf-playlist")
        pages[key] = .loaded(CatalogPageView(id: "perf-playlist", title: "Performance playlist",
            subtitle: "Playlist • Fixture owner • 2026", shelves: [], tracks: playlist,
            nextCursor: nil, allTracksID: nil, truncated: false))
        let shelves = (0..<12).map { shelf -> GoosicShelf in
            let cards = (0..<24).map { index -> GoosicCard in
                let item = track(shelf * 24 + index, prefix: "home")
                if shelf == 0 {
                    return GoosicCard(id: item.id, title: item.title, subtitle: item.artist,
                        action: .play(item), thumbnail: item.thumbnail, kind: .song)
                }
                return GoosicCard(id: "perf-card-\(shelf)-\(index)", title: "Fixture mix \(shelf)-\(index)",
                    subtitle: "Playlist • Fixture owner", action: .show(.playlist("perf-playlist")),
                    thumbnail: item.thumbnail, kind: shelf % 4 == 3 ? .artist : .playlist)
            }
            return GoosicShelf(id: "perf-shelf-\(shelf)", title: "Fixture shelf \(shelf)", cards: cards,
                isList: shelf == 0)
        }
        pages[.route(.home)] = .loaded(CatalogPageView(id: "perf-home", title: "", subtitle: "",
            shelves: shelves, tracks: [], nextCursor: nil, allTracksID: nil, truncated: false))
        route = .home
        if ProcessInfo.processInfo.environment["GOOSIC_PERF_PAGE"] == "playlist" {
            detail = .playlist("perf-playlist")
        }
        let queued = (0..<500).map { track($0, prefix: "queue") }
        adoptFixtureQueue(queued, current: 3)
        currentTrack = queued[3]
        isPaused = false
        duration = 240
        queueVisible = ProcessInfo.processInfo.environment["GOOSIC_PERF_PAGE"] == "queue"
        // The official player reports every 500 ms and the model publishes the position once
        // its displayed second changes, exactly as `receive(_: OfficialPlaybackEvent)` does.
        var position = 0.0
        Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                position = position >= 240 ? 0 : position + 0.5
                if abs(self.currentTime - position) >= 0.9 {
                    self.currentTime = position
                    self.updateSystemMediaControls()
                }
            }
        }
    }

    // MARK: - Navigation

    func navigate(to route: GoosicRoute) {
        // A second click on the selected tab used to republish the whole model, rebuild the
        // catalog tree, and write preferences. On a dense page that was
        // enough to trigger macOS's beach ball even though nothing had changed.
        guard self.route != route || detail != nil else { return }
        hasNavigatedSinceLaunch = true
        self.route = route
        detail = nil
        loadRoute(route)
        savePreferences(GoosicPreferencesPatch(lastRoute: route.rawValue))
    }

    func show(_ entity: GoosicEntityReference) {
        hasNavigatedSinceLaunch = true
        let entity = entity.normalized
        if detail != entity {
            trackSortOrder = .custom
            trackFindText = ""
        }
        detail = entity
        loadEntity(entity)
    }

    func closeDetail() {
        detail = nil
    }

    /// Whether a greeting is still in flight. Between creating the client and hearing back,
    /// `serviceConnected` is false and the reconnect control is showing, so without this a click
    /// would start a second child process while the first is still answering.
    @Combine.Published private(set) var isConnecting = false

    /// Which connection attempt is current. A discarded client is not deallocated at once -- its
    /// queued request holds it -- so its reply can still arrive, and would otherwise either
    /// announce success for a process being thrown away or drive the shared failure path and
    /// tear down the client that replaced it.
    private var connectionEpoch: UInt64 = 0

    func connect() {
        // A client that exists but never completed the handshake -- the process started and then
        // the greeting failed or was rejected -- would otherwise make this a no-op, leaving the
        // reconnect control visible, enabled, and dead. Drop it and start over instead.
        if client != nil {
            guard !serviceConnected, !isConnecting else { return }
            // Closed explicitly: the client's read loop keeps it alive while the child runs, so
            // dropping the reference alone would leave the old service running.
            client?.close()
            client = nil
        }
        connectionEpoch &+= 1
        let epoch = connectionEpoch
        do {
            client = try GoosicServiceClient()
            serviceConnected = false
            isConnecting = true
            status = "Connecting to Rust service…"
            send(command: "hello") { [weak self] response in
                guard let self, epoch == self.connectionEpoch else { return }
                self.isConnecting = false
                self.apply(response)
                self.serviceConnected = true
                self.status = response.payload?.message ?? "Rust service connected."
                self.loadPreferences()
                self.loadAccounts()
            } failure: { [weak self] _ in
                // The shared handler already reports the error and drops the transport. This
                // only has to release the attempt, so the control works again -- including after
                // a rejection the service answered, which leaves the client in place.
                guard let self, epoch == self.connectionEpoch else { return }
                self.isConnecting = false
                self.onUpdateChannelLoaded?(nil)
            }
        } catch {
            isConnecting = false
            status = error.localizedDescription
            onUpdateChannelLoaded?(nil)
        }
    }

    // MARK: - Accounts

    func loadAccounts() {
        guard client != nil else { return }
        send(command: "accounts.get") { [weak self] response in
            guard let self, let snapshot = response.payload?.accounts else { return }
            self.applyAccounts(snapshot, initial: self.accountSnapshotEpoch == 0)
        } failure: { [weak self] error in
            self?.status = "Could not read account profiles: \(Self.describe(error).message)"
        }
    }

    /// Applies a Rust snapshot only if it is not older than the one already rendered. This keeps
    /// a late accounts.get response from resurrecting an account after a switch.
    private func applyAccounts(_ snapshot: GoosicAccountsSnapshot, initial: Bool = false) {
        guard AccountSnapshotSelection.accepts(epoch: snapshot.epoch, currentEpoch: accountSnapshotEpoch, initial: initial) else { return }
        let previousAccountId = activeAccountId
        let accountChanged = previousAccountId != snapshot.activeAccountId || initial
        accounts = snapshot.accounts
        activeAccountId = snapshot.activeAccountId
        accountSnapshotEpoch = snapshot.epoch
        let personalProfile = activeAccount.flatMap { UUID(uuidString: $0.webkitProfileId) }
        personalCatalogHost.bind(profileIdentifier: personalProfile)
        // Bind the account's WebKit profile before telling the queue engine, so any personal radio
        // request for the new account reaches its own profile rather than the previous one.
        if activeAccountId != previousAccountId {
            dispatchQueue(.setRadioAccount(activeAccountId))
        }
        if accountChanged {
            sessionExpired = false
            ratings.removeAll()
            subscriptions.removeAll()
            savedPlaylists.removeAll()
            // Home read as the guest before the account was known is not this account's Home;
            // dropping it lets the account's own last copy stand in while the fresh one loads.
            if activeAccount != nil { pages.removeValue(forKey: .route(.home)) }
        }
        pages = pages.filter { key, _ in
            if case .library = key { return false }
            return true
        }
        // Every catalog answer still in flight was asked for as whoever was signed in a moment
        // ago. Home is the one that bites: it is requested anonymously at launch because the
        // active account is not known yet, and the signed-in request below races the guest answer
        // that is already on its way. Without this the guest feed frequently wins, and reloading
        // does not help because the reload is not what was wrong.
        pageCachedAt.removeAll()
        pageSources.removeAll()
        staleRefreshFailed.removeAll()
        for waiting in catalogRequests.invalidateAll() {
            // A dropped answer leaves its screen on "Loading…" with nothing coming, so anything
            // that was waiting goes back to idle and is asked for again when it is next shown.
            continuations.removeValue(forKey: waiting)
            if case .loading = state(for: waiting) { pages[waiting] = .idle }
        }
        if accountChanged, activeAccount != nil { learnLikedMusicAndWarmLibrary() }
        if activeAccount != nil {
            switch route {
            case .library:
                loadLibrary(section: PersonalLibrarySection(rawValue: libraryTab) ?? .playlists)
            case .home:
                // Home may already hold the guest feed from before the account was known; the
                // signed-in feed replaces it rather than continuing it.
                loadPersonalHome(force: true)
            default:
                break
            }
        } else {
            // Signing out is the same problem in reverse: what is on screen belongs to an account
            // that is no longer active, so the visible route is asked for again anonymously.
            loadRoute(route, force: true)
        }
        guard initial else { return }
        restoreSavedQueue()
        // A persisted active account is startup state, not a user transition. Bind its profile
        // directly after accounts.get and do not manufacture a playback lease transition.
        if let profile = activeAccount?.webkitProfileId,
           let uuid = UUID(uuidString: profile),
           playbackState.owner == .none {
            officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: uuid))
        }
    }

    func signIn() {
        beginAccountLogin()
    }

    func beginAccountLogin() {
        guard canChangeAccount else { return }
        guard client != nil else {
            status = "Connect to the Rust service before signing in."
            return
        }
        guard beginAccountOperation() else { return }
        let priorProfile = activeAccount.flatMap { UUID(uuidString: $0.webkitProfileId) } ?? OfficialPlaybackProfile.guest.identifier
        prepareForAccountTransition(success: { [weak self] in
            guard let self else { return }
            let host = AccountLoginHost()
            self.accountLoginHost = host
            host.onCompleted = { [weak self] result, host in
                guard let self else { return }
                self.upsertAndActivate(result, host: host, priorProfile: priorProfile)
            }
            host.onCancelled = { [weak self] in
                self?.accountLoginHost = nil
                self?.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
                self?.finishAccountOperation()
            }
            host.start()
            self.status = "Sign in in the secure account window."
        }, failure: { [weak self] message in
            guard let self else { return }
            self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
            self.finishAccountOperation()
            self.status = message
        })
    }

    func switchAccount(to id: String) {
        guard accounts.contains(where: { $0.id == id }) else { return }
        guard id != activeAccountId else { return }
        guard canChangeAccount else { return }
        guard beginAccountOperation() else { return }
        performAccountTransition(command: "accounts.activate", payload: GoosicRequestPayload(generation: playbackState.generation, accountId: id), target: id)
    }

    /// Signs the active account out, as Windows does: Goosic forgets it, and its profile — its
    /// sign-in, its cookies, its copies of pages — is cleared from this computer.
    func signOut() {
        guard let id = activeAccountId else { return }
        removeAccount(id)
    }

    /// Keeps every account but stops using one, so the catalog is browsed anonymously.
    func browseAsGuest() {
        guard activeAccountId != nil else { return }
        guard canChangeAccount else { return }
        guard beginAccountOperation() else { return }
        performAccountTransition(command: AccountTransitionCommand.activationCommand(for: nil), payload: GoosicRequestPayload(generation: playbackState.generation, accountId: nil), target: nil)
    }

    func removeAccount(_ id: String) {
        guard accounts.contains(where: { $0.id == id }) else { return }
        guard canChangeAccount else { return }
        let target = id == activeAccountId ? nil : activeAccountId
        guard beginAccountOperation() else { return }
        performAccountTransition(command: "accounts.remove", payload: GoosicRequestPayload(generation: playbackState.generation, accountId: id), target: target, removeId: id)
    }

    private var canChangeAccount: Bool {
        guard AccountOperationGate.canInteract(isInProgress: accountOperationInProgress) else {
            status = "An account operation is already in progress."
            return false
        }
        guard AccountTransitionGate.canStart(owner: playbackState.owner, advertisement: isAdvertisement, transition: playbackTransition) else {
            if isAdvertisement {
                status = "Account changes are unavailable during an advertisement."
            } else {
            status = "Account changes are unavailable while playback is transitioning."
            }
            return false
        }
        return true
    }

    @discardableResult
    private func beginAccountOperation() -> Bool {
        guard AccountOperationGate.canInteract(isInProgress: accountOperationInProgress) else {
            status = "An account operation is already in progress."
            return false
        }
        accountOperationInProgress = true
        return true
    }

    private func finishAccountOperation() {
        accountOperationInProgress = false
    }

    private func upsertAndActivate(_ result: AccountLoginResult, host: AccountLoginHost, priorProfile: UUID) {
        guard client != nil else {
            host.discardStaging()
            officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
            accountLoginHost = nil
            finishAccountOperation()
            status = "Could not save account profile: Rust service is unavailable."
            return
        }
        let upsert = GoosicAccountUpsert(
            id: result.accountId.uuidString.lowercased(),
            webkitProfileId: result.profileId.uuidString.lowercased(),
            displayName: result.summary.displayName,
            email: result.summary.email,
            channel: result.summary.channel,
            avatarUrl: result.summary.avatarUrl
        )
        status = "Saving account profile…"
        send(command: "accounts.upsert", payload: GoosicRequestPayload(account: upsert)) { [weak self] response in
            guard let self else { return }
            let snapshot = response.payload?.accounts
            let id = snapshot?.accounts.first(where: { $0.id == upsert.id })?.id ?? upsert.id!
            self.activateStagedAccount(id: id, host: host, priorProfile: priorProfile, snapshot: snapshot)
        } failure: { [weak self] error in
            guard let self else { return }
            host.discardStaging()
            self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
            self.accountLoginHost = nil
            self.finishAccountOperation()
            self.status = "Could not save account profile: \(Self.describe(error).message)"
        }
    }

    private func activateStagedAccount(id: String, host: AccountLoginHost, priorProfile: UUID, snapshot: GoosicAccountsSnapshot?) {
        prepareForAccountTransition(success: { [weak self] in
            guard let self else { return }
            let token = self.beginAccountTransition()
            var payload = GoosicRequestPayload(accountId: id)
            payload.generation = self.playbackState.generation
            self.send(command: "accounts.activate", payload: payload) { [weak self] response in
                guard let self, self.isCurrentAccountTransition(token) else { return }
                guard response.ok else {
                    self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
                    self.rollbackStagedAccount(id: id, host: host, priorProfile: priorProfile, token: token,
                                               message: "Account activation was rejected by Rust.")
                    return
                }
                self.apply(response)
                if let accounts = response.payload?.accounts ?? snapshot { self.applyAccounts(accounts) }
                let profile = self.accounts.first(where: { $0.id == id }).flatMap { UUID(uuidString: $0.webkitProfileId) }
                guard let profile else {
                    self.rollbackStagedAccount(id: id, host: host, priorProfile: priorProfile, token: token, message: "Rust activated an account without a valid profile.")
                    return
                }
                guard AccountStagingLifecycle.canCommit(upsertSucceeded: true, activationSucceeded: true, rebindSucceeded: true) else {
                    self.rollbackStagedAccount(id: id, host: host, priorProfile: priorProfile, token: token, message: "Could not commit the staged account profile.")
                    return
                }
                self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: profile))
                host.commitPromotion()
                self.accountLoginHost = nil
                self.clearAccountScopedUI()
                self.finishAccountTransition(token)
                self.finishAccountOperation()
                self.status = "Signed in to the new account."
            } failure: { [weak self] error in
                guard let self, self.isCurrentAccountTransition(token) else { return }
                self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
                self.rollbackStagedAccount(id: id, host: host, priorProfile: priorProfile, token: token, message: "Account activation failed: \(Self.describe(error).message)")
            }
        }, failure: { [weak self] message in
            guard let self else { return }
            // Upsert has already persisted metadata, so a release/quiesce failure must follow
            // the same deterministic rollback path as activation failure.
            self.rollbackStagedAccount(id: id, host: host, priorProfile: priorProfile,
                                       token: self.accountTransitionToken,
                                       message: message)
        })
    }

    private func rollbackStagedAccount(id: String, host: AccountLoginHost, priorProfile: UUID, token: UInt64, message: String) {
        host.discardStaging()
        officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
        var payload = GoosicRequestPayload(accountId: id)
        payload.generation = playbackState.generation
        send(command: "accounts.remove", payload: payload) { [weak self] response in
            guard let self, self.isCurrentAccountTransition(token) else { return }
            self.apply(response)
            if let accounts = response.payload?.accounts { self.applyAccounts(accounts) }
            self.accountLoginHost = nil
            self.finishAccountTransition(token)
            self.finishAccountOperation()
            self.status = message
        } failure: { [weak self] _ in
            guard let self, self.isCurrentAccountTransition(token) else { return }
            self.accountLoginHost = nil
            self.finishAccountTransition(token)
            self.finishAccountOperation()
            self.status = "\(message) Metadata rollback also failed; refresh accounts before retrying."
        }
    }

    private func performAccountTransition(
        command: String,
        payload: GoosicRequestPayload,
        target: String?,
        removeId: String? = nil,
        snapshot: GoosicAccountsSnapshot? = nil
    ) {
        let priorProfile = activeAccount.flatMap { UUID(uuidString: $0.webkitProfileId) } ?? OfficialPlaybackProfile.guest.identifier
        let removedProfile = removeId
            .flatMap { id in accounts.first { $0.id == id } }
            .flatMap { UUID(uuidString: $0.webkitProfileId) }
        prepareForAccountTransition(success: { [weak self] in
            guard let self else { return }
            let token = self.beginAccountTransition()
            self.status = "Changing account…"
            var transitionPayload = payload
            // Releasing a lease may advance Rust's generation. Account transitions must carry
            // the generation returned by that release, never the pre-quiesce value.
            transitionPayload.generation = self.playbackState.generation
            self.send(command: command, payload: transitionPayload) { [weak self] response in
                guard let self, self.isCurrentAccountTransition(token) else { return }
                guard response.ok else {
                    self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
                    self.finishAccountTransition(token)
                    self.finishAccountOperation()
                    self.status = "Account change was rejected by Rust."
                    return
                }
                self.apply(response)
                if let snapshot = response.payload?.accounts ?? snapshot {
                    self.applyAccounts(snapshot)
                } else {
                    self.loadAccounts()
                }
                // Rebind only after Rust confirms the durable transition. A failed transition
                // leaves the previous profile and its UI intact.
                let profile = target.flatMap { id in self.accounts.first(where: { $0.id == id })?.webkitProfileId }
                    .flatMap(UUID.init(uuidString:))
                    ?? OfficialPlaybackProfile.guest.identifier
                self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: profile))
                self.clearAccountScopedUI()
                self.finishAccountTransition(token)
                self.finishAccountOperation()
                self.status = target == nil ? "Signed out." : "Active account changed."
                // The copies of a profile's pages are its catalog metadata, and they go with it.
                if let removeId { self.pageStore.removeScope(removeId) }
                if let removedProfile {
                    self.personalCatalogHost.clearProfile(removedProfile) {}
                }
                // A different account is a different Home; start there, as Windows does.
                self.detail = nil
                self.route = .home
                self.loadRoute(.home, force: true)
            } failure: { [weak self] error in
                guard let self, self.isCurrentAccountTransition(token) else { return }
                self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
                self.finishAccountTransition(token)
                self.finishAccountOperation()
                self.status = "Account change failed: \(Self.describe(error).message)"
            }
        }, failure: { [weak self] message in
            guard let self else { return }
            self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
            self.finishAccountOperation()
            self.status = message
        })
    }

    private func beginAccountTransition() -> UInt64 {
        accountTransitionToken &+= 1
        playbackTransition = .releasing
        return accountTransitionToken
    }

    private func isCurrentAccountTransition(_ token: UInt64) -> Bool { token == accountTransitionToken }

    private func finishAccountTransition(_ token: UInt64) {
        guard token == accountTransitionToken else { return }
        playbackTransition = .idle
    }

    private func clearAccountScopedUI() {
        dispatchQueue(.reset)
        currentTrack = nil
        detail = nil
        submittedQuery = ""
        pages.removeAll()
        beginTrack()
        hasConfirmedPlaybackSample = false
        updateSystemMediaControls()
    }

    private func prepareForAccountTransition(
        success: @escaping @MainActor () -> Void,
        failure: @escaping @MainActor (String) -> Void
    ) {
        let priorProfile = activeAccount.flatMap { UUID(uuidString: $0.webkitProfileId) } ?? OfficialPlaybackProfile.guest.identifier
        guard playbackState.owner != .none else {
            // Keep the login-only web view from coexisting with a mounted playback renderer,
            // even when Rust currently reports no lease.
            officialPlaybackHost.detach(completion: success)
            return
        }
        let token = beginPlaybackTransition(.releasing)
        hasConfirmedPlaybackSample = false
        updateSystemMediaControls()
        let release: @MainActor () -> Void = { [weak self] in
            guard let self, self.isCurrentPlaybackTransition(token, kind: .releasing) else { return }
            let owner = self.playbackState.owner
            self.officialPlaybackHost.invalidateExpectations()
            self.send(command: "playback.release", payload: GoosicRequestPayload(owner: owner, generation: self.playbackState.generation)) { [weak self] response in
                guard let self, self.isCurrentPlaybackTransition(token, kind: .releasing) else { return }
                self.apply(response)
                self.officialPlaybackHost.detach { [weak self] in
                    guard let self, self.isCurrentPlaybackTransition(token, kind: .releasing) else { return }
                    self.finishPlaybackTransition(token)
                    success()
                }
            } failure: { [weak self] error in
                guard let self else { return }
                self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: priorProfile))
                self.finishPlaybackTransition(token)
                failure("Could not release playback for account change: \(Self.describe(error).message)")
            }
        }
        if playbackState.owner == .officialWebView { officialPlaybackHost.quiesce { release() } }
        else { release() }
    }

    // MARK: - Lyrics

    /// Nothing may be interpolated while the position cannot actually advance.
    var lyricsFrozen: Bool {
        isPaused || isBuffering || isAdvertisement || !serviceConnected
            || playbackTransition != .idle
    }

    /// The lyric line to highlight at the current position, or `nil` when nothing should be.
    var activeLyricIndex: Int? {
        guard lyrics != nil else { return nil }
        return lyricsClock.activeIndex
    }

    /// Which line is current at `positionMs`.
    ///
    /// The shell owns this rather than Rust: it is the side that knows the playback position
    /// moment to moment, and one implementation cannot drift from another.
    ///
    /// Unsynced lyrics never highlight, because guessing a position would be worse than showing
    /// the words plainly, and nothing is highlighted before the first line begins.
    static func activeLyricIndex(
        lines: [GoosicLyricsLine],
        synced: Bool,
        positionMs: Int64
    ) -> Int? {
        LyricsFollower.activeLineIndex(lines: lines, synced: synced, positionMs: positionMs)
    }

    func toggleLyrics() {
        lyricsVisible.toggle()
        if lyricsVisible {
            queueVisible = false
            loadLyricsIfNeeded()
        }
    }

    /// Opens or closes the full-screen player. Only presentation changes; playback is untouched.
    func setFullPlayerOpen(_ open: Bool) {
        guard open != fullPlayerOpen else { return }
        fullPlayerOpen = open
        if open { loadLyricsIfNeeded() }
    }

    /// Shows or hides the mini player's Lyrics pane. Only presentation changes.
    func setMiniPlayerLyricsOpen(_ open: Bool) {
        guard open != miniPlayerLyricsOpen else { return }
        miniPlayerLyricsOpen = open
        if open { loadLyricsIfNeeded() }
    }

    func installImportedLyrics(_ document: GoosicLyrics) {
        guard let track = currentTrack, LyricsTiming.valid(document) else {
            announce("Invalid lyrics timing. Check the line and word timestamps.", isError: true)
            return
        }
        lyricsRequestVersion &+= 1
        var imported = document
        imported.source = "Imported"
        lyrics = imported
        lyricsVideoID = track.videoID
        lyricsCatalogFallbackDuration = nil
        lyricsFailed = false
        isLoadingLyrics = false
        lyricsStatus = "Imported lyrics for this listening session."
        lyricsClock.load(imported, position: lyricsPosition, frozen: lyricsFrozen)
        announce("Imported lyrics")
    }

    /// Retries a failed lyrics lookup for the current track.
    func retryLyrics() {
        loadLyricsIfNeeded(force: true)
    }

    /// Fetches lyrics for the current track, unless they are already loaded for it.
    func loadLyricsIfNeeded(force: Bool = false) {
        guard lyricsVisible || fullPlayerOpen || miniPlayerLyricsOpen else { return }
        guard let track = currentTrack else {
            lyricsRequestVersion &+= 1
            lyrics = nil
            lyricsVideoID = nil
            lyricsFailed = false
            isLoadingLyrics = false
            lyricsStatus = "Nothing playing."
            lyricsClock.reset()
            return
        }
        if !force, lyricsVideoID == track.videoID { return }
        let measured = measuredDuration?.videoID == track.videoID ? measuredDuration?.seconds : nil
        // While the official player is loading the recording its first samples may belong to an
        // advertisement, whose length would match the wrong lyrics. Wait for a real one.
        if !force, measured == nil, playbackState.owner == .officialWebView,
           lyricsLengthWaitExpired != track.videoID {
            isLoadingLyrics = true
            lyricsFailed = false
            lyricsStatus = "Looking up lyrics for \(track.title)…"
            if lyricsLengthWaitVideoID != track.videoID {
                lyricsLengthWaitVideoID = track.videoID
                let waitingFor = track.videoID
                Task { [weak self] in
                    try? await Task.sleep(nanoseconds: Self.lyricsLengthWait)
                    guard let self, self.currentTrack?.videoID == waitingFor,
                          self.lyricsVideoID != waitingFor else { return }
                    self.lyricsLengthWaitExpired = waitingFor
                    self.loadLyricsIfNeeded()
                }
            }
            return
        }
        lyricsRequestVersion &+= 1
        let version = lyricsRequestVersion
        lyricsVideoID = track.videoID
        lyrics = nil
        lyricsFailed = false
        isLoadingLyrics = true
        lyricsStatus = "Looking up lyrics for \(track.title)…"
        lyricsClock.load(nil, position: lyricsPosition, frozen: true)
        let query = Self.lyricsLookupQuery(for: track, measured: measured)
        lyricsCatalogFallbackDuration = (measured == nil && playbackState.owner == .officialWebView)
            ? (track.videoID, query.durationSeconds)
            : nil
        performLyricsLookup(query: query, videoID: track.videoID, version: version, allowRetry: true)
    }

    private func performLyricsLookup(
        query: GoosicLyricsQuery, videoID: String, version: UInt64, allowRetry: Bool
    ) {
        send(
            command: "lyrics.get",
            payload: GoosicRequestPayload(lyrics: query)
        ) { [weak self] response in
            guard let self, self.lyricsRequestVersion == version,
                  self.currentTrack?.videoID == videoID,
                  self.lyrics?.source != "Imported" else { return }
            self.isLoadingLyrics = false
            self.lyricsFailed = false
            guard let document = response.payload?.lyrics, !document.lines.isEmpty else {
                self.lyricsStatus = "No lyrics were found for this track."
                return
            }
            self.lyrics = document
            self.lyricsStatus = document.synced
                ? "Synced lyrics from \(document.source)."
                : "Lyrics from \(document.source); this version is not synced."
            self.lyricsClock.load(document, position: self.lyricsPosition, frozen: self.lyricsFrozen)
        } failure: { [weak self] error in
            guard let self, self.lyricsRequestVersion == version,
                  self.currentTrack?.videoID == videoID,
                  self.lyrics?.source != "Imported" else { return }
            let described = Self.describe(error)
            if described.code == "lyricsNotFound" {
                self.isLoadingLyrics = false
                self.lyricsFailed = false
                self.lyrics = nil
                self.lyricsStatus = "No lyrics were found for this track."
                return
            }
            // One quiet retry after two seconds, matching Windows: LRCLIB timeouts frequently
            // succeed on the second ask once its cache warms up.
            if allowRetry {
                Task { [weak self] in
                    try? await Task.sleep(for: .seconds(2))
                    guard let self, self.lyricsRequestVersion == version,
                          self.currentTrack?.videoID == videoID,
                          self.lyrics?.source != "Imported" else { return }
                    self.performLyricsLookup(
                        query: query, videoID: videoID, version: version, allowRetry: false)
                }
                return
            }
            self.isLoadingLyrics = false
            self.lyricsFailed = true
            self.lyrics = nil
            self.lyricsStatus = "Could not load lyrics: \(described.message)"
        }
    }

    /// Builds a lyrics query from structured fields, falling back to a bare subtitle when
    /// `artist` is missing, matching Windows `LyricsLookup.For`.
    nonisolated static func lyricsLookupQuery(for track: GoosicTrack, measured: Double?) -> GoosicLyricsQuery {
        let trimmedArtist = track.artist.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedSubtitle = track.subtitle.trimmingCharacters(in: .whitespacesAndNewlines)
        let isBareSubtitle = !trimmedSubtitle.isEmpty
            && !trimmedSubtitle.contains("•") && !trimmedSubtitle.contains("·")
        let artist = !trimmedArtist.isEmpty ? trimmedArtist : (isBareSubtitle ? trimmedSubtitle : "")
        return GoosicLyricsQuery(
            title: track.title.trimmingCharacters(in: .whitespacesAndNewlines),
            artist: artist,
            album: track.album.trimmingCharacters(in: .whitespacesAndNewlines),
            durationSeconds: lyricsLookupDuration(measured: measured, catalog: track.duration)
        )
    }

    /// The length sent with a lyrics lookup. YouTube Music may play a different cut than the
    /// catalog row describes, such as a video with an intro, so the length the player reported
    /// wins; the catalog text is only a fallback when nothing was measured.
    nonisolated static func lyricsLookupDuration(measured: Double?, catalog: String) -> UInt32? {
        if let measured, measured.isFinite, measured > 0, measured < 100_000 {
            return UInt32(measured.rounded())
        }
        return durationSeconds(catalog)
    }

    /// Parses a display duration such as `3:42` or `1:02:03` into whole seconds.
    ///
    /// Returns `nil` for anything else, so a malformed value narrows the lyrics lookup with a
    /// wrong length rather than being guessed at.
    nonisolated static func durationSeconds(_ text: String) -> UInt32? {
        let parts = text.split(separator: ":")
        guard (2...3).contains(parts.count) else { return nil }
        var total: UInt32 = 0
        for part in parts {
            guard let value = UInt32(part.trimmingCharacters(in: .whitespaces)) else { return nil }
            let (scaled, scaleOverflow) = total.multipliedReportingOverflow(by: 60)
            guard !scaleOverflow else { return nil }
            let (sum, sumOverflow) = scaled.addingReportingOverflow(value)
            guard !sumOverflow else { return nil }
            total = sum
        }
        return total
    }

    // MARK: - Preferences

    /// Reads stored preferences, applies them, and only then loads the first screen — so the
    /// app opens where it was left rather than snapping there a moment later.
    private func loadPreferences() {
        send(command: "settings.get") { [weak self] response in
            guard let self else { return }
            if let settings = response.payload?.settings {
                self.apply(settings, restoringRoute: true)
            } else {
                self.onUpdateChannelLoaded?(nil)
            }
            // `self.route` deliberately, not the restored value: if the user navigated while this
            // was in flight, the screen to load is the one they are looking at.
            self.loadRoute(self.route)
        } failure: { [weak self] _ in
            guard let self else { return }
            self.onUpdateChannelLoaded?(nil)
            self.loadRoute(self.route)
        }
    }

    private func apply(_ settings: GoosicSettings, restoringRoute: Bool) {
        volume = min(max(settings.volume, 0), 1)
        isMuted = settings.muted
        dispatchQueue(.configure(
            shuffle: settings.shuffle,
            repeatMode: RepeatMode(rawValue: settings.repeatMode) ?? .off,
            autoplay: settings.autoplay
        ))
        setTheme(GoosicTheme.named(settings.theme), persist: false)
        artworkBackground = settings.artworkBackground ?? true
        hideExplicit = settings.hideExplicit ?? false
        startPage = settings.startPage ?? "last"
        reduceMotion = settings.reduceMotion ?? false
        updateChannel = settings.updateChannel ?? "stable"
        onUpdateChannelLoaded?(updateChannel)
        queueVisible = settings.queueVisible
        legacyImported = settings.importedFromLegacy
        legacyImportAvailable = settings.legacyAvailable
        // Preferences are read at launch and the answer can take seconds. Somebody who has
        // already picked a screen in that time has said where they want to be more recently than
        // the stored preference did, and yanking them back to last session's route is the kind of
        // bug that reads as the app fighting the user.
        if restoringRoute, !hasNavigatedSinceLaunch {
            switch startPage {
            case "home": route = .home
            case "library": route = .library
            case "liked":
                // Liked Music is a page rather than a route; it opens over Library once the
                // account is known, which is what makes it the account's.
                route = .library
                pendingStartPage = .likedMusic
            default:
                if let restored = GoosicRoute(rawValue: settings.lastRoute) { route = restored }
            }
        }
    }

    /// Liked Music asked for as the start page, opened once there is an account to open it as.
    private var pendingStartPage: GoosicEntityReference?

    func setHideExplicit(_ enabled: Bool) {
        guard enabled != hideExplicit else { return }
        hideExplicit = enabled
        savePreferences(GoosicPreferencesPatch(hideExplicit: enabled))
    }

    func setStartPage(_ page: String) {
        guard page != startPage else { return }
        startPage = page
        savePreferences(GoosicPreferencesPatch(startPage: page))
    }

    func setUpdateChannel(_ channel: String) {
        guard channel != updateChannel else { return }
        updateChannel = channel
        onUpdateChannelChanged?(channel)
        savePreferences(GoosicPreferencesPatch(updateChannel: channel))
    }

    func setReduceMotion(_ enabled: Bool) {
        guard enabled != reduceMotion else { return }
        reduceMotion = enabled
        savePreferences(GoosicPreferencesPatch(reduceMotion: enabled))
    }

    func setDebugMode(_ enabled: Bool) {
        debugMode = enabled
        shellDefaults.set(enabled, forKey: ShellDefaultsKey.debugMode)
    }

    func setDiscordStatus(_ enabled: Bool) {
        discordStatus = enabled
        shellDefaults.set(enabled, forKey: ShellDefaultsKey.discordStatus)
    }

    /// The rows a list shows, which leaves explicit ones out when the listener asked for that.
    func visible(_ tracks: [GoosicTrack]) -> [GoosicTrack] {
        hideExplicit ? tracks.filter { !$0.explicit } : tracks
    }

    func setAutoplay(_ enabled: Bool) {
        guard allowPlaybackInteraction() else { return }
        dispatchQueue(.setAutoplay(enabled))
        savePreferences(GoosicPreferencesPatch(autoplay: enabled))
    }

    /// Chooses an appearance, and stores it unless it came from storage in the first place.
    ///
    /// Publishing `theme` is what applies it: the shell hands it to SwiftUI as a preferred
    /// colour scheme, which is the only thing the backend honours.
    func setTheme(_ theme: GoosicTheme, persist: Bool = true) {
        self.theme = theme
        if persist {
            savePreferences(GoosicPreferencesPatch(theme: theme.rawValue))
        }
    }

    /// Decoration, not playback, so unlike the controls around it this is never gated on a
    /// playback transition.
    func setArtworkBackground(_ enabled: Bool) {
        guard enabled != artworkBackground else { return }
        artworkBackground = enabled
        savePreferences(GoosicPreferencesPatch(artworkBackground: enabled))
    }

    func toggleShuffle() {
        guard allowPlaybackInteraction() else { return }
        dispatchQueue(.toggleShuffle)
    }

    func cycleRepeatMode() {
        guard allowPlaybackInteraction() else { return }
        dispatchQueue(.cycleRepeat)
    }

    /// Imports preferences from a previous Goosic install.
    ///
    /// The legacy store is only read, never changed, and credentials are never carried over.
    func importLegacyPreferences() {
        guard legacyImportAvailable else {
            status = "No previous Goosic preferences were found on this machine."
            return
        }
        status = "Importing preferences from the previous Goosic…"
        send(command: "settings.importLegacy") { [weak self] response in
            guard let self else { return }
            if let settings = response.payload?.settings {
                self.apply(settings, restoringRoute: false)
            }
            self.status = response.payload?.message ?? "Imported preferences from the previous Goosic."
        } failure: { [weak self] error in
            guard let self else { return }
            self.status = "Could not import previous preferences: \(Self.describe(error).message)"
        }
    }

    /// Queues a preference change, coalescing rapid ones such as a volume drag.
    private func savePreferences(_ patch: GoosicPreferencesPatch) {
        pendingPreferenceSave = Self.merge(pendingPreferenceSave, patch)
        preferenceSaveToken &+= 1
        let token = preferenceSaveToken
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) { [weak self] in
            guard let self, self.preferenceSaveToken == token else { return }
            self.flushPreferences()
        }
    }

    private func flushPreferences() {
        guard let patch = pendingPreferenceSave else { return }
        pendingPreferenceSave = nil
        send(command: "settings.set", payload: GoosicRequestPayload(preferences: patch)) { [weak self] response in
            guard let self, let settings = response.payload?.settings else { return }
            self.legacyImported = settings.importedFromLegacy
            self.legacyImportAvailable = settings.legacyAvailable
        }
    }

    /// Coalesces independent preference changes without dropping a field from an earlier update.
    ///
    /// This stays visible to the test target because rapid UI changes are otherwise easy to
    /// regress: a volume drag followed by Shuffle or Repeat must persist both values.
    static func merge(
        _ existing: GoosicPreferencesPatch?,
        _ update: GoosicPreferencesPatch
    ) -> GoosicPreferencesPatch {
        guard var merged = existing else { return update }
        merged.theme = update.theme ?? merged.theme
        merged.volume = update.volume ?? merged.volume
        merged.muted = update.muted ?? merged.muted
        merged.autoplay = update.autoplay ?? merged.autoplay
        merged.lastRoute = update.lastRoute ?? merged.lastRoute
        merged.queueVisible = update.queueVisible ?? merged.queueVisible
        merged.shuffle = update.shuffle ?? merged.shuffle
        merged.repeatMode = update.repeatMode ?? merged.repeatMode
        merged.artworkBackground = update.artworkBackground ?? merged.artworkBackground
        merged.hideExplicit = update.hideExplicit ?? merged.hideExplicit
        merged.startPage = update.startPage ?? merged.startPage
        merged.reduceMotion = update.reduceMotion ?? merged.reduceMotion
        merged.updateChannel = update.updateChannel ?? merged.updateChannel
        return merged
    }

    // MARK: - Catalog

    func state(for key: CatalogKey) -> CatalogLoadState {
        pages[key] ?? .idle
    }

    var currentSearchKey: CatalogKey {
        .search(query: submittedQuery, filter: searchFilter.protocolName)
    }

    func loadRoute(_ route: GoosicRoute, force: Bool = false) {
        if route == .library {
            loadLibrary(section: PersonalLibrarySection(rawValue: libraryTab) ?? .playlists, force: force)
            return
        }
        if route == .home, activeAccount != nil, !sessionExpired {
            loadPersonalHome(force: force)
            return
        }
        if route == .history {
            loadPersonalRoute(.history, browseID: "FEmusic_history", force: force)
            return
        }
        guard let catalogRoute = route.catalogRoute else { return }
        loadCatalog(
            key: .route(route),
            command: "catalog.browse",
            payload: GoosicRequestPayload(query: route.title, catalogId: catalogRoute),
            force: force
        )
    }

    func loadEntity(_ entity: GoosicEntityReference, force: Bool = false) {
        // A signed-in user's own playlists and albums are invisible to the anonymous client, and
        // that is not an error it can report — upstream answers a private browse with an empty
        // page, so tapping your own playlist opened something that looked like it had no tracks.
        // When there is an account, its own view of an entity is the only correct one.
        if activeAccount != nil, let personal = Self.personalEntityBrowse(for: entity) {
            loadPersonalEntity(entity, browse: personal, force: force)
            return
        }
        loadCatalogForEntity(entity, force: force)
    }

    /// How an entity is browsed inside the account's profile, or `nil` for kinds the personal
    /// reader has nothing better to say about than the anonymous one.
    private static func personalEntityBrowse(
        for entity: GoosicEntityReference
    ) -> (browseID: String, title: String, shape: CatalogPageShape)? {
        switch entity {
        case .playlist(let id):
            return (PersonalBrowseID.playlist(id), "Playlist", .tracks)
        case .album(let id):
            return (id, "Album", .tracks)
        // An artist page is public, and the anonymous reader already renders it with the shelf
        // structure the screen expects. Routing it through the account would trade a better
        // answer for a slower one.
        case .artist, .category:
            return nil
        }
    }

    private func loadPersonalEntity(
        _ entity: GoosicEntityReference,
        browse: (browseID: String, title: String, shape: CatalogPageShape),
        force: Bool
    ) {
        let key = CatalogKey.entity(entity)
        guard let start = beginLoad(key, force: force) else { return }
        if !start.revalidating { pages[key] = .loading }
        let ticket = catalogRequests.issue(for: key)
        personalCatalogHost.loadBrowse(
            browseID: browse.browseID,
            title: browse.title,
            shape: browse.shape
        ) { [weak self] result in
            guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
            // A failure is not the only way the account can decline to answer, and it is not the
            // common one. Upstream replies to a browse it will not serve with a perfectly valid,
            // entirely empty page — so "shows nothing" is what a refusal looks like from here,
            // and treating only the error case as a fallback leaves the user staring at "came
            // back empty" on an album that the anonymous route could have loaded.
            let unusable: Bool
            switch result {
            case .failure: unusable = true
            case .success(let page): unusable = (page.tracks?.isEmpty ?? true) && (page.shelves?.isEmpty ?? true)
            }
            if unusable {
                if case .failure(let error) = result { self.noteSessionFailure(error) }
                self.catalogRequests.retire(ticket, for: key)
                self.loadCatalogForEntity(entity, force: true)
                return
            }
            self.pageSources[key] = .personal(
                browseID: browse.browseID, title: browse.title, shape: browse.shape
            )
            self.applyPersonalPage(result, key: key, ticket: ticket, revalidating: start.revalidating)
        }
    }

    /// The anonymous route for an entity, used directly when signed out and as the fallback when
    /// the account cannot answer.
    private func loadCatalogForEntity(_ entity: GoosicEntityReference, force: Bool) {
        let command: String
        let id: String
        switch entity {
        case .album(let value): (command, id) = ("catalog.album", value)
        case .artist(let value): (command, id) = ("catalog.artist", value)
        case .playlist(let value): (command, id) = ("catalog.playlist", value)
        case .category(let value): (command, id) = ("catalog.category", value)
        }
        loadCatalog(
            key: .entity(entity),
            command: command,
            payload: GoosicRequestPayload(catalogId: id),
            force: force
        )
    }

    func search(force: Bool = false) {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            submittedQuery = ""
            status = "Enter a title, artist, or album to search."
            return
        }
        submittedQuery = trimmed
        rememberSearch(trimmed)
        loadCatalog(
            key: .search(query: trimmed, filter: searchFilter.protocolName),
            command: "catalog.search",
            payload: GoosicRequestPayload(query: trimmed, filter: searchFilter.protocolName),
            force: force
        )
    }

    func selectSearchFilter(_ filter: CatalogSearchFilter) {
        guard searchFilter != filter else { return }
        searchFilter = filter
        // Each filter is a separate upstream query, so switching tabs is a new request rather
        // than a client-side narrowing of the previous one.
        if !submittedQuery.isEmpty {
            loadCatalog(
                key: .search(query: submittedQuery, filter: filter.protocolName),
                command: "catalog.search",
                payload: GoosicRequestPayload(query: submittedQuery, filter: filter.protocolName),
                force: false
            )
        }
    }

    func retry(_ key: CatalogKey) {
        load(key, force: true)
    }

    /// Asks for whatever `key` names. Every screen's loader has a different name and a different
    /// argument, and this is the one place that knows which is which.
    private func load(_ key: CatalogKey, force: Bool) {
        switch key {
        case .route(let route):
            loadRoute(route, force: force)
        case .search:
            search(force: force)
        case .album(let id):
            loadEntity(.album(id), force: force)
        case .artist(let id):
            loadEntity(.artist(id), force: force)
        case .playlist(let id):
            loadEntity(.playlist(id), force: force)
        case .category(let id):
            loadEntity(.category(id), force: force)
        case .library(let raw):
            loadLibrary(section: PersonalLibrarySection(rawValue: raw) ?? .playlists, force: force)
        }
    }

    func selectLibrarySection(_ section: PersonalLibrarySection) {
        // The library's songs are Liked Music, and they open as that page rather than as a
        // plainer copy of the same list.
        if section == .songs {
            show(.likedMusic)
            return
        }
        libraryTab = section.rawValue
        loadLibrary(section: section)
    }

    func loadLibrary(section: PersonalLibrarySection, force: Bool = false) {
        let key = section.key
        guard activeAccount != nil, !sessionExpired else {
            pages[key] = .idle
            return
        }
        guard let start = beginLoad(key, force: force) else { return }
        if !start.revalidating { pages[key] = .loading }
        let ticket = catalogRequests.issue(for: key)
        pageSources[key] = .personal(
            browseID: section.browseID, title: section.rawValue, shape: .auto
        )
        personalCatalogHost.load(section: section) { [weak self] result in
            guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
            self.applyPersonalPage(result, key: key, ticket: ticket, revalidating: start.revalidating)
        }
    }

    func loadMore(_ key: CatalogKey) {
        guard case .loaded(let existing) = state(for: key),
              let cursor = existing.nextCursor,
              !cursor.isEmpty,
              continuationState(for: key) == .idle,
              (client != nil || isPersonalPage(key)) else { return }
        continuations[key] = .loading
        // A continuation shares the page's ticket space: a reload issued while one is in flight
        // replaces the page it was going to be appended to, so the append must not happen.
        let ticket = catalogRequests.issue(for: key)
        // A cursor is only meaningful to the reader that issued it, so it goes back to whichever
        // one produced the page rather than to whichever one the key looks like it belongs to.
        if case .personal(let browseID, let title, let shape) = pageSources[key] {
            personalCatalogHost.loadBrowse(
                browseID: browseID,
                title: title,
                continuation: cursor,
                shape: shape
            ) { [weak self] result in
                guard let self else { return }
                self.finishPersonalContinuation(
                    result, key: key, cursor: cursor, ticket: ticket, subject: title.lowercased()
                )
            }
            return
        }
        send(
            command: "catalog.continue",
            payload: GoosicRequestPayload(continuation: cursor)
        ) { [weak self] response in
            guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
            guard case .loaded(let current) = self.state(for: key),
                  current.nextCursor == cursor,
                  let wire = response.payload?.catalog else {
                self.catalogRequests.retire(ticket, for: key)
                self.continuations[key] = .idle
                return
            }
            Task { [weak self] in
                let page = await Self.appendPage(current, wire)
                guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
                self.catalogRequests.retire(ticket, for: key)
                self.continuations[key] = .idle
                self.finishLoad(key, page: page)
            }
        } failure: { [weak self] error in
            guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
            self.catalogRequests.retire(ticket, for: key)
            // Failure is recorded on the row itself rather than only in the status line, because
            // the row is what decides whether to ask again.
            self.continuations[key] = .failed(Self.describe(error).message)
        }
    }

    // MARK: - Library mutations

    /// State for the "New playlist" prompt. It lives on the model rather than in the menu that
    /// opens it because a context menu is gone by the time its action runs, and an alert owned by
    /// a view that no longer exists never appears.
    @Combine.Published var isNamingNewPlaylist = false
    @Combine.Published var newPlaylistName = ""
    private var newPlaylistTrack: GoosicTrack?

    func beginNewPlaylist(for track: GoosicTrack?) {
        newPlaylistTrack = track
        newPlaylistName = ""
        isNamingNewPlaylist = true
    }

    func confirmNewPlaylist() {
        isNamingNewPlaylist = false
        let track = newPlaylistTrack
        newPlaylistTrack = nil
        createPlaylist(named: newPlaylistName, with: track)
    }

    func cancelNewPlaylist() {
        isNamingNewPlaylist = false
        newPlaylistTrack = nil
    }

    /// The rename prompt, owned here for the same reason the create prompt is: the menu that
    /// opens it is gone by the time its action runs.
    @Combine.Published var isRenamingPlaylist = false
    @Combine.Published var renamedPlaylistName = ""
    private var renamingPlaylist: PersonalPlaylistSummary?

    func beginRenaming(_ playlist: PersonalPlaylistSummary) {
        renamingPlaylist = playlist
        renamedPlaylistName = playlist.title
        isRenamingPlaylist = true
    }

    func confirmRename() {
        isRenamingPlaylist = false
        guard let playlist = renamingPlaylist else { return }
        renamingPlaylist = nil
        renamePlaylist(playlist, to: renamedPlaylistName)
    }

    func cancelRename() {
        isRenamingPlaylist = false
        renamingPlaylist = nil
    }

    /// Deletion is confirmed rather than done, because upstream has no undo.
    @Combine.Published var playlistPendingDeletion: PersonalPlaylistSummary?

    func confirmDeletion() {
        guard let playlist = playlistPendingDeletion else { return }
        playlistPendingDeletion = nil
        deletePlaylist(playlist)
    }

    /// Reads the playlists a track could be added to.
    ///
    /// Refreshed rather than cached for the life of the session: the destinations are the point
    /// of the menu, and a playlist created in another client — or by this one a moment ago —
    /// missing from the list looks exactly like the playlist not existing.
    func loadUserPlaylists(force: Bool = false) {
        guard activeAccount != nil, !sessionExpired else {
            userPlaylists = []
            userPlaylistsState = .idle
            return
        }
        if userPlaylistsState == .loading { return }
        if !force, !userPlaylists.isEmpty { return }
        userPlaylistsState = .loading
        personalCatalogHost.mutate(.listUserPlaylists) { [weak self] result in
            guard let self, !self.sessionExpired else { return }
            switch result {
            case .success(let answer):
                self.userPlaylists = answer.playlists
                self.userPlaylistsState = .idle
            case .failure(let error):
                self.noteSessionFailure(error)
                self.userPlaylistsState = .failed(error.localizedDescription)
            }
        }
    }

    func addTrackToPlaylist(_ track: GoosicTrack, playlist: PersonalPlaylistSummary) {
        apply(
            .addToPlaylist(playlistID: playlist.id, videoID: track.id),
            describing: "Added \(track.title) to \(playlist.title)",
            failing: "Could not add \(track.title) to \(playlist.title)"
        )
    }

    /// Creates a playlist and puts `track` in it, which is one upstream call rather than a
    /// create followed by an add — so there is no state where the playlist exists and the track
    /// the user was adding is not in it.
    func createPlaylist(named title: String, with track: GoosicTrack?) {
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            status = "A playlist needs a name."
            return
        }
        apply(
            .createPlaylist(
                title: trimmed, description: nil, privacy: .private,
                videoIDs: track.map { [$0.id] } ?? []
            ),
            describing: track == nil ? "Created \(trimmed)" : "Created \(trimmed)",
            failing: "Could not create \(trimmed)"
        ) { [weak self] _ in
            // The new playlist has to appear in the destinations, and the library index upstream
            // lags a create — so ask again rather than inserting a guess that a later refresh
            // would silently contradict.
            self?.loadUserPlaylists(force: true)
            self?.invalidatePersonalLibrary()
        }
    }

    /// Whether the open playlist is one this account owns and may therefore edit.
    ///
    /// Answered from the account's own list of playlists rather than guessed from the id, because
    /// a `PL…` id says nothing about who owns it: following someone else's playlist puts it in
    /// this library while leaving every edit refused. Offering Rename on it would produce a
    /// failure only after the user had typed a new name.
    func ownedPlaylist(for entity: GoosicEntityReference) -> PersonalPlaylistSummary? {
        guard case .playlist(let id) = entity, activeAccount != nil else { return nil }
        let bare = id.hasPrefix("VL") ? String(id.dropFirst(2)) : id
        return userPlaylists.first { $0.id == bare }
    }

    func renamePlaylist(_ playlist: PersonalPlaylistSummary, to title: String) {
        let trimmed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            status = "A playlist needs a name."
            return
        }
        apply(
            .renamePlaylist(playlistID: playlist.id, title: trimmed),
            describing: "Renamed to \(trimmed)",
            failing: "Could not rename \(playlist.title)"
        ) { [weak self] _ in self?.loadUserPlaylists(force: true) }
    }

    func setPlaylistDescription(_ playlist: PersonalPlaylistSummary, to description: String) {
        apply(
            .setPlaylistDescription(playlistID: playlist.id, description: description),
            describing: description.isEmpty ? "Cleared the description" : "Updated the description",
            failing: "Could not update \(playlist.title)"
        )
    }

    func setPlaylistPrivacy(_ playlist: PersonalPlaylistSummary, to privacy: PlaylistPrivacy) {
        apply(
            .setPlaylistPrivacy(playlistID: playlist.id, privacy: privacy),
            describing: "\(playlist.title) is now \(privacy.label.lowercased())",
            failing: "Could not change who can see \(playlist.title)"
        )
    }

    /// There is no undo upstream, so the caller confirms before reaching here.
    func deletePlaylist(_ playlist: PersonalPlaylistSummary) {
        apply(
            .deletePlaylist(playlistID: playlist.id),
            describing: "Deleted \(playlist.title)",
            failing: "Could not delete \(playlist.title)"
        ) { [weak self] _ in
            guard let self else { return }
            // The page the user is on no longer exists. Staying would leave them looking at a
            // playlist that has been deleted, refreshing into an error.
            if case .playlist = self.detail { self.closeDetail() }
            self.loadUserPlaylists(force: true)
        }
    }

    // MARK: - Notices

    /// Shows `text` briefly. Everything shown is also written to the diagnostics log.
    func announce(_ text: String, isError: Bool = false) {
        noticeCounter &+= 1
        let id = noticeCounter
        notice = GoosicNotice(id: id, text: text, isError: isError)
        Diagnostics.note(.shell, isError ? "notice.error" : "notice", ["text": text])
        DispatchQueue.main.asyncAfter(deadline: .now() + (isError ? 5 : 3)) { [weak self] in
            guard let self, self.notice?.id == id else { return }
            self.notice = nil
        }
    }

    /// One plain sentence for the listener; the technical detail only in debug mode.
    func announceFailure(_ sentence: String, detail: String) {
        announce(debugMode ? "\(sentence): \(detail)" : "\(sentence).", isError: true)
    }

    func dismissNotice() { notice = nil }

    // MARK: - Ratings, saving and following

    func rating(of track: GoosicTrack?) -> TrackRating {
        guard let track else { return .none }
        return ratings[track.videoID] ?? .none
    }

    /// A guest's like would be stored nowhere, so rating needs an account and a song.
    var canRateCurrentTrack: Bool { activeAccount != nil && currentTrack != nil }

    var isCurrentTrackLiked: Bool { rating(of: currentTrack) == .liked }

    /// Likes `track`, or clears the like when it is already liked.
    func toggleLike(_ track: GoosicTrack) {
        rate(track, rating(of: track) == .liked ? .none : .liked)
    }

    func toggleDislike(_ track: GoosicTrack) {
        rate(track, rating(of: track) == .disliked ? .none : .disliked)
    }

    func toggleLikeCurrentTrack() {
        guard let track = currentTrack else { return }
        toggleLike(track)
    }

    /// Rates a track. The heart follows what YouTube Music accepted, not the click, so a refused
    /// like does not stay lit.
    func rate(_ track: GoosicTrack, _ rating: TrackRating) {
        let message: String
        switch rating {
        case .liked: message = "Added \(track.title) to Liked Music"
        case .disliked: message = "You won't be recommended \(track.title) as often"
        case .none: message = "Removed \(track.title) from Liked Music"
        }
        apply(
            .rateTrack(videoID: track.videoID, rating: rating),
            describing: message,
            failing: "Could not rate \(track.title)"
        ) { [weak self] _ in
            self?.ratings[track.videoID] = rating
        }
    }

    /// Reads the first page of Liked Music at sign-in, so a song the account liked before this
    /// session already shows its heart, then reads the library's main pages in the background
    /// so even a first visit to them is instant.
    private func learnLikedMusicAndWarmLibrary() {
        let accountID = activeAccountId
        let key = CatalogKey.entity(.likedMusic)
        personalCatalogHost.loadBrowse(
            browseID: PersonalBrowseID.playlist("LM"), title: "Liked Music", shape: .tracks
        ) { [weak self] result in
            guard let self, self.activeAccountId == accountID else { return }
            if case .failure(let error) = result { self.noteSessionFailure(error) }
            if case .success(let page) = result, !self.sessionExpired {
                for item in page.tracks ?? [] {
                    if let id = item.videoId, self.ratings[id] == nil { self.ratings[id] = .liked }
                }
                self.storePage(page, for: key)
            }
            if let pending = self.pendingStartPage {
                self.pendingStartPage = nil
                if self.detail == nil { self.show(pending) }
            }
            if !self.sessionExpired {
                for section in PersonalLibrarySection.pickerSections {
                    self.loadLibrary(section: section)
                }
            }
        }
    }

    func isSubscribed(to channelID: String) -> Bool { subscriptions[channelID] ?? false }

    /// Follows or leaves an artist's channel.
    func setSubscribed(_ subscribed: Bool, to channelID: String, name: String) {
        apply(
            .followArtist(channelID: channelID, followed: subscribed),
            describing: subscribed ? "Subscribed to \(name)" : "Unsubscribed from \(name)",
            failing: "Could not change your subscription to \(name)"
        ) { [weak self] _ in
            self?.subscriptions[channelID] = subscribed
        }
    }

    func isSaved(playlist id: String) -> Bool { savedPlaylists[Self.bareListID(id)] ?? false }

    /// Saves a playlist someone else made to the library, or removes it.
    func setSaved(_ saved: Bool, playlist id: String, title: String) {
        let bare = Self.bareListID(id)
        apply(
            .savePlaylist(playlistID: bare, saved: saved),
            describing: saved ? "Saved \(title) to your library" : "Removed \(title) from your library",
            failing: "Could not change \(title) in your library"
        ) { [weak self] _ in
            self?.savedPlaylists[bare] = saved
            self?.loadUserPlaylists(force: true)
        }
    }

    static func bareListID(_ id: String) -> String {
        id.hasPrefix("VL") ? String(id.dropFirst(2)) : id
    }

    /// Takes a row out of a playlist this account owns. Liked Music is not edited that way: a
    /// song leaves it by losing its like.
    func remove(_ track: GoosicTrack, from entity: GoosicEntityReference) {
        if entity.isLikedMusic {
            rate(track, .none)
            return
        }
        guard let playlist = ownedPlaylist(for: entity) else {
            status = "Only your own playlists can be edited."
            return
        }
        guard let entryID = track.entryID else {
            status = "Open the playlist again before removing \(track.title)."
            return
        }
        apply(
            .removeFromPlaylist(playlistID: playlist.id, videoID: track.videoID, entryID: entryID),
            describing: "Removed \(track.title) from \(playlist.title)",
            failing: "Could not remove \(track.title) from \(playlist.title)"
        )
    }

    /// Moves a row of an owned playlist one place up or down.
    ///
    /// Upstream moves one entry per request, placing it before a named entry. Moving a row up
    /// puts it before the row above; moving it down puts the row below before it — the same
    /// single request either way.
    func move(_ track: GoosicTrack, in entity: GoosicEntityReference, up: Bool) {
        guard let playlist = ownedPlaylist(for: entity),
              case .loaded(let page) = state(for: .entity(entity)),
              let index = page.tracks.firstIndex(where: { $0.entryID != nil && $0.entryID == track.entryID })
        else {
            announceFailure("Could not move \(track.title)", detail: "Open the playlist again first")
            return
        }
        let neighbour = up ? index - 1 : index + 1
        guard page.tracks.indices.contains(neighbour) else { return }
        let (moved, before) = up ? (page.tracks[index], page.tracks[neighbour]) : (page.tracks[neighbour], page.tracks[index])
        guard let movedID = moved.entryID, let beforeID = before.entryID else { return }
        apply(
            .movePlaylistItem(playlistID: playlist.id, entryID: movedID, beforeEntryID: beforeID),
            describing: "Moved \(track.title) \(up ? "up" : "down")",
            failing: "Could not move \(track.title)"
        )
    }

    /// Whether the rows of `entity` can be reordered here: only a playlist this account owns.
    func canReorder(_ entity: GoosicEntityReference?) -> Bool {
        guard let entity, activeAccount != nil, !entity.isLikedMusic else { return false }
        return ownedPlaylist(for: entity) != nil
    }

    /// The description prompt, owned here for the same reason the rename prompt is.
    @Combine.Published var isEditingDescription = false
    @Combine.Published var editedDescription = ""
    private var describingPlaylist: PersonalPlaylistSummary?

    func beginEditingDescription(_ playlist: PersonalPlaylistSummary, current: String) {
        describingPlaylist = playlist
        editedDescription = current
        isEditingDescription = true
    }

    func confirmDescription() {
        isEditingDescription = false
        guard let playlist = describingPlaylist else { return }
        describingPlaylist = nil
        setPlaylistDescription(playlist, to: editedDescription.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    func cancelDescription() {
        isEditingDescription = false
        describingPlaylist = nil
    }

    /// Whether a row can be taken out of the list it is shown in.
    func canRemove(from entity: GoosicEntityReference?) -> Bool {
        guard let entity, activeAccount != nil else { return false }
        return entity.isLikedMusic || ownedPlaylist(for: entity) != nil
    }

    // MARK: - Queue editing

    /// Plays `track` straight after the current one, or now when nothing is playing.
    func playNext(_ track: GoosicTrack) {
        guard currentTrack != nil || canChangeTrack() else { return }
        dispatchQueue(.playNext(track))
    }

    /// Adds `track` to the end of the queue, or plays it when nothing is playing.
    func addToQueue(_ track: GoosicTrack) {
        guard currentTrack != nil || canChangeTrack() else { return }
        dispatchQueue(.addToQueue(track))
    }

    /// Takes a row out of the queue. The playing song stays; the engine says so.
    func removeFromQueue(at index: Int) {
        guard queueEntryIDs.indices.contains(index) else { return }
        dispatchQueue(.remove(entry: queueEntryIDs[index]))
    }

    /// Moves queued rows, keeping the playing song current wherever it lands.
    func moveQueueItems(from source: IndexSet, to destination: Int) {
        guard let order = Self.moving(queueEntryIDs, from: source, to: destination) else { return }
        dispatchQueue(.reorder(order))
    }

    var canClearUpcoming: Bool {
        queueSnapshot.canClear && currentTrack != nil
            && serviceConnected && playbackTransition == .idle && !accountOperationInProgress
    }

    var canUndoClear: Bool {
        guard let deadline = queueSnapshot.undoDeadline else { return false }
        return ProcessInfo.processInfo.systemUptime < deadline
            && serviceConnected && playbackTransition == .idle && !accountOperationInProgress
    }

    func clearUpcoming() {
        guard canClearUpcoming else { return }
        dispatchQueue(.clearUpcoming(now: ProcessInfo.processInfo.systemUptime))
        // The Undo button is drawn from the snapshot; redraw it once the window has passed.
        DispatchQueue.main.asyncAfter(deadline: .now() + 10.1) { [weak self] in
            self?.objectWillChange.send()
        }
    }

    func undoClearUpcoming() {
        guard canUndoClear else { return }
        dispatchQueue(.undoClear(now: ProcessInfo.processInfo.systemUptime))
    }

    /// `items` with the ones at `source` moved to sit before `destination`, as a list's move
    /// gesture reports it; `nil` when the indices do not describe `items`.
    nonisolated static func moving<T>(_ items: [T], from source: IndexSet, to destination: Int) -> [T]? {
        guard !source.isEmpty, source.allSatisfy(items.indices.contains),
              (0...items.count).contains(destination) else { return nil }
        let moved = source.map { items[$0] }
        var rest = items.enumerated().filter { !source.contains($0.offset) }.map(\.element)
        let insertAt = destination - source.filter { $0 < destination }.count
        rest.insert(contentsOf: moved, at: insertAt)
        return rest
    }

    /// What Up next says: where the queue came from, then how much is left.
    var upNextText: String { queueSnapshot.upNextText }

    /// Whether the music playing now was queued by the page under `key`, so that page's Play
    /// button pauses and resumes it rather than starting it over.
    func isPlayingFrom(_ key: CatalogKey) -> Bool {
        queueSource?.key == key && currentTrack != nil
    }

    // MARK: - Sleep timer

    /// Sets the sleep timer, or turns it off with `nil`. It pauses rather than quits, so the
    /// queue is where it was.
    func setSleepTimer(_ choice: SleepTimerChoice?) {
        sleepTimerToken &+= 1
        sleepTimerDeadline = nil
        sleepAtEndOfSong = false
        dispatchQueue(.setSleepAtEnd(choice == .endOfSong))
        switch choice {
        case .none:
            announce("Sleep timer off")
        case .endOfSong:
            sleepAtEndOfSong = true
            announce("Music will stop at the end of this song")
        case .minutes(let minutes):
            let deadline = Date().addingTimeInterval(TimeInterval(minutes * 60))
            sleepTimerDeadline = deadline
            let token = sleepTimerToken
            DispatchQueue.main.asyncAfter(deadline: .now() + TimeInterval(minutes * 60)) { [weak self] in
                guard let self, self.sleepTimerToken == token else { return }
                self.sleepTimerDeadline = nil
                self.pauseForSleep()
            }
            announce("Music will stop in \(minutes) minutes")
        }
    }

    var sleepTimerLabel: String {
        SharedRules.sleepTimer(
            remaining: sleepTimerDeadline.map { $0.timeIntervalSinceNow }, endOfSong: sleepAtEndOfSong
        )
    }

    var sleepTimerActive: Bool { sleepTimerDeadline != nil || sleepAtEndOfSong }

    /// `evenIfPaused` is for the end of a song, where YouTube Music's page may already have moved
    /// on by itself while Goosic still believes the finished track is paused.
    private func pauseForSleep(evenIfPaused: Bool = false) {
        guard evenIfPaused || !isPaused else { return }
        // A timer pause is intentional even when the renderer is near the natural end.
        listenerPaused = true
        if officialPlaybackHost.loadedVideoID != nil {
            officialPlaybackHost.pause()
        }
        status = "Sleep timer paused the music."
    }

    // MARK: - Recent searches

    private func rememberSearch(_ query: String) {
        recentSearches = RecentSearches.remember(recentSearches, query)
        shellDefaults.set(recentSearches, forKey: ShellDefaultsKey.recentSearches)
    }

    func clearRecentSearches() {
        recentSearches = []
        shellDefaults.removeObject(forKey: ShellDefaultsKey.recentSearches)
    }

    /// Runs one of the recent searches.
    func searchAgain(_ query: String) {
        self.query = query
        search()
    }

    /// Runs a mutation and says what happened.
    ///
    /// Nothing here is applied optimistically. Upstream answers HTTP 200 for edits it refuses —
    /// not the owner, stale cookies — so "the request was sent" is not evidence the change
    /// happened, and a screen updated on that basis would show a library the account does not
    /// have. The reader checks the envelope status and fails loudly; this waits for that. What is
    /// rolled back, therefore, is the cache: anything the account's own view would now answer
    /// differently is dropped rather than left to look current.
    private func apply(
        _ mutation: PersonalMutation,
        describing success: String,
        failing failure: String,
        then finish: ((PersonalMutationResult) -> Void)? = nil
    ) {
        guard activeAccount != nil, !sessionExpired else {
            status = "Sign in to change your library."
            return
        }
        libraryOperationInProgress = true
        personalCatalogHost.mutate(mutation) { [weak self] result in
            guard let self else { return }
            self.libraryOperationInProgress = false
            switch result {
            case .success(let answer):
                self.status = success
                self.announce(success)
                if mutation.changesLibrary { self.invalidatePersonalLibrary() }
                finish?(answer)
            case .failure(let error):
                self.status = "\(failure): \(error.localizedDescription)"
                if self.noteSessionFailure(error) { return }
                self.announceFailure(failure, detail: error.localizedDescription)
            }
        }
    }

    /// Drops what is cached about the account's own content after a change to it.
    ///
    /// Only the personally-read pages: the anonymous ones say nothing about this library and
    /// re-fetching them would spend requests to learn nothing. Cached pages are marked stale
    /// rather than cleared, so a screen keeps what it is showing and refreshes behind the user
    /// instead of blanking under them.
    private func invalidatePersonalLibrary() {
        for (key, source) in pageSources where source != .service {
            pageCachedAt.removeValue(forKey: key)
        }
        // The page in front of the user, which on a detail page is the entity rather than the
        // route behind it — adding a track to the playlist being viewed has to refresh that
        // playlist. Not forced: the timestamp above is already gone, so this revalidates behind
        // the user rather than blanking the page they are reading.
        let visible = currentPageKey
        if case .personal = pageSources[visible] { load(visible, force: false) }
    }

    /// The page the user is looking at, which is the one worth refreshing first.
    private var currentPageKey: CatalogKey {
        if let detail { return .entity(detail) }
        if route == .library {
            return (PersonalLibrarySection(rawValue: libraryTab) ?? .playlists).key
        }
        return .route(route)
    }

    /// Clears a refusal so `loadMore` will try again. Only a person calls this: leaving the
    /// failure in place is what stops the row from retrying on its own every time it scrolls back
    /// into view.
    func retryContinuation(_ key: CatalogKey) {
        guard case .failed = continuationState(for: key) else { return }
        continuations[key] = .idle
        loadMore(key)
    }

    /// A page the account's own reader produced can be continued without the service, which is
    /// why this asks about the page rather than about the key.
    private func isPersonalPage(_ key: CatalogKey) -> Bool {
        if case .personal = pageSources[key] { return true }
        return false
    }

    private func finishPersonalContinuation(
        _ result: Result<GoosicCatalogPage, Error>,
        key: CatalogKey,
        cursor: String,
        ticket: UInt64,
        subject: String
    ) {
        guard catalogRequests.accepts(ticket, for: key) else { return }
        switch result {
        case .success(let wire):
            guard case .loaded(let current) = state(for: key), current.nextCursor == cursor else {
                catalogRequests.retire(ticket, for: key)
                continuations[key] = .idle
                return
            }
            Task { [weak self] in
                let page = await Self.appendPage(current, wire)
                guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
                self.catalogRequests.retire(ticket, for: key)
                self.continuations[key] = .idle
                self.finishLoad(key, page: page)
            }
        case .failure(let error):
            catalogRequests.retire(ticket, for: key)
            continuations[key] = .failed("Could not load more \(subject) content: \(error.localizedDescription)")
        }
    }

    /// Records that the account's session has ended, when `error` says so.
    @discardableResult
    private func noteSessionFailure(_ error: Error) -> Bool {
        guard PersonalSessionExpired.matches(error), activeAccount != nil else { return false }
        if !sessionExpired {
            let expiredScope = pageScope
            sessionExpired = true
            // Drop catalog presentation and pending replies, while playback keeps its Rust lease.
            // Saved account pages must not masquerade as a current authenticated response.
            pageStore.removeScope(expiredScope)
            _ = catalogRequests.invalidateAll()
            pages.removeAll()
            pageCachedAt.removeAll()
            continuations.removeAll()
            staleRefreshFailed.removeAll()
            userPlaylists = []
            ratings.removeAll()
            status = "Your YouTube Music session ended. Sign in again in Settings."
            Diagnostics.note(.shell, "session-expired")
            loadRoute(.home, force: true)
        }
        return true
    }

    /// Signs the active account in again, into its own profile, after its session ended. The
    /// account keeps its id, its profile and its place; only its sign-in is renewed.
    func signInAgain() {
        guard let account = activeAccount,
              let accountID = UUID(uuidString: account.id),
              let profileID = UUID(uuidString: account.webkitProfileId) else { return }
        guard canChangeAccount, beginAccountOperation() else { return }
        prepareForAccountTransition(success: { [weak self] in
            guard let self else { return }
            let host = AccountLoginHost()
            self.accountLoginHost = host
            host.onCompleted = { [weak self] result, _ in
                guard let self else { return }
                self.accountLoginHost = nil
                let upsert = GoosicAccountUpsert(
                    id: account.id,
                    webkitProfileId: account.webkitProfileId,
                    displayName: result.summary.displayName,
                    email: result.summary.email,
                    channel: result.summary.channel,
                    avatarUrl: result.summary.avatarUrl
                )
                self.send(command: "accounts.upsert", payload: GoosicRequestPayload(account: upsert)) { [weak self] response in
                    guard let self else { return }
                    if let snapshot = response.payload?.accounts { self.applyAccounts(snapshot) }
                    self.finishSignInAgain(profileID)
                    self.announce("Signed in again as \(result.summary.displayName)")
                } failure: { [weak self] _ in
                    // The cookies are renewed whether or not the name was saved.
                    self?.finishSignInAgain(profileID)
                }
            }
            host.onCancelled = { [weak self] in
                guard let self else { return }
                self.accountLoginHost = nil
                self.officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: profileID))
                self.finishAccountOperation()
            }
            host.start(reusing: accountID, profileId: profileID)
        }, failure: { [weak self] message in
            self?.finishAccountOperation()
            self?.announceFailure("Could not start signing in again", detail: message)
        })
    }

    private func finishSignInAgain(_ profileID: UUID) {
        sessionExpired = false
        officialPlaybackHost.bind(profile: OfficialPlaybackProfile(identifier: profileID))
        personalCatalogHost.reload()
        clearAccountScopedUI()
        finishAccountOperation()
        route = .home
        loadRoute(.home, force: true)
        loadUserPlaylists(force: true)
        learnLikedMusicAndWarmLibrary()
    }

    /// A page only the account's own profile can read, such as History.
    private func loadPersonalRoute(_ route: GoosicRoute, browseID: String, force: Bool) {
        let key = CatalogKey.route(route)
        guard activeAccount != nil, !sessionExpired else {
            pages[key] = .failed(code: "signedOut", message: "Sign in to see your \(route.title.lowercased()).")
            return
        }
        guard let start = beginLoad(key, force: force) else { return }
        if !start.revalidating { pages[key] = .loading }
        let ticket = catalogRequests.issue(for: key)
        pageSources[key] = .personal(browseID: browseID, title: route.title, shape: .auto)
        personalCatalogHost.loadBrowse(browseID: browseID, title: route.title, shape: .auto) { [weak self] result in
            guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
            self.applyPersonalPage(result, key: key, ticket: ticket, revalidating: start.revalidating)
        }
    }

    private func loadPersonalHome(force: Bool) {
        let key = CatalogKey.route(.home)
        guard let start = beginLoad(key, force: force) else { return }
        if !start.revalidating { pages[key] = .loading }
        let ticket = catalogRequests.issue(for: key)
        pageSources[key] = .personal(browseID: "FEmusic_home", title: "Home", shape: .shelves)
        personalCatalogHost.loadBrowse(
            browseID: "FEmusic_home", title: "Home", shape: .shelves
        ) { [weak self] result in
            guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
            self.applyPersonalPage(result, key: key, ticket: ticket, revalidating: start.revalidating)
        }
    }

    /// Whether a usable page is already on screen for the duration of a request.
    private struct LoadStart {
        let revalidating: Bool
    }

    /// Whether to request `key`, and whether the screen should wait for the answer.
    ///
    /// Returns `nil` when the cache is current and nothing needs to happen.
    private func beginLoad(_ key: CatalogKey, force: Bool) -> LoadStart? {
        // A page never shown this session opens from its last copy, at once, and the answer
        // replaces it behind the listener. Measured, a fresh read took from a fifth of a second
        // to several; the copy takes none.
        if case .idle = state(for: key), let stored = storedPage(for: key) {
            pages[key] = .loaded(stored)
            return LoadStart(revalidating: true)
        }
        if force { return LoadStart(revalidating: false) }
        switch state(for: key) {
        case .loading:
            return nil
        case .idle, .failed:
            return LoadStart(revalidating: false)
        case .loaded:
            switch CatalogFreshness.verdict(for: key, cachedAt: pageCachedAt[key]) {
            case .serve: return nil
            // Deliberately not `.loading`: the cached page stays on screen and is replaced only
            // if an answer arrives. Putting a spinner over content that is already good enough to
            // show is what makes returning to a screen feel slower than opening a new one.
            case .serveAndRevalidate, .load: return LoadStart(revalidating: true)
            }
        }
    }

    private func finishLoad(_ key: CatalogKey, page: CatalogPageView) {
        pageCachedAt[key] = Date()
        staleRefreshFailed.remove(key)
        if key == .entity(.likedMusic) {
            for track in page.tracks where ratings[track.videoID] == nil { ratings[track.videoID] = .liked }
        }
        // Replaced only if the answer differs, so a refresh that learned nothing does not
        // rebuild a page the listener is reading.
        if case .loaded(let current) = state(for: key), current == page { return }
        pages[key] = .loaded(page)
    }

    /// The scope a page's copy is kept under: the account that read it, or the guest.
    private var pageScope: String { sessionExpired ? "guest" : activeAccountId ?? "guest" }

    private func storedPage(for key: CatalogKey) -> CatalogPageView? {
        pageStore.load(key, scope: pageScope)
    }

    private func storePage(_ wire: GoosicCatalogPage, for key: CatalogKey) {
        pageStore.save(wire, for: key, scope: pageScope)
    }

    private func failLoad(_ key: CatalogKey, revalidating: Bool, code: String, message: String) {
        if revalidating, case .loaded = state(for: key) {
            // There is still a page worth looking at. Replacing it with an error would throw away
            // content the user can use because the *refresh* failed, which is a worse answer than
            // saying the content might be behind.
            staleRefreshFailed.insert(key)
            status = message
            return
        }
        pages[key] = .failed(code: code, message: message)
    }

    private func applyPersonalPage(
        _ result: Result<GoosicCatalogPage, Error>,
        key: CatalogKey,
        ticket: UInt64,
        revalidating: Bool
    ) {
        switch result {
        case .success(let wire):
            storePage(wire, for: key)
            Task { [weak self] in
                let page = await Self.buildPage(wire)
                // Re-checked after the hop: conversion runs off the main actor, and an account
                // can change or a reload can be issued while a page is still being built.
                guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
                self.catalogRequests.retire(ticket, for: key)
                self.finishLoad(key, page: page)
            }
        case .failure(let error):
            catalogRequests.retire(ticket, for: key)
            if noteSessionFailure(error) { return }
            failLoad(
                key, revalidating: revalidating,
                code: "personalCatalog", message: error.localizedDescription
            )
        }
    }

    private func loadCatalog(
        key: CatalogKey,
        command: String,
        payload: GoosicRequestPayload,
        force: Bool
    ) {
        guard let start = beginLoad(key, force: force) else { return }
        guard client != nil else {
            failLoad(
                key, revalidating: start.revalidating, code: "offline",
                message: "Connect to the Rust service to load the catalog."
            )
            return
        }
        if !start.revalidating { pages[key] = .loading }
        pageSources[key] = .service
        let ticket = catalogRequests.issue(for: key)
        send(command: command, payload: payload) { [weak self] response in
            guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
            guard let wirePage = response.payload?.catalog else {
                self.catalogRequests.retire(ticket, for: key)
                self.failLoad(
                    key, revalidating: start.revalidating, code: "invalidResponse",
                    message: "The service answered without a catalog page."
                )
                return
            }
            self.storePage(wirePage, for: key)
            Task { [weak self] in
                let page = await Self.buildPage(wirePage)
                // Checked again after the hop: conversion is off the main actor, so an account
                // switch or a reload can happen while a page is still being built.
                guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
                self.catalogRequests.retire(ticket, for: key)
                self.finishLoad(key, page: page)
            }
        } failure: { [weak self] error in
            guard let self, self.catalogRequests.accepts(ticket, for: key) else { return }
            self.catalogRequests.retire(ticket, for: key)
            let described = Self.describe(error)
            self.failLoad(
                key, revalidating: start.revalidating,
                code: described.code, message: described.message
            )
        }
    }

    /// Builds a page off the main actor.
    ///
    /// A Home or Library response can carry hundreds of rows, and converting, deduplicating, and
    /// constructing them where the UI runs made the app beach-ball at exactly the moment the
    /// loading label disappeared — the frame the user is most likely to be looking at. Every path
    /// that turns a wire page into a rendered one goes through here, because the expensive part is
    /// the conversion and it does not become cheap for being reached from the personal host.
    private static func buildPage(_ wire: GoosicCatalogPage) async -> CatalogPageView {
        await Task.detached(priority: .userInitiated) { CatalogPageView(wire: wire) }.value
    }

    /// Appending is the more expensive half: it deduplicates shelf identifiers across the pages
    /// already shown, so it grows with everything scrolled past rather than with the new page.
    private static func appendPage(
        _ current: CatalogPageView,
        _ wire: GoosicCatalogPage
    ) async -> CatalogPageView {
        await Task.detached(priority: .userInitiated) {
            current.appending(CatalogPageView(wire: wire))
        }.value
    }

    /// Splits a remote protocol rejection from a transport failure so the UI can say which.
    private static func describe(_ error: Error) -> (code: String, message: String) {
        if let clientError = error as? ServiceClientError, case .remote(let remote) = clientError {
            return (remote.code, remote.message)
        }
        return ("transport", error.localizedDescription)
    }

    /// What the now-playing bar shows under the title, including when there is nothing to say.
    var nowPlayingSubtitle: String {
        guard let track = currentTrack else { return "Choose a track to begin" }
        let text = track.secondaryText
        return text.isEmpty ? track.duration : text
    }

    /// A value-type view of model state consumed by the system media adapter and its tests.
    var mediaSnapshot: SystemMediaPlaybackSnapshot {
        SystemMediaPlaybackSnapshot(
            track: currentTrack,
            currentTime: currentTime,
            duration: duration,
            isPaused: isPaused,
            owner: playbackState.owner,
            isAdvertisement: isAdvertisement,
            hasQueue: !queue.tracks.isEmpty,
            transition: playbackTransition,
            volume: volume,
            isMuted: isMuted,
            isReady: hasConfirmedPlaybackSample
        )
    }

    private func updateSystemMediaControls() {
        systemMediaControls?.update(snapshot: mediaSnapshot)
    }

    /// Where the scrubber should sit: the pending seek while it is still settling, otherwise
    /// the position the player last confirmed.
    var displayedPosition: Double {
        guard let pending = pendingSeek else { return currentTime }
        let settled = LyricsTiming.seekSettled(
            confirmed: currentTime, target: pending.position,
            origin: pending.origin, elapsed: Date().timeIntervalSince(pending.requestedAt))
        return settled ? currentTime : pending.position
    }

    /// Where the lyrics follow from: the pending seek while it is still settling, otherwise
    /// the last confirmed position, unthrottled.
    var lyricsPosition: Double {
        guard let pending = pendingSeek else { return lyricsClock.position }
        let settled = LyricsTiming.seekSettled(
            confirmed: lyricsClock.position, target: pending.position,
            origin: pending.origin, elapsed: Date().timeIntervalSince(pending.requestedAt))
        return settled ? lyricsClock.position : pending.position
    }

    /// The scrubber's upper bound. Zero-length media would make an empty range, so it is only
    /// ever seekable once the player has reported a real duration.
    var isSeekable: Bool {
        duration > 0 && playbackState.owner != .none && !isAdvertisement
    }

    var elapsedText: String { Self.timeText(displayedPosition) }
    var durationText: String { duration > 0 ? Self.timeText(duration) : "--:--" }

    static func timeText(_ seconds: Double) -> String { PlaybackRules.timeText(seconds) }

    // MARK: - Playback

    @discardableResult
    private func allowPlaybackInteraction() -> Bool {
        guard AccountOperationGate.canInteract(isInProgress: accountOperationInProgress) else {
            status = "Playback is temporarily unavailable while the account changes."
            return false
        }
        return true
    }

    func seek(to position: Double) {
        guard allowPlaybackInteraction() else { return }
        guard isSeekable else {
            if isAdvertisement {
                status = "Seeking is unavailable during advertisements."
            }
            return
        }
        let clamped = min(max(position, 0), duration)
        let origin = lyricsClock.position
        pendingSeek = (clamped, origin, Date())
        // Jump the lyrics immediately to the clicked line and hold calmly until the page lands
        // the seek, rather than sweeping ahead while the renderer buffers and snapping back.
        lyricsClock.confirm(position: clamped, frozen: true, isSeek: true)
        officialPlaybackHost.seek(to: clamped)
    }

    func setVolume(_ newVolume: Double) {
        guard allowPlaybackInteraction() else { return }
        guard newVolume.isFinite else { return }
        let clamped = min(max(newVolume, 0), 1)
        volume = clamped
        requestedVolume = clamped
        isMuted = false
        volumeAppliedForLoad = true
        officialPlaybackHost.setVolume(clamped)
        officialPlaybackHost.setMuted(false)
        savePreferences(GoosicPreferencesPatch(volume: clamped, muted: false))
    }

    func toggleMuted() {
        guard allowPlaybackInteraction() else { return }
        isMuted.toggle()
        volumeAppliedForLoad = true
        officialPlaybackHost.setMuted(isMuted)
        savePreferences(GoosicPreferencesPatch(muted: isMuted))
    }

    // MARK: - Queue

    /// Whether the listener may choose another track now, saying why not when they may not.
    private func canChangeTrack() -> Bool {
        guard allowPlaybackInteraction() else { return false }
        guard playbackTransition == .idle else {
            status = "Playback command pending; wait for Rust to finish before choosing another action."
            return false
        }
        guard !isAdvertisement else {
            status = "Track changes are unavailable while the official player is showing an advertisement."
            return false
        }
        guard client != nil else {
            status = "Connect to the Rust service before playing."
            return false
        }
        return true
    }

    /// Plays `track` from `tracks`, chosen on `surface`. Where it was chosen decides whether the
    /// list plays in order or a station starts from the song; that decision is the engine's.
    func launch(
        _ track: GoosicTrack,
        in tracks: [GoosicTrack],
        from surface: LaunchSurface,
        source: QueueSource? = nil
    ) {
        guard canChangeTrack() else { return }
        pauseAfterRadio = false
        let list = tracks.isEmpty ? [track] : tracks
        let start = list.firstIndex(of: track) ?? list.firstIndex { $0.videoID == track.videoID }
        launchList(list, start: start ?? 0, kind: SharedRules.launchKind(for: surface), source: source)
    }

    /// Plays a whole list from the top, or shuffled from anywhere.
    func launch(_ tracks: [GoosicTrack], shuffled: Bool, source: QueueSource?) {
        guard canChangeTrack(), !tracks.isEmpty else { return }
        pauseAfterRadio = false
        // No start: the engine begins at the top, past any song the player refused this session,
        // as a page's Play does on Windows. Naming 0 would choose the first song even if refused.
        launchList(tracks, start: nil, kind: .ordered, source: source, shuffle: shuffled)
    }

    private func launchList(
        _ tracks: [GoosicTrack], start: Int?, kind: LaunchKind, source: QueueSource?,
        shuffle: Bool? = nil
    ) {
        let keyID = source?.key.map { "\($0)" }
        if let keyID, let key = source?.key { queueSourceKeys[keyID] = key }
        dispatchQueue(.launch(tracks: tracks, start: start, kind: kind,
                              sourceTitle: source?.title, sourceKey: keyID, shuffle: shuffle))
    }

    /// Starts the seed song, then appends its recommendations.
    func startRadio(from track: GoosicTrack) {
        guard canChangeTrack() else { return }
        pauseAfterRadio = false
        dispatchQueue(.startRadio(track))
    }

    /// Plays the queue entry at `index`, which is already in the queue.
    func play(queueIndex index: Int) {
        guard canChangeTrack(), queueEntryIDs.indices.contains(index) else { return }
        pauseAfterRadio = false
        dispatchQueue(.jump(entry: queueEntryIDs[index]))
    }

    /// Sends one command to the shared queue and carries out what it answers.
    private func dispatchQueue(_ command: QueueCommand) {
        let outcome = sharedQueue.handle(command)
        let replacing: Bool
        switch command {
        case .launch, .startRadio, .restore: replacing = true
        default: replacing = false
        }
        applyQueue(outcome, carrying: command.carriedTracks, replacing: replacing)
        for effect in outcome.effects { perform(effect) }
    }

    /// Redraws the queue from the engine's snapshot, keeping the full track behind each entry.
    private func applyQueue(_ outcome: QueueOutcome, carrying tracks: [GoosicTrack],
                            replacing: Bool = false) {
        // A queue that replaced the last one, or grew from nothing, belongs to whoever is active.
        if !outcome.added.isEmpty, replacing || queueEntryIDs.isEmpty {
            queueOwner = activeAccountId
        }
        defer { saveQueueSoon() }
        for added in outcome.added where tracks.indices.contains(added.input) {
            queueTracks[added.entry] = tracks[added.input]
        }
        let snapshot = outcome.snapshot
        let ids = snapshot.entries.filter { queueTracks[$0] != nil }
        // Entries a Clear removed can come back with Undo, so they are kept until it expires.
        if snapshot.undoDeadline == nil {
            let live = Set(ids)
            queueTracks = queueTracks.filter { live.contains($0.key) }
        }
        let rebuilt = GoosicQueue(
            tracks: ids.compactMap { queueTracks[$0] },
            currentIndex: snapshot.current ?? 0
        )
        if queueEntryIDs != ids { queueEntryIDs = ids }
        if queue != rebuilt { queue = rebuilt }
        if queueSnapshot != snapshot { queueSnapshot = snapshot }
        if shuffle != snapshot.shuffle { shuffle = snapshot.shuffle }
        if repeatMode != snapshot.repeatMode { repeatMode = snapshot.repeatMode }
        if autoplay != snapshot.autoplay { autoplay = snapshot.autoplay }
        // "End of this song" lives in the engine, which forgets it on a reset such as an account
        // switch; the menu follows it rather than keeping its own copy.
        if sleepAtEndOfSong != snapshot.sleepAtEnd { sleepAtEndOfSong = snapshot.sleepAtEnd }
        let source = snapshot.sourceTitle.map {
            QueueSource(title: $0, key: snapshot.sourceKey.flatMap { queueSourceKeys[$0] })
        }
        if queueSource != source { queueSource = source }
        if let keyID = snapshot.sourceKey, let key = queueSourceKeys[keyID] {
            queueSourceKeys = [keyID: key]
        } else {
            queueSourceKeys = [:]
        }
    }

    private func perform(_ effect: QueueEffect) {
        switch effect {
        case .play(let entry):
            guard let track = queueTracks[entry] else { return }
            load(track)
        case .seekToStart:
            seek(to: 0)
        case .fetchRadio(let request, let seed, let continuation, let account):
            fetchRadio(request: request, seedVideoID: seed, continuation: continuation, accountID: account)
        case .stopForSleep:
            sleepAtEndOfSong = false
            sleepTimerToken &+= 1
            pauseForSleep(evenIfPaused: true)
        case .savePreferences(let shuffle, let repeatMode):
            savePreferences(GoosicPreferencesPatch(shuffle: shuffle, repeatMode: repeatMode.rawValue))
        case .notice(let text):
            status = text
            if Self.isQueueEditNotice(text) { announce(text) }
        case .unknown:
            break
        }
    }

    /// Edits the listener made by hand are confirmed where they are looking; the rest is status.
    private static func isQueueEditNotice(_ text: String) -> Bool {
        text.hasSuffix("plays next.") || text.hasSuffix("was added to the queue.")
            || text == "Cleared Up Next" || text == "Restored Up Next"
            || text == "The track that is playing stays in the queue."
    }

    /// Asks Rust for the lease if needed, then loads `track` in the official player.
    private func load(_ track: GoosicTrack) {
        guard client != nil else {
            status = "Connect to the Rust service before playing."
            return
        }
        if playbackState.owner == .officialWebView {
            currentTrack = track
            beginTrack()
            let startPaused = takePauseNextLoad()
            officialPlaybackHost.load(
                videoID: track.videoID, generation: playbackState.generation,
                volume: volume, muted: isMuted, startPaused: startPaused
            )
            return
        }

        let operationToken = beginPlaybackTransition(.claiming)
        status = "Requesting officialWebView playback claim…"
        send(command: "playback.claim", payload: GoosicRequestPayload(owner: .officialWebView, generation: playbackState.generation)) { [weak self] response in
            guard let self else { return }
            guard self.isCurrentPlaybackTransition(operationToken, kind: .claiming) else { return }
            self.apply(response)
            guard self.playbackState.owner == .officialWebView else {
                self.finishPlaybackTransition(operationToken)
                self.status = "Rust did not grant the officialWebView playback claim."
                return
            }
            self.currentTrack = track
            self.beginTrack()
            self.finishPlaybackTransition(operationToken)
            let startPaused = self.takePauseNextLoad()
            self.officialPlaybackHost.load(
                videoID: track.videoID, generation: self.playbackState.generation,
                volume: self.volume, muted: self.isMuted, startPaused: startPaused
            )
        } failure: { [weak self] _ in
            guard let self else { return }
            self.finishPlaybackTransition(operationToken)
        }
    }

    /// Takes a pause carried from a refused swap for the load about to start, and restores the
    /// listener's intent that starting a track clears.
    private func takePauseNextLoad() -> Bool {
        guard pauseNextLoad else { return false }
        pauseNextLoad = false
        listenerPaused = true
        return true
    }

    func togglePause() {
        guard allowPlaybackInteraction() else { return }
        guard playbackTransition == .idle else {
            status = "Playback command pending; pause is temporarily unavailable."
            return
        }
        pauseAfterRadio = false
        if officialPlaybackHost.loadedVideoID != nil {
            if isPaused {
                playOfficialVideo()
            } else {
                pauseOfficialVideo()
            }
            return
        }
        guard !queueEntryIDs.isEmpty else {
            status = "Choose a track to begin."
            return
        }
        play(queueIndex: queueEntryIDs.indices.contains(queue.currentIndex) ? queue.currentIndex : 0)
    }

    func previous() {
        guard allowPlaybackInteraction() else { return }
        guard playbackTransition == .idle else {
            status = "Playback command pending; previous is temporarily unavailable."
            return
        }
        guard currentTrack != nil, queue.current == currentTrack else { return }
        guard !isAdvertisement else {
            status = "Track changes are unavailable while the official player is showing an advertisement."
            return
        }
        pauseAfterRadio = false
        dispatchQueue(.previous(position: isSeekable ? displayedPosition : 0))
    }

    func next() {
        guard allowPlaybackInteraction() else { return }
        guard playbackTransition == .idle else {
            status = "Playback command pending; next is temporarily unavailable."
            return
        }
        guard currentTrack != nil, queue.current == currentTrack else { return }
        guard !isAdvertisement else {
            status = "Track changes are unavailable while the official player is showing an advertisement."
            return
        }
        pauseAfterRadio = false
        dispatchQueue(.next)
    }

    func toggleQueue() {
        guard allowPlaybackInteraction() else { return }
        queueVisible.toggle()
        if queueVisible { lyricsVisible = false }
        savePreferences(GoosicPreferencesPatch(queueVisible: queueVisible))
    }

    func releasePlayback() {
        guard allowPlaybackInteraction() else { return }
        guard playbackTransition == .idle else {
            status = "Playback command pending; release is temporarily unavailable."
            return
        }
        guard playbackState.owner != .none else {
            status = "Rust playback is already released."
            return
        }
        // Do not advertise stale media while the renderer is being quiesced and the lease
        // response is still in flight.
        hasConfirmedPlaybackSample = false
        updateSystemMediaControls()
        let operationToken = beginPlaybackTransition(.releasing)
        status = "Releasing playback…"
        officialPlaybackHost.quiesce { [weak self] in
            guard let self else { return }
            guard self.isCurrentPlaybackTransition(operationToken, kind: .releasing) else { return }
            self.officialPlaybackHost.invalidateExpectations()
            self.send(command: "playback.release", payload: GoosicRequestPayload(owner: self.playbackState.owner, generation: self.playbackState.generation)) { [weak self] response in
                guard let self else { return }
                guard self.isCurrentPlaybackTransition(operationToken, kind: .releasing) else { return }
                self.apply(response)
                self.currentTrack = nil
                self.beginTrack()
                self.hostStatus = "No official video loaded."
                self.finishPlaybackTransition(operationToken)
                self.status = "Playback released by Rust authority."
            } failure: { [weak self] _ in
                guard let self else { return }
                self.finishPlaybackTransition(operationToken)
            }
        }
    }

    func loadOfficialVideo() {
        guard allowPlaybackInteraction() else { return }
        guard playbackTransition == .idle else {
            status = "Playback command pending; wait for Rust to finish before loading another video."
            return
        }
        guard !isAdvertisement else {
            status = "Track changes are unavailable while the official player is showing an advertisement."
            return
        }
        let videoID = playbackLabVideoID.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !videoID.isEmpty else {
            status = "Enter a real YouTube Music video ID before loading the official player."
            return
        }
        if playbackState.owner == .officialWebView {
            currentTrack = nil
            beginTrack()
            officialPlaybackHost.load(videoID: videoID, generation: playbackState.generation, volume: volume, muted: isMuted)
            return
        }
        guard client != nil else {
            status = "Connect to the Rust service before loading the official player."
            return
        }
        let operationToken = beginPlaybackTransition(.claiming)
        status = "Requesting officialWebView playback claim for Playback Lab…"
        send(command: "playback.claim", payload: GoosicRequestPayload(owner: .officialWebView, generation: playbackState.generation)) { [weak self] response in
            guard let self else { return }
            guard self.isCurrentPlaybackTransition(operationToken, kind: .claiming) else { return }
            self.apply(response)
            guard self.playbackState.owner == .officialWebView else {
                self.finishPlaybackTransition(operationToken)
                self.status = "Rust did not grant the officialWebView playback claim."
                return
            }
            self.officialPlaybackHost.load(videoID: videoID, generation: self.playbackState.generation, volume: self.volume, muted: self.isMuted)
            self.finishPlaybackTransition(operationToken)
        } failure: { [weak self] _ in
            guard let self else { return }
            self.finishPlaybackTransition(operationToken)
        }
    }

    func playOfficialVideo() {
        guard allowPlaybackInteraction() else { return }
        guard playbackState.owner == .officialWebView else {
            status = "Claim officialWebView through Rust before controlling the official player."
            return
        }
        guard officialPlaybackHost.loadedVideoID != nil else {
            status = "Choose a track, or load a video ID in Settings, before pressing play."
            return
        }
        listenerPaused = false
        sleepHold.release()
        officialPlaybackHost.play()
        status = "Play requested; waiting for a validated official-player event."
    }

    func pauseOfficialVideo() {
        guard allowPlaybackInteraction() else { return }
        guard playbackState.owner == .officialWebView else {
            status = "Claim officialWebView through Rust before controlling the official player."
            return
        }
        guard officialPlaybackHost.loadedVideoID != nil else {
            status = "Choose a track, or load a video ID in Settings, before pressing pause."
            return
        }
        // The renderer can still deliver an older playing sample before confirming this pause.
        // Only an explicit resume or a new track clears this intent.
        listenerPaused = true
        officialPlaybackHost.pause()
        status = "Pause requested; waiting for a validated official-player event."
    }

    /// Pauses before the computer sleeps, so the renderer has nothing to resume on wake.
    /// Unlike a media key it does not wait for the command to be available: a track still
    /// loading is paused too, because its queued play would otherwise start after waking.
    /// Returns whether a pause was requested.
    @discardableResult
    func pauseForSystemSleep() -> Bool {
        // A song the listener had already paused is held too, so nothing starts it on wake.
        sleepHold.sleeping(hasTrack: officialPlaybackHost.loadedVideoID != nil)
        guard playbackState.owner == .officialWebView,
              officialPlaybackHost.loadedVideoID != nil,
              !listenerPaused else { return false }
        pauseOfficialVideo()
        return listenerPaused
    }

    /// The Mac woke with someone at it. Until the hold ends, a song the renderer starts on its
    /// own is paused again, and a Play from outside Goosic waits out the grace after waking.
    func systemDidWake() {
        sleepHold.woke()
    }

    /// Whether a Play from Now Playing, a media key or headphones may start the song. Turned
    /// down for a few seconds after waking from a sleep that paused it, because headphones that
    /// reconnect on wake send Play by themselves.
    func allowsSystemPlay() -> Bool {
        guard sleepHold.allowsSystemPlay() else {
            Diagnostics.note(.officialPlayback, "sleep-hold-refused-play")
            return false
        }
        return true
    }

    func stopOfficialVideo() {
        guard allowPlaybackInteraction() else { return }
        guard playbackState.owner == .officialWebView else {
            status = "Claim officialWebView through Rust before stopping it."
            return
        }
        listenerPaused = true
        officialPlaybackHost.quiesce { [weak self] in
            guard let self else { return }
            self.isPaused = true
            self.status = "Official media quiesced. Rust still owns the playback lease until Release."
        }
    }

    // MARK: - Transport

    private func send(command: String, payload: GoosicRequestPayload = .init(), completion: ((GoosicResponse) -> Void)? = nil, failure: ((Error) -> Void)? = nil) {
        guard let client else {
            status = "Connect to the Rust service to send \(command)."
            failure?(ServiceClientError.unavailable("goosic-service is not connected."))
            return
        }
        client.send(command: command, payload: payload) { [weak self, weak client] result in
            guard let self else { return }
            switch result {
            case .success(let response):
                if let completion {
                    completion(response)
                } else {
                    self.apply(response)
                }
            case .failure(let error):
                // A rejection or a timeout fails this request only; the transport is healthy, so
                // a rejected search or one slow catalog read must not drop the connection.
                // A failure from a client that has already been replaced is about a process that
                // is gone, and must not tear down the one that replaced it.
                if ServiceClientError.invalidatesConnection(error), let client, client === self.client {
                    self.serviceLost(error)
                }
                failure?(error)
            }
        }
    }

    /// The service is gone, and with it the lease that allowed a renderer to make sound.
    ///
    /// Leaving the renderer playing here would be audio no Rust authority has granted: samples
    /// would have nowhere to go, and a reconnected service starts with no lease at all. So the
    /// renderer is stopped and the shell's copy of the lease cleared. The track stays selected,
    /// so Play claims a fresh lease from the next service.
    private func serviceLost(_ error: Error) {
        client?.close()
        client = nil
        serviceConnected = false
        // Every in-flight transition belonged to the old service; none of its answers will come.
        playbackTransitionToken &+= 1
        playbackTransition = .idle
        // Invalidated first, so a sample the page sends while pausing is not forwarded.
        officialPlaybackHost.invalidateExpectations()
        officialPlaybackHost.quiesce {}
        playbackState = GoosicPlaybackState(
            accountId: playbackState.accountId, owner: .none,
            generation: playbackState.generation, sampleSequence: 0
        )
        isPaused = true
        isBuffering = false
        pendingSeek = nil
        lyricsClock.freeze()
        // The bridge that would report the advertisement's end is gone, and Play refuses while
        // this flag is set, so leaving it would block playback until the app restarted.
        isAdvertisement = false
        endGuard.begin()
        hasConfirmedPlaybackSample = false
        updateSystemMediaControls()
        status = "\(error.localizedDescription) Playback stopped; reconnect to continue."
    }

    private func beginPlaybackTransition(_ transition: PlaybackTransition) -> UInt64 {
        playbackTransitionToken &+= 1
        playbackTransition = transition
        lyricsClock.freeze()
        updateSystemMediaControls()
        return playbackTransitionToken
    }

    private func isCurrentPlaybackTransition(_ token: UInt64, kind: PlaybackTransition) -> Bool {
        playbackTransitionToken == token && playbackTransition == kind
    }

    private func finishPlaybackTransition(_ token: UInt64) {
        guard playbackTransitionToken == token else { return }
        playbackTransition = .idle
        if !lyricsFrozen {
            lyricsClock.confirm(position: lyricsClock.position, frozen: false)
        }
        updateSystemMediaControls()
    }

    /// Clears everything the previous track confirmed, so no stale position or end marker is
    /// carried into the next one.
    private func beginTrack() {
        // A new track invalidates the loaded lyrics and any in-flight lookup/retry for the old one.
        lyricsRequestVersion &+= 1
        lyrics = nil
        lyricsVideoID = nil
        lyricsFailed = false
        isLoadingLyrics = false
        if let track = currentTrack {
            lyricsStatus = "Looking up lyrics for \(track.title)…"
        } else {
            lyricsStatus = "Nothing playing."
        }
        isPaused = true
        isBuffering = false
        lastSampledTime = nil
        currentTime = 0
        lyricsClock.reset()
        measuredDuration = nil
        lyricsCatalogFallbackDuration = nil
        lyricsLengthWaitVideoID = nil
        lyricsLengthWaitExpired = nil
        duration = 0
        pendingSeek = nil
        endGuard.begin()
        listenerPaused = false
        sleepHold.release()
        isAdvertisement = false
        hasConfirmedPlaybackSample = false
        volumeAppliedForLoad = false
        requestedVolume = nil
        requestedMuted = nil
        updateSystemMediaControls()
        loadLyricsIfNeeded()
    }

    private func apply(_ response: GoosicResponse) {
        if let state = response.payload?.state {
            applyPlaybackStateIfMeaningfullyChanged(state)
        }
        if response.requestId.hasPrefix("swift-") && response.payload?.message != nil {
            status = response.payload?.message ?? status
        }
    }

    private func receive(_ event: OfficialPlaybackEvent) {
        guard !accountOperationInProgress else { return }
        guard playbackState.owner == .officialWebView,
              event.generation == playbackState.generation,
              event.videoID == officialPlaybackHost.loadedVideoID else {
            return
        }
        guard event.currentTime.isFinite, event.currentTime >= 0,
              event.duration.isFinite, event.duration >= 0 else {
            return
        }
        var presentationChanged = false
        if !hasConfirmedPlaybackSample {
            hasConfirmedPlaybackSample = true
            presentationChanged = true
        }
        if sleepHold.shouldRepause(state: event.state) {
            // The renderer started a song that was paused for sleep: WebKit resuming its media on
            // wake, or the page picking up after the network came back. It stays paused until
            // the listener plays it.
            Diagnostics.note(.officialPlayback, "sleep-hold-repause")
            pauseOfficialVideo()
        }
        let now = Date()
        let nextPaused = event.state != "playing"
        let pausedChanged = isPaused != nextPaused
        if isPaused != nextPaused {
            isPaused = nextPaused
            presentationChanged = true
        }
        let previousSampleTime = lastSampledTime
        lastSampledTime = event.currentTime
        if event.isBuffering {
            isBuffering = previousSampleTime.map { abs(event.currentTime - $0) < 0.02 } ?? true
        } else {
            isBuffering = false
        }
        if isAdvertisement != event.isAdvertisement {
            // YouTube Music can replace its media element when a pre-roll ends. That new content
            // element reports the page default before it has received the user's preference;
            // treating that report as a deliberate slider change is how a saved volume slowly
            // drifted back to 100% after advertisements.
            if VolumeSync.shouldReapplyPreference(
                wasAdvertisement: isAdvertisement,
                isAdvertisement: event.isAdvertisement
            ) {
                volumeAppliedForLoad = false
                requestedVolume = nil
                requestedMuted = nil
            }
            isAdvertisement = event.isAdvertisement
            presentationChanged = true
        }
        let hadPendingSeek = pendingSeek != nil
        let seekSettled: Bool
        if let pending = pendingSeek {
            seekSettled = LyricsTiming.seekSettled(
                confirmed: event.currentTime, target: pending.position,
                origin: pending.origin, elapsed: now.timeIntervalSince(pending.requestedAt))
            if seekSettled { pendingSeek = nil }
        } else {
            seekSettled = true
        }
        if !event.isAdvertisement {
            // Kept under the chosen song's id: an adopted version plays under another id, and the
            // lyrics lookup asks by the song the listener chose, so keying by the event's id left
            // an adopted version's real length unused.
            if event.duration > 0 {
                let targetID = currentTrack?.videoID ?? event.videoID
                measuredDuration = (targetID, event.duration)
                if let fallback = lyricsCatalogFallbackDuration, fallback.videoID == targetID,
                   let rounded = UInt32(exactly: event.duration.rounded()) {
                    lyricsCatalogFallbackDuration = nil
                    let differs = fallback.seconds.map { abs(Int($0) - Int(rounded)) >= 2 } ?? true
                    if differs, lyrics?.source != "Imported" {
                        loadLyricsIfNeeded(force: true)
                    }
                }
            }
            if seekSettled {
                lyricsClock.confirm(
                    position: event.currentTime, frozen: lyricsFrozen,
                    sampledAtMs: event.sampledAtMs, now: now)
            }
        } else {
            lyricsClock.freeze(now: now)
        }
        loadLyricsIfNeeded()
        // A one-second visual cadence is smooth enough for a music progress bar and halves the
        // number of whole-shell invalidations caused by WebKit's 500 ms observer. A seek must
        // always copy its confirmation before the pending position is cleared, even if paused,
        // and so must a pause or resume, so the exact point shows. The lyrics have their own
        // unthrottled `lyricsClock` and do not depend on this cadence.
        if hadPendingSeek || pausedChanged || abs(currentTime - event.currentTime) >= 0.9
            || event.state == "ended" {
            currentTime = event.currentTime
            presentationChanged = true
        }
        if abs(duration - event.duration) >= 0.1 {
            duration = event.duration
            presentationChanged = true
        }
        do {
            // Zero gain is physically muted even when the listener did not toggle mute.
            let rendererMuted = isMuted || volume == 0
            if volumeAppliedForLoad {
                switch VolumeSync.reconcileOfficialRenderer(
                    reported: event.volume, preferred: volume, requested: requestedVolume
                ) {
                case .waitingForEcho:
                    break
                case .settled:
                    requestedVolume = nil
                case .reapply(let preferred):
                    // The official player is mounted off-screen, so this cannot be a direct user
                    // action. A changed value means its media element was replaced or reset;
                    // keep the native preference authoritative and send it to the new element.
                    requestedVolume = preferred
                    officialPlaybackHost.setVolume(preferred)
                }
                if let requestedMuted {
                    if (requestedMuted || volume == 0) == event.isMuted { self.requestedMuted = nil }
                } else if rendererMuted != event.isMuted {
                    requestedMuted = isMuted
                    officialPlaybackHost.setMuted(isMuted)
                }
            } else if abs(event.volume - volume) > 0.01 || event.isMuted != rendererMuted {
                // A fresh content page starts at its own volume. Push the stored preference once,
                // then follow what the player reports, including advertisement media elements.
                volumeAppliedForLoad = true
                requestedVolume = volume
                requestedMuted = isMuted
                officialPlaybackHost.setVolume(volume)
                officialPlaybackHost.setMuted(isMuted)
            } else {
                volumeAppliedForLoad = true
            }
        }
        // A queued playing sample must not undo a listener's asynchronous pause request.
        // Explicit resume and a new load clear this intent.
        let verdict = endGuard.observe(
            advertisement: event.isAdvertisement, state: event.state,
            position: event.currentTime, duration: event.duration, listenerPaused: listenerPaused
        )
        if verdict.resume {
            officialPlaybackHost.play(fromListener: false)
        }
        if verdict.advance {
            advanceAfterEnd()
        }
        if presentationChanged { updateSystemMediaControls() }
        send(
            command: "playback.sample",
            payload: GoosicRequestPayload(
                owner: .officialWebView,
                generation: event.generation,
                sequence: event.sequence,
                marker: event.isAdvertisement ? "advertisement" : "audio"
            )
        ) { [weak self] response in
            // Rust remains authoritative for accepted sequence state, but a sample acknowledgement
            // must not overwrite the human-facing host status on every observer tick.
            self?.applyState(response)
        }
    }

    /// The official app followed its own queue. Treat the requested track as finished and let
    /// Goosic's queue decide, so the app never plays something the user did not choose.
    /// The page replaced the requested track before any of it played.
    ///
    /// Another version of the same song is loaded in its place, under the same lease, while the
    /// listener still sees the song they chose. Anything else is the page refusing the track:
    /// the listener is told it was skipped, and the queue moves past it as it would at an end.
    private func officialPageSwappedBeforePlaying(_ swap: OfficialPageSwap) {
        guard !accountOperationInProgress else { return }
        guard playbackState.owner == .officialWebView else { return }
        switch PageSwap.decide(
            swap,
            loadedVideoID: officialPlaybackHost.loadedVideoID,
            currentTitle: currentTrack?.title
        ) {
        case .ignore:
            return
        case .adopt(let videoID):
            Diagnostics.note(.officialPlayback, "adopted-other-version")
            officialPlaybackHost.load(
                videoID: videoID,
                generation: playbackState.generation,
                volume: volume,
                muted: isMuted,
                adoptions: swap.adoptions + 1,
                // A pause pressed while the title was being read still holds.
                startPaused: listenerPaused
            )
        case .refused:
            Diagnostics.note(.officialPlayback, "refused-before-playing")
            skipRefusedTrack(requestedVideoID: swap.requestedVideoID)
        }
    }

    /// The page loaded the requested track and never played it; `StartWatch` gave up on it. It
    /// takes the refused path, as Windows does: the listener is told and the queue moves on.
    private func officialTrackNeverStarted(_ requestedVideoID: String) {
        guard !accountOperationInProgress else { return }
        guard playbackState.owner == .officialWebView else { return }
        guard officialPlaybackHost.loadedVideoID != nil else { return }
        skipRefusedTrack(requestedVideoID: requestedVideoID)
    }

    /// The song stalled and seeking in place did not bring it back, so it is loaded again under the
    /// lease already held, as another version is adopted; `StallWatch` seeks back to where it
    /// stopped once it plays. A listener's pause holds.
    private func officialTrackStalled(videoID: String, adoptions: Int) {
        guard !accountOperationInProgress else { return }
        guard playbackState.owner == .officialWebView, playbackTransition == .idle else { return }
        guard officialPlaybackHost.loadedVideoID == videoID else { return }
        officialPlaybackHost.load(
            videoID: videoID,
            generation: playbackState.generation,
            volume: volume,
            muted: isMuted,
            adoptions: adoptions,
            startPaused: listenerPaused
        )
    }

    /// Marks the listener's song as refused and moves the queue past it.
    private func skipRefusedTrack(requestedVideoID: String) {
        let title = currentTrack?.title ?? "This song"
        // The listener's song is what was refused, even when the page refused a version
        // loaded in its place.
        let refused = currentTrack?.videoID ?? requestedVideoID
        refusedVideoIDs.insert(refused)
        dispatchQueue(.refused(videoID: refused))
        // A pause pressed while the switch was being decided carries to the song the queue
        // moves on to. Starting a new track clears the intent, so it is restored, and the
        // pause request supersedes the load's play request before the media exists.
        // The intent rides into that load itself: a pause sent now would reach the outgoing
        // document, not the next song's, which does not exist yet.
        pauseNextLoad = listenerPaused
        officialPlaybackHost.pause()
        officialPlayerMovedOn(from: requestedVideoID)
        // A queue that ended starts nothing, and a song chosen later is a fresh choice to
        // play. Radio still loading keeps its own copy for the song it continues with.
        pauseNextLoad = false
        status = "\u{201C}\(title)\u{201D} isn\u{2019}t available to play here, so it was skipped."
    }

    private func officialPlayerMovedOn(from finishedVideoID: String) {
        guard !accountOperationInProgress else { return }
        guard playbackState.owner == .officialWebView else { return }
        guard endGuard.pageEnded() else { return }
        isPaused = true
        hasConfirmedPlaybackSample = false
        updateSystemMediaControls()
        advanceAfterEnd()
    }

    /// Tells the queue the playing track finished. The engine decides what follows: the next
    /// entry, the song again under repeat-one, a radio, the sleep timer's stop, or nothing.
    private func advanceAfterEnd() {
        let pauseCarried = pauseNextLoad
        dispatchQueue(.ended)
        // Recommendations still on their way: a pause carried from a refused song applies to the
        // song they continue with, not to whatever the listener chooses next.
        pauseAfterRadio = queueSnapshot.radioLoading && pauseCarried
    }

    /// Fetches a page of recommendations for the engine: the account's own inside its profile,
    /// where its cookies live, or the anonymous catalog's through the service.
    private func fetchRadio(request: UInt64, seedVideoID: String, continuation: String?, accountID: String?) {
        let answer: (CatalogPageView?) -> Void = { [weak self] page in
            guard let self else { return }
            guard let page else {
                self.dispatchQueue(.radioFailed(request: request))
                return
            }
            let carried = self.pauseAfterRadio
            self.pauseNextLoad = carried
            self.dispatchQueue(.radioLoaded(
                request: request, tracks: page.playableTracks, nextCursor: page.nextCursor))
            self.pauseNextLoad = false
            if !self.queueSnapshot.radioLoading { self.pauseAfterRadio = false }
        }
        if let accountID {
            guard accountID == activeAccountId else { answer(nil); return }
            personalCatalogHost.loadRadio(seedVideoID: seedVideoID, continuation: continuation) { result in
                switch result {
                case .success(let page): answer(CatalogPageView(wire: page))
                case .failure: answer(nil)
                }
            }
            return
        }
        send(
            command: "catalog.radio",
            payload: GoosicRequestPayload(catalogId: seedVideoID, continuation: continuation)
        ) { response in
            answer(response.payload?.catalog.map(CatalogPageView.init(wire:)))
        } failure: { _ in
            answer(nil)
        }
    }

    private func applyState(_ response: GoosicResponse) {
        // A sample acknowledgement can arrive after account work has detached its renderer.
        // Do not let that old lease-bound response resurrect playback UI/state.
        guard !accountOperationInProgress else { return }
        if let state = response.payload?.state {
            applyPlaybackStateIfMeaningfullyChanged(state)
        }
    }

    /// Rust advances `sampleSequence` for every 500 ms player observation. That sequence is a
    /// protocol replay guard, not presentation state, and publishing it rebuilt every catalog
    /// view twice per second. Only ownership changes belong in the observable UI model.
    private func applyPlaybackStateIfMeaningfullyChanged(_ state: GoosicPlaybackState) {
        let previous = playbackState
        guard state.owner != previous.owner
            || state.generation != previous.generation
            || state.accountId != previous.accountId else {
            return
        }
        playbackState = state
        hasConfirmedPlaybackSample = false
        updateSystemMediaControls()
    }
}

/// Keys for preferences about this program rather than about listening, which stay in the
/// shell's own storage instead of Rust's shared store.
enum ShellDefaultsKey {
    static let recentSearches = "goosic.recentSearches"
    static let debugMode = "goosic.debugMode"
    static let discordStatus = "goosic.discordStatus"
}

/// A short message about something the listener just did.
struct GoosicNotice: Equatable {
    let id: UInt64
    let text: String
    let isError: Bool
}

/// Changes whenever what a saved queue would hold changes: the queue's contents and order, which
/// the engine's revision counts, or the entry it is on, which the revision does not.
struct QueueSaveVersion: Equatable {
    let revision: UInt64
    let entry: UInt64?
}

// MARK: - The queue between launches

extension GoosicAppModel {
    private var queueSaveVersion: QueueSaveVersion {
        let snapshot = queueSnapshot
        let entry = snapshot.current.flatMap {
            snapshot.entries.indices.contains($0) ? snapshot.entries[$0] : nil
        }
        return QueueSaveVersion(revision: snapshot.revision, entry: entry)
    }

    /// Whether Play has something to start: the loaded track, or the entry a restored queue is
    /// on before anything has loaded, as Windows' `CanPlayOrResume` allows. Enabling the control
    /// plays nothing; `togglePause` starts that entry only when the listener presses it.
    var canPlayOrResume: Bool { currentTrack != nil || queue.current != nil }

    /// Puts last run's queue back, once, when the accounts are first read, since a queue returns
    /// only into the account it was built under. Nothing plays: Play starts the song it is on.
    func restoreSavedQueue() {
        guard let savedQueueStore, writtenQueueVersion == nil else { return }
        if let text = savedQueueStore.read(),
           let saved = SharedRules.savedQueueRestore(text: text, accountID: activeAccountId) {
            dispatchQueue(.restore(tracks: saved.tracks.map(\.track), current: saved.current,
                                   sourceTitle: saved.sourceTitle, sourceKey: saved.sourceKey))
        }
        // Whatever was read, this run's queue is now the one to keep. A file that was refused is
        // replaced the next time the queue changes.
        writtenQueueVersion = queueSaveVersion
    }

    /// Writes the queue a few seconds after the last change, so a burst of edits is one write.
    fileprivate func saveQueueSoon() {
        guard let written = writtenQueueVersion, written != queueSaveVersion else { return }
        queueSaveTask?.cancel()
        queueSaveTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            guard !Task.isCancelled else { return }
            self?.saveQueueNow()
        }
    }

    /// Writes the queue now if it changed since the last write, as on quit.
    func saveQueueNow() {
        guard let savedQueueStore, let written = writtenQueueVersion else { return }
        let version = queueSaveVersion
        guard version != written else { return }
        var text: String?
        if !queue.tracks.isEmpty {
            guard activeAccountId == queueOwner else { return }
            text = SharedRules.savedQueueText(
                accountID: queueOwner, tracks: queue.tracks, index: queue.currentIndex,
                sourceTitle: queueSnapshot.sourceTitle, sourceKey: queueSnapshot.sourceKey)
        }
        if savedQueueStore.write(text) { writtenQueueVersion = version }
    }
}
