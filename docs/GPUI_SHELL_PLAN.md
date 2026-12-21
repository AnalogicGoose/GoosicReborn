# The GPUI shell: a plan for three assistants

On 2026-12-20 the owner committed Goosic to one new shell for Windows and Linux, built in Rust
on GPUI and drawn with SparkGlass. This document is the plan that Claude, Codex and Gemini
build it from, in parallel, until it reaches full parity with today's WinUI shell. Read
[AGENTS.md](../AGENTS.md) first. Everything there still holds, apart from the two points this
plan changes on purpose, which are listed under Decisions.

The evidence behind the decision is in
[`prototypes/gpui-shell/FINDINGS.md`](../prototypes/gpui-shell/FINDINGS.md). That spike showed
SparkGlass drawing inside GPUI, a song playing under Rust's lease, text in four scripts,
VoiceOver reading labelled controls, and a shell process no heavier than the SwiftUI one. It
also showed what is not done, which is what this plan is for.

## Decisions

These were made by the owner and are not reopened without asking.

- **Windows and Linux get the GPUI shell. The Mac keeps SwiftUI** with Apple's own glass. One
  design runs everywhere: [UI_DESIGN.md](UI_DESIGN.md) stays the contract, and SparkGlass is how
  Windows and Linux draw the glass that the Mac gets from the system.
- **Linux is in scope.** This lifts the "Linux is out of scope for now" paragraph in AGENTS.md §8
  for this work. Because the GPUI shell is one codebase, Windows and Linux reach parity together.
  The GTK shell on `platform/linux` is superseded, and its working parts are ported: MPRIS, the
  Flatpak and the WebKitGTK user agent.
- **The milestone is full parity.** The GPUI shell replaces the WinUI shell in a release only
  when it does everything the WinUI shell does ([FEATURE_PARITY.md](FEATURE_PARITY.md) and the
  checklist below). Until then, WinUI keeps shipping and receives fixes only. New features land
  in the Mac and GPUI shells.
- **The work lands on `feature/gpui-shell`.** That is a long-lived integration branch, cut while
  `development` is frozen at 0.4.8 beta 7. Every work branch is cut from it and returns to it
  through a pull request. It merges into `development` after the freeze, and the WinUI shell is
  removed in the release that replaces it.

## What we are building

```
                        ┌──────────────────────────────────────────────┐
                        │  goosic-gpui  (Rust, GPUI + SparkGlass)      │
  keyboard, mouse,      │  screens ─ components ─ design tokens        │
  screen readers  ───▶  │        │                                     │
                        │  app state (ShellState) ── goosic-shell-     │
                        │        │                     support rules   │
                        └────────┼──────────────┬──────────────────────┘
                     JSON lines  │              │  JSON lines (protocol)
                                 ▼              ▼
                ┌─────────────────────┐   ┌──────────────────┐
                │ goosic-web-host     │   │ goosic-service   │
                │ wry + tao           │   │ goosic-core:     │
                │ playback web view,  │   │ the playback     │
                │ sign-in window,     │   │ authority,       │
                │ personal catalog    │   │ catalog, settings│
                └─────────────────────┘   └──────────────────┘
                 WebView2 / WebKitGTK          (unchanged)
```

There are three processes, and each owns one thing:

- **`goosic-service` is unchanged** and remains the single playback authority. The shell is its
  only client. Its stdout carries the protocol only.
- **`goosic-web-host` grows out of the spike's playback helper.** It is the only process that
  holds a web engine, and it owns every web view that runs inside an account's profile: the
  hidden official player, the sign-in window, and the personal-catalog reader. Credentials stay
  inside its profiles. They never cross its pipe, and never cross the protocol.
- **`goosic-gpui` is the window.** It draws and it asks, and Rust decides. Because it is Rust,
  it calls `goosic-shell-support` directly. It needs no copy of any rule, so the
  `Presentation/*.cs` copies on Windows disappear with WinUI.

### Repository layout

