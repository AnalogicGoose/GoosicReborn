#if os(macOS)
import AppKit
import SwiftUI

/// The mini player's measurements, shared by the view and the window that holds it.
enum NativeMacMiniPlayerLayout {
    /// The card: cover and title, timeline, transport. Nothing scrolls at this height.
    static let collapsedHeight: CGFloat = 154
    /// The shortest window that still shows a useful stretch of lyrics or Up Next below the card.
    static let expandedMinimumHeight: CGFloat = 360
    static let defaultExpandedHeight: CGFloat = 560
    static let minimumWidth: CGFloat = 280
    static let maximumWidth: CGFloat = 480
    static let defaultWidth: CGFloat = 320
    /// The strip the traffic lights sit in, which the hover controls share.
    static let headerHeight: CGFloat = 58
    /// How long the window takes to grow for a pane or shrink back, in seconds.
    static let resizeDuration: Double = 0.32
}

/// The mini player, as Music's is: a small card with the cover, title and transport that keeps
/// above other windows. Pointing at it swaps the title for the window's controls, a More menu and
/// a glass capsule with Lyrics, Up Next and Volume; Volume turns the capsule into a slider in
/// place, and Lyrics or Up Next grow the window downward to show that pane under the transport.
///
/// Playback stays in the main window, where the player surface is mounted; this only asks the
/// shared model for transitions, as every other player does.
struct NativeMacMiniPlayer: View {
    static let windowID = "mini-player"
    @ObservedObject var store: NativeMacModelStore
    @Environment(\.accessibilityReduceMotion) private var systemReduceMotion

    var body: some View {
        NativeMacMiniPlayerContent(store: store, clock: store.model.clock)
            .frame(minWidth: NativeMacMiniPlayerLayout.minimumWidth,
                   maxWidth: NativeMacMiniPlayerLayout.maximumWidth,
                   // The window's height is the window's to set (see NativeMacMiniPlayerWindow);
                   // a content minimum would be counted below the title bar and add its height.
                   minHeight: 80,
                   maxHeight: .infinity,
                   alignment: .top)
            .preferredColorScheme(store.model.theme.colorScheme)
            .environment(\.goosicArtworkModel, store.model)
            .environment(\.goosicReduceMotion, systemReduceMotion || store.model.reduceMotion)
            .modifier(NativeMacWindowActivity())
    }
}

private struct NativeMacMiniPlayerContent: View {
    @ObservedObject var store: NativeMacModelStore
    /// The timeline's position, observed here because the model no longer publishes it.
    @ObservedObject var clock: PlaybackClock
    @Environment(\.openWindow) private var openWindow
    @Environment(\.dismissWindow) private var dismissWindow
    @Environment(\.goosicReduceMotion) private var reduceMotion

    enum Pane { case lyrics, queue }
    /// The window's controls that keyboard focus can land on.
    enum Control: Hashable { case more, lyrics, queue, volume, mute, timeline }

    @State private var pane: Pane?
    /// The pane drawn under the transport. It outlives `pane` by the length of the shrink: the
    /// queue is a `List`, and AppKit asserts when a table view is torn down while its window is
    /// in the live resize that the animated frame change starts.
    @State private var mountedPane: Pane?
    @State private var unmount: Task<Void, Never>?
    @State private var hovering = false
    @State private var volumeOpen = false
    @State private var timelineHovered = false
    @State private var scrubPosition: Double = 0
    @State private var isScrubbing = false
    @State private var hoverEnd: Task<Void, Never>?
    /// Which of the window's controls has keyboard focus. Tabbing into them brings them out, as
    /// pointing at the card does, so a keyboard user can reach More, the panes and Volume.
    @FocusState private var focusedControl: Control?

    private var model: GoosicAppModel { store.model }
    private var busy: Bool { model.accountOperationInProgress || model.playbackTransition != .idle }
    private var loading: Bool { busy || model.isLoadingTrack }
    private var canControl: Bool { model.currentTrack != nil && model.serviceConnected && !busy }
    private var canPlay: Bool { model.canPlayOrResume && model.serviceConnected && !busy }
    /// VoiceOver users cannot point at the card, so the controls stay out for them.
    private var alwaysRevealed: Bool { NSWorkspace.shared.isVoiceOverEnabled }
    private var revealed: Bool { hovering || volumeOpen || alwaysRevealed || focusedControl != nil }

