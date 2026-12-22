#if os(macOS)
/*
 * NativeMacFullPlayer.swift — the immersive full-screen player for the native macOS shell.
 *
 * Layout and behaviour ported from the previous Goosic application's full-screen player
 * (src/components/layout/player-bar.tsx, variant "fullscreen", and lyrics-view.tsx).
 *
 * Copyright (C) Oscar Mantilla, George Shyshov, and Goosic contributors.
 *
 * This program is free software: you can redistribute it and/or modify it under the terms of
 * the GNU General Public License as published by the Free Software Foundation, version 3.
 *
 * This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
 * without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
 * See the GNU General Public License for more details. A copy is in LICENSE-GPL-3.0 at the
 * repository root.
 */
import Accelerate
import AppKit
import ImageIO
import SwiftUI

/// Bakes one small texture off the main actor. Core Animation only sees the finished image.
enum NowPlayingArtworkTexture {
    private static let side = 128
    private static let rowBytes = side * 4
    private static let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue
        | CGBitmapInfo.byteOrder32Big.rawValue
    private static let colourSpace = CGColorSpace(name: CGColorSpace.sRGB)!
    @MainActor static var last: (file: URL, image: CGImage)?

    static func make(from file: URL) -> CGImage? {
        guard let source = CGImageSourceCreateWithURL(file as CFURL, nil),
              let cover = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: side,
              ] as CFDictionary),
              let context = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8,
                                      bytesPerRow: rowBytes, space: colourSpace, bitmapInfo: bitmapInfo),
              let bitmap = context.data else { return nil }

        let extent = CGRect(x: 0, y: 0, width: side, height: side)
        let scale = CGFloat(side) / CGFloat(min(cover.width, cover.height))
        let width = CGFloat(cover.width) * scale
        let height = CGFloat(cover.height) * scale
        context.setFillColor(gray: 0, alpha: 1)
        context.fill(extent)
        context.draw(cover, in: CGRect(x: (extent.width - width) / 2, y: (extent.height - height) / 2,
                                       width: width, height: height))

        let input = bitmap.assumingMemoryBound(to: UInt32.self)
        var warped = withExtendedLifetime(context) { textureMap.map { input[Int($0)] } }
        var blurred = Data(count: side * rowBytes)
        let result = warped.withUnsafeMutableBufferPointer { pixels in
            blurred.withUnsafeMutableBytes { output in
                var source = vImage_Buffer(data: pixels.baseAddress, height: UInt(side),
                                           width: UInt(side), rowBytes: rowBytes)
                var destination = vImage_Buffer(data: output.baseAddress, height: UInt(side),
                                                width: UInt(side), rowBytes: rowBytes)
                // A separable tent filter gives a wide, soft blur without a live GPU effect.
                let error = vImageTentConvolve_ARGB8888(&source, &destination, nil, 0, 0, 37, 37, nil,
                                                       vImage_Flags(kvImageEdgeExtend | kvImageDoNotTile))
                guard error == kvImageNoError else { return error }
                let rgba = output.bindMemory(to: UInt8.self)
                for index in stride(from: 0, to: rgba.count, by: 4) {
                    let red = Float(rgba[index])
                    let green = Float(rgba[index + 1])
                    let blue = Float(rgba[index + 2])
                    let luma = red * 0.2126 + green * 0.7152 + blue * 0.0722
                    rgba[index] = graded(red, luma: luma)
                    rgba[index + 1] = graded(green, luma: luma)
                    rgba[index + 2] = graded(blue, luma: luma)
                }
                return error
            }
        }
        guard result == kvImageNoError,
              let provider = CGDataProvider(data: blurred as CFData) else { return nil }
        return CGImage(width: side, height: side, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: rowBytes,
                       space: colourSpace, bitmapInfo: CGBitmapInfo(rawValue: bitmapInfo), provider: provider,
                       decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }

    /// Lifts midtones and bounds the brightest values behind white text. The ceiling is about
    /// four fifths of full brightness, as bright as Music's full-screen field runs: a ceiling near
    /// half (117) made every cover a dim, brownish wash.
    private static let toneCurve: [UInt8] = (0...255).map { value in
        UInt8((pow(Double(value) / 255, 0.85) * 204).rounded())
    }

    private static func graded(_ channel: Float, luma: Float) -> UInt8 {
        // Strong saturation, as Music's is: the blur and the blend of two turned copies both
        // pull colours toward each other, and without it the field greys out.
        let saturated = UInt8(clamping: Int((luma + (channel - luma) * 1.9).rounded()))
        return toneCurve[Int(saturated)]
    }

    /// Inverse texture coordinates for a local twist. The blur softens the rounded samples.
    private static let textureMap: [UInt16] = (0..<(side * side)).map { index in
        let centre = Double(side - 1) / 2
        let x = Double(index % side) - centre
        let y = Double(index / side) - centre
        let weight = max(0, 1 - hypot(x, y) / (Double(side) * 0.66))
        let angle = 2.9 * weight * weight
        let cosine = cos(angle)
        let sine = sin(angle)
        let column = min(side - 1, max(0, Int((centre + x * cosine - y * sine).rounded())))
        let row = min(side - 1, max(0, Int((centre + x * sine + y * cosine).rounded())))
        return UInt16(row * side + column)
    }
}