```
apps/goosic-gpui/                 its own Cargo workspace, like apps/goosic-linux
    Cargo.toml                    workspace: the crates below; vendor/ excluded
    goosic-gpui/                  the application: screens, state binding, platform glue
    goosic-gpui-kit/              components and design tokens, no Goosic state
    goosic-web-host/              the web engine process (wry + tao)
    platform/                     windows/ (SMTC, tray, updater), linux/ (MPRIS, tray, Flatpak)
    vendor/                       the GPUI fork: six crates, every change marked GOOSIC
    packaging/                    Inno Setup for Windows, Flatpak manifest for Linux
```

The workspace stays outside the root one for the reason `apps/goosic-linux` does: CI builds the
root workspace on every system, and this one needs WebView2 or GTK. It links
`goosic-shell-support` and `goosic-protocol` and nothing else from `crates/`. It never links
`goosic-core`.

## The four contracts

Three assistants can work at once only if the seams between them are fixed first. These four are
written in phase 0, reviewed by all three, and after that changed only through a pull request
that the other two approve.

**C1: the web-host protocol** (`docs/WEB_HOST_PROTOCOL.md`, owner Codex). One JSON object per
line over the host's stdin and stdout, in the style of `docs/SHELL_CONTRACT.md`. Commands:

- `profile.open` and `profile.close`, by `webkitProfileId`;
- `playback.load` (video, generation, start position, volume);
- `playback.play`, `pause`, `seek` and `volume`;
- `login.begin` and `login.cancel`;
- `personal.read` (request id, reader, cursor);
- `quit`.

Events:

- `ready`;
- `sample`, which is validated, numbered for the lease, and carries the advertisement marker;
- `playOutcome`;
- `rejected`;
- `login.state`, which reports signed in, cancelled or failed, never a cookie;
- `personal.page`;
- `navigationRefused`;
- `error`.

The host never reports a credential, a media URL or a cookie.

**C2: the application state** (`goosic-gpui/src/state/`, owner Codex). A `ShellState` entity
that every screen reads and asks through. It holds:

- account and profile;
- route and history;
- catalog pages with their cursors and clamped flags;
- the queue, from `QueueEngine`;
- player state, from Rust samples;
- lyrics;
- settings;
- update status.

Screens never talk to the service or the web host. They call a method on `ShellState`, which
asks Rust or the host and updates itself from the answer. Its methods are the WinUI shell's
view-model operations, named after them, so the parity checklist can be ticked against them.

**C3: the component kit** (`goosic-gpui-kit`, owner Claude). These are the building blocks every
screen is made from, with accessibility built in, so that a screen cannot forget it:

- glass surface;
- button and icon button, toggle and switch;
- slider and seek bar;
- text field with input-method support;
- menu and context menu, popover, tooltip;
- list row, card and shelf, hero header;
- tabs and segmented control;
- scroll view with fades, toast, skeleton.

Every component takes a role and a label, and refuses to build without a label where the role
needs one.

**C4: design tokens** (`goosic-gpui-kit/src/tokens.rs`, owner Claude). Colours, type scale,
spacing, radii, glass presets, motion durations, curves and reduced-motion rules. They are taken
from [UI_DESIGN.md](UI_DESIGN.md) and the Mac app, not invented. When the two disagree,
UI_DESIGN.md wins, and the disagreement is written into it.

## Who does what

Each assistant owns an area. **Owning means it writes the files there.** The others read them,
review them, and ask for changes through a pull request comment. They never edit them. This
replaces "one branch, one assistant" with "one area, one assistant", which is what lets three
work on one product without conflicts.

The split follows each assistant's role: Claude improvises and builds, Codex is the voice of
reason, and Gemini is the reality check.

### Claude: rendering, design and the screens people look at

- **The GPUI fork.** Glass primitive, the wgpu renderer on all three systems (the Windows swap
  in `graphics.rs` included), upkeep against GPUI releases, and the upstream proposal for the
  glass primitive.
- **SparkGlass integration and visual acceptance**, with screenshots compared against the Mac
  app.
- **C3 and C4:** the kit and the tokens, including the text field with input-method support,
  focus rings and keyboard navigation.
