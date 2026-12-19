#if os(macOS)
import AppKit
import SwiftUI

/// A line change is a displacement between two measured rows. The outgoing row
/// leads, and each subsequent row starts 50 ms later.
enum NativeMacLyricMotion {
    static let anchor: CGFloat = 0.36
    static let lifetime = 1.1

    /// The shortest time between two redraws of the line being sung: sixty a second, on any
    /// display. Every redraw makes the window composite again, and the full player's window
    /// is expensive to composite: the softened lines, the column's fade, the glow and every
    /// Liquid Glass control over the moving backdrop are all redone. Left to the display, the
    /// sweep ran at 120 a second on a ProMotion screen for nearly the whole song, which also
    /// undid the backdrop's 30 fps cap, because the window composites at the fastest rate
    /// anything in it asks for. At sixty it looks as it does on every 60 Hz display, and the
    /// backdrop's thirty divide into it, so the two share frames instead of adding their own.
    ///
    /// The interval is a little under 1/60 on purpose: display frames arrive with some jitter,
    /// and two 120 Hz frames measured at 16.6 ms against a 16.67 ms minimum would wait for a
    /// third, stuttering at 40 a second. Anything above 1/120 still skips every other 120 Hz
    /// frame, and a 60 Hz display still redraws on every frame. `FullPlayerCadenceTests`
    /// checks both.
    static let sweepInterval: TimeInterval = 1.0 / 64

    /// Keep a single-row step close to 96 pt as smaller windows wrap more words.
    static func fullPlayerSize(height: CGFloat) -> CGFloat {
        min(48, max(36, (height * 0.048).rounded()))
    }

    static func visibleLines(center: Int, viewport: CGFloat, rowHeight: CGFloat, count: Int) -> Range<Int> {
        let rows = viewport / rowHeight
        // Leave two neighbours past each edge for a moving line and its glow.
        let above = Int(ceil(rows * anchor)) + 2
        let below = Int(ceil(rows * (1 - anchor))) + 2
        return ((center - above)..<(center + below + 1)).clamped(to: 0..<count)
    }

    static func position(in frame: CGRect) -> CGFloat {
        frame.minY + frame.height * anchor
    }

    static func delay(rowsBelow: Int) -> Double {
        Double(min(max(rowsBelow, 0), 10)) * 0.05
    }

    struct Step {
        let from: Int
        let to: Int
        let start: TimeInterval

        /// Unfinished fraction of a critically damped spring with a 400 ms response.
        func remaining(at time: TimeInterval, rowsBelow: Int) -> Double {
            let elapsed = time - start
            guard elapsed < lifetime else { return 0 }
            let t = max(0, elapsed - delay(rowsBelow: rowsBelow)) * (2 * .pi / 0.4)
            return (1 + t) * exp(-t)
        }
    }

    /// The indices here are visual row numbers, including interludes. Overlapping
    /// transitions add their remaining distances so the next one starts in place.
    static func rowTops(
        frames: [CGRect], indices: [Int: Int], target: Int, viewport: CGRect,
        steps: [Step], time: TimeInterval
    ) -> [CGFloat] {
        guard !frames.isEmpty else { return [] }
        let origin = viewport.minY + viewport.height * anchor - position(in: frames[indices[target] ?? 0])
        var tops = frames.map { origin + $0.minY }
        for step in steps {
            guard let from = indices[step.from], let to = indices[step.to] else { continue }
            let distance = position(in: frames[to]) - position(in: frames[from])
            for i in frames.indices {
                let below = to == from + 1 ? i - from : 0
                tops[i] += distance * step.remaining(at: time, rowsBelow: below)
            }
        }
        return tops
    }
}

private struct LyricRowID: LayoutValueKey {
    static let defaultValue = Int.min
}

/// A fixed viewport. The spring moves the rows themselves, so an instantaneous
/// scroll cannot reach the screen a frame before the text moves.
private struct LyricPlaybackLayout: Layout {
    let target: Int
    let previous: Int?
    let spacing: CGFloat
    let steps: [NativeMacLyricMotion.Step]
    let time: TimeInterval

    struct Cache {
        var width: CGFloat?
        var frames: [CGRect] = []
        var indices: [Int: Int] = [:]
    }

