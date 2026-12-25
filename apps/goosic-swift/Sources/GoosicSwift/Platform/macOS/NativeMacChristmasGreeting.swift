#if os(macOS)
import AppKit
import SwiftUI

/// Goosic's Christmas greeting: a night with lights out of focus, a frosted bough with Goosic's
/// bauble on it, and snow. It is a sheet, so it takes Escape and the keyboard, and never lies over
/// another dialog. The bough is a picture made for it (`tools/christmas-artwork`).
struct NativeMacChristmasGreeting: View {
    let reduceMotion: Bool
    @Environment(\.dismiss) private var dismiss
    // A sheet may inherit its *parent* window's inactive SwiftUI appearance.
    // Observe the window that actually presents this greeting instead.
    @State private var foreground = false
    @State private var clock = SnowClock()

    nonisolated static let size = CGSize(width: 880, height: 600)
    private static let bough = CGSize(width: 838, height: 369)
    private static let picture = GoosicResources.bundle
        .url(forResource: "Christmas", withExtension: "heic")
        .flatMap { NSImage(contentsOf: $0) }

    /// Nothing moves for someone who asked for less motion, or while another window is in use.
    private var moving: Bool {
        !reduceMotion && foreground && !ProcessInfo.processInfo.isLowPowerModeEnabled
    }

    var body: some View {
        ZStack(alignment: .top) {
            LinearGradient(colors: [.init(hex: 0x050A1C), .init(hex: 0x1C3478)], startPoint: .top, endPoint: .bottom)
            // The warmth of a house, low down.
            LinearGradient(
                colors: [Color(hex: 0xC0562A).opacity(0.3), Color(hex: 0xC0562A).opacity(0)],
                startPoint: .bottom, endPoint: UnitPoint(x: 0.5, y: 0.58))
            scene { context, seconds in ChristmasScene.behind(context, seconds: seconds) }
            if let picture = Self.picture {
                Image(nsImage: picture)
                    .resizable()
                    .interpolation(.high)
                    .frame(width: Self.bough.width, height: Self.bough.height)
            }
            scene { context, seconds in ChristmasScene.before(context, seconds: seconds, bough: Self.bough) }
            words
        }
        .frame(width: Self.size.width, height: Self.size.height)
        .environment(\.colorScheme, .dark)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("christmas.greeting")
        .background(GreetingWindowFocus { active in
            if foreground != active { foreground = active }
        })
    }

