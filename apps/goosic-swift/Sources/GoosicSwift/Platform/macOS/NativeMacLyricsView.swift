#if os(macOS)
import AppKit
import SwiftUI

/// Both listening presentations keep lyric navigation, readability and following in step.
struct NativeMacLyricsView: View {
    @ObservedObject var store: NativeMacModelStore
    /// Shared presentation clock and active-line follower. Only line, rest, running-state,
    /// document, and seek changes publish here, so intermediate bridge samples never redraw
    /// the whole lyric list.
    @ObservedObject var clock: LyricsClock
    let immersive: Bool
    /// False while covered (such as the side-panel inspector behind the full player) so
    /// hidden presentations pause their display timers and ignore scroll events.
    var isVisible = true

    @Environment(\.colorSchemeContrast) private var contrast

    private var model: GoosicAppModel { store.model }
    /// Horizontal bleed around the immersive column so glow, hover pills, and `TextRenderer`
    /// display padding (`fontSize * 0.4`) never touch the viewport clip or fade mask.
    fileprivate static let bleed: CGFloat = 32
    private var fontSize: CGFloat { immersive ? 48 : 25 }

    var body: some View {
        if let lyrics = model.lyrics {
            if lyrics.synced {
                NativeMacSyncedLyricsColumn(
                    store: store,
                    clock: clock,
                    lyrics: lyrics,
                    immersive: immersive,
                    isVisible: isVisible
                )
                .id(clock.documentRevision)
            } else {
                unsyncedBody(lyrics)
                    .id(clock.documentRevision)
            }
        } else {
            placeholderBody
        }
    }

    // MARK: - Placeholder

