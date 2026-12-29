# Architecture and non-negotiable contracts

## Data flow

`shell -> client (goosic-shell-support in the GPUI shell, GoosicServiceClient in Swift and C#) -> goosic-service (NDJSON) -> goosic-core | goosic-catalog | goosic-lyrics | goosic-settings | goosic-accounts -> goosic-protocol`

One shell, `apps/goosic-gpui`, is written in Rust on GPUI and ships on macOS, Windows and Linux in every beta since 0.5.0 beta 1. It replaces the three native shells that came out of the [native-shell migration](NATIVE_SHELL_MIGRATION.md): SwiftUI/AppKit on macOS and WinUI 3 on Windows, which stable releases still ship and which receive fixes only, and GTK 4 on Linux, which is superseded and kept on `platform/linux`. All of them are clients of the same private service, so nothing below about authority, the wire or credentials depends on which one is running. Where a passage names the SwiftUI, WinUI or GTK shell, it describes that shell.

The GPUI shell differs from the others in one structural way: it holds no web engine. It starts a second private child, `goosic-web-host`, which owns the official player, the sign-in window and the personal-catalog reader, and it carries messages between that child and the service, which never speak to each other. [WEB_HOST_PROTOCOL.md](WEB_HOST_PROTOCOL.md) is the contract for that pipe. [GPUI_SHELL_PLAN.md](GPUI_SHELL_PLAN.md) records the decision and what is left.

The shell requests transitions; it never decides whether a playback transition is valid. `goosic-core` is the single authority and has no UI, WebView, network, cookie, or audio dependencies. The service owns one authority instance for its process lifetime.

`goosic-catalog` is a separate, read-only concern: it answers *what exists* and never *who may play*. Catalog commands are dispatched before the authority and cannot alter ownership, generation, or sequence. With `goosic-lyrics` it is one of the two crates in the service that perform network I/O, and it is split into a pure parsing layer (unit-tested against fixtures) and a thin HTTP client (covered by `#[ignore]`d live tests).