    private var reveal: Animation? { reduceMotion ? .easeInOut(duration: 0.12) : .smooth(duration: 0.3) }

    var body: some View {
        VStack(spacing: 0) {
            header
                .frame(height: NativeMacMiniPlayerLayout.headerHeight)
            timeline
                .padding(.top, 6)
            transport
                .padding(.top, 2)
            if let mountedPane {
                paneContent(mountedPane)
                    .padding(.top, 10)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .move(edge: .top)))
            }
        }
        .padding(.horizontal, 16)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .background(NativeMacMiniPlayerMaterial().ignoresSafeArea())
        .background(
            NativeMacMiniPlayerWindow(
                expanded: pane != nil,
                showsWindowButtons: revealed,
                animate: !reduceMotion,
                hover: pointer
            )
        )
        .ignoresSafeArea()
        // More and the capsule are the window's toolbar items: only a toolbar item takes clicks
        // and drags in the title bar, which otherwise moves the window. They are drawn with the
        // card's own glass, without the toolbar's, so they fade with the hover as one piece.
        .toolbar {
            NativeMacTrailingSpacer()
            if #available(macOS 26.0, *) {
                ToolbarItem(placement: .primaryAction) { controls }
                    .sharedBackgroundVisibility(.hidden)
            } else {
                ToolbarItem(placement: .primaryAction) { controls }
            }
        }
        .modifier(NativeMacMiniPlayerToolbarChrome())
        .onExitCommand {
            withAnimation(reveal) { volumeOpen = false }
        }
        .animation(reduceMotion ? nil : .smooth(duration: 0.32), value: pane)
        .onChange(of: pane) { _, next in
            mountPane(next)
            model.setMiniPlayerLyricsOpen(next == .lyrics)
        }
        .onAppear { model.setMiniPlayerLyricsOpen(pane == .lyrics) }
        .onDisappear { model.setMiniPlayerLyricsOpen(false) }
    }

    private func mountPane(_ next: Pane?) {
        unmount?.cancel()
        unmount = nil
        if let next {
            mountedPane = next
            return
        }
        guard !reduceMotion else {
            mountedPane = nil
            return
        }
        // The pane is clipped away as the window shrinks; it leaves once the resize has ended.
        unmount = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(Int(NativeMacMiniPlayerLayout.resizeDuration * 1000) + 80))
            guard !Task.isCancelled, pane == nil else { return }
            var quiet = Transaction()
            quiet.disablesAnimations = true
            withTransaction(quiet) { mountedPane = nil }
        }
    }

    private func pointer(inside: Bool) {
        hoverEnd?.cancel()
        if inside {
            withAnimation(reveal) { hovering = true }
            return
        }
        // A short grace, so the pointer crossing the window's edge on its way to a menu does
        // not make the controls flicker away and back.
        hoverEnd = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(350))
            guard !Task.isCancelled else { return }
            withAnimation(reveal) {
                hovering = false
                // The keyboard is still in the controls: leave the slider where it is.
                if focusedControl == nil { volumeOpen = false }
            }
        }
    }

    // MARK: - Header

    /// The title shares its strip with the window's controls in the toolbar, and the two
    /// cross-fade, as in Music.
    private var header: some View {
        nowPlaying
            .opacity(revealed ? 0 : 1)
            .blur(radius: revealed && !reduceMotion ? 6 : 0)
            .scaleEffect(revealed && !reduceMotion ? 0.97 : 1, anchor: .leading)
            .allowsHitTesting(!revealed)
            .accessibilityHidden(revealed)
            .padding(.top, 8)
            .frame(maxHeight: .infinity, alignment: .top)
    }

    private var nowPlaying: some View {
        HStack(spacing: 12) {
            Button(action: showInGoosic) {
                cover
            }
            .buttonStyle(NativeMacPlayerButtonStyle())
            .help("Show in Goosic")
            .accessibilityLabel("Show in Goosic")

            NativeMacTrackNameMenu(model: model, onNavigate: showMainWindow) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    Text(subtitle)
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                .contentTransition(.opacity)
                .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: model.currentTrack?.id)
            }
            Spacer(minLength: 0)
        }
    }

    private var cover: some View {
        NativeMacCachedImage(url: model.currentTrack?.thumbnail, maxPixels: 160) { image in
            ZStack {
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(.quaternary)
                Image(systemName: "music.note")
                    .font(.system(size: 16, weight: .medium))
                    .foregroundStyle(.secondary)
                    .opacity(image == nil ? 1 : 0)
                if let image {
                    image.resizable().scaledToFill()
                        .transition(.opacity)
                }
            }
            .animation(reduceMotion ? nil : .easeInOut(duration: 0.3), value: image == nil)
        }
        .id(model.currentTrack?.thumbnail)
        .transition(.opacity)
        .frame(width: 40, height: 40)
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        .shadow(color: .black.opacity(0.18), radius: 3, y: 1)
    }

    private var title: String {
        if model.isAdvertisement { return "Advertisement" }
        return model.currentTrack?.title ?? "Not Playing"
    }

    /// "Artist — Album", as Music writes it under the title.
    private var subtitle: String {
        if busy { return "Preparing playback…" }
        guard let track = model.currentTrack else { return model.canPlayOrResume ? "Ready to play" : "Choose a song in Goosic" }
        let parts = [track.artist, track.album].filter { !$0.isEmpty }
        return parts.isEmpty ? model.nowPlayingSubtitle : parts.joined(separator: " — ")
    }

    /// More and the capsule, at the toolbar's trailing edge after the traffic lights.
    private var controls: some View {
        NativeMacGlassGroup {
            HStack(spacing: 8) {
                more
                capsule
            }
        }
        .opacity(revealed ? 1 : 0)
        .blur(radius: revealed || reduceMotion ? 0 : 6)
        .scaleEffect(revealed || reduceMotion ? 1 : 0.97, anchor: .trailing)
        .allowsHitTesting(revealed)
        .accessibilityHidden(!revealed)
        .animation(reveal, value: revealed)
    }

    private var more: some View {
        Group {
            if let track = model.currentTrack {
                NativeMacPlaybackMenu(model: model) {
                    Menu {
                        Button("Show in Goosic", systemImage: "arrow.up.left.and.arrow.down.right", action: showInGoosic)
                        Divider()
                        Button("Import Timed Lyrics…", systemImage: "text.badge.plus") {
                            NativeMacLyricsImport.open(model: model)
                        }
                        NativeMacTrackMenuItems(track: track, model: model, includePlay: false)
                    } label: {
                        Image(systemName: "ellipsis")
                            .font(.system(size: 13, weight: .bold))
                            .frame(width: 34, height: 34)
                            .contentShape(Circle())
                    }
                    .menuStyle(.button)
                    .buttonStyle(NativeMacPlayerButtonStyle())
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .focused($focusedControl, equals: .more)
                    .modifier(NativeMacGlassCircle())
                    .help("More")
                    .accessibilityLabel("More playback actions")
                }
                .equatable()
            } else {
                Button(action: showInGoosic) {
                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                        .font(.system(size: 12, weight: .semibold))
                        .frame(width: 34, height: 34)
                        .contentShape(Circle())
                }
                .buttonStyle(NativeMacPlayerButtonStyle())
                .focused($focusedControl, equals: .more)
                .modifier(NativeMacGlassCircle())
                .help("Show in Goosic")
                .accessibilityLabel("Show in Goosic")
            }
        }
    }

    /// One glass capsule. Volume replaces the pane buttons inside it rather than opening a
    /// second control, so the capsule changes width in place and nothing else moves.
    private var capsule: some View {
        // Overlapping, so the capsule's width animates from one content to the other instead of
        // holding both side by side for the length of the change.
        ZStack(alignment: .trailing) {
            if volumeOpen {
                HStack(spacing: 2) {
                    NativeMacVolumeSlider(value: model.isMuted ? 0 : model.volume, isEnabled: !busy, fill: .labelColor) {
                        model.setVolume($0)
                    }
                    .frame(width: 118)
                    .padding(.leading, 10)
                    Button(action: model.toggleMuted) {
                        capsuleGlyph(model.isMuted ? "speaker.slash.fill" : "speaker.wave.2.fill", active: false)
                    }
                    .buttonStyle(NativeMacPlayerButtonStyle())
                    .focused($focusedControl, equals: .mute)
                    .help(model.isMuted ? "Unmute" : "Mute")
                    .accessibilityLabel(model.isMuted ? "Unmute" : "Mute")
                }
                .transition(reduceMotion ? .opacity : .opacity.combined(with: .scale(scale: 0.6, anchor: .trailing)))
            } else {
                HStack(spacing: 2) {
                    paneButton(.lyrics, "quote.bubble", "Lyrics")
                        .focused($focusedControl, equals: .lyrics)
                    paneButton(.queue, "list.bullet", "Up Next")
                        .focused($focusedControl, equals: .queue)
                    Button {
                        withAnimation(reveal) { volumeOpen = true }
                    } label: {
                        capsuleGlyph(model.isMuted ? "speaker.slash.fill" : "speaker.wave.2.fill", active: false)
                    }
                    .buttonStyle(NativeMacPlayerButtonStyle())
                    .focused($focusedControl, equals: .volume)
                    .help("Volume")
                    .accessibilityLabel("Volume")
                    .accessibilityValue(model.isMuted ? "Muted" : "\(Int((model.volume * 100).rounded())) percent")
                }
                .transition(.opacity)
            }
        }
        .padding(2)
        .modifier(NativeMacGlassCapsule())
        .animation(reduceMotion ? .easeInOut(duration: 0.12) : .snappy(duration: 0.34, extraBounce: 0.06), value: volumeOpen)
    }

    private func paneButton(_ target: Pane, _ symbol: String, _ title: String) -> some View {
        let active = pane == target
        return Button {
            pane = active ? nil : target
        } label: {
            capsuleGlyph(symbol, active: active)
        }
        .buttonStyle(NativeMacPlayerButtonStyle())
        .help(active ? "Hide \(title)" : title)
        .accessibilityLabel(title)
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    /// The pane that is showing is a filled circle in the neutral colour with its glyph in the
    /// opposite one, as the full player draws it.
    private func capsuleGlyph(_ symbol: String, active: Bool) -> some View {
        Image(systemName: symbol)
            .font(.system(size: 14, weight: .semibold))
            .modifier(NativeMacSymbolTransition(symbol: symbol))
            .foregroundStyle(active ? AnyShapeStyle(.background) : AnyShapeStyle(.primary))
            .frame(width: 32, height: 32)
            .background(active ? AnyShapeStyle(.primary) : AnyShapeStyle(.clear), in: Circle())
            .animation(reduceMotion ? nil : .smooth(duration: 0.22), value: active)
            .contentShape(Circle())
    }

    // MARK: - Timeline and transport

    private var timeline: some View {
        let total = max(model.duration, 1)
        let position = isScrubbing ? scrubPosition : min(model.displayedPosition, total)
        let thick = isScrubbing || timelineHovered || focusedControl == .timeline
        return VStack(spacing: 4) {
            GeometryReader { proxy in
                ZStack(alignment: .leading) {
                    Capsule().fill(.primary.opacity(0.16))
                    Capsule().fill(.primary.opacity(thick ? 0.9 : 0.7))
                        .frame(width: max(proxy.size.width * position / total, 0))
                }
                .frame(height: thick ? 8 : 5)
                .frame(maxHeight: .infinity)
                .contentShape(Rectangle())
                .onHover { inside in timelineHovered = inside && model.isSeekable }
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            guard model.isSeekable, !busy else { return }
                            isScrubbing = true
                            scrubPosition = min(max(value.location.x / proxy.size.width, 0), 1) * total
                        }
                        .onEnded { _ in
                            guard isScrubbing else { return }
                            model.seek(to: scrubPosition)
                            isScrubbing = false
                        }
                )
            }
            .frame(height: 14)
            HStack {
                Text(model.duration > 0 ? GoosicAppModel.timeText(position) : "--:--")
                Spacer()
                Text(model.duration > 0 ? "−" + GoosicAppModel.timeText(max(total - position, 0)) : "--:--")
            }
            .font(.system(size: 10, weight: .medium).monospacedDigit())
            .foregroundStyle(.secondary)
        }
        .opacity(model.isSeekable ? 1 : 0.5)
        .animation(reduceMotion ? nil : .snappy(duration: 0.2), value: thick)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Playback position")
        .accessibilityValue("\(model.elapsedText) of \(model.durationText)")
        .accessibilityAdjustableAction { direction in
            guard model.isSeekable, !busy else { return }
            let step = direction == .increment ? 10.0 : -10.0
            model.seek(to: min(max(position + step, 0), total))
        }
        // As on the full player: the timeline takes focus and the arrow keys move ten seconds.
        .focusable(model.isSeekable && !busy)
        .focused($focusedControl, equals: .timeline)
        .focusEffectDisabled()
        .onMoveCommand { direction in
            guard model.isSeekable, !busy else { return }
            if direction == .left { model.seek(to: max(position - 10, 0)) }
            if direction == .right { model.seek(to: min(position + 10, total)) }
        }
        .onChange(of: model.currentTrack?.id) { _, _ in isScrubbing = false }
    }

    private var transport: some View {
        HStack(spacing: 0) {
            control(model.shuffle ? "Turn shuffle off" : "Turn shuffle on", "shuffle", size: 15,
                    active: model.shuffle, secondary: true, action: model.toggleShuffle)
            Spacer(minLength: 4)
            control("Previous track", "backward.fill", size: 22, action: model.previous)
                .disabled(!canControl || model.isAdvertisement)
            Spacer(minLength: 4)
            Button(action: model.togglePause) {
                ZStack {
                    Image(systemName: model.isPaused ? "play.fill" : "pause.fill")
                        .font(.system(size: 28))
                        .modifier(NativeMacSymbolTransition(symbol: model.isPaused ? "play.fill" : "pause.fill"))
                        .opacity(loading ? 0 : 1)
                    if loading { ProgressView().controlSize(.small) }
                }
                .frame(width: 44, height: 40)
                .contentShape(Rectangle())
            }
            .buttonStyle(NativeMacPlayerButtonStyle())
            .accessibilityLabel(model.isPaused ? "Play" : "Pause")
            .accessibilityValue(loading ? "Loading" : "")
            .disabled(!canPlay)
            Spacer(minLength: 4)
            control("Next track", "forward.fill", size: 22, action: model.next)
                .disabled(!canControl || model.isAdvertisement)
            Spacer(minLength: 4)
            control(model.repeatMode.label, model.repeatMode == .one ? "repeat.1" : "repeat", size: 15,
                    active: model.repeatMode != .off, secondary: true, action: model.cycleRepeatMode)
        }
    }

    private func control(_ title: String, _ symbol: String, size: CGFloat, active: Bool = false,
                         secondary: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: size, weight: secondary ? .semibold : .regular))
                .modifier(NativeMacSymbolTransition(symbol: symbol))
                .foregroundStyle(secondary && !active ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
                .frame(width: 34, height: 34)
                .background(active ? AnyShapeStyle(.primary.opacity(0.14)) : AnyShapeStyle(.clear), in: Circle())
                .contentShape(Rectangle())
                .animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: active)
        }
        .buttonStyle(NativeMacPlayerButtonStyle())
        .accessibilityLabel(title)
        .accessibilityAddTraits(active ? .isSelected : [])
        .help(title)
    }

    // MARK: - Panes

    @ViewBuilder
    private func paneContent(_ pane: Pane) -> some View {
        VStack(spacing: 0) {
            Divider().opacity(0.6)
            switch pane {
            case .lyrics:
                NativeMacLyricsView(store: store, clock: model.lyricsClock, immersive: false, fontSize: 20)
                    .padding(.horizontal, -8)
            case .queue:
                // The panel keeps its own row inset; this lines its rows up with the card's edge.
                NativeMacQueuePanel(store: store)
                    .padding(.top, 10)
                    .padding(.horizontal, -8)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .clipped()
    }

    // MARK: - Routes back

    private func showMainWindow() {
        openWindow(id: "main")
        NSApplication.shared.activate(ignoringOtherApps: true)
    }

    /// Back to the full player in the main window, as the old mini player's button did.
    private func showInGoosic() {
        showMainWindow()
        if model.currentTrack != nil { model.setFullPlayerOpen(true) }
        dismissWindow(id: NativeMacMiniPlayer.windowID)
    }
}

/// No toolbar band and no title: the card's material runs up under the traffic lights.
private struct NativeMacMiniPlayerToolbarChrome: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 15.0, *) {
            content
                .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
                .toolbar(removing: .title)
        } else {
            content
        }
    }
}