private struct NowPlayingArtworkBackground: NSViewRepresentable {
    let file: URL?
    let animate: Bool
    /// Playback is paused: the drift holds where it is and carries on from there on resume.
    let still: Bool

    func makeNSView(context: Context) -> ArtworkLayers { ArtworkLayers() }

    func updateNSView(_ view: ArtworkLayers, context: Context) {
        view.update(file: file, animate: animate, still: still)
    }

    @MainActor
    final class ArtworkLayers: NSView {
        private static let turn = 0.29
        private static let cycle: CFTimeInterval = 22
        private static let driftKey = "drift"
        private let base = CALayer()
        private let overlay = CALayer()
        private var animate = false
        private var still = false
        /// When the running drift began, in the overlay's time, and how far into its cycle.
        private var driftBegan: CFTimeInterval = 0
        private var driftOffset: CFTimeInterval = 0
        /// How far into its cycle the drift was when playback paused, while it is held.
        private var heldPhase: CFTimeInterval?
        private var file: URL?
        private var renderedFile: URL?
        private var renderTask: Task<Void, Never>?

        init() {
            super.init(frame: .zero)
            wantsLayer = true
            layer?.masksToBounds = true
            for texture in [base, overlay] {
                texture.contentsGravity = .resizeAspectFill
                texture.masksToBounds = true
                layer?.addSublayer(texture)
            }
            // Reorient the rear layer so it contributes different colour regions.
            base.transform = CATransform3DMakeScale(-1, -1, 1)
            overlay.opacity = 0.64
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("init(coder:) is unavailable") }

        func update(file: URL?, animate: Bool, still: Bool) {
            if self.file != file {
                self.file = file
                cancelRender()
                renderedFile = nil
                setImage(nil)
            }
            self.animate = animate
            self.still = still
            updateVisibility()
        }

        private func setImage(_ image: CGImage?) {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            base.contents = image
            overlay.contents = image
            CATransaction.commit()
        }

        private func cancelRender() {
            renderTask?.cancel()
            renderTask = nil
        }

        private func prepareArtwork() {
            guard let file, renderedFile != file, renderTask == nil else { return }
            if let last = NowPlayingArtworkTexture.last, last.file == file {
                renderedFile = file
                setImage(last.image)
                return
            }

            renderTask = Task { [weak self] in
                let render = Task.detached(priority: .utility) {
                    Task.isCancelled ? nil : NowPlayingArtworkTexture.make(from: file)
                }
                let image = await withTaskCancellationHandler {
                    await render.value
                } onCancel: {
                    render.cancel()
                }
                guard !Task.isCancelled, let self else { return }
                renderTask = nil
                renderedFile = file
                if let image { NowPlayingArtworkTexture.last = (file, image) }
                setImage(image)
                updateMotion()
            }
        }

        override func layout() {
            super.layout()
            let width = bounds.width
            let height = bounds.height
            guard width > 0, height > 0 else { return }

            // Allow for the diagonal sweep of each side and the travel around the off-centre pivot.
            let pivot = CGPoint(x: -0.22 * width, y: 0.19 * height)
            let excursion = 2 * hypot(pivot.x, pivot.y) * sin(Self.turn / 2)
            let crossAxis = sin(Self.turn)
            let scale = max(1.46,
                            1 + (height * crossAxis + 2 * excursion) / width,
                            1 + (width * crossAxis + 2 * excursion) / height)
            let centre = CGPoint(x: bounds.midX, y: bounds.midY)
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            base.bounds = CGRect(origin: .zero, size: bounds.size)
            base.position = centre
            overlay.bounds = CGRect(x: 0, y: 0, width: width * scale, height: height * scale)
            overlay.anchorPoint = CGPoint(x: 0.5 + pivot.x / overlay.bounds.width,
                                          y: 0.5 + pivot.y / overlay.bounds.height)
            overlay.position = CGPoint(x: centre.x + pivot.x, y: centre.y + pivot.y)
            CATransaction.commit()
        }

        override func viewWillMove(toWindow newWindow: NSWindow?) {
            NotificationCenter.default.removeObserver(self, name: NSWindow.didChangeOcclusionStateNotification,
                                                      object: window)
            if newWindow == nil { cancelRender() }
            super.viewWillMove(toWindow: newWindow)
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let window {
                NotificationCenter.default.addObserver(self, selector: #selector(updateVisibility),
                                                       name: NSWindow.didChangeOcclusionStateNotification, object: window)
            }
            updateVisibility()
        }

        private var visible: Bool { window?.occlusionState.contains(.visible) == true }

        @objc private func updateVisibility() {
            if visible {
                prepareArtwork()
            } else {
                cancelRender()
            }
            updateMotion()
        }

