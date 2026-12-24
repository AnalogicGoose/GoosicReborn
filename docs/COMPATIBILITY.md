# Compatibility manifest

This document declares which protocol each shell speaks and which service it is paired with. More
than one shell ships at a time, on different channels, and a shell handed a service it was not
built against must fail saying so rather than guess. A reader must be able to find out which
combinations are supposed to work without reading every codebase.

It describes what is true today. Where today's answer is narrower than it could be, that is
recorded as a limit rather than smoothed over: a manifest that describes an intention is worse
than none, because it is believed.

## What ships today

| Shell | Status | Protocol | Service pairing |
| --- | --- | --- | --- |
| `apps/goosic-gpui` (macOS, Windows, Linux) | experimental channel, since 0.5.0 beta 1 | `0.5.0` exactly, through `goosic-protocol` | bundled beside the executable, with `goosic-web-host` |
| `apps/goosic-swift` (macOS) | stable channel, 0.4.x; fixes only | `0.5.0` exactly | bundled in `Contents/MacOS` |
| `apps/goosic-windows` (Windows x64) | stable channel, 0.4.x; fixes only | `0.5.0` exactly | service and rules DLL bundled beside the executable |
| `apps/goosic-linux` (GTK 4, on `platform/linux`) | superseded; last shipped as a Flatpak in the 0.4.8 betas | `0.5.0` exactly, through `goosic-shell-support` | bundled in the Flatpak at `/app/bin` |

The product version comes from the root Cargo workspace, and every package of a release carries the
same one. It is not the protocol version. The two can read alike, as 0.5.0 beta 1 and protocol
`0.5.0` do, and that is a coincidence: the 0.4.x releases speak protocol `0.5.0` too.

The GPUI shell has a second pipe, to `goosic-web-host`. That one carries no version, because the two
are built from one workspace and packaged together, and neither is ever paired with another build.
[WEB_HOST_PROTOCOL.md](WEB_HOST_PROTOCOL.md) defines it.

## What changed in 0.5.0

Protocol `0.5.0` removes downloads. Goosic now plays online only, so the wire loses everything that
served local files: the `downloads.list`, `downloads.importLegacy` and `downloads.prepare` commands,
the `downloads` and `localFile` response fields, and the `localDownloadedFile` owner.
`officialWebView` is the one owner a shell can claim. Nothing was added. Removing an owner is not
additive, since a `0.4.0` shell could still send it, so the version moved and every shell's constant
moved with it.

## What changed in 0.4.0

Protocol `0.4.0` adds Moods & genres. A mood or genre is a catalog item kind, `category`, with an
optional `color`, and it opens with the command `catalog.category`, whose `catalogId` is the item's
id. YouTube Music opens a category with a browse id *and* parameters; the service packs both into
that id so no shell has to take it apart or send a field the request payload does not have. A shell
that does not draw categories decodes them as it decodes any kind it does not know, and shows them
inert.

## The compatibility rule

**A shell and a service are compatible when their protocol versions are equal, string for
string.** There is no range, no minimum, and no negotiation. Both sides enforce it and they
enforce it in opposite directions, which is what makes the pairing safe rather than merely
declared.

The service rejects any request whose `protocolVersion` is not its own, answering
`unsupportedProtocolVersion` with the version it expected. It does this before dispatching,
so an incompatible client cannot reach the playback authority even once. The shell independently
rejects any *response* whose version is not its own, and treats that as a failure that
invalidates the connection rather than as one bad answer — `TransportError::ProtocolVersionMismatch`
in `goosic-shell-support`, which reports `invalidates_connection`. Neither side trusts the other
to have checked.

The check happens at the first exchange, not lazily. A shell sends `hello` as soon as it
connects, before it loads preferences or accounts, so a mismatched pair fails while the window
is still showing "Connecting" rather than halfway through a session.

## Why equality and not a range

The migration plan asked for a declared protocol *range* per shell, and this manifest declares a
single version instead. That is deliberate: the code implements equality, and a manifest that
declared `>=0.5.0, <0.6.0` would be describing a tolerance no line of code provides. A shell handed
a `0.6.0` service today refuses it, correctly, and would refuse it just as flatly if this document
promised otherwise.

There is also nothing to be tolerant of. A range earns its complexity when a shell can meet a
service from another release, and packaging rules that out: every package carries its own. Until
that changes a range would be untested tolerance, which is the kind that turns out not to work on
the day it is first needed.

If that day comes the change is small and it is named here so nobody has to rediscover it: the
comparison in `goosic-service`'s `handle_request`, the one in `goosic-shell-support`'s
`decode_response`, and this table. The [exchange fixtures](../crates/goosic-protocol/fixtures/exchanges.json)
already contain an `unsupported-protocol-version` conversation, so a change from equality to a
range has to update a recorded answer rather than pass silently.

## Where the version numbers actually live

`goosic-protocol` is the source of truth: `PROTOCOL_VERSION` in `crates/goosic-protocol/src/lib.rs`.
The service and `goosic-shell-support` both read that constant, so neither can drift from it, and
the GPUI and GTK shells get it through them.

The two shells that are not Rust carry copies: `goosicProtocolVersion` in
`apps/goosic-swift/Sources/GoosicSwift/Core/Protocol.swift`, and `ServiceProtocol.Version` in
`apps/goosic-windows/Goosic.Windows/Service/ServiceProtocol.cs`. A change to the protocol version
changes both in the same commit. A copy left behind does not corrupt anything, because the first
exchange is refused, but the app it is in cannot start playing. Both copies go when those shells do.

## How a shell finds its service

Every package carries the service it was built with, and a shell looks beside its own executable for
it. `GOOSIC_SERVICE_PATH` is a developer's override, and comes first. The GPUI, WinUI and GTK shells
never search `PATH`. The SwiftUI shell falls back to `PATH` only when it runs unbundled, with neither
the override nor a service beside it, which happens in a development checkout and not in the app.

The protocol check catches an incompatible *protocol*, not an incompatible *build*: two services
with the same protocol version and different behaviour are indistinguishable to a shell. Bundling is
what closes that gap, which is why no shell may ever be shipped without its service.

## When the protocol changes

A change to the protocol is a coordinated release. CI runs every shell on `development` against the
new service, the constants above and this table change with it, and all the packages ship together
under one tag, as [RELEASING.md](RELEASING.md) describes. There is exactly one supported protocol
version, demanded by both sides.
