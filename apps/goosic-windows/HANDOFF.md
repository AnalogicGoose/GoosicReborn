# Windows shell — state, audit against YouTube Music, and what is left

Written to be read once, start to finish, before touching anything.

> **Status, December 2026: fixes only.** This WinUI app is what stable 0.4.x releases ship on
> Windows. The GPUI shell in `apps/goosic-gpui` replaces it, and already ships in the betas since
> 0.5.0 beta 1. New features go there. This document is for fixing this app, and for reading what it
> does when bringing the other to parity ([`PARITY.md`](../goosic-gpui/PARITY.md)). `installer.iss`,
> `build-installer.ps1` and `package.ps1` are still current: they package both shells.

## Lyrics motion (0.4.1)

The side panel and full player now consume supplied word and line-end timing.
`Presentation/LyricsTiming.cs`, `LyricsFollower.cs` and `LyricsMotion.cs` keep the tested
timing and following rules; `ViewModels/ShellViewModel.Lyrics.cs` schedules the displayed
line, while `Views/LyricsEffects.cs` draws character sweeps, rests, interlude dots and
per-row composition springs. `MainWindow.Lyrics.cs` resets and follows each view, and
`MainWindow.FullPlayer.cs` shrinks the cover while paused. The XAML templates retain
interlude row height and let each column reach its 36% anchor.

Windows has no word lift, held-word swell or glow and uses character fill rather than
a soft gradient. `docs/LYRICS_TIMING.md` records the adaptations and acceptance cases.
Windows CI is the compilation gate.
When the port was written no Windows visual acceptance had been performed: the scroll jump and row translations
may land in different frames, causing a one-frame flash. If reproduced, position the
column with offsets instead.

## In-app updates

Settings → Updates checks this repository's latest GitHub release, and a copy installed by
Setup also checks once, eight seconds after launch, and says so in a toast when a newer version
exists. Installing downloads the release's `Goosic-<version>-windows-x64-setup.exe`, refuses it
unless its SHA-256 matches the one the update feed lists and it came from this repository's
release downloads, then runs it with `/SILENT /CLOSEAPPLICATIONS /RELAUNCH=1` and exits so
Setup can replace the files; Setup reopens Goosic afterwards. The rules live in
`Presentation/UpdateRules.cs` with their tests, and the network half in `Service/AppUpdater.cs`.

Which release is offered is `goosic_shell_support::update_feed`'s decision, over the feed
described in [RELEASING.md](../../docs/RELEASING.md#the-windows-and-linux-update-feed). It asks one
thing of a release: that the Setup file's name still ends in `-windows-x64-setup.exe`.
The portable ZIP and development builds have no `unins000.exe` beside them, so they report
available updates but never offer to install one; a development build is version 0.0.0 and is
never told it is out of date. The checksum shows the download arrived intact, but because the
installer is unsigned it cannot show who published the release.

0.1.0 has no updater, so its users install the next release by hand once; from then on the app
updates itself. The relaunch is read by the Setup being installed, which is always the newer
one, so it works from the first release that carries the updater.

## Editing playlists and the player's menu

An owned playlist's menu has **Edit songs**: rows show a checkbox and a click selects instead of
playing, and a bar above the list moves the selection up or down or removes it. Every change goes
through the personal reader by entry id (`setVideoId`), since a playlist can hold a song twice.
A move is planned by `Presentation/PlaylistReorder.cs`: a block of selected songs costs one
request, the song beside it jumping to the other side, and the tests replay the requests the way
upstream applies them. The screen changes first and the page is reloaded if YouTube Music refuses.
Moving relies on the reader sending `movedSetVideoIdSuccessor` ("move before"), which is
`fix/playlist-move-successor` on `development`; it has not yet been exercised against a real
account.

The player bar's "⋯" menu used the queue entry's menu, which had no like, dislike or Save to
playlist. It now has its own: full-screen player, start radio, the account's track actions,
and copy link. Clicking the song title or byline opens Go to Album and Go to Artist.

## Settings and the Home feed

Settings has two kinds of switch, stored in two places on purpose. **Listening preferences**
— Hide explicit songs, the page Goosic opens on, Reduce motion — are Rust's (`hideExplicit`,
`startPage`, `reduceMotion` in `goosic-settings`) and shared with every shell; against an
older service they read as their defaults and are not saved. The shell now also saves
`lastRoute` for "The page I was on last". **Windows behaviour** — Close to tray, Launch at startup, Now-playing notifications,
Discord status, Remember window, Efficiency mode — lives in `%LOCALAPPDATA%\Goosic\windows-shell.json`
(`Service/ShellPreferences.cs`), except Launch at startup, whose truth is the per-user Run
key so that Task Manager's Startup apps page stays in agreement.

