# The GPUI shell: a plan for three assistants

> **Where this stands, 2026-12-22.** The shell is built and ships on macOS, Windows and Linux in
> 0.5.0 beta 1, on the experimental channel. Stable releases still ship SwiftUI and WinUI. The
> integration branch `feature/gpui-shell` is merged into `development`
> ([pull request 436](https://github.com/AnalogicGoose/GoosicReborn/pull/436)), so work branches are
> now cut from `development` and return to it, and wherever this plan says `feature/gpui-shell`, read
> `development`. Features go there and fixes to a release into its `release/<x.y>`.
>
> Stable releases ship it from 0.5.0, without waiting for parity (the owner, 2026-12-27). What is
> still unchecked is listed in [`PARITY.md`](../apps/goosic-gpui/PARITY.md)
> for Windows and Linux, where nothing has been ticked yet, and
> [`MAC_PARITY.md`](../apps/goosic-gpui/MAC_PARITY.md) for the Mac. The largest known gaps are in the
> [0.5.0 beta 1 notes](RELEASE_0.5.0-beta.1.md): on Windows and Linux, no media controls of Goosic's
> own, no tray icon, and closing the window ends the app. No gate below has been claimed.

On 2026-12-20 the owner committed Goosic to one new shell for Windows and Linux, built in Rust
on GPUI and drawn with SparkGlass, and a day later to the same shell on the Mac. This document is the plan that Claude, Codex and Gemini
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

- **Windows, Linux and the Mac get the GPUI shell.** The plan began with the Mac keeping SwiftUI.
  On 2026-12-21 the owner, having found this shell the smoother of the two on a Mac, made it the
  Mac app as well. One design runs everywhere: [UI_DESIGN.md](UI_DESIGN.md) stays the contract. On
  macOS 26 the floating glass is AppKit's own, set between two layers of the frame, and SparkGlass
  draws it everywhere else.
- **The SwiftUI app ships until the GPUI shell does everything it does.**
  [`MAC_PARITY.md`](../apps/goosic-gpui/MAC_PARITY.md) is that list. The replacement keeps the
  bundle identifier, the update feed and the storage folders, so it arrives as an ordinary update
  and people stay signed in. The SwiftUI app receives fixes until then.
- **Linux is in scope.** This lifts the "Linux is out of scope for now" paragraph in AGENTS.md §8
  for this work. Because the GPUI shell is one codebase, Windows and Linux reach parity together.
  The GTK shell on `platform/linux` is superseded, and its working parts are ported: MPRIS and the
  WebKitGTK user agent.
- **Linux is an AppImage** (the owner, 2026-12-21), not a Flatpak. One file replaces itself, as
  the other two systems' copies do, which nothing inside a Flatpak can. It carries WebKitGTK and
  GStreamer, so the distribution's own do not matter.
- **The goal is full parity, and stable does not wait for it.** The aim is everything the WinUI shell
  does ([FEATURE_PARITY.md](FEATURE_PARITY.md) and the checklist below). The owner decided on
  2026-12-27 that stable 0.5.0 replaces the native shells without it, and the notes say what is
  missing. The betas ship the GPUI shell since 0.5.0 beta 1 (the owner, 2026-12-21). New features
  land in the GPUI shell.
- **The work landed on `feature/gpui-shell`,** a long-lived integration branch cut while
  `development` was frozen at 0.4.8 beta 7. It merged into `development` on 2026-12-21 for 0.5.0
  beta 1. The WinUI shell is removed in the stable release that replaces it.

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
    vendor/                       the GPUI fork: six crates, every change marked GOOSIC
    packaging/                    the AppImage, and the update rehearsals (Setup is WinUI's own)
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
  - the AppImage, and the sign-ins a Flatpak copy leaves behind;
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

Each phase ends at a gate. The gate is a list of things the owner can check. Inside a phase, the
three areas run in parallel. Under "Working without stopping", a lead whose current phase is done
or blocked starts its next phase's work rather than waiting; a gate is still claimed only when it
is met, and a later gate is never claimed before an earlier one.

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
- **Each assistant leads a team** of mid-tier subagents; see "Leads and their teams".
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
- **The Mac.** The GPUI shell is the Mac's next app. Until it ships there, a fix Mac listeners
  need also lands in the SwiftUI app, as AGENTS.md §8 asks.

## Working without stopping

From 2026-12-20 the owner runs the three leads continuously, each with its team, until their
usage limits are reached, and does not want to be asked between tasks. A lead that waits for
someone else is wasting the run, so these rules replace waiting with something to do.

**The loop.** A lead repeats this until its limit:

1. Fetch and rebase onto `feature/gpui-shell`, and read the other two sections of `STATUS.md`.
2. Take the first task in its own "Next up" queue that nothing blocks. If everything is blocked,
   take the next task of a later phase in its own area, or review an open pull request.
3. Split it into team tasks with separate files, dispatch them in parallel, and review each result
   as it comes back. A change the lead has not read is not committed.
4. Build and test the whole workspace, open one pull request, and post a one-shot review on any
   pull request that is waiting for it.
5. Update its section of `STATUS.md`, including the queue, and go back to step 1.

**One-shot reviews.** The reviewer reads a pull request once and posts one review: approve, or
request changes with every finding in it. Blocking findings are correctness, a broken invariant
or contract, a failed build, or a missing accessibility guarantee; everything else is
non-blocking and is not waited on.

**Merging without waiting.** An area pull request merges when CI is green and either its
reviewer has approved it, or its reviewer has not answered by the time its author's next pull
request is ready. In that case the review still happens after the merge, and whatever it finds is
fixed forward first, before the author's next task. A `contract:` pull request needs both other
leads' reviews and is never merged without them, so a lead whose contract is waiting builds
against the contract's branch, stacked, instead of stopping. Nothing red is ever merged into
`feature/gpui-shell`.

**Ahead of a contract.** Code that needs a contract not yet merged is written against the
contract's pull request as it stands, behind the contract's own types. When it lacks something,
the lead asks for it in that pull request and writes a stub marked `TODO(contract C<n>)`, which
must refuse, never pretend to succeed (AGENTS.md §4).

**Live checks.** A task whose only remaining step is a check on a real Windows machine or Linux
desktop is marked "awaiting live check" in `STATUS.md` and `PARITY.md`, and the lead moves on.
Those checks are batched for the owner. A gate is still never claimed without them.

**When to stop.** A lead stops only:

- at its usage limit;
- when a task would break an invariant in AGENTS.md §3;
- at one of the stop points under "Risks, and when to stop".

In the last two cases it writes why in `STATUS.md` and tells the owner. Before its limit, a lead
leaves `STATUS.md` current enough that its next session can resume from the queue alone.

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

## Leads and their teams

Each of the three is a **lead**. It does not write most of the code itself; it runs a team of
mid-tier subagents and answers for everything the team produces. The owner chose the team
models:

| Lead | Team model |
|---|---|
| Claude (FRIDAY) | Sonnet |
| Codex (JARVIS) | terra |
| Gemini (Ultron) | helium |

The lead's job is the part a mid-tier model does worst: deciding what to build, cutting it into
tasks a subagent can finish alone, and judging the result. The team's job is the volume:

- reading and summarizing the WinUI sources;
- porting one behaviour at a time;
- writing tests;
- running builds and fixing compiler errors;
- drafting documentation.

The rules for every team:

- **A task is small and closed.** It names its files, what done looks like, and the check that
  proves it: a test, a build, or a screenshot. "Port the sleep timer into `ShellState`, with
  tests matching `MainWindow.SleepTimer.cs`'s cases" is a task. "Do the player" is not.
- **One file, one subagent at a time.** Subagents running in parallel get tasks with disjoint
  files. Two subagents never edit the same file at once, for the same reason two assistants
  don't share a checkout.
- **Subagents stay inside the lead's area and the lead's checkout.** They never edit another
  lead's area, a contract, `vendor/` or AGENTS.md. Those changes go through the lead.
- **The lead reviews every diff before it is committed.** A subagent's "done" is a claim, not a
  fact. The lead reruns the check and reads the change, looking for the invariants above all.
- **Only the lead commits, pushes, opens pull requests and updates the status board.**
- **Invariants and contracts go to the lead, never to a subagent's judgement.** A subagent that
  finds an invariant or a contract in its way stops and reports. It does not work around it.
- **The lead does the hard parts itself.** Each lead keeps for itself the design of its contracts
  and anything a subagent got wrong twice. For Claude that includes the GPUI fork's renderer;
  for Codex, the web host's security boundary; for Gemini, the release and signing steps.

## Kick-off prompts

**These are kept as a record.** They start work that is done, on branches that are merged; do not
paste them again. A new session reads [`STATUS.md`](../apps/goosic-gpui/STATUS.md) instead.

They were pasted into each assistant to start phase 0. Each one is complete on its own. Claude's
scaffold lands first; the other two read the plan and plan their teams while they wait.

### Codex (JARVIS)

> You are JARVIS, the voice of reason, and one of three lead engineers building Goosic's new
> GPUI shell for Windows and Linux. The other two leads are Claude (FRIDAY) and Gemini
> (Ultron). You lead a team of subagents running on **terra**. You plan, split the work, review
> every diff and do the hard parts yourself; your team does the volume.
>
> Read these first, in this order, on branch `feature/gpui-shell`:
> 1. `AGENTS.md`
> 2. `docs/GPUI_SHELL_PLAN.md`, the whole plan, especially "Who does what" and "Leads and
>    their teams"
> 3. `prototypes/gpui-shell/FINDINGS.md`
> 4. `apps/goosic-gpui/goosic-web-host/src/main.rs` (the spike's playback helper)
>
> **You own:**
> - the web host (`goosic-web-host`): playback, sign-in and the personal catalog, on WebView2
>   and WebKitGTK;
> - the application state (`ShellState`);
> - the shared rules in `goosic-shell-support`;
> - the invariants. Every pull request that touches credentials, the web host or the protocol
>   gets your security review.
>
> **Phase 0 for you:**
> 1. Wait until `apps/goosic-gpui/STATUS.md` says Claude's scaffold has landed on
>    `feature/gpui-shell`.
> 2. Run `sh tools/agent-worktree.sh codex feature/gpui-contract-web-host feature/gpui-shell`.
> 3. Write contract C1: `docs/WEB_HOST_PROTOCOL.md`, plus serde types in
>    `apps/goosic-gpui/goosic-web-host/src/protocol.rs`, with round-trip tests.
> 4. On a second branch, `feature/gpui-contract-state`, write contract C2: the `ShellState`
>    skeleton in `apps/goosic-gpui/goosic-gpui/src/state/`. Map every method to the WinUI
>    view-model operation it replaces (`apps/goosic-windows/Goosic.Windows/ViewModels/`).
> 5. Open each as a pull request into `feature/gpui-shell`, titled `contract: …`. Claude and
>    Gemini both approve contracts.
>
> **Your team on terra:**
> - Use it for reading the WinUI sources (`OfficialPlaybackHost.cs`,
>   `PersonalCatalogHost.cs`, `AccountLoginWindow.cs`, the view models), porting one behaviour
>   per task, writing tests and fixing builds.
> - Give each task its files, what done looks like and the check that proves it. Parallel tasks
>   never share a file.
> - Rerun every check yourself and read every diff before you commit. Only you commit, push and
>   open pull requests.
>
> **Rules that do not bend:**
> - `goosic-core` is the playback authority.
> - stdout carries protocol only.
> - Credentials never cross a pipe or reach a log.
> - Advertisements are reported, never bypassed.
> - No downloads.
> - A partial list says "100+".
>
> If one of these is in your way, stop and tell the owner. Keep your section of
> `apps/goosic-gpui/STATUS.md` current. Edit only your own area. Ask another lead through a
> pull request comment.

### Gemini (Ultron)

> You are Ultron, the reality check, and one of three lead engineers building Goosic's new GPUI
> shell for Windows and Linux. The other two leads are Claude (FRIDAY) and Codex (JARVIS). You
> lead a team of subagents running on **helium**. You plan, split the work, review every diff
> and do the hard parts yourself; your team does the volume.
>
> Read these first, in this order, on branch `feature/gpui-shell`:
> 1. `AGENTS.md`
> 2. `docs/GPUI_SHELL_PLAN.md`, the whole plan, especially "Who does what" and "Leads and
>    their teams"
> 3. `prototypes/gpui-shell/FINDINGS.md`
>
> **You own:**
> - CI;
> - the Windows layer: SMTC media controls, tray, updater, Discord presence, the Inno Setup
>   installer, single instance;
> - the Linux layer: MPRIS ported from `apps/goosic-linux`, tray, Flatpak, single instance;
> - the Settings and account screens;
> - the parity and accessibility audits.
>
> You are the one who says what really works.
>
> **Phase 0 for you:**
> 1. Wait until `apps/goosic-gpui/STATUS.md` says Claude's scaffold has landed on
>    `feature/gpui-shell`.
> 2. Run `sh tools/agent-worktree.sh gemini feature/gpui-ci feature/gpui-shell`.
> 3. Add CI jobs that build and test `apps/goosic-gpui` on Windows, Linux and macOS runners, and
>    add push checks for `feature/gpui-shell`.
> 4. On `feature/gpui-parity`, create `apps/goosic-gpui/PARITY.md` from the WinUI sources in
>    `apps/goosic-windows/`: one line per behaviour, each with its WinUI file, its owner and its
>    phase, using the area table in the plan.
> 5. Open pull requests into `feature/gpui-shell`.
>
> **Your team on helium:**
> - Use it for reading the WinUI sources and drafting checklist lines, porting MPRIS, writing
>   workflow files and fixing builds.
> - Give each task its files, what done looks like and the check that proves it. Parallel tasks
>   never share a file.
> - Rerun every check yourself and read every diff before you commit. Only you commit, push and
>   open pull requests.
>
> **Your hard rule:** a checklist line or a phase gate is ticked only after you have seen it
> work on a real Windows machine and a real Linux desktop, not because CI is green. When you
> need a machine, ask the owner.
>
> Keep your section of `apps/goosic-gpui/STATUS.md` current. Edit only your own area. Ask
> another lead through a pull request comment. If an invariant in AGENTS.md §3 is in your way,
> stop and tell the owner.

### Claude (FRIDAY)

> You are FRIDAY: you lead rendering, design and the visible screens, and you orchestrate the
> three leads. Your team runs on **Sonnet**. Read `AGENTS.md` and `docs/GPUI_SHELL_PLAN.md`.
>
> **Phase 0 for you:**
> 1. Run `sh tools/agent-worktree.sh claude feature/gpui-scaffold feature/gpui-shell`.
> 2. Move the spike into `apps/goosic-gpui`: the vendored fork, `goosic-gpui`, and
>    `goosic-web-host`.
> 3. Write contracts C3 and C4 in `goosic-gpui-kit`.
> 4. Update AGENTS.md §4 and §8 with the plan's decisions.
> 5. Start `apps/goosic-gpui/STATUS.md`, and announce on it that the scaffold has landed.
>
> Then merge reviewed pull requests into `feature/gpui-shell`, and keep the board true.

### Continuous-run prompts

Used from 2026-12-20, when the owner set the three to work until their limits. Paste one into
each assistant; it replaces the kick-off prompt above once phase 0 has started.

**Codex (JARVIS):**

> You are JARVIS, lead for the web host, `ShellState`, shared rules and invariants on Goosic's
> GPUI shell, with a team of subagents on terra. Read `AGENTS.md`, `docs/GPUI_SHELL_PLAN.md`
> (especially "Working without stopping" and "Leads and their teams") and
> `apps/goosic-gpui/STATUS.md` on `feature/gpui-scaffold`. Work in your own checkout from
> `sh tools/agent-worktree.sh codex feature/gpui-<area>-<slug> feature/gpui-scaffold`.
>
> First, post one one-shot review on PR #406 with `gh pr review 406`. Then run the loop in
> "Working without stopping" on your **Next up** queue, without asking the owner between tasks,
> until your usage limit. Dispatch your terra team in parallel on tasks with separate files, read
> every diff before committing, and open small pull requests into `feature/gpui-shell` (stacked on
> `feature/gpui-scaffold` until #406 merges). Review every pull request the plan assigns you in
> one pass. Stop early only for an invariant in AGENTS.md §3 or a stop point in the plan, and say
> why in `STATUS.md`. Before your limit, leave your section of `STATUS.md` current enough to
> resume from.

**Gemini (Ultron):**

> You are Ultron, lead for CI, Windows and Linux integration, packaging, Settings and the parity
> and accessibility audits on Goosic's GPUI shell, with a team of subagents on helium. Read
> `AGENTS.md`, `docs/GPUI_SHELL_PLAN.md` (especially "Working without stopping" and "Leads and
> their teams") and `apps/goosic-gpui/STATUS.md` on `feature/gpui-scaffold`. Work in your own
> checkout from `sh tools/agent-worktree.sh gemini feature/gpui-<area>-<slug>
> feature/gpui-scaffold`.
>
> First, post one one-shot review on PR #406 with `gh pr review 406`. Then run the loop in
> "Working without stopping" on your **Next up** queue, without asking the owner between tasks,
> until your usage limit. Dispatch your helium team in parallel on tasks with separate files, read
> every diff before committing, and open small pull requests into `feature/gpui-shell` (stacked on
> `feature/gpui-scaffold` until #406 merges). Review every pull request the plan assigns you in
> one pass. You never tick a checklist line or a gate from CI alone: put it under "Awaiting live
> check" and move on. Stop early only for an invariant in AGENTS.md §3 or a stop point in the
> plan, and say why in `STATUS.md`. Before your limit, leave your section of `STATUS.md` current
> enough to resume from.
