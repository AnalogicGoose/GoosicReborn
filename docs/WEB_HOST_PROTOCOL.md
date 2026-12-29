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

## Profile and lifetime

The first event is `ready` with engine `WebView2`, `WebKitGTK` or `WKWebView`.
One profile is active at a time. Both `profile.open` and `profile.close` carry
`webkitProfileId`, a lowercase hyphenated UUID, never a path. The guest uses the shared
guest UUID. Process commands in order. Refuse a different profile until close. Close
invalidates pending work, views and cursor handles before the next open. Never fall back
to a shared profile. Refuse a command requiring an absent profile with `noProfile`.

`profile.erase` deletes everything the engine keeps for an account, which is its sign-in. The
profile must be closed first and the guest's is never erased. It answers `profile.erased` once
the store is gone, or `error` with `unavailable`. An engine can hold its files for a while after
its views close, so the host marks the store before it deletes it and finishes an interrupted
deletion the next time it starts. The shell removes the account's metadata before it asks.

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
page's play attempt and grants no authority. `failed` also covers a page still loading: one
with no media element yet, or with a request not settled after 2.5 seconds, and a document that
has not arrived answers nothing, which is a `timeout` error. So before a song has started the
shell takes neither for a refusal; its start watch decides, by the samples. A load that sends no
sample at all has no player in it to refuse the song, so it is taken for a page that never
arrived. After a `playback.play` for a song not yet heard, the host asks the page again when it reports `paused`, a few times at most.

A page whose process died or hangs says nothing, and the host does not notice either. While a song
should be sounding the shell therefore takes 15 seconds without a sample for a dead page, and loads
the song again at its place, once. An advertisement is only said to have stalled.

`playback.load` may carry `title`, the song's catalog title. The official page can leave
the granted song for a video of its own. Two fresh, validated non-advertisement reports in
a row about another video, from the document and lease of the current load, are the page
having moved. Their page sequence must advance just as for a report about the granted video:
duplicates, delayed reports and malformed events cannot consume the movement threshold.
The host pauses it at
once, because Rust granted one song. If the song had been heard, that was its end:
`movedOn` with outcome `ended`. If not, the host compares the page's title with `title`.
Another version of the same song is loaded in its place, under the same generation, from any
`startPosition` not yet taken up and at most twice, and the shell hears nothing of it. Anything else is `movedOn` with outcome
`refused`, and the shell passes over the song. Neither event names the page's video or
title. A movement event does not include a position or an observer sequence for the
shell to match to a pending manual seek. Validation of stale observer reports alone
therefore does not establish native seek recovery when a valid movement event and
a seek cross, or establish that a stalled Linux media stream recovers. Native
acceptance checks must cover both separately.
A later `playback.play` for that generation loads the granted song again from its
beginning, because the document holds the page's own choice by then. After each load the host
also turns off the page's Automix, which fades out of a
song before it ends, and prefers the song where the page offers its music video.

WebView2 counts a page as seen until the app says otherwise, whatever its window does, so on Windows
the host says it. The player's page is hidden only while the song itself is heard. It is seen from
each load until the page is set up, and for an advertisement, a pause, silence at volume 0, a page
that has gone elsewhere or one that has said nothing for five seconds. The account's page is hidden
while nothing is asked of it. WebKit looks at the window, which is never shown, on the Mac and Linux.

When the first advertisement of a load begins on an account's page, `advertised` says what that page
holds of its own session: `signedIn` and `premium`, each null where the page does not say. It exists
because an account can hear advertisements it pays not to hear, and the library's page cannot tell
whether the page that plays has lost the session. The shell writes it to the log beside what the
library's page said, without a name or a title, and does nothing else: the advertisement plays on.
A guest's page is never asked.

`playback.present` says what the system's media controls show for a generation: `shown` is the
title, artist, album, artwork address, state, position, duration and which of next, previous and
seek are offered, or null for nothing. It exists because WebKit announces any page that plays and
cannot be told not to, so a second announcement by the shell would show the song twice. The host
therefore writes to the page's own media session, from an isolated world the page cannot reach,
and ignores what the page writes. Only `WKWebView` takes it; the other engines answer
`unavailable`, and their shells use the system's interface directly. A press on those controls
comes back as `media` with the generation and a `press`: play, pause, stop, next, previous, seekTo
or seekBy. It is a request. The shell checks it against `CommandAvailability` like any other.

## Accounts and private reads

Use a fresh positive u64 requestId for each login.begin and personal.read. A login
starts in a new temporary profile while the previous profile stays open. A second
begin cannot take over a pending attempt. Only the official completion origin and a
validated identity can produce login.staged. The account object contains accountId,
webkitProfileId, displayName and, when the page showed one, avatarUrl. The first two are distinct, non-guest UUIDs generated
by the host. The label is cleaned display text and can include a user’s email address.
Never log it. avatarUrl is the address of the account's public picture, and only an https address
on Google's image hosts is accepted by either side. It is on every account icon, so the shell has
to have it, and the service has always stored it. No account-menu response, separate email,
cookies, signing material, media URLs or credentials are forwarded.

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
wire examples. Every host stages this flow in a dedicated window. On macOS the page is judged
when its main document commits, because WKWebView reports a frame's navigation the same way as
the document's; a foreign document closes the attempt. The SwiftUI app retains its own sign-in.

A personal.read reader is either browse with browseId or radio with videoId. A browse may name
its `shape`, `tracks` or `shelves`, because an album and an artist look the same to a parser and
only the caller knows which it asked for. Start with a null cursor. For the next page echo only
the positive numeric handle issued for this profile and reader. The upstream continuation stays
in the host.

The reader is a hidden page in the account's own profile, made when that profile opens and let go
after a quiet spell. The program it runs is the SwiftUI shell's `PersonalCatalog.js`, compiled in
from its one copy. The cookies that sign a request are read inside the document and never leave
it. personal.page returns requestId, page, entries and cursor. `page` is the anonymous catalog's
own shape: titles, ids, durations and artwork addresses. Its `nextCursor` is always absent, since
`cursor` is the way on. `entries` runs beside the page's tracks and names the playlist entry each
one is, which is what removing or moving a song needs: a playlist can hold a song twice. Never
use a title for diagnostics. A cursor means more pages are available. A truncated list remains
partial and says “100+ songs” for 100 tracks. Discard late replies after a profile change.

personal.change carries one named change: rateTrack, ratePlaylist, setSubscription,
addToPlaylist, removeFromPlaylist, movePlaylistItem, createPlaylist, renamePlaylist,
setPlaylistPrivacy or deletePlaylist, with typed arguments. The shell never composes an
authenticated request. listUserPlaylists changes nothing and lists the playlists this account
may edit. personal.changed answers with requestId, the playlistId a creation made, and playlists.
What YouTube Music said about the change is not repeated. Nothing is retried, so a change either
happened or was reported as failed.

A read or change the page answers as signed out is refused with `signedOut`. The session has
ended; the shell keeps the account and offers to sign in again.

personal.picture asks for the active account's picture as the page's own account button shows it,
and is answered by personal.picture with the requestId and avatarUrl, or null when the page showed
none. The shell asks once when a profile opens, which is how an account saved before it was sent,
or one whose picture has changed, gets the right one without signing in again.

## Refusals

rejected carries invalidSample, staleGeneration or invalidCommand. navigationRefused
identifies only the playback, login or personal surface. error carries invalidCommand,
noProfile, unavailable, timeout or signedOut and the requestId when known, otherwise null.
No event accepts an arbitrary diagnostic string.
