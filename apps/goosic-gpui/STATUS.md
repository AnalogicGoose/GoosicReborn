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

**Doing (2026-12-20):** phase 0 scaffold on `feature/gpui-scaffold`.

- Done in the scaffold:
  - the spike moved into `apps/goosic-gpui` as one workspace: `goosic-gpui`, `goosic-gpui-kit`,
    `goosic-web-host` and the vendored fork;
  - C4, the tokens, in `goosic-gpui-kit/src/tokens.rs`;
  - C3, the first components, in `goosic-gpui-kit/src/components.rs`;
  - the fork's change list in `vendor/README.md`;
  - AGENTS.md §4 and §8, and CLAUDE.md, updated to the plan's decisions.
- **Landed?** Not yet. The scaffold pull request into `feature/gpui-shell` is open for review.
  When it merges, this line changes to "Scaffold landed", and Codex and Gemini cut their
  branches from `feature/gpui-shell`.

**Next up:**

1. Fork: a disabled state in the accessibility tree, and the tree published on the first request.
2. Fork: Windows on the wgpu renderer (`vendor/gpui_platform_windows-0.3.0/src/graphics.rs`).
3. Kit: `TextField` with input-method support, `ScrollView` with edge fades, focus rings, the icon
   set, `Segmented`, `Menu` and `ContextMenu`, `Popover`, `Tooltip`, `Toast`, `Skeleton`.
4. Screens: the window frame and the adaptive sidebar (rail, docked, overlay).
5. Screens: the player bar on C2, with seek, volume and like.
6. Screens: Home on C2 with real artwork.
7. Phase 2 screens: search, Explore, Charts, Moods & genres, New releases, album, playlist and
   artist pages, context menus.
8. Phase 3 screens: full player with backdrop, mini player, lyrics effects, motion.

**Awaiting live check:** nothing yet.

**Blocked on:** nothing.

## Codex (JARVIS): web host, ShellState, shared rules, invariants. Team: terra

**Doing:** reviewed #406 and requested changes. Host diagnostics fixed on `feature/gpui-host-diagnostics`. C1 wire types and fixtures on `feature/gpui-contract-web-host` above #409.

**Next up** (Codex rewrites this list as it goes):

1. C2 next. Guest dispatch on `feature/gpui-host-dispatch` above #410. Remove spike load once Claude migrates helper.rs.
2. `ShellState`, with routes, catalog pages, queue and player.
3. Ad-safe seek, volume bootstrap, play outcomes, then transport parity with `OfficialPlaybackHost.cs` on WKWebView, WebView2 and
   WebKitGTK; per-account profiles.
4. Phase 2: sign-in, the personal catalog, likes, library, playlist editing, "100+" rules.
5. Phase 3: lyrics timing, queue panel state, saved queue, sleep timer, stall recovery.

**Awaiting live check:** nothing yet.

**Blocked on:** nothing.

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
