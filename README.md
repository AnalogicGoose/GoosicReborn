<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/hero-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/readme/hero-light.svg" />
    <img src="assets/readme/hero-light.svg" alt="GoosicReborn. Your YouTube Music, at home on your desktop." width="100%" />
  </picture>
</p>

<p align="center">
  An open-source YouTube Music player for macOS, Windows and Linux. One Rust service manages playback across all three platforms.
</p>

<p align="center">
  <a href="https://github.com/AnalogicGoose/GoosicReborn/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/AnalogicGoose/GoosicReborn/ci.yml?branch=main&amp;label=CI&amp;style=flat&amp;labelColor=1D1D1F" alt="CI Status" /></a>
  <a href="https://github.com/AnalogicGoose/GoosicReborn/releases/latest"><img src="https://img.shields.io/github/v/release/AnalogicGoose/GoosicReborn?label=stable&amp;style=flat&amp;labelColor=1D1D1F&amp;color=0071E3" alt="Latest Stable Release" /></a>
  <a href="https://github.com/AnalogicGoose/GoosicReborn/releases"><img src="https://img.shields.io/github/v/release/AnalogicGoose/GoosicReborn?include_prereleases&amp;label=experimental&amp;style=flat&amp;labelColor=1D1D1F&amp;color=0071E3" alt="Latest Experimental Release" /></a>
  <img src="https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux%20(exp)-0071E3?style=flat&labelColor=1D1D1F" alt="Platforms: macOS, Windows, Linux experimental" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-0071E3?style=flat&labelColor=1D1D1F" alt="License: GPL-3.0" /></a>
</p>

<p align="center">
  <a href="#preview">Preview</a> &middot;
  <a href="#downloads">Downloads</a> &middot;
  <a href="#features">Features</a> &middot;
  <a href="#architecture">Architecture</a> &middot;
  <a href="#building-and-testing">Building and Testing</a> &middot;
  <a href="#licensing">Licensing</a>
</p>

<br />

## Preview

<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="assets/readme/desktop-film-poster.webp" />
    <img src="assets/readme/desktop-film.webp" alt="Music, closer: an editorial Goosic commercial featuring authentic macOS artist and player controls, floating playback controls, Mac and Windows stable and Linux experimental availability, and the Goosic app icon." width="100%" />
  </picture>
  <br />
  <sub>Promotional edit of real macOS archive stills &#x2014; personal data and media thumbnails omitted; not live app footage. <a href="assets/readme/desktop-film-poster.webp">View a still</a> &middot; <a href="assets/readme/desktop-film.md">About the film</a></sub>
</p>

<table>
  <tr>
    <td width="50%" align="center">
      <img src="assets/screenshots/macos-artist.jpg" alt="Goosic on macOS showing an artist page and floating playback controls" /><br />
      <sub><strong>Artist pages &amp; floating controls</strong> &#x2014; full-bleed artist hero, top songs, and compact player pill on macOS.</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/screenshots/macos-player.jpg" alt="Goosic on macOS showing the full player with cover-art backdrop and synchronized lyrics" /><br />
      <sub><strong>Full player &amp; kinetic lyrics</strong> &#x2014; blurred cover-art backdrop, clear glass controls, and synced LRCLIB lyrics.</sub>
    </td>
  </tr>
</table>

<br />

> **Why GoosicReborn?** Desktop music shouldn't live inside a sluggish browser tab that breaks your media keys and lets upstream autoplay hijack your queue. GoosicReborn pairs native OS toolkits with one Rust playback authority (`goosic-core`) &#x2014; online-only playback via the official YouTube Music player, anonymous catalog browsing without an account, zero telemetry, and credentials that never leave your OS WebKit or WebView2 store.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/readme/divider-light.svg" />
    <img alt="" src="assets/readme/divider-light.svg" width="100%" />
  </picture>
</p>

## Downloads

