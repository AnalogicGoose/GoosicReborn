# Native-shell migration plan

> **This plan is finished and has been succeeded.** It took Goosic from one SwiftCrossUI app to three
> native shells, and everything it says about the service, the protocol and the invariants still
> holds. The three shells do not: on 2026-12-20 and 2026-12-21 the owner chose one GPUI shell for
> Windows, Linux and the Mac, which ships since 0.5.0 beta 1. Read
> [GPUI_SHELL_PLAN.md](GPUI_SHELL_PLAN.md) for the shell being built now,
> [BRANCHING.md](BRANCHING.md) for the branch model and [RELEASING.md](RELEASING.md) for packaging and
> versions. This document is kept for the reasons behind the shared crates and the shells that stable
> releases still ship.

## Decision

GoosicReborn has removed SwiftCrossUI in favor of three native shells and retains one Rust backend. The macOS shell uses SwiftUI and AppKit, the Linux shell GTK 4 written in Rust, and the Windows shell WinUI 3 and WebView2. They are three renderers for one product, not three product forks. Every shell starts one private `goosic-service` child and speaks the existing versioned NDJSON protocol over inherited stdin and stdout.

This is not a rewrite of `goosic-core`, `goosic-service`, or the catalog, settings, lyrics, and accounts crates. Rust remains the playback authority: a shell may request a transition but Rust decides whether it is valid. The current lease, generation, monotonic sample, advertisement, anonymous-catalog, and credential-boundary invariants remain unchanged.

Removing SwiftCrossUI does not remove native platform work. Each shell owns its window, controls, accessibility, secure account profile, WebView, local audio, media keys, packaging, and signing. Cookies and raw account responses remain in platform profile storage and never traverse the service protocol.

## Target structure

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../assets/readme/diagrams/native-shell-structure-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="../assets/readme/diagrams/native-shell-structure-light.svg" />
    <img alt="Shared Rust backend: goosic-protocol, goosic-service and goosic-core, with macOS, Linux and Windows applications connected through a private, versioned NDJSON client" src="../assets/readme/diagrams/native-shell-structure-light.svg" width="100%" />
  </picture>
</p>

<details>
<summary>Text version</summary>

```text
                         shared Rust backend
goosic-protocol ── goosic-service ── goosic-core
                         │
     ┌───────────────────┼────────────────────┐
     │                   │                    │
macOS application   Linux application    Windows application
SwiftUI + AppKit     GTK 4 (gtk4-rs)      WinUI 3
WebKit + AVFoundation WebKitGTK + GStreamer WebView2 + native
     └──── private, versioned NDJSON client ──┘
```

</details>

The shared presentation contract is [UI_DESIGN.md](UI_DESIGN.md): composition, hierarchy,
control meaning, responsive behavior and accessibility stay consistent while each operating
system renders native widgets and materials. Its implementation-gap audit distinguishes the
required design from current shell differences.

The shared frontend contract is the protocol and conformance fixtures, not a view toolkit. `goosic-protocol` remains the Rust source of truth. Request, response, malformed-frame, timeout, owner-conflict, stale-generation, and non-monotonic-sample fixtures make a replacement shell implementable without treating Swift source as the specification.

## Restructuring rule

The Swift `Core` directory contains both product rules and presentation. Genuinely shared rules move to the frontend-neutral Rust crate `goosic-shell-support`: NDJSON framing, request correlation and deadlines, cache-key rules, navigation decisions, artwork URL validation, and playback-event validation. It communicates with `goosic-service`; it does not link a shell directly to `goosic-core` and takes no UI, WebView, cookie, audio, or secure-storage dependency. The wire DTOs are not duplicated there: `goosic-protocol` already is them.

Do not force UI state into Rust merely to remove Swift. Screens, focus, layout, animation, accessibility, and window state are native-shell code. `WKWebView`, `WebKitWebView`, and WebView2 retain their engine-specific origin isolation and secure-profile responsibility. Native audio hosts must claim the existing Rust lease before producing sound. `PersonalCatalog.js` stays inside the authenticated platform WebView with its GPL notice intact, and legacy import stays read-only and credential-free.

## Migration sequence

1. Freeze the contract. Classify each Swift-core behavior as a pure rule, transport, presentation state, or platform integration. Add Rust tests and black-box protocol fixtures before moving a view. Add a compatibility manifest declaring each released shell's protocol range and bundled-service version.

   *Done.* The classification is [SHELL_CONTRACT.md](SHELL_CONTRACT.md). `goosic-protocol` carries encoding, rejection, tolerance and exchange fixtures — the exchanges are whole conversations with the service, because owner conflict, stale generation and non-monotonic samples only exist as the second half of one. The manifest is [COMPATIBILITY.md](COMPATIBILITY.md); it declares a single exact version rather than a range, because exact equality is what both sides implement. A timeout is not a fixture, since it is the absence of a response; it is a client rule in `goosic-shell-support`.

2. Extract portable support. Create `goosic-shell-support` for the pure shared helpers. Keep presentation state local. Expose a narrow FFI contract to the Swift shell only when a real use proves it valuable; do not create a new cross-language UI framework.

   *Done.* The crate holds the transport — requests routed by id, because the service answers out of order — and every platform-neutral rule from the Swift `Core` directory, each held by the cases its Swift original is held to. The Swift shell links `goosic-shell-support-ffi` statically, starting with the listening queue, which drifted between the shells until it was moved into `QueueEngine`, and then the playback rules asked on every sample: the volume taper, time text, seek settling, when a track has finished, and whether a swapped-in video is the same song; rules it does not yet take from Rust keep a Swift copy held to the same cases, and each is moved as it is next touched. [SHELL_CONTRACT.md](SHELL_CONTRACT.md) lists what moved and the places the port deliberately differs.