    @ViewBuilder
    private var placeholderBody: some View {
        Group {
            if model.isLoadingLyrics {
                VStack(spacing: 12) {
                    ProgressView()
                        .controlSize(.regular)
                    Text(model.lyricsStatus)
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }
                .padding(24)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ContentUnavailableView {
                    Label("Lyrics", systemImage: "quote.bubble")
                } description: {
                    Text(model.lyricsStatus)
                } actions: {
                    if model.lyricsFailed {
                        Button("Try Again") { model.retryLyrics() }
                            .buttonStyle(.bordered)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .contentShape(Rectangle())
        .contextMenu {
            if model.currentTrack != nil {
                Button("Import Timed Lyrics…") { NativeMacLyricsImport.open(model: model) }
            }
        }
    }

    // MARK: - Unsynced lyrics

    private func unsyncedBody(_ lyrics: GoosicLyrics) -> some View {
        ScrollView(showsIndicators: false) {
            VStack(alignment: .leading, spacing: immersive ? 28 : 18) {
                ForEach(Array(lyrics.lines.enumerated()), id: \.offset) { _, line in
                    let empty = line.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    Text(empty ? " " : line.text)
                        .font(.system(size: fontSize, weight: .bold, design: immersive ? .default : .rounded))
                        .foregroundStyle(Color.primary.opacity(0.85))
                        .multilineTextAlignment(.leading)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .padding(.horizontal, immersive ? Self.bleed : 18)
            .padding(.top, immersive ? 96 : 24)
            .padding(.bottom, immersive ? 96 : 48)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .mask { NativeMacLyricsFadeMask(immersive: immersive, increasedContrast: contrast == .increased) }
        .padding(.horizontal, immersive ? -Self.bleed : 0)
        .contextMenu {
            Button("Import Timed Lyrics…") { NativeMacLyricsImport.open(model: model) }
        }
    }
}

private struct NativeMacLyricsFadeMask: View {
    let immersive: Bool
    let increasedContrast: Bool

    var body: some View {
        if increasedContrast {
            Rectangle()
        } else {
            // The full player's column fills the window, so its fade is Music's: short under
            // the title-bar controls, long and gradual toward the bottom edge, where coming
            // lines thin out rather than stop.
            LinearGradient(stops: immersive ? [
                .init(color: .clear, location: 0),
                .init(color: .black, location: 0.16),
                .init(color: .black, location: 0.58),
                .init(color: .black.opacity(0.35), location: 0.82),
                .init(color: .clear, location: 1)
            ] : [
                .init(color: .clear, location: 0),
                .init(color: .black, location: 0.1),
                .init(color: .black, location: 0.86),
                .init(color: .clear, location: 1)
            ], startPoint: .top, endPoint: .bottom)
        }
    }
}

/// Synced lyrics presentation keyed per `documentRevision`, so every new song or imported
/// lyrics document starts with fresh layout measurements and scroll state without racing
/// `.onGeometryChange` against `.onChange` resets.
private struct NativeMacSyncedLyricsColumn: View {
    @ObservedObject var store: NativeMacModelStore
    @ObservedObject var clock: LyricsClock
    let lyrics: GoosicLyrics
    let immersive: Bool
    let isVisible: Bool

    @Environment(\.goosicReduceMotion) private var reduceMotion
    @Environment(\.colorSchemeContrast) private var contrast
    @State private var followsPlayback = true
    @State private var displayOffset: CGFloat = 0
    @State private var shouldAnimateScroll = false
    @State private var moveTogether = true
    @State private var leader = 0
    @State private var viewportSize: CGSize = .zero
    @State private var hasPositioned = false
    @State private var rows = RowBox()
    @State private var hoveredLine: Int?
    @FocusState private var focusedLine: Int?

    private var model: GoosicAppModel { store.model }
    private var viewport: CGFloat { viewportSize.height }
    private var rowSpacing: CGFloat { immersive ? 40 : 22 }
    private var canSeek: Bool {
        model.isSeekable && model.serviceConnected && !model.accountOperationInProgress
            && model.playbackTransition == .idle
    }

    var body: some View {
        let items = rowItems(for: lyrics)
        let currentAnchor = anchorRow(in: items, lyrics: lyrics)
        let spacing = rowSpacing
        let _ = clock.seekRevision
        return GeometryReader { proxy in
            let height = proxy.size.height
            let pad = padding(for: height)
            ZStack(alignment: .topLeading) {
                VStack(alignment: .leading, spacing: spacing) {
                    ForEach(items) { item in
                        placed(
                            item, totalCount: items.count, spacing: spacing,
                            lyrics: lyrics, currentAnchor: currentAnchor,
                            viewport: height, topPad: pad.top
                        )
                    }
                }
                // SwiftUI's `TextRenderer.displayPadding` widens `Text`'s line-break box by
                // `fontSize * 0.4` on the trailing edge; reserving that extra room keeps lines
                // wrapped inside the column rather than reaching the right clip edge.
                .padding(.leading, immersive ? NativeMacLyricsView.bleed : 18)
                .padding(
                    .trailing,
                    (immersive ? NativeMacLyricsView.bleed : 18) + ceil(fontSize * 0.45)
                )
                .padding(.top, pad.top)
                .padding(.bottom, pad.bottom)
                .frame(width: proxy.size.width, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
            }
            .frame(width: proxy.size.width, height: height, alignment: .topLeading)
            .clipped()
            .onGeometryChange(for: CGSize.self) { $0.size } action: { newSize in
                viewportSize = newSize
                guard newSize.height > 0 else { return }
                if followsPlayback {
                    snapToAnchor(currentAnchor, viewport: newSize.height)
                } else {
                    setOffsetImmediate(min(max(displayOffset, 0), maxScrollOffset(viewport: newSize.height)))
                }
            }
        }
        .mask { NativeMacLyricsFadeMask(immersive: immersive, increasedContrast: contrast == .increased) }
        // The column clips at its edges and the immersive column has no side padding of its own,
        // so swelling dots, held-letter glow and the pointer highlight were cut off on the left.
        // Widening after the mask preserves that room without clipping the sides again.
        .padding(.horizontal, immersive ? -NativeMacLyricsView.bleed : 0)
        .contextMenu {
            Button("Import Timed Lyrics…") { NativeMacLyricsImport.open(model: model) }
        }
        .overlay(alignment: .bottomTrailing) {
            if !followsPlayback {
                Button("Resume lyrics", systemImage: "arrow.down.to.line") {
                    followsPlayback = true
                    moveToAnchor(currentAnchor, together: true, animated: true)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .padding(12)
            }
        }
        .background(
            NativeMacScrollInteractionObserver(
                isEnabled: isVisible,
                followsPlayback: followsPlayback
            ) { deltaY in
                let maxOffset = maxScrollOffset(viewport: viewport)
                followsPlayback = false
                moveTogether = true
                setOffsetImmediate(min(max(displayOffset - deltaY, 0), maxOffset))
            }
        )
        .onChange(of: currentAnchor) { _, next in
            guard followsPlayback else { return }
            moveToAnchor(next, together: false, animated: true)
        }
        .onChange(of: isVisible) { _, visible in
            if visible, followsPlayback, viewport > 0 {
                snapToAnchor(currentAnchor, viewport: viewport)
            }
        }
        .onChange(of: canSeek) { _, seekable in
            if !seekable { hoveredLine = nil }
        }
        .onChange(of: focusedLine) { _, focused in
            guard let focused,
                  let item = items.first(where: { $0.id == .line(focused) }),
                  rows.layout.frames.indices.contains(item.order),
                  let frame = rows.layout.frames[item.order],
                  viewport > 0
            else { return }
            let pad = padding(for: viewport)
            let top = pad.top + CGFloat(frame.minY) - displayOffset
            let bottom = top + CGFloat(frame.height)
            if top < viewport * 0.12 || bottom > viewport * 0.88,
               let target = targetOffset(forOrder: item.order, viewport: viewport) {
                followsPlayback = false
                moveTogether = true
                if reduceMotion {
                    setOffsetImmediate(target)
                } else {
                    shouldAnimateScroll = true
                    displayOffset = target
                }
            }
        }
    }

    private func setOffsetImmediate(_ offset: CGFloat) {
        shouldAnimateScroll = false
        var still = Transaction()
        still.disablesAnimations = true
        withTransaction(still) {
            displayOffset = offset
        }
    }

    // MARK: - Row identity, layout & spring positioning

    private enum RowID: Hashable {
        case intro
        case line(Int)
        case gap(Int)
    }

    private struct AnchorTarget: Equatable {
        let id: RowID
        let order: Int
    }

    private struct RowItem: Identifiable {
        let id: RowID
        let order: Int
        let kind: Kind

        enum Kind {
            case intro(LyricsTiming.Interlude)
            case line(index: Int, line: GoosicLyricsLine)
            case gap(after: Int, interlude: LyricsTiming.Interlude)
        }
    }

    /// The full player's size matches Music's full-screen lyrics, about 1.6 times the panel's.
    private var fontSize: CGFloat { immersive ? 48 : 25 }

    /// Where the row being followed sits in the viewport, as a fraction of its height.
    private static let anchor: CGFloat = 0.36
    /// One row's motion, measured from a recording of Music on November 16, 2026: a critically
    /// damped spring that is halfway in about a tenth of a second and settled in a third.
    private static let rowSpring = Animation.spring(response: 0.4, dampingFraction: 1)
    /// How long each row below the leader waits after the one above, from the same recording.
    private static let rowDelay = 0.05

    /// Intrinsic row heights and static cumulative positions, kept outside `@State` value
    /// observation so geometry updates never trigger redundant view-tree diffs.
    @MainActor
    private final class RowBox {
        var layout = LyricsColumnLayout()
        func reset() { layout.reset() }
    }

    private func rowItems(for lyrics: GoosicLyrics) -> [RowItem] {
        var items: [RowItem] = []
        items.reserveCapacity(lyrics.lines.count + 4)
        var order = 0
        if let intro = LyricsTiming.interlude(lines: lyrics.lines, synced: true, index: nil) {
            items.append(RowItem(id: .intro, order: order, kind: .intro(intro)))
            order += 1
        }
        for (index, line) in lyrics.lines.enumerated() {
            items.append(RowItem(id: .line(index), order: order, kind: .line(index: index, line: line)))
            order += 1
            if let gap = LyricsTiming.interlude(lines: lyrics.lines, synced: true, after: index) {
                items.append(RowItem(id: .gap(index), order: order, kind: .gap(after: index, interlude: gap)))
                order += 1
            }
        }
        return items
    }

    /// The row the column follows: the dots while an interlude plays, otherwise the active line,
    /// or the first row before the first line when there is no introduction interlude.
    private func anchorRow(in items: [RowItem], lyrics: GoosicLyrics) -> AnchorTarget? {
        guard !items.isEmpty else { return nil }
        let wanted: RowID
        if let index = clock.activeIndex {
            if clock.resting,
               LyricsTiming.interlude(lines: lyrics.lines, synced: true, after: index) != nil {
                wanted = .gap(index)
            } else {
                wanted = .line(index)
            }
        } else {
            wanted = items[0].id
        }
        guard let item = items.first(where: { $0.id == wanted }) else {
            return AnchorTarget(id: items[0].id, order: items[0].order)
        }
        return AnchorTarget(id: item.id, order: item.order)
    }

    private func padding(for height: CGFloat) -> (top: CGFloat, bottom: CGFloat) {
        let pad = LyricsColumnLayout.padding(
            for: Double(height), immersive: immersive, anchor: Double(Self.anchor)
        )
        return (CGFloat(pad.top), CGFloat(pad.bottom))
    }

    private func maxScrollOffset(viewport height: CGFloat) -> CGFloat {
        CGFloat(rows.layout.maxScrollOffset(
            viewport: Double(height), immersive: immersive, anchor: Double(Self.anchor)
        ))
    }

    private func targetOffset(forOrder order: Int, viewport height: CGFloat) -> CGFloat? {
        rows.layout.targetOffset(
            forOrder: order, viewport: Double(height),
            immersive: immersive, anchor: Double(Self.anchor)
        ).map { CGFloat($0) }
    }

    private func snapToAnchor(_ anchor: AnchorTarget?, viewport height: CGFloat) {
        guard let anchor, let target = targetOffset(forOrder: anchor.order, viewport: height)
        else { return }
        hasPositioned = true
        moveTogether = true
        leader = anchor.order
        setOffsetImmediate(target)
    }

    private func moveToAnchor(_ anchor: AnchorTarget?, together: Bool, animated: Bool) {
        guard let anchor, let target = targetOffset(forOrder: anchor.order, viewport: viewport)
        else { return }
        if !hasPositioned || !animated || !isVisible || reduceMotion {
            hasPositioned = true
            moveTogether = true
            leader = anchor.order
            setOffsetImmediate(target)
            return
        }
        guard abs(target - displayOffset) >= 0.5 else {
            leader = anchor.order
            return
        }
        let farJump = viewport > 0 && abs(target - displayOffset) > viewport * 1.5
        shouldAnimateScroll = true
        moveTogether = together || farJump
        leader = anchor.order
        displayOffset = target
    }

    private func rowAnimation(order: Int) -> Animation? {
        guard shouldAnimateScroll, !reduceMotion else { return nil }
        if moveTogether { return Self.rowSpring }
        let delay = Double(min(max(order - leader, 0), 10)) * Self.rowDelay
        return Self.rowSpring.delay(delay)
    }

    @ViewBuilder
    private func placed(
        _ item: RowItem, totalCount: Int, spacing: CGFloat,
        lyrics: GoosicLyrics, currentAnchor: AnchorTarget?,
        viewport height: CGFloat, topPad: CGFloat
    ) -> some View {
        let frame = rows.layout.frames.indices.contains(item.order)
            ? rows.layout.frames[item.order] : nil
        let isNearViewport: Bool = {
            guard height > 0, let frame else {
                if case .line(let index, _) = item.kind {
                    return abs(index - (clock.activeIndex ?? 0)) <= 12
                }
                return true
            }
            let top = topPad + CGFloat(frame.minY) - displayOffset
            let bottom = top + CGFloat(frame.height)
            return bottom > -height * 0.5 && top < height * 1.5
        }()
        let isHitVisible: Bool = {
            guard height > 0, let frame else { return true }
            let top = topPad + CGFloat(frame.minY) - displayOffset
            let bottom = top + CGFloat(frame.height)
            return bottom > 0 && top < height
        }()

        Group {
            switch item.kind {
            case .intro(let intro):
                interludeDots(intro, active: clock.activeIndex == nil)
                    .frame(maxWidth: .infinity, alignment: .leading)
            case .line(let index, let line):
                lyricLine(
                    line, index: index, order: item.order,
                    active: index == clock.activeIndex && !clock.resting,
                    synced: lyrics.synced,
                    lines: lyrics.lines,
                    allowEffects: isNearViewport)
            case .gap(let after, let gap):
                interludeDots(gap, active: clock.resting && after == clock.activeIndex)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { newHeight in
            guard newHeight > 0 else { return }
            guard rows.layout.setHeight(
                Double(newHeight), at: item.order, totalCount: totalCount, spacing: Double(spacing)
            ) else { return }
            let liveViewport = viewport > 0 ? viewport : height
            guard rows.layout.isComplete, liveViewport > 0 else { return }
            if viewportSize.height <= 0 {
                viewportSize = CGSize(width: viewportSize.width, height: liveViewport)
            }
            if !hasPositioned || !shouldAnimateScroll {
                if followsPlayback {
                    snapToAnchor(currentAnchor, viewport: liveViewport)
                } else {
                    setOffsetImmediate(min(max(displayOffset, 0), maxScrollOffset(viewport: liveViewport)))
                }
            }
        }
        .allowsHitTesting(isHitVisible)
        .offset(y: -displayOffset)
        .animation(rowAnimation(order: item.order), value: displayOffset)
    }

    // MARK: - Line rendering

    private func lyricLine(
        _ line: GoosicLyricsLine, index: Int, order: Int, active: Bool, synced: Bool,
        lines: [GoosicLyricsLine], allowEffects: Bool
    ) -> some View {
        let empty = line.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return Button {
            guard canSeek else { return }
            let wasFollowing = followsPlayback
            followsPlayback = true
            moveTogether = !wasFollowing
            model.seek(to: Double(line.atMs) / 1_000)
            if !wasFollowing {
                let target = AnchorTarget(id: .line(index), order: order)
                moveToAnchor(target, together: true, animated: true)
            }
        } label: {
            lineLabel(line, index: index, active: active, synced: synced,
                      lines: lines, allowEffects: allowEffects)
                // The line under the pointer is marked the way Music marks it.
                .background {
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .fill(Color.primary.opacity(canSeek && hoveredLine == index ? 0.08 : 0))
                        .padding(.horizontal, -10)
                        .padding(.vertical, -6)
                        .animation(.easeOut(duration: 0.15), value: hoveredLine)
                }
        }
        .buttonStyle(.plain)
        .disabled(!canSeek)
        .focused($focusedLine, equals: index)
        .onHover { hovering in
            if hovering {
                if canSeek { hoveredLine = index }
            } else if hoveredLine == index {
                hoveredLine = nil
            }
        }
        .accessibilityLabel("Play from: \(empty ? "Instrumental" : line.text)")
        .accessibilityValue(active ? "Current line" : "")
    }

    /// Redraws its content at display cadence while `live`, handing it the position to draw
    /// at in milliseconds. It only ever draws; it never advances the playback model.
    private func ticking<Content: View>(
        _ live: Bool, @ViewBuilder content: @escaping (Double) -> Content
    ) -> some View {
        // At 30 frames a second the sweep visibly stepped. Only the one line being sung, or one
        // row of dots, is ever live, so drawing it at 60 costs little.
        let running = live && isVisible && clock.isRunning
        return TimelineView(.animation(minimumInterval: 1.0 / 60, paused: !running)) { context in
            content(clock.positionMs(at: context.date))
        }
    }

    /// Three dots that fill across a stretch with nothing sung, and fade out outside it. The
    /// row keeps its height: one that folded away moved every line below it in the same
    /// instant the column was scrolling to the next line, and the two fought.
    private func interludeDots(_ gap: LyricsTiming.Interlude, active: Bool) -> some View {
        let size = fontSize * 0.3
        return ticking(active && !reduceMotion) { position in
            HStack(spacing: size * 0.6) {
                ForEach(0..<3, id: \.self) { dot in
                    Circle()
                        .frame(width: size, height: size)
                        .opacity(gap.dotOpacity(dot, positionMs: position))
                }
            }
            .scaleEffect(gap.scale(positionMs: position, animated: !reduceMotion))
        }
        .foregroundStyle(immersive ? Color.primary : Color.goosicAccent)
        .frame(height: fontSize, alignment: .leading)
        .opacity(active ? 1 : 0)
        .animation(reduceMotion ? nil : .smooth(duration: 0.45), value: active)
        .accessibilityHidden(true)
    }

    /// Whether this line is being swept word by word right now.
    private func sweeps(_ line: GoosicLyricsLine, index: Int, active: Bool, synced: Bool) -> Bool {
        active && synced && !(line.words ?? []).isEmpty && followsPlayback
            && !reduceMotion && contrast != .increased && focusedLine != index
    }

    private func lineLabel(
        _ line: GoosicLyricsLine, index: Int, active: Bool, synced: Bool,
        lines: [GoosicLyricsLine], allowEffects: Bool
    ) -> some View {
        let empty = line.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let gap = empty ? LyricsTiming.interlude(lines: lines, synced: synced, index: index) : nil
        // Every line keeps this one structure, so a line becoming current animates into its
        // emphasis instead of being replaced by a different view. Only the line being swept
        // redraws at display cadence.
        return Group {
            if let gap {
                interludeDots(gap, active: active)
            } else {
                ticking(sweeps(line, index: index, active: active, synced: synced)) { position in
                    lineText(line, index: index, active: active, synced: synced, position: position)
                }
            }
        }
        .modifier(emphasis(index: index, active: active, synced: synced, allowEffects: allowEffects))
    }

    private func lineText(
        _ line: GoosicLyricsLine, index: Int, active: Bool, synced: Bool, position: Double
    ) -> some View {
        let swept = sweeps(line, index: index, active: active, synced: synced)
        // The words must spell the line exactly, or the line is drawn whole.
        let segments = LyricsTiming.segments(line)
        let words = synced && segments.map(\.text).joined() == line.text ? segments : []
        return lineContent(line, words: words, swept: swept, position: position)
            .font(.system(size: fontSize, weight: .bold, design: immersive ? .default : .rounded))
            .foregroundStyle(immersive ? Color.primary : (active ? Color.goosicAccent : Color.primary))
            .multilineTextAlignment(.leading)
            .fixedSize(horizontal: false, vertical: true)
            .contentTransition(.identity)
            .modifier(NativeMacLyricSweep(
                sweeps: words.isEmpty ? [] : LyricsTiming.sweeps(line),
                characters: words.map { $0.text.trimmingCharacters(in: .whitespaces).count },
                level: swept && !words.isEmpty ? 1 : 0,
                positionMs: position, fontSize: fontSize))
    }

    /// The line's text. From macOS 15 each word carries its index, so the renderer can sweep,
    /// lift and light it without changing how the line is laid out; the text is built the
    /// same way whether or not the line is current, so becoming current never swaps it or
    /// wraps it differently. Earlier systems brighten the letters in place while it is sung.
    private func lineContent(
        _ line: GoosicLyricsLine, words: [GoosicLyricsWord], swept: Bool, position: Double
    ) -> Text {
        let empty = line.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        let plain = Text(empty ? "♪" : line.text)
        guard !words.isEmpty else { return plain }
        if #available(macOS 15, *) {
            return words.enumerated().reduce(Text("")) { text, word in
                Text("\(text)\(Text(word.element.text).customAttribute(NativeMacLyricWord(index: word.offset)))")
            }
        }
        guard swept else { return plain }
        var result = AttributedString()
        let color: Color = immersive ? .white : .goosicAccent
        for (word, sweep) in zip(words, LyricsTiming.sweeps(line)) {
            let characters = Array(word.text)
            let progress = sweep.progress(position)
            for (index, character) in characters.enumerated() {
                let fill = min(1, max(0, progress * Double(characters.count) - Double(index)))
                var glyph = AttributedString(String(character))
                glyph.foregroundColor = color.opacity(
                    LyricsTiming.unsungOpacity + fill * (1 - LyricsTiming.unsungOpacity))
                result.append(glyph)
            }
        }
        return Text(result)
    }

    /// The listening treatment shared by a line of text and a row of dots: context is dimmed,
    /// softened and set back; exploration and accessibility keep it sharp.
    private func emphasis(
        index: Int, active: Bool, synced: Bool, allowEffects: Bool
    ) -> NativeMacLyricEmphasis {
        // Before the first line every line is still to come.
        let offset = index - (clock.activeIndex ?? -1)
        let distance = Double(abs(offset))
        let pointed = focusedLine == index || (canSeek && hoveredLine == index)
        let softened = synced && !active && followsPlayback && contrast != .increased && !pointed
        // Nothing is being sung: the introduction, or a line that has reached its end.
        let idle = clock.resting || clock.activeIndex == nil
        let upcoming = offset > 0 || (clock.resting && offset == 0)
        let opacity: Double
        let blur: Double
        if !softened {
            (opacity, blur) = (synced ? 1 : 0.85, 0)
        } else if upcoming {
            // What is about to be sung stays readable, and sharp while nothing is lit.
            opacity = idle ? 0.62 : max(0.3, 0.6 - (distance - 1) * 0.07)
            blur = idle || !allowEffects ? 0 : min(3, distance * 0.5)
        } else {
            // What has been sung falls back further.
            opacity = max(0.16, 0.34 - (distance - 1) * 0.06)
            blur = allowEffects ? min(3, 0.8 + distance * 0.6) : 0
        }
        return NativeMacLyricEmphasis(
            opacity: opacity,
            blur: blur,
            glow: active && allowEffects && contrast != .increased ? (immersive ? 8 : 5) : 0,
            // Lines below the current one follow it a beat apart, so a line change travels
            // down the column instead of every line moving at once.
            stagger: reduceMotion ? nil : Double(min(max(offset, 0), 6)) * 0.05,
            trigger: (clock.activeIndex ?? -1) * 2 + (clock.resting ? 1 : 0),
            revealed: pointed)
    }
}

private struct NativeMacLyricEmphasis: ViewModifier {
    let opacity: Double
    let blur: Double
    let glow: Double
    /// `nil` when motion is reduced.
    let stagger: Double?
    let trigger: Int
    /// Under the pointer or keyboard focus. Lines scroll under a resting pointer on every
    /// line change, so the reveal eases; unanimated, each one popped sharp and soft again.
    let revealed: Bool

    func body(content: Content) -> some View {
        content
            .opacity(opacity)
            .blur(radius: blur)
            .shadow(color: glow > 0 ? Color.white.opacity(0.2) : .clear, radius: glow)
            // Opacity and blur must not overshoot, so they settle without a bounce.
            .animation(stagger.map { .smooth(duration: 0.55).delay($0) }, value: trigger)
            .animation(stagger == nil ? nil : .easeOut(duration: 0.2), value: revealed)
            // A line keeps its size and place when it becomes current, as in Music. It used to
            // grow from 97% and lift two points, which read as a zoom on every line change.
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
    }
}

/// Hands the line to the word renderer where the system has one.
private struct NativeMacLyricSweep: ViewModifier {
    let sweeps: [LyricsTiming.Sweep]
    let characters: [Int]
    /// 1 while the line is being swept, 0 otherwise.
    let level: Double
    let positionMs: Double
    let fontSize: CGFloat

    func body(content: Content) -> some View {
        if #available(macOS 15, *) {
            content.textRenderer(NativeMacLyricSweepRenderer(
                sweeps: sweeps, characters: characters, level: level, positionMs: positionMs,
                fontSize: fontSize))
        } else {
            content
        }
    }
}

@available(macOS 15, *)
private struct NativeMacLyricWord: TextAttribute {
    let index: Int
}

/// Draws the line being sung: each word is swept with a soft edge, rises as it is sung, and
/// a held word's letters swell and glow in turn. It draws over the laid-out glyphs, so the
/// line never wraps differently or moves its neighbours while it animates.
@available(macOS 15, *)
private struct NativeMacLyricSweepRenderer: TextRenderer {
    let sweeps: [LyricsTiming.Sweep]
    let characters: [Int]
    /// How far the line is into its swept treatment, from 0 to 1. It animates with the rest
    /// of the line's emphasis: a line that became current used to drop straight to its unsung
    /// brightness while its own opacity was still rising, which showed as a dark flash.
    var level: Double
    let positionMs: Double
    let fontSize: CGFloat

    var animatableData: Double {
        get { level }
        set { level = newValue }
    }

    /// The brightness of what has not been sung yet: full when the line is not swept.
    private var unsung: Double { 1 - (1 - LyricsTiming.unsungOpacity) * min(1, max(0, level)) }

    /// Room for the lift, the swell and the glow outside the text's own bounds.
    var displayPadding: EdgeInsets {
        let room = fontSize * 0.4
        return EdgeInsets(top: room, leading: room, bottom: room, trailing: room)
    }

    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        guard !sweeps.isEmpty, level > 0.001 else {
            for line in layout { context.draw(line) }
            return
        }
        var words: [Int: [Text.Layout.Run]] = [:]
        for line in layout {
            for run in line {
                if let word = run[NativeMacLyricWord.self], sweeps.indices.contains(word.index) {
                    words[word.index, default: []].append(run)
                } else {
                    context.draw(run)
                }
            }
        }
        // Draw in deterministic word order so overlapping swell/glow never flickers with hash order.
        for index in words.keys.sorted() {
            if let runs = words[index] {
                draw(runs, sweep: sweeps[index],
                     characters: characters.indices.contains(index) ? characters[index] : 0, in: context)
            }
        }
    }

    private func draw(
        _ runs: [Text.Layout.Run], sweep: LyricsTiming.Sweep, characters: Int, in context: GraphicsContext
    ) {
        let progress = sweep.progress(positionMs)
        let feather = fontSize * LyricsTiming.featherEm
        let width = runs.reduce(0) { $0 + $1.typographicBounds.rect.width }
        let glyphs = runs.reduce(0) { $0 + $1.count }
        let held = LyricsTiming.held(sweep, characters: characters)
        var word = context
        word.translateBy(x: 0, y: -fontSize * LyricsTiming.liftEm * sweep.lift(positionMs) * level)
        var consumed: CGFloat = 0
        var glyph = 0
        for run in runs {
            let bounds = run.typographicBounds.rect
            // Where the sweep's leading edge sits in this run. It starts a feather before the
            // word and ends a feather after it, so the word is fully lit exactly at its end.
            let edge = bounds.minX - consumed + progress * (width + feather)
            let leftToRight = run.layoutDirection == .leftToRight
            if let held, leftToRight {
                for slice in run {
                    let pose = held.glyph(glyph, of: glyphs, sweep: sweep, positionMs: positionMs)
                    let box = slice.typographicBounds.rect
                    var letter = word
                    let scale = 1 + (pose.scale - 1) * level
                    letter.translateBy(x: box.midX, y: box.midY - fontSize * pose.riseEm * level)
                    letter.scaleBy(x: scale, y: scale)
                    letter.translateBy(x: -box.midX, y: -box.midY)
                    if pose.glow * level > 0.01 {
                        letter.addFilter(.shadow(
                            color: .white.opacity(pose.glow * level),
                            radius: fontSize * min(0.3, held.glow * 0.3 + 0.08)))
                    }
                    fill(in: letter, bounds: bounds, edge: edge, feather: feather, progress: progress,
                         masked: true) { $0.draw(slice, options: .disablesSubpixelQuantization) }
                    glyph += 1
                }
            } else {
                fill(in: word, bounds: bounds, edge: edge, feather: feather, progress: progress,
                     masked: leftToRight) { $0.draw(run, options: .disablesSubpixelQuantization) }
                glyph += run.count
            }
            consumed += bounds.width
        }
    }

    /// Draws the glyphs dim, then lit up to the sweep's edge. Right-to-left text brightens as
    /// a whole instead, because a left-to-right edge would light its last letters first.
    private func fill(
        in context: GraphicsContext, bounds: CGRect, edge: CGFloat, feather: CGFloat,
        progress: Double, masked: Bool, glyphs: (inout GraphicsContext) -> Void
    ) {
        var dim = context
        dim.opacity = masked ? unsung : unsung + (1 - unsung) * progress
        glyphs(&dim)
        guard masked, progress > 0, unsung < 0.999 else { return }
        let area = bounds.insetBy(dx: -fontSize, dy: -fontSize)
        let solid = edge - feather
        context.drawLayer { layer in
            layer.clipToLayer { mask in
                if solid > area.minX {
                    mask.fill(
                        Path(CGRect(x: area.minX, y: area.minY, width: solid - area.minX, height: area.height)),
                        with: .color(.white))
                }
                mask.fill(
                    Path(CGRect(x: solid, y: area.minY, width: feather, height: area.height)),
                    with: .linearGradient(
                        Gradient(colors: [.white, .white.opacity(0)]),
                        startPoint: CGPoint(x: solid, y: 0), endPoint: CGPoint(x: edge, y: 0)))
            }
            glyphs(&layer)
        }
    }
}

/// Receives wheel and trackpad scroll gestures inside the synced lyrics viewport.
///
/// Ignores post-release trackpad momentum while following is active so coasting inertia never
/// undoes "Resume lyrics" or click-to-seek, and ignores events when the presentation is covered.
private struct NativeMacScrollInteractionObserver: NSViewRepresentable {
    let isEnabled: Bool
    let followsPlayback: Bool
    let onScrollDeltaY: (CGFloat) -> Void

    func makeNSView(context: Context) -> ScrollObserverView {
        let view = ScrollObserverView()
        view.isEnabled = isEnabled
        view.followsPlayback = followsPlayback
        view.onScrollDeltaY = onScrollDeltaY
        return view
    }

    func updateNSView(_ view: ScrollObserverView, context: Context) {
        view.isEnabled = isEnabled
        if followsPlayback && !view.followsPlayback {
            view.engageAccumulator = 0
        }
        view.followsPlayback = followsPlayback
        view.onScrollDeltaY = onScrollDeltaY
    }

    static func dismantleNSView(_ view: ScrollObserverView, coordinator: ()) { view.stopObserving() }

    final class ScrollObserverView: NSView {
        var isEnabled = true
        var followsPlayback = true
        var engageAccumulator: CGFloat = 0
        var onScrollDeltaY: ((CGFloat) -> Void)?
        private var monitor: Any?

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            stopObserving()
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] event in
                let consumed = MainActor.assumeIsolated { () -> Bool in
                    guard let self, self.isEnabled, !self.isHiddenOrHasHiddenAncestor,
                          event.window === self.window,
                          self.bounds.contains(self.convert(event.locationInWindow, from: nil))
                    else { return false }
                    if event.phase == .began || event.phase == .ended || event.phase == .cancelled {
                        self.engageAccumulator = 0
                    }
                    if self.followsPlayback {
                        // Ignore leftover coasting inertia and resting-finger preparation phases.
                        if event.momentumPhase != [] || event.phase == .mayBegin || event.phase == .cancelled {
                            return event.momentumPhase != []
                        }
                    }
                    let deltaY = event.hasPreciseScrollingDeltas
                        ? event.scrollingDeltaY
                        : event.scrollingDeltaY * 14
                    guard abs(deltaY) > 0.01,
                          abs(event.scrollingDeltaY) >= abs(event.scrollingDeltaX) * 0.5
                    else { return false }
                    if self.followsPlayback && event.hasPreciseScrollingDeltas {
                        // Require an intentional scroll gesture (>= 8 pt) before disengaging
                        // playback follow so resting fingers on a Magic Mouse/Trackpad never
                        // freeze auto-scrolling.
                        self.engageAccumulator += deltaY
                        guard abs(self.engageAccumulator) >= 8 else { return true }
                        let initialDelta = self.engageAccumulator
                        self.engageAccumulator = 0
                        self.followsPlayback = false
                        self.onScrollDeltaY?(initialDelta)
                        return true
                    }
                    self.followsPlayback = false
                    self.onScrollDeltaY?(deltaY)
                    return true
                }
                return consumed ? nil : event
            }
        }

        func stopObserving() {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
        }
    }
}
#endif
