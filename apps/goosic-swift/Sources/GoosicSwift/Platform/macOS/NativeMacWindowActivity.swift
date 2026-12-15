#if os(macOS)
import AppKit
import SwiftUI

/// Tells the views of one window whether anyone can see it.
///
/// A `TimelineView` keeps producing frames for a window that is hidden, minimised or entirely
/// covered, and closing the window keeps the music playing, so a lyric line redrawn at the
/// display's rate was the cost of listening with Goosic out of sight. Views that draw on a clock
/// read this value and stop while their frames would go nowhere.
struct NativeMacWindowActivity: ViewModifier {
    @State private var windowHidden = false

    func body(content: Content) -> some View {
        content
            .environment(\.goosicWindowHidden, windowHidden)
            .background(NativeMacWindowOcclusionReader { visible in
                if windowHidden == visible { windowHidden = !visible }
            })
    }
}

private struct GoosicWindowHiddenKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// Whether no part of the hosting window is on screen.
    var goosicWindowHidden: Bool {
        get { self[GoosicWindowHiddenKey.self] }
        set { self[GoosicWindowHiddenKey.self] = newValue }
    }
}

/// Reports the hosting window's occlusion state, which covers hiding the app, minimising the
/// window, closing it, another Space, and being fully covered by other windows.
private struct NativeMacWindowOcclusionReader: NSViewRepresentable {
    let onChange: (Bool) -> Void

    func makeNSView(context: Context) -> OcclusionView {
        let view = OcclusionView()
        view.onChange = onChange
        return view
    }

    func updateNSView(_ view: OcclusionView, context: Context) {
        view.onChange = onChange
    }

    final class OcclusionView: NSView {
        var onChange: ((Bool) -> Void)?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            // Selector observation needs no token and ends with the view.
            NotificationCenter.default.removeObserver(
                self, name: NSWindow.didChangeOcclusionStateNotification, object: nil)
            guard let window else { return }
            NotificationCenter.default.addObserver(
                self, selector: #selector(occlusionChanged),
                name: NSWindow.didChangeOcclusionStateNotification, object: window)
            report()
        }

        @objc private func occlusionChanged(_ notification: Notification) {
            report()
        }

        private func report() {
            guard let window else { return }
            let visible = window.occlusionState.contains(.visible)
            // Never during a view update: the first report arrives while SwiftUI installs the view.
            Task { @MainActor [weak self] in self?.onChange?(visible) }
        }
    }
}
#endif