- **Screens:**
  - the window frame and sidebar;
  - Home, Explore, Charts, Moods & genres and New releases;
  - search and its results;
  - album, playlist and artist pages, with the artist hero;
  - the player bar, full player and mini player;
  - motion, including the full player's slide.
- **Orchestration:** this plan, the status board, and merging into `feature/gpui-shell`.

### Codex: the web host, state, rules and invariants

- **C1 and C2.**
- **`goosic-web-host`, at full parity with `OfficialPlaybackHost.cs`:**
  - transport, seek and volume bootstrap;
  - stall recovery, page swaps and song versions;
  - advertisements reported, never bypassed;
  - the navigation policy, which leaves advertisement frames alone;
  - per-account profiles on WebView2 and WebKitGTK.
- **Sign-in:** the login window and the shared login navigation policy, ported from
  `AccountLoginWindow.cs`.
- **The personal catalog**, ported from `PersonalCatalogHost.cs`. It runs inside the account's
  profile, never through the protocol.
- **`ShellState`:** queue, saved queue, playlist editing, sorting and finding, likes, sleep
  timer, recent searches and preferences. Every rule goes into `goosic-shell-support` and
  nowhere else.
- **Lyrics:** timing, sync and the lyrics panel's state, from `LyricsTiming.cs` and
  `ShellViewModel.Lyrics.cs`. Claude draws the effects.
- **Shared crate changes on `development` after the freeze**, starting with the observer's post
  target as a parameter. Until then they go on `feature/gpui-shell` with tests.
- **Security review of every pull request that touches the web host, credentials or the
  protocol.**

### Gemini: the platforms, delivery and the truth on real machines

- **CI:**
  - build and test `apps/goosic-gpui` on Windows and Linux runners;
  - push checks on `feature/gpui-shell`;
  - headless glass snapshots on wgpu, compared with reference images.
- **Windows:**
  - SMTC media controls (`SystemMediaCommandAvailability` rechecked before anything reaches the
    state);
  - the tray icon;
  - the updater, via the shared `update_feed`;
  - Discord presence;
  - the Inno Setup installer and portable ZIP from `apps/goosic-windows/installer.iss`;
  - start-up and single-instance behaviour.
- **Linux:**
  - MPRIS, ported from `apps/goosic-linux` with its two rules: declare only what Goosic can
    honour, and keep `Position` out of `PropertiesChanged`;
  - the Flatpak on the GNOME runtime;
  - the tray, where the desktop has one;
  - single instance;
  - closing the window keeps the music playing.
- **Screens:** Settings, with sidebar customization, the account menu and the account screens.
- **The parity audit.** Gemini keeps the checklist below honest. An item is ticked only when
  Gemini has seen it work on a real Windows machine and a real Linux desktop, not when it
  compiles.
- **Accessibility audit:** Narrator on Windows and Orca on Linux, run against the kit and every
  screen.

### What each one reviews

Every pull request into `feature/gpui-shell` needs one approval from an assistant that does not
own the area:

- Codex reviews Claude's;
- Gemini reviews Codex's;
- Claude reviews Gemini's.

Anything that touches C1 to C4, the invariants, or `vendor/` needs both other assistants. Codex
still reviews releases as AGENTS.md says, and this does not ask for `@codex review` on these
pull requests unless the owner does.

## Phases

Each phase ends at a gate. The gate is a list of things the owner can check, and the next phase
starts only when it is met. Inside a phase, the three areas run in parallel.

### Phase 0: foundations (Claude leads; all three review)

- **The repository move (Claude).** Create `apps/goosic-gpui` from the spike: move the vendored
  fork, the shell, and the helper as `goosic-web-host`. Wire them as one workspace.
- **The contracts.** Write C1 and C2 (Codex) and C3 and C4 (Claude) as code with documentation,
  and get them reviewed by all three.
- **CI (Gemini).** `cargo build` and `cargo test` for `apps/goosic-gpui` on Windows, Linux and
  macOS runners, and push checks on `feature/gpui-shell`.
- **Records.** Update AGENTS.md §4 and §8 with the decisions above, and start the status board.

