#if os(macOS)
import AppKit
import SwiftUI

struct NativeMacCatalogPage: SwiftUI.View {
    @SwiftUI.Environment(\.nativeMacLeadingInset) private var leadingInset
    @SwiftUI.Environment(\.nativeMacPlayerClearance) private var playerClearance
    let key: CatalogKey
    let title: String
    let subtitle: String
    let state: CatalogLoadState
    let model: GoosicAppModel
    /// Space for page-owned floating chrome, inside the scrolling content rather than above it.
    var contentTopInset: CGFloat = 0
    /// The colour an artist page takes from its banner, once sampled.
    @SwiftUI.State private var artistTint: SwiftUI.Color?
    /// The scroller's width, for the artist backdrop behind it only. Nothing inside the scroller may
    /// be sized from it: see `NativeMacArtistHero`.
    @SwiftUI.State private var pageWidth: CGFloat = 0
    /// Held in plain state, not observed here, so scrolling redraws only the artist's backdrop.
    @SwiftUI.State private var artistScroll = NativeMacArtistScroll()
    @SwiftUI.Environment(\.goosicReduceMotion) private var reduceMotion

    /// An artist page whose header the catalog read opens with a hero instead of a heading.
    private var artistHeader: (header: GoosicArtistHeader, channelID: String)? {
        guard case .artist(let channelID) = key, let header = state.page?.artist else { return nil }
        return (header, channelID)
    }

    /// What the artist chrome is drawn from: the loaded header, or an empty one while an artist page
    /// loads, so the page opens at the hero's final geometry and the standard heading never flashes
    /// up before the banner arrives.
    private var artistChrome: GoosicArtistHeader? {
        if let artistHeader { return artistHeader.header }
        if case .artist = key, state.isLoading { return GoosicArtistHeader() }
        return nil
    }

    /// Until the banner is sampled the page uses a deep shade of the accent, never another
    /// picture's colour.
    private var heroTint: SwiftUI.Color { artistTint ?? SwiftUI.Color(red: 0.24, green: 0.05, blue: 0.12) }

    var body: some SwiftUI.View {
        if let artistChrome {
            scroller
                .ignoresSafeArea(.container, edges: .top)
                // The artist's colour is the whole page's, as in Music, so the page is drawn dark
                // over it in either appearance.
                .background(artistBackground(artistChrome))
                .environment(\.colorScheme, .dark)
                .background(
                    NativeMacArtistTintReader(
                        cache: model.artwork,
                        url: artistChrome.banner ?? artistChrome.portrait
                    ) { tint in artistTint = tint }
                )
                .onChange(of: key) { _, _ in
                    artistTint = nil
                    artistScroll.update(0)
                }
        } else {
            scroller
                // The page fades under the title bar, so a scrolled title never runs into the
                // window's buttons.
                .mask(
                    SwiftUI.VStack(spacing: 0) {
                        SwiftUI.LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                            .frame(height: 52)
                        SwiftUI.Rectangle().fill(SwiftUI.Color.black)
                    }
                    .ignoresSafeArea()
                )
        }
    }

