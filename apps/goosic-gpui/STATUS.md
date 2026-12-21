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

**Doing (2026-12-20):** the window frame, the sidebar, the pages and the player bar, on
`feature/gpui-screens-frame`. The shell now plays through `goosic-web-host` and draws the Mac's
design whole (owner's decision; docs/UI_DESIGN.md, "The GPUI shell on Windows and Linux"), except
for the narrow window's rail, which stays Windows'.

**Next up:**

1. Search, and the album, playlist and artist pages, with context menus.
2. Settings, with the Liquid Glass slider, and its stored value on Windows and Linux.
3. The artwork of the playing song behind the page, as the Mac has it, once a page can play a song.
4. Full player with backdrop, mini player, lyrics effects, motion.

**Awaiting live check:**

- Windows: drawing through wgpu, and the window without a system title bar: dragging it,
  double-clicking the band, Snap Layouts on Maximize, and the three buttons.
- Linux: the same frame on a desktop that leaves decorations to the application (GNOME) and on one
  that does not, and resizing from the edges.
- `TextField` with a Japanese input method, on all three systems.

**Asks of Codex** (what a screen needs and must not work out for itself):

- `catalog::Card` and `Track`: the category's `color`, and whether a song is a video. The Mac's
  music videos are 280 wide and its categories have coloured stripes; ours cannot tell.
- `ShellState`: whether a page is loading, a retry that repeats the page that failed, and the
  title, position, duration and advertisement of what is playing.
- Providers for `play_from_shelf`, `play_from_page` and `open_entity`, in that order.
- The window layout rule, with the side panel, and the full player's mesh, in
  `goosic-shell-support`.
- A stored Liquid Glass tint, from 0 to 1, with 0.5 as the default.

## Codex (JARVIS): web host, ShellState, shared rules, invariants. Team: terra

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
