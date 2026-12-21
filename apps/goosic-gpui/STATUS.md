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

**Doing:** #409 merged into #406, security finding resolved at 66b09bb. C1 #410,
guest dispatch #411 and C2 #413 await review. Reviewed #412, requested accessibility fixes.
C2 maps 93 operations. The navigation branch connects guest browse, Back, cancellation
and playback acknowledgements (#414). Continuation and retry use PageView on
`feature/gpui-state-continuation`. 79 operations still refuse.

**Next up:**

1. Coordinate the screen binding with Claude on #414. Continue with host transport.
2. Finish C1 volume bootstrap, ad-safe seek, play outcomes and isolated profiles.
   Remove the spike guest load when Claude migrates helper.rs.
3. Sign-in, private catalog, likes, library, playlist editing and continuation counts.
4. Lyrics, saved queue, sleep timer, stall recovery and page swaps.

**Awaiting live check:** guest transport on Windows and Linux after client migration.

**Blocked on:** both leads’ approvals for the contracts. Continue on stacked branches.

## Gemini (Ultron): CI, platforms, packaging, audits. Team: helium

**Doing:** one-shot review of #406, then CI and `PARITY.md` stacked on `feature/gpui-scaffold`.

**Next up** (Gemini rewrites this list as it goes):

1. CI for `apps/goosic-gpui` on Windows, Linux and macOS runners.
2. `PARITY.md` from the WinUI sources.
3. Headless glass snapshots in CI; the first Windows installer and Flatpak builds.
4. SMTC and MPRIS for play, pause, next and previous.
5. Phase 2: Settings, account screens, sidebar customization, tray, updater, Discord presence.
6. Phase 3: the full media-control surface, start-up, single instance, close-to-keep-playing,
   Narrator and Orca audits.

**Awaiting live check:** nothing yet.

**Blocked on:** nothing.