    /// The artist's colour under the whole page, settling to a darker shade of it further down,
    /// with the artist's picture fixed at its top while the page scrolls over it.
    private func artistBackground(_ header: GoosicArtistHeader) -> some SwiftUI.View {
        let heroWidth = max(pageWidth - leadingInset, 0)
        // The page keeps the hero's colour for as tall as the hero is, so the hero's foot meets the
        // same colour wherever it has scrolled to, and only darkens further down.
        return SwiftUI.ZStack(alignment: .topLeading) {
            SwiftUI.VStack(spacing: 0) {
                heroTint.frame(height: CGFloat(ArtistHero.height(forWidth: Double(heroWidth))))
                SwiftUI.LinearGradient(
                    colors: [.clear, .black.opacity(0.55)],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .background(heroTint)
            }
            .ignoresSafeArea()
            // Only the top edge is ignored, exactly as the scroller ignores it, so the picture
            // lines up with the hero that scrolls over it.
            NativeMacArtistBackdrop(header: header, tint: heroTint, width: heroWidth, scroll: artistScroll)
                .padding(.leading, leadingInset)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .ignoresSafeArea(.container, edges: .top)
        }
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.45), value: artistTint)
    }

    /// The hero of a loaded artist page, which sits outside the lazy stack: a lazy stack lets go of
    /// a view once it has scrolled away, and the hero has to keep reporting how far it has gone
    /// for the backdrop to stay blurred. It does not depend on the page having songs or shelves:
    /// an artist whose music is unavailable can still be read about and followed, and Play
    /// disables itself.
    @SwiftUI.ViewBuilder
    private var artistHero: some SwiftUI.View {
        if let artistHeader, !state.isLoading, state.failure == nil, let page = state.page {
            SwiftUI.VStack(alignment: .leading, spacing: 12) {
                NativeMacArtistHero(
                    header: artistHeader.header,
                    name: heading,
                    channelID: artistHeader.channelID,
                    tracks: shownTracks(page),
                    source: source(page),
                    key: key,
                    scroll: artistScroll,
                    model: model
                )
                .padding(.leading, leadingInset)
                if !page.listedTracks.isEmpty {
                    SwiftUI.Text("Top Songs")
                        .font(.title3.weight(.semibold))
                        .padding(.leading, leadingInset + 24)
                }
            }
            .padding(.bottom, -16)
        } else if artistChrome != nil, state.isLoading {
            NativeMacArtistHeroPlaceholder(name: heading)
                .padding(.leading, leadingInset)
                .padding(.bottom, -16)
        }
    }

    private var scroller: some SwiftUI.View {
        SwiftUI.ScrollView {
            SwiftUI.VStack(alignment: .leading, spacing: 28) {
                artistHero
                SwiftUI.LazyVStack(alignment: .leading, spacing: 28) {
                    if showsHeading && artistChrome == nil {
                        SwiftUI.HStack(alignment: .firstTextBaseline, spacing: 16) {
                            SwiftUI.VStack(alignment: .leading, spacing: 4) {
                                SwiftUI.Text(heading).font(.system(size: 30, weight: .bold))
                                // A page's own name says enough; Music adds no tagline under it.
                                if case .route = key {} else {
                                    SwiftUI.Text(subtitle).font(.subheadline).foregroundStyle(.secondary)
                                }
                            }
                            SwiftUI.Spacer()
                            if case .artist(let channelID) = key, model.activeAccount != nil {
                                subscribeButton(channelID: channelID)
                            }
                        }
                        .padding(.leading, leadingInset + 24)
                        .padding(.trailing, 24)
                    }

                    content
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.vertical, artistChrome == nil ? 24 : 0)
            .padding(.bottom, artistChrome == nil ? 0 : 24)
            .padding(.top, contentTopInset)
            .padding(.bottom, playerClearance)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .modifier(NativeMacScrollActivity())
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { pageWidth = $0 }
    }

    private var skeletonShape: NativeMacCatalogSkeleton.Shape {
        switch key {
        case .album, .playlist: return .collection
        case .library: return .grid
        default: return key.expectsTrackList ? .tracks : .shelves
        }
    }

    private var entity: GoosicEntityReference? {
        switch key {
        case .album(let id): return .album(id)
        case .playlist(let id): return .playlist(id)
        case .artist(let id): return .artist(id)
        case .category(let id): return .category(id)
        default: return nil
        }
    }

    private var showsHeading: Bool {
        switch key {
        // Music opens every page with its name in a large bold title.
        case .route:
            return true
        case .album, .playlist:
            return false
        case .search, .artist, .category, .library:
            return true
        }
    }

    private var collectionKind: String? {
        switch key {
        case .album: return "Album"
        case .playlist(let id): return GoosicEntityReference.playlist(id).isLikedMusic ? "Liked Music" : "Playlist"
        default: return nil
        }
    }

    /// Sorting and finding are offered on lists of songs someone put together.
    private var canSortAndFind: Bool {
        if case .playlist = key { return true }
        return false
    }

    private var heading: String {
        guard let page = state.page, !page.title.isEmpty else { return title }
        return page.title
    }

    /// The rows on screen, in the order on screen. Play and a clicked row queue exactly these.
    private func shownTracks(_ page: CatalogPageView) -> [GoosicTrack] {
        model.trackSortOrder.sorted(model.visible(page.listedTracks)).filter { TrackSortOrder.matches($0, model.trackFindText) }
    }

    private func source(_ page: CatalogPageView) -> QueueSource {
        let name = page.title.isEmpty ? title : page.title
        if case .search = key { return QueueSource(title: "Search", key: key) }
        return QueueSource(title: name, key: key)
    }

    @SwiftUI.ViewBuilder
    private var content: some SwiftUI.View {
        if state.isLoading {
            NativeMacCatalogSkeleton(rows: skeletonShape)
                .padding(.leading, leadingInset + (skeletonShape == .collection ? 32 : 24))
                .padding(.trailing, skeletonShape == .collection ? 48 : 24)
        } else if let failure = state.failure {
            let text = catalogFailureText(
                code: failure.code,
                message: failure.message,
                subject: title.lowercased()
            )
            SwiftUI.VStack(alignment: .leading, spacing: 8) {
                SwiftUI.Text(text.title).font(.headline)
                if model.debugMode {
                    SwiftUI.Text(text.detail).foregroundStyle(.secondary)
                    SwiftUI.Text(failure.code).font(.caption.monospaced()).foregroundStyle(.tertiary)
                }
                SwiftUI.Button("Try again") { model.retry(key) }
            }
            .frame(maxWidth: .infinity, minHeight: 360, alignment: .center)
            .multilineTextAlignment(.center)
            .padding(.leading, leadingInset)
            .padding(.trailing, 24)
        } else if let page = state.page {
            if page.isEmpty {
                SwiftUI.ContentUnavailableView(
                    "Nothing to show",
                    systemImage: "music.note",
                    description: SwiftUI.Text("\(title) came back empty.")
                )
                .frame(maxWidth: .infinity, minHeight: 360, alignment: .center)
                .multilineTextAlignment(.center)
                .padding(.leading, leadingInset)
                .padding(.trailing, 24)
            } else {
                if model.staleRefreshFailed.contains(key) {
                    SwiftUI.Label(
                        "Showing saved content — couldn't refresh.",
                        systemImage: "wifi.exclamationmark"
                    )
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .padding(.leading, leadingInset + 24)
                    .padding(.trailing, 24)
                }
                loaded(page)
            }
        } else {
            SwiftUI.VStack(alignment: .leading, spacing: 8) {
                SwiftUI.Text("Not loaded yet.").foregroundStyle(.secondary)
                SwiftUI.Button("Load \(title.lowercased())") { model.retry(key) }
            }
            .frame(maxWidth: .infinity, minHeight: 360, alignment: .center)
            .multilineTextAlignment(.center)
            .padding(.leading, leadingInset)
            .padding(.trailing, 24)
        }
    }

    @SwiftUI.ViewBuilder
    private func loaded(_ page: CatalogPageView) -> some SwiftUI.View {
        let tracks = shownTracks(page)
        if let collectionKind, !page.tracks.isEmpty {
            NativeMacCollectionHeader(
                page: page,
                kind: collectionKind,
                key: key,
                entity: entity,
                shownTracks: tracks,
                source: source(page),
                model: model
            )
            .padding(.leading, leadingInset + 32)
            .padding(.trailing, 48)
            .padding(.bottom, 8)
        }
        if !page.listedTracks.isEmpty {
            NativeMacTrackList(
                tracks: tracks,
                model: model,
                source: source(page),
                container: entity,
                // Album pages leave the album column off, since every row shares one.
                showsAlbum: { if case .playlist = key { return true } else { return false } }(),
                // Moving is addressed by position, so it waits while a sort or find reorders
                // or hides the list's own rows.
                canReorder: model.canReorder(entity) && model.trackSortOrder == .custom && model.trackFindText.isEmpty,
                numbered: { if case .album = key { return true } else { return false } }()
            )
            .padding(.leading, leadingInset + 24)
            .padding(.trailing, 24)
            if tracks.isEmpty && !model.trackFindText.isEmpty {
                SwiftUI.Text("No songs match “\(model.trackFindText)”.")
                    .foregroundStyle(.secondary)
                    .padding(.leading, leadingInset + 24)
            }
            if let allTracksID = page.allTracksID {
                SwiftUI.Button("Show all") { model.show(.playlist(allTracksID)) }
                    .buttonStyle(.bordered)
                    .buttonBorderShape(.capsule)
                    .padding(.leading, leadingInset + 24)
            }
        }
        if case .library = key {
            // A library page is one grid that scrolls down, however many parts it arrives in.
            NativeMacCardGrid(
                cards: page.shelves.flatMap(\.cards), model: model, inLibrary: true
            )
            .padding(.leading, leadingInset + 24)
            .padding(.trailing, 24)
        } else {
            SwiftUI.ForEach(page.listedShelves) { shelf in
                NativeMacShelf(
                    shelf: shelf, model: model,
                    presentation: .preferred(for: key, shelf: shelf),
                    source: QueueSource(title: shelf.title, key: key)
                )
            }
        }
        if let cursor = page.nextCursor {
            SwiftUI.HStack {
                SwiftUI.Spacer()
                switch model.continuationState(for: key) {
                case .idle:
                    SwiftUI.EmptyView()
                case .loading:
                    SwiftUI.ProgressView().controlSize(.small)
                case .failed:
                    // An automatic continuation may fail for a transient network reason.
                    // Keep a compact retry affordance without turning the end of the page
                    // into a status message or restoring an explicit "Load more" button.
                    SwiftUI.Button(action: { model.retryContinuation(key) }) {
                        SwiftUI.Image(systemName: "arrow.clockwise")
                    }
                    .buttonStyle(.plain)
                    .help("Retry loading more")
                    .accessibilityLabel("Retry loading more")
                }
                SwiftUI.Spacer()
            }
            .frame(height: 24)
            .id(cursor)
            .onAppear {
                if model.continuationState(for: key) == .idle {
                    model.loadMore(key)
                }
            }
        }
        // How Goosic works inside is a debugging detail; the count above already says a list
        // is partial.
        if page.truncated && model.debugMode {
            SwiftUI.Text("This page was long, so only the first part is shown.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .padding(.leading, leadingInset + 24)
        }
    }

    private func subscribeButton(channelID: String) -> some SwiftUI.View {
        let subscribed = model.isSubscribed(to: channelID)
        return SwiftUI.Button {
            model.setSubscribed(!subscribed, to: channelID, name: heading)
        } label: {
            SwiftUI.Label(subscribed ? "Subscribed" : "Subscribe",
                          systemImage: subscribed ? "checkmark" : "plus")
        }
        .modifier(NativeMacGlassButtons())
        .disabled(model.libraryOperationInProgress)
    }
}

/// The top of an album, a playlist, or Liked Music, laid out as Music lays it out: large art,
/// a large bold title, the artist or owner in the accent colour, a quiet line of facts, then
/// Shuffle, Play, and Add. It uses only what is true: the page's own cover (the first song's art
/// only when there is none), the upstream title and subtitle, and a count that says when the
/// list is not finished.
private struct NativeMacCollectionHeader: SwiftUI.View {
    let page: CatalogPageView
    let kind: String
    let key: CatalogKey
    let entity: GoosicEntityReference?
    let shownTracks: [GoosicTrack]
    let source: QueueSource
    let model: GoosicAppModel

    /// The copy of `goosic_shell_support::catalog::PageView::cover`, held to its cases: the
    /// page's own cover, then the first song that has one, then the first card's. An empty
    /// address counts as none, so a first song without art no longer leaves the header blank.
    private var cover: String? {
        let songCover = page.tracks.lazy.compactMap(\.thumbnail).first { !$0.isEmpty }
        return [page.thumbnail, songCover, page.shelves.first?.cards.first?.thumbnail]
            .compactMap { $0 }
            .first { !$0.isEmpty }
    }

    /// While the list this page queued is playing, its Play button pauses and resumes it
    /// instead of starting it again.
    private var playingHere: Bool { model.isPlayingFrom(key) }

    private var lines: CollectionHeaderLines {
        CollectionHeaderLines(subtitle: page.subtitle, kind: kind)
    }

    var body: some SwiftUI.View {
        SwiftUI.ViewThatFits(in: .horizontal) {
            SwiftUI.HStack(alignment: .bottom, spacing: 34) {
                artwork(size: 270)
                metadata.frame(minWidth: 280)
                SwiftUI.Spacer(minLength: 0)
            }
            SwiftUI.VStack(alignment: .leading, spacing: 20) {
                artwork(size: 158)
                metadata
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.top, 8)
    }

    private func artwork(size: CGFloat) -> some SwiftUI.View {
        NativeMacArtwork(url: cover, width: size, height: size, cornerRadius: 10)
            .shadow(color: .black.opacity(0.22), radius: 18, y: 10)
    }

    private var metadata: some SwiftUI.View {
        SwiftUI.VStack(alignment: .leading, spacing: 6) {
            SwiftUI.Text(page.title.isEmpty ? kind : page.title)
                .font(.system(size: 32, weight: .bold))
                .lineLimit(3)
                .fixedSize(horizontal: false, vertical: true)
            if let byline = lines.byline {
                byline_(byline)
            }
            SwiftUI.Text(metaLine)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(.secondary)
                .lineLimit(1)

            SwiftUI.ViewThatFits(in: .horizontal) {
                collectionActions
                SwiftUI.VStack(alignment: .leading, spacing: 12) { collectionActionItems }
            }
            .padding(.top, 18)
        }
        .frame(maxWidth: 760, alignment: .leading)
    }

    private var collectionActions: some SwiftUI.View {
        SwiftUI.HStack(spacing: 12) { collectionActionItems }
    }

    @SwiftUI.ViewBuilder
    private var collectionActionItems: some SwiftUI.View {
        circleButton("Shuffle", "shuffle", active: model.shuffle) {
            // The launch turns shuffle on itself, and only if it is allowed to start.
            model.launch(shownTracks, shuffled: true, source: source)
        }
        .disabled(shownTracks.isEmpty)

        SwiftUI.Button {
            if playingHere {
                model.togglePause()
            } else {
                model.launch(shownTracks, shuffled: false, source: source)
            }
        } label: {
            SwiftUI.Label(
                playingHere && !model.isPaused ? "Pause" : "Play",
                systemImage: playingHere && !model.isPaused ? "pause.fill" : "play.fill"
            )
            .font(.headline)
            .modifier(NativeMacSymbolTransition(symbol: playingHere && !model.isPaused ? "pause.fill" : "play.fill"))
            .foregroundStyle(SwiftUI.Color.goosicAccent)
            .frame(width: 150, height: 34)
            .contentShape(Capsule())
        }
        .buttonStyle(NativeMacPlayerButtonStyle())
        .modifier(NativeMacCapsuleSurface())
        .disabled(shownTracks.isEmpty && !playingHere)

        if let entity, case .playlist(let id) = entity, model.activeAccount != nil,
           !entity.isLikedMusic,
           (model.ownedPlaylist(for: entity) == nil || model.isSaved(playlist: id)) {
            let saved = model.isSaved(playlist: id)
            SwiftUI.Button {
                model.setSaved(!saved, playlist: id, title: page.title)
            } label: {
                SwiftUI.Label(saved ? "Saved" : "Save",
                              systemImage: saved ? "checkmark" : "plus")
            }
            .modifier(NativeMacGlassButtons())
            .foregroundStyle(SwiftUI.Color.goosicAccent)
            .help(saved ? "Remove from Library" : "Save to Library")
            .accessibilityLabel(saved ? "Saved. Remove from Library" : "Save to Library")
            .disabled(model.libraryOperationInProgress)
        }
    }

    private func byline_(_ text: String) -> some SwiftUI.View {
        SwiftUI.Group {
            if let artistID = page.tracks.first(where: { $0.artist == text })?.artistID {
                SwiftUI.Button(text) { model.show(.artist(artistID)) }
                    .buttonStyle(.plain)
            } else {
                SwiftUI.Text(text)
            }
        }
        .font(.system(size: 24, weight: .medium))
        .foregroundStyle(SwiftUI.Color.goosicAccent)
        .lineLimit(1)
    }

    /// "Album · 2023 · 12 songs, 41 minutes" — the facts after the byline, and a count that says
    /// "100+" while more rows are still to come.
    private var metaLine: String {
        var parts = lines.facts
        parts.append(SharedRules.songCount(page.tracks.count, hasMore: page.hasMore)
            + (page.hasMore ? "" : totalLength.map { ", \($0)" } ?? ""))
        return parts.joined(separator: " · ")
    }

    private var totalLength: String? {
        let seconds = page.tracks.compactMap { GoosicAppModel.durationSeconds($0.duration) }.reduce(0, +)
        guard seconds > 0 else { return nil }
        let minutes = Int(seconds) / 60
        return minutes >= 60 ? "\(minutes / 60) hr \(minutes % 60) min" : "\(minutes) min"
    }

    private func circleButton(_ title: String, _ symbol: String, active: Bool = false,
                              action: @escaping () -> Void) -> some SwiftUI.View {
        SwiftUI.Button(action: action) {
            SwiftUI.Image(systemName: symbol)
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(active ? SwiftUI.Color.goosicAccent : SwiftUI.Color.primary)
                .frame(width: 34, height: 34)
                .contentShape(Circle())
        }
        .buttonStyle(NativeMacPlayerButtonStyle())
        .modifier(NativeMacCircleSurface())
        .help(title)
        .accessibilityLabel(title)
    }
}

/// Music's quiet filled capsule behind Play.
private struct NativeMacCapsuleSurface: SwiftUI.ViewModifier {
    func body(content: Content) -> some SwiftUI.View {
        if #available(macOS 26.0, *) {
            content.glassEffect(.regular.interactive(), in: .capsule)
        } else {
            content.background(.quaternary, in: Capsule())
        }
    }
}

private struct NativeMacCircleSurface: SwiftUI.ViewModifier {
    func body(content: Content) -> some SwiftUI.View {
        if #available(macOS 26.0, *) {
            content.glassEffect(.regular.interactive(), in: .circle)
        } else {
            content.background(.quaternary, in: Circle())
        }
    }
}

struct NativeMacLibraryPage: SwiftUI.View {
    @SwiftUI.Environment(\.nativeMacLeadingInset) private var leadingInset
    @ObservedObject var store: NativeMacModelStore

    private var model: GoosicAppModel { store.model }

    private var section: PersonalLibrarySection {
        PersonalLibrarySection(rawValue: model.libraryTab) ?? .playlists
    }

    var body: some SwiftUI.View {
        if model.activeAccount == nil {
            NativeMacEmptyPage(
                title: "Library",
                icon: "music.note.list",
                message: "Sign in from the account menu to load your playlists, liked songs, albums, and artists."
            )
            .padding(.leading, leadingInset)
        } else {
            // The section picker is a window toolbar item (see `NativeMacRootView`): macOS 26
            // draws the Liquid Glass capsule only for controls in the toolbar.
            SwiftUI.VStack(spacing: 0) {
                NativeMacCatalogPage(
                    key: section.key,
                    title: section.rawValue,
                    subtitle: "Your saved YouTube Music collection",
                    state: model.state(for: section.key),
                    model: model
                )
            }
        }
    }
}

private struct NativeMacShelf: SwiftUI.View {
    @SwiftUI.Environment(\.goosicReduceMotion) private var reduceMotion
    @SwiftUI.Environment(\.nativeMacLeadingInset) private var leadingInset
    @SwiftUI.State private var leadingCard: String?
    let shelf: GoosicShelf
    let model: GoosicAppModel
    let presentation: ShelfPresentation
    let source: QueueSource

    /// Explicit songs are left out of every shelf when the listener asked for that.
    private var cards: [GoosicCard] {
        guard model.hideExplicit else { return shelf.cards }
        return shelf.cards.filter { card in
            if case .play(let track) = card.action { return !track.explicit }
            return true
        }
    }

    private var currentIndex: Int { cards.firstIndex { $0.id == leadingCard } ?? 0 }
    /// Discovery cards start a station. Only track lists provide an explicit ordered context.
    private var playbackContext: [GoosicTrack] {
        []
    }

    var body: some SwiftUI.View {
        SwiftUI.VStack(alignment: .leading, spacing: 10) {
            SwiftUI.HStack {
                SwiftUI.Text(shelf.title).font(.title3.weight(.semibold))
                SwiftUI.Spacer()
                if presentation == .cards && cards.count > 1 {
                    shelfArrow("Previous items", icon: "chevron.left", offset: -3)
                        .disabled(currentIndex == 0)
                    shelfArrow("More items", icon: "chevron.right", offset: 3)
                        .disabled(currentIndex >= cards.count - 1)
                }
            }
            .padding(.leading, leadingInset + 24)
            .padding(.trailing, 24)
            switch presentation {
            case .rows(let tracks):
                NativeMacTrackList(tracks: model.visible(tracks), model: model, source: source)
                    .padding(.leading, leadingInset + 24)
                    .padding(.trailing, 24)
            case .columns(let tracks):
                NativeMacTrackColumns(tracks: model.visible(tracks), model: model, source: source)
            case .tiles:
                NativeMacCategoryGrid(cards: cards, model: model)
                    .padding(.leading, leadingInset + 24)
                    .padding(.trailing, 24)
            case .grid:
                NativeMacCardGrid(cards: cards, model: model, inLibrary: false)
                    .padding(.leading, leadingInset + 24)
                    .padding(.trailing, 24)
            case .cards:
                SwiftUI.ScrollView(.horizontal, showsIndicators: false) {
                    SwiftUI.LazyHStack(alignment: .top, spacing: 16) {
                        SwiftUI.ForEach(cards) { card in
                            NativeMacCatalogCard(
                                card: card, model: model, playbackContext: playbackContext
                            )
                        }
                    }
                    .scrollTargetLayout()
                    .padding(.vertical, 2)
                }
                .safeAreaPadding(.leading, leadingInset + 24)
                .safeAreaPadding(.trailing, 24)
                .scrollPosition(id: $leadingCard, anchor: .leading)
            }
        }
    }

    private func shelfArrow(_ title: String, icon: String, offset: Int) -> some SwiftUI.View {
        SwiftUI.Button {
            let index = min(max(currentIndex + offset, 0), cards.count - 1)
            SwiftUI.withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.25)) {
                leadingCard = cards[index].id
            }
        } label: {
            SwiftUI.Image(systemName: icon).frame(width: 22, height: 22)
        }
        .modifier(NativeMacGlassButtons())
        .buttonBorderShape(.circle)
        .accessibilityLabel("\(title) in \(shelf.title)")
        .help(title)
    }
}