/// The window's own translucent material, behind the whole card, as Music's mini player has.
/// AppKit swaps it for a solid fill when Reduce Transparency is on.
private struct NativeMacMiniPlayerMaterial: NSViewRepresentable {
    func makeNSView(context: Context) -> NSVisualEffectView {
        let view = NSVisualEffectView()
        view.material = .popover
        view.blendingMode = .behindWindow
        view.state = .active
        return view
    }

    func updateNSView(_ view: NSVisualEffectView, context: Context) {}
}

/// Keeps the mini player's window above others on every Space, hides its title, shows the
/// traffic lights only while the controls are out, and grows or shrinks the window from its
/// top edge when a pane opens or closes.
private struct NativeMacMiniPlayerWindow: NSViewRepresentable {
    let expanded: Bool
    let showsWindowButtons: Bool
    let animate: Bool
    /// Pointer entering and leaving the window, reported even while Goosic is not the active
    /// app: SwiftUI's own hover only tracks in the active app, and a mini player is used from
    /// whatever app is in front.
    let hover: (Bool) -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> WindowView {
        let view = WindowView()
        let coordinator = context.coordinator
        view.state = self
        view.hover = hover
        // The view joins its window after SwiftUI has made it, and a card nobody points at may
        // not update again; configuring from here is what keeps the first pass from being lost.
        view.joined = { [weak view] window in
            guard let state = view?.state else { return }
            coordinator.apply(state, to: window)
        }
        return view
    }

