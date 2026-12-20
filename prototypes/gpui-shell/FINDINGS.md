# GPUI shell spike: findings

**Verdict: go with conditions.** GPUI can carry Goosic's Windows and Linux shell with SparkGlass
as its material, and the Mac can stay on SwiftUI with native glass, as the owner's design goal
asks. The conditions are listed at the end. The largest are that Goosic would own a patched copy
of GPUI's renderer, and that the Windows and Linux playback hosts are not yet proven inside a
GPUI window.

Everything below was built and run on one Mac (Apple M5 Pro, 24 GB, macOS 27.3, rustc 1.100.1)
on 2026-12-20, against GPUI 0.3.0 from crates.io and SparkGlass v0.2.0. Nothing here ran on
Windows or Linux.

![The spike's Home screen](findings/home-glass.png)

## What was built

`prototypes/gpui-shell` is its own Cargo workspace, outside the root one, as `apps/goosic-linux`
is. It opens one window laid out like the Mac app's Home screen: a glass sidebar, two shelves of
cards, and a floating glass player pill. When it starts, it claims the playback lease from
`goosic-service` and plays one public song through a hidden official web view. The pill shows
the state that Rust acknowledged.

GPUI cannot draw glass as it ships. Its scene has a fixed set of primitives, none of which can
read the pixels behind it, and it draws with Metal on macOS, Direct3D 11 on Windows and wgpu on
Linux, while SparkGlass draws with OpenGL. The spike closes that gap by changing GPUI rather
than SparkGlass. The changed crates are vendored under `vendor/` and wired in through
`[patch.crates-io]`, and every change is marked `GOOSIC-SPIKE`.

- **A glass primitive.** `Window::paint_glass(bounds, radius, params)` adds a `PaintGlass` to
  the scene (`gpui/src/scene.rs`, `gpui/src/window.rs`, about 120 changed lines). It is ordered
  like any other primitive, so the content painted after it lands on top of it.
- **SparkGlass's own shaders, unported.** `gpui_renderer_wgpu/src/glass.rs` (790 new lines)
  rewrites `glass.frag`, `blur.frag` and `glass_mask.frag` mechanically into Vulkan-style GLSL 450
  at startup and hands them to wgpu's GLSL front end. When SparkGlass's look changes, the spike
  picks up the change with nothing ported by hand. The pass order is SparkGlass's own: copy the
  frame, blur it at half resolution, blur the shape mask, then draw the glass over the frame.
- **One renderer on every system.** On macOS, `gpui_platform_macos` now draws through GPUI's
  wgpu renderer on Metal instead of its Metal renderer (`wgpu_mac_renderer.rs`, 100 new lines),
  so the glass that is developed and screenshotted on this Mac is the same code that Linux runs.
  Windows still needs the same swap; see the Windows section.

Glass settings come from SparkGlass's presets (`GlassPreset::Card`, `PlayerPill` and `Circle`),
built at the display's scale exactly as the GTK shell builds them, so no number in the spike's
glass was retuned.

## 1. Playback through goosic-service

**Answered on macOS: it works, and Rust stays the authority.**

The spike starts the `goosic-service` binary built from this repository and follows the Mac
shell's flow: `state.get`, then `playback.claim` for `officialWebView` at the generation Rust
reported. It loads nothing until Rust grants the claim. After the grant, it creates a hidden
`WKWebView` configured as `OfficialPlaybackHost.makeWebView` configures one:

- the guest profile's data store;
- the shared Safari user-agent suffix;
- playback that needs no gesture;
- the shared observer script from `goosic-shell-support`, stamped with the new generation and a
  token for this load.

Every bridge message passes two checks. The handler first applies the Mac host's origin check:
the main frame of `https://music.youtube.com` and nothing else. Then the shared
`bridge::rejection_reason` checks the message against the load's token, generation, video and
sequence. Each accepted message goes to Rust as a `playback.sample` with a lease-wide sequence.
An advertisement is reported with the `advertisement` marker and is never skipped.

In the recorded run, the pill showed `playing · 0:01 / 3:33`, lease generation 1, and 69 samples
acknowledged by Rust. The low position after 69 samples suggests the guest session played an
advertisement first. That fits the advertisement rule, but the advertisement marker itself was
not captured in a screenshot.

![The pill while playing](findings/pill-playing.png)

**How GPUI hosts each system's web view.** The playback web view does not need to be visible,
only in a window, so it does not need GPUI's help:

- **macOS.** A one-pixel `WKWebView` is added under the window's `NSView`, taken from GPUI's
  `raw-window-handle`. GPUI's own `NativeView` would also work, but only on macOS.
- **Windows (not built).** The same idea is a WebView2 controller parented to the window's
  `HWND`, which `raw-window-handle` also gives.
- **Linux (not built).** This is the open risk. WebKitGTK needs GTK and a GLib main loop, and
  GPUI on Linux is a Wayland or X11 client with neither. The likely answers are a hidden GTK
  window with GLib's loop driven from GPUI's, or the web view in a small helper process. Neither
  was tried. WebKitGTK and Widevine still matter for any later service that needs DRM, as noted
  before this spike.

Left out compared with the Swift host: navigation policy, volume bootstrap, Now Playing, stall
recovery and page swaps. Sign-in was not tried. WebKit keeps data stores per application, so
this binary cannot reuse the installed app's sign-in.

## 2. Text

**Rendering: good. Input-method entry: not tested live.**

GPUI shapes text with Core Text on macOS (the spike needs `gpui_platform`'s `font-kit` feature,
without which it draws no text at all). Japanese, Korean, Arabic and colour emoji all rendered,
in the sidebar and in the card captions. Arabic joins correctly and reads right to left within
its line.

![Korean, Arabic and emoji captions](findings/text-scripts.png)

Two caveats:

- **No automatic right-to-left layout.** GPUI does not right-align or mirror a right-to-left
  paragraph by itself; the Arabic captions sit left-aligned like the English ones. An
  Arabic-language layout would be the shell's job.
- **One Arabic glyph needs checking.** In the sidebar at 15 points, the final yā' of أغاني looked
  dotless at 2x. Someone who reads Arabic should check it before it is called correct.

GPUI 0.3.0 ships no text field. Its `examples/input.rs` builds one on `EntityInputHandler`,
which maps to macOS's marked-text input client, and that is the path a search field would take.
The spike did not build that field. A Japanese input-method check means switching this Mac's
input source, so it is left to the owner.

## 3. VoiceOver

**Works, with two conditions.**

GPUI publishes an AccessKit tree. The spike labelled the sidebar items, the heading, the three
transport buttons and the now-playing line with `.id`, `.role` and `.aria_label`. The macOS
accessibility API then read them back with their roles, including the Japanese, Korean and
Arabic playlist names and a now-playing value that updated live
([`findings/voiceover-tree.txt`](findings/voiceover-tree.txt)). Speech was not checked with
VoiceOver itself.

- **Nothing is exposed until it is labelled.** The shelves, cards and captions were not
  labelled, and they are not in the tree. Every element needs a role and a label, which makes
  this a review rule for the shell, not a default.
- **The first request finds an empty window.** When an assistive technology first asks, GPUI
  answers with only the window and publishes the real tree on the next frame. A window that is
  not redrawing stays empty. In the idle run, the tree stayed empty across repeated queries. In
  the playing run, the first query was empty and the next, three seconds later, had all 13
  buttons. A shell would need to redraw when accessibility activates, or GPUI needs the fix
  upstream.

## 4. Cost

Measured with `footprint` (summed over every process that belongs to the app) and `top`
(average CPU over 15 seconds), release build.

| Measured | Total footprint | Total CPU | Shell process alone |
|---|---|---|---|
| Installed Goosic.app 0.4.8 beta 7, as found (audio output active) | 958 MiB, 7 processes | 4.9 % | 178 MB |
| Spike, idle (shell and service, no web view) | 144 to 151 MiB | 0 to 1.5 % | 142 MB |
| Spike, playing, glass on | 657 to 697 MiB, 6 processes | 8.0 to 11.2 % | 185 to 377 MB, 3.3 % CPU |
| Spike, playing, glass off | 547 MiB | 13.1 % | 224 MB, 2.5 % CPU |

The two apps' totals are not like for like:

- The installed app was measured in whatever state it was in. It runs three WebContent
  processes against the spike's two, and shows real artwork.
- The spike shows one screen of gradients.
- Most of the playing cost is WebKit's in both apps: 341 MB in the spike's playback WebContent
  process alone.

What the table does show:

- **A GPUI shell process costs about what the SwiftUI one does:** 142 MB idle, against 178 MB.
- **The glass adds about 0.8 points of CPU while playing,** because the spike redraws the whole
  window on every bridge sample.
- **The glass's memory cost is noisy, between 0 and 150 MB.** Its textures are four full-window
  and half-window targets, about 50 MB at this size. A real shell would redraw only on visible
  change, and could size the targets to the glass instead of the window.

The spike binary is 19.6 MB with debug symbols.

## 5. Stability

**The weakest answer.**

- **GPUI is pre-1.0 and promises no minimum Rust version.** It is Apache-2.0
  (zed-industries/gpui).
- **It is released rarely, and releases break.** There are 0.2.0 (October 2025), 0.2.2
  (October 2025), and 0.3.0 on 2026-12-09, eleven days before this spike. 0.3.0 split the
  platform layer into separate crates.
- **The Windows platform needs Direct3D 11.** Built without its `d3d11` feature, it refuses to
  open a window.
- **Linux runs on wgpu.** It works on Wayland and X11.
- **`NativeView` is macOS-only.**

What a GPUI shell would carry: the spike changes about 380 lines of GPUI and adds about 890,
across six vendored crates. Each GPUI release would mean replaying them. The glass primitive and
the Mac wgpu swap are small and contained. The renderer change touches the main render pass,
which is where upstream changes are most likely to conflict.

The glass translation has two unit tests (every SparkGlass shader translates and validates in
naga, and the uniform layout matches std140). Cargo will not run them from this workspace
because the vendored crate is not a member, so they have not run. The shaders' runtime
compilation and the rendered screenshots are the evidence that the translation works.

**Windows.** GPUI's Windows renderer is chosen in one file, `gpui_platform_windows/src/graphics.rs`
(82 lines). The interface is six methods: a session, `create_renderer(hwnd, font_params)`,
`draw`, `resize`, `sprite_atlas` and `gpu_specs`. A wgpu version would mirror
`wgpu_mac_renderer.rs` with a Win32 surface. It was not written, because nothing here could build
or run it: this Mac has no Windows target installed and no Windows machine. The glass would
then run on DX12 or Vulkan through the same code as macOS and Linux.

## Conditions for go

1. **Goosic owns a GPUI fork.** It contains the glass primitive, the glass pass, and wgpu on
   every system, and it has an owner who rebases it on each GPUI release. Proposing the glass
   primitive upstream would shrink it.
2. **Windows is proven on Windows.** That means the wgpu swap in `graphics.rs`, a WebView2
   controller parented to the window, and glass screenshots compared with this Mac's.
3. **Linux playback has a design.** WebKitGTK inside a GPUI process, or a helper process, built
   and heard playing on a real desktop.
4. **Accessibility is a rule, not a default.** Every element gets a role and a label, and GPUI's
   first-activation gap is fixed (redraw on activation, or an upstream patch).
5. **A text field with input-method support is built** and checked live in Japanese before any
   search screen depends on it.
6. **The Mac stays on SwiftUI.** That is the owner's design goal. GPUI runs on the Mac only to
   develop and check the Windows and Linux shell.

## Running it

```sh
cargo build -p goosic-service --release          # from the repository root
cd prototypes/gpui-shell && cargo run --release  # plays one public song
GOOSIC_SPIKE_IDLE=1 cargo run --release          # service started, nothing loaded
GOOSIC_SPIKE_NO_GLASS=1 cargo run --release      # same shell without the glass pass
```

To keep the spike's settings away from the installed app's, run it with `HOME` pointed at a
scratch folder.

## Licences

The vendored GPUI crates are Apache-2.0 and keep their `LICENSE-APACHE` files. SparkGlass's
shaders, copied into `vendor/gpui_renderer_wgpu-0.3.0/src/spark_glass/`, are MIT, with
SparkGlass's licence beside them. The spike itself is GPL-3.0-or-later, like the rest of Goosic.
