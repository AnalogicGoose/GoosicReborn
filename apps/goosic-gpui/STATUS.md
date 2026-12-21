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

**Doing (2026-12-20):** Search and Up Next, on `feature/gpui-search-queue`, which stands on #429
(playing from any page), #428 and Codex's #418, #420 to #427. Codex is out of usage until 2026-12-21, so the owner asked this
lead to carry the shell's state and the host as well; the handover is below.

**Works on the Mac, against the real page:** albums, playlists, artists and categories open; a song
plays on through its list, a shelf's song starts a station; Next, Previous, shuffle, repeat, seeking
and the stored volume. The next song starts by itself when one ends. Search has its categories and recent
searches, and Up Next plays, moves, removes, clears and undoes.

**Next up:**

1. Sign-in and the library, once #422 to #427 are merged. Until then the player opens the guest
   profile only, and `report_playback` refuses its samples if the service has an active account.
2. Menus on songs and cards; Settings, with the Liquid Glass slider and its stored value.
3. The artwork of the playing song behind the page, stall recovery, lyrics, the full and mini
   players, motion.

**Handover to Codex (2026-12-20):**

- `state/playing.rs` is the only way to the queue. It keeps the song behind each entry, asks for
  radio itself, and leaves an `Order` for the shell to carry out; the queue operations no longer
  return `Outcome`.
- `state/place.rs` gives an album, a playlist, an artist or a category a route of its own, so
  `browse`, the history and Try again treat them as they treat Home.
- C1 gained `title` on `playback.load` and the event `movedOn`, because the official page can leave
  the granted song for its own next one and the queue then never advanced. Both are additions, and
  need your review and Gemini's.
- What this shell alone remembers is in `preferences.rs`, in `gpui-shell.json` beside the service's
  settings. So far that is the recent searches; Gemini's settings can join them.
- A personal radio answers `RadioFailed`, so the engine falls back to the catalog's. It needs the
  host's `personal.read`.

**Awaiting live check:**

- Windows: drawing through wgpu, and the window without a system title bar: dragging it,
  double-clicking the band, Snap Layouts on Maximize, and the three buttons.
- Linux: the same frame on a desktop that leaves decorations to the application (GNOME) and on one
  that does not, and resizing from the edges.
- `TextField` with a Japanese input method, on all three systems.

**Asks of Codex** (what a screen needs and must not work out for itself):

- The full player's mesh, in `goosic-shell-support`.
- A stored Liquid Glass tint, from 0 to 1, with 0.5 as the default.

## Codex (JARVIS): web host, ShellState, shared rules, invariants. Team: terra
**State progress:** C2 #413–415 merged. Account and settings reads on
`feature/gpui-state-snapshots`. Next, confirmed preference writes and login coordination
with #424–426. The GPUI client still needs Claude’s C1 binding.

**Doing:** C1 #410, dispatch #411, observer #417, C2 #413 and navigation #414–415
merged. Volume bootstrap on `feature/gpui-host-volume`. 14 of 93 mapped operations connected.

**Next up:**

1. Layout #419, host #420–423, staging #424–425. Login on `feature/gpui-host-login`.
2. Connect account operations to the shell service. Remove the guest compatibility
   command once Claude migrates the shell client to C1.
3. Sign-in, private catalog, likes, library and playlist editing.
4. Lyrics, saved queue, sleep timer, stall recovery, page swaps and player mesh.

**Awaiting live check:** guest playback, sign-in, cancellation, profile isolation and first-sound volume on Windows and Linux.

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
