import Foundation
import GoosicShellSupportFFI

/// Where the full player puts the cover, the controls and the lyrics or Up Next.
///
/// The rule is `goosic-shell-support`'s `immersive` module, which the Windows and Linux shell asks
/// too. The cover starts at the window's corner and dissolves into the artwork's colours.
enum ImmersiveLayout {
    /// How far across and down the cover starts to dissolve, `DISSOLVES_ACROSS`,
    /// `DISSOLVES_ALONE` and `DISSOLVES_DOWN` in the module.
    static let dissolvesAcross = 0.64
    static let dissolvesAlone = 0.82
    static let dissolvesDown = 0.62

    static func layout(
        size: CGSize, aspect: Double, controls: Double, paneOpen: Bool
    ) -> GoosicImmersiveLayout {
        goosic_immersive_layout(size.width, size.height, aspect, controls, paneOpen ? 1 : 0)
    }
}