3. Complete the macOS SwiftUI shell. Replace remaining SwiftCrossUI-backed components and model observation while retaining the WebKit, AVFoundation, account, and media-control guarantees. Bundle the matching service inside the macOS application.

   *Done, and shipped on the stable channel.* `apps/goosic-swift` contains only the native macOS shell, with Combine observation and native SwiftUI representables.

4. Build `apps/goosic-linux` beside the Swift shell. Start with catalog, search, queue, settings, and protocol transport. Then add WebKitGTK playback and account hosts, local audio, and media controls. The Swift Linux shell is only a temporary conformance reference and is deleted after GTK parity and packaging.

   *Built, then superseded.* The GTK app and its Flatpak shipped in the Linux alphas and the 0.4.8 betas, and never reached the stable channel. [LINUX_SHELL.md](LINUX_SHELL.md) records it. The Swift Linux reference has been deleted.

5. Build `apps/goosic-windows` around WinUI 3, WebView2, Windows media controls, and local audio. Do not claim Windows support until it passes the same fixtures and platform-host security checks.

   *Done, and shipped on the stable channel.* `apps/goosic-windows` is a WinUI 3 application in C#: the icon rail, the transport in the caption bar, the named sidebar drawn over the content, and the catalog shelves render against the live service. Its transport to `goosic-service` is C#, because what a replacement shell implements is the protocol and its fixtures rather than any particular language's client.

   The rules are not restated in C#. `goosic-shell-support-ffi` exposes them over a C ABI the shell reaches through P/Invoke, which is step two's "only when a real use proves it valuable" arriving: the injected page scripts and the bridge validators are security-sensitive generated JavaScript and the checks that decide whether to believe the page, and a third copy of those is exactly the failure [SHELL_CONTRACT.md](SHELL_CONTRACT.md) describes. What crosses the boundary is every decision without a machine in it -- the scripts, the validators, the listening queue, the stateless rules beside it, the per-sample playback rules, advertisement recovery, the system media controls' projection, artwork hosts and cache keys, the playing cover's shape, an artist hero's height and tint, and catalog failure copy -- and never screens, focus or layout. What stays in each shell is what needs a machine: drawing, the WebView that plays, fetches that must run where the account's cookies live, and the operating system's own APIs.

   The native Windows x64 app is released with official WebView2 playback, search, accounts and media controls. Local audio was dropped from the plan when protocol 0.5.0 made Goosic online only.

6. Remove the portable toolkit while keeping the native macOS Swift package.

   *Done.* SwiftCrossUI package dependencies, portable views, Linux Swift hosts, Windows stubs, C shims, backend-selection variables and the Swift Linux CI job have been removed. macOS builds through SwiftPM or its native Xcode projects. Toolkit removal does not establish live playback or performance acceptance on every platform; those gates remain explicit.

## Delivery, deployment, and CI

This section is what was planned. What was built is simpler: every platform ships together under one tag and one version, and [RELEASING.md](RELEASING.md) describes it.

Keep one product release line and protocol policy, but publish independent platform artifact revisions. For example, product `1.4.0` may contain macOS `1.4.0+3`, Linux `1.4.0+5`, and Windows `1.4.0+2`. A Linux-only shell fix publishes only a Linux package; the other platforms keep their current packages. Each package embeds its own compatible private service binary.

A service or protocol change is coordinated: CI tests every supported shell against it, the compatibility manifest changes, and affected packages release together unless the protocol remains backward compatible. A shell fails clearly on an unsupported service version rather than guessing.

The repository has CI and native packaging paths, including Windows release artifacts and Linux Flatpak. macOS signing and notarization still need a release gate: signed and notarized `.app`/DMG on macOS, a Flatpak on the GNOME runtime for Linux, and signed MSIX or installer on Windows. Release jobs consume one tagged revision and publish checksums, artifact revisions, bundled-service versions, and protocol ranges in a signed release manifest.

CI becomes path-aware. Rust, protocol, fixture, release-manifest, and shared packaging changes run all supported shell suites. A change inside one native shell runs its platform suite. The Linux shell's suite builds inside the Flatpak builder on the GNOME runtime, because the hosted runners ship a GTK older than the one it requires. Windows stops being `continue-on-error` when it has a released shell. The content-tree passport may remain, but its seal must cover the exact selected job set.

## Branches and document transition

The `platform/macos` and `platform/windows` branches this section relied on are retired; [BRANCHING.md](BRANCHING.md) has the current model. As planned, the five-branch model applied. Rust, protocol, fixture, release-manifest, and plan work is cross-platform work from `development`; native shell work comes from `platform/<os>`. A platform branch never introduces a shared protocol change first.

Current documents remain the source of truth for what ships today. Each phase updates the relevant claim: architecture removes SwiftCrossUI constraints, content parity changes when a host genuinely lands, legacy compatibility preserves its GPL and credential guarantees, branching changes when CI and release workflows exist, and the README changes commands and supported-platform statements. This keeps the destination architecture from being represented as shipped work.

Completion requires all three native shells to pass identical protocol fixtures, preserve every security and playback invariant, package a private compatible service, fail safely on service loss or incompatibility, and prove that no platform host can sound without Rust's active lease.