        private func updateMotion() {
            guard animate, visible, overlay.contents != nil else {
                stopDrift()
                return
            }
            if still {
                holdDrift()
            } else {
                startDrift()
            }
        }

        private func startDrift() {
            guard overlay.animation(forKey: Self.driftKey) == nil else { return }
            let now = overlay.convertTime(CACurrentMediaTime(), from: nil)
            let drift = CAKeyframeAnimation(keyPath: "transform.rotation.z")
            drift.values = [0, Self.turn, 0, -Self.turn, 0]
            drift.timingFunctions = Array(repeating: CAMediaTimingFunction(name: .easeInEaseOut), count: 4)
            drift.duration = Self.cycle
            drift.repeatCount = .infinity
            drift.beginTime = now
            drift.timeOffset = heldPhase ?? 0
            // The texture is 128 pixels across, blurred and enlarged, so its colour boundaries
            // move a few points a frame at most. Thirty frames a second looks the same as the
            // display's full rate and, on a 120 Hz screen, composites the window a quarter as
            // often; the lyrics and everything else still draw at the display's rate.
            drift.preferredFrameRateRange = CAFrameRateRange(minimum: 15, maximum: 30, preferred: 30)
            driftBegan = now
            driftOffset = heldPhase ?? 0
            heldPhase = nil
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            overlay.transform = CATransform3DIdentity
            overlay.add(drift, forKey: Self.driftKey)
            CATransaction.commit()
        }

        /// A paused player draws nothing on a clock: the drift stops where it is, rather than
        /// turning back to its start, and its place in the cycle is kept for the resume.
        private func holdDrift() {
            guard overlay.animation(forKey: Self.driftKey) != nil else { return }
            let now = overlay.convertTime(CACurrentMediaTime(), from: nil)
            heldPhase = (now - driftBegan + driftOffset).truncatingRemainder(dividingBy: Self.cycle)
            let angle = (overlay.presentation()?.value(forKeyPath: "transform.rotation.z") as? NSNumber)?
                .doubleValue ?? 0
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            overlay.transform = CATransform3DMakeRotation(angle, 0, 0, 1)
            overlay.removeAnimation(forKey: Self.driftKey)
            CATransaction.commit()
        }

        private func stopDrift() {
            heldPhase = nil
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            overlay.removeAnimation(forKey: Self.driftKey)
            overlay.transform = CATransform3DIdentity
            CATransaction.commit()
        }
    }
}

/// The cover at full size, with no frame: towards its edges it loses its detail and then itself,
/// into the artwork's colours behind it. A larger render when YouTube has one, the list thumbnail
/// meanwhile and whenever the larger one fails.
private struct NativeMacFullPlayerCover: View {
    let thumbnail: String?
    /// In the window's corner, where its leading side is whole; otherwise alone in the middle.
    let cornered: Bool

    var body: some View {
        NativeMacCachedImage(url: NowPlayingMesh.highResolutionVariant(of: thumbnail ?? ""), maxPixels: 1200) { larger in
            if let larger {
                dissolved(larger)
            } else {
                NativeMacCachedImage(url: thumbnail, maxPixels: 1200) { image in
                    if let image { dissolved(image) } else { Color.clear }
                }
            }
        }
    }

    private func dissolved(_ image: Image) -> some View {
        let picture = Color.clear.overlay { image.resizable().scaledToFill() }.clipped()
        return picture
            .overlay {
                // The detail goes before the picture does.
                picture.blur(radius: 26, opaque: true)
                    .mask {
                        ZStack {
                            gone(from: trailing, to: trailing + (1 - trailing) * 0.5, .leading, .trailing)
                            gone(from: foot, to: foot + (1 - foot) * 0.5, .top, .bottom)
                            if !cornered {
                                gone(from: trailing, to: trailing + (1 - trailing) * 0.5, .trailing, .leading)
                            }
                        }
                    }
            }
            .mask {
                stays(from: trailing, .leading, .trailing)
                    .mask { stays(from: foot, .top, .bottom) }
                    .mask {
                        if cornered { Color.black } else { stays(from: trailing, .trailing, .leading) }
                    }
            }
            // Drawn once for each cover: the colours that drift behind it do not draw it again.
            .drawingGroup()
    }

    private var trailing: Double {
        cornered ? ImmersiveLayout.dissolvesAcross : ImmersiveLayout.dissolvesAlone
    }
    private var foot: Double { ImmersiveLayout.dissolvesDown }

    private func gone(from: Double, to: Double, _ start: UnitPoint, _ end: UnitPoint) -> LinearGradient {
        ramp(from: from, to: to, start, end) { $0 }
    }

    private func stays(from: Double, _ start: UnitPoint, _ end: UnitPoint) -> LinearGradient {
        ramp(from: from + (1 - from) * 0.12, to: 1, start, end) { 1 - $0 }
    }
}

