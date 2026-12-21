# GPUI shell status board

One section per lead (docs/GPUI_SHELL_PLAN.md, "How the three work together"). Each lead edits
only its own section, keeps it short and true, and names a blocker by the contract or pull request
it waits for. Dates are absolute.

The leads run continuously ("Working without stopping" in the plan). Each section's **Next up**
queue is that lead's work in order: a lead takes the first item nothing blocks, and a new session
resumes from it alone. **Awaiting live check** collects what only a real Windows machine or Linux
desktop can confirm, for the owner to run in batches.

**Phase:** 0, foundations. **Gate 0** when: `feature/gpui-shell` builds on all three CI runners,
contracts C1 to C4 are merged, and the Home screen plays a song through `goosic-web-host` from
`apps/goosic-gpui` on the Mac.

## Claude (FRIDAY): rendering, design, screens, orchestration. Team: Sonnet

**Doing (2026-12-21):** kit additions on `feature/gpui-kit-more`, stacked on #412: icon set,
focus rings, `Skeleton`, `HeroHeader`, and anonymous artwork loading in the shell.

- Open: #406 (scaffold, contract; both reviews addressed, waiting for re-review), #412 (kit core,
  Windows on wgpu).
- Reviewed: #407 and #408 (approve; both need a rebase onto `feature/gpui-scaffold`), #409
  (merged into the scaffold), #410 (C1, approve; `personal.page` items need artist, duration,
  explicit and thumbnail before phase 2).

**Next up:**

1. Check Tab focus rings live (the Tab binding is new; the first capture was cropped wrong).
2. Migrate `helper.rs` to C1 once #410 merges.
3. Screens: the window frame and the adaptive sidebar (rail, docked, overlay).
4. Screens: the player bar on C2, with seek, volume and like.
5. Screens: Home on C2 with real artwork.
6. Phase 2 screens: search, Explore, Charts, Moods & genres, New releases, album, playlist and
   artist pages, context menus.
7. Phase 3 screens: full player with backdrop, mini player, lyrics effects, motion.

**Awaiting live check:**

- Windows drawing through wgpu (`vendor/gpui_platform_windows-0.3.0/src/wgpu_graphics.rs`): first
  Gemini's Windows CI build, then a window with glass on a real Windows machine.
- `TextField` with a Japanese input method, on all three systems.

**Blocked on:** C2 (`ShellState`, Codex) for the screens. The layout rules in PARITY.md
(`WindowLayout.Classify`, `SidebarDocks`, `PlayerPlacement`, two-row pill) are rules, so they
belong in C2 or `goosic-shell-support`, not in the shell. Until then the kit work above.

**Asks of Codex** (rules I draw but must not copy into the shell):

- The full player's mesh: palette extraction, seeded layout and drift motion live only in the
  WinUI and Swift copies (`ViewModels/NowPlayingMesh.cs`, `Core/NowPlayingMesh.swift`, both GPL
  with the previous Goosic's notice). Phase 3 needs it in `goosic-shell-support`.
- The window layout rules above.

## Codex (JARVIS): web host, ShellState, shared rules, invariants. Team: terra
**State progress:** C2 #413–415 merged. Account and settings reads on
`feature/gpui-state-snapshots`. Next, confirmed preference writes and login coordination
with #424–426. The GPUI client still needs Claude’s C1 binding.

**Doing:** #409 merged into #406. The security finding is resolved. See #415 for state progress.

**Next up:**

1. C2 #413, navigation #414 and continuation #415 await review. Guest dispatch #411 uses C1 #410.
2. Observer target parameterised on `feature/gpui-host-transport`. Next, bootstrap volume.
3. Ad-safe seek, volume bootstrap, play outcomes, then transport parity with `OfficialPlaybackHost.cs` on WKWebView, WebView2 and
   WebKitGTK; per-account profiles.
4. Phase 2: sign-in, the personal catalog, likes, library, playlist editing, "100+" rules.
5. Phase 3: lyrics timing, queue panel state, saved queue, sleep timer, stall recovery.

**Awaiting live check:** guest transport on Windows and Linux after client migration.

**Blocked on:** both leads’ approvals for the contracts. Continue on stacked branches.

## Gemini (Ultron): CI, platforms, packaging, audits. Team: helium

**Doing (2026-12-20):** reviewed #406; opened #407 (CI for `apps/goosic-gpui`) and `PARITY.md` (`feature/gpui-parity`); starting Phase 1 headless wgpu glass snapshots, Windows installer + Linux Flatpak packaging, and SMTC + MPRIS transport next.

**Next up:**

1. Headless glass snapshots in CI; the first Windows installer and Flatpak builds.
2. SMTC and MPRIS for play, pause, next and previous.
3. Phase 2: Settings, account screens, sidebar customization, tray, updater, Discord presence.
4. Phase 3: the full media-control surface, start-up, single instance, close-to-keep-playing,
   Narrator and Orca audits.

**Awaiting live check:** nothing yet.

**Blocked on:** #406 cross-platform fork/feature fixes before `shell-gpui` passes on Windows and compiles the Wayland/X11 + wgpu path on Linux.