    func makeCache(subviews: Subviews) -> Cache { Cache() }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) -> CGSize {
        proposal.replacingUnspecifiedDimensions()
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Cache) {
        let measure = ProposedViewSize(width: bounds.width, height: nil)
        // SwiftUI resets the cache when subviews change. A new width also rewraps text.
        if cache.width != bounds.width {
            cache = Cache(width: bounds.width)
            var y: CGFloat = 0
            for (index, view) in subviews.enumerated() {
                let height = view.sizeThatFits(measure).height
                cache.indices[view[LyricRowID.self]] = index
                cache.frames.append(CGRect(x: 0, y: y, width: bounds.width, height: height))
                y += height + spacing
            }
        }
        // Before onChange installs a step, keep the previous row in place. A
        // distant seek can remove that row from the window entirely.
        let displayed = previous.flatMap { cache.indices[$0] == nil ? nil : $0 } ?? target
        let tops = NativeMacLyricMotion.rowTops(
            frames: cache.frames, indices: cache.indices, target: displayed,
            viewport: bounds, steps: steps, time: time)
        for i in subviews.indices {
            subviews[i].place(at: CGPoint(x: bounds.minX, y: tops[i]), anchor: .topLeading, proposal: measure)
        }
    }
}

/// Only the layout needs a display clock. The row views remain stable between frames.
private struct LyricPlaybackColumn<Rows: View>: View {
    let target: Int
    let spacing: CGFloat
    let reduceMotion: Bool
    @ViewBuilder let rows: Rows
    @State private var presented: Int?
    @State private var steps: [NativeMacLyricMotion.Step] = []

    var body: some View {
        TimelineView(.animation(paused: steps.isEmpty || reduceMotion)) { _ in
            LyricPlaybackLayout(
                target: target, previous: reduceMotion ? nil : presented, spacing: spacing,
                steps: reduceMotion ? [] : steps, time: CACurrentMediaTime()
            ) { rows }
        }
        .onAppear {
            presented = target
            steps.removeAll()
        }
        .onChange(of: reduceMotion) { _, _ in steps.removeAll() }
        .onChange(of: target) { old, new in
            presented = new
            let now = CACurrentMediaTime()
            steps.removeAll { now - $0.start >= NativeMacLyricMotion.lifetime }
            if reduceMotion {
                steps.removeAll()
            } else {
                steps.append(.init(from: old, to: new, start: now))
            }
        }
        .task(id: steps.last?.start) {
            guard !steps.isEmpty else { return }
            do { try await Task.sleep(for: .seconds(NativeMacLyricMotion.lifetime)) }
            catch { return }
            steps.removeAll()
        }
    }
}

/// Both listening presentations keep lyric navigation, readability and following in step.
struct NativeMacLyricsView: View {
    @ObservedObject var store: NativeMacModelStore
    let immersive: Bool
    var fontSize: CGFloat = 25
    var covered = false
    @Environment(\.goosicReduceMotion) private var reduceMotion
    @Environment(\.goosicWindowHidden) private var windowHidden
    @Environment(\.colorSchemeContrast) private var contrast
    @State private var followsPlayback = true
    @State private var position = DisplayPosition()

    @Observable @MainActor
    fileprivate final class DisplayPosition {
        var sample = Date()
        var base: Double = 0
        var rate: Double = 1
    }
    /// The line being sung. It follows the interpolated position, not only the confirmed one,
    /// which arrives about once a second and would make every line change late.
    @State private var presentedIndex: Int?
    @State private var hasSample = false
    private var activeIndex: Int? { hasSample ? presentedIndex : model.activeLyricIndex }
    /// The current line has reached its supplied end and the next has not begun. Nothing is
    /// lit then, as in Music, and a long enough rest shows the interlude dots.
    @State private var resting = false
    @State private var viewport: CGFloat = 0
    @State private var hoveredLine: String?
    @FocusState private var focusedLine: String?

    private var model: GoosicAppModel { store.model }
    private var canSeek: Bool {
        model.isSeekable && model.serviceConnected && !model.accountOperationInProgress
            && model.playbackTransition == .idle
    }
    /// Nothing may be interpolated while the position is not actually advancing.
    private var clockFrozen: Bool {
        covered || model.isPaused || model.isAdvertisement || !model.serviceConnected
            || model.playbackTransition != .idle
    }