/// A soft ramp, so neither end of it can be seen as a line.
private func ramp(from: Double, to: Double, _ start: UnitPoint, _ end: UnitPoint,
                  _ opacity: (Double) -> Double) -> LinearGradient {
    let steps = 8
    return LinearGradient(stops: (0...steps).map { step in
        let part = Double(step) / Double(steps)
        return Gradient.Stop(color: .black.opacity(opacity(part * part * (3 - 2 * part))),
                             location: from + (to - from) * part)
    }, startPoint: start, endPoint: end)
}

/// What the cover runs into: itself, mirrored past its edges, out of focus and thinning out over
/// the moving colours, so the two are one picture with no place where the artwork stops.
private struct NativeMacFullPlayerContinuation: View {
    let thumbnail: String?
    let cover: CGSize
    /// In the window's corner, with nothing before it; otherwise it carries on to both sides.
    let cornered: Bool
    /// How far past the cover it reaches, from `ImmersiveLayout`.
    let continues: CGFloat

    private var before: CGFloat { cornered ? 0 : continues }
    private var width: CGFloat { before + cover.width + continues }
    private var height: CGFloat { cover.height + continues }

    var body: some View {
        // The list's own thumbnail: no detail of it is left to see.
        NativeMacCachedImage(url: thumbnail, maxPixels: 240) { image in
            if let image { carried(image) } else { Color.clear }
        }
        .frame(width: width, height: height)
        .offset(x: -before)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private func carried(_ image: Image) -> some View {
        ZStack(alignment: .topLeading) {
            ForEach(cornered ? [CGFloat(0), 1] : [-1, 0, 1], id: \.self) { side in
                ForEach([CGFloat(0), 1], id: \.self) { below in
                    Color.clear.overlay { image.resizable().scaledToFill() }.clipped()
                        .frame(width: cover.width, height: cover.height)
                        .scaleEffect(x: side == 0 ? 1 : -1, y: below == 0 ? 1 : -1)
                        .offset(x: before + side * cover.width, y: below * cover.height)
                }
            }
        }
        .frame(width: width, height: height, alignment: .topLeading)
        .clipped()
        // One picture before it is blurred, or each piece would keep its own edges.
        .drawingGroup(opaque: true)
        .blur(radius: 56, opaque: true)
        // As deep as the moving colours are, and no lighter: white text stands on this too.
        .saturation(1.4)
        .colorMultiply(Color(white: 0.76))
        .mask { fade(from: (before + cover.width) / width, .leading, .trailing) }
        .mask {
            if cornered { Color.black } else { fade(from: (before + cover.width) / width, .trailing, .leading) }
        }
        .mask { fade(from: cover.height / height, .top, .bottom) }
        // Drawn once for each cover, as the cover is.
        .drawingGroup()
    }

    private func fade(from: Double, _ start: UnitPoint, _ end: UnitPoint) -> LinearGradient {
        ramp(from: from, to: 1, start, end) { 1 - $0 }
    }
}

/// The cover running off the window's corner into its own colours, with the title, progress,
/// transport and volume over its foot, and lyrics or Up Next beside it.
/// Everything stays mounted beneath it, including the official player surface, so opening and
/// closing this never interrupts playback.
struct NativeMacFullPlayer: View {
    @ObservedObject var store: NativeMacModelStore
    /// The timeline's position, observed here because the model no longer publishes it.
    @ObservedObject var clock: PlaybackClock
    @Environment(\.goosicReduceMotion) private var reduceMotion
    /// The mini player has no slide. The main player starts backdrop motion after arrival.
    var surfaceSettled = true
    /// What the right-hand column shows: lyrics, the queue, or nothing, switched by the glass
    /// capsule at the bottom right as in Music.
    @SwiftUI.State private var rightPane: RightPane = .lyrics
    @SwiftUI.State private var lyricsMessage: String?

    enum RightPane { case lyrics, queue, none }
    @SwiftUI.State private var scrubPosition: Double = 0
    @SwiftUI.State private var isScrubbing = false
    @FocusState private var progressFocused: Bool

    private var model: GoosicAppModel { store.model }
    private var busy: Bool { model.accountOperationInProgress || model.playbackTransition != .idle }
    /// The spinner in Play's place; see the player bar's. It disables nothing.
    private var loading: Bool { busy || model.isLoadingTrack }
    private var canControl: Bool { model.currentTrack != nil && model.serviceConnected && !busy }
    /// Play also starts a restored queue's entry, which `canControl` does not count.
    private var canPlay: Bool { model.canPlayOrResume && model.serviceConnected && !busy }
    private var backdropFile: URL? { model.artworkFile(for: model.currentTrack?.thumbnail) }
    private var lyricsNotFound: Bool {
        model.lyrics == nil && !model.isLoadingLyrics && !model.lyricsFailed
            && model.lyricsStatus == "No lyrics were found for this track."
    }
    private var visibleRightPane: RightPane {
        lyricsNotFound && rightPane == .lyrics ? .none : rightPane
    }