Efficiency mode is Windows' EcoQoS for this process plus no decorative motion. It does not set
WebView2's low-memory target, which Microsoft intends for an inactive WebView; the player's is
always playing. The tray icon is written against `Shell_NotifyIcon` directly (`Service/TrayIcon.cs`).
Discord status talks to the Discord app's local IPC pipe, as the application registered under
`DiscordPresence.ApplicationId`. The window, tray
and executable use the macOS app icon, converted to `Assets/Goosic.ico`.

Home follows YouTube Music's layout: a shelf whose `layout` is `list` (Quick picks) is drawn
as columns of four compact rows that scroll sideways, and every other shelf as cards. A shelf
without the field, from an older service, is cards, as before.

## Read these first

`AGENTS.md`, then `docs/GPUI_SHELL_PLAN.md` (what replaces this app) and
`docs/SHELL_CONTRACT.md` (what may and may not be reimplemented per shell). Open work branches
from `development`. Windows integrations live in this app, and shared rules belong in the
shared crates.

## What the app is

`apps/goosic-windows/Goosic.Windows` — WinUI 3 (Windows App SDK 2.4), C#, .NET 9, unpackaged.
It talks to `goosic-service` over NDJSON on stdio, and reaches the shared rules in
`crates/goosic-shell-support` through `crates/goosic-shell-support-ffi` (P/Invoke).