**Gate 0:** `feature/gpui-shell` builds on all three runners, the four contracts are merged, and
the spike's Home screen plays a song through `goosic-web-host` from the new location on this
Mac.

### Phase 1: the vertical slice

- **Claude:** the wgpu renderer on Windows; the kit's core (glass surface, buttons, slider, list
  row, card, shelf, text field); the window frame, sidebar, Home and player bar.
- **Codex:** `goosic-web-host` playback at transport parity on all three engines; per-account
  profiles; `ShellState` for routes, catalog pages, queue and player.
- **Gemini:**
  - headless glass snapshots in CI;
  - the first Windows installer build;
  - the first Flatpak build;
  - SMTC and MPRIS for play, pause, next and previous.

**Gate 1:** on a real Windows machine and a real Linux desktop, a guest can:

- open the app, see Home with glass, and play a song;
- hear it past 60 seconds;
- pause it from the system media controls;
- see the right state in the player bar.

The CI glass snapshots must match the Mac's within tolerance.

### Phase 2: accounts and browsing

- **Claude:**
  - search with recent searches;
  - Explore, Charts, Moods & genres tiles and New releases;
  - album, playlist and artist pages with the hero;
  - context menus.
- **Codex:**
  - sign-in and profiles;
  - the personal catalog;
  - likes;
  - Liked Music and library;
  - playlist sorting, finding and editing;
  - the "100+ songs" and clamped-page rules.
- **Gemini:**
  - Settings and the account screens;
  - sidebar customization;
  - the tray;
  - the updater against the real feed;
  - Discord presence.

**Gate 2:** a signed-in account can browse everything in the sidebar, search, like a song and
edit a playlist, on both systems, and sign-out leaves nothing behind.

### Phase 3: the player in full

- **Claude:**
  - the full player and its artwork backdrop and mesh;
  - the mini player, always on top;
  - the lyrics effects;
  - the full player's motion, respecting reduced motion.
- **Codex:**
  - lyrics timing and sync;
  - the queue panel's state, the saved queue and queue sources ("From Liked Music · 99 songs");
  - the sleep timer;
  - stall recovery and page swaps.
- **Gemini:**
  - media keys and the full SMTC and MPRIS surface;
  - start-up, single instance and close-to-keep-playing;
  - the accessibility audit, with Narrator and Orca.

**Gate 3:** every item in the checklist is ticked on both systems.

### Phase 4: release

- **Gemini:** packaging, signing, the release workflow, and the README update.
- **Claude:** release notes in the house style, and the final visual pass.
- **Codex:** the security review of the whole diff, and the release review that AGENTS.md
  already asks of it.

The WinUI shell is removed in the same release.

**Gate 4:** the owner has used the GPUI shell as their daily player on Windows for a week, and
the release ships through `tools/release.sh`.

## Parity checklist

The checklist lives in `apps/goosic-gpui/PARITY.md`. Gemini creates it in phase 0 from the WinUI
sources, one line per behaviour, each naming the WinUI file it comes from. The areas, with the
WinUI code each is measured against:

