# Web host protocol (C1)

The shell starts one private child beside its executable. Commands go to stdin and events
come from stdout, one UTF-8 JSON object and LF per frame. Flush each frame. Diagnostics use
fixed codes on stderr. Never print malformed input, engine errors, URLs or bridge bodies.
EOF on stdin and `quit` both tear down the views and exit. A lost host ends playback.
The shell must reacquire a lease before a replacement host loads anything.

The [wire types](../apps/goosic-gpui/goosic-web-host/src/protocol.rs) and exact
[command](../apps/goosic-gpui/goosic-web-host/tests/commands.rs) and
[event](../apps/goosic-gpui/goosic-web-host/tests/events.rs) fixtures define the spelling.
Unknown fields and variants are refused. Invalid commands must cause no side effects.
A capability still under construction answers `error` with code `unavailable`.
The host limits commands to 65,536 bytes before LF and closes on oversized or incomplete input.
The scaffold client still sends the spike’s guest load until
the two endpoints migrate.

## Profile and lifetime

The first event is `ready` with engine `WebView2`, `WebKitGTK` or `WKWebView`.
One profile is active at a time. Both `profile.open` and `profile.close` carry
`webkitProfileId`, a lowercase hyphenated UUID, never a path. The guest uses the shared
guest UUID. Process commands in order. Refuse a different profile until close. Close
invalidates pending work, views and cursor handles before the next open. Never fall back
to a shared profile. Refuse a command requiring an absent profile with `noProfile`.

## Playback

Only the shell talks to the service. After goosic-core grants officialWebView, the shell
sends the granted generation with every transport command. For example,

```json
{"command":"playback.load","generation":1,"videoId":"abcdefghijk","startPosition":0.0,"volume":0.5}
{"command":"playback.play","generation":1}
{"event":"sample","generation":1,"sequence":1,"state":"playing","position":0.0,"duration":1.0,"advertisement":true,"buffering":false,"volume":0.5,"muted":false}
```

Times are finite nonnegative seconds and volume is linear gain in [0, 1].
`playback.pause` takes generation alone. `playback.seek` adds position and
`playback.volume` adds volume. Refuse stale generations. Never seek through an advertisement
or suppress its frames. Report it under the granted video with the advertisement flag.

Validate the official document origin and shared bridge checks before projecting any sample.
The private token changes on every load. Page sequence resets on reload, lease sequence
starts at one and strictly increases across loads of the same generation. Never wrap.
Only playing, paused and ended are states. The shell forwards samples to the service and
uses its acknowledged state. A playOutcome of started, blocked or failed describes the
page's play attempt and grants no authority.

`playback.load` may carry `title`, the song's catalog title. The official page can leave
the granted song for a video of its own. Two reports in a row about another video, from the
document and lease of the current load, are the page having moved. The host pauses it at
once, because Rust granted one song. If the song had been heard, that was its end:
`movedOn` with outcome `ended`. If not, the host compares the page's title with `title`.
Another version of the same song is loaded in its place, under the same generation and at
most twice, and the shell hears nothing of it. Anything else is `movedOn` with outcome
`refused`, and the shell passes over the song. Neither event names the page's video or
title. After each load the host also turns off the page's Automix, which fades out of a
song before it ends, and prefers the song where the page offers its music video.

## Accounts and private reads

Use a fresh positive u64 requestId for each login.begin and personal.read. A login
starts in a new temporary profile while the previous profile stays open. A second
begin cannot take over a pending attempt. Only the official completion origin and a
validated identity can produce login.staged. The account object contains accountId,
webkitProfileId and displayName. The first two are distinct, non-guest UUIDs generated
by the host. The label is cleaned display text and can include a user’s email address.
Never log it. No account-menu response, separate email, avatar URL, cookies, signing
material, media URLs or credentials are forwarded.

The shell stores the metadata with accounts.upsert, quiesces playback under Rust
authority and waits for accounts.activate to succeed. It sends login.commit with
the original requestId only after those steps succeed. The host keeps the staged
profile on commit and reports login.state signedIn. The shell can then close the
old profile and open the new one. The completion itself never switches playback.

If storage or activation fails, send login.cancel and roll back any incomplete
metadata. Cancellation, window dismissal, timeout, profile close and EOF discard
uncommitted storage. A stale commit must never retain a later login. A login
that started has at most one terminal login.state (signedIn, cancelled or failed).
An unavailable implementation refuses before opening a window. The
[staging tests](../apps/goosic-gpui/goosic-web-host/tests/staging.rs) specify the
wire examples. The Windows and Linux host stages this flow in a dedicated window. The macOS
development host refuses login until it has a frame-aware sign-in delegate and
a named staging store. The SwiftUI app retains its existing sign-in path.

A personal.read reader is either browse with browseId or radio with videoId. Start with
a null cursor. For the next page echo only the positive numeric handle issued for this
profile and reader. Keep the upstream continuation in the host. personal.page returns
requestId, items (kind, id and display title only), cursor and truncated. Only project
catalog metadata from the validated reader. Never use a title for diagnostics. A cursor
means more pages are available. A truncated list remains partial and says “100+ songs”
for 100 tracks. Discard late replies after a profile change.

## Refusals

rejected carries invalidSample, staleGeneration or invalidCommand. navigationRefused
identifies only the playback, login or personal surface. error carries invalidCommand,
noProfile, unavailable or timeout and the requestId when known, otherwise null.
No event accepts an arbitrary diagnostic string.