/// AppKit can keep a tooltip registered even after SwiftUI stops hit testing.
private struct CatalogTitleHelp: SwiftUI.ViewModifier {
    @SwiftUI.Environment(\.catalogCoveredByPlayer) private var covered
    let title: String

    func body(content: Content) -> some SwiftUI.View {
        content.help(covered ? "" : title)
    }
}

/// Quick picks and the like: song rows in columns of four that scroll sideways.
private struct NativeMacTrackColumns: SwiftUI.View {
    @SwiftUI.Environment(\.nativeMacLeadingInset) private var leadingInset
    let tracks: [GoosicTrack]
    let model: GoosicAppModel
    let source: QueueSource

    var body: some SwiftUI.View {
        SwiftUI.ScrollView(.horizontal, showsIndicators: false) {
            SwiftUI.LazyHGrid(
                rows: Array(repeating: SwiftUI.GridItem(.fixed(56), spacing: 6), count: min(4, max(tracks.count, 1))),
                spacing: 18
            ) {
                SwiftUI.ForEach(Array(tracks.enumerated()), id: \.offset) { _, track in
                    cell(track)
                }
            }
            .padding(.vertical, 2)
        }
        .safeAreaPadding(.leading, leadingInset + 24)
        .safeAreaPadding(.trailing, 24)
    }