    func updateNSView(_ view: WindowView, context: Context) {
        view.state = self
        view.hover = hover
        context.coordinator.apply(self, to: view.window)
    }

    final class WindowView: NSView {
        var state: NativeMacMiniPlayerWindow?
        var joined: ((NSWindow) -> Void)?
        var hover: ((Bool) -> Void)?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let window { joined?(window) }
        }

        override func updateTrackingAreas() {
            super.updateTrackingAreas()
            for area in trackingAreas { removeTrackingArea(area) }
            addTrackingArea(NSTrackingArea(
                rect: .zero,
                options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                owner: self
            ))
        }

        override func mouseEntered(with event: NSEvent) { hover?(true) }
        override func mouseExited(with event: NSEvent) { hover?(false) }

        // Only a tracker: clicks go to the card above it.
        override func hitTest(_ point: NSPoint) -> NSView? { nil }
    }

    @MainActor
    final class Coordinator {
        private var window: ObjectIdentifier?
        private var expanded: Bool?
        private var buttonsShown: Bool?
        private var expandedHeight = NativeMacMiniPlayerLayout.defaultExpandedHeight
        /// Counts resizes, so an animation that a newer toggle replaced leaves the window limits alone.
        private var resizeGeneration = 0

        func apply(_ state: NativeMacMiniPlayerWindow, to window: NSWindow?) {
            guard let window else { return }
            if self.window != ObjectIdentifier(window) {
                self.window = ObjectIdentifier(window)
                expanded = nil
                buttonsShown = nil
                configure(window)
                // Installing the toolbar grows the frame to keep the content's height, after this
                // pass; the size is set again once it has.
                DispatchQueue.main.async { [weak self, weak window] in
                    guard let self, let window, let expanded = self.expanded else { return }
                    self.expanded = nil
                    self.resize(window, expanded: expanded, animate: false)
                }
            }
            keepTitleHidden(window)
            if expanded != state.expanded {
                resize(window, expanded: state.expanded, animate: state.animate && expanded != nil)
            }
            if buttonsShown != state.showsWindowButtons {
                let first = buttonsShown == nil
                buttonsShown = state.showsWindowButtons
                showButtons(state.showsWindowButtons, in: window, animate: state.animate && !first)
            }
        }

        /// Written once per window. Writing a property again, even to the value it already has,
        /// asks AppKit for another layout pass, which once fed a layout loop that crashed.
        private func configure(_ window: NSWindow) {
            window.level = .floating
            window.collectionBehavior.insert(.canJoinAllSpaces)
            window.collectionBehavior.insert(.fullScreenAuxiliary)
            window.styleMask.insert(.fullSizeContentView)
            window.titlebarAppearsTransparent = true
            window.titleVisibility = .hidden
            window.titlebarSeparatorStyle = .none
            window.isMovableByWindowBackground = true
            window.isOpaque = false
            window.backgroundColor = .clear
        }

        /// Checked on every pass, writing only what differs: SwiftUI has put the title back when
        /// it rebuilt the window's chrome, and an unchanged write still costs a layout pass.
        private func keepTitleHidden(_ window: NSWindow) {
            if window.titleVisibility != .hidden { window.titleVisibility = .hidden }
            if !window.titlebarAppearsTransparent { window.titlebarAppearsTransparent = true }
            if !window.styleMask.contains(.fullSizeContentView) { window.styleMask.insert(.fullSizeContentView) }
        }

        private func resize(_ window: NSWindow, expanded: Bool, animate: Bool) {
            resizeGeneration &+= 1
            let generation = resizeGeneration
            let wasExpanded = self.expanded == true
            self.expanded = expanded
            if wasExpanded {
                expandedHeight = max(window.frame.height, NativeMacMiniPlayerLayout.expandedMinimumHeight)
            }
            let layout = NativeMacMiniPlayerLayout.self
            let height = expanded ? expandedHeight : layout.collapsedHeight
            var frame = window.frame
            frame.size.width = min(max(frame.width, layout.minimumWidth), layout.maximumWidth)
            frame.origin.y = frame.maxY - height
            frame.size.height = height
            if let visible = window.screen?.visibleFrame, frame.minY < visible.minY {
                frame.origin.y = visible.minY
            }
            // AppKit counts content limits below the title bar, though the content runs under it,
            // so each limit is the window height less that bar. The limits that would stop the
            // move are lifted first and the final ones set after it.
            let bar = window.frame.height - window.contentRect(forFrameRect: window.frame).height
            window.contentMaxSize = NSSize(width: layout.maximumWidth, height: .greatestFiniteMagnitude)
            window.contentMinSize = NSSize(width: layout.minimumWidth, height: layout.collapsedHeight - bar)
            // A pane toggled again mid-animation starts a newer resize; the older one's limits
            // would then fight the size the newer one is moving to.
            let settle: @MainActor () -> Void = { [weak self, weak window] in
                guard let window, let self, self.resizeGeneration == generation else { return }
                if expanded {
                    window.contentMinSize = NSSize(width: layout.minimumWidth, height: layout.expandedMinimumHeight - bar)
                } else {
                    window.contentMaxSize = NSSize(width: layout.maximumWidth, height: layout.collapsedHeight - bar)
                }
            }
            guard animate else {
                window.setFrame(frame, display: true)
                settle()
                return
            }
            NSAnimationContext.runAnimationGroup { context in
                context.duration = NativeMacMiniPlayerLayout.resizeDuration
                context.timingFunction = CAMediaTimingFunction(controlPoints: 0.25, 0.1, 0.25, 1)
                context.allowsImplicitAnimation = true
                window.animator().setFrame(frame, display: true)
            } completionHandler: {
                MainActor.assumeIsolated { settle() }
            }
        }

        private func showButtons(_ shown: Bool, in window: NSWindow, animate: Bool) {
            let buttons: [NSButton] = [.closeButton, .miniaturizeButton, .zoomButton]
                .compactMap { window.standardWindowButton($0) }
            guard animate else {
                for button in buttons { button.alphaValue = shown ? 1 : 0 }
                return
            }
            NSAnimationContext.runAnimationGroup { context in
                context.duration = shown ? 0.22 : 0.3
                for button in buttons { button.animator().alphaValue = shown ? 1 : 0 }
            }
        }
    }
}
#endif
