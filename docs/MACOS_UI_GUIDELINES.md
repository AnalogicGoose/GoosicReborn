# macOS adaptation of the shared UI design

## Authority

This document is about the SwiftUI app in `apps/goosic-swift`, which stable releases ship and which
receives fixes only. The GPUI shell that replaces it takes its design from this app; its own choices
on the Mac are under *The GPUI shell* in [UI_DESIGN.md](UI_DESIGN.md#the-gpui-shell).

Read [UI_DESIGN.md](UI_DESIGN.md) first. It contains the required UI philosophy, component
behavior, layout, visual hierarchy and acceptance cases for every platform. This document
contains macOS implementation choices only; it must not become a second copy of the shared
policy. User corrections update the shared contract so Windows and Linux follow the same outcome.

## Native controls and materials

Use SwiftUI and AppKit. Search categories use a native segmented Picker and the query field
uses a capsule shape. Do not substitute custom text tabs, underline selection or hand-drawn
selected pills for the system selector. If a required native control is not exposed by SwiftUI,
use an NSViewRepresentable. On macOS 26 and later use Liquid Glass; on macOS 14 and 15 use
native material and control appearance. Reduced transparency uses a readable native fallback.
Do not imitate Liquid Glass with an unrelated opaque plate.

The full player sets a dark appearance for its own surface and every top/bottom control capsule.
When controls supply their own glass, hide the additional shared toolbar backing where the SDK
supports it. Preserve native titlebar dragging; a slider placed in that region must own its
interaction rather than moving the window. SF Symbols use aligned visual and hit canvases.

Full screen looks the same as a window. There AppKit moves the title bar and toolbar into a
separate toolbar window and fills each column's title-bar background with an opaque window
colour, ignoring `titlebarAppearsTransparent` and the hidden toolbar background, which drew a
solid band across the top of the catalog and the full player. The shell fades those background
views out after the window enters full screen, so the page and the full player's background run
under the floating controls exactly as they do in a window; the controls themselves stay where
they are, always visible, rather than hiding with the menu bar.

## Layout and interaction

The native NavigationSplitView owns navigation and the detail toolbar. The existing inspector
is a material column inside the detail; do not replace it with a nested split arrangement that
reintroduces constraint loops. One resize can choose a compact layout; it must not continuously
relayout catalog content during animation.

Search uses full-height scrolling content with measured initial clearance inside the content.
Its controls are an overlay without a fixed opaque header band or separator. Suggestions also
float. The player's volume capsule is an overlay without a layout footprint, keeps More
reachable and blocks covered targets. Follow the shared specification for action availability
and narrow layouts; these are not macOS-only preferences. Collection headers fall back to a
stacked cover and metadata arrangement when the inspector leaves too little space. Scrollable
pages measure the player and reserve its clearance inside their content. Track rows retain
selection by identity, support arrow-key navigation and Return playback, and expose selection
and playing state to accessibility. Settings applies the saved System, Light or Dark theme;
the full player keeps its intentional dark appearance.

Use contentTransition with symbolEffect replacement for Play/Pause. Keep the glyph mounted
while a command is pending so busy state does not destroy its transition identity. Control
press/state animation obeys both accessibilityReduceMotion and the app preference. Keyboard
seek and accessible adjustment remain available; the timeline's focus effect is restrained,
clears on Escape or completed pointer seek, and must not stick as a large blue outline.

Synced lyrics retain the Apple Music-like listening treatment: bold active text, softly blurred
and faded context, subtle scale transitions and top/bottom edge fades. Keep the immersive
viewport free of a permanent following switch. Manual exploration reveals sharp context and
an unobtrusive Resume lyrics action. Native lyric buttons remain keyboard-accessible; focused
lines and increased-contrast mode remove the softening. Motion respects the system/app setting.

## App icon

The app icon is the Icon Composer document `apps/goosic-swift/Goosic.icon`: a glass play
triangle over a blue gradient disc, on the system light fill. It is kept as layers rather than
as pictures because macOS 26 renders the Default, Dark, Clear and Tinted appearances from those
layers itself, following the icon style chosen in System Settings, and Tinted takes whatever
tint the person picked. No set of flattened images could follow that choice. `actool` compiles
the document into `Assets.car`, named by `CFBundleIconName`, and writes `Goosic.icns`, a
flattened Default rendering that macOS 14 and 15 read through `CFBundleIconFile`; those releases
have no icon appearances, so they show the light icon throughout, and `actool` gives that file
sizes up to 256 pixels only, which those releases enlarge for their largest Finder views. Both
the Xcode project and `tools/package-macos.sh` compile the same document, so there is one source
for the artwork.

The PNGs under `Resources/AppIcons` are exports of the same document in each appearance. Only
the Default one is used, and only by `swift run`, which has no app bundle and therefore no
compiled icon; the app sets it as the Dock image at launch. A bundle that carries
`CFBundleIconName` must never set `applicationIconImage`, because a runtime image replaces the
system's rendering and pins the Dock to one appearance. Change the artwork in Icon Composer and
re-export the PNGs from it, so the two never describe different icons.

## Verification

Use the shared acceptance matrix in UI_DESIGN.md. Also inspect native titlebar/toolbar behavior
in a window and in full screen (the green button), light browser versus dark full-player chrome, Liquid Glass and older-material paths, and an open
inspector at the smallest supported window. Check the packaged app's icon in the Dock and Finder
under each icon style in System Settings → Appearance (Default, Dark, Clear, Tinted), since only
a bundle shows it; `swift run` does not. Do not treat a Swift build as a visual check. When
the user is testing, report the build/test evidence and provide the rebuild instruction without
launching unrelated live sessions for them.