| Area | WinUI source | Owner |
|---|---|---|
| Window, layout, sidebar, customization | `MainWindow.Layout.cs`, `MainWindow.SidebarCustomization.cs`, `MainWindow.SidePanel.cs` | Claude, Gemini |
| Navigation and pages | `MainWindow.Navigation.cs`, `Presentation/DetailLayout.cs`, `MainWindow.ArtistHero.cs` | Claude |
| Player bar, full player, mini player | `MainWindow.Player.cs`, `MainWindow.FullPlayer.cs`, `MainWindow.MiniPlayer.cs`, `Views/FullPlayerArtworkBackdrop.cs`, `ViewModels/NowPlayingMesh.cs` | Claude |
| Motion | `MainWindow.Motion.cs` | Claude |
| Menus | `MainWindow.Menus.cs` | Claude |
| Lyrics | `ViewModels/ShellViewModel.Lyrics.cs`, `Presentation/LyricsTiming.cs`, `Views/LyricsEffects.cs`, `MainWindow.Lyrics.cs` | Codex (state), Claude (drawing) |
| Queue, saved queue, sources | `ShellViewModel.Queue.cs`, `ShellViewModel.SavedQueue.cs`, `Service/SharedQueue.cs` | Codex |
| Playlists: editing, sorting, finding | `ShellViewModel.PlaylistEditing.cs`, `ShellViewModel.Sorting.cs` | Codex |
| Accounts, sign-in, likes | `ShellViewModel.Account.cs`, `Service/AccountLoginWindow.cs`, `MainWindow.Account.cs` | Codex, Gemini (screens) |
| Official playback | `Service/OfficialPlaybackHost.cs`, `Presentation/PlaybackRules.cs` | Codex |
| Personal catalog | `Service/PersonalCatalogHost.cs` | Codex |
| Artwork | `Service/ArtworkLoader.cs` | Claude |
| Settings and preferences | `ShellViewModel.Settings.cs`, `MainWindow.ShellSettings.cs`, `Service/ShellPreferences.cs` | Gemini |
| Sleep timer | `MainWindow.SleepTimer.cs` | Codex |
| Updates | `Service/AppUpdater.cs`, `MainWindow.Updates.cs` | Gemini |
| Tray, media controls, Discord | `Service/TrayIcon.cs`, SMTC in `OfficialPlaybackHost.cs`, `Service/DiscordPresence.cs` | Gemini |
| Installer | `installer.iss`, `build-installer.ps1`, `package.ps1` | Gemini |

## How the three work together

- **Checkouts.** Each assistant works in its own checkout:
  `sh tools/agent-worktree.sh <agent> feature/gpui-<area>-<slug> feature/gpui-shell`.
  [PARALLEL_AGENTS.md](PARALLEL_AGENTS.md) still holds: one branch per assistant, and only one
  assistant runs the live app at a time.
- **Small pull requests, often.** Each one goes into `feature/gpui-shell`, says which checklist
  lines it ticks, and carries the usual Parity section: Windows and Linux are both "this pull
  request"; the Mac is either "already behaves this way" or names its own pull request.
- **Subagents** are welcome for searching, porting and testing. They work inside their
  assistant's area and checkout, and their assistant answers for what they change.
- **The status board** is `apps/goosic-gpui/STATUS.md`, one section per assistant:
  - what it is doing;
  - what it has merged;
  - what it is blocked on, and by whom.

  Each assistant edits only its own section. A blocker names the contract or pull request it
  waits for.
- **Contract changes** go through a pull request titled `contract: …` that the other two approve.
  Nobody works around a contract in their own area.
- **Windows and Linux checks.** CI runners build and test. Live checks need a real machine, which
  the owner runs or lends: a Windows PC, a Linux desktop, or UTM virtual machines on this Mac.
  Gemini schedules them, and a gate is never claimed from CI alone.
- **The Mac.** Anything that changes a shared rule or the design is also done in the SwiftUI app,
  in the same piece of work, as AGENTS.md §8 asks. The GPUI shell never runs on the Mac as a
  product. It runs there only for development and screenshots.

## Invariants

Each of these is from AGENTS.md §3. A pull request that seems to need one broken stops and asks
the owner.

- **`goosic-core` is the single playback authority.** Nothing loads before the claim, and every
  sample carries the generation.
- **The service's stdout is protocol-only.** The web host's stdout is its own protocol only. Both
  send diagnostics to stderr.
- **Catalog reads stay anonymous.** Personal reads run only inside the account's web profile.
- **Credentials never cross either pipe,** and never reach stdout or a log.
- **Advertisements are reported, never bypassed.** No navigation policy, script or blocker in
  the web host may stop an advertisement from loading or playing.
- **No downloads**, no yt-dlp, and no local-file playback.
- **A clamped page says so,** and a partial list counts as "100+".
- **Ported code keeps its GPL notice.** The vendored GPUI keeps Apache-2.0, and SparkGlass keeps
  MIT.

## Risks, and when to stop

- **GPUI breaks its API.** The fork pins GPUI 0.3.0, and Claude rebases on purpose, not by
  surprise. If upkeep passes about one day a month, raise it with the owner.