    var body: some View {
        GeometryReader { proxy in
            NativeMacCoverAspectReader(thumbnail: model.currentTrack?.thumbnail) { aspect in
                let at = ImmersiveLayout.layout(size: proxy.size, aspect: aspect, controls: Self.controlsHeight,
                                                paneOpen: visibleRightPane != .none)
                ZStack(alignment: .topLeading) {
                    NativeMacFullPlayerContinuation(
                        thumbnail: model.currentTrack?.thumbnail,
                        cover: CGSize(width: at.cover_width, height: at.cover_height),
                        cornered: visibleRightPane != .none, continues: at.continues)
                        .offset(x: at.cover_x)

                    // Clicking the cover goes back, as it did in the previous Goosic.
                    Button(action: close) {
                        NativeMacFullPlayerCover(thumbnail: model.currentTrack?.thumbnail,
                                                 cornered: visibleRightPane != .none)
                            .frame(width: at.cover_width, height: at.cover_height)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help("Exit full-screen player")
                    .accessibilityLabel("Exit full-screen player")
                    .offset(x: at.cover_x)

                    // What the controls stand on, whatever the cover's foot looks like.
                    LinearGradient(stops: [.init(color: .clear, location: 0.45),
                                           .init(color: .black.opacity(0.4), location: 1)],
                                   startPoint: .top, endPoint: .bottom)
                        .allowsHitTesting(false)

                    Group {
                        if visibleRightPane == .lyrics {
                            // The full height of the window, as Music's lyrics are: lines pass
                            // under the top controls and fade out toward the bottom edge instead
                            // of stopping in a box above it.
                            NativeMacLyricsView(
                                store: store, clock: store.model.lyricsClock, immersive: true,
                                fontSize: NativeMacLyricMotion.fullPlayerSize(height: proxy.size.height))
                                .transition(.opacity)
                        } else if visibleRightPane == .queue {
                            NativeMacQueuePanel(store: store, immersive: true)
                                .padding(.top, 56)
                                .padding(.bottom, 72)
                                .transition(.opacity)
                        }
                    }
                    .frame(width: at.pane_width, height: proxy.size.height)
                    .offset(x: at.pane_x)

                    playerColumn
                        .frame(width: at.controls_width, height: Self.controlsHeight)
                        .offset(x: at.controls_x, y: at.controls_y)
                }
                .frame(width: proxy.size.width, height: proxy.size.height, alignment: .topLeading)
                .animation(reduceMotion ? nil : .smooth(duration: 0.35), value: aspect)
            }
        }
        .background(background)
        // Exit and Mini Player are window toolbar items (see `NativeMacRootView`), not overlays
        // here: this view runs under the transparent title bar.
        // Lyrics and Queue share one Liquid Glass capsule at the bottom right, as in Music; the
        // one showing is drawn filled.
        .overlay(alignment: .bottomTrailing) {
            NativeMacGlassGroup {
                HStack(spacing: 2) {
                    paneButton(.lyrics, "quote.bubble", "Lyrics")
                    paneButton(.queue, "list.bullet", "Up Next")
                }
                .padding(4)
                .modifier(NativeMacClearGlassCapsule())
            }
            .padding(18)
        }
        .overlay(alignment: .top) {
            if let lyricsMessage {
                Text(lyricsMessage)
                    .font(.subheadline.weight(.medium))
                    .padding(.horizontal, 18)
                    .padding(.vertical, 10)
                    .background(.regularMaterial, in: Capsule())
                    .padding(.top, 72)
                    .onAppear {
                        NSAccessibility.post(
                            element: NSApplication.shared,
                            notification: .announcementRequested,
                            userInfo: [
                                .announcement: lyricsMessage,
                                .priority: NSAccessibilityPriorityLevel.medium.rawValue,
                            ]
                        )
                    }
            }
        }
        .environment(\.colorScheme, .dark)
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.25), value: rightPane)
        .onChange(of: model.currentTrack?.id) { _, _ in isScrubbing = false }
        .onChange(of: model.lyricsStatus) { _, _ in
            if lyricsNotFound && rightPane == .lyrics {
                lyricsMessage = "Lyrics are not available for this song."
            }
        }
        .onAppear {
            if lyricsNotFound && rightPane == .lyrics {
                lyricsMessage = "Lyrics are not available for this song."
            }
        }
        .task(id: lyricsMessage) {
            guard lyricsMessage != nil else { return }
            try? await Task.sleep(for: .seconds(3))
            if !Task.isCancelled { lyricsMessage = nil }
        }
    }

    private func close() { model.setFullPlayerOpen(false) }