Layout follows the macOS shell: content fills the window on Mica; the sidebar (Discover,
Library, the account's playlists, account row, settings) and the Lyrics / Playing Next panel
float over it as rounded acrylic panels; the player is a floating acrylic pill at the bottom;
rows of cards slide under the panels. The full-screen player fills the window (window full screen
is a separate toggle / F11 inside it). See the full-player backdrop contract in
[UI_DESIGN.md](../../docs/UI_DESIGN.md).

## Map of the code

| File | Owns |
| --- | --- |
| `MainWindow.xaml` | All views |
| `MainWindow.xaml.cs` | Construction, service wiring, shell-support check |
| `MainWindow.Navigation.cs` / `.Layout.cs` | Routes, back, search; breakpoints, insets, carousels, minimum size |
| `MainWindow.Player.cs` / `.FullPlayer.cs` | Pill, transport, seeking, volume; full-screen player |
| `MainWindow.SidePanel.cs` | Queue and lyrics panel |
| `MainWindow.Menus.cs` / `.Dialogs.cs` / `.Account.cs` | Context menus; confirm and prompt dialogs; account and playlist actions |
| `MainWindow.Keyboard.cs` / `.SystemMedia.cs` | Accelerators; SMTC wiring |
| `Presentation/` | UI-free rules the partials apply: breakpoints and insets, which side panel is open and where focus returns, key bindings and seek/volume arithmetic |
| `ViewModels/ShellViewModel.cs` | Pages (route / search / entity), history, now-playing state, lyrics |
| `ViewModels/ShellViewModel.Queue.cs` | Draws the shared queue engine's snapshot, fetches its radio pages, entity play, continuations, links |
| `Service/SharedQueue.cs` | The channel to `QueueEngine` in `goosic-shell-support`, which decides every queue rule for both shells |
| `ViewModels/ShellViewModel.Account.cs` | Accounts, personal pages, likes, playlists edits |
| `ViewModels/ShellViewModel.Settings.cs` | Preferences via `settings.*`, page flags, volume persistence |
| `ViewModels/NowPlayingMesh.cs` | Cover URL upscaling and legacy palette rules (GPL port) |
| `Views/FullPlayerArtworkBackdrop.cs` | Cached artwork texture and compositor motion |
| `Service/OfficialPlaybackHost.cs` | WebView2 player: lease claim, observer, validation, volume, page auto-advance |
| `Service/PersonalCatalogHost.cs` | Signed-in reads/mutations via the Swift shell's `PersonalCatalog.js` |
| `Service/AccountLoginWindow.cs`, `WebProfiles.cs` | Google sign-in in staged per-account WebView2 profiles |
| `Service/SystemMediaControls.cs` | Windows media overlay and media keys |
| `Service/GoosicServiceClient.cs` | Service process and protocol transport |

## Verified in the running app

Browse, search, artwork, playback with accepted samples (including an advertisement reported as a
marker), pause, next, lyrics panel, queue panel, signed-in Home and library (the user signed in),
the floating layout, the pill and its position line. Everything else below compiled and launched
but was not driven by hand — mouse and keyboard were never automated on the user's desktop.

## Audit against the YouTube Music web app

Legend: ✅ works · 🟡 partial · ❌ missing.

| Area | YouTube Music web | Windows shell |
| --- | --- | --- |
| Home, Explore, Charts, Moods & genres, New releases | Shelves | ✅ (`catalog.browse`); signed-in Home via personal reader |
| Home mood chips (Relax, Energize…) | Filter Home | ❌ not exposed by the catalog protocol |
| Search | Results + filters | ✅ results, ✅ filter chips (All/Songs/Videos/Albums/Artists/Playlists), ✅ recent searches |
| Search suggestions | As you type | ❌ needs a protocol command (cross-platform) |
| Podcasts / episodes filters | Yes | ❌ |
| Infinite scroll | Automatic | ✅ loads more near the end; "Load more" remains as fallback |
| Shelf "More" (open full shelf) | Yes | ❌ shelf browse endpoints not in the protocol |
| Album page | Tracks, play, shuffle, save | 🟡 numbered rows, cover from the opening card, song count and length; no "save album to library" (needs audio-playlist id) |
| Playlist page | Tracks, edit, reorder, description | 🟡 rename/privacy/delete/remove ✅; reorder ✅; sort and find ✅; description ❌ |
| Artist page | Shelves, subscribe, shuffle, radio | ✅ hero, shelves, subscribe, shuffle and radio from the top songs (see `docs/ARTIST_PAGE.md`) |
| Library | Playlists/Songs/Albums/Artists/Subscriptions, sort | ✅ sections; sort ❌; Uploads ❌ |
| Liked songs, History | Yes | ✅; remove from history ❌ |
| Play, pause, seek, next, previous | Yes | ✅; previous restarts after 3 s |
| Shuffle, repeat off/all/one | Yes | ✅ persisted in settings |
| Autoplay at queue end | Yes | ✅ appends recommendations after the queue (never replaces it), skipping queued and recently played songs; page's own auto-advance intercepted |
| Queue: view, play next, add, remove, clear | Yes | ✅ Now playing / Up next split; Clear is immediate with Undo |
| Queue reorder by drag | Yes | ✅ drag handle, or Alt+↑/↓ on a row (drag not hand-tested) |
| Start radio | Yes | ✅ signed in: the account's own Up Next via `PersonalCatalog.js` `radio()`; guest: `catalog.radio`. A song card or search result starts a station; albums, playlists, liked songs and artists play in order (`launch_kind_for` in `goosic-shell-support`) |
| Like / dislike | Shows current state | 🟡 the player's heart shows what Liked Music holds, as far as its pages have been read; the playing song's own state is not read |
| Save to playlist, new playlist | Yes | ✅ |
| Go to artist / album, share link | Yes | ✅ copy link |
| Not interested, pin to Listen again, song credits | Yes | ❌ |
| Lyrics | YouTube's own, synced when available | 🟡 via `lyrics.get` (third-party source), synced highlighting ✅ |
| "Related" tab in player | Yes | ❌ |
| Volume, mute | Persisted | ✅ persisted in settings, primed before each page so tracks start at the chosen level |
| Keyboard shortcuts | Space, seek, next/prev, like… | 🟡 Space, Shift+←/→ ±10 s, Ctrl+←/→, Ctrl+↑/↓, Ctrl+M/S/R/F/L/Q/B, F11, Alt+←, Alt+Shift+B to like, Esc; no dislike key |
| Media keys / OS overlay | Browser media session | ✅ SMTC |
| Full-screen player with lyrics | Yes | ✅ window-filling, optional OS full screen |
| Accounts: sign in, switch, sign out | Yes | ✅ (sign-in run once by the user) |
| Video mode (song ↔ video) | Yes | ❌ player is a 1 px renderer by design |
| Advertisements | Played | ✅ reported as markers, never skipped (invariant) |

## Playback notes worth knowing

- **Automix is switched off in the renderer.** With it on, YouTube Music fades into its own next
  track some seconds before the requested one ends; the host saw another video, paused, and the
  song lost its ending. `OfficialPlaybackHost.KeepAutomixOffAsync` turns the page's `#automix`
  switch off after each load (bridge.log: `automix "turned off"`). The script is
  `AUTOMIX_OFF_SCRIPT` in `goosic-shell-support`, which every shell uses.
- **The renderer plays the song version.** A song with an audio version and a music video plays
  whichever the page's Song/Video switch prefers, and the page swaps the requested id before it
  starts. `OfficialPlaybackHost.PreferSongVersionAsync` presses the page's Song button after each
  load (bridge.log: `song version "switched"`), and an early swap to another version of the same
  song is adopted up to `PlaybackOrder.MaxAdoptions` times, so a song swapped to its video and
  back plays instead of being refused.
- **A track replaced before it played is not an end.** The host reads the page's title: the same
  song under another id is kept, anything else is reported as refused, dimmed, and skipped for the
  session. Unreleased tracks on pre-release albums arrive from the catalog with a video id and no
  play count, and are the usual case.
- **Advertisements freeze track changes and seeking**, as on macOS. Volume and mute stay available.

## What was left

Nothing here is planned for this app. The gaps in the table above that are about what YouTube Music
offers rather than about WinUI are shared work, listed under *Worth doing next* in
[FEATURE_PARITY.md](../../docs/FEATURE_PARITY.md#worth-doing-next), and arrive in the GPUI shell.
What a fix to this app still has to do is be tried by hand: a passing build says nothing about
queue dragging, the full-screen toggle, switching accounts or the media overlay.

## Build and run

```pwsh
cd apps\goosic-windows\Goosic.Windows
dotnet build -c Debug
$env:GOOSIC_SERVICE_PATH="C:\DEV\GoosicReborn\target\debug\goosic-service.exe"
.\bin\Debug\net9.0-windows10.0.26100.0\win-x64\Goosic.Windows.exe
```

Presentation tests compile `Presentation/*.cs` directly and need no display:

```pwsh
dotnet test apps\goosic-windows\Goosic.Windows.Tests
```

A rule that decides something belongs in `Presentation/`, where a test can reach it; the
`MainWindow.*.cs` partials only apply its answer to controls.

If the app is running, the exe is locked: build with `-p:OutDir=<another folder>\` or close it.
Logs: `%LOCALAPPDATA%\Goosic\logs\bridge.log` (host and path only, never credentials). When it
passes 512 KB it is kept as `bridge.log.1` and a new one is started, so a failed play is still
there after the next few songs. A playing track is logged on every change of state and otherwise
once every five seconds, not for every sample.

## Traps that will cost you a day

- Windows App SDK 1.6 fails silently on .NET 9; the project uses 2.4.
- `x:Bind` needs public types and a model built **before** `InitializeComponent()`.
- A `Slider` marks pointer events handled: attach with `AddHandler(..., handledEventsToo: true)`.
  A `Slider` also needs a 32 px frame — the pill's position line is hand-drawn for that reason.
- A `ScrollViewer` clips content inside its `Padding`; pad the content instead.
- A horizontal-only `ScrollViewer` turns the vertical wheel sideways; carousels forward the wheel.
- `ItemsControl.Padding` never reaches its panel; wrap in a `Border`.
- XML comments cannot contain `--`.
- The official page auto-advances to its own automix when a track ends; the host pauses it and
  treats it as the natural end. Do not loosen the bridge validators to "fix" rejected reports.
- A composition child visual draws above an element's XAML children.
- Heredocs mangle backslashes in this environment; write scripts to files.
- Unpackaged: `WebView2Loader.dll` only lands beside the exe when a RuntimeIdentifier is set.

## Invariants (from `AGENTS.md` — not negotiable)

Rust is the playback authority (claim before sound; one owner; generation-scoped). Service
stdout is protocol only. Catalog reads are anonymous. Credentials never cross the protocol.
Advertisements are reported, never bypassed. Ported GPL code keeps its notice.