    private func cell(_ track: GoosicTrack) -> some SwiftUI.View {
        let playing = model.currentTrack?.videoID == track.videoID
        return SwiftUI.Button {
            // The page decides, as its rows and this cell's own Play menu do: an artist's songs
            // play in order, a shelf elsewhere starts a station.
            model.launch(track, in: tracks, from: LaunchSurface(page: source.key), source: source)
        } label: {
            SwiftUI.HStack(spacing: 10) {
                NativeMacArtwork(url: track.thumbnail, width: 48, height: 48)
                SwiftUI.VStack(alignment: .leading, spacing: 2) {
                    SwiftUI.Text(track.title)
                        .lineLimit(1)
                        .foregroundStyle(playing ? SwiftUI.Color.goosicAccent : SwiftUI.Color.primary)
                    SwiftUI.Text(track.secondaryText)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                SwiftUI.Spacer(minLength: 0)
                if playing {
                    SwiftUI.Image(systemName: model.isPaused ? "speaker.fill" : "speaker.wave.2.fill")
                        .accessibilityLabel(model.isPaused ? "Current track, paused" : "Playing")
                }
            }
            .frame(width: 300, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu { NativeMacTrackMenuItems(track: track, model: model, context: tracks, source: source) }
        // Inside the title's tooltip, so a refused song's reason is the one shown.
        .modifier(NativeMacRefusedRow(refused: model.isRefused(track)))
        .modifier(CatalogTitleHelp(title: track.title))
    }
}

/// Cards laid out as one grid that scrolls down, as Apple Music draws a library.
private struct NativeMacCardGrid: SwiftUI.View {
    let cards: [GoosicCard]
    let model: GoosicAppModel
    let inLibrary: Bool

    var body: some SwiftUI.View {
        SwiftUI.LazyVGrid(
            columns: [SwiftUI.GridItem(.adaptive(minimum: 158, maximum: 190), spacing: 18, alignment: .top)],
            alignment: .leading,
            spacing: 22
        ) {
            SwiftUI.ForEach(cards) { card in
                NativeMacCatalogCard(card: card, model: model, playbackContext: [], inLibrary: inLibrary)
            }
        }
    }
}

/// Moods & genres: a wrapping grid of tiles, each with the colour YouTube Music gives it as a
/// stripe. A tile opens its category page.
private struct NativeMacCategoryGrid: SwiftUI.View {
    let cards: [GoosicCard]
    let model: GoosicAppModel

    var body: some SwiftUI.View {
        SwiftUI.LazyVGrid(
            columns: [SwiftUI.GridItem(.adaptive(minimum: 170, maximum: 260), spacing: 12)],
            alignment: .leading,
            spacing: 12
        ) {
            SwiftUI.ForEach(cards) { card in
                SwiftUI.Button {
                    if case .show(let entity) = card.action { model.show(entity) }
                } label: {
                    SwiftUI.HStack(spacing: 0) {
                        SwiftUI.Rectangle()
                            .fill(stripe(card.color))
                            .frame(width: 6)
                        SwiftUI.Text(card.title)
                            .font(.subheadline.weight(.semibold))
                            .lineLimit(2)
                            .padding(.horizontal, 12)
                        SwiftUI.Spacer(minLength: 0)
                    }
                    .frame(height: 48)
                    .background(.quaternary.opacity(0.6))
                    .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(card.action == nil)
                .modifier(CatalogTitleHelp(title: card.title))
            }
        }
    }

    private func stripe(_ hex: String?) -> SwiftUI.Color {
        guard let rgb = categoryColor(hex) else { return SwiftUI.Color.secondary }
        return SwiftUI.Color(red: rgb.red, green: rgb.green, blue: rgb.blue)
    }
}

/// A list of songs, drawn as Music draws one: album tracks by number, other lists by artwork;
/// a click selects and a double-click plays; hovering shows a play button in place of the number
/// or over the art, and every row has its own More button. A liked song shows its heart in the
/// leading gutter, where Music shows its star.
private struct NativeMacTrackList: SwiftUI.View {
    let tracks: [GoosicTrack]
    let model: GoosicAppModel
    var source: QueueSource? = nil
    /// The playlist the rows belong to, when they can be taken out of it.
    var container: GoosicEntityReference? = nil
    /// Playlist rows name their album in a column of their own, as Spotify's and Music's do.
    var showsAlbum = false
    /// Rows may be moved: an owned playlist, shown in its own order.
    var canReorder = false
    /// Album tracks are numbered rather than shown with the same cover on every row.
    var numbered = false

    @SwiftUI.State private var selected: String?
    @SwiftUI.FocusState private var focusedRow: String?

    var body: some SwiftUI.View {
        SwiftUI.ScrollViewReader { reader in
            SwiftUI.LazyVStack(spacing: 0) {
            SwiftUI.ForEach(Array(tracks.enumerated()), id: \.element.id) { index, track in
                NativeMacHoverRow { hovered in row(track, index: index, isHovered: hovered) }.id(track.id)
                if index < tracks.count - 1 {
                    SwiftUI.Divider().padding(.leading, numbered ? 72 : 90).opacity(0.6)
                }
            }
        }
        .onChange(of: focusedRow) { _, next in
            if let next { selected = next; reader.scrollTo(next) }
        }
        .onChange(of: tracks.map(\.id)) { _, ids in
            if let selected, !ids.contains(selected) { self.selected = nil }
            if let focusedRow, !ids.contains(focusedRow) { self.focusedRow = nil }
        }
        }
    }

    private func play(_ track: GoosicTrack) {
        model.launch(track, in: tracks, from: LaunchSurface(page: source?.key), source: source)
    }

    private func row(_ track: GoosicTrack, index: Int, isHovered: Bool) -> some SwiftUI.View {
        let playing = model.currentTrack?.videoID == track.videoID
        let liked = model.rating(of: track) == .liked
        return SwiftUI.HStack(spacing: 12) {
            // The gutter: a liked song's heart, or on hover the way to like it.
            SwiftUI.Button { model.toggleLike(track) } label: {
                SwiftUI.Image(systemName: liked ? "heart.fill" : "heart")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(liked ? SwiftUI.Color.goosicAccent : SwiftUI.Color.secondary)
                    .frame(width: 18, height: 18)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .opacity(liked || ((isHovered || focusedRow == track.id) && model.activeAccount != nil) ? 1 : 0)
            .allowsHitTesting(liked || isHovered || focusedRow == track.id)
            .accessibilityHidden(!(liked || isHovered || focusedRow == track.id))
            .accessibilityLabel(liked ? "Remove \(track.title) from Liked Music" : "Like \(track.title)")
            .disabled(model.activeAccount == nil)
            .help(liked ? "Remove from Liked Music" : "Like")

            leading(track, index: index, playing: playing, hovered: isHovered)

            SwiftUI.VStack(alignment: .leading, spacing: 2) {
                SwiftUI.HStack(spacing: 5) {
                    SwiftUI.Text(track.title)
                        .lineLimit(1)
                        .foregroundStyle(playing ? SwiftUI.Color.goosicAccent : SwiftUI.Color.primary)
                    if track.explicit {
                        SwiftUI.Image(systemName: "e.square.fill")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                            .accessibilityLabel("Explicit")
                    }
                }
                SwiftUI.Text(showsAlbum || numbered ? (track.artist.isEmpty ? track.secondaryText : track.artist) : track.secondaryText)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            if showsAlbum {
                SwiftUI.Text(track.album)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }

            SwiftUI.Text(track.duration)
                .font(.callout.monospacedDigit())
                .foregroundStyle(.secondary)
                .frame(minWidth: 44, alignment: .trailing)

            SwiftUI.Menu {
                NativeMacTrackMenuItems(
                    track: track, model: model, context: tracks, source: source, container: container
                )
                reorderItems(track)
            } label: {
                SwiftUI.Image(systemName: "ellipsis")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(isHovered || selected == track.id ? SwiftUI.Color.goosicAccent : SwiftUI.Color.secondary)
                    .frame(width: 26, height: 26)
                    .contentShape(Rectangle())
            }
            .menuStyle(.button)
            .buttonStyle(.plain)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("More")
            .accessibilityLabel("More actions for \(track.title)")
        }
        .padding(.horizontal, 8)
        .padding(.vertical, numbered ? 10 : 6)
        .background(
            SwiftUI.RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(SwiftUI.Color.primary.opacity(selected == track.id ? 0.1 : (isHovered ? 0.05 : 0)))
        )
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { play(track) }
        .onTapGesture { selected = track.id; focusedRow = track.id }
        .focusable()
        .focused($focusedRow, equals: track.id)
        .onMoveCommand { direction in
            let step = direction == .up ? -1 : direction == .down ? 1 : 0
            guard step != 0 else { return }
            let next = min(max(index + step, 0), tracks.count - 1)
            selected = tracks[next].id
            focusedRow = selected
        }
        .onKeyPress(.return) { play(track); return .handled }
        .contextMenu {
            NativeMacTrackMenuItems(
                track: track, model: model, context: tracks, source: source, container: container
            )
            reorderItems(track)
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityAddTraits(selected == track.id ? .isSelected : [])
        .accessibilityValue(playing ? (model.isPaused ? "Current track, paused" : "Playing") : "")
        .accessibilityAction { play(track) }
        .modifier(NativeMacRefusedRow(refused: model.isRefused(track)))
    }

    /// The number or the art, which becomes a play button under the pointer and a speaker for
    /// the song playing now.
    @SwiftUI.ViewBuilder
    private func leading(_ track: GoosicTrack, index: Int, playing: Bool, hovered: Bool) -> some SwiftUI.View {
        let button = SwiftUI.Button { play(track) } label: {
            SwiftUI.Image(systemName: "play.fill")
                .font(.system(size: 13))
                .foregroundStyle(numbered ? SwiftUI.Color.goosicAccent : SwiftUI.Color.white)
                .frame(width: 30, height: 30)
                .contentShape(Rectangle())
        }
        .buttonStyle(NativeMacPlayerButtonStyle())
        .help("Play")
        if numbered {
            SwiftUI.ZStack {
                if hovered && !playing {
                    button
                } else if playing {
                    SwiftUI.Image(systemName: model.isPaused ? "speaker.fill" : "speaker.wave.2.fill")
                        .font(.caption)
                        .foregroundStyle(SwiftUI.Color.goosicAccent)
                } else {
                    SwiftUI.Text("\(index + 1)")
                        .font(.callout.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
            }
            .frame(width: 28)
        } else {
            NativeMacArtwork(url: track.thumbnail, width: 40, height: 40, cornerRadius: 5)
                .overlay {
                    if hovered || playing {
                        SwiftUI.RoundedRectangle(cornerRadius: 5).fill(.black.opacity(0.35))
                        if hovered && !playing {
                            button
                        } else {
                            SwiftUI.Image(systemName: model.isPaused ? "speaker.fill" : "speaker.wave.2.fill")
                                .modifier(NativeMacSymbolTransition(symbol: model.isPaused ? "speaker.fill" : "speaker.wave.2.fill"))
                                .font(.caption)
                                .foregroundStyle(.white)
                        }
                    }
                }
        }
    }

    private func reorderItems(_ track: GoosicTrack) -> some SwiftUI.View {
        reorderButtons(track).labelStyle(.titleAndIcon)
    }

    @SwiftUI.ViewBuilder
    private func reorderButtons(_ track: GoosicTrack) -> some SwiftUI.View {
        if canReorder, let container {
            SwiftUI.Divider()
            SwiftUI.Button("Move Up", systemImage: "arrow.up") { model.move(track, in: container, up: true) }
                .disabled(track.id == tracks.first?.id)
            SwiftUI.Button("Move Down", systemImage: "arrow.down") { model.move(track, in: container, up: false) }
                .disabled(track.id == tracks.last?.id)
        }
    }
}

/// Dims a song the official player refused this session and says why, as the Windows shell
/// does. The row stays listed and can still be chosen: the page may play it another time.
struct NativeMacRefusedRow: SwiftUI.ViewModifier {
    let refused: Bool

    func body(content: Content) -> some SwiftUI.View {
        if refused {
            content
                .opacity(0.45)
                .help("This track isn\u{2019}t available to play")
                .accessibilityHint("Unavailable. This track isn\u{2019}t available to play.")
        } else {
            content
        }
    }
}

/// A row that keeps whether the pointer is over it to itself, and holds it still while its page
/// scrolls.
///
/// A resting pointer hovers each row that slides under it, which during a scroll is every row
/// in turn. Held by the list, one hovered index redrew the list and every row on screen each
/// time; held per row, each change still cost most of a frame, and a 1,500-song playlist
/// scrolled under the pointer missed more than half its frames. Hover shows controls for
/// the row under a still pointer, so while the page moves the row lets go, and the row the
/// pointer rests on when it stops takes it up.
private struct NativeMacHoverRow<Content: SwiftUI.View>: SwiftUI.View {
    @SwiftUI.Environment(\.nativeMacScrolling) private var scrolling
    @SwiftUI.State private var hovered = false
    /// Where the pointer is, kept outside SwiftUI's state so that following it costs nothing.
    @SwiftUI.State private var pointer = NativeMacPointerInside()
    @SwiftUI.ViewBuilder let content: (Bool) -> Content

    var body: some SwiftUI.View {
        content(hovered)
            .onHover { inside in
                pointer.inside = inside
                if !scrolling, hovered != inside { hovered = inside }
            }
            .onChange(of: scrolling) { _, now in
                let next = !now && pointer.inside
                if hovered != next { hovered = next }
            }
    }
}

private final class NativeMacPointerInside {
    var inside = false
}

/// Tells the rows of a page whether it is scrolling. macOS 14 cannot say, and its rows follow
/// the pointer throughout, as before.
private struct NativeMacScrollActivity: SwiftUI.ViewModifier {
    @SwiftUI.State private var scrolling = false

    func body(content: Content) -> some SwiftUI.View {
        if #available(macOS 15.0, *) {
            content
                .onScrollPhaseChange { _, phase in
                    if scrolling != phase.isScrolling { scrolling = phase.isScrolling }
                }
                .environment(\.nativeMacScrolling, scrolling)
        } else {
            content
        }
    }
}

private struct NativeMacScrollingKey: SwiftUI.EnvironmentKey {
    static let defaultValue = false
}

extension SwiftUI.EnvironmentValues {
    @Entry var catalogCoveredByPlayer = false

    /// The page around this view is being scrolled, by the listener or by its momentum.
    var nativeMacScrolling: Bool {
        get { self[NativeMacScrollingKey.self] }
        set { self[NativeMacScrollingKey.self] = newValue }
    }
}

private struct NativeMacCatalogCard: SwiftUI.View {
    @SwiftUI.Environment(\.goosicReduceMotion) private var reduceMotion
    @SwiftUI.Environment(\.nativeMacScrolling) private var scrolling
    @SwiftUI.State private var hovering = false
    let card: GoosicCard
    let model: GoosicAppModel
    let playbackContext: [GoosicTrack]
    var inLibrary = false

    /// Music videos and episodes are drawn wide, in their own shape.
    private var isWide: Bool {
        if case .play(let track) = card.action { return track.isVideo }
        return false
    }

    private var artWidth: CGFloat { isWide ? 280 : 158 }

    var body: some SwiftUI.View {
        SwiftUI.Button(action: activate) {
            SwiftUI.VStack(alignment: card.isArtist ? .center : .leading, spacing: 6) {
                NativeMacArtwork(url: card.thumbnail, width: artWidth, height: 158, round: card.isArtist)
                    .overlay(alignment: .bottomTrailing) {
                        if hovering && card.action != nil && !card.isArtist {
                            SwiftUI.Image(systemName: actionIcon)
                                .font(.title3.weight(.semibold))
                                .frame(width: 36, height: 36)
                                .background(.regularMaterial, in: Circle())
                                .padding(8)
                                .transition(.opacity)
                                .accessibilityHidden(true)
                        }
                    }
                SwiftUI.Text(card.title)
                    .font(.subheadline)
                    .lineLimit(1)
                SwiftUI.Text(card.subtitle)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            .frame(width: artWidth, alignment: card.isArtist ? .center : .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(NativeMacPlayerButtonStyle())
        .disabled(card.action == nil)
        .contextMenu {
            switch card.action {
            case .play(let track):
                NativeMacTrackMenuItems(track: track, model: model, context: playbackContext)
            case .show(let entity):
                SwiftUI.Group {
                    SwiftUI.Button("Open", systemImage: "arrow.right.circle") { model.show(entity) }
                    entityActions(entity)
                    if let url = NativeMacLinks.url(for: entity) {
                        SwiftUI.Divider()
                        SwiftUI.Button("Copy Link", systemImage: "link") { NativeMacLinks.copy(url) }
                    }
                }
                .labelStyle(.titleAndIcon)
            case .none:
                SwiftUI.EmptyView()
            }
        }
        // As with track rows, a card does not follow a pointer the page is sliding beneath it.
        .onHover { inside in if !scrolling, hovering != inside { hovering = inside } }
        .onChange(of: scrolling) { _, now in if now, hovering { hovering = false } }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: hovering)
        .modifier(CatalogTitleHelp(title: card.title))
        .accessibilityElement(children: .combine)
    }

    @SwiftUI.ViewBuilder
    private func entityActions(_ entity: GoosicEntityReference) -> some SwiftUI.View {
        if model.activeAccount != nil {
            switch entity {
            case .playlist(let id) where !entity.isLikedMusic &&
                (model.ownedPlaylist(for: entity) == nil || model.isSaved(playlist: id)):
                let saved = inLibrary || model.isSaved(playlist: id)
                SwiftUI.Button(saved ? "Remove from Library" : "Save to Library",
                               systemImage: saved ? "minus.circle" : "plus.circle") {
                    model.setSaved(!saved, playlist: id, title: card.title)
                }
            case .artist(let id):
                let subscribed = model.isSubscribed(to: id)
                SwiftUI.Button(subscribed ? "Unsubscribe" : "Subscribe",
                               systemImage: subscribed ? "person.badge.minus" : "person.badge.plus") {
                    model.setSubscribed(!subscribed, to: id, name: card.title)
                }
            default:
                SwiftUI.EmptyView()
            }
        }
    }

    private var actionIcon: String {
        if case .play = card.action { return "play.fill" }
        return "chevron.right"
    }

    private func activate() {
        switch card.action {
        case .show(let entity): model.show(entity)
        case .play(let track): model.launch(track, in: [track], from: .shelf)
        case .none: break
        }
    }
}

private struct NativeMacArtwork: SwiftUI.View {
    let url: String?
    let width: CGFloat
    let height: CGFloat
    /// Artists are round, in cards and in rows.
    var round = false
    var cornerRadius: CGFloat = 8

    var body: some SwiftUI.View {
        NativeMacCachedImage(url: url, maxPixels: Int(max(width, height) * 2)) { image in
            if let image {
                image.resizable().scaledToFill()
            } else {
                SwiftUI.ZStack {
                    SwiftUI.Color.goosicAccent.opacity(0.14)
                    SwiftUI.Image(systemName: round ? "music.mic" : "music.note")
                        .foregroundStyle(.secondary)
                }
            }
        }
        .frame(width: width, height: height)
        .clipShape(SwiftUI.RoundedRectangle(cornerRadius: round ? min(width, height) / 2 : cornerRadius, style: .continuous))
    }

    private var validatedURL: URL? {
        guard let url, let value = URL(string: url), ArtworkCache.isAllowed(value) else { return nil }
        return value
    }
}

/// Menu entries for a track, shared by catalog cards, track rows, the queue, and the player's
/// More button, so a song offers the same actions wherever it appears.
struct NativeMacTrackMenuItems: SwiftUI.View {
    let track: GoosicTrack
    let model: GoosicAppModel
    var context: [GoosicTrack] = []
    var includePlay = true
    var source: QueueSource? = nil
    /// The playlist the row is shown in, when it can be taken out of it.
    var container: GoosicEntityReference? = nil
    /// The row's position in the queue, when the menu belongs to a queue row.
    var queueIndex: Int? = nil
    /// Runs after Go to Artist or Go to Album, for a menu outside the main window -- the mini
    /// player's brings the main window forward so the page is seen.
    var onNavigate: (() -> Void)? = nil

    /// Opens a page from the menu. The full player covers the page it would open, so it slides
    /// away first, as Music's does.
    private func go(to entity: GoosicEntityReference) {
        model.setFullPlayerOpen(false)
        model.show(entity)
        onNavigate?()
    }

    // Menus are built from their own content, so the icon style is set here rather than
    // inherited from the window; without it macOS drops every menu icon.
    var body: some SwiftUI.View {
        SwiftUI.Group { items }.labelStyle(.titleAndIcon)
    }

    @SwiftUI.ViewBuilder
    private var items: some SwiftUI.View {
        if includePlay {
            SwiftUI.Button("Play", systemImage: "play.fill") {
                model.launch(track, in: context,
                             from: context.isEmpty ? .shelf : LaunchSurface(page: source?.key),
                             source: source)
            }
        }
        if queueIndex == nil {
            SwiftUI.Button("Play Next", systemImage: "text.line.first.and.arrowtriangle.forward") {
                model.playNext(track)
            }
            SwiftUI.Button("Add to Queue", systemImage: "text.append") { model.addToQueue(track) }
        }
        SwiftUI.Button("Start Radio", systemImage: "dot.radiowaves.left.and.right") { model.startRadio(from: track) }
        if let queueIndex, queueIndex != model.queue.currentIndex {
            SwiftUI.Button("Remove from Queue", systemImage: "minus.circle") {
                model.removeFromQueue(at: queueIndex)
            }
        }
        if model.activeAccount != nil {
            SwiftUI.Divider()
            let rating = model.rating(of: track)
            SwiftUI.Button(rating == .liked ? "Remove from Liked Music" : "Like",
                           systemImage: rating == .liked ? "heart.slash" : "heart") {
                model.toggleLike(track)
            }
            SwiftUI.Button(rating == .disliked ? "Remove Dislike" : "Dislike",
                           systemImage: "hand.thumbsdown") {
                model.toggleDislike(track)
            }
        }
        // Both stay in the menu whenever the song names an artist or album, and are only dimmed
        // when the catalog gave no link, so the menu keeps its shape from song to song.
        if !track.artist.isEmpty || !track.album.isEmpty || track.artistID != nil || track.albumID != nil {
            SwiftUI.Divider()
            SwiftUI.Button("Go to Artist", systemImage: "music.mic") {
                if let id = track.artistID { go(to: .artist(id)) }
            }
            .disabled(track.artistID == nil)
            SwiftUI.Button("Go to Album", systemImage: "square.stack") {
                if let id = track.albumID { go(to: .album(id)) }
            }
            .disabled(track.albumID == nil)
        }
        if model.activeAccount != nil {
            SwiftUI.Divider()
            NativeMacAddToPlaylistMenu(
                track: track,
                playlists: model.userPlaylists,
                state: model.userPlaylistsState,
                model: model
            )
            .equatable()
            if let container, model.canRemove(from: container) {
                SwiftUI.Button(
                    container.isLikedMusic ? "Remove from Liked Music" : "Remove from Playlist",
                    systemImage: "trash"
                ) {
                    model.remove(track, from: container)
                }
            }
        }
        SwiftUI.Divider()
        SwiftUI.Button("Copy Link", systemImage: "link") { NativeMacLinks.copy(NativeMacLinks.url(for: track)) }
    }
}

/// The destinations a track can be added to.
///
/// The list is loaded the first time the submenu opens and kept, so a playlist made here appears
/// at once, and Try Again re-reads it.
///
/// Its inputs are values and it is compared on them alone. Every view that hosts a song menu
/// observes the whole app model, which republishes several times a second while music plays;
/// without the comparison each of those rebuilt this submenu, and macOS redrew the open submenu
/// under the pointer until a playlist could only be chosen between two flashes.
private struct NativeMacAddToPlaylistMenu: SwiftUI.View, Equatable {
    let track: GoosicTrack
    let playlists: [PersonalPlaylistSummary]
    let state: CatalogContinuationState
    let model: GoosicAppModel

    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.track.id == rhs.track.id && lhs.playlists == rhs.playlists && lhs.state == rhs.state
    }

    // Menus are built from their own content, so the icon style is set here rather than
    // inherited from the window; without it macOS drops every menu icon.
    var body: some SwiftUI.View {
        SwiftUI.Group { items }.labelStyle(.titleAndIcon)
    }

    @SwiftUI.ViewBuilder
    private var items: some SwiftUI.View {
        SwiftUI.Menu("Add to Playlist", systemImage: "text.badge.plus") {
            SwiftUI.Button("New Playlist…", systemImage: "plus") {
                model.beginNewPlaylist(for: track)
            }
            switch state {
            case .loading:
                SwiftUI.Text("Loading your playlists…")
            case .failed(let message):
                SwiftUI.Text(message)
                SwiftUI.Button("Try Again", systemImage: "arrow.clockwise") { model.loadUserPlaylists(force: true) }
            case .idle:
                if !playlists.isEmpty { SwiftUI.Divider() }
                SwiftUI.ForEach(playlists) { playlist in
                    SwiftUI.Button(playlist.title, systemImage: "music.note.list") {
                        model.addTrackToPlaylist(track, playlist: playlist)
                    }
                }
            }
        }
        .onAppear { model.loadUserPlaylists() }
    }
}

/// Public YouTube Music links for the clipboard. These carry an identifier and nothing else:
/// no account, no cookie, no media URL.
enum NativeMacLinks {
    static func url(for track: GoosicTrack) -> URL {
        var components = URLComponents(string: "https://music.youtube.com/watch")!
        components.queryItems = [URLQueryItem(name: "v", value: track.videoID)]
        return components.url!
    }

    /// `nil` for a category, whose id is Goosic's own packing and names no public page.
    static func url(for entity: GoosicEntityReference) -> URL? {
        switch entity {
        case .album(let id), .artist(let id):
            var components = URLComponents(string: "https://music.youtube.com/browse/")!
            components.path = "/browse/" + id
            return components.url
        case .playlist(let id):
            var components = URLComponents(string: "https://music.youtube.com/playlist")!
            components.queryItems = [URLQueryItem(name: "list", value: id)]
            return components.url
        case .category:
            return nil
        }
    }


    static func copy(_ url: URL) {
        let pasteboard = NSPasteboard.general
        pasteboard.clearContents()
        pasteboard.setString(url.absoluteString, forType: .string)
    }
}


/// The shape of a page, drawn before its content arrives.
///
/// A spinner on a blank page says only that something is happening. It gives the eye nothing to
/// settle on, and when the content lands it lands all at once, in a layout that shares nothing
/// with what was there a moment ago — so every load reads as a jump. Blocks in the positions the
/// real rows and cards will occupy answer the question the spinner does not: what is coming, and
/// roughly how much of it.
///
/// Deliberately still. A shimmer here would animate several dozen layers behind whatever the user
/// is actually listening to, and `accessibilityReduceMotion` would have to turn it off again for
/// the people most likely to be bothered by it — so the placeholder simply holds its place.
struct NativeMacCatalogSkeleton: SwiftUI.View {
    enum Shape {
        /// A playlist or album: one column of rows.
        case tracks
        /// Home, Explore, a library section: titled shelves of artwork.
        case shelves
        case collection
        case grid
    }

    let rows: Shape

    var body: some SwiftUI.View {
        SwiftUI.VStack(alignment: .leading, spacing: rows == .tracks ? 10 : 26) {
            switch rows {
            case .tracks:
                SwiftUI.ForEach(0..<8, id: \.self) { _ in trackRow }
            case .shelves:
                SwiftUI.ForEach(0..<2, id: \.self) { _ in shelf }
            case .collection:
                SwiftUI.ViewThatFits(in: .horizontal) {
                    SwiftUI.HStack(alignment: .bottom, spacing: 34) {
                        block(width: 270, height: 270, radius: 10)
                        collectionMetadata.frame(minWidth: 280)
                    }
                    SwiftUI.VStack(alignment: .leading, spacing: 20) {
                        block(width: 158, height: 158, radius: 10)
                        collectionMetadata
                    }
                }
                SwiftUI.ForEach(0..<8, id: \.self) { _ in trackRow }
            case .grid:
                SwiftUI.LazyVGrid(columns: [SwiftUI.GridItem(.adaptive(minimum: 158, maximum: 190), spacing: 18)], spacing: 22) {
                    SwiftUI.ForEach(0..<12, id: \.self) { _ in card }
                }
            }
        }
        .padding(.top, 6)
        // One label for the whole placeholder: a screen reader announcing forty blocks
        // individually is worse than the spinner this replaces.
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Loading")
    }

    private var collectionMetadata: some SwiftUI.View {
        SwiftUI.VStack(alignment: .leading, spacing: 12) {
            block(width: 220, height: 32, radius: 4)
            block(width: 140, height: 18, radius: 3)
            block(width: 180, height: 14, radius: 3)
            block(width: 196, height: 34, radius: 17).padding(.top, 18)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var card: some SwiftUI.View {
        SwiftUI.VStack(alignment: .leading, spacing: 6) {
            block(width: 158, height: 158, radius: 8)
            block(width: 120, height: 13, radius: 3)
            block(width: 80, height: 11, radius: 3)
        }
    }

    private var trackRow: some SwiftUI.View {
        SwiftUI.HStack(spacing: 10) {
            block(width: 38, height: 38, radius: 6)
            SwiftUI.VStack(alignment: .leading, spacing: 6) {
                block(width: 220, height: 11, radius: 3)
                block(width: 140, height: 9, radius: 3)
            }
            SwiftUI.Spacer()
        }
    }

    private var shelf: some SwiftUI.View {
        SwiftUI.VStack(alignment: .leading, spacing: 12) {
            block(width: 170, height: 15, radius: 4)
            SwiftUI.HStack(alignment: .top, spacing: 16) {
                SwiftUI.ForEach(0..<6, id: \.self) { _ in
                    SwiftUI.VStack(alignment: .leading, spacing: 8) {
                        block(width: 150, height: 150, radius: 10)
                        block(width: 120, height: 11, radius: 3)
                        block(width: 80, height: 9, radius: 3)
                    }
                }
            }
            // The real shelf scrolls sideways off the page; clipping keeps the placeholder from
            // widening the window it is standing in for.
            .frame(maxWidth: .infinity, alignment: .leading)
            .clipped()
        }
    }

    private func block(width: CGFloat, height: CGFloat, radius: CGFloat) -> some SwiftUI.View {
        SwiftUI.RoundedRectangle(cornerRadius: radius, style: .continuous)
            .fill(.quaternary)
            .frame(width: width, height: height)
    }
}
#endif