    private func paneButton(_ pane: RightPane, _ symbol: String, _ title: String) -> some View {
        let active = visibleRightPane == pane
        return Button {
            if pane == .lyrics && lyricsNotFound {
                lyricsMessage = "Lyrics are not available for this song."
                return
            }
            if pane == .lyrics && !active && model.lyricsFailed {
                rightPane = .lyrics
                model.retryLyrics()
                return
            }
            rightPane = active ? .none : pane
        } label: {
            Image(systemName: symbol)
                .font(.system(size: 15, weight: .semibold))
                // The showing pane is a filled light circle with a dark glyph, as Music draws it.
                .foregroundStyle(active ? Color.black.opacity(0.85) : Color.white)
                .frame(width: 34, height: 34)
                .background(active ? Color.white.opacity(0.9) : Color.clear, in: Circle())
                .animation(reduceMotion ? nil : .smooth(duration: 0.22), value: active)
                .contentShape(Circle())
        }
        .buttonStyle(NativeMacPlayerButtonStyle())
        .help(active ? "Hide \(title)" : title)
        .accessibilityLabel(title)
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    // MARK: - Background

    private var background: some View {
        ZStack {
            Color.black
            NowPlayingArtworkBackground(file: backdropFile,
                                        animate: !reduceMotion && surfaceSettled && model.fullPlayerOpen,
                                        still: model.isPaused)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
    }

    // MARK: - Player column

    /// How tall the title, the timeline, the buttons and the volume are together.
    private static let controlsHeight: CGFloat = 204

    private var playerColumn: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .center, spacing: 10) {
                NativeMacTrackNameMenu(model: model) {
                    VStack(alignment: .leading, spacing: 3) {
                        HStack(spacing: 6) {
                            Text(model.isAdvertisement ? "Advertisement" : (model.currentTrack?.title ?? "Nothing playing"))
                                .font(.title3.weight(.semibold))
                                .lineLimit(1)
                            if !model.isAdvertisement, model.currentTrack?.explicit == true {
                                Image(systemName: "e.square.fill")
                                    .font(.caption)
                                    .accessibilityLabel("Explicit")
                            }
                        }
                        Text(busy ? "Preparing playback…" : fullSubtitle)
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                Spacer(minLength: 0)
                // Like and More, each a small Liquid Glass circle beside the title, as in Music.
                NativeMacGlassGroup {
                    HStack(spacing: 8) {
                        Button(action: model.toggleLikeCurrentTrack) {
                            Image(systemName: model.isCurrentTrackLiked ? "heart.fill" : "heart")
                                .modifier(NativeMacSymbolTransition(symbol: model.isCurrentTrackLiked ? "heart.fill" : "heart"))
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(model.isCurrentTrackLiked ? AnyShapeStyle(.tint) : AnyShapeStyle(Color.white))
                                .frame(width: 30, height: 30)
                                .contentShape(Circle())
                        }
                        .buttonStyle(NativeMacPlayerButtonStyle())
                        .modifier(NativeMacGlassCircle())
                        .disabled(!model.canRateCurrentTrack || model.libraryOperationInProgress)
                        .help(model.isCurrentTrackLiked ? "Remove from Liked Music" : "Like")
                        .accessibilityLabel(model.isCurrentTrackLiked ? "Remove from Liked Music" : "Like")

                        if let track = model.currentTrack {
                            NativeMacPlaybackMenu(model: model) {
                                Menu {
                                    Button("Import Timed Lyrics…", systemImage: "text.badge.plus") {
                                        NativeMacLyricsImport.open(model: model)
                                    }
                                    NativeMacTrackMenuItems(
                                        track: track, model: model, includePlay: false
                                    )
                                } label: {
                                    Image(systemName: "ellipsis")
                                        .font(.system(size: 13, weight: .bold))
                                        .foregroundStyle(Color.white)
                                        .frame(width: 30, height: 30)
                                        .contentShape(Circle())
                                }
                                .menuStyle(.button)
                                .buttonStyle(NativeMacPlayerButtonStyle())
                                .menuIndicator(.hidden)
                                .fixedSize()
                                .modifier(NativeMacGlassCircle())
                                .help("More")
                                .accessibilityLabel("More playback actions")
                                .accessibilityIdentifier("fullPlayer.more")
                            }
                            .equatable()
                        }
                    }
                }
            }

            Spacer(minLength: 0)
            progress
            Spacer(minLength: 0)
            transport
            Spacer(minLength: 0)
            NativeMacFullPlayerVolume(store: store)
        }
    }

    /// "Artist — Album", as Music writes it under the title.
    private var fullSubtitle: String {
        guard let track = model.currentTrack else { return model.nowPlayingSubtitle }
        let parts = [track.artist, track.album].filter { !$0.isEmpty }
        return parts.isEmpty ? model.nowPlayingSubtitle : parts.joined(separator: " — ")
    }

    private var progress: some View {
        let total = max(model.duration, 1)
        let position = isScrubbing ? scrubPosition : min(model.displayedPosition, total)
        return VStack(spacing: 6) {
            GeometryReader { proxy in
                ZStack(alignment: .leading) {
                    Capsule().fill(.white.opacity(0.22))
                    Capsule().fill(.white.opacity(0.85))
                        .frame(width: max(proxy.size.width * position / total, 0))
                }
                .frame(height: isScrubbing ? 7 : 5)
                .frame(maxHeight: .infinity)
                .contentShape(Rectangle())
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
                            progressFocused = false
                        }
                )
            }
            .frame(height: 14)
            HStack {
                Text(GoosicAppModel.timeText(position))
                Spacer()
                Text("−" + GoosicAppModel.timeText(max(total - position, 0)))
            }
            .font(.caption.monospacedDigit())
            .foregroundStyle(.secondary)
        }
        .opacity(model.isSeekable ? 1 : 0.5)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: isScrubbing)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Playback position")
        .accessibilityValue("\(model.elapsedText) of \(model.durationText)")
        .accessibilityAdjustableAction { direction in
            guard model.isSeekable, !busy else { return }
            let step = direction == .increment ? 10.0 : -10.0
            model.seek(to: min(max(position + step, 0), total))
        }
        .focusable(model.isSeekable && !busy)
        .focused($progressFocused)
        .focusEffectDisabled()
        .overlay {
            if progressFocused {
                RoundedRectangle(cornerRadius: 4).stroke(.white.opacity(0.45), lineWidth: 1)
                    .allowsHitTesting(false)
            }
        }
        .onExitCommand { progressFocused = false }
        .onChange(of: model.currentTrack?.id) { _, _ in progressFocused = false }
        .onMoveCommand { direction in
            guard model.isSeekable, !busy else { return }
            if direction == .left { model.seek(to: max(position - 10, 0)) }
            if direction == .right { model.seek(to: min(position + 10, total)) }
        }
    }

    private var transport: some View {
        HStack {
            control(model.shuffle ? "Turn shuffle off" : "Turn shuffle on", "shuffle", size: 17, active: model.shuffle, action: model.toggleShuffle)
            Spacer()
            control("Previous track", "backward.fill", size: 24, action: model.previous)
                .disabled(!canControl || model.isAdvertisement)
            Spacer()
            playPause
            Spacer()
            control("Next track", "forward.fill", size: 24, action: model.next)
                .disabled(!canControl || model.isAdvertisement)
            Spacer()
            control(model.repeatMode.label, model.repeatMode == .one ? "repeat.1" : "repeat", size: 17,
                    active: model.repeatMode != .off, action: model.cycleRepeatMode)
        }
    }

    private var playPause: some View {
        Button(action: model.togglePause) {
            ZStack {
                Image(systemName: model.isPaused ? "play.fill" : "pause.fill")
                    .font(.system(size: 34))
                    .modifier(NativeMacSymbolTransition(symbol: model.isPaused ? "play.fill" : "pause.fill"))
                    .opacity(loading ? 0 : 1)
                if loading { ProgressView().controlSize(.regular) }
            }
            .frame(width: 52, height: 52)
            .contentShape(Rectangle())
        }
        .buttonStyle(NativeMacPlayerButtonStyle())
        .accessibilityLabel(model.isPaused ? "Play" : "Pause")
        .accessibilityValue(loading ? "Loading" : "")

        .disabled(!canPlay)
    }

    private func control(_ title: String, _ symbol: String, size: CGFloat, active: Bool = false,
                         action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: size))
                .modifier(NativeMacSymbolTransition(symbol: symbol))
                // `.tint` is the app's pink, set once at the root.
                .foregroundStyle(active ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
                .frame(width: 40, height: 40)
                .contentShape(Rectangle())
                .background(active ? Color.white.opacity(0.16) : .clear, in: Circle())
                .animation(reduceMotion ? nil : .easeOut(duration: 0.18), value: active)
        }
        .buttonStyle(NativeMacPlayerButtonStyle())
        .accessibilityLabel(title)
        .accessibilityAddTraits(active ? .isSelected : [])
        .help(title)
    }
}