`goosic-lyrics` is a third read-only lookup, against [LRCLIB](https://lrclib.net) — an open database needing no account or key. The previous Goosic also carried Genius and Musixmatch; neither is migrated, because Genius requires scraping rendered HTML and Musixmatch requires a user token, and a token is a credential this migration does not carry over. Which line is highlighted is *not* computed here: that belongs to the shell, which is the side that knows the playback position moment to moment, and one copy cannot drift from another.

`goosic-settings` owns durable preferences for the same reason: the shell is a renderer, and persistence should not be reimplemented per platform. `goosic-accounts` stores account metadata only — it has no WebKit, cookie, or credential integration, because the platform UI owns the actual profile data. Both are dispatched before the authority and cannot change who owns playback.

`goosic-shell-support` sits on the other side of that pipe, and it is the only crate with rules in it that a shell links rather than talks to. It holds the part of being a client that has no platform in it: finding one NDJSON frame in a byte stream that arrives in whatever sizes the pipe felt like, how long each command may take, and the distinction between the service disagreeing with you and the channel no longer being trustworthy. Answers are routed to their requests by id, because the service does not promise to answer in order and a client that insisted on it would hold a pause behind a slow catalog read. A remote error is the authority answering — refusing a stale generation is a correct response and the connection survives it — and a timeout fails only the request that ran out of time, whereas an unparseable frame or one in a foreign protocol version means there is no longer any way to know where the next frame begins. Shells writing that separately would produce subtly different clients of one authority, so it is written once and a shell keeps only its window, its renderer, and its secure storage. The SwiftUI and WinUI shells predate that for the transport and still carry clients of their own, held to the same behaviour. The crate takes no UI, WebView, cookie, audio, or secure-storage dependency, and it does not link `goosic-core`: it is a client of the service like any shell, not a second route into the authority. It also holds the shell rules that have no platform in them — where a sign-in window may navigate, whether a web player's report is believable, what the system media controls may offer, which catalog row may play — so that a rule about where credentials may be typed, or about what may sound, has one answer rather than one per shell.

`goosic-service` is private to one app process and one client: each shell launches its own as a child and communicates over inherited stdin/stdout. It is not a daemon or socket endpoint, and those streams must never be shared or multiplexed. Generation provides freshness authorization within this single-client boundary. If a future design multiplexes clients, it must first add an unforgeable per-client capability and require active-owner authorization before allowing account resets.

## Wire contract (protocol 0.5.0)

Every request is one JSON object per line:

```json
{"protocolVersion":"0.5.0","requestId":"r-1","command":"playback.claim","payload":{"owner":"officialWebView","generation":0}}
```

Every request produces exactly one response line, and responses are matched by request id rather than by arrival order. A response has `ok: true` and a payload, or `ok: false` and a structured `{code,message}` error. That distinction used to be theoretical and is now load-bearing. The service answered one request at a time, so a catalog browse waiting on a third-party host held every command queued behind it — pause, seek, release included — for as long as the upstream took, and the client, which read the pipe until its own request's answer appeared, could not have noticed a different answer if one had arrived. A transport control that does nothing for twenty seconds is indistinguishable from a broken player.

Read-only upstream lookups — the `catalog.` and `lyrics.` families — are now answered on a small pool of worker threads instead of the main loop. Membership in that pool is decided by what a command may touch, not by how slow it is: both families take their client by shared reference, keep their own state behind a mutex, and are dispatched ahead of the playback authority precisely because they cannot alter ownership, generation, or sequence. Everything else needs `&mut` access to state the main loop owns, and stays on it. One writer owns stdout and every response passes through it, so concurrency can never interleave two responses inside one line.

The client side matches. Several requests may be outstanding, each completes on its own, and a request that outlives its deadline now fails alone rather than tearing down the child process — the old teardown existed because a reader blocked on an answer that never came could not be recovered any other way, which meant one slow catalog read could take playback down with it. Teardown is now reserved for what genuinely corrupts the stream: an undecodable line, a version mismatch, an oversized frame, or end of file.

Playback commands are `hello`/`handshake`, `state.get`, `account.change`, `playback.claim`, `playback.release`, and `playback.sample`. Owners are exactly `none` and `officialWebView`. Goosic plays online only: the `localDownloadedFile` owner and the `downloads.*` commands that fed it were removed in 0.5.0, together with the legacy downloads import, so the official web player is the one renderer on every platform. The lease, generation and sequence rules are unchanged, and a second claim is still refused while the lease is held.

Catalog commands are `catalog.search` (`query`, `filter`), `catalog.browse` (`catalogId` is a route name), `catalog.category` (`catalogId` is the id of a mood or genre), `catalog.album`, `catalog.playlist`, `catalog.artist`, `catalog.radio`, and `catalog.trackAlbum` (`catalogId` is the upstream identifier; for radio, the seed video id, and for a track's album, its video id). Each answers with a `catalog` payload: a page of shelves and/or an ordered track list of flat, normalized rows. Only rows carrying a `videoId` are playable.

A song's album is read from its byline or from the "Go to album" entry of its own menu. Cards on Home often carry neither, so a shell asks `catalog.trackAlbum` when it needs an album it does not have. The answer is a page whose one track names the album, or a page with no track. The watch queue names the album of every official audio track. An official music video names none, so the service searches the songs and takes an album only when the title and the artist both match. A fan upload is on no album. A single is an album page labelled "Single", so the same link opens it. An artist page also carries `artist`, what its own header says: the wide `banner`, a square `portrait`, the `audience` line, the `description`, and the `subscribers` count. Each is optional and read from that header alone; the page's `thumbnail` comes from the same header or is absent, because a picture picked from anywhere in the response was usually a song's cover or a video still. An album or playlist page takes its `thumbnail` the same way, from its own header (a playlist's or Liked Music's cover, an album's art), picked as its largest size up to 600 pixels so the header's square stays sharp. Every shell shows a page's cover in one order: that `thumbnail`, then the first song that has art, then the first card's, with an empty address counting as none (`PageView::cover` in `goosic-shell-support`). Windows tries each in turn, so one that fails to download or decode falls through to the next.

A page that does not end where upstream's list ends carries a `nextCursor`, and `catalog.continue` (`continuation`) answers with the page after it. The cursor is opaque to the shell, which only hands it back, and the service does not remember it: what it needs to answer is inside the cursor. That matters for search, which upstream continues through its `search` endpoint rather than `browse`, with rows that carry no heading because they belong to the shelf already shown. The Songs and Videos tabs are therefore continued with a cursor of the service's own that names the shelf being extended, and the continued rows come back under that shelf's id and title, so a shell extends the list rather than drawing a second *Songs* below the first. The other tabs are not continued. All is a summary with a tab for each kind, and Albums, Artists and Playlists are a row of cards that is always short enough to show its end, so continuing them would fetch page after page on its own.

Lyrics commands are `lyrics.get`, which takes a `lyrics` query of title, artist, album, and length and answers with a `lyrics` payload of timed or untimed lines.

Settings commands are `settings.get`, `settings.set` (a partial `preferences` patch; absent fields are left alone), and `settings.importLegacy`. Each answers with a `settings` payload.

Account commands are `accounts.get`, `accounts.upsert`, `accounts.activate` and `accounts.remove`. They read and change account metadata only: a name, a picture's address and the profile identifier that tells the shell which web profile to open. No cookie or credential has a field to travel in.

### Frame budget

Requests are capped at 64 KB. A catalog page is clamped by the service to 192 KB serialized — first by structural caps, then by dropping rows — and sets `truncated` when anything was removed, so a partial list is never presented as complete. A shell accepts responses up to 256 KB and gives the commands that reach a third-party service a longer wait than playback commands.

## Playback authority contracts

1. At most one non-`none` owner is active.
2. Claims, releases, and samples carry the current generation. A successful claim and release advance the generation, invalidating stale clients.
3. Sample sequence values must strictly increase within one playback generation; each successful claim/release and account change resets sequence to zero.
4. Account change clears the owner, advances generation, replaces the account identifier, and resets sequence.
5. `advertisement` (and any other marker) is metadata. An accepted marker does not release ownership, change generation, or turn into an error/teardown.
6. Stable error codes identify invalid owner/request, owner conflict/mismatch, missing owner, generation mismatch, and non-monotonic samples.

## Artwork

Catalog rows carry a thumbnail URL, and the shell fetches those itself rather than routing them through Rust. Two reasons: the pipe carries small JSON lines and answers catalog reads from a small pool of workers, so a dense screen's twenty downloads would crowd out the reads behind them; and images are presentation, not authority.

On macOS, every native artwork surface uses `ArtworkCache`: downloads and atomic cache writes run in the background through an anonymous, bounded session. Native views decode local files into bounded thumbnails off the main actor, and backdrop blur also runs in a background task. Track changes cancel publication of stale image results. Image views observe artwork completion directly, without requiring a whole-application update for every batch. Decoded thumbnails share a 32 MB cache and concurrent requests for the same size share one decode. Visible rows move ahead of older queued downloads. Only changes to the playing cover refresh the window backdrop and palette. A half-written file cannot be picked up mid-download because each is written beside its destination and renamed.

The fetch is deliberately narrow:

- **HTTPS only, and only from the hosts YouTube Music serves artwork from.** The match is on a label boundary, so `evilgoogleusercontent.com` is refused. A catalog response cannot point the shell at an arbitrary server.
- **An ephemeral session with cookie storage disabled**, so a thumbnail request can never become an authenticated one.
- Bounded size and concurrency, and a failure is remembered so a broken image is not retried on every layout.

## Platform material

Material is a presentation concern, and never decides behaviour. In the GPUI shell the floating surfaces are AppKit's own Liquid Glass on macOS 26 and later, and SparkGlass on Windows, Linux and earlier Macs; under reduced transparency they are solid. The rest of this section is the SwiftUI shell's, where `MaterialSurfacePlatformResolver` is a pure function from platform and OS major version to a backend, so selection is testable without a window:

| Platform | Backend |
| --- | --- |
| macOS 26+ | `NSGlassEffectView` (Liquid Glass) |
| macOS 14–15 | `NSVisualEffectView` |
| anything else, or an unknown version | plain background |

Two rules keep this from leaking into behaviour. The material is applied with `.background(…)`, so it is a leaf *behind* the content and never wraps it — controls and their accessibility stay native. And its host view returns `nil` from `hitTest`, so it cannot swallow a click meant for a button above it.

macOS went from version 15 to 26, so there is nothing between the two rows. Unsupported versions fall back rather than failing: there is no private feature toggle and, in this shell, no reimplemented blur.

## Shell backends

`apps/goosic-gpui` is its own Cargo workspace with three crates: `goosic-gpui`, the application; `goosic-gpui-kit`, its components and design tokens; and `goosic-web-host`, the only process that holds a web engine. It links `goosic-shell-support` and `goosic-protocol` and nothing else from `crates/`. The vendored, patched GPUI is under `vendor/`.

`apps/goosic-swift` is exclusively the native macOS app. Its `Core/` directory retains model state, protocol DTOs and tested rules; `Platform/macOS/` contains SwiftUI/AppKit, WebKit, AVFoundation and media-control integration. The old portable screens, Swift Linux hosts, Windows stubs and C shims have been deleted. Preview-only macOS hosts refuse playback when WebKit is intentionally disabled.

The model uses Combine publication directly. SwiftUI observes it through `NativeMacModelStore`, without a toolkit publisher or an extra dispatch hop. The GTK and WinUI apps use their native state and controls and talk to the same private service. Useful protocol and rule tests remain; the obsolete Swift MPRIS implementation and its implementation-specific tests were retired with that host.

The account catalog WKWebView closes after 90 idle seconds with no outstanding reads, mutations or page waiters. A subsequent request recreates it with the same account data store. This reduces retained page memory without destroying the playback host, sharing credentials with Rust or trying to force WebKit into one process.

Catalog requests begin once the committed document exposes its account context, rather than waiting for the entire web application to finish loading. WebKit exception details are classified inside the native host; only safe categories reach diagnostics. An explicit expired-session signal clears cached account catalog presentation and pending catalog replies, then loads anonymous Home under the guest cache scope. The login window runs one completion probe at a time, begins checking on document commit, and exposes a retry action when navigation stalls or WebKit terminates its process. The stored account remains available for renewing sign-in, but its name and saved feed do not count as a live authenticated session. Playback retains its existing Rust lease until the normal account-transition path quiesces it.

## The official bridge, and what is not platform-specific about it

`goosic_shell_support::bridge`, and `OfficialBridge` in Swift, hold the half of the bridge that does not belong to any WebKit
implementation: the wire shape of a message, the page observer that produces them, the media
session guard, and `rejectionReason` — the function that decides whether an event is
trustworthy at all.

It is separate for one reason. macOS drives a `WKWebView`, Windows a WebView2 and Linux a WebKitGTK
`WebKitWebView`, and if each host carried its own copy of that logic there would be two
answers to "may this play" that are free to drift apart. Version checks, token matching,
generation matching, and the strictly increasing sequence are the enforcement of the
authority's contract at the renderer's edge; they are not a detail of an engine.

The JavaScript moves across unchanged because it does not need changing: WebKitGTK exposes
the same `window.webkit.messageHandlers.<name>.postMessage` that WKWebView does, so one
observer serves both.

The observer's payload carries two fields beyond the position and state, both additive so an
older shell that ignores them keeps working. `buffering` is true when the media is neither
paused nor ended yet cannot advance, because it is seeking or holds too little data
(`readyState` below `HAVE_FUTURE_DATA`). `state` still says `playing` in that case, which is why
a lyrics line used to run ahead of a frozen page and then jump back, most visibly after every
seek. `sampledAt` is the page's `Date.now()` at the instant `currentTime` was read: delivery
takes time, and a shell that wants the position now must know when it was true rather than assume
it was sampled on arrival. Both are validated like the other numbers (a non-finite or negative
`sampledAt` is refused) and both are absent from an older observer. The Mac and Windows shells use
both to keep the lyrics in step: buffering holds the line still, and the sample's age corrects the
position. The observer also listens for `waiting`, `playing`, `seeking`, `stalled` and `canplay`, so
a change in `buffering` is reported promptly instead of at the next half-second tick.

The observer reports a change of state the moment it happens and the position alone twice a
second. Media events do not bubble, but a listener on the document in the capture phase hears
them from every media element in the page, including one inserted later, so nothing has to find
an element before it can listen to it. Playing media fires `timeupdate` about four times a
second, and the observer passes on every other one; a timer keeps the same cadence while nothing
plays (`OBSERVER_REPORT_INTERVAL_MS`). Before, it listened on each element it found, found them
by searching YouTube Music's whole document whenever any part of the page changed, and reported
every `timeupdate` as well as every tick: about six messages a second, each one a search of the
page, a message, a decode and a request to the service. Half a second is the cadence the shells
were written for. The progress bars move once a second, and the lyrics run ahead of a confirmed
position by at most `INTERPOLATION_LIMIT_SECONDS`, so two reports land inside that span. The
choice of media element reads the engine's live list of video elements rather than running a
selector, for the same reason.

What stays per-platform is only the transport — creating the view, installing the script, and
receiving the message — plus how the message's origin is established. macOS checks
`WKScriptMessage.frameInfo.securityOrigin` against the allowed host after the fact. WebKitGTK
does not deliver an origin with the message, so the equivalent guarantee has to come from
registering the handler in an isolated script world, where the page's own scripts cannot see
the handler to post to it in the first place.

## Official playback host

One web view renders the official player, in a data store of its own, and is the only place online audio is produced: a `WKWebView` with a `WKWebsiteDataStore` on macOS, a WebView2 with a user-data folder of its own on Windows, a `WebKitWebView` with a `WebKitNetworkSession` on Linux. In the GPUI shell that view lives in `goosic-web-host`. The session is construct-only on Linux, so switching accounts there means building a new renderer inside a container that stays put rather than swapping a store into the existing one.

Four things about that host are load-bearing and easy to break:

- **User agent.** YouTube Music refuses to run under WKWebView's bare agent and shows "not optimized for your browser" instead. The configuration names a Safari version so the default agent is a complete Safari string, which is what this engine is. On Linux the agent names Safari on Linux, as GNOME Web's does, and never a Mac: YouTube attests the player before it serves a song past its opening, and an agent that contradicts the rest of the engine has that attestation refused, so the song stops about forty seconds in.
- **Gesture gating.** The user's click happens in native UI and does not cross into the web view, so `mediaTypesRequiringUserActionForPlayback` is cleared. Without it the host's own play request is blocked and no media element ever starts.
- **Observer identity.** The bridge nonce, lease generation, and requested video id are injected into each load's user script rather than passed as URL parameters, because the official app rewrites its own location and drops query items it does not recognize. Injected values are encoded as JSON string literals.
- **The JIT.** The player needs WebKit's JavaScript JIT, so the Mac's configuration leaves Lockdown Mode to the system setting. Forcing it on roughly halved the page's memory, but YouTube Music's scripts then ran in the interpreter and their garbage was collected on the page's main thread, which measured about a third of a core of processor time for as long as music played. A person who has turned Lockdown Mode on for the whole Mac still has it here. WebView2 has no such mode and runs the JIT.

Bridge events are accepted only when the version, nonce, generation, and video id all match the active load, the sequence advances, and the reported position, duration, and volume are possible. A rejection says which check failed; an opaque rejection is unactionable.

Volume and mute remain available during advertisements: they change loudness, not whether an
advertisement plays. Seeking and track changes remain unavailable. The native volume preference
also applies to replacement media elements, while an ad's reported level never overwrites that
preference. After an advertisement, end detection waits until content plays again; a paused
handoff requests play once unless the listener paused it. This prevents a stale ad end from
advancing the queue and leaves a deliberate pause alone.

Previous restarts the first queue entry unless repeat-all explicitly allows wrapping, and an
empty or stale selection has no neighbour. Repeat-one governs natural ends; pressing Next still
moves to another track.

The official app runs its own "up next" queue. When it follows that queue to a video Goosic did not request, the observer pauses it and the host reports the move; Goosic then plays its own next track. Goosic owns the queue, so the app never plays something the user did not choose.

That rule alone cost every song its ending. With YouTube Music's Automix on, the app does not wait for a track to finish: it fades into its own choice some seconds early, so the move the observer reported came before the song was over. After each load the host therefore switches the page's Automix off (`AUTOMIX_OFF_SCRIPT` in `goosic-shell-support`, `OfficialBridge.automixOffScript` in Swift), and the page plays the requested track through. With Automix off the page does not report `ended`, though: it stops a fraction of a second short and reports `paused`. A pause within `END_TOLERANCE_SECONDS` of the length is treated as the end unless the listener paused it (`has_finished`, `TrackEnd.hasFinished`); without that, playback sat silent after every song.

The page can also stop a song partway through without saying anything is wrong. YouTube's stream carries a protection status beside the media, and when that status turns to one that requires a check the session has not passed, the responses keep arriving but carry no media. The page's clock stops at the end of what it buffered, and soon after it empties its player and reports `paused` at zero. This was diagnosed on the GTK shell, where it happens intermittently, and nothing about it is specific to one operating system's API. A shell that trusted the page's word showed "Paused" for a song the listener never paused. `PlaybackWatch` in `goosic-shell-support` therefore watches every believed sample: a clock that has not moved for `STALL_AFTER` while the page says it is playing is a stall, and a pause nobody asked for that lasts `UNREQUESTED_PAUSE_AFTER` is the page stopping on its own. A pause the listener made, one Goosic requested, or a song that played through is never an interruption. The watch decides nothing about authority and requests nothing from the page: it tells the shell what to say, in words that name YouTube as the cause and choosing the song again as the way back, since a page that has emptied its player no longer answers play. The diagnosis is always logged, and an advertisement is still never skipped: a paused one is left to ad recovery, and only a stalled one is reported.

A song can also exist twice: as the audio track and as the music video. The official page plays whichever its Song/Video switch prefers, and before starting it replaces the requested id with the other version when they disagree. With the switch on Video, a song chosen from a search was swapped for its video, and the video could then be swapped back, so the host saw two switches before a note had played. Goosic plays the song, as the web app does when Song is chosen: after each load the host presses the page's Song button (`SONG_VERSION_SCRIPT` in `goosic-shell-support`, `OfficialBridge.songVersionScript` in Swift). A track with only one version leaves the switch disabled, and a music video with no song version plays as a video. A switch that still happens before the requested track is heard is judged by `decide_early_switch`: another version of the same song, recognised by its title, is loaded in place of the listener's choice up to `MAX_ADOPTIONS` times, and anything else, or a page that keeps going round, is a refusal the listener is told about.

## The listening queue

The queue is decided once, in Rust, by `QueueEngine` in `goosic-shell-support`
(`queue_engine.rs`). Each shell used to keep its own, and the copies drifted in ways no operating
system explained: a song chosen from a search played the search list in order on macOS and
started a radio on Windows; shuffle jumped to a random position on one and reordered what was
left on the other; Next on the last song wrapped to the top on one and continued with
recommendations on the other. A shell now tells the engine what happened — a song was chosen,
Next or Previous was pressed, the track ended, a page of recommendations arrived — and the engine
answers with effects (play this entry, seek to the start, fetch recommendations, stop for the
sleep timer, save shuffle and repeat, say this sentence) and a snapshot the shell draws. The
GPUI shell links the crate and calls the engine directly. The SwiftUI shell links
`goosic-shell-support-ffi` statically and the WinUI shell loads it as a DLL;
commands and outcomes cross as JSON, with the serde shapes in the crate as the one definition.

The engine holds no audio, web view, network or clock. It asks for recommendations rather than
fetching them, because an account's recommendations are read inside that account's web profile,
where its cookies live; the shell fetches, then reports the page or the failure, and a personal
station that fails before its first page falls back once to the anonymous catalog's. It is not a
second authority either: whether a track may play is still `goosic-core`'s answer through the
lease, and the engine only decides what to ask for.

The rules it holds, which every shell now shares:

- Where a song was chosen decides how it starts. An album, a playlist, Liked Music or an artist's
  songs play in their order; a search result, a shelf card or a quick pick starts a station from
  that one song, which plays at once while its recommendations load.
- A radio keeps three songs ahead of the one playing, so Next never waits, and asks again after a
  short page only when that page added something, so a station answering with nothing new cannot
  spin. A cursor that repeats the one just used ends the station; it is never re-seeded from its
  last recommendation, which is what made long queues wander. Recommendations already queued,
  played in the last 200 songs, or refused this session are left out, and a page never repeats a
  song within itself. A late page for a queue that has since been replaced or cleared is dropped.
- At the end of the queue, autoplay continues with a radio from the last song. Autoplay governs
  only that continuation: with it off, the list the listener chose still plays through, and then
  stops. Next on the last song continues a running radio even with autoplay off, because pressing
  Next asks for something to play.
- Repeat-one governs natural ends and reloads the song; Next and Previous still move, and wrap at
  either end as they do under repeat-all. Without repeat, Previous on the first song, or more
  than three seconds into any song, starts that song again; Next on the last song never wraps to
  the top.
- Shuffle reorders only what follows the playing song and remembers the order it replaced, so
  turning it off puts the rest back; a shuffled launch leads with the chosen song, so Previous
  never reaches a song that was never heard. A page's Play button plays its list in order and
  its Shuffle button shuffles it, and either sets the stored preference to match; a row chosen
  from the list plays under the preference as it stands.
- One end is acted on once per play, however often the player reports it. The sleep timer's
  "end of this song" is honoured exactly where that end would otherwise advance.
- Entries have engine-assigned ids, so a queue may hold a song twice and the one asked for is
  the one with that id. The playing entry cannot be removed; Clear keeps history and the playing
  entry, drops a pending page, and can be undone for ten seconds unless anything else changes the
  queue first.

## System media controls

The desktop's own transport — Now Playing on macOS, the System Media Transport Controls on
Windows, MPRIS over D-Bus on Linux — is an adapter
and never a second authority. What it displays comes from one shared projection of the
confirmed snapshot, and every command it receives is checked against the availability computed
from the model's *current* snapshot before it reaches the model, not against whatever was true
when a panel drew the button. Anything else would let a remote caller ask for a transition the
app itself would refuse.

On macOS that adapter publishes through the playback renderer's own Media Session, not
`MPNowPlayingInfoCenter`. WebKit registers a Now Playing player for any page whose media plays,
and nothing a page or an app can do turns it off; clearing the page's metadata and handlers only
leaves WebKit's defaults in place. With a second player of Goosic's own beside it, macOS showed
two rows for one song, the notch among them, and sent the media keys to whichever had started
playing last. When that was WebKit's, Play and Pause acted on the media element directly, behind
the model, and Next and Previous did nothing, which is how skipping from the keyboard came to
work only after a pause. So WebKit's player is the only one, and Goosic decides everything it
shows and does. The page's own writes to the session are made inert before its scripts run.
Goosic writes from an isolated script world the page cannot see, relays Play, Pause and Stop
from the moment the document exists so WebKit never acts on the element itself, and offers Next,
Previous and seeking only while the availability allows them. The handlers post to a message
handler registered only in that world, and each command is rechecked as above. The WinUI
shell needs none of this: its WebView2 starts with Chromium's media session switched off, so the
System Media Transport Controls are the only player there.

The GPUI shell does the same on macOS, through `playback.present` in the web host. On Windows and
Linux it has no adapter of its own yet, so the system shows only what the web engine publishes
itself. The MPRIS rules below hold for the GTK shell and for the adapter that replaces it.

MPRIS makes this concrete because it is a bus interface rather than a system API: any process
on the session bus can call it. Two rules follow. A method appears in the introspection XML
only when Goosic can honour it, since a declared method that refuses at runtime becomes a dead
button in someone's panel. And `Position` stays out of `PropertiesChanged`, as the
specification asks — a player announcing every tick would wake every panel on the desktop
several times a second.

## Security boundary

The protocol carries identifiers, playback metadata, and public catalog metadata only. Cookies, credentials, bridge tokens, signing keys, and media URLs must stay in platform-secure storage and never be logged or placed on stdout. WebView implementations must validate origin and generation before forwarding events to this authority.

Local diagnostics go through one type, `Diagnostics`, and only to stderr. Both halves of that are the security boundary rather than tidiness. stdout is the NDJSON channel, so a stray `print` there is not a cosmetic problem — it is a frame the other side will try to parse. And the way a credential reaches a log is never that somebody logs a password: it is that somebody logs a URL for context without thinking about its query string, which is where YouTube puts identifiers and where a signed media URL puts its signature. A URL therefore cannot be logged whole. `Diagnostics.origin(of:)` reduces one to scheme and host — dropping the path too, because a YouTube Music path is itself an identifier — field values are truncated so an error quoting an upstream body cannot carry it into a log, and newlines are flattened so a message cannot forge a second diagnostic line. Making the safe form the only convenient form is the part that survives contact with a hurry; tests assert it directly, including on a signed `googlevideo.com` URL, which is the single worst thing that could end up in a log and exactly what somebody reaches for when a playback failure needs explaining.

What is recorded is what a failure report needs and cannot reconstruct: how long each service command took and why it failed, how long an account-scoped read took and how many bytes it returned, when a WebKit page became ready, and — kept distinct from both "requested" and "ready" — when the renderer confirmed it was playing the track that was actually asked for. Without that last distinction a load that silently never started looks identical to one that did.

A load that never starts is also acted on, not only recorded. Both shells ask the page to play through one script from `goosic-shell-support`, `bridge::play_script`, which picks the active media element, asks again when the page interrupts the request (`AbortError`, or `NotSupportedError` while no source is attached yet), stops asking the moment a newer play or a pause is made, and names the error when the element still refuses. Before it, the Mac fired `play()` once and dropped the request on its first rejection without the reason, and Windows fired it and never looked at the answer, so a page that swapped its stream at the wrong moment left a silent track and an empty log. Around that, `playback::start_watch` gives a loaded page a deadline: asked to play once after four seconds of silence, given up on after twenty and skipped as a refused track, unless it played or the listener pressed Play or Pause in between. In the GPUI shell a page has played once its clock has moved or an advertisement plays, because an element says "playing" before it has any data; until then `playback::StartWatch` counts only the time the page is silent, so a song that buffers for long is not skipped for it, and one that is left paused afterwards is asked again. It is asked three times at most, so the help always ends. There the twenty seconds count from the page's first report, and what the page last said decides what giving up means. A page that has reported nothing after forty-five seconds never arrived: that is the connection's doing, so the song is kept with its place in the queue, nothing is marked refused, and the player bar says to check the connection. An advertisement that does not start is kept waiting for, because moving on would be going round it. Only a song that the page holds and does not play is skipped, and after three of those in a row with nothing heard in between Goosic stays on the last, since the next would only fail the same way. Without these two rules an offline queue would go by song after song, and one that repeats would never end. The rule was Windows' alone until it moved into the crate; the Mac had no deadline at all. A test run never writes the user's log file, because its deliberately failing fakes would read there as failures of the installed app.

Where each WebKit surface may navigate is decided by `NavigationPolicy` in `Core`, not inside a delegate callback. That placement was bought the hard way. Both policies existed for the whole life of this code with a `decisionHandler` parameter that omitted the main-actor attribute the SDK declares, so neither method was ever adopted as the protocol's optional requirement, WebKit never called either one, and every navigation on both surfaces was allowed. Nothing detected it: not the compiler, which reported a warning about a method that "nearly matches"; not a test, because a rule reachable only through WebKit is a rule nothing can reach. The rules are now pure functions over a URL and a frame, a test asserts the two hosts actually implement the Objective-C selector, and the frame is named rather than inferred from a doubly-optional flag.

Both policies judge the main frame and concede the subframes. The main frame is the document a user reads and types into, so it stays on a known host: the player on `music.youtube.com`, the sign-in window on YouTube's hosts or one of Google's sign-in services on one of its country domains. A subframe is content the allowed page itself embedded, and it is how sign-in serves reCAPTCHA and how YouTube Music serves advertisements — policing those would not make either surface safer, it would stop sign-in from completing and would silently turn a player that reports advertisements into one that blocks them. Popups are refused by both, because neither surface has a use for a second window and, for the player, a second window would be a second media owner.

Catalog reads are anonymous by construction: the client sends no cookies, no `Authorization`, and no account headers, and a test asserts its request context carries none. The anonymous `visitorData` token upstream returns is held in memory for the process lifetime to keep results stable; it is never persisted or written to stdout. A signed-in surface (a real library) is therefore not reachable through this client — it needs the official web view.

Changes to the account go through the same page, and through a named operation rather than an endpoint and a body. `PersonalMutation` enumerates what may be asked for; a screen cannot compose an authenticated request, because that would put the question of what may be sent as the user on the side of the boundary that renders things. Adding an operation is a deliberate edit to that file rather than an incidental consequence of a screen wanting something.

Nothing is applied optimistically, and that is a decision the endpoint forces. `browse/edit_playlist` answers HTTP 200 for edits it refuses — not the owner, stale cookies, an unsupported action — so "the request was sent" is not evidence anything changed, and a screen updated on that basis would show a library the account does not have. The reader checks the envelope status and fails loudly; the shell waits for that. What is rolled back is therefore the cache rather than the display: after a confirmed change, every page read through the account is marked stale, so each one refreshes behind the user instead of blanking under them, and pages read anonymously are left alone because they say nothing about this library.

Repeat requests are coalesced while one is in flight, keyed on the operation and its arguments. This is not idempotency in the sense a server offers it — InnerTube has no such notion, and claiming it here would be a guarantee callers might rely on. It is the narrower, true thing: pressing Like twice because the first press has not visibly done anything yet becomes one request rather than two racing into a rating that ends up the opposite of what was chosen. A like followed by an unlike differs in its arguments, so it is a change of mind and both run.

A loaded page is cached under its key and served again without a request while it is still believable, then refreshed behind the user once it is not. Both halves are corrections. A page used to be cached for the life of the process, so Home showed whatever it showed at launch until the app was restarted, and the only way to see anything newer was a retry button on a screen that did not look broken. Simply expiring the cache is the opposite mistake: it puts a spinner over content that was already good enough to show, and makes returning to a screen feel slower than opening a new one. So a stale page stays on screen and is quietly replaced if a newer answer arrives.

How long each kind stays believable follows how fast the thing behind it moves, not a single number: an album's track list is fixed once published, a personal library changed because the user changed it — often in another client, often seconds ago — and the editorial routes move upstream on the order of hours. When a refresh fails there is still a page worth looking at, so it stays, and the screen says it is showing saved content rather than replacing something usable with an error. Artwork is keyed by its remote URL and outlives the pages that reference it, so a refreshed page repaints from the same cached files rather than re-fetching every thumbnail.

Account-scoped catalog reads use `PersonalCatalogHost`, a separate native browser-profile seam.
On macOS it creates an ephemeral view over the active account's persistent
`WKWebsiteDataStore`, performs the browse from the trusted YouTube Music origin, and projects the
answer directly into the small catalog shape the shell renders. The program it runs,
`Resources/PersonalCatalog.js`, is the InnerTube client and shelf parsers ported from the
previous Goosic under GPL-3.0; it builds the request from the page's own `ytcfg` and hashes the
session cookie in-document for authorization, so nothing about the session is exported. The profile's cookies and request
context remain inside WebKit. Raw responses and credentials never cross the Rust service
protocol. Binding another account cancels in-flight reads and clears account-scoped page state,
so a late response cannot paint one user's Library under another user's identity. Unsupported
platform hosts fail explicitly until their native account integration implements the same seam.

The GPUI shell also reads one signed file of announcements and feature switches while it runs. It is
data only, believed only under the key built into the app, and it can leave a feature off but can
neither add one nor touch playback. [ANNOUNCEMENTS.md](ANNOUNCEMENTS.md) records the rules.