- **Windows rendering.** If the wgpu swap is not drawing correctly on a real Windows machine by
  the end of phase 1, stop and decide with the owner between keeping GPUI's Direct3D 11 renderer
  with a glass pass ported to HLSL, or going back to WinUI.
- **WebKitGTK and the player's attestation.** If a song does not play past 60 seconds on Linux
  in phase 1 with the GTK shell's user agent, stop and compare with the GTK shell, which already
  works.
- **Accessibility.** GPUI publishes its accessibility tree only after the first request. The kit
  must work around that or patch GPUI in phase 1, because Narrator and Orca cannot be an
  afterthought.
- **Scope.** Full parity is about 28,000 lines of WinUI to match. If a phase runs past twice its
  estimate, Claude says so on the status board and the owner decides what moves.

## Kick-off prompts

Paste these into each assistant to start phase 0. Each one is complete on its own.

### Codex

> You are JARVIS on the GoosicReborn GPUI shell. Read AGENTS.md, then docs/GPUI_SHELL_PLAN.md
> (on `feature/gpui-shell`), then prototypes/gpui-shell/FINDINGS.md and
> prototypes/playback-helper/src/main.rs. You own the web host, the application state, the
> shared rules and the invariants. Phase 0 for you:
>
> 1. Run `sh tools/agent-worktree.sh codex feature/gpui-contract-web-host feature/gpui-shell`.
> 2. Write C1, `docs/WEB_HOST_PROTOCOL.md`, with serde types in
>    `apps/goosic-gpui/goosic-web-host/src/protocol.rs` and round-trip tests.
> 3. On a second branch, `feature/gpui-contract-state`, write C2: the `ShellState` skeleton in
>    `apps/goosic-gpui/goosic-gpui/src/state/`, with its method list mapped to the WinUI
>    view-model operations.
>
> Wait for Claude's repository move before you branch; the status board says when it has
> landed. Open each as a pull request into `feature/gpui-shell` titled `contract: …`. Update
> your section of `apps/goosic-gpui/STATUS.md`. Use subagents for reading the WinUI sources.
> Never weaken an invariant. If one is in the way, stop and say so.

### Gemini

> You are Ultron on the GoosicReborn GPUI shell: the reality check. Read AGENTS.md, then
> docs/GPUI_SHELL_PLAN.md (on `feature/gpui-shell`) and prototypes/gpui-shell/FINDINGS.md. You
> own CI, the Windows and Linux platform layers, packaging, Settings and accounts screens, and
> the parity and accessibility audits. Phase 0 for you:
>
> 1. Run `sh tools/agent-worktree.sh gemini feature/gpui-ci feature/gpui-shell`.
> 2. Add CI jobs that build and test `apps/goosic-gpui` on Windows, Linux and macOS runners, and
>    add push checks for `feature/gpui-shell`.
> 3. On `feature/gpui-parity`, create `apps/goosic-gpui/PARITY.md` from the WinUI sources: one
>    line per behaviour, each naming its WinUI file, its owner and its phase.
>
> Wait for Claude's repository move before you branch; the status board says when it has
> landed. Open pull requests into `feature/gpui-shell`, and update your section of
> `apps/goosic-gpui/STATUS.md`. Use subagents freely. Tick nothing you have not seen work on a
> real machine.

### Claude

> You are FRIDAY on the GoosicReborn GPUI shell, and you orchestrate it. Read AGENTS.md and
> docs/GPUI_SHELL_PLAN.md. Phase 0 for you:
>
> 1. Run `sh tools/agent-worktree.sh claude feature/gpui-scaffold feature/gpui-shell`.
> 2. Move the spike into `apps/goosic-gpui`: the vendored fork, `goosic-gpui`, and
>    `goosic-web-host`.
> 3. Write C3 and C4 in `goosic-gpui-kit`.
> 4. Update AGENTS.md §4 and §8 with the plan's decisions.
> 5. Start `apps/goosic-gpui/STATUS.md`.
>
> Merge reviewed pull requests into `feature/gpui-shell`, and keep the status board true.