/// The full-screen player's volume, under the transport: the speaker that mutes, the slider, and
/// the loud speaker.
struct NativeMacFullPlayerVolume: View {
    @ObservedObject var store: NativeMacModelStore

    private var model: GoosicAppModel { store.model }
    private var busy: Bool { model.accountOperationInProgress || model.playbackTransition != .idle }

    var body: some View {
        HStack(spacing: 10) {
            Button(action: model.toggleMuted) {
                Image(systemName: model.isMuted ? "speaker.slash.fill" : "speaker.fill")
                    .modifier(NativeMacSymbolTransition(symbol: model.isMuted ? "speaker.slash.fill" : "speaker.fill"))
                    .frame(width: 20, height: 22)
                    .contentShape(Rectangle())
            }
            .buttonStyle(NativeMacPlayerButtonStyle())
            .help(model.isMuted ? "Unmute" : "Mute")
            .accessibilityLabel(model.isMuted ? "Unmute" : "Mute")
            slider
            Image(systemName: "speaker.wave.3.fill")
                .accessibilityHidden(true)
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .disabled(busy)
    }

    private var shownVolume: Double { model.isMuted ? 0 : model.volume }

    private var slider: some View {
        NativeMacVolumeSlider(value: shownVolume, isEnabled: !busy, fill: .white) {
            model.setVolume($0)
        }
    }
}

/// AppKit's own `NSSlider`, which on macOS 26 draws the system Liquid Glass track and knob.
///
/// `value` and `onChange` are gains; the knob works in positions on the shared audio taper
/// (`VolumeTaper`), so half way up is quiet rather than nearly full volume.
struct NativeMacVolumeSlider: NSViewRepresentable {
    let value: Double
    let isEnabled: Bool
    /// The filled part of the track; the system accent when nil. The full player passes white, as
    /// Music's full-screen volume is, so the slider does not add a blue accent to the artwork.
    var fill: NSColor? = nil
    let onChange: (Double) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(onChange: onChange) }

