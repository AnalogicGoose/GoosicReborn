# The GPUI fork

These are six crates from GPUI 0.3.0 as published on crates.io (Apache-2.0; each keeps its
`LICENSE-APACHE`), patched for Goosic and wired in through `[patch.crates-io]` in the
workspace's `Cargo.toml`. Every change is marked `GOOSIC-SPIKE` in the source. Only the
rendering owner (Claude, per docs/GPUI_SHELL_PLAN.md) changes this directory; anyone else asks
in a pull request. When GPUI publishes a new release, the changes below are replayed on it, on
purpose and in one pull request, never piecemeal.

| Crate | Change | Why |
|---|---|---|
| all six | `[workspace]` appended to `Cargo.toml` | so Cargo does not mistake them for members of the repository's root workspace |
| `gpui` | `scene.rs`: a `Glass` primitive (`PaintGlass`, `GlassParams`, `GLASS_MARGIN`), ordered and batched like the others | GPUI's fixed primitives cannot sample what is behind them |
| `gpui` | `window.rs`: `Window::paint_glass(bounds, radius, params)` | how an element asks for glass |
| `gpui_renderer_wgpu` | `glass.rs` (new) and `spark_glass/` (SparkGlass's MIT shaders): translates SparkGlass's GLSL to Vulkan-style GLSL 450 at startup and runs its passes | SparkGlass's look, unported by hand |
| `gpui`, `gpui_renderer_wgpu` | `GlassParams::detail`, `softness` and `tone`, and `glass.frag`'s `u_detail`, `u_control_tone`, `u_panel_tone` and `u_tone_ends`: how much of the backdrop keeps its detail, how softly, and what becomes of its colours | macOS's Liquid Glass slider and increased contrast change them. The shader and the values (`spark_glass::Glass::params`) are SparkGlass's: change them there and copy the shader here |
| `gpui`, `gpui_renderer_wgpu` | `GlassParams::sidebar_page` and `sidebar.frag` (new): the sidebar's own material, fitted to macOS 27.3's | the Mac's sidebar is not Regular glass: it has no lens or rim, and takes in the colour of the covers beside it |
| `gpui_platform_macos` | `SIDEBAR_VARIANT` in `window/native_glass.rs`: a glass with `sidebar_page` set is AppKit's own sidebar glass, asked for by the private `_variant` when AppKit answers to it and regular glass otherwise | a split view's sidebar has this glass and no public name asks for it; regular glass is lighter and takes in no colour from beside it |
| `gpui`, `gpui_renderer_wgpu` | `GlassParams::opacity`, set by `paint_glass` from the element's own opacity, and `u_opacity` in `glass.frag` and `sidebar.frag` | a panel that fades in or out takes its glass with it |
| `gpui_renderer_wgpu` | `glass.rs`: each glass captures and blurs only the part of the window it can see (`Region`), and one that is clipped away is skipped | blurring the whole window for every small button held scrolling to 36 to 79 frames a second on a 120 Hz screen; it now keeps up |
| `gpui`, `gpui_renderer_wgpu` | `glass.rs`: glasses that share a place in the drawing order go through each blur pass together, the mask is kept only where another glass can see it, and a frame's uniforms are sent in one piece; `SMALL_GLASS`: a button's shadow does not count towards its place in the order, so all of a page's arrows share one | every glass took about eight passes over the window, most of what a scrolling page cost |
| `gpui` | `window.rs`: `MAX_INACTIVE_IMAGE_ATLAS_BYTES` is 16 MB, not 64 | pictures that have scrolled away are uploaded again from memory in less than a frame |
| `gpui` | `window.rs`: `Window::paint_transformed_glyph`, which `paint_glyph` now calls | the lyrics raise and swell single letters, by less than a pixel at a time |
| `gpui_renderer_wgpu` | `shaders.wgsl`: a monochrome sprite samples no further than its own tile | such a letter otherwise took in a hairline of the glyph beside it in the atlas |
| `gpui_platform_macos` | `touch.rs` (new) and `window.rs`: an `NSGestureRecognizer` that hands the screen's touches to GPUI, and drops the mouse events macOS sends for the same touch | macOS 27 gives direct touches to gesture recognizers only, and GPUI had none |
| `gpui_renderer_wgpu` | `wgpu_renderer.rs`: the main pass ends before a group of glasses, whose backdrop is then blurred, and resumes with the glasses themselves; the depth buffer starts again each time, so it needs no memory of its own; surface may be copied from; `new_from_core_animation_layer` on macOS | the glass pass needs the frame drawn so far |
| `gpui_renderer_wgpu` | `shaders.wgsl`: opaque quads draw in paint order when a frame has glass | glass must see what was painted before it |
| `gpui_renderer_wgpu` | `wgpu_context.rs`: Metal and DX12 backends allowed, not only Vulkan and GL; `Cargo.toml`: wgpu's `glsl` feature | one renderer on every system |
| `gpui` | `app.rs`: expose existing OS power-mode notifications as an App subscription and refresh cached mode on request | Mac theme can follow native Low Power Mode without a polling subprocess or a second OS observer |
| `gpui_renderer_wgpu` | `wgpu_context.rs`: `HardwareGpu`, `GpuPreference`, `hardware_gpus()`, `set_gpu_preference()`, and power-aware sorting in `adapter_priority` | lets Goosic pick the discrete GPU on AC and the integrated GPU on battery (or a pinned hardware GPU), while keeping `GPUI_DEVICE_ID` as the top override and falling back safely on surface failure |
| `gpui_renderer_wgpu` | `wgpu_context.rs`: `recovery_instance` and `recovery_backends`, used by `WgpuRenderer::recover`: a lost device on Windows is rebuilt without looking at OpenGL, unless it was drawing with it | wgpu starts OpenGL with the instance, and `glow` panics when the driver was just reset, so a graphics reset closed the app (issue #615); it belongs upstream |
| `gpui_platform_windows` | `window.rs`, `wgpu_graphics.rs`: `recover_if_lost`: after a lost device the scene is built again by a forced frame instead of drawn as it was, and a failed recovery is tried again | the old scene names pictures that went with the device, and an idle window had nothing to make it try again |
| `gpui_renderer_wgpu`, `gpui_platform_windows` | `wgpu_atlas.rs`: `release_device`, called by `recover` before it asks for a new device; `wgpu_graphics.rs`: a composed window's visual lets go of its swapchain; `events.rs`, `platform.rs`: the first window to find the loss has all the others recover too, and recovery comes before the scene is built | Direct3D 12 has one device per adapter in a process and gives the removed one back while anything holds it, so recovery could never succeed; it belongs upstream |
| `gpui_platform_macos` | `wgpu_mac_renderer.rs` (new), used instead of the Metal renderer | macOS draws with the same renderer as Linux, for development |
| `gpui`, `gpui_renderer_wgpu`, `gpui_platform_macos` | `window/native_glass.rs` (new), `NATIVE_GLASS`, `PaintGlass::native`, `Scene::glass_layers`, `WgpuRenderer::add_glass_layer`: on macOS 26 and later glass is AppKit's `NSGlassEffectView`, between two layers of the frame; `GOOSIC_NATIVE_GLASS=0` draws SparkGlass instead. With it on SparkGlass is never started | GPUI's own native views lie beneath its whole content, where glass has nothing to bend |
| `gpui` | `GlassParams::button`, `Scene::is_button_in_page`: a button painted before any glass is part of the page and drawn as a translucent fill, whether AppKit or SparkGlass draws the rest | AppKit's glass in the page changed the player's layer as songs passed beneath it, which flickered; SparkGlass follows so that the page looks the same on every system |
| `gpui_platform_macos` | `window.rs`: a floating window follows the pointer with a tracking area, as normal windows do | it only saw the pointer while it had the keyboard, so the mini player's controls did not come out until a click |
| `gpui_platform_macos` | `platform.rs`: a disabled menu item stays disabled, and `validateMenuItem:` lets its lock go when a tag has no action | AppKit asks again as a menu opens and enabled every item; the lock, held, hung the app |
| `gpui_platform_apple` | the Metal renderer ignores glass batches | it is no longer used, but must still compile |
| `gpui` | `elements/div.rs`: `aria_disabled`, which sets AccessKit's disabled flag | a control that is present but unavailable must say so to screen readers |
| `gpui` | test-support `app/test_context.rs`: dispatch a supplied accessibility `ActionRequest` to the normal window handler | exercise screen reader actions on real rendered nodes without a native adapter or audio; no production bridge change |
| `gpui_renderer_wgpu` | `wgpu_renderer.rs`: `Shown`: on macOS and Windows a surface is acquired, drawn and presented only when what it shows has changed, and the layers over native glass are told apart; `wgpu_atlas.rs`: `revision`, which changes when a picture is uploaded | moving lyrics presented the whole page under them sixty times a second, and macOS blurred it again for the glass each time |
| `gpui_renderer_wgpu` | `wgpu_renderer.rs`: a frame's instances are sent in one piece (`staged_instances`) | every write has a staging buffer of its own |
| `gpui_renderer_wgpu` | `spark_glass/blur.frag`: one bilinear tap for two texels, and only as many as the blur is wide, instead of 97; `glass.rs`: a wide blur is drawn at a quarter or an eighth of the frame (`level`) | the blur was most of what glass costs the GPU. Measured on an M5 Pro, a frame's glass takes 2.3 to 5 times less, and no pixel differs from before by more than 5 of 255; it belongs upstream |
| `gpui` | `scene.rs`: `glass_layers` is worked out once, as the scene is finished, and looks only at what lies between two glasses | it went over every primitive for every glass, three times a frame |
| `gpui` | `scene.rs`: `PrimitiveKind::max_shared_kind` maps `Glass` to `NativeView` | overlapping glasses must keep distinct draw orders so the upper surface samples the glass beneath it |
| `gpui_renderer_wgpu` | `glass.rs`: `GlassRenderer::groups` splits overlapping glass surfaces into separate groups | two overlapping glass surfaces with the same frost must not share a single backdrop capture or skip `u_stack_mask` |
| `gpui` | `window.rs`: high-rate input no longer presents an unchanged picture for a second | moving the pointer kept the whole pipeline running |
| `gpui` | `window.rs`: `Window::find_pointer` | a menu in a window of its own takes the pointer's moves, so the button under it stayed lit, with its tooltip up, after the menu had closed |
| `gpui` | `window.rs`: a cached view keeps its window control areas, and `Window::window_control_at_pointer` | a title bar drawn from the frame before no longer moved the window on Windows |
| `gpui_platform_windows` | `frame_demand.rs` (new): the vsync thread sleeps until `schedule_frame` or `frame_waker` asks for a frame, and looks at the windows four times a second otherwise | it invalidated every window at every vsync, so an idle window woke at the display's refresh rate |
| `gpui_platform_windows` | `wgpu_graphics.rs` (new) and a `wgpu` feature, on by default, that `graphics.rs` prefers; `d3d11` is off by default: windows draw through `gpui_renderer_wgpu` on Direct3D 12, keeping the redirection bitmap instead of DirectComposition unless a window opens see-through (next row) | Windows draws glass; the Direct3D 11 renderer is not vendored and cannot compile against the glass primitive. `platform.rs`: a window needs either renderer, not Direct3D 11 alone, or every start ends in a panic. A push to `test-build/**` opens it on Windows |
| `gpui`, `gpui_renderer_wgpu`, `gpui_platform_windows` | `WindowParams::transparent`; `WgpuSurfaceConfig::composition_visual`; `Composition` in `wgpu_graphics.rs`: a window that opens with a background other than opaque has no redirection bitmap and presents to a DirectComposition visual, whose alpha the desktop shows through. Every other window is as before | the mini player is see-through, and wgpu's swap chain for a plain window has no alpha |
| `gpui_platform_windows` | `window.rs`: a pop-up is a `WS_POPUP`, and `round_dwm_corners` asks Windows 11 to round and shade it | with a style of zero it was an overlapped window, whose caption edge showed as a dark line over the mini player's menu |
| `gpui_platform_macos` | `window.rs`: a transparent pop-up has no window shadow | AppKit shades the whole frame, and the shade showed through the clear part as a second panel round the menu |
| `gpui_platform_macos` | `window.rs`: a floating window stays when another app comes to the front (`setHidesOnDeactivate: NO`) | it is an `NSPanel`, which AppKit hides by default, so the mini player vanished whenever Goosic was not in front |

Known gaps in the fork, owned by the rendering lead:

- The touchscreen code is tested up to GPUI's own input. No one has yet put a finger on it.
- The spike saw the accessibility tree published only on the frame after the first request
  (prototypes/gpui-shell/FINDINGS.md, question 3). On 2026-12-20 an idle window answered its
  first query with the whole tree (47 lines), so the gap did not reproduce on macOS. It stays
  on the Narrator and Orca audit list until those confirm it.
- On Windows a window is see-through only if it opens that way. One that opens opaque cannot
  become transparent later.