**[Download the latest release](https://github.com/AnalogicGoose/GoosicReborn/releases/latest)** &middot; **[Browse all releases](https://github.com/AnalogicGoose/GoosicReborn/releases)**

- **Latest stable:** **0.4.9** (macOS and Windows) &#x2014; the Christmas Update: a greeting once a year, on top of the mini player, the recovery for songs that stall and the steadier lyrics of 0.4.8.
- **Latest experimental:** **0.5.0 beta 4** (macOS, Windows, and Linux) &#x2014; one new app on all three, with pages in the colors of their covers, a new Changelog, music that keeps playing with the window closed on Windows and Linux, a way from any song to its album or artist, and a Christmas greeting.

| Platform | Status | What to download |
| :--- | :--- | :--- |
| **macOS** (Apple silicon &amp; Intel &middot; macOS 14+) | Stable | Universal macOS ZIP |
| **Windows** (x64 &middot; Windows 10 1809+) | Stable | Setup executable or portable ZIP |
| **Linux** (x86_64 &middot; glibc 2.35+) | Experimental only | AppImage in [0.5.0 beta 4](https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.5.0-beta.4) (not in stable releases yet) |

To run the experimental Linux AppImage:

```sh
chmod +x Goosic-0.5.0-beta.4-linux-x86_64.AppImage
./Goosic-0.5.0-beta.4-linux-x86_64.AppImage
```

<details>
<summary><strong>First-launch notes, checksums &amp; update channels</strong></summary>
<br />

- **Windows:** Run the setup executable, or extract the portable ZIP before launching. The installer is unsigned, so Windows SmartScreen may show an unknown-publisher warning.
- **macOS:** Extract the ZIP and move Goosic to Applications. The app is ad hoc signed; macOS may block its first launch.
- **Linux:** The AppImage is unsigned; verify its checksum in `SHA256SUMS-linux.txt` on the release page. Coming from the Flatpak, open the AppImage once and it copies your accounts, sign-ins and settings. The Flatpak stays until you uninstall it.
- **Verification:** Check the release notes for first-launch instructions and SHA-256 checksums, and verify the publisher and download source before overriding a system warning.
- **In-app updates:** Installed Windows copies update through Goosic (the portable ZIP reports updates but does not install them). On macOS, use **Goosic &rarr; Check for Updates** (Sparkle). On Linux, an AppImage kept in a folder you can write to updates itself; an older Flatpak opens the AppImage download instead. If a copy is damaged or stops finding updates, Settings can fetch the newest release again.
- **Update channels:** All three apps offer **Stable** and **Experimental** channels; experimental releases may be less reliable. A Linux alpha copy left on Stable is not offered betas &#x2014; choose Experimental in Settings to move onto them.

</details>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/readme/divider-light.svg" />
    <img alt="" src="assets/readme/divider-light.svg" width="100%" />
  </picture>
</p>

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Desktop controls</h3>
      <p>Since 0.5.0 beta 1, one GPUI interface brings the same player, search and queue controls to all three desktops. Stable 0.4.9 still uses SwiftUI and AppKit on macOS and WinUI 3 on Windows.</p>
    </td>
    <td width="50%" valign="top">
      <h3>Live Catalog &amp; Instant Search</h3>
      <p>Browse Home shelves, Explore, Charts, Moods &amp; genres, New releases, artist hero pages, and paginated search backed directly by YouTube Music &#x2014; works anonymously without signing in.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Synchronized Kinetic Lyrics</h3>
      <p>LRCLIB-powered lyrics with line- and word-timing support, end-timestamp tracking, kinetic scrolling, and a blurred cover-art backdrop that respects Reduce Motion.</p>
    </td>
    <td width="50%" valign="top">
      <h3>Strict Queue &amp; Smart Radio</h3>
      <p>One shared Rust <code>QueueEngine</code> across shells: albums and playlists play in order, search and shelf picks seed a radio, Clear is undoable, and your queue survives relaunches.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>System Media &amp; Discord Status</h3>
      <p>macOS Now Playing and media keys. On Windows and Linux, the 0.5.0 betas offer only the web player's own media controls. Includes stay-paused-on-wake protection and opt-in Discord Rich Presence with automatic reconnect.</p>
    </td>
    <td width="50%" valign="top">
      <h3>Isolated Accounts &amp; Zero Telemetry</h3>
      <p>Signed-in sessions live inside platform WebKit / WebView2 profiles. Cookies and tokens never touch the service protocol or stdout. Online-only playback; ads are reported, never bypassed.</p>
    </td>
  </tr>
</table>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/readme/divider-light.svg" />
    <img alt="" src="assets/readme/divider-light.svg" width="100%" />
  </picture>
</p>

## Architecture

The [GPUI desktop app](apps/goosic-gpui) shares one Rust interface across macOS,
Windows and Linux, and ships since 0.5.0 beta 1. Stable 0.4.9 still uses the
platform-specific interfaces.

The shell starts two private child processes. It asks `goosic-service` for
permission to start a track, sends the resulting playback generation to
`goosic-web-host`, then reports player events back to the service. Each child
exchanges newline-delimited JSON with the shell over standard input and output.
The children never communicate directly.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/architecture-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/readme/architecture-light.svg" />
    <img alt="The GPUI shell communicates separately with goosic-service for playback decisions and goosic-web-host for the official player." src="assets/readme/architecture-light.svg" width="100%" />
  </picture>
</p>

| Crate | Role |
| :--- | :--- |
| [`goosic-gpui`](apps/goosic-gpui/goosic-gpui) | Coordinates windows, user input, playback requests and player events. |
| [`goosic-gpui-kit`](apps/goosic-gpui/goosic-gpui-kit) | Shared controls and glass materials. Windows and Linux use SparkGlass through wgpu. macOS 26 and later use system glass. |
| [`goosic-web-host`](apps/goosic-gpui/goosic-web-host) | Hosts the official YouTube Music player, sign-in and personal library in the platform web view. See the [web host protocol](docs/WEB_HOST_PROTOCOL.md). |
| `goosic-core` | Single playback authority: one active owner at a time, lease generations, strictly increasing sample sequences. No UI, WebView, network, cookie, or audio dependencies. |
| `goosic-service` | Private, single-client NDJSON stdio child process. One request in, one response out; diagnostics stay on stderr. |
| `goosic-protocol` | Versioned wire contract (protocol `0.5.0`) shared by the service and every shell. |
| `goosic-catalog` | Anonymous, read-only YouTube Music client and parser. Zero cookies, zero `Authorization` headers. |
| `goosic-lyrics` | LRCLIB lyric lookups and LRC timestamp parsing. |
| `goosic-settings` | Durable local preferences and safe, read-only legacy SQLite preference import (never carries credentials over). |
| `goosic-accounts` | Account profile metadata only &#x2014; no cookies or credentials. |
| `goosic-shell-support` | Platform-neutral shell rules: `QueueEngine`, lyrics motion, login/bridge validation, NDJSON client, media projection, and update rules. |
| `goosic-shell-support-ffi` | C ABI wrapper exposing `goosic-shell-support` as a static library (macOS) and DLL (Windows). |

<details>
<summary><strong>Core invariants &amp; technical documentation</strong></summary>
<br />

- **Online only, no downloads:** Goosic plays exclusively through the official YouTube Music web player embedded in each platform's web view. There is no downloader, no offline library, no `yt-dlp`, and no local-file playback owner.
- **Anonymous catalog reads:** `goosic-catalog` answers *what exists*, never *who may play*. Authenticated library reads stay inside the OS web profile.
- **Ads are reported, never bypassed:** Advertisement markers are informational metadata passed through the authority without tearing down playback.
- **A clamped page says so:** Oversized catalog pages are paged or explicitly marked partial rather than presented as complete.
- **Deep dives:** [Architecture](docs/ARCHITECTURE.md) &middot; [UI Design Contract](docs/UI_DESIGN.md) &middot; [GPUI Shell Plan](docs/GPUI_SHELL_PLAN.md) &middot; [Web Host Protocol](docs/WEB_HOST_PROTOCOL.md) &middot; [Shell Contract](docs/SHELL_CONTRACT.md) &middot; [Linux Shell Notes](docs/LINUX_SHELL.md) &middot; [Legacy Compatibility](docs/LEGACY_COMPATIBILITY.md) &middot; [Branching Model](docs/BRANCHING.md)

</details>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/readme/divider-light.svg" />
    <img alt="" src="assets/readme/divider-light.svg" width="100%" />
  </picture>
</p>

## Building and Testing

Want to contribute? Read [CONTRIBUTING.md](CONTRIBUTING.md) for reporting bugs, sending your first PR, and how work branches flow through `development` and `main`.

### The GPUI app

This is the app for all three systems, and where new work goes. Use current stable Rust. The [GPUI workspace](apps/goosic-gpui/Cargo.toml) builds
the interface and web host separately from the root workspace. From the repository
root, build both helpers before launching the app. A development build looks for the
service's release build, unless `GOOSIC_SERVICE_PATH` names another.

```sh
cargo build --locked --release -p goosic-service
cargo build --locked --manifest-path apps/goosic-gpui/Cargo.toml --workspace
cargo run --locked --manifest-path apps/goosic-gpui/Cargo.toml -p goosic-gpui
cargo test --locked --manifest-path apps/goosic-gpui/Cargo.toml --workspace
```

See the [migration plan](docs/GPUI_SHELL_PLAN.md) and [macOS platform notes](apps/goosic-gpui/MAC_PARITY.md).

### The earlier native apps

SwiftUI on macOS and WinUI on Windows are what stable 0.4.x releases ship, and receive fixes only.
The GTK app on Linux is superseded. Its commands below require the [Linux branch](https://github.com/AnalogicGoose/GoosicReborn/tree/platform/linux), which contains `apps/goosic-linux`.

| Environment | Requirements |
| :--- | :--- |
| **Rust workspace** | Rust `1.88+` with `rust-src`, `rustfmt`, and `clippy` (`1.92+` for `apps/goosic-linux`) |
| **macOS** | Xcode with Swift 6 (macOS 14+ target) |
| **Windows** | .NET 9 &amp; Windows App SDK (see [Windows build notes](apps/goosic-windows/HANDOFF.md)) |
| **Linux (GTK)** | GTK 4.20+ and WebKitGTK 6 (or GNOME Flatpak SDK; see [Linux shell notes](docs/LINUX_SHELL.md)) |

```sh
make test           # Run Rust tests everywhere + native Swift tests on macOS
make run-swift      # Build service, FFI archive, and launch the macOS shell
make run-linux      # Build service and launch the experimental GTK 4 shell
make package-macos  # Package Goosic.app for macOS
```

<details>
<summary><strong>More Makefile targets</strong></summary>
<br />

```sh
make test-rust         # Run Rust tests across the workspace
make test-swift        # Run native Swift tests only
make test-performance  # Time the Rust hot paths in release mode (CI runs this too)
make coverage          # Rust line coverage (requires cargo-llvm-cov)
make build-swift       # Build the native macOS shell
make build-linux       # Build service and native GTK 4 shell on Linux
make test-linux        # Run Linux shell tests
make test-ui-macos     # Run macOS UI tests via XcodeGen + xcodebuild
```

</details>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/divider-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/readme/divider-light.svg" />
    <img alt="" src="assets/readme/divider-light.svg" width="100%" />
  </picture>
</p>

## Licensing

GoosicReborn is licensed under the **GNU General Public License v3.0 (`GPL-3.0-or-later`)** ([LICENSE](LICENSE), also bundled as [LICENSE-GPL-3.0](LICENSE-GPL-3.0)). Components ported from the legacy Goosic codebase retain their GPL-3.0 headers and original authors' copyright. See [docs/LEGACY_COMPATIBILITY.md](docs/LEGACY_COMPATIBILITY.md) for the exact migration boundary and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for third-party notices, including SparkGlass and GPUI (Apache-2.0).
