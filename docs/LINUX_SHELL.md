# The GTK Linux shell

> **Superseded.** Linux runs the GPUI shell since 0.5.0 beta 1, shipped as an AppImage; see
> [GPUI_SHELL_PLAN.md](GPUI_SHELL_PLAN.md). This document describes the GTK 4 shell it replaced.
> That code is kept on `platform/linux`. It last shipped as a Flatpak in the 0.4.8 betas, and
> no release builds it. It is kept because its reasons still matter: MPRIS, the desktop portals,
> WebKitGTK's sign-in and user agent, and seeking are problems the GPUI shell meets on the same
> desktops. "Now" and "what is left" below mean the GTK shell's last state.

`apps/goosic-linux` is the Linux application: a GTK 4 program written in Rust that replaces the
SwiftCrossUI build on Linux. It is step four of [the native-shell migration](NATIVE_SHELL_MIGRATION.md).
The plan says *what* replaces what; this document records how the Linux shell is built and why
each choice was made, so that the reasons survive the people who made them.

It is being written slice by slice on `platform/linux`. What exists browses and searches the
catalog, opens albums, artists and playlists, and plays through the official WebKitGTK host under
Rust's lease, with a queue, a now-playing bar, radio, and preferences that are saved and restored.
It draws catalog artwork, follows a light, dark or system theme, shows the queue and synced lyrics
beside the page, and has a settings screen that imports the previous Goosic's preferences. A page
the service can continue — Home and the other editorial routes — fetches its next part when the end of the list
comes into view, as the macOS continuation footer does, with only a small spinner while it loads and
a retry glyph if it failed, and a radio that runs out
follows its own station's cursor instead of seeding a new station from its last track. Only the rows
after the last unchanged one are replaced when a page grows, so appending never moves what is on
screen.

That playback has been heard rather than only compiled: a scratch harness asked the shell to play a
real track the way a Play button does, the advertisement in front of it was reported and not
skipped, validated samples from the page moved the bar through the song, and PipeWire showed the
WebKit process's uncorked stream. Running the same harness against empty storage found something
the Swift port never had to face: on a fresh profile YouTube Music loads the track paused and
waits. The shell therefore answers the first paused report of a load it was asked to play with a
single play request, once, so a pause the user makes afterwards is kept.

