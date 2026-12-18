<p align="center">
  <img src="assets/logo.png" alt="GoosicReborn Logo" width="128" height="128" />
</p>

<h1 align="center">GoosicReborn</h1>

<p align="center">
  <strong>Your YouTube Music, at home on your desktop.</strong><br />
  A native, open-source music player for Windows and macOS, with a Linux alpha.
</p>

<p align="center">
  <a href="https://github.com/AnalogicGoose/GoosicReborn/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/AnalogicGoose/GoosicReborn/ci.yml?branch=main&style=flat-square&label=CI" alt="CI Status" /></a>
  <a href="https://github.com/AnalogicGoose/GoosicReborn/releases/latest"><img src="https://img.shields.io/github/v/release/AnalogicGoose/GoosicReborn?style=flat-square&color=blue" alt="Latest Release" /></a>
  <img src="https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey?style=flat-square" alt="Supported Platforms" />
  <a href="LICENSE-GPL-3.0"><img src="https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square" alt="License" /></a>
</p>

---

Listen to YouTube Music with a player designed for your desktop. Browse and search the catalog,
follow synchronized lyrics, manage your queue, and use your system's media controls. Sign in to
access personal content, or browse the catalog without an account.

---

## A look at Goosic on macOS

![Goosic on macOS showing an artist page and playback controls](assets/screenshots/macos-artist.jpg)

![Goosic on macOS showing the full player and synchronized lyrics](assets/screenshots/macos-player.jpg)

---

## Downloads

**[Download the latest release](https://github.com/AnalogicGoose/GoosicReborn/releases/latest)**

The latest stable release is **0.4.7**.
The experimental build **0.4.8 beta 2** is the first to ship on Mac, Windows and Linux at once. It
makes playback lighter on the processor, keeps your queue between launches on Mac and Windows, and
brings the Linux app's screens in line with the Mac's. Find experimental builds on the
[releases page](https://github.com/AnalogicGoose/GoosicReborn/releases).

| Platform | Availability | What to download |
| :--- | :--- | :--- |
| **Windows** (x64) | Stable | The Windows setup executable, or the portable ZIP. |
| **macOS** (Apple silicon and Intel) | Stable; macOS 14 or later | The universal macOS ZIP. |
| **Linux** (x86_64) | Experimental only | The x86_64 Flatpak bundle in the [0.4.8 beta 2 release](https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.8-beta.2); stable releases do not include Linux yet. See the [Linux shell notes](docs/LINUX_SHELL.md) for development status. |

On Windows, run the setup executable, or extract the portable ZIP before launching. The installer
is unsigned, so Windows SmartScreen may show an unknown-publisher warning. On macOS, extract the
ZIP and move Goosic to Applications. The app is ad hoc signed; macOS may block its first launch.
On Linux, install the Flatpak bundle with `flatpak install --user`; it is unsigned and not on
Flathub, and the release lists its checksum in `SHA256SUMS-linux.txt`.
Check the release notes for first-launch instructions and SHA-256 checksums. Verify the publisher
and download source before overriding a system warning.

Installed Windows copies can update through Goosic. On macOS, use **Goosic → Check for Updates**.
The portable Windows ZIP reports updates but does not install them. On Linux, Goosic finds new
releases and opens the Flatpak download for you to install. If a copy is damaged or stops finding
updates, Settings can fetch the newest release again. All three apps offer stable and
experimental update channels; experimental releases may be less reliable. A Linux alpha copy
left on Stable is not offered betas; choose Experimental in Settings to move onto them.

---

## Features

- **Native desktop design:** SwiftUI and AppKit on macOS, and WinUI on Windows.
- **Live Catalog & Search:** Home shelves, Explore, Charts, Moods & genres, New releases, and instant search results backed directly by YouTube Music.
- **Synchronized Lyrics & Motion:** Live lyrics powered by LRCLIB with line-by-line timing, end timestamp tracking, and fluid kinetic scrolling.
- **Personal Content & Accounts:** Authenticated sessions run inside platform-isolated WebKit stores. Cookies and credentials never touch the service protocol or network stdout.
- **System Media Integration:** Native macOS Now Playing and media keys, Windows System Media Transport Controls (SMTC), and Linux MPRIS support.
- **Smart Queue & Radio:** Replaces automated web autoplay with a strict local queue that respects what you chose to play, falling back smoothly to infinite auto-radio when your queue ends.
- **Persistent Preferences:** Volume curves (with natural audio tapers), shuffle, repeat, muted states, and window placements survive relaunches.

---

## Shell Architecture

```
                  ┌───────────────────────────────────────────────┐
                  │                 goosic-core                   │
                  │ (Single Playback Authority, Lease Generation) │
                  └───────────────────────▲───────────────────────┘
                                          │
                                   goosic-service
                           (Private NDJSON stdio channel)
                                          │
       ┌──────────────────────────────────┼──────────────────────────────────┐
       │                                  │                                  │
apps/goosic-swift                 apps/goosic-windows                 apps/goosic-linux
 (macOS: SwiftUI)                   (Windows: WinUI 3)                 (Linux: GTK 4)
```

- `goosic-core` — The playback authority: one owner, lease generations, increasing sample sequences.
- `goosic-catalog` — Anonymous, read-only YouTube Music client and parser. Answers what exists, never who may play.
- `goosic-lyrics` — LRCLIB lyric lookups and LRC timestamp parsing.
- `goosic-settings` & `goosic-accounts` — Durable local configuration and profile metadata.
- `goosic-service` — Private, single-client stdio service. Requests in, responses out, zero telemetry.
- `goosic-shell-support` — Platform-neutral translation rules, lyrics motion curves, and NDJSON client.

For full architectural invariants, contracts, and boundaries, see [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/UI_DESIGN.md](docs/UI_DESIGN.md), and [docs/SHELL_CONTRACT.md](docs/SHELL_CONTRACT.md).

---

## Building and Testing

Want to help? See [CONTRIBUTING.md](CONTRIBUTING.md) for reporting issues, making a first
contribution, and the project’s development workflow.

### Prerequisites

- **Rust:** 1.88+ with `rust-src`, `rustfmt`, and `clippy`.
- **macOS:** Xcode with Swift 6 (macOS 14+ target).
- **Windows:** .NET 8 / Windows App SDK (see [Windows Build Instructions](apps/goosic-windows/HANDOFF.md)).
- **Linux:** GTK 4.20+, WebKitGTK 6, and GStreamer (or GNOME Flatpak SDK).

### Commands

```sh
make test           # Run Rust tests and native Swift tests on macOS
make test-rust      # Run Rust tests across crates
make test-swift     # Run Swift tests only
make test-performance  # Time the Rust hot paths, optimised (CI runs this too)
make coverage       # Rust line coverage (needs cargo-llvm-cov)
make build-swift    # Build native macOS shell
make run-swift      # Build service and launch macOS shell
make build-linux    # Build service and native GTK 4 shell on Linux
make run-linux      # Launch GTK 4 shell against local service
make package-macos  # Package Goosic.app for macOS
```

---

## Release Notes & History

See [GitHub Releases](https://github.com/AnalogicGoose/GoosicReborn/releases) for current
downloads, release notes, and previous versions.

---

## Licensing

GoosicReborn is distributed under the GNU General Public License v3.0 ([LICENSE-GPL-3.0](LICENSE-GPL-3.0)). Core components and original GoosicReborn code are licensed under the MIT License ([LICENSE](LICENSE)), while components ported from the legacy Goosic codebase retain their original GPL-3.0 licensing.