    private func scene(_ draw: @escaping (GraphicsContext, Double) -> Void) -> some View {
        TimelineView(.animation(minimumInterval: 1 / 60, paused: !moving)) { timeline in
            let seconds = clock.tick(timeline.date, moving: moving)
            Canvas(opaque: false, rendersAsynchronously: false) { context, _ in draw(context, seconds) }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    private var words: some View {
        VStack(spacing: 0) {
            Spacer(minLength: Self.bough.height)
            Text("Merry Christmas")
                .font(.system(size: 52, weight: .bold))
                .accessibilityAddTraits(.isHeader)
            Text("Wherever you’re listening, we hope your day is warm, bright and full of music.")
                .font(.system(size: 16))
                .foregroundStyle(.white.opacity(0.82))
                .multilineTextAlignment(.center)
                .lineSpacing(3)
                .frame(maxWidth: 380)
                .padding(.top, 8)
            Button { dismiss() } label: {
                Text("Back to the Music")
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(.black)
                    .padding(.horizontal, 24)
                    .frame(height: 34)
                    .background(.white, in: .capsule)
                    .contentShape(.capsule)
            }
            .buttonStyle(.plain)
            .keyboardShortcut(.defaultAction)
            .padding(.top, 22)
            Spacer(minLength: 24)
        }
        .foregroundStyle(.white)
    }
}

/// The sheet itself, not the appearance inherited from the window underneath it, owns motion.
private struct GreetingWindowFocus: NSViewRepresentable {
    let changed: (Bool) -> Void

    func makeNSView(context: Context) -> Reader {
        let view = Reader()
        view.changed = changed
        return view
    }

    func updateNSView(_ view: Reader, context: Context) { view.changed = changed }

    final class Reader: NSView {
        var changed: ((Bool) -> Void)?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            let center = NotificationCenter.default
            center.removeObserver(self)
            guard window != nil else { return }
            // Notifications can arrive before AppKit updates keyWindow during a sheet transition.
            for name in [NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification,
                         NSWindow.didChangeOcclusionStateNotification,
                         NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification] {
                center.addObserver(self, selector: #selector(changedWindow(_:)), name: name, object: nil)
            }
            report()
        }

        @objc private func changedWindow(_ notification: Notification) { report() }

        private func report() {
            Task { @MainActor [weak self] in
                guard let self, let window else { return }
                let key = NSApp.keyWindow
                // Some AppKit versions mark the parent key while its attached sheet has focus.
                let hasFocus = key === window || (window.sheetParent != nil && key === window.sheetParent)
                changed?(NSApp.isActive && hasFocus && window.occlusionState.contains(.visible))
            }
        }
    }
}

/// Time in the scene. It runs only while the scene moves, so nothing jumps when it goes on.
@MainActor
private final class SnowClock {
    /// Begun a while ago, so the lights are not all at one point of their swell.
    private var passed = 40.0
    private var last: Date?

    func tick(_ now: Date, moving: Bool) -> Double {
        if moving, let last { passed += min(max(now.timeIntervalSince(last), 0), 0.1) }
        last = moving ? now : nil
        return passed
    }
}

/// What moves in the greeting: every place and strength follows from the time alone.
private enum ChristmasScene {
    private static let size = NativeMacChristmasGreeting.size
    private static let middle = CGPoint(x: 440, y: 485)

    /// The bulbs in the picture, as parts of its width and height, printed by `render.rs`.
    private static let bulbs: [(Double, Double)] = [
        (0.4492, 0.0412),
        (0.4134, 0.0170),
        (0.3793, 0.1381),
        (0.3425, 0.0461),
        (0.3057, 0.1219),
        (0.2713, 0.1719),
        (0.2403, 0.1188),
        (0.2050, 0.2613),
        (0.1676, 0.2210),
        (0.1340, 0.2610),
        (0.1055, 0.3889),
        (0.5490, -0.0073),
        (0.5878, 0.0603),
        (0.6252, 0.0863),
        (0.6599, 0.0272),
        (0.6957, 0.1535),
        (0.7335, 0.0911),
        (0.7685, 0.1231),
        (0.7994, 0.2261),
        (0.8304, 0.1522),
        (0.8680, 0.2749),
        (0.9019, 0.2873),
        (0.4627, -0.0223),
        (0.4170, 0.1398),
        (0.3690, 0.1039),
        (0.3216, 0.1908),
        (0.2770, 0.3426),
        (0.5529, 0.0144),
        (0.5981, 0.1172),
        (0.6405, 0.0702),
        (0.6863, 0.2295),
        (0.7309, 0.2575),
    ]

    /// A number between 0 and 1 that is always the same for the same two.
    private static func chance(_ of: Int, _ which: UInt32) -> Double {
        var n = UInt32(truncatingIfNeeded: of) &* 0x9E37_79B1 &+ which &* 0x85EB_CA77
        n = (n ^ (n >> 15)) &* 0x2C1B_3C6D
        n = (n ^ (n >> 12)) &* 0x297A_2D39
        return Double((n ^ (n >> 15)) >> 8) / Double(1 << 24)
    }

    private static func between(_ from: Double, _ to: Double, _ part: Double) -> Double {
        from + (to - from) * part
    }

    /// Nothing bright crosses the words: 0 at their middle, and 1 well clear of them.
    private static func clear(_ at: CGPoint) -> Double {
        let away = hypot((at.x - middle.x) / 620, (at.y - middle.y) / 230)
        return min(max(away - 0.55, 0), 0.45) / 0.45
    }

    /// How bright a light is, from 0 to 1: a slow swell of its own, never a blink.
    private static func twinkle(_ index: Int, _ seconds: Double) -> Double {
        let slow = sin(seconds * between(0.5, 1.1, chance(index, 64)) + chance(index, 65) * 2 * .pi)
        let quick = sin(seconds * 1.9 + chance(index, 66) * 2 * .pi)
        return 0.5 + 0.5 * (slow * 0.6 + quick * 0.4)
    }

    /// Lights far behind, more of them low down, as a village lies, and the furthest snow.
    static func behind(_ context: GraphicsContext, seconds: Double) {
        let colours: [UInt32] = [0xFF9A2E, 0xFF9A2E, 0xFFBE5C, 0xFFBE5C, 0x4F8DFF, 0xFF5A3C]
        for index in 0..<24 {
            let low = 1 - pow(chance(index, 201), 1.7)
            let at = CGPoint(x: chance(index, 200) * size.width, y: between(0.2, 1.02, low) * size.height)
            let reach = between(10, 34, pow(chance(index, 202), 2))
            let bright = between(0.5, 1, twinkle(index, seconds * 0.5))
            let strength = between(0.3, 0.6, chance(index, 203)) * bright * clear(at)
            let colour = Color(hex: colours[index % colours.count])
            // A lens gathers a little more light at the rim.
            let disc = Gradient(stops: [
                .init(color: colour.opacity(strength * 0.66), location: 0),
                .init(color: colour.opacity(strength * 0.72), location: 0.6),
                .init(color: colour.opacity(strength), location: 0.88),
                .init(color: colour.opacity(0), location: 1),
            ])
            context.fill(circle(at, reach), with: .radialGradient(disc, center: at, startRadius: 0, endRadius: reach))
        }
        snow(context, seconds: seconds, depth: 0, count: 74, radius: 0.7...1.3, speed: 16...27, strength: 0.3...0.6)
    }

    /// The glow of the bulbs, the shade behind the words, and the nearer snow.
    static func before(_ context: GraphicsContext, seconds: Double, bough: CGSize) {
        var glowing = context
        glowing.blendMode = .plusLighter
        for (index, bulb) in bulbs.enumerated() {
            let bright = twinkle(index, seconds)
            let at = CGPoint(x: (size.width - bough.width) / 2 + bough.width * bulb.0, y: bough.height * bulb.1)
            let reach = bough.height * between(0.075, 0.1, bright)
            let strength = between(0.1, 0.6, bright)
            let colour = Color(hex: 0xFFC676)
            let glow = Gradient(stops: [
                .init(color: colour.opacity(strength), location: 0),
                .init(color: colour.opacity(strength * 0.3), location: 0.35),
                .init(color: colour.opacity(0), location: 1),
            ])
            glowing.fill(circle(at, reach), with: .radialGradient(glow, center: at, startRadius: 0, endRadius: reach))
        }
        snow(context, seconds: seconds, depth: 1, count: 42, radius: 1.3...2.4, speed: 34...54, strength: 0.6...0.95)
        snow(context, seconds: seconds, depth: 2, count: 7, radius: 10...22, speed: 70...105, strength: 0.2...0.45)
    }

    private static func snow(
        _ context: GraphicsContext, seconds: Double, depth: UInt32, count: Int,
        radius: ClosedRange<Double>, speed: ClosedRange<Double>, strength: ClosedRange<Double>
    ) {
        for index in 0..<count {
            let of = { chance(index, $0 + depth * 16) }
            let radius = between(radius.lowerBound, radius.upperBound, of(0))
            let speed = between(speed.lowerBound, speed.upperBound, of(1))
            // It leaves at the foot and comes in again at the top, and both lie out of sight.
            let past = radius + 24
            let fall = size.height + past * 2
            let across = size.width + past * 2
            let y = (of(3) * fall + speed * seconds).truncatingRemainder(dividingBy: fall) - past
            let sway = sin(seconds * between(0.35, 0.8, of(4)) + of(5) * 2 * .pi)
            // A breath of wind to one side, stronger for what is nearer.
            var x = (of(6) * across + speed * 0.16 * seconds + sway * speed * 0.3)
                .truncatingRemainder(dividingBy: across)
            if x < 0 { x += across }
            let at = CGPoint(x: x - past, y: y)
            var bright = between(strength.lowerBound, strength.upperBound, of(2))
            if depth > 0 { bright *= between(0.12, 1, clear(at)) }
            if depth == 2 {
                // Past the lens, out of focus.
                let soft = Gradient(stops: [
                    .init(color: Color(hex: 0xE8F0FF).opacity(bright), location: 0),
                    .init(color: Color(hex: 0xE8F0FF).opacity(bright * 0.5), location: 0.5),
                    .init(color: Color(hex: 0xE8F0FF).opacity(0), location: 1),
                ])
                context.fill(circle(at, radius), with: .radialGradient(soft, center: at, startRadius: 0, endRadius: radius))
            } else {
                context.fill(circle(at, radius), with: .color(.white.opacity(bright)))
            }
        }
    }

    private static func circle(_ centre: CGPoint, _ radius: Double) -> Path {
        Path(ellipseIn: CGRect(x: centre.x - radius, y: centre.y - radius, width: radius * 2, height: radius * 2))
    }
}

private extension Color {
    init(hex: UInt32) {
        self.init(
            .sRGB, red: Double(hex >> 16 & 0xFF) / 255, green: Double(hex >> 8 & 0xFF) / 255,
            blue: Double(hex & 0xFF) / 255)
    }
}
#endif