The official page is now the only thing that makes sound. Downloaded files once played through a
GStreamer pipeline of the shell's own, under a `localDownloadedFile` lease; protocol 0.5.0 removed
downloads from Goosic on every platform, and the pipeline, the Downloads screen and the lease
switching between page and file went with them
([#145](https://github.com/AnalogicGoose/GoosicReborn/issues/145)). The shell no longer links
GStreamer at all. The runtime still carries it, because WebKitGTK decodes the page's media through
it, but that is WebKit's dependency and not the shell's.

Accounts are real on Linux now, which the Swift port never managed. Add account releases whatever
plays and opens Google's sign-in in a window of its own, whose cookies land in a staging directory
and are written to SQLite explicitly, since a sign-in kept only in the network process's memory would
be gone at the next launch. Nothing is kept until Rust has stored the account, activated it, and the
staging has been moved into the account's profile; if any of the three fails, the account is removed
again and the staging deleted. Closing the window or letting it time out deletes the staging too —
twice, because WebKit's network process writes into the directory once more as it winds down — and
leftovers are swept at startup. Switching, signing out and removing rebind the player only once Rust
has confirmed, and removing an account deletes its profile after the player has let go of it. The
sign-in window has been opened, shown Google's page, closed and cleaned up under the harness. The
first real sign-in then showed the account in the window and never in the app: the shared
completion check was an older copy that looked for YouTube's `#avatar-btn` rather than YouTube
Music's `ytmusic-settings-button`, and the wait gave up after thirty seconds without noticing
YouTube Music's in-page navigation. The check is now the async one the Swift shell runs, called as an
async function, restarted on every URI change, and never overlapped with itself; against a page
imitating a signed-in YouTube Music it opens the account menu and is accepted, and against a
signed-out one it waits. The GTK shell now reads Home and Library through a muted WebKitGTK view
sharing the active account's network session. An expired session refuses the read rather than
passing guest shelves off as the account's own. A local live read succeeded with an existing
account profile; a fresh sign-in followed by those reads has not yet been checked in the Flatpak.

Both web surfaces judge only the main frame. WebKitGTK asks for a policy on every frame's navigation
without saying which frame it is, and an earlier version of this shell refused every navigation off
the player host — including the frames YouTube Music serves advertisements in, which turns a player
that reports advertisements into one that blocks them. The rule is now applied when the main frame's
load starts or is redirected, where the view's URI is the one being loaded, and a disallowed load is
stopped before it commits; subframes are left alone, and new windows are refused.

The media-player interface, the status icon and background mode are in too, and each was checked
against a real Plasma session rather than only compiled: `gdbus` read the MPRIS properties back as a
panel does and a `PlayPause` sent over the bus paused the page; the status icon registered with the
watcher and served its menu over dbusmenu; closing the window hid it while PipeWire kept the stream
uncorked, raising it brought it back, and the suspend inhibition appeared in the power manager's
list while music played. Everything still missing before this shell replaces the Swift Linux build
is listed under [What is left](#what-is-left).

## Linux alpha diagnostics: icons, lyrics and seeking

The November 24, 2026 desktop report compares the 0.4.3 Linux alpha under WSL with a
Plasma installation. The screenshots show missing-symbol placeholders for Explore, Liked
Music and Lyrics on Plasma. A GTK probe there selected Breeze Dark and could not resolve
`web-browser-symbolic`, `emote-love-symbolic` or `chat-message-new-symbolic`. Adwaita
resolved all three, and the Flatpak runtime already contains those assets. This is a lookup
failure rather than evidence that the user must install an icon package. The GTK
correction checks these essential symbols before constructing the shell and selects the
runtime's complete Adwaita icon theme for this application if any are absent. The desktop's
widget theme and appearance preferences remain responsible for the native controls.

The missing Lyrics symbol also hides the way to open that pane; `Ctrl+L` opens it directly.
There is a separate, reproduced lookup failure: the installed service returned
`lyricsNotFound` for the reported song's title with its trailing `(feat. …)` credit, while
the same title without that credit returned 29 synced LRCLIB lines. The shared
correction keeps the full title for the exact lookup and removes only a trailing, bracketed
feature credit for its existing search fallback. Artist, album and recording duration keep
their existing treatment, including the duration checks that withhold timing for another
recording. Live, remix and other version qualifiers must survive. Reusing the existing
search request also preserves the shell's request deadline rather than adding another pair
of network requests. This belongs in `goosic-lyrics` on development and serves every shell.

The length a lookup asks with is the one the player reports, as on Mac and Windows, because
YouTube Music may play another cut than the catalog row lists and lyrics timed to another length
run seconds off. A lookup made before the page confirms the song uses the catalog length; once
the real length is known and differs, the lyrics are looked up again, and what is on screen stays
until the answer comes. A second look that finds nothing keeps the first answer, advertisements
never count, and imported lyrics are never replaced.

The seek failure is specific to WebKitGTK's JavaScript worlds. The alpha calls the page's
`seekTo` function from the isolated observer world, where page-defined functions are not
visible. A local WebKitGTK fixture reproduced `seek-unsupported` in that world and
`seek-requested` in the page world with the same command. The correction executes
only the seek command in the page world. The observer and its message handler stay isolated;
the shell's advertisement, transition and bounded-position checks still gate requests, and
validated samples still confirm the resulting playback position. macOS already evaluates
its seek command in the page context, and Windows uses WebView2's page execution context;
the GTK world selection does not apply to those APIs.

The shared source and documentation changes are on `fix/lyrics-feature-credits`, cut from
development. The GTK source changes are on `fix/linux/icons-and-seeking`, cut from
platform/linux and fast-forwarded to the existing Linux alpha source. A local packaging
tree combines those changes without moving either long-lived branch. Both the changed
development workspace and that combined alpha workspace passed `make test`; the Rust
regression covers feature credits, Unicode and retained version qualifiers. A live request
to the rebuilt alpha service using the full reported title returned 28 synced LRCLIB lines.
The combined source built successfully in the GNOME 50 Flatpak SDK. Its 66 Linux unit tests
and two service integration tests passed; two opt-in tests remained ignored. The exported
local bundle, `Goosic-0.4.3-linux-alpha.1.local.1-linux-x86_64.flatpak`, was installed for the
user, and the same full-title request to its installed service returned 28 synced lines.
The local bundle is a patched alpha build, not a published release.

These checks do not establish visual or live playback acceptance. Quit and relaunch the app
to use the new binaries, then check missing icons on Plasma and WSL, open Lyrics in both
normal and full-player views, and seek by click, drag, keyboard and synced lyric line.
Advertisement restrictions and the isolated observer must still hold.

## Why GTK 4, and why not the alternatives

The deciding constraint is not the look of the application. It is the web engine. Official
playback is the YouTube Music page running inside an embedded WebKit view, with the page observer
injected into an isolated script world, a message handler the page cannot reach, one network
session per account so cookies never mix, and a navigation policy consulted on every load.
Sign-in is a second web view under the same policy. WebKitGTK provides every piece of that, and
the Swift Linux port has already proved it works — the three sign-in failures fixed during that
port were fixed against WebKitGTK and are encoded in the shared rules.

A canvas toolkit such as Slint or Flutter has no web view that can be embedded on Linux.
Embedding one means opening WebKitGTK in a second window anyway, which pays for both toolkits and
keeps the benefit of neither. Qt 6 would bring QtWebEngine, which is Chromium, with different
semantics for script worlds, profiles and navigation: every security argument in
[ARCHITECTURE.md](ARCHITECTURE.md) about the bridge and the login window would have to be made
again for a second engine, from Rust through `cxx-qt`. That would buy a native look on KDE Plasma
and nothing the product needs.

So the shell uses GTK 4 through `gtk4-rs`, WebKitGTK 6.0 through `webkit6`, and D-Bus through
`gio` — the same libraries the Swift port already binds by hand.
Because the shell is Rust, it links `goosic-shell-support` directly, with no foreign-function
boundary in the way.

The sluggishness of the SwiftCrossUI build on Linux came from that framework's layout pass, not
from GTK. `GtkListView` and `GtkGridView` recycle a small set of row widgets however long the
list is, which is what makes a thousand-track playlist cheap to scroll.

## Why not libadwaita

Libadwaita imposes GNOME's design language and deliberately ignores GTK themes. The shell is
meant to look at home on every desktop: Breeze on Plasma, which ships a GTK 4 theme, the desktop's
own theme on Xfce and COSMIC, and Adwaita on GNOME, where it is simply GTK 4's default. Plain
GTK 4 inherits whatever the desktop provides; libadwaita would make the application look like a
GNOME application everywhere.

Two costs come with that, and they are accepted knowingly. Libadwaita's adaptive widgets — split
views, breakpoints, toasts, preference pages — are not available, so the equivalents are built from
plain GTK. And following the system's light or dark preference needs GTK 4.20, whose
`gtk-interface-color-scheme` setting can be told light or dark for one application; before 4.20
only libadwaita did that. The Flatpak runtime makes 4.20 the floor, so this costs nothing in
practice. On Auto, `theme.rs` reads the desktop's preference from the settings portal itself and
tells GTK light or dark explicitly, rather than leaving GTK to read the desktop on its own: GTK's
own reading could differ (a theme with no dark variant, a sandbox without the portal), and then
GTK's menus, popovers and dialogs came out light in a dark window. Dialogs also take the main
window's light and contrast classes, and a desktop change reapplies all of it.
Menus are not GTK's `PopoverMenu`s. `ui::glass_popover` puts every menu, the window menu and
the artist's About card on a `GlassKind::Menu` SparkGlass surface, as the macOS menus sit on
material. A popover is a surface of its own, so `glass.rs` places it over the window scene from the
popup's position before it samples what lies under it; a popover over another window keeps the
tinted glass without that backdrop. New playlist, Edit Playlist and the delete confirmation are
Mac-style alert windows rather than GTK dialogs.
The choice is binary: initialising libadwaita replaces the stylesheet, so there is no taking a few
of its widgets without taking its look.

Two design rules follow. The window keeps the system's own titlebar rather than a GNOME-style
header bar — drawn by the window manager on X11 and by GTK on Wayland, styled by the theme either
way. The layout follows the macOS shell's composition: a grouped adaptive sidebar and the
Up Next or Lyrics panel sit over the content, and a compact transport capsule floats at the
bottom. Home presents song shelves as horizontally scrolling columns of four compact rows. GTK
uses neutral light and dark palettes with native controls, and the floating surfaces are frosted
glass, described [below](#frosted-glass-and-the-artwork-backdrop). Like macOS and Windows since 0.4.4,
it has no colour accent: icons, active controls, the playing queue row and a page's Play button
are drawn in the neutral primary colour, white in dark mode and near-black in light mode, and the
full player stays white on its dark surface in both. The playing cover takes the shape of its
picture in the player bar, the full player and the Mini Player, through `cover_aspect` and
`fit_cover` in `goosic-shell-support`: a song stays square and a music video is shown whole and
wide rather than cropped, while pausing still steps the cover back inside the same footprint. The adaptive
and immersive behavior follows [UI_DESIGN.md](UI_DESIGN.md).

## Frosted glass and the artwork backdrop

The dark appearance follows the Mac's: a #1E1E1E page beside a near-solid #262526 sidebar, a
#3F3E40 hairline between them, the selected row a step lighter at about #383838, and a #303030
player capsule. Secondary text is #9E9EA7 and cards #282828, from the Windows palette; light is
#FBFBFD with #5C5C66 secondary text. Every glass tint is a neutral grey, so the artwork is the only
strong colour on screen. The named colours are `@define-color` tokens at the top of `ui.css`.

Live blur needs a GPU. Each glass surface draws the page behind it again before blurring it, so
one frame draws the page several times, and the artwork backdrop blurs a cover larger than the
window. On GTK's Cairo renderer, which a machine without working GL falls back to, that ran on the
main thread at well over one core and starved the official player's audio until PulseAudio
reported underflows. When the window is realised the shell reads which renderer GTK picked; under
`GskCairoRenderer` the glass is drawn as solid neutral tints in the same palette, the backdrop is
left out and the cover behind the full player and Mini Player holds still, which took the idle
window from about 120% of a core to nothing in a Fedora WSL session. A GPU renderer keeps all three.

Playback itself still cost the CPU renderer about 40 ms a frame, and a probe in that session showed
why: the shell's own update work was a few milliseconds every five seconds, and nearly all of the
rest was GTK repainting what the updates had needlessly invalidated. Every playback refresh forced
a redraw of every glass surface, though without live blur nothing behind the glass can have
changed; re-set the same icons, which GTK 4 clears and re-measures even when the icon does not
change; refreshed the full player and the Mini Player while neither was open; and ran twice per
sample, once for the report and once for the service's acknowledgement, which repeats the lease
unchanged. Glass invalidation is now a no-op without live blur, icons, tooltips and labels are
written only when they differ, the hidden presentations catch up when they open, and an unchanged
lease no longer refreshes. On the same song, a frame went from about 40 ms to under 4 ms, the main
thread from about 89% to about 49%, and the shell from about 150% to about 80% of a core. What
remains is the hidden official page itself: its own animations make WebKit hand GTK some 40 frames
a second, each tiny but each waking the window. Asking WebKit to draw on the CPU with
`WEBKIT_SKIA_ENABLE_CPU_RENDERING` instead of through software GL made it worse, about 4.9 s of
painting in every five, so it is not used; hiding the page would stop the frames but changes how
YouTube treats a page nobody can see, which needs its own care.

GTK 4's CSS has no `backdrop-filter`, so a translucent fill over the page can only tint it, never
blur it. `glass.rs` gets the frosted look the other way round: a glass container snapshots the
sibling content behind its own bounds into GSK's render graph, clips it to its rounded shape, blurs
it there, and then draws a frosted veil, a highlight along the top edge and a thin rim before
snapshotting its own controls on top. The blur therefore happens in the renderer, on whatever GSK
backend the desktop gives GTK, and no pixel is read back on the main loop. The sidebar, the side
panel, the transport capsule in both its one-row and two-row forms, the search pill, the category
selector and the Full Player's and Mini Player's chrome are all glass. The Full Player's top
capsules and its Like and More circles are clear glass, as Music draws its full-screen chrome: a
light wash and rim over the blurred backdrop with no dark base of their own, and the volume fills
white rather than tinting the artwork. A guard stops a glass
surface from snapshotting another one inside it, which would recurse. High contrast skips the blur
and the transparency entirely and draws solid surfaces with crisp borders, as UI_DESIGN.md asks.

### Liquid Glass

On a GPU, glass is drawn by SparkGlass, Analogic Goose's Liquid Glass material, rather than by
GSK's blur. SparkGlass is a set of GLSL shaders that bend the scene through a curved bezel, split
its colours slightly at the rim, frost it, lay the tint fills and the light band over it and draw
the outline, matching the Figma "Liquid Glass - Regular" component: light at 0° and 25%,
refraction 70, depth 30, dispersion 20, frost 16 and splay 20. `goosic-linux` depends directly on
the `spark_glass` crate pinned to a stable release tag (`v0.1.0`, never `experimental`) using its
default `gl` feature without `reference` or `test-features`, so Macroquad and the test windows
stay out of the dependency graph. Desktop GLSL 1.50 restatement, `GlGlassRenderer::try_new` and
`destroy`, and the non-stacking outline all live upstream in `spark_glass`.

`liquid_glass.rs` is the host SparkGlass's architecture asks for. It makes one GDK GL context that
shares with GTK's and finds GL's entry points through the libepoxy GTK already loaded;
`spark_glass` restates the GLSL ES shaders as GLSL 1.50 when GDK hands out a desktop core
context, as it does on most desktops. For each frame, `glass.rs` renders the slice of window behind
the glass, 8 px wider than it on every side so refraction near the rim bends real content in, with
the window's own renderer, uploads it as SparkGlass's backdrop, and gets the result back as a GL
texture GSK composites without copying. The result is kept to the shape and its 1.5 px outline;
the Figma drop shadow, 0 8 48 at 25% on light glass and 0 18 48 at 45% on dark, is a GSK shadow
under it, because anything SparkGlass drew further out would cover neighbouring glass with a copy
of the page. Panels and the player use the large frost at full tint, the Full Player's clear chrome
SparkGlass's clear style. Each frame keeps its own renderer, and up to eight renderers of frames
that went away are kept for the next ones, so rebuilding a page's toolbar does not compile the
shaders again.

The upload is the one copy in the path, because GTK has no public way to give another GL context
the texture it rendered, and it is why bending is a setting: Settings, Advanced, Bend light through
glass. It is on unless turned off, kept in `$XDG_CONFIG_HOME/goosic/glass_bending`; off, or where no
GL 3.2 or GLES 3 context can be had, glass is the frosted GSK glass described above. The Cairo
renderer and high contrast never use SparkGlass.

On a screen of 2x or more, SparkGlass draws at three quarters of the screen's density
(`HIDPI_LIQUID_SHARE`, so 1.5x on a 2x screen) and GSK scales the result up. Glass is mostly
blurred backdrop, so this barely shows beyond a slightly softer rim, and it cuts the SparkGlass
share of a 2x frame by about a third. The clip around each surface still follows the screen's
own pixels. The frosted GSK glass does the same at half density (`HIDPI_FROST_SHARE`, so 1x on a 2x
screen): `glass.rs` renders what is behind each surface offscreen at that scale, then blurs the
smaller texture, which looks the same since a blur has no fine detail to lose.

How clear or tinted glass looks is a second setting, the Liquid Glass slider in Settings, General,
as on the Mac. It runs from 0 (clear) to 1 (tinted, the default) and is kept in
`$XDG_CONFIG_HOME/goosic/glass_tint`. Clear keeps 40% of the frost and 15% of the fill on
SparkGlass, and half the blur and 35% of the veil on the frosted GSK glass, so it works with bending
on or off.

`glass_bench.rs` measures what glass costs: an ignored test, `glass_draw_cost`, draws a window
with the Home page's eight glass surfaces over a busy backdrop and times forty fresh frames with no
glass, then with bending on and off at both ends of the slider, and splits Liquid Glass's share into
rendering what is behind, reading it back, SparkGlass's shader and the copy out. Run it under a
display with the renderer to measure:

    GSK_RENDERER=gl xvfb-run -a cargo test --release glass_draw_cost -- --ignored --nocapture

On Mesa's software GL (llvmpipe) at 1x, a frame takes about 10 ms without glass and 105 ms with
Liquid Glass, three quarters of it in SparkGlass's shader; bending off brings it to 78 ms tinted and
50 ms clear. At 2x, with SparkGlass drawn at 1.5x, a frame takes about 250 ms with bending on (332 ms when
it drew at the full 2x), and the frosted glass with bending off about 150 ms tinted and 100 ms
clear (460 and 250 ms when it blurred at the full 2x). Cairo draws flat glass whatever the settings, adding about 6 ms.
Software GL exaggerates every figure, so compare rows from the same machine.

## Messages and Debug mode

The Linux shell speaks the way the Mac app and Apple Music do. Under the song, the player bar
shows nothing unless there is something the listener can act on: a stall such as YouTube stopping
the video, or a short notice ("Added to Library.", "Choose a lyrics file smaller than 2 MB.") that
clears after five seconds. Failures read as one plain sentence ("Couldn't start the station.").
What the player reports about itself, such as "Play requested; waiting for the player to confirm."
or a refused lease, stays in `Player::status` and is shown only in Debug mode. So does an account
change that went as asked (signed in, signed out, switched, sign-in cancelled), since the account
menu already shows it; only a failed one is told on the bar.

Debug mode is in Settings, Advanced, with the Mac's wording ("Show technical details, status
messages, and full error text."). It is kept in `$XDG_CONFIG_HOME/goosic/debug_mode`, and
`GOOSIC_DEBUG=1` turns it on for one run. With it on, the player bar shows the status line, failures
carry the service's reason after a colon, the sidebar names why
the playback service is down, and the shell's diagnostics go to standard error through `diag!`.
With it off, the shell writes nothing to the terminal.

Behind the browser, `backdrop.rs` can still paint a full-bleed blurred crop of the playing cover
tinted with the window colour, the ambient backdrop the Mac draws, controlled by the saved
`artwork_background` setting. The Full Player and the Mini Player draw the cover's own colours at
full depth, as macOS and Windows do: `field.rs` follows the macOS `NowPlayingArtworkTexture` recipe
step for step. It fills the cover into a 128-pixel square, twists it most strongly at the centre,
blurs it with a 37-pixel tent made of two box passes each way, raises saturation 1.9 times and
grades it with a curve that caps the brightest channel at 204 of 255, so white text stays legible
without a grey veil. Over black, one copy of that texture fills the window upside down and a
second, larger copy at 64 percent sways 0.29 radians either way about an off-centre pivot over 22
seconds, sized so its edges never enter the window. The sway runs on the window's frame clock, so
it stops whenever the window is hidden or minimised, and reduced motion holds it still. High
contrast replaces the backdrop with solid black. `cover.rs` asks YouTube's image servers for a
larger cover than the row was given and samples an artist banner for its page tint.

## Word-timed lyrics

The lyrics panel beside the page and the one inside the Full Player are the same `LyricsPanel`,
and its motion comes from `goosic_shell_support::lyrics_motion`, the rule the Mac follows. When the
lyrics carry real word or segment timestamps, as LRCLIB's Lyricsfile 1.0 can, each word of the
active line fills progressively as it is sung, with a soft halo in the immersive view. A
line-timed song lights the whole active line. No word schedule is ever estimated from the text, as
[LYRICS_TIMING.md](LYRICS_TIMING.md) requires. Instrumental gaps show three animated dots. Lines
away from the active one are blurred by their distance from it, and come sharp under the pointer,
under keyboard focus, while the listener scrolls by hand, and always in high contrast. Following is
a spring anchored at 36% of the panel's height, and a manual scroll suspends it until Resume
lyrics is chosen. Lyrics are 48 pixels in the Full Player and 25 in the side panel, the sizes
UI_DESIGN.md gives every platform. Beside the cover the Full Player's lyrics take the window's full
height, passing under the top capsules, which float on their own so the gap between them still
scrolls the lyrics, and fading out gradually toward the bottom edge; they draw no scrollbar over
the artwork. The two columns take the Mac's proportions, through `layout::full_split`, a port of
Windows' `FullPlayerLayout.Split`: margins and the gap grow with the window, the cover's column
gets at most 44% of what is left (never under 300 pixels), the lyrics get the rest up to 768, and
the group is centred. A line of lyrics now holds a phrase rather than two or three words. Up Next
in that column stops at 520 pixels, as the Mac's does. The position between the page's half-second reports is interpolated so a word
does not jump.

Import Timed Lyrics opens the desktop's file chooser for a JSON timing file, validates it, and
applies it to the playing song for the current session only. It never uploads the file and never
changes the audio.

## The Mini Player

`mini_player.rs` is the compact window the Mac calls its mini player: 320 by 470 logical pixels,
with the Full Player's artwork backdrop and glass capsules, a cover that steps back when playback
pauses, and the same audio-taper volume curve as the main transport. It drives the existing leased
host and holds no playback of its own. Closing it hides it and never interrupts the music.

## Discord status

When Discord status is turned on in Settings, `discord.rs` shows the playing song on the
listener's Discord profile through the Discord desktop app's local IPC socket. Nothing goes from
Goosic to Discord's servers: the desktop app, already signed in, publishes the activity, and the
shell never sees a Discord credential. It uses the same public application ID as macOS and
Windows. The shell looks for the socket under `$XDG_RUNTIME_DIR`, the Discord Flatpak's
`app/com.discordapp.Discord` directory, the Snap's `snap.discord`, `$TMPDIR` and `/tmp`. All socket
work runs on its own thread, updates are coalesced to at most one every four seconds because Discord
ignores a client that writes faster, and a write that does not finish in half a second is
abandoned, so a stalled Discord never blocks the main loop. A song that Discord does not take,
because Discord is not open yet or has just restarted, is kept and offered again every fifteen
seconds until Discord answers or a newer change replaces it, so opening Discord after Goosic still
shows the song; macOS and Windows do the same.

## Now-playing notifications

When Now-playing notifications is turned on in Settings, `now_playing.rs` names each new song in a
desktop notification, as the Windows app does. It is off by default and kept in
`$XDG_CONFIG_HOME/goosic/now_playing_notifications`, a shell preference like Discord status. A song
is announced once, when the official player confirms it playing, and only while Goosic's window is
hidden or not the one in front; a song that starts in front is never announced later. Every
notification carries the same id, so each replaces the last instead of stacking, and turning the
setting off withdraws the one showing. It goes through `GNotification`, so inside the Flatpak it
uses the notification portal and needs no extra permission, and clicking it activates Goosic, which
brings the window back. Unlike Windows, GNotification cannot ask for silence; whether the
notification makes a sound is the desktop's choice.

## Editing the sidebar

Edit Sidebar, in Settings under Appearance and on a right-click in the sidebar, chooses which
destinations the sidebar shows and orders what is pinned to it, as the Windows app's Edit Sidebar
does. Search, Home and Settings are never offered for hiding, so the way back to the setting that
brings an item back cannot be hidden, and a heading leaves with the last item under it. A playlist,
album, artist or song is pinned from its page or its menu: the pin button beside a playlist's or
album's Play, the artist page's About menu, or Pin Song in a song's menu. Pins sit at the top of
the sidebar, at most thirty of them, in the order they were pinned; a right-click on one opens it,
moves it up or down, or unpins it, and the Edit Sidebar window does the same with buttons. A pinned
song plays; anything else opens its page.

`sidebar_prefs.rs` holds the rule without GTK, the same rule as Windows' `SidebarCustomization`,
with the same tags, so the two can be compared line by line. Both lists are kept in
`$XDG_CONFIG_HOME/goosic/sidebar.json`, a shell preference like Discord status, and a stored list is
cleaned on reading: unknown names, Home, duplicates, pins with no id or an unknown kind are dropped.
A pin keeps ids, a title and a cover address, never anything an account keeps private.

## An artist's top songs

An artist page lists its top songs once, through the shared `listed_tracks` and `listed_shelves`
rule, even when YouTube Music sends them both as tracks and as a list shelf. Under them, Show all
opens the playlist that holds every one of the artist's songs whenever the page names it, as the
Mac and Windows apps do.

## The page toolbar

An album, playlist or artist page has the toolbar the Mac draws over it, floating on the window
rather than scrolling with the page: a round Back button at the page's top-leading corner, and a
capsule at its trailing corner with Find in Playlist (on an album or playlist with songs), Share,
which copies the page's link, and More. Both are `GlassFrame`s on the window overlay, placed by
`Shell::apply_layout` inside the page's own edges, with Back stepping right of the sidebar button
when that floats at the window's corner. The capsule steps aside while the find bar is open in its
place. The page's artwork starts just under the toolbar.

More holds what the header used to carry as extra pills, in the Mac's order: Sort By for a
playlist, Shuffle, Start Radio, Pin or Unpin, then, with an account, Add to Library, Remove from
Library and Edit Playlist for a playlist or Subscribe and Unsubscribe for an artist, and Copy Link.
The header keeps only Shuffle and Play. `page_toolbar::PageMenu` reads the menu from the rows the
page drew, so it never knows more than the page does.

An artist page's hero runs edge to edge under that toolbar, from the window's top to the page's
sides, at the height `goosic_shell_support::hero::height` gives for the page's width. Its scrim
ends in the colour sampled from the picture's foot, and the page behind the rows takes that colour
for the hero's height before deepening toward black, in the dark appearance whatever the theme.
The Mac's blur and dissolve as the hero scrolls away are not drawn on Linux yet: the hero scrolls
with the page.

An album or playlist header is the Mac's: a 270 px cover with a soft shadow, a 32 px title, the
artist or owner as a 24 px byline that opens the artist when a song names them, then the facts and
the song count, such as "2011 · 12 songs, 48 min". `pages::header_lines` splits the subtitle the
way the Mac's `CollectionHeaderLines` does. Shuffle is a round button and Play a quiet frosted
capsule, as on the Mac, not a white pill. In a narrow page a 158 px cover stands above the text.

## Song rows

A song row is drawn the way the Mac draws it. A hairline runs under each row, starting after the
artwork or number so it never cuts through them. Hovering shows a play glyph over the artwork, and
the song playing now carries a speaker there instead; `ui::set_now_playing` marks and unmarks the
rows on screen as the song changes, without redrawing the list. An album numbers its songs in place
of artwork, and its rows name only the artist, since the page already names the album.

## Up Next

The side panel holds Lyrics or Up Next, with a two-part switch at its top as the Mac's inspector
has; the player bar's two buttons open the same panel on either side. Up Next is the Mac's: the
"From …" line, one Clear Up Next button with Undo beside it while the shared engine still offers
Undo, then the songs. Each row is the cover, the title and the artist, with a speaker on the song
playing (its title in semibold) and the length on the rest. There are no buttons on every row:
right-click, the Menu key or Shift+F10 opens Play, Move Up, Move Down and Remove from Up Next;
Alt+Up and Alt+Down move the focused row, as on Windows; and a row dragged onto another takes its
place. The song playing has no Remove, since removing it would stop the music. Clear Played is
gone, as neither the Mac nor Windows has it. In the full player, Up Next keeps clear of the top
and bottom capsules beside the cover rather than passing under them.

## The Search page

Before anything is typed, Search shows what the Mac and Windows show. Recently searched is a row
of 240 by 80 cards with corner 12 on a faint fill, each a history glyph beside the query on up to
two lines, with a plain Clear beside the heading. Browse categories are cards at least 200 wide and
150 high, with corner 12, a large faint glyph in the top corner and the name at the foot, each in
the shared category gradient that Windows' palette gives: Explore #326CB3 to #008FFF, Charts
#BD722F to #FF922A, Moods & genres #A92FB3 to #D929EE and New releases #B82E52 to #FF2D61. GTK has
no SF Symbols, so the glyphs are the nearest symbolic icons in the theme.

## Settings

Settings is split into the Mac's four tabs, chosen from a segmented switcher at the top: General
(Appearance, Content and Updates), Playback (Playback & Integrations, which holds autoplay, shuffle,
Discord status, notifications and Launch at login, then a note on the player controls), Accounts
(accounts and the previous install) and Advanced (motion and diagnostics, keyboard shortcuts and the
connection). The pane is at most 560 wide, the width of the Mac's Settings window, and sits centred
on a wider page; a narrower window gives it all the room there is.

General opens with the Mac's form, built in `appearance_settings.rs`: Appearance picks Light, Dark
or Auto (follow the desktop) from window thumbnails drawn with Cairo, and Liquid Glass shows a scene
with live glass buttons and a search pill over it and the clear-to-tinted slider under it. Each row
puts its label beside the control, or above it when the window is too narrow. GTK 4 without libadwaita has no
`AdwClamp`, so `max_width.rs` does that one job. Settings… in the account menu opens the Accounts
tab, since that menu is about accounts. The open tab is kept while the shell runs, so a re-render
after a change does not jump back to General.

Settings stays a page in the main window rather than a window of its own, because the shell's
routing, the sidebar's way back and the layout checks all treat it as a page. The groups keep the
card style of the rest of the shell rather than the Mac's right-aligned form columns.

## Right-click menus

A right-click opens the same menus the Mac and Windows apps give, built fresh on each click and
removed when they close. The Menu key or Shift+F10 opens a focused item's menu at its middle.

- **A song,** in a list or a shelf, gets the menu its More button already opens.
- **An album, playlist or artist card,** and a playlist in the sidebar, offers Open, Play, Shuffle
  and Pin, then Add to Library or Remove from Library for a playlist, or Subscribe or Unsubscribe
  for an artist, while an account is signed in, and Copy Link. A category card only opens.
- **The window's empty space** opens the controls the Mac app keeps in its Controls menu: Play or
  Pause, Next, Previous, Like Song, Shuffle and Repeat with their current setting, Lyrics, Queue,
  the Mini Player and the full player, Search, the sidebar, Settings, Check for Updates and Quit,
  each with its shortcut.

Copy Link follows the Windows app's addresses: `music.youtube.com/watch?v=` for a song, `playlist?
list=` with a leading `VL` removed for a playlist, `channel/` for an artist and `browse/` for an
album. Play and Shuffle on a card open its page and start once its songs are there; Windows starts
them without leaving the page on screen. Going somewhere else before the songs arrive calls it off.

## Launch at login

When Launch at login is turned on in Settings, Goosic starts when the listener signs in, as Launch
at startup does on Windows. A launch at sign-in carries `--background`: the shell, the service, the
media-player interface and the status icon all start, and the window stays hidden until Goosic is
launched again. Only the launch that starts the process can be quiet; any later launch shows the
window.

Inside the Flatpak the sandbox cannot reach `~/.config/autostart`, so `autostart.rs` asks the
Background portal, which writes and removes the entry itself and runs `goosic-linux --background`.
The portal cannot be asked what it holds, so the choice is also kept in
`$XDG_CONFIG_HOME/goosic/launch_at_login`, and every Background request carries it; without that,
the request made at startup to keep running with no window would turn the login item off again. A
native install writes `$XDG_CONFIG_HOME/autostart/io.github.analogicgoose.Goosic.desktop` itself,
and that file is the source of truth, so removing it in the desktop's own startup settings turns
the setting off here too. As on Windows, where only an installed copy is offered the choice, a
build run from a Cargo target directory is not offered it: it moves, and an entry pointing at a
build that is gone is a leftover nobody can find. A change that fails leaves the box as it was and
says so under it.

## Saved pages

`page_cache.rs` keeps a copy of every catalog page the shell has shown, the way the Mac and Windows
apps do, so a page opened before appears at once, even after a restart. Copies live in memory and
on disk, one folder per account and one for the signed-out catalog. Search results are never kept,
and a copy never keeps its continuation cursor, since a cursor goes stale with the session.

How long a copy is believed follows the Mac app's `CatalogFreshness`: the library for a minute, the
home page for five, categories and routes for fifteen, search for ten, artists for thirty, albums
and playlists for an hour. Within that time the copy is shown and nothing is asked. After it, the
copy is still shown and the page is asked for behind it. An answer that matches the copy only
refreshes its time and cursor, so the page does not flicker or lose its scroll position; a
different answer replaces it, and a failed one leaves the copy on screen. A copy whose time is in
the future is refreshed, as a clock that jumped would otherwise freeze it.

After a sign-in, and when the active account changes, the shell reads the library's playlists,
artists and albums one after another in the background, as the Windows app's `WarmLibraryAsync`
does, so the Library opens filled. A section whose copy is still fresh is skipped. Creating or
deleting a playlist, or any other change to the library, marks the account's copies for refreshing
on their next showing. Removing an account deletes its folder.

## The queue between launches

Quitting Goosic does not cost the listener what they had lined up. The shell writes the queue to
`queue.json` a few seconds after it changes and again on quit, and puts it back at the next launch,
positioned on the song the listener was on. Moving through the queue counts as a change: the
engine's revision counts only what is in the queue and in what order, so the shell watches the
entry it is on as well, or a restart after a few skips would start several songs back.

Putting it back never plays. A launch would ask the engine to play the song it starts on, and with
shuffle on it would reorder the list, so the file goes back through `Command::Restore` instead,
which places the entries and the position and asks for nothing. The bar's Play button then starts
the song the queue is on, through the same lease as any other play. A queue is restored only into
the account it was built under, with the guest counted as an account of its own, so one person's
private rows never appear in another's queue. Every account change resets the queue before the
new account becomes the active one, which is what makes saving under the active account safe.

Nothing is written before last run's queue has been read back, once, when the accounts are first
known; writing earlier would replace it with this run's empty queue. A queue chosen in this run
before then wins, and a file that is refused, for another account or because it is damaged, is
replaced the next time the queue changes. The text is written beside the old file and renamed over
it, so a crash mid-write leaves the previous queue rather than half of one.

The rules for the file itself are shared, in `goosic_shell_support::saved_queue`, so the Mac and
Windows apps will write the same thing when they keep their queues too. Each saved row is data
from disk and meets the rules a catalog row does: a real video id, and artwork only from the hosts
the shell fetches from. A damaged row is dropped without moving the listener off their song, and a
file from another version is ignored rather than guessed at. At most 500 rows are kept, a quarter
of them before the song the listener is on and the rest after it, since a queue grown by radio can
run long. Songs the official player refused this session are left out by the engine, as they are
from any new queue. The file holds catalog metadata only, never a cookie, a token or a media URL.

## Update checks

`updater.rs` looks for a newer Linux build: once, quietly, a few seconds after launch, and on
request from Settings → Updates. The request is anonymous, through libsoup with no cookie jar, and
never touches an account profile or the service. It reads the update feed that
[RELEASING.md](RELEASING.md#the-windows-and-linux-update-feed) describes, which lists releases by
build number, and `goosic_shell_support::update_feed` decides what it offers, as it does on
Windows. When the feed cannot be read, the same rule writes one from GitHub's release list, so a
missing feed is never mistaken for being up to date. Only a release that carries a `.flatpak` is
offered, and only from this repository's own downloads on `github.com`. The shell does not install
anything: it opens the `.flatpak` through the OpenURI portal, and the listener installs it as they
installed the first. A failed check at launch stays silent; a failed check the listener asked for
says so.

Reinstall Latest, below Check for Updates, opens the newest release's download even when this copy
already reports that version. It is the way out when a copy is damaged, or when an updater has its
own version wrong, which is how 0.4.7 beta 1 on Windows missed every beta after it.

Settings → Updates has the same channel picker as the Mac and Windows apps, stored in the
service's `updateChannel` preference so all three read one setting. Stable offers tested releases
only; Experimental also offers releases marked as pre-releases on GitHub, such as `0.4.8-beta.1`.
Linux alphas are test builds of this shell with no build number of their own, so they are not in the
feed. A copy that is itself an alpha compares the tags in GitHub's release list instead, with an
alpha of a version before its betas and its betas before the release, and is offered later alphas
whatever its channel. Switching back to Stable never downgrades: the copy
stays as it is until a stable release passes it.

The version the shell reports is the release's own. `build.rs` reads the root workspace's version,
which `tools/bump-version.sh` moves for every release, so a Linux build of 0.4.8 beta 2 calls
itself `0.4.8-beta.2`, exactly as the Mac and Windows apps do, and is never offered its own release
again. A Linux-only test build names itself instead, through `LINUX_TEST_BUILD` in `updater.rs`,
such as `Some("0.4.8-linux-alpha.1")`; a release leaves it `None`. A copy of a Linux alpha that
installs a beta or a release stops being an alpha and follows its channel from then on.

## How it talks to Rust

Exactly as every shell does. The shell starts its own `goosic-service` as a private child process
and speaks the NDJSON protocol over inherited stdin and stdout, through `goosic-shell-support`'s
`ServiceClient`. It never links `goosic-core`, and the service is never a daemon or a socket: the
architecture's single-client boundary does not bend for a platform. Completions arrive on the
client's own threads and are handed to the GLib main loop, which is the only place shell state
changes.

The service is found by path. `GOOSIC_SERVICE_PATH` is honoured as a developer's override;
otherwise the shell runs the `goosic-service` installed beside its own executable, which in the
Flatpak is `/app/bin`. It never searches `PATH`, so a packaged shell always runs the service it
shipped with. That closes, for Linux, the pairing gap [COMPATIBILITY.md](COMPATIBILITY.md) records.

Everything the shell decides that has no machine in it comes from `goosic-shell-support`: where the
sign-in window may navigate, whether a bridge event is trustworthy, what the media controls may
offer, which catalog row is playable, what plays next. The shell holds only presentation state and
the code that talks to GTK, WebKitGTK, D-Bus and the local Discord socket.

When the page swaps the requested song for another video before any of it has played, the shell
asks `goosic_shell_support::page_swap` what that was rather than deciding itself. One report of a
different video is ignored, because the page can still be showing what its player held a moment
ago; a second in a row is acted on. Another version of the same song, such as the music video for
the audio track, is adopted once under the same lease and plays while Goosic keeps showing the song
that was chosen. Anything else is a refusal: the song is dimmed wherever it is listed, with a note
that it isn't available to play, and skipped, and a pause the listener pressed during the swap is
kept. The macOS and Windows shells hold the same cases. A refused song is then left out of new
queues and radio for the rest of the session, by the shared queue engine every shell uses.

The shell cannot start the official player on its own say-so. The official host's `load` and `play`
take an `OfficialGrant` by value, which only `Player::official_grant` makes, and only while Rust
reports the `officialWebView` lease under that generation with no release in flight; a play for a
page loaded under an older lease is refused, and so is the start watch's one nudge to a page that
loaded and stayed paused. `tests/lease_gate.rs` drives the real service through claim, release,
reclaim and refused claims, and shows a grant exists exactly when the service says it should.

A requested song that the page loads and never starts is watched with `playback::start_watch`, the
deadline macOS and Windows keep: the page is asked once to play, and a song still silent after
twenty seconds is skipped the same way as a refusal, with a note that it didn't start. Until the
song is heard, or while the page reports buffering, the Play button in the bar, the full player
and the Mini Player shows a spinner, decided by `playback::shows_loading`; a pause the listener
pressed always shows as paused. When a song ends is `playback::EndGuard`'s answer: only once it
has been heard, never during or straight after an advertisement, and only once. If an
advertisement's handoff leaves the song paused, the page is asked to play once, never against a
listener's own pause.

## Identity

The application ID is `io.github.analogicgoose.Goosic`: reverse-DNS under the GitHub owner of the
repository, the form Flathub accepts for projects hosted there without a domain of their own. It
is the `GApplication` ID, which is what makes a second launch activate the running instance rather
than start another; the base name of the desktop file, the metainfo file and the icon; the prefix of
the D-Bus object paths; the `DesktopEntry` the media-player interface reports; and the Flatpak's
ID. Portals identify the application by it.

It renames nothing that already exists. Storage stays under `goosic`, as
[LEGACY_COMPATIBILITY.md](LEGACY_COMPATIBILITY.md) requires. The media-player bus name stays
`org.mpris.MediaPlayer2.goosic`, because desktop media panels show that name and the specification
asks for a short one. `com.github.ivasy.ytubic` belongs to the previous Goosic; it is read for the
legacy import and never reused.

## Closing the window

Closing the window does not stop the music. The window hides, and the process keeps running and
playing. It stays visible and controllable through the surfaces each desktop has, because no single
surface exists on all of them.

The media-player interface is the one every desktop has. GNOME, Plasma, Xfce and COSMIC all show the
current track and its controls in their own panels. Two methods become honest once the process
outlives its window — `Raise` presents the window and `Quit` ends the process — so both are
declared, in keeping with the rule that an interface declares only what the application can do.

Where the desktop has a status area, the shell adds an icon to it through StatusNotifierItem, with
a menu to show the window, play or pause, skip, and quit. Plasma, Xfce and COSMIC have one. GNOME
does not without an extension, so the icon is a convenience and never the only way back. The icon
registers whenever a watcher appears, not once at startup, so a panel that starts after Goosic still
shows it. Inside a Flatpak the shell asks the Background portal to run without a window, and GNOME
lists it under Background Apps with a way to close it; a native process needs no such permission.
The portal's answer is read rather than assumed. If the desktop refuses, closing a playing window
minimises it instead of hiding it, and the notice says why, because a hidden window the desktop may
end at any moment would cut the music off with nothing on screen to bring it back.
On every desktop, launching the application again presents the existing window.

The first time the window closes, a notification says the application is still running and how to
quit it, so somebody who expected closing to mean quitting is not left wondering what is holding
their speakers. It says so whether or not music is playing, because the process keeps running
either way. Quitting is explicit — `Ctrl+Q`, the status icon's menu, the media panel's quit, GNOME's
background list — and it ends the service, which takes Rust's lease with it, and both playback
hosts.

The mechanics follow from that. Closing the window hides it, and the application holds itself while
it runs in the background, so losing its last visible window does not end the process. The official
web view lives as long as the application, not as long as the window: rebuilding it on reopen would
drop the page and the lease with it. While audio is playing — an advertisement included — the shell
inhibits suspend through GTK, which goes through the Inhibit portal or the session's power manager,
and releases the inhibition as soon as nothing is audible. It does not stop the screen from locking;
music is not a video.

That inhibition stops an idle suspend, not a lid close or a suspend the listener chose. For those,
the shell listens for logind's `PrepareForSleep` on the system bus and pauses as the listener, as
macOS and Windows do when the system announces sleep, so WebKit has nothing to resume and waking is
silent until somebody presses Play. The Flatpak may talk to `org.freedesktop.login1` on the system
bus for this alone. Without a system bus the shell plays as before and the machine resumes where it
left off.

The pause alone did not hold, on any platform: it is a request to the page with only a moment before
the machine sleeps, and a Bluetooth headset that reconnects on wake can send Play over MPRIS. So the
shell also hears the `false` that logind sends after waking, and keeps a song that was loaded at
sleep held (`playback::SleepHold`): a playing report from the page is answered with a pause, and a
Play from MPRIS is turned down until the computer has been awake for 15 seconds. Pressing Play in
Goosic, or choosing a song, ends the hold. Over MPRIS, Play and Pause each do only what they name;
`PlayPause` pauses when the panel shows playing and plays otherwise.

One of the two behaviours this section said had to be heard rather than argued has been: closing
the window during playback left the page playing, with its stream uncorked. The other is still an
expectation. WebKitGTK may throttle timers in a page whose view is hidden, which would slow the
observer's periodic report; the observer also reports on media events, so end-of-track detection
should survive, but a whole track has not yet been left to finish with the window closed.

## Desktop portals

The shell reaches desktop services through portals wherever one exists, so each desktop supplies
its own implementation: KDE's file picker on Plasma, GNOME's on GNOME.

The colour scheme needs no code: GTK 4.20 reads it from `org.freedesktop.portal.Settings`, under
the `org.freedesktop.appearance` namespace. That is the interface applications call.
`org.freedesktop.impl.portal.Settings`, which is sometimes recommended for this, is the interface
portal *backends* implement, and an application never calls it.

The shell uses the Inhibit portal for suspend while audible, the Background portal to run without a
window and, when Launch at login is on, to start at sign-in, and the Notification portal for the
one notice above, each through GTK and GIO, which choose
the portal when one is there. OpenURI opens an update's download or release page in the user's
browser. Sign-in never goes there: it stays in the application's own window, under the shared
navigation policy. The file chooser is used for one thing, Import Timed Lyrics; the legacy import
reads known locations and needs no picker. The status icon is not a portal; it is
StatusNotifierItem over D-Bus.

## Where things are stored

Every location follows the XDG Base Directory specification, and every crate reads the XDG
variables rather than spelling out a path.

| What | Where | Written by |
| --- | --- | --- |
| Settings and account metadata | `$XDG_CONFIG_HOME/goosic/` | the service |
| Web profiles, one per account | `$XDG_DATA_HOME/goosic/profiles/<uuid>` | the shell |
| Sign-in staging profiles | `$XDG_DATA_HOME/goosic/staging/<uuid>` | the shell |
| Web engine cache, one per profile | `$XDG_CACHE_HOME/goosic/web/<uuid>` | the shell |
| Catalog artwork | `$XDG_CACHE_HOME/goosic/artwork` | the shell |
| Saved catalog pages, one folder per account | `$XDG_CACHE_HOME/goosic/pages/<scope>` | the shell |
| The queue between launches | `$XDG_DATA_HOME/goosic/queue.json` | the shell |
| Sidebar choices and pins | `$XDG_CONFIG_HOME/goosic/sidebar.json` | the shell |
| Whether glass bends light | `$XDG_CONFIG_HOME/goosic/glass_bending` | the shell |
| How clear or tinted glass is | `$XDG_CONFIG_HOME/goosic/glass_tint` | the shell |
| Launch at login, outside the Flatpak | `$XDG_CONFIG_HOME/autostart/io.github.analogicgoose.Goosic.desktop` | the shell |

Web profiles hold cookies and are user data, never a cache: clearing a cache must not sign anybody
out. Their HTTP cache is a cache, so it lives apart from them.

Inside the Flatpak those variables point into `~/.var/app/io.github.analogicgoose.Goosic/`. Because
no crate hard-codes a path, the same code lands there with no Flatpak-specific branch. It also
means a Flatpak install and a development build keep separate settings and separate sign-ins. The
previous Goosic's data is read through `$HOME`, so the Flatpak needs read-only access to
`~/.local/share/com.github.ivasy.ytubic` and to nothing broader.

## Packaging

The Linux package is a Flatpak on the GNOME runtime, version 49 or later — the first to carry GTK
4.20. The runtime supplies GTK 4, WebKitGTK 6.0 and the GStreamer that WebKit decodes media with,
so the package ships only Goosic's
own two programs: the shell and the service it launches. One package serves every desktop and every
distribution, which is the point of choosing it.

The permissions are few, and each has a reason. Network access, for the catalog and the player.
Wayland, with X11 as a fallback. The GPU, for WebKit's compositing. The PulseAudio socket, which
PipeWire also serves, for sound. Ownership of `org.mpris.MediaPlayer2.goosic`, for the media panel.
Talking to `org.kde.StatusNotifierWatcher`, for the status icon. Access to `discord-ipc-0` in the
runtime directory and to the Discord Flatpak's runtime directory, for Discord status; those are the
two places a sandboxed Goosic can reach the socket, so a Snap or `/tmp` socket is found only by a
native build. And read-only access to the previous Goosic's directory, for the legacy import. There
is no access to the home directory and none to the host filesystem.

The official player gets whatever the runtime's
GStreamer can decode, so the GNOME 50 runtime was inspected rather than assumed: it carries GTK
4.22, WebKitGTK 6.0 and GStreamer 1.26, with the Opus, Matroska, VP9, AV1, MP4 and `libav`
plugins. That covers both the Opus-in-WebM and the AAC-in-MP4 streams YouTube Music serves,
without an extension.

The manifest builds the service from the root workspace and the shell from its own, installs both
into `/app/bin` with the desktop file, metainfo and icon, and builds offline from vendored crate
sources, as Flatpak requires. Its test phase runs the Linux shell suite against that installed
service. A native build remains the development path. No other Linux package format is planned.

### Building the Flatpak locally

The toolchain was checked against Flathub on 14 September 2026 rather than taken from memory. Flathub
carries the GNOME runtime at 49 and 50, and the GNOME 50 SDK declares its SDK extensions at the
freedesktop `25.08` branch, so the Rust extension has to be `rust-stable//25.08`; that one ships Rust
1.98.1, above the shell's 1.92 floor. On Fedora, Flathub is added as a system remote, which is why an
earlier `flatpak install --user` answered "No remote refs found for 'flathub'": a user installation
only sees user remotes. Installing without `--user`, or adding Flathub as a user remote first,
both work.

```sh
sudo dnf install flatpak-builder python3-aiohttp python3-tomlkit
flatpak install flathub org.gnome.Platform//50 org.gnome.Sdk//50 \
    org.freedesktop.Sdk.Extension.rust-stable//25.08
# or, for a user installation:
# flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
# flatpak install --user flathub org.gnome.Platform//50 org.gnome.Sdk//50 \
#     org.freedesktop.Sdk.Extension.rust-stable//25.08
```

A Flatpak build has no network, so both workspaces' crates are vendored as source lists generated
from their lock files by `flatpak-cargo-generator.py`, from
[flatpak-builder-tools](https://github.com/flatpak/flatpak-builder-tools); its Python dependencies are
the two packages above. The Rust extension alone is a download of more than half a gigabyte.

```sh
git clone https://github.com/flatpak/flatpak-builder-tools ~/src/flatpak-builder-tools
python3 ~/src/flatpak-builder-tools/cargo/flatpak-cargo-generator.py \
    Cargo.lock -o apps/goosic-linux/packaging/flatpak/cargo-sources-service.json
python3 ~/src/flatpak-builder-tools/cargo/flatpak-cargo-generator.py \
    apps/goosic-linux/Cargo.lock -o apps/goosic-linux/packaging/flatpak/cargo-sources-shell.json
flatpak-builder --user --install --force-clean build-dir \
    apps/goosic-linux/packaging/flatpak/io.github.analogicgoose.Goosic.yml
flatpak run io.github.analogicgoose.Goosic
```

The two source lists must match their lock files exactly: a crate in `Cargo.lock` that is missing
from its list stops `cargo build --offline` inside the sandbox, and a crate that is listed but no
longer locked is fetched for nothing. Removing downloads left the lists vendoring GStreamer and the
Matroska and Opus demuxers long after any lock file named them, so they were regenerated for
0.4.3-linux-alpha.1: 132 crates for the service and 123 for the shell, every one from crates.io.
Regenerate both whenever either lock file changes, in the same commit.

The package has completed a local GNOME 50 SDK build, and its shell connected to the bundled
service when launched in the sandbox. That smoke run did not sign in or play a whole track.

### Packaging a release

`tools/package-linux-flatpak.sh` builds the same manifest into a temporary repository, runs the
shell's tests as part of that build, and exports a single-file bundle a tester can install:

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
sh tools/package-linux-flatpak.sh v0.4.3-linux-alpha.1
```

It writes `dist/Goosic-<version>-linux-<arch>.flatpak` and `dist/SHA256SUMS-linux.txt`, where the
architecture is the machine's own Flatpak architecture unless `GOOSIC_FLATPAK_ARCH` names another.
It installs the GNOME runtime, SDK and Rust extension for the user from Flathub when they are
missing, and keeps flatpak-builder's download cache under `$XDG_CACHE_HOME/goosic-flatpak-builder`
so a second run does not fetch every crate again. The bundle records Flathub as its runtime
source, so installing it on a machine without the GNOME runtime fetches the runtime from there.
The asset name is the one the update checker looks for: a `.flatpak` attached to a release, a
beta or a `-linux-alpha.N` test build. The script refuses a version other than the one the app
reports, because a bundle named for one version that reports another would be offered itself
again or never be offered the next.

Releases and betas need none of this by hand. `tools/release.sh` merges each frozen release into
`platform/linux`, and the release workflow on `main` builds this Flatpak from that branch into
the same GitHub release, under the same tag, as the Mac and Windows downloads; see
[RELEASING.md](RELEASING.md). A Linux-only test build still goes out on its own from a
`v<version>-linux-alpha.N` tag through `release-linux-alpha.yml`, after setting `LINUX_TEST_BUILD`.

## Workspace and layout

The shell is its own Cargo workspace, with its own `Cargo.toml`, `Cargo.lock` and target
directory. It is not a member of the root workspace, because CI runs `cargo test --workspace` on
macOS and Windows, and a member that needs GTK would fail there; the Swift package is separate for
the same reason. It depends on `crates/goosic-shell-support` and `crates/goosic-protocol` by path,
and on nothing else under `crates/`. It declares Rust 1.92, which `gtk4` 0.11 requires; the root
workspace's 1.88 floor does not apply to it.

It turns on `gtk4`'s `v4_20` feature, the floor the runtime guarantees. That is not a preference:
without a version feature `gtk4` 0.11 hides the `Accessible` interface that `webkit6` implements,
and `webkit6` does not compile. The feature also changes one signature the code depends on — since
GTK 4.12 a list-item factory can build section headers, so its callbacks are handed a plain object
that the page list casts to a `ListItem`.

```
apps/goosic-linux/
    Cargo.toml             its own [workspace]
    src/
        main.rs            GtkApplication and the application ID
        lib.rs             the modules, public where tests and harnesses need to reach them
        service.rs         finding and launching the goosic-service beside the executable
        bridge.rs          carrying service answers onto the main loop
        shell.rs           the window, and the orchestration that ties the rest together
        pages.rs           navigation and catalog load state, decided without GTK
        page_cache.rs      saved copies of catalog pages and how long each is believed
        playback.rs        queue, lease and transport state, decided without GTK
        lyrics.rs          the lyrics panel's lookups and highlight, decided without GTK
        ui.rs              page rows, sidebar, search bar, settings screen
        appearance_settings.rs  the Appearance thumbnails and the Liquid Glass preview and slider
        sidebar_prefs.rs   hidden sidebar destinations and pins, decided without GTK
        ui.css             the stylesheet, compiled in and loaded by theme.rs
        player_bar.rs      compact/full transport and the fixed-size volume layer
        full_player.rs     expanded cover, lyrics and queue presentation
        mini_player.rs     the compact Mini Player window
        glass_bench.rs     the glass speed check (tests only)
        diagnostics.rs     Debug mode: whether status and terminal diagnostics are shown
        glass.rs           glass containers: SparkGlass on a GPU, or blurred in GSK's render graph
        liquid_glass.rs    hosts SparkGlass: its GL context, the backdrop upload and the hand-back to GSK
        field.rs           the twisted, blurred cover backdrop behind the Full and Mini Player
        cover.rs           larger cover renders and artist banner tint sampling
        backdrop.rs        cropped artwork blur through GTK's render graph
        layout.rs          tested window breakpoints and transport placement
        shell_presentation.rs window layout, shortcuts, the window menu and sleep-timer orchestration
        side_panels.rs     the queue and lyrics panels
        max_width.rs       centres a child up to a width limit, as the Settings pane needs
        artwork.rs         anonymous libsoup fetches into the XDG cache, under the shared rules
        theme.rs           gtk-interface-color-scheme, which GTK 4.20 made the way to choose
        official_host.rs   WebKitGTK player: script world, bridge handler, per-account session
        personal_host.rs   signed-in catalog reader inside the active account's profile
        login_host.rs      sign-in window under the shared navigation policy
        web_profile.rs     profile and staging storage, and the main-frame navigation guard
        mpris.rs           org.mpris.MediaPlayer2 over gio
        discord.rs         Discord status over the desktop app's local IPC socket
        updater.rs         the anonymous update check
        status_icon.rs     StatusNotifierItem and its dbusmenu, where a watcher exists
        system_sleep.rs    pauses when logind announces that the computer is about to sleep
        background.rs      hiding on close, holding the app, Ctrl+Q, inhibit, the Background portal
        autostart.rs       Launch at login: the Background portal or an XDG autostart entry
    data/                  desktop file, metainfo and scalable icon
    packaging/flatpak/     manifest and locked vendored crate source lists
```

The modules are flat rather than grouped into `state/`, `ui/` and `platform/` as first sketched,
because a dozen files did not need folders. What the grouping was meant to protect still holds:
`pages`, `playback` and `lyrics` import no GTK, so the decisions they make are tested without a
display, and only `shell` joins them to widgets and hosts.

The shell lives on `platform/linux`, and each slice of it is a `feature/linux/<slug>`. Anything it
needs from `goosic-shell-support` or the protocol is not Linux work: it lands on `development`
first. Linux maintainers merge `development` into `platform/linux` when they need those changes.

The shared Makefile provides `build-linux`, `test-linux` and `run-linux`; each builds the service
first, and `run-linux` points the shell at that exact executable. CI keeps the native GTK build in
its Fedora container and also builds and tests the package in the GNOME SDK. The Flatpak job runs
when the Linux shell, `goosic-shell-support` or the protocol changes.

## Order of work

The plan's order for step four held. Transport, catalog, search,
queue and settings came first, because they need no platform host and prove the shell against the
service. Then the WebKitGTK player, the sign-in window, the media-player interface and the status
icon, and running in the background. Local audio came and went with downloads. The macOS design
language, the Mini Player, Discord status and update checks followed. The Flatpak builds and
launches, but the account and playback checks below still gate a non-alpha release.

One part of the order was not kept. The test that no host can sound without Rust's active lease was
meant to come with the first host, not after the last, and it did not come at all: the official
host claims the lease before it loads, and the harness has heard that ordering work, but nothing
fails a build if a later change breaks it. The paused-pipeline test that was the first half of that
proof belonged to the GStreamer host and was removed with it, so the whole proof is still listed
under [What is left](#what-is-left).

## Known risks

WebKitGTK's DMA-BUF renderer has been reported to leave pages blank on NVIDIA drivers under
Wayland. The usual escape hatch is `WEBKIT_DISABLE_DMABUF_RENDERER=1`. The shell does not set it by
default, and it is set only if a test on NVIDIA hardware fails. That test has not happened: the
machine every check so far ran on loaded Intel's video driver, so the NVIDIA case is still open.

The official WebKit view is one pixel wide and cannot receive a person's volume input, whether the
GTK window is open or in the tray. YouTube Music can reset or replace its media element. An earlier
Linux rule treated the resulting 100% report as a new choice; the shared Rust rule now reapplies
Goosic's chosen volume and mute state when a report drifts. A user then heard brief loud bursts
before that asynchronous correction arrived, both with the window open and in the tray. The Linux
host now injects a page-world guard before the player loads: it caps media volume synchronously
when the page writes it, before a new element plays, and when a new element enters the document.
Goosic's own volume and mute controls update that guard. The whole WebKit view stays muted until
the new document confirms the guard, and remains muted with a terminal warning if WebKit cannot
install it. The Rust report reconciliation still checks the reported state. A live Flatpak playback
check in both window states is still needed. Compilation and a simulated page-element test do not
establish that the installed YouTube Music page uses only those guarded elements.

That guard first shipped with an exact comparison, and on 27 November 2026 a probe in the page
showed what it did. WebKitGTK plays through GStreamer and PulseAudio, and Pulse keeps a stream's
volume as an integer, so a 0.323 set on the element comes back a few millionths higher and WebKit
fires `volumechange` with it. The guard clamped that hair, the sink rounded it again, and the two
ran about 400 times a second from the first second of every song, advertisements included. The
observer reports on every `volumechange`, so the shell refreshed its player around 900 times a
second and the window froze; the page was busy enough that its own reads of the media stream
stalled, segment responses arrived as `200 OK` with no bytes and were abandoned, and the song died
once the 30 to 50 seconds already buffered ran out. That is the zero-byte stall the September
diagnosis recorded beside YouTube's attestation status, and in these runs the stream protection
status stayed `0801`, OK, throughout. The guard now clamps only a real overshoot, more than 0.001,
and writes the element only where it differs; as the Windows shell does, it also primes YouTube's
saved volume before the player starts and tells the player every change, so YouTube never puts a
louder level of its own back. With the same song in the same session, `volumechange` went from
about 2,000 every five seconds to none, the shell's refreshes from about 4,500 to about 55, and the
stream buffered more than three minutes ahead instead of stopping at 30 seconds. The flapping
between two levels hundreds of times a second may also be what was heard as brief bursts; that
still needs a person's ears on the installed Flatpak.

An installed Flatpak session on 27 September 2026 also logged WebKit's
`WebLoaderStrategy::internallyFailedLoadTimerFired` error and GLib socket warnings. The system
recorded a `SIGSEGV` from `WebKitNetworkProcess` in that Flatpak's control group. The installed
GNOME 50 runtime matched Flathub's current revision when checked. The available log does not show
whether this crash interrupted playback or caused the volume reset, so the WebKit failure needs its
own reproduction and diagnosis.
The shell no longer leaves the bar on a song that is not playing when it happens: a crashed web
process, or a player page whose load fails, mutes the view, forgets the load and reloads the track
once under the same lease, and a second loss for the same track stops and says so. Whether that
recovers this particular crash still needs the crash to reproduce.

A web process can also stop answering without crashing. On 27 November a listener picked another
song while one was playing, and the web process locked: its main thread, the media source's
`appsrc` thread and the audio queue's streaming thread all sat waiting on each other, the classic
deadlock of a GStreamer pipeline torn down mid-stream. Nothing crashed, so nothing was reported;
every later load queued behind it and no song would play. Two things now cover it. Before loading
the next song over a live page, the host pauses that page's media through the same bounded pause a
release uses, so the old pipeline stops before its document is torn down; in two mid-song switches
on the same session afterwards, the next page was ready in about a second. And every load has a
watchdog: a page that has not finished loading 20 seconds after it was asked for counts as hung,
the renderer is reported lost as for a crash, its web process is ended, and the shell's single
reload starts the song in a new process. A web process frozen on purpose with `SIGSTOP` was
replaced that way and the next song played. Reports from the page a load replaced, which arrive
after almost every track change, are still refused but now go to the log rather than the status
line.

Songs can stop partway through. On 24 November 2026, in Fedora 45 under WSL with WebKitGTK 2.54 and
libsoup 3.8.1, guest playback intermittently froze 20 to 60 seconds in. Decoding the page's own
stream showed why: YouTube's stream carries a protection status, and when it turned to the one
that requires a check the session had not passed, every later response carried that status and no
media. The page played what it had buffered, then emptied its player and called itself paused.
Several suspects were set aside along the way: the hardware video decoder, page throttling (the
view reported itself visible throughout), and HTTP/2 against HTTP/1.1. The user agent was set aside
too, wrongly, as the next paragraph explains. The token the page sends was present on every
request. Whole fifteen-minute runs, one on a fresh profile,
played clean, so why the check sometimes fails under WebKitGTK is still open. What changed is that
the shell no longer shows "Paused" when it happens: the shared `PlaybackWatch` notices the stopped
clock or the unrequested pause and the player bar says YouTube stopped the song and that choosing it
again retries. That was checked in the same WSL session by cutting the stream and by pausing the
page from inside, not against a natural failure, and not yet in the Flatpak.

On 13 and 14 December 2026, on the same machine with WebKitGTK 2.54.2, the stop was no longer
intermittent: every guest song tried stopped 40 to 48 seconds in, natively and in the installed
Flatpak, and the page said something had gone wrong. The page does take the check. About thirty
seconds in it fetches the attestation challenge, mints a full token and sends it with every later
request, and YouTube refused each one. The cause was the user agent after all. The shell claimed a
Mac, which the macOS host can say truthfully, while `navigator.platform` and the rest of the engine
said Linux. With an agent that names Safari on Linux, as GNOME Web's does, the same minted token was
accepted and three runs out of three played on past ninety seconds; WebKitGTK's own default agent
played too. Why the November runs did not show this is not known; YouTube's check may have changed
in between. The runs are few and all were guest sessions in WSL, so a stop that comes back belongs
here with its date.

## What is left

The shell plays through Rust's lease and now has an offline Flatpak build. Signed-in Home and
Library use the active account's WebKitGTK profile, with cookies kept out of the service protocol.
The tests cover page conversion, account-page invalidation, the service client's lease exchanges
against the shared protocol fixtures, and the renderer's
exact owner/generation guard. A live native WebKitGTK read succeeded for signed-in Home, playlists,
liked songs and the owned-playlist picker without sending credentials to Rust's service. What
remains is proving account mutations and playback in a real packaged session, and closing the
product gaps below. Shared crate, protocol, Makefile and CI work lands on `development` first.
After the Flatpak stopped mounting Goosic's own data directory read-only, a user completed a real
sign-in in the sandbox. That has not yet been followed by a restart and authenticated reads there.

The parity work on `feature/linux/windows-parity` synchronizes the shared 0.2.7 backend and adds
an adaptive GTK presentation following [UI_DESIGN.md](UI_DESIGN.md). Navigation becomes an overlay
below 820 logical pixels; the transport stays within a 740-pixel capsule and wraps into two rows
when needed, retaining Lyrics and Up Next. Search floats above its results, with its native
single-selection category group wrapping at narrow widths. Clearance is represented inside the
virtualized scroll content, so both the first result and last actionable row remain reachable.
The volume slider replaces the utility controls in a homogeneous native stack: opening it does
not change the bar's size or move artwork and transport, and More still offers Lyrics, Queue and
Mute. GTK's portal appearance signals update the palette without guessing from a theme name;
contrast mode uses solid surfaces and suppresses the decorative artwork backdrop.

The full-window player shares the compact player's callbacks and playback state. It shows a
large rounded cover and transport beside lyrics or the editable queue on a wide window, and
keeps controls below the auxiliary pane on a narrow one. Its dark treatment survives a light
browser theme. Opening, closing and resizing never unmount the WebKitGTK playback host. The
playing cover can also form a cropped, blurred browsing backdrop; GTK's render graph performs
the blur, and the saved `artwork_background` setting now has an Appearance control and affects
the browser. The floating surfaces are frosted glass blurred in the same render graph, described
[above](#frosted-glass-and-the-artwork-backdrop); that is GTK's own rendering, not a claim that the
compositor blurs what lies behind the window.

The queue is `goosic_shell_support::queue_engine`, the same state machine the macOS and Windows
shells drive. The GTK shell tells it what happened (a song chosen, Next, Previous, an end, a page
of recommendations) and carries out its answer: load an entry, seek to the start, fetch radio,
save shuffle and repeat, or show a sentence. A song chosen on an album, a playlist, Liked Music or
an artist plays that list in order; a search result or a shelf card starts a station of its own,
which keeps a few recommendations ahead so Next never waits. Previous more than three seconds into
a song starts it again. Up Next opens with the shared line naming where the queue came from, such as
"From Liked Music · 99 songs". An album or playlist header counts its songs with the shared rule too, and adds the
total length, as "12 songs, 41 min"; while more of the list is still to come it reads "12+ songs",
so a partial list never presents itself as whole. A playlist shows each song's album in a column of its
own and has a Sort menu with the Mac and Windows orders: custom (the playlist's own), title, artist,
album and length. Sorting is a view over the rows already loaded and never changes the playlist; ties
keep the playlist's order, a song of unknown length goes last, and Play and each row queue the list
in the order shown. A new page starts in its own order. While the list a page queued is the one
playing, that page's Play button reads Pause, and pressing it pauses or resumes the music rather
than starting the list over, on albums, playlists, Liked Music and artist pages alike, as on the Mac.
The GTK shell reads recommendations from the anonymous catalog only, since it
has no reader inside an account's profile.

Song menus offer Play next and Add to queue for guests as well as signed-in listeners. Queue
rows have artwork, move and remove actions; the playing entry cannot be removed. Clear
upcoming keeps the current entry and its history and can be undone for ten seconds until anything
else changes the queue. A song queued twice is two entries, so the one chosen is the one that
plays. Synced lyric lines
request bounded seeks through the same shell method as the timeline. Manual wheel or keyboard
exploration suspends following and reveals Resume lyrics; no timing is inferred from line text.
The sleep timer pauses through the existing leased host after 15, 30, 45 or 60 minutes, or at the
end of the chosen song, without advancing the queue or quitting.

The shell's clocks run only while they have work. The lyric sweep ticks thirty times a second while
synced lyrics are on screen and a song is heard, the countdown ticks once a second while a sleep
timer runs or Clear upcoming can still be undone, and the saved queue is written once, three seconds
after it last changed. Each starts when the player, the panels or the layout give it something to
do and stops itself when that is gone, so an idle window does not wake the process. Before this the
three ran from launch to quit, about 31 wakeups a second with nothing moving.

The native desktop fixture exercises the actual shell at 1100 and 480 pixels with synthetic
artwork and text in isolated XDG directories. It never signs in or produces sound. Captures cover
browsing, search, light/dark settings, volume, queue, expanded cover and lyrics presentations;
geometry assertions keep the transport in the window and preserve its bounds when volume opens. Pure tests cover the engine-drawn queue, duplicate entries, clear/undo expiry,
the saved queue and window breakpoints. These checks establish rendering and offline behavior, not real account,
audio, screen-reader or compositor acceptance. The Mini Player, word-timed lyrics, Discord status
and update checks are now in the shell. The artwork backdrop, lyrics, Discord and update rules have unit tests;
the Mini Player window and the glass containers have none of their own, and none of the four has
had a live desktop check yet. The offline Flatpak build and its service exchange tests pass on GNOME 50. Plasma's native GTK scrollbar sliders emit minimum-size warnings
during desktop capture; a debugger trace places them in scrolled-window scrollbar measurement,
not the transport slider. They do not fail the fixture or establish compositor acceptance.

| What | Where it belongs | Why it is still open |
| --- | --- | --- |
| The Background portal request while windowless in the installed Flatpak | `platform/linux` | The sandbox smoke run connected to the service, but did not hide a playing window |
| The absence of brief volume bursts in the installed Flatpak | a person | The earlier report-based correction still allowed audible bursts; the new page-world guard needs live playback checks with the window open and in the tray |
| WebKit network-process stability in the installed Flatpak | `platform/linux` | One real session produced a network-process crash and socket warnings; the shell now reloads a lost player page once, but the crash's trigger is not established |
| Proof that a refused page stays silent | `platform/linux` | The official host cannot load or play without an `OfficialGrant`, and `tests/lease_gate.rs` checks against the real service that a grant exists exactly when the lease does; whether a page WebKitGTK already holds then stays silent is a property no test here reaches |
| Account persistence and authenticated reads after a fresh Flatpak sign-in | a person | A user completed sign-in with writable sandbox storage; restart and account-page checks are still open |
| A whole track ending with the window hidden | a person | WebKitGTK may throttle timers in a hidden view; end of track is expected to survive, unobserved |
| NVIDIA hardware, and GNOME, Xfce and COSMIC sessions | a person | Every live check ran on Plasma with Intel graphics |
| Account-scoped mutations with a real account | a person | Read-only Home, playlists, liked songs and the owned-playlist list passed a live native test; mutations are built but have not been exercised against that account |
| Exact owned-playlist item edits | `platform/linux` | Rename, privacy and delete are present; removing or moving one entry needs its per-entry `setVideoId`, which the current catalog projection drops |
| Frosted glass and the artwork backdrop on a real compositor | a person | Compiled, with unit tests for the backdrop texture, sway and coverage only; smoothness, GPU cost and appearance on Plasma, GNOME and NVIDIA are unobserved |
| Word-timed highlight against a real song with word timing | a person | The sweep follows `lyrics_motion` and the imported-file path is wired; no live song with word timestamps has been watched on Linux |
| The Mini Player during real playback | a person | The window drives the leased host; opening, closing and controlling it while a song plays has not been observed |
| Discord status with a running Discord desktop app | a person | The IPC framing and coalescing are built; no presence has been seen on a real profile, natively or through the Flatpak's socket permissions |
| An update offered from a published Linux release | a person | The feed parsing and version ordering have unit tests; no `-linux-alpha` release existed to be offered when this was written |
| The early page swap with a real swapped or refused song | a person | `page_swap` decides the cases under shared tests; a real swap and a real refusal have not been heard on Linux |
| Recovering the official player after its web process crashes or hangs, on macOS and Windows | `development` | Linux reloads the song once under the same lease and then stops and says so; neither other shell watches the process behind its official player |
| Saved queues on macOS and Windows | `development` | Linux keeps the queue between launches through the shared `saved_queue` rules and `Command::Restore`; neither other shell saves its queue yet (#307 for macOS, #308 for Windows) |
| A saved queue coming back after a real restart | a person | Unit tests cover the file, the account rule, the cursor and restoring without a play; no real session has been quit and reopened to watch it, as a guest or signed in |
| Right-click menus driven by a real pointer | a person | The song, card, sidebar and window menus are built and the window menu and a card menu are captured offline; none has been opened with a mouse or the Menu key on a real desktop |
| Playback past YouTube's attestation when signed in, and on a desktop other than WSL | a person | The Linux user agent cured guest playback under WSL; a signed-in session and a real desktop have not played a whole song with it |
| The `goosic-paths` crate from `rescue/native-mac-shell-and-paths` | `development` | Never merged, so path rules are still duplicated per crate |

The credentialed Flatpak mutation/playback and renderer-level lease checks still gate the first
public Linux release. Offline rendering and successful packaging do not close those gates.

A native build on a distribution whose GTK is older than 4.20, such as the current Ubuntu LTS, would
not follow the system's dark mode. The Flatpak is the supported way to run the shell there.

## Native presentation checks

The offline desktop fixture is opt-in because it creates GTK windows. Run it with a deliberately
missing service path and fresh XDG directories, rather than touching real account profiles:

```sh
GOOSIC_SERVICE_PATH=/tmp/goosic-no-service \
XDG_CONFIG_HOME=/tmp/goosic-ui-config XDG_DATA_HOME=/tmp/goosic-ui-data \
XDG_CACHE_HOME=/tmp/goosic-ui-cache GOOSIC_UI_CAPTURE_DIR=/tmp/goosic-ui-captures \
cargo test --manifest-path apps/goosic-linux/Cargo.toml \
    desktop_layout_keeps_controls_inside_the_window -- --ignored --test-threads=1
```

`Ctrl+Shift+F` opens or closes the full player, `F11` changes full-screen presentation, and
`Escape` dismisses it or the current temporary layer. Search is `Ctrl+F`, Lyrics is `Ctrl+L`,
Up Next is `Ctrl+Shift+Q`, and the sidebar is `Ctrl+B`; `Ctrl+Q` retains its Linux meaning of
Quit. Previous/Next are `Ctrl+Left/Right`, volume is `Ctrl+Up/Down`, seek is `Shift+Left/Right`,
Mute is `Ctrl+M`, Shuffle is `Ctrl+S`, and Repeat is `Ctrl+R`. Space leaves text entry, buttons
and scales to GTK. Settings contains the complete shortcut list.

## Swift Linux retirement

The shared 0.2.7 migration removed the Swift Linux shell, SwiftCrossUI, Linux C shims and the
Swift Linux CI job. GTK is now Linux's native shell; the Rust protocol and conformance fixtures
are its reference, while the native Swift package remains macOS-only. This retirement did not
establish live Linux playback acceptance; the release checks above remain required.