    func makeNSView(context: Context) -> NSSlider {
        let slider = ScrollableVolumeSlider(
            value: VolumeTaper.position(forGain: value),
            minValue: 0,
            maxValue: 1,
            target: context.coordinator,
            action: #selector(Coordinator.changed(_:))
        )
        slider.isContinuous = true
        slider.controlSize = .small
        slider.isEnabled = isEnabled
        slider.setAccessibilityLabel("Volume")
        if let fill { slider.trackFillColor = fill }
        return slider
    }

    func updateNSView(_ slider: NSSlider, context: Context) {
        context.coordinator.onChange = onChange
        slider.isEnabled = isEnabled
        // While the knob is held it belongs to the hand: the model's echo of an earlier step, or
        // the player's report of its own volume, would otherwise pull it back mid-drag.
        guard !context.coordinator.isHeld else { return }
        let position = VolumeTaper.position(forGain: value)
        if abs(slider.doubleValue - position) > 0.001 {
            slider.doubleValue = position
        }
    }

    @MainActor
    final class Coordinator: NSObject {
        var onChange: (Double) -> Void
        private(set) var isDragging = false
        private var lastSent = Date.distantPast
        private var pending: Double?
        /// How often a drag reaches the player. Every step used to publish the model, run
        /// JavaScript in the web player and schedule a save, which is what made the knob lag.
        private static let interval: TimeInterval = 1.0 / 30.0

        init(onChange: @escaping (Double) -> Void) {
            self.onChange = onChange
        }

        @objc func changed(_ sender: NSSlider) {
            let gain = VolumeTaper.gain(atPosition: sender.doubleValue)
            let released = NSApp.currentEvent?.type == .leftMouseUp
            isDragging = NSApp.currentEvent?.type == .leftMouseDragged
                || NSApp.currentEvent?.type == .leftMouseDown
            // A click, a key or the wheel lands at once, and so does the end of a drag.
            guard isDragging, !released else {
                isDragging = false
                pending = nil
                send(gain)
                return
            }
            let wait = Self.interval - Date().timeIntervalSince(lastSent)
            if wait <= 0 {
                send(gain)
                return
            }
            let scheduled = pending != nil
            pending = gain
            guard !scheduled else { return }
            DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak self] in
                guard let self, let pending = self.pending else { return }
                self.send(pending)
            }
        }

        /// Whether the knob is still held; also true of nothing once the button is up, in case
        /// the slider ends a drag without a final action.
        var isHeld: Bool { isDragging && NSEvent.pressedMouseButtons & 1 != 0 }

        private func send(_ gain: Double) {
            pending = nil
            lastSent = Date()
            onChange(gain)
        }
    }
}

/// Uses the same model action for dragging, keyboard input and wheel adjustments.
private final class ScrollableVolumeSlider: NSSlider {
    override func scrollWheel(with event: NSEvent) {
        guard isEnabled else { return }
        let delta = event.scrollingDeltaY != 0 ? event.scrollingDeltaY : event.scrollingDeltaX
        guard delta != 0 else { return }
        let step = event.hasPreciseScrollingDeltas ? delta * 0.002 : (delta > 0 ? 0.05 : -0.05)
        doubleValue = min(max(doubleValue + step, minValue), maxValue)
        sendAction(action, to: target)
    }
}

/// Groups Liquid Glass shapes so they are drawn and morph together, as system controls are.
struct NativeMacGlassGroup<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        if #available(macOS 26.0, *) {
            GlassEffectContainer { content }
        } else {
            content
        }
    }
}

/// A transparent, interactive Liquid Glass circle; a thin material before macOS 26.
struct NativeMacGlassCircle: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 26.0, *) {
            // Clear, as the title-bar capsules are: Music's Like and More are light glass too.
            content.glassEffect(.clear.interactive(), in: .circle)
        } else {
            content.background(.ultraThinMaterial, in: Circle())
        }
    }
}

/// The full player's title-bar capsule (Close and Mini Player): clear Liquid Glass with
/// a light rim, as Music draws them over its full-screen background, rather than the regular
/// glass the player bar uses, which reads as a dark plate over a bright mesh.
struct NativeMacClearGlassCapsule: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 26.0, *) {
            content.glassEffect(.clear.interactive(), in: .capsule)
        } else {
            content
                .background(.ultraThinMaterial, in: Capsule())
                .overlay(Capsule().strokeBorder(.white.opacity(0.25), lineWidth: 0.5))
        }
    }
}

/// A transparent, interactive Liquid Glass capsule; a thin material before macOS 26.
struct NativeMacGlassCapsule: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 26.0, *) {
            content.glassEffect(.regular.interactive(), in: .capsule)
        } else {
            content.background(.ultraThinMaterial, in: Capsule())
        }
    }
}
#endif