    var body: some View {
        if let lyrics = model.lyrics {
            column(lyrics)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { viewport = $0 }
                .mask {
                    if contrast == .increased {
                        Rectangle()
                    } else {
                        // The full player's column fills the window, so its fade is Music's:
                        // short under the title-bar controls, long and gradual toward the
                        // bottom edge, where the coming lines thin out rather than stop.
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
                // The viewport clips at its edges and the immersive column has no side
                // padding of its own, so the swelling dots, a held letter's glow and the
                // pointer highlight were cut off on the left. This widens the viewport
                // and leaves the text where it was. It comes after the mask on purpose: a
                // mask applied to the narrowed view trimmed the sides straight off again.
                .padding(.horizontal, immersive ? -Self.bleed : 0)
                .contextMenu {
                    Button("Import Timed Lyrics…") { NativeMacLyricsImport.open(model: model) }
                }
                .overlay(alignment: .bottomTrailing) {
                    if lyrics.synced && !followsPlayback {
                        Button("Resume lyrics", systemImage: "arrow.down.to.line") {
                            followsPlayback = true
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        .padding(12)
                    }
                }
                .onAppear {
                    position.base = model.lyricsPosition
                    position.sample = Date()
                    position.rate = 1
                    let current = model.activeLyricIndex
                    presentedIndex = current
                    hasSample = true
                    resting = LyricsTiming.rests(
                        lines: lyrics.lines, index: current,
                        positionMs: Int64(model.lyricsPosition * 1_000))
                }
                .background {
                    if lyrics.synced && !covered {
                        Follower(clock: model.lyricsClock, model: model, lyrics: lyrics, frozen: clockFrozen) {
                            await follow(lyrics)
                        }
                    }
                }
                .onChange(of: model.currentTrack?.id) { _, _ in
                    followsPlayback = true
                    presentedIndex = nil
                    hasSample = false
                    resting = false
                }
        } else {
            ContentUnavailableView(
                "Lyrics", systemImage: "quote.bubble", description: Text(model.lyricsStatus)
            )
        }
    }

    /// Keep frequent position notifications out of the column. Only a line or
    /// rest change needs to rebuild rows. The active sweep reads DisplayPosition.
    private struct Follower: View {
        @ObservedObject var clock: LyricsClock
        let model: GoosicAppModel
        let lyrics: GoosicLyrics
        let frozen: Bool
        let update: @MainActor () async -> Void

        var body: some View {
            Color.clear
                .allowsHitTesting(false)
                .task(id: FollowSample(position: model.lyricsPosition, frozen: frozen,
                                       track: model.currentTrack?.id, lyrics: lyrics)) {
                    await update()
                }
        }
    }

    /// What restarts the following: a newly confirmed position, a pause or resume, another
    /// track, or different lyrics for the same one.
    private struct FollowSample: Equatable {
        let position: Double
        let frozen: Bool
        let track: String?
        let lyrics: GoosicLyrics
    }

    /// Takes the confirmed position, then changes line on time for every line that begins
    /// before the next confirmation is due. It only ever draws; it never moves playback.
    private func follow(_ lyrics: GoosicLyrics) async {
        let sample = Date()
        let anchor = LyricsTiming.reanchor(
            predicted: LyricsTiming.displayPosition(
                confirmed: position.base, elapsed: sample.timeIntervalSince(position.sample),
                frozen: false, rate: position.rate),
            confirmed: model.lyricsPosition, frozen: clockFrozen)
        let confirmed = anchor.base
        position.base = anchor.base
        position.rate = anchor.rate
        position.sample = sample
        let positionMs = Int64(confirmed * 1_000)
        let lines = lyrics.lines
        let current = GoosicAppModel.activeLyricIndex(
            lines: lines, synced: lyrics.synced, positionMs: positionMs)
        if !hasSample { hasSample = true }
        if LyricsTiming.keepsPresented(activeIndex, confirmed: current, lines: lines, positionMs: positionMs) {
            // The line already shown is about to start; it is neither stepped back nor at rest.
            resting = false
        } else {
            var rests = LyricsTiming.rests(lines: lines, index: current, positionMs: positionMs)
            // A rest already shown survives a confirmation just short of the line's end.
            if !rests, resting, current == activeIndex, let current, let end = lines[current].endMs,
               (1...250).contains(end - positionMs) {
                rests = true
            }
            if presentedIndex != current { presentedIndex = current }
            if resting != rests { resting = rests }
        }
        guard !clockFrozen else { return }
        for moment in LyricsTiming.upcomingChanges(
            lines: lines, synced: lyrics.synced, afterMs: positionMs, rate: anchor.rate) {
            let wait = (Double(moment) / 1_000 - confirmed) / anchor.rate - Date().timeIntervalSince(sample)
            if wait > 0 {
                try? await Task.sleep(for: .seconds(wait), tolerance: .milliseconds(8))
            }
            if Task.isCancelled { return }
            let index = GoosicAppModel.activeLyricIndex(
                lines: lines, synced: lyrics.synced, positionMs: moment)
            presentedIndex = index
            resting = LyricsTiming.rests(lines: lines, index: index, positionMs: moment)
        }
    }

    /// The row the column follows: the dots while an interlude plays, otherwise the line.
    private func anchor(_ lyrics: GoosicLyrics, index: Int?, resting: Bool) -> Int? {
        guard let index, resting,
              LyricsTiming.interlude(lines: lyrics.lines, synced: lyrics.synced, after: index) != nil
        else { return index }
        return Self.gapID(after: index)
    }

    /// The row of dots drawn after a line whose rest is long enough to show.
    private static func gapID(after index: Int) -> Int { -2 - index }

    /// The row drawn before the first line while the introduction plays.
    private static let introID = -1
    /// Room beside the immersive text for what is drawn outside its bounds.
    private static let bleed: CGFloat = 16

    @ViewBuilder
    private func column(_ lyrics: GoosicLyrics) -> some View {
        let spacing: CGFloat = immersive ? 96 - (fontSize * 7 / 6).rounded() : 22
        let intro = LyricsTiming.interlude(lines: lyrics.lines, synced: lyrics.synced, index: nil)
        let target = anchor(lyrics, index: activeIndex, resting: resting) ?? (intro == nil ? 0 : Self.introID)
        let inset: CGFloat = immersive ? Self.bleed : 18
        if lyrics.synced && followsPlayback {
            // Keep enough neighbours for a full viewport and a transition, even
            // when a long document is open. Offscreen lines need no display ticks.
            let range = NativeMacLyricMotion.visibleLines(
                center: activeIndex ?? 0, viewport: viewport, rowHeight: fontSize + spacing, count: lyrics.lines.count)
            LyricPlaybackColumn(target: target, spacing: spacing,
                                reduceMotion: reduceMotion || covered || windowHidden) {
                lyricRows(lyrics, indices: range, intro: intro)
            }
            .padding(.horizontal, inset)
            .clipped()
            .contentShape(Rectangle())
            .accessibilityAction(named: "Browse lyrics") { followsPlayback = false }
            .accessibilityScrollAction { _ in followsPlayback = false }
            .background(NativeMacScrollInteractionObserver { if !covered { followsPlayback = false } })
            .simultaneousGesture(DragGesture(minimumDistance: 4).onChanged { _ in followsPlayback = false })
            .onChange(of: focusedLine) { _, line in
                // Give keyboard navigation the complete, naturally scrolling list.
                if line != nil, NSApp.currentEvent?.type == .keyDown { followsPlayback = false }
            }
        } else {
            // Native scrolling remains available for browsing and untimed documents.
            ScrollViewReader { reader in
                ScrollView(showsIndicators: false) {
                    LazyVStack(alignment: .leading, spacing: spacing) {
                        lyricRows(lyrics, indices: lyrics.lines.indices, intro: intro)
                    }
                    .padding(.horizontal, inset)
                    .padding(.top, max(immersive ? 160 : 120, viewport * NativeMacLyricMotion.anchor))
                    .padding(.bottom, max(immersive ? 160 : 120, viewport * (1 - NativeMacLyricMotion.anchor)))
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .onAppear {
                    if lyrics.synced {
                        let focused = focusedLine.flatMap { id in lyrics.lines.firstIndex { $0.id == id } }
                        reader.scrollTo(focused ?? target, anchor: UnitPoint(x: 0, y: NativeMacLyricMotion.anchor))
                        if let focused { focusedLine = lyrics.lines[focused].id }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func lyricRows(_ lyrics: GoosicLyrics, indices: Range<Int>, intro: LyricsTiming.Interlude?) -> some View {
        if let intro, indices.lowerBound == 0 {
            interludeDots(intro, active: activeIndex == nil)
                .frame(maxWidth: .infinity, alignment: .leading)
                .layoutValue(key: LyricRowID.self, value: Self.introID)
                .id(Self.introID)
        }
        ForEach(indices, id: \.self) { index in
            lyricLine(lyrics.lines[index], index: index, active: index == activeIndex && !resting, synced: lyrics.synced)
                .layoutValue(key: LyricRowID.self, value: index)
                .id(index)
            if let gap = LyricsTiming.interlude(lines: lyrics.lines, synced: lyrics.synced, after: index) {
                interludeDots(gap, active: resting && index == activeIndex)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .layoutValue(key: LyricRowID.self, value: Self.gapID(after: index))
                    .id(Self.gapID(after: index))
            }
        }
    }

    @ViewBuilder
    private func lyricLine(_ line: GoosicLyricsLine, index: Int, active: Bool, synced: Bool) -> some View {
        if synced && canSeek {
            Button {
                followsPlayback = true
                model.seek(to: Double(line.atMs) / 1_000)
            } label: {
                lineLabel(line, index: index, active: active, synced: synced)
                    // The line under the pointer is marked the way Music marks it.
                    .background {
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .fill(Color.primary.opacity(hoveredLine == line.id ? 0.08 : 0))
                            .padding(.horizontal, -10)
                            .padding(.vertical, -6)
                            .animation(.easeOut(duration: 0.15), value: hoveredLine)
                    }
            }
            .buttonStyle(.plain)
            .focused($focusedLine, equals: line.id)
            .onHover { hoveredLine = $0 ? line.id : nil }
            .accessibilityLabel("Play from: \(line.text.isEmpty ? "Instrumental" : line.text)")
            .accessibilityValue(active ? "Current line" : "")
        } else {
            lineLabel(line, index: index, active: active, synced: synced)
                .accessibilityValue(active ? "Current line" : "")
        }
    }

    /// Redraws its content at display cadence while `live`, handing it the position to draw
    /// at in milliseconds. It only ever draws; it never advances the playback model.
    private func ticking<Content: View>(
        _ live: Bool, @ViewBuilder content: @escaping (Double) -> Content
    ) -> some View {
        // Let the display schedule the active row, at most sixty times a second (see
        // `NativeMacLyricMotion.sweepInterval`), for as long as the window can be seen; a hidden
        // one would redraw the line for no one.
        TimelineView(.animation(
            minimumInterval: NativeMacLyricMotion.sweepInterval,
            paused: !live || clockFrozen || windowHidden
        )) { context in
            let seconds = live ? LyricsTiming.displayPosition(
                confirmed: position.base, elapsed: context.date.timeIntervalSince(position.sample),
                frozen: clockFrozen, rate: position.rate) : model.lyricsPosition
            content(seconds * 1_000)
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
    private func sweeps(_ line: GoosicLyricsLine, active: Bool, synced: Bool) -> Bool {
        active && synced && !(line.words ?? []).isEmpty && followsPlayback
            && !reduceMotion && contrast != .increased && focusedLine != line.id
    }

    private func lineLabel(_ line: GoosicLyricsLine, index: Int, active: Bool, synced: Bool) -> some View {
        let gap = line.text.isEmpty
            ? LyricsTiming.interlude(lines: model.lyrics?.lines ?? [], synced: synced, index: index) : nil
        // Every line keeps this one structure, so a line becoming current animates into its
        // emphasis instead of being replaced by a different view. Only the line being swept
        // redraws at display cadence.
        return Group {
            if let gap {
                interludeDots(gap, active: active)
            } else {
                lineText(line, active: active, synced: synced)
            }
        }
        .modifier(emphasis(line, index: index, active: active, synced: synced))
    }

    private func styled(_ text: Text, active: Bool) -> some View {
        text
            .font(.system(size: fontSize, weight: .bold, design: immersive ? .default : .rounded))
            .foregroundStyle(immersive ? Color.primary : (active ? Color.goosicAccent : Color.primary))
            .multilineTextAlignment(.leading)
            .fixedSize(horizontal: false, vertical: true)
            .contentTransition(.identity)
    }

    @ViewBuilder
    private func lineText(_ line: GoosicLyricsLine, active: Bool, synced: Bool) -> some View {
        let words = LyricsTiming.segments(line)
        if synced, !words.isEmpty, words.map(\.text).joined() == line.text {
            // Prepare attributed text and word metadata outside the display tick.
            let swept = sweeps(line, active: active, synced: synced)
            let timings = LyricsTiming.sweeps(line)
            let counts = words.map { $0.text.trimmingCharacters(in: .whitespaces).count }
            let text = lineContent(line, words: words)
            ticking(swept) { position in
                if #available(macOS 15, *) {
                    styled(text, active: active)
                        .textRenderer(NativeMacLyricSweepRenderer(
                            sweeps: timings, characters: counts, level: swept ? 1 : 0,
                            positionMs: position, fontSize: fontSize))
                        // TextRenderer extends the line-breaking width by both horizontal
                        // display insets. Reserve that width before the viewport clips.
                        .padding(.trailing, 2 * NativeMacLyricSweepRenderer.room(for: fontSize))
                } else {
                    styled(swept ? legacyText(words, timings: timings, position: position) : text, active: active)
                }
            }
        } else {
            // Line-only lyrics need neither a display clock nor a custom text renderer.
            styled(Text(line.text.isEmpty ? "♪" : line.text), active: active)
        }
    }

    /// The line's text. From macOS 15 each word carries its index, so the renderer can sweep,
    /// lift and light it without changing how the line is laid out; the text is built the
    /// same way whether or not the line is current, so becoming current never swaps it or
    /// wraps it differently. Earlier systems brighten the letters in place while it is sung.
    private func lineContent(_ line: GoosicLyricsLine, words: [GoosicLyricsWord]) -> Text {
        if #available(macOS 15, *) {
            return words.enumerated().reduce(Text("")) { text, word in
                Text("\(text)\(Text(word.element.text).customAttribute(NativeMacLyricWord(index: word.offset)))")
            }
        }
        return Text(line.text)
    }

    private func legacyText(
        _ words: [GoosicLyricsWord], timings: [LyricsTiming.Sweep], position: Double
    ) -> Text {
        var result = AttributedString()
        let color: Color = immersive ? .white : .goosicAccent
        for (word, sweep) in zip(words, timings) {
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
    private func emphasis(_ line: GoosicLyricsLine, index: Int, active: Bool, synced: Bool) -> NativeMacLyricEmphasis {
        // Before the first line every line is still to come.
        let offset = index - (activeIndex ?? -1)
        let distance = Double(abs(offset))
        let softened = synced && !active && followsPlayback && contrast != .increased
            && focusedLine != line.id && hoveredLine != line.id
        // Nothing is being sung: the introduction, or a line that has reached its end.
        let idle = resting || activeIndex == nil
        let upcoming = offset > 0 || (resting && offset == 0)
        let opacity: Double
        let blur: Double
        if !softened {
            (opacity, blur) = (synced ? 1 : 0.85, 0)
        } else if upcoming {
            // What is about to be sung stays readable, and sharp while nothing is lit.
            opacity = idle ? 0.62 : max(0.3, 0.6 - (distance - 1) * 0.07)
            blur = idle ? 0 : min(NativeMacLyricEmphasis.maxBlur, distance * 0.5)
        } else {
            // What has been sung falls back further.
            opacity = max(0.16, 0.34 - (distance - 1) * 0.06)
            blur = min(NativeMacLyricEmphasis.maxBlur, 0.8 + distance * 0.6)
        }
        return NativeMacLyricEmphasis(
            opacity: opacity,
            blur: blur,
            room: NativeMacLyricEmphasis.sweepRoom(for: fontSize),
            glow: active && contrast != .increased ? (immersive ? NativeMacLyricEmphasis.maxGlow : 5) : 0,
            // Lines below the current one follow it a beat apart, so a line change travels
            // down the column instead of every line moving at once.
            stagger: reduceMotion ? nil : NativeMacLyricMotion.delay(rowsBelow: min(offset, 6)),
            trigger: (activeIndex ?? -1) * 2 + (resting ? 1 : 0),
            revealed: focusedLine == line.id || hoveredLine == line.id)
    }
}

private struct NativeMacLyricEmphasis: ViewModifier {
    let opacity: Double
    let blur: Double
    /// How far the sung line's lift, swell and glow reach outside its text.
    let room: CGFloat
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
            // Bakes the line, its blur and its glow into one picture. Left live, the blur and
            // the glow are filters that Core Animation runs again on every frame the window
            // draws, for each of the ten or more softened lines on screen, even though they only
            // change on a line change. Baked, the column is a stack of finished pictures until
            // the next line change, and the sung line, which changes anyway, costs the same.
            // The padding gives the blur, the glow and the sung line's lift room inside the
            // picture so nothing is cut off, and the negative padding gives the layout back.
            .padding(Self.bleed(room: room))
            .drawingGroup()
            .padding(-Self.bleed(room: room))
            // Opacity and blur must not overshoot, so they settle without a bounce.
            .animation(stagger.map { .smooth(duration: 0.4).delay($0) }, value: trigger)
            .animation(stagger == nil ? nil : .easeOut(duration: 0.2), value: revealed)
            // A line keeps its size and place when it becomes current, as in Music. It used to
            // grow from 97% and lift two points, which read as a zoom on every line change.
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
    }

    /// Room around a baked line: the sung line's own room, three times the widest blur and
    /// twice the widest glow, the distance at which each has faded out.
    static func bleed(room: CGFloat) -> CGFloat {
        room + CGFloat(3 * maxBlur + 2 * maxGlow)
    }

    /// Room for the sung line's lift, swell and glow outside its text. It lives here, not on
    /// the renderer, because the renderer needs macOS 15 and every line is baked.
    static func sweepRoom(for size: CGFloat) -> CGFloat { ceil(size * 0.4) }

    /// The widest blur `emphasis` gives a line.
    static let maxBlur: Double = 3
    /// The widest glow `emphasis` gives the sung line.
    static let maxGlow: Double = 8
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
    static func room(for size: CGFloat) -> CGFloat { NativeMacLyricEmphasis.sweepRoom(for: size) }

    var displayPadding: EdgeInsets {
        let room = Self.room(for: fontSize)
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
        for (index, runs) in words {
            draw(runs, sweep: sweeps[index],
                 characters: characters.indices.contains(index) ? characters[index] : 0, in: context)
        }
    }

    private func draw(
        _ runs: [Text.Layout.Run], sweep: LyricsTiming.Sweep, characters: Int, in context: GraphicsContext
    ) {
        let progress = sweep.progress(positionMs)
        let feather = fontSize * LyricsTiming.featherEm
        let width = runs.reduce(0) { $0 + $1.typographicBounds.rect.width }
        let glyphs = runs.reduce(0) { $0 + $1.count }
        // The last held glyph settles within 40% of the word's duration after its end.
        let moving = positionMs > sweep.startMs && positionMs < sweep.endMs + sweep.durationMs * 0.4
        let held = moving ? LyricsTiming.held(sweep, characters: characters) : nil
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
        // Only the advancing edge needs a mask. Fully lit words are a single pass.
        if progress >= 1 || unsung >= 0.999 {
            var lit = context
            glyphs(&lit)
            return
        }
        var dim = context
        dim.opacity = masked ? unsung : unsung + (1 - unsung) * progress
        glyphs(&dim)
        guard masked, progress > 0 else { return }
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

/// Observe wheel/trackpad input without intercepting it, including on macOS 14.
/// The window and bounds check confines the monitor to this lyric viewport.
private struct NativeMacScrollInteractionObserver: NSViewRepresentable {
    let onScroll: () -> Void

    func makeNSView(context: Context) -> ScrollObserverView {
        let view = ScrollObserverView()
        view.onScroll = onScroll
        return view
    }

    func updateNSView(_ view: ScrollObserverView, context: Context) { view.onScroll = onScroll }
    static func dismantleNSView(_ view: ScrollObserverView, coordinator: ()) { view.stopObserving() }

    final class ScrollObserverView: NSView {
        var onScroll: (() -> Void)?
        private var monitor: Any?

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            stopObserving()
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { [weak self] event in
                MainActor.assumeIsolated {
                    if let self, event.window === self.window,
                       self.bounds.contains(self.convert(event.locationInWindow, from: nil)),
                       event.scrollingDeltaX != 0 || event.scrollingDeltaY != 0 {
                        self.onScroll?()
                    }
                }
                return event
            }
        }

        func stopObserving() {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
        }
    }
}
#endif
