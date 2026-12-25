# GPUI shell status board

One section per lead (docs/GPUI_SHELL_PLAN.md, "How the three work together"). Each lead edits
only its own section, keeps it short and true, and names a blocker by the contract or pull request
it waits for. Dates are absolute.

The leads run continuously ("Working without stopping" in the plan). Each section's **Next up**
queue is that lead's work in order: a lead takes the first item nothing blocks, and a new session
resumes from it alone. **Awaiting live check** collects what only a real Windows machine or Linux
desktop can confirm, for the owner to run in batches.

**Now (2026-12-22):** the shell ships on macOS, Windows and Linux in 0.5.0 beta 1.
`feature/gpui-shell` is merged into `development` (#436). Fixes to 0.5.0 go into `release/0.5` once it is
cut, and features into `development`; AGENTS.md, section 10, has the rules. No gate has been claimed, because each needs checks on real machines that have
not been made. A section dated before today is that lead's last word, not the present state.

## Claude (FRIDAY): rendering, design, screens, orchestration. Team: Sonnet

**Doing (2026-12-22):** fixes to 0.5.0 beta 1. Accounts, the library, menus, Settings, lyrics, and
the full and mini players are merged and shipped in it. The owner asked this lead to carry the
shell's state and the host as well while Codex was out of usage; the handover is below.

**Works on the Mac, against the real page, as a guest:** every catalog page, Search, Up Next, song,
card and player menus, sorting and finding in a playlist, timed lyrics, the full and mini players,
the artwork behind the page, Settings, the saved queue and the keyboard shortcuts.

**Built, but not tried with a real account:** everything that needs one. That is sign-in to the
end, switching and signing out, Liked Music, the library's lists, history, likes, subscriptions and
playlist editing. The host's reads and changes have tests on recorded answers only.

**The Mac (2026-12-21):** the owner made this shell the Mac's next app. What is there and what has
been seen is in [`MAC_PARITY.md`](MAC_PARITY.md). C1 gained `playback.present` and `media` for the
system's media controls, which need Codex's and Gemini's reviews. On Windows and Linux the host
answers `unavailable`, and those controls are still to be written.

**Next up:**

1. What a first real sign-in shows, in the packaged Mac app too, where it should already be there.
2. Rows that are only drawn when seen, for lists of several hundred songs.
3. Editing a playlist's description, which the host cannot do yet.

**Handover to Codex (2026-12-21):**

- `state/accounts.rs`, `library.rs`, `lyrics.rs` and `preferences.rs` are the account operations,
  the library and its changes, lyrics, and the confirmed preference writes, which were in your
  queue. They follow C2, and need your review.
- The host answers `personal.read` and `personal.change` inside the account's own web view. No
  cookie or header crosses its pipe.
- `goosic-shell-support` gains `track_order`, which sorts and finds in a playlist. The Swift and C#
  shells keep their copies for now, held to the same cases.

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

**Awaiting live check:**

- Windows: drawing through wgpu, and the window without a system title bar: dragging it,
  double-clicking the band, Snap Layouts on Maximize, and the three buttons.
- Linux: the same frame on a desktop that leaves decorations to the application (GNOME) and on one
  that does not, and resizing from the edges.
- `TextField` with a Japanese input method, on all three systems.

**Asks of Codex** (what a screen needs and must not work out for itself):

- The full player's mesh, in `goosic-shell-support`.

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
