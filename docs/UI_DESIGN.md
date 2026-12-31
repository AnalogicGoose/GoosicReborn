# Goosic UI design specification

## Authority, reference and implementation status

This is the shared UI contract for macOS, Windows and Linux. Every agent changing presentation
must read it. The product must have the same information hierarchy, navigation, control order,
interaction outcomes and responsive behavior on all three platforms. Native widgets, fonts,
window decorations and supported materials adapt to the operating system.

The reference is the user's native macOS UI and corrections, which began with those of September 30,
2026: artwork-led discovery, grouped navigation, floating playback and search controls,
capsule-shaped search, a native single-selection search picker, and a volume layer that does
not resize the player. Apple Music screenshots supplied by the user establish the requested
control treatment and interaction. They are not a request to copy unrelated Apple content,
branding or features. Private account names, queries and library contents in screenshots are
not reusable fixture data.

This document records the intended shared outcome. The implementation audit at the end records
where current code differs. A guideline being documented does not mean every shell already
implements it. Current user instructions can revise a design choice; update this contract in
the same change so the other platforms inherit that decision. The ownership, credential,
advertisement and licensing invariants in [ARCHITECTURE.md](ARCHITECTURE.md) still govern UI
behavior. [MACOS_UI_GUIDELINES.md](MACOS_UI_GUIDELINES.md) contains only the SwiftUI app's adaptations.

The shell that carries this design forward is the GPUI one, which ships on all three systems since
0.5.0 beta 1; its own choices are under [The GPUI shell](#the-gpui-shell). The SwiftUI and WinUI
apps, which stable releases still ship, receive fixes only, and the GTK app is superseded. Text
below that compares those three describes them, not work that is planned for them.

## Composition and visual hierarchy

Goosic is a music browser with a persistent listening surface. Artwork and music titles carry
the page; navigation and playback chrome stay quieter. The window has a leading navigation
area, a scrolling main canvas, an optional trailing Lyrics or Up Next panel, and a player
capsule floating near the bottom of the main canvas. Full player and mini player are alternate
presentations of the same playback state.

Keep the main canvas continuous under page-owned floating chrome. Search and its category
selector float above results, and the player floats above the bottom of the page. Content must
scroll behind their material. An opaque fixed search header, a separator beneath it, or an
extra layout row reserved for the player is prohibited. Reserve initial and final clearance
inside the scrolling content, not by clipping or padding the scroll viewport. Measure the
actual chrome where its size varies. The first result and last actionable row must be fully
reachable without hiding behind a control.

Navigation and an open inspector are persistent regions with their own material. A native
split column or an overlay implementation is acceptable when it preserves readable content,
usable controls and the shared hierarchy. A region boundary between persistent panes, a
settings-row separator, and a song-row hairline are meaningful. A line added to turn floating
search controls into a separate header band is not.

Use restrained depth. Window backdrop, navigation material, content, floating chrome, transient
controls and modal dialogs form distinct layers. Avoid opaque rectangles behind translucent
controls, double material around a capsule, stacked ornamental shadows, or borders around
every catalog card. Interactive overlays must receive input above the covered content;
decorative artwork, fades and backdrops must never intercept input.

## Color, material, typography and shape

Goosic has no colour accent. Icons, branded navigation glyphs, primary music actions, active
music states, liked hearts and slider fills are drawn in the neutral primary colour: white on
dark surfaces and in the full player, near-black on light ones, so the artwork is the only
strong colour on screen. A fill in that neutral carries its content in the opposite neutral, so
a white button holds black text and a black one white. The vivid pink accent (#FF0552 on macOS,
#F53150 on Windows) is retired on every platform; reintroducing a brand colour is a design
decision that changes this paragraph, not a per-screen choice. Colour that identifies a place
rather than a state stays: the browse categories keep their own gradients and Settings rows
keep their coloured tiles. Native selection controls may retain their system selection color.
High-contrast and forced-color modes may override these colors for legibility.

Use semantic primary, secondary and tertiary text colors. Primary text contains names and
important state; secondary text contains artist, album, counts and descriptive metadata;
tertiary text contains quieter supporting information. Color alone cannot indicate playing,
selected, expired, disabled or error states. System, Light and Dark remain distinct theme
choices. Materials must remain readable over both pale and dark artwork. A dialog with sentences
to read, such as What's New, an announcement or a question, lays its solid colour at four fifths
between the glass and the words, so that secondary text keeps a contrast of 4.5 to 1 over a strong
cover. Menus and cards of pictures stay clear. When the listener chooses Light or Dark in Goosic,
the parts of the window the system draws, such as the Mac's window buttons, take that theme too.

Native translucency is the preferred treatment where it is supported. macOS uses Liquid Glass
on macOS 26 and native materials on earlier supported versions. Windows uses its supported
Mica/Acrylic surfaces and theme-aware fallback brushes. GTK uses its native theme and restrained
translucent or solid fills; compositor blur is not assumed. Reduced transparency and contrast
themes use readable solid surfaces. Equal composition and interaction are required even when
the exact optical effect cannot be shared.

Use the platform's UI font and native text scaling. The one exception is the owner's choice for
the GPUI shell on Windows and Linux (2026-12-26): it is set in AG Pro, a modified Inter kept
under `apps/goosic-gpui/goosic-gpui/assets/fonts/ag-pro`; the Mac keeps San Francisco. The
hierarchy is a large bold page title, a smaller semibold shelf title, a readable music title,
and quieter secondary metadata. Avoid all-caps paragraphs, decorative typefaces, heavy weights
everywhere, or technical subtitles under every page title. Titles truncate before controls lose
space; durations and elapsed times use aligned or monospaced digits. Full metadata remains
available through an accessible name, detail page or tooltip where appropriate.

Search fields, the transport surface and grouped full-player controls use capsule shapes.
Music artwork and recent-query cards use modest rounded corners; artist portraits and small
individual full-player actions are circular. A playlist or album cover is not a circular avatar.
Maintain aligned icon canvases and reliable hit areas despite different symbol drawing bounds.

### Reference measurements

These are observed macOS design measurements in logical points, not physical-pixel mandates
for every operating system. Preserve their proportions and density through native scaling.
Existing platform deviations belong in the audit rather than becoming silent new defaults.

| Element | Current macOS reference | Shared outcome |
| --- | --- | --- |
| Page horizontal gutter | 24 | Consistent leading edges for headings, shelves and rows |
| Space between shelves | 28 | Clear groups without dividing the canvas into boxed sections |
| Standard carousel artwork | 158 square; video 280 by 158 | Square music covers, circular artists, wide video artwork |
| Card gap | 16–18 | Consistent rhythm and visible grouping |
| Quick-pick rows | 56 high, up to four rows per column | Compact song shelves with horizontal continuation |
| Page / collection title | About 30 / 32 | Strong title above quieter metadata |
| Navigation width | Native range 180–300, ideal about 212 | Readable grouped navigation, responsive to space |
| Inspector width | 320 | A readable secondary pane that leaves main actions reachable |
| Main player maximum width | 740 including padding | A centered compact capsule, not a window-wide footer strip |
| Main player edge clearance | 20 horizontally, 12 below | Visibly floats above the content |
| Main player art / glyph hit canvas | 34 art; 30–34 control canvas | Compact visuals with usable native hit targets |
| Search field maximum width | 620 | Centered pill with adequate space for a query |
| Default macOS window minimum | 920 by 680 | A platform baseline, not a cross-platform minimum |
| Mini player | 320 by 154 at rest; 280 to 480 wide on macOS; at least 360 tall with Lyrics or Up Next. In GPUI its shape follows its size | Music's mini player: a card that grows downward for a pane |

Use platform accessibility sizing when it requires more space. Do not shrink text, hit targets
or glyphs to preserve an arbitrary reference width. Window resize can select a persistent
compact arrangement; opening a temporary control must not select a different arrangement.

## Quick Search

In the GPUI shell, Command-K on macOS or Control-K on Windows and Linux opens one box that finds
songs, what is in the library, pages and commands. The player's More menu offers it too. Return, or
a press, plays a song, opens a page or runs a command, and closes the box. While it is open the
page, queue and audio stay as they are.

Empty, it leads with the songs played last, then the commands. With something typed, what the words
name comes first: a typed sleep timer, the library's playlists, albums and artists, pages, and
commands. These are known at once, so songs arriving a moment later never take the place of a row
the listener is about to choose. Songs follow, then **Search for** the words on the Search page, then
commands the words only touch on. Songs come from the public catalog, anonymously, once the typing
rests for a quarter of a second. "sleep 25", "sleep in 25 minutes" and "sleep 2 hours" set a timer
of any length up to twelve hours. The rules are `goosic_shell_support::quick_search`.

A command shows its key combination, gives screen readers its spoken name, and is also found by
typing that combination. Up and Down (or Tab and Shift-Tab) move the choice and Escape closes the box
and restores the original focus. The line under the results says what Return does; it is a polite
live status, and the field keeps its keyboard focus for typing. The box hangs from a fixed height, so
the field does not move as results come and go. It uses the shared card material and neutral
selection, with no new playback or account permissions. Timers keep the same mutually exclusive
timed/end-of-song/cancel behavior as the player menu.
**Find on this page** goes to the local Library or playlist filter only when that field exists
in the current view; it is distinct from **Search music** and is unavailable in Full Player.
If that view changes while the box is open, the previously highlighted Find cannot fall
through to another action: deliberately choose a new action or reopen the box.
Invoking local Find returns the page to its search controls.

## What the full player opens to (GPUI)

The full player opens the way it was left: the cover alone, the lyrics or Up Next. It is kept on
this device, so it holds after a restart too, and there is no setting and no command for it because
closing the player already says how the listener likes it. Until it has been changed once, it opens
with the lyrics. A song with no published words shows its cover, without changing what is kept, and
the next song that has words shows them again. While a song's words are looked for the pane stays as it
is, so it never opens only to close. Pressing Lyrics on a song that has none opens the pane all the
same: it looks once more and says what it found, because a button that only refuses teaches nothing. The separate player window has a view of its own and
does not change this one. An earlier version's **Full Player opens to** setting is read once, as the
way it was left.

How many covers fit across a page follows from the window's width alone. There is no layout to
choose.

## Navigation and account placement

The leading navigation presents Search and Home first, followed by Discover, Library and
Playlists groups. Discover contains Explore, Charts, Moods & genres and New releases.
Library exposes Liked Music, Artists, Albums and History, and in GPUI Listen Later. Playlists contains All
Playlists and account playlist entries with their artwork. Account identity and account actions
anchor the bottom of navigation. Where Settings opens differs by platform: Windows keeps it as
the last navigation destination, while on macOS it is not a navigation row and opens from the
account menu and the app menu's Settings command.

The November 2, 2026 sidebar reference adds a compact icon rail and an expanded navigation
panel. Keep the Goosic identity at the top, a menu action below it, Search before Home, and the
account avatar anchored at the bottom in both arrangements. Expanded navigation shows group
labels, destination names and account status. The Goosic name uses regular font weight. Search
is a navigation tab with a magnifying-glass icon and an expanded label, matching macOS; its
query field belongs to the main Search page rather than the sidebar. Selecting Search or using
the search shortcut opens that page and focuses its floating field, preserving the query and
category when returning. The compact Search icon opens the same page without expanding the
sidebar. Compact navigation keeps named, keyboard-reachable icons with tooltips. Windows rail
shortcuts mirror the expanded destinations in the same order: Home; Explore, Charts, Moods &
genres, New releases; Liked Music, Artists, Albums, History; All Playlists; Settings.
Search stays above Home. These are individual icon actions with matching glyphs, names and
tooltips, rather than aggregate Discover or Library buttons. Collapsed icons use uniform spacing
without the expanded sidebar's section-heading gaps. New playlist remains available as a named plus icon
when signed in. The destinations scroll at short heights while account identity stays anchored
at the bottom. Every shortcut navigates directly without asking for the same choice again.
Only the menu action expands navigation, starting at its top. Selecting the current destination
closes the panel without reloading it. Use a rounded selection fill and a short leading accent marker, with focus and
hover distinct from selection. Compact icons keep the same restrained visual size as expanded
navigation icons, within full-size hit targets. Align icon centers, brand artwork and the
account avatar on one leading axis; hide label spacing along with its text so neither the
avatar nor the brand artwork is clipped. Keep Search and Home at the same vertical positions
when navigation collapses to icons. Long labels truncate inside their available
column, with the full name accessible. Collapsing navigation changes presentation only: it preserves
the route, query, account, queue, playback position and mounted renderer.

Windows adapts this with WinUI buttons and Fluent glyphs, a 64-logical-pixel rail and an expanded
panel of about 236 to 280 pixels, and it sizes the sidebar to the window as Apple Music for Windows
does. This reverses the earlier rule that the rail was the default at every width. From 1,008
effective pixels, which is WinUI's own adaptive navigation breakpoint, the sidebar is expanded and
docked: it reserves its width, and the page and player reflow beside it. Below that the rail is
the default, and the menu action opens the expanded panel as a temporary overlay that returns to
the rail after a destination is chosen, an outside click, or Escape. The listener's own choice
holds while the window stays on the same side of the breakpoint; crossing it restores that side's
default. The choice is not remembered across launches, so a restart takes the default for the
window's width. Apple does not document its widths, so 1,008 is a starting point to check against
Apple Music for Windows by hand. Crossing the breakpoint changes presentation only. The rail
reserves enough content space to keep the player's essential actions reachable, and a docked
sidebar at the breakpoint still leaves the player on one row. Lyrics or Up Next take room from the same
player, so just past the breakpoint an open side panel and a docked sidebar do not both fit: the
sidebar gives way to the rail while the panel is open and docks again when it closes, rather than
letting the player's buttons clip.

Docked, the sidebar is a column flush against the window's left edge, with square outer corners
and a hairline where it meets the page; the rail and the overlay panel keep their floating,
rounded form. Every state keeps Goosic's theme-aware Acrylic over the page, with a solid fallback
for accessibility, and rows of cards still slide beneath it. The window's Mica is deliberately
not shown through the sidebar: the wallpaper tint Apple Music lets through was tried and
rejected. The dark page is #1C1C1C with #282828 cards, sampled from Apple Music for Windows.
Expansion uses a brief compositor reveal without stretching icons; system Reduce Motion, app
Reduce Motion and Efficiency mode disable it.

On Windows the listener sets how see-through that material is. Settings › General › Appearance
has a Material transparency slider from Solid to fully clear, in steps of 5, and it retints the
sidebar, the floating search and player bars and the menus together, in light and dark. The
midpoint is the material as designed, so nobody's window changes until they move it. Below the
midpoint each tint closes toward opaque; above it, each opens toward 15 percent of its designed
opacity and no further, because labels over bare album art would stop being readable. The choice
is kept with the Windows shell's local preferences. Where Windows draws acrylic solid (transparency
effects off, or a contrast theme), the slider is disabled and says why rather than moving nothing.
macOS has its own: since macOS 27, System Settings › Appearance has a Liquid Glass slider from
clear to tinted, which the Mac's glass follows without Goosic doing anything. GTK stores a Liquid
Glass tint of its own.

The listener can customize the Windows sidebar. A Sidebar actions button beside the menu action
(and a Sidebar row in Settings › General) opens Edit Sidebar, where each Discover and Library
destination and All Playlists can be shown or hidden. Search, Home and Settings are never offered
for hiding, so the way back is always there. A heading with nothing left under it disappears, and
the rail mirrors the expanded list. Playlists, albums, artists and songs can be pinned from their
menus with Pin Playlist, Pin Album and so on, and unpinned the same way. Pins appear under a Pins
heading below Home, can be reordered by dragging or with Move Up and Move Down (the keyboard path)
in each pin's menu and in Edit Sidebar, and are capped at 30. The hidden set and the pins are kept
in the Windows shell's local preferences (ids and titles only) until `goosic-shell-support` owns
the list of hideable destinations for every shell. Adoption on macOS and GTK remains pending.

In the GPUI shell, the pencil in expanded navigation and Settings › General › Sidebar open
the same inline editor. Its nine switches change the expanded list and the compact rail together;
hiding a shortcut never closes its page. Search, Home and Settings remain available.

Pinning is done by dragging. An album, an artist or a playlist the listener owns goes from any page
onto the sidebar: on a pin it takes that pin's place, and anywhere else in the list it goes last.
A pin is dragged up and down to reorder it, and let go over a page it is unpinned, which its label
says before the button is released. Escape gives a drag up. The list lights where a drop would
count, and a drop that cannot count says why. A song, album or playlist dropped on **Listen Later**
is kept there. Without dragging, More and context menus offer **Pin to sidebar**, and Move up, Move
down and Unpin are in the editor. The playing song's More pins its album or its artist, since the full
player covers the pages they would be pinned from, and a notice says so because it covers the sidebar
too. When a pin comes or goes, the rows under it slide to their new places and the new one lights up
in its own. Nothing in the sidebar jumps.

One **Pins** group below Home holds up to 30 mixed items in the chosen order. The expanded rows identify both title and type, and the
rail uses the corresponding glyph and a type-specific tooltip.

Pins belong to the confirmed signed-in profile on this device. Only typed IDs, order and, for a
chosen public album or artist, its title and the address of its public cover are kept, so each pin
shows its cover. One pinned before covers were kept shows its type's glyph. Owned
playlist titles and existing cover shortcuts come only from the current known library. If a saved
playlist is unavailable, the editor retains its generic **Unavailable playlist** row for local move
or removal (no stale name or ID displayed), but the rail and expanded navigation omit it; the pin
still counts toward the limit until removed. Public pins need no owned-playlist fetch or
background lookup. Uncertain account status hides the pins, switching accounts does
not mix them, and removing a profile drops its pins. These shortcuts do not edit the YouTube Music
library, start music, or subscribe or save an item. Song pins are not part of this GPUI feature.

Keyboard reordering follows the same pin: at the first or last position, focus moves to
its available reverse action. Unpinning focuses the next surviving pin, or the previous one
when the last was removed. With no pins left, focus returns to **Done editing sidebar**.

Selection uses a restrained rounded row highlight and readable emphasis. Distinguish selected
navigation from hover and keyboard focus. The navigation list may scroll while its account
footer remains available; their materials form one continuous region. Avoid an unrelated opaque
footer patch, an unlabeled duplicate navigation control, or accidental toolbar overflow.

A row's fill, whether it marks the playing song, the pointer, a drop or a Find match, keeps to the
edges of the heading and controls above it, and the row's artwork and text sit inset inside the
fill. Apple asks for aligned elements because people read what is aligned as related and what is
indented as subordinate, so a highlight that reaches past its heading looks misplaced. The sidebar
is the exception: its selection extends past the group headings, as Apple's own sidebars do.

Detail navigation has Back at the content's leading edge and relevant Share and More actions
at its trailing edge. A route and an opened album, playlist or artist remain distinct states.
Returning to a route must not unexpectedly reset its search query or create a new queue.
Playlist entries and Liked Music highlight the destination actually being shown.

The GTK catalog has no Guest badge or "without an account" banner above its public pages.
Account identity belongs in the account control; reading a public catalog does not mean the
active account is signed out. This removes the Linux-specific banner; macOS and Windows do
not have that badge. The anonymous catalog and account-scoped request paths are unchanged.

Account UI distinguishes guest, signing in, signed in, session expired and service offline.
Saved account metadata or a cached personalized feed is not proof of an authenticated session.
Expired account content must not masquerade as a live personal feed. Show an actionable Sign In
Again state, keep guest and personal caches distinct, and preserve the playback authority's
account-switch rules. Premium or advertisement behavior must reflect the active renderer
session; do not imply entitlement from a saved avatar or account name.

The account row at the foot of the sidebar names the account over what it has: a Premium badge
when the account's own page confirms Premium, "Free account" when it confirms there is none, and
nothing when neither can be told. The answer is asked each time an account becomes active, is never
saved, and is not shown for a guest or an ended session. The GPUI shell has this; the SwiftUI and
WinUI apps do not.

The account menu is for a quick change. Every saved account is a tall row with its own round picture,
or the initial of its name until Goosic has one. The guest is a row of the same kind with the generic
person, which stands for nobody else, and Add Account… follows. The one in use says so under its name
and has a tick at the end of its row. Under a line come Sign Out, which names the account it means,
and Settings, which stays last.

"Who's listening?" is for choosing at leisure: the same people as large pictures in a dialog, with a
ring round the one in use. It opens from Accounts in Settings, never from the account row. A setting
there, off by default, also asks it once each time Goosic opens, when an account is saved. It waits for
What's New and the greeting, does not ask again when a hidden window comes back, and closing it keeps
the account in use. The GPUI shell has both; the SwiftUI and WinUI apps have neither.

Sign-in uses the platform's isolated account profile with visible loading, failure and retry
states. An empty indefinite login window is not an acceptable state. Browser, passkey and
session-transfer limitations must be stated accurately; opening a system browser does not
establish that its cookies have entered an embedded account profile.

## Discovery, artwork, lists and entity pages

Home, Explore, Charts, Moods & genres and New releases share the same catalog vocabulary.
Render shelves in the order returned, including mixed rows and card carousels. A responsive
song shelf such as Quick picks uses compact rows in horizontally scrolling columns, not a
large cover card for every song. Carousel previous/next controls remain associated with their
shelf. Category cards identify a real destination; do not fabricate catalog categories or
metadata to fill empty space.

An artwork card contains its real cover, title and secondary metadata. Artist portraits are
circular and centered; albums and playlists are square; music videos are wide. Fit or crop
art intentionally without stretching its aspect ratio. A placeholder keeps the final artwork's
geometry. Artwork arriving must replace the placeholder without moving titles or controls.
Missing art must not prevent selecting or playing an otherwise valid item.

Song rows align artwork or track number, title and artist, optional album, duration and More.
A liked marker and explicit indicator convey their actual states. Row separators start after
the leading artwork/number rather than cutting through it. Hover can reveal a play action;
playing state has a stable marker that differs from hover. Context menus and keyboard actions
expose the same meaningful operations as the visible row. Do not hide an essential operation
behind pointer hover alone.

A song's menu has the same items, names and order on every platform, wherever the song
appears: Play, Play Next, Add to Queue and Start Radio (Remove from Queue on a queue row); then
Like and Dislike with an account; then Add to Playlist and,
on an owned playlist, Remove from Playlist; then Copy Link. Every item carries an icon, since a
menu where only some rows have one reads as ragged, and labels use title case. Clicking the current
song title or its artist and album line in the bar, full player or mini player opens a separate
menu above the name with Go to Album followed by Go to Artist. A missing link dims its action.
With neither link, during advertisements or while idle, the text has no menu. The
macOS menus are the reference; Windows draws its flyouts with rounded rows highlighted in a
neutral fill, which is the nearest native equivalent.

In GPUI, Add to Playlist and the New Playlist dialog belong to the verified account and
WebView profile that opened them, with the selected song held unchanged. An account or profile
transition must not replace the menu's destinations or submit the old dialog into the new
account. The listener reopens the action after that transition. Existing playlist ownership is
checked again at activation, and the same-account operation still uses the current playlist ID.

The browsing background (GPUI) is changed on the page it changes. Home carries a **Background**
button beside its title, and it opens a small glass bar above the player with Artwork, Solid and
Photo; a photo adds Fill and Fit, Dim and Blur sliders, Change and Remove. Every choice shows on the real
page at once, so there is no preview to apply or cancel: Done, Escape or leaving the browsing
pages only puts the bar away. A picture dropped anywhere on the window becomes the background and
opens the same bar. Settings has one row, which leads to Home with the bar open, because a
background cannot be judged from a page that does not show it.

There is one photo for the app. Photos bound to single songs existed in the 0.5 betas and were
removed: they were a second, competing kind of background that nobody could predict, and Goosic
deletes its own copies of them at launch without touching the originals or following links.

The photo is a still local JPEG or PNG. Goosic keeps a bounded copy without metadata on this
device, prepared off-thread, and an import that fails leaves the current background as it was.
The copy is kept at full brightness and dimmed as it is drawn. The first dimming is chosen from how
bright the picture is, so that white text reads over it, and the listener may then move it either
way. **Blur** starts at none and softens the photo until only its light and colors are left, for a
picture too busy to read over. It is made off-thread from the kept copy, which stays sharp, and the
last blur stays on screen until the next is ready. A new photo starts without one. **Fill** keeps a center crop; **Fit** shows the whole picture without stretching. Choosing
Artwork or Solid puts the photo aside rather than deleting it; only Remove deletes the copy.

The player's glass shows what is under it nearly as it is, and covers pass under it. Its quieter words
are therefore nearly as strong as its others instead of a grey. Nothing is put behind words that stand on
glass, in the player, the sidebar or the lyrics panel: the glass already softens what is under them, and
a shade on top of it is seen as a smudge (owner, 2026-12-30).

A menu, a dialog, Quick Search and an artist's About are glass too, and on a page with colors of its own they take that page's
light or dark words rather than the window's. Light glass over a dark page is a murky grey on which
neither reads. What is closing keeps the words it opened with, whatever page comes next.

The quieter words of an album, artist or playlist page, and of the player over it, are as strong as
the page's colour makes them be: enough for 4.5:1 where the colour allows it, and nearly as strong as
the others on one so bright that white itself falls short. The light a cover spreads over its page is
made finer than it is worked out and rounded by chance, because a fade that slow shows as stripes when
all of its pixels take the same step together.

A page over the playing song's blurred cover keeps the window's own light or dark words. Its quieter
ones are as strong as the hardest part of that cover makes them be, its brightest under light words
and its darkest under dark ones, because a grey made for a plain page is lost there.

Text over a photo uses the dark appearance whatever the system appearance is, as pages over
artwork do. Where the photo is bright its words also have a soft shade behind each line, only as dark
as the part of the photo under that line asks for. Over a calm or dark part there is none, so it is
not seen as a patch, and the listener can leave the photo at full brightness. It goes away as the
photo is dimmed. No photo belongs behind Settings, an album, playlist, artist, full player or mini
player, even while their artwork loads. High contrast and reduced transparency use the ordinary
solid canvas instead. Performance mode keeps the photo, because a still picture costs nothing to
hold on screen. A photo changes no playback behavior, requests no network resource and adds no
animation loop. Native platform visual, drop and picker acceptance is still required:

- On each desktop, use an invented local test image, not a downloaded album cover. Choose it
  with the native picker, cancel the picker once, and drop it on the window from the system's file
  manager. Reopening Goosic keeps the photo, its framing, its dimming and its blur. Check the original
  file hash is unchanged.
- Check dark and light appearance, increased contrast, reduced transparency, Performance and
  reduced motion. The photo must disappear for increased contrast and reduced transparency, and
  introduce no animation loop. Check the screenshot's actual text contrast at the first dimming.
- Try keyboard navigation, a screen reader and 100%/150%/200% display scale where supported. The
  background bar must wrap rather than clip at the narrowest window.
- Resize across the sidebar breakpoint with one page open, and
  verify existing queue, route, panel and player identity. Video cards and detail heroes
  remain unchanged. Per-song tests use acknowledged synthetic samples; they don't imply
  a live service playback or native multi-monitor pass.

Album and playlist pages lead with cover art, title, relevant metadata and primary Play/Pause
and Shuffle actions. The primary action reflects whether that collection is playing. Ordered
collections launch ordered queues; discovery selections — a search result, a shelf card, a quick
pick — start a station from the chosen song (`launch_kind_for` in `goosic-shell-support`). Sort and Find
belong to collection browsing and must not silently change the playback queue. Song counts
remain honest about partial data, including a '+' where completeness is unknown. Continuation
pages append with their real cursor rather than presenting the first page as the whole list.

Playing something new never costs the listener the queue they had. In GPUI, when a choice replaces
a queue, the old one waits in a small circle of glass at the player's left end, with the cover of
the song it was left on. A press opens the circle into a menu over the player with the last twenty
queues, the newest first: where each came from, then the song and how far into it they were. The menu
scrolls when they do not all fit, and then ends in half a row, which says that there are more. The
circle always shows the newest, so it keeps up with the listener and is never about something they
left long ago. Under the queues, **Clear** forgets them, which also puts the circle away. A
list kept between launches is too much to lose to one press, so the notice that says it was cleared
offers **Undo**, and nothing in the menu answers a press until its words can be read, nor the second
press of a double click on the circle. The
player keeps the middle of the window while the circle fits beside it, and gives way where it does
not; where the player is stacked, the circle stands above its left end.

Going back brings the whole queue back, in its order, with its radio, at that moment in the song. What
was playing is kept in its turn, so two queues can be swapped as often as the listener likes, and going
back is never a choice to regret. It works whatever was playing, because the listener should not have
to know the difference between a radio and an album, and nobody has to announce beforehand that they
are only trying a song. Every queue left is kept, however briefly it
played: leaving out those that were only tried made the circle seem stuck to somebody going from song
to song. An album, a playlist or the radio of one song is listed once, and an album or a playlist not
while it is the one that plays. Choosing another row of the list already playing replaces nothing. Going back waits for an
advertisement like any other change of song, and the queues are forgotten when the account changes.
They are kept between launches beside the current queue, for the account they were built under, at most
200 songs of each around the one it was left on. The rule is `QueuesLeft` in `goosic-shell-support`.

**Listen Later** (GPUI) keeps something for another time in one press. Pointing at a song, an album
or a playlist shows a clock, on its row or over its cover; pressing it saves, and a check in its
place takes it out again. The same action is in the menu of each, which is how the keyboard reaches
it. Nothing is asked: the title, artist and cover are already known. The list is a page in the
sidebar under Library, for a guest as well, with the newest first and Play all, and everything on it
plays or opens in Goosic. Songs play in the list's order, because the listener made it.

A song leaves the list when it has played to its end, and an album or playlist when its last song
has. Skipping a song, or one the player refuses, is not hearing it. The notice that says something
left offers **Undo**, which puts it back where it was. The list stays on this device, one for each
profile, at most 500 long, and signing an account out erases that account's. Lists from the
Listening Inbox it replaced are read once, with the listener's labels and notes as titles and
artists. The rules are `goosic_shell_support::listen_later`.

In a loaded, signed-in Library section, **Find in Library** (Command-Shift-F on macOS or Control-Alt-F
on Windows and Linux) filters the visible labels of items already loaded in that section.
Each result opens the original item. If more items are available, **Load more items** fetches
the next page at the listener's request while the filter is active. Switching sections or
profiles clears the query. Beside
Find, one **Sort** button names the order and changes it: **Library Order**, as the service has it, or
**Title A–Z**. The choice is kept on this device for every section and profile. It sorts the whole
section and not only what has loaded, because the first title can be on the last page: while the
rest is read, the page shows what it has in order and says how many that is, and if some of it
cannot be read it says that only the first of them are sorted. Sorting never changes the service's
order, playback or what a card opens.
Opening a card from a filtered Library section and immediately choosing Back restores the
query. This temporary return point belongs to the same signed-in session. A new visit, a
different navigation path or an account change starts clean; no list of results is saved.

In GPUI an album's or a playlist's page is lit by its cover. Every part of the cover's border throws its
own colour outward, so the page beside a pink edge is pink and below a gold one gold. Next to the cover
it is that part's colour as it is there, further out the parts run into one another, and all of it
gains light and loses colour the further it goes, as light does. It lies behind everything, from the
window's top to its foot and under the sidebar and the player, and it is still, because a page is read.
What is drawn over a cover's background often reaches the border and is mostly darker, as hair is. It
would throw a shadow, and was seen as a smudge around the cover, so there the page has the colours of
the background on either side of it. The cover has no frame: it stays sharp until it fades into the page
at a rounded edge, and it scrolls with the words beside it.

The words suit the colour most of the border has. On one too light for white words, which would have less
than three times its light, they are dark, and the page is drawn in the light appearance, whatever the
app's theme. Otherwise they are white, in the dark appearance. All of a page has the same words, so a
part of the border that is much darker or lighter than the rest is brought near enough for them, and a
page with white words gains only the light there is room for. What floats
over the page on glass of its own, which is the player, the rail and the way back, takes the same
appearance, because its glass shows the same colour. The docked sidebar and the side panel show the
colour over their glass, a step darker, or a hint darker where the words are dark. The glass alone keeps
the depth of what is beneath it and little of its hue, and stood beside the page as a grey column. What
slides beneath them still shows through faintly, except with reduced transparency or in Performance
mode, where they are solid. The maker's name has the words' colour rather than the accent, which not
every cover leaves readable. A cover with black borders gives a black page. The rule for the colour and
for the words is `goosic_shell_support::artwork_field`. The words stand beside the cover, or
under it where there is no room. A collection with no cover, or whose cover cannot be loaded, keeps
the ordinary page and a framed placeholder. The SwiftUI and WinUI shells keep framed covers until the
GPUI shell replaces them.

An artist page opens with a hero, in the manner of an Apple Music artist page. The artist's
banner fills the content area edge to edge, under the floating toolbar, cropped to fill rather
than stretched and anchored at its top, where faces are. Its height follows the window's width
within a floor and a ceiling, so a narrow window keeps the name and actions on screen and a wide
one does not become all picture. A scrim darkens the banner's foot into the artist's colour,
sampled from that foot and darkened until white text reads over it, so the picture ends in the
page rather than at an edge. The whole page takes that colour and is drawn in the dark
appearance over it, whatever the app's theme: the colour runs unchanged for the hero's height,
so the hero's foot meets the same colour wherever it has scrolled to, and only then deepens
toward black down the page. The artist's colour belongs to the page, not only to the rectangle
the picture occupies. The picture stays where it is while the page scrolls over it: as the hero
scrolls away the picture blurs, fully by the time half of it has gone, and then dissolves into
the page colour, so once the hero has left the page is the artist's colour alone. Reduced
transparency keeps the dissolve and drops the blur. The name is centred near the hero's foot in a large bold weight, with
upstream's audience line under it when there is one. Under those sit three round buttons: About
(the description, audience and subscriber count, in a popover) to the left, a larger white Play
in the middle that plays the top songs in order and pauses them when they are already playing,
and Subscribe to the right, filled when the account follows the artist and shown only with an
account; without one its place stays empty so Play remains centred. The artist toolbar has
More for both guests and confirmed signed-in listeners. Its existing actions include Copy Link
and Start Radio from the first loaded
song when there is one. It never duplicates the hero's Subscribe button or implies a separate
artist-specific Mix endpoint. A "Top Songs" heading and the shelves follow.

The banner and every fact come from the artist header the catalog reads, the `artist` field of
an artist page, and from nowhere else. When the header has a square portrait and no banner, the
hero shows the portrait as a circle near its top over the page colour, sampled from the portrait
instead, as the previous Goosic did; the circle is sized so it never meets the name. With no
picture at all the hero is a deep default colour, never a song's cover or a video still. Missing
audience, description or subscriber count leave their place empty rather than being estimated,
and About is dimmed when there is nothing to show in it. Reduced transparency replaces the
scrim with an opaque band of the page colour, reduced motion removes the colour change's
animation, and increased contrast strengthens the scrim; the name and the three buttons stay
readable over any picture. [ARTIST_PAGE.md](ARTIST_PAGE.md) is the implementation guide for
each shell.

The GPUI shell keeps that layout and gives the page the colours an album's has. The whole banner is
shown, and its foot carries on past itself as a cover's edges do, over a still field that takes the
banner's own colours down the page, rather than ending in one flat colour. The banner darkens towards
its foot for the name over it. The picture still stays in place while the page scrolls over it and
dissolves, and the colours let go of it as it does. A portrait keeps its circle, with its colours
around it. An album's cover does not stay on the page of an artist opened from it: only its colours
fade out while the artist loads. With no picture the page is the default colour alone. The field is opaque, so reduced
transparency changes nothing here, and increased contrast darkens it.

YouTube Music keeps a song it has disabled in a playlist, greyed out, because removing it would
change the listener's list without asking. Goosic lists it for the same reason. In GPUI its row is
dimmed, its cover carries a mark in place of Play, and it says that the song is not available.
Choosing it says so again and leaves the music that is playing alone. Playing or shuffling the
list, Play Next, Add to Queue and radio all pass over it; the shared queue engine decides that, so
no screen can put such a song in the queue.

Owned-playlist operations expose create, rename, description, privacy, remove/reorder songs,
add to playlist and deletion according to actual capability and account state. Destructive,
unrecoverable deletion is confirmed. Reversible queue edits can offer Undo. An unimplemented
platform capability must report its limitation, not silently succeed.

## Search

The search field is a centered pill containing a search icon, query, clear action when needed,
and a submit action. Enter submits; clear returns to discovery/recent-query state. Existing
recent queries are real stored queries, not invented song results. Recently searched cards and
browse destinations give the empty-query page useful content without fake recommendations.

Windows uses a restrained rounded rectangle with an 8-logical-pixel corner radius for the
search field, following the user's Windows-specific correction; macOS retains its capsule.
Placeholder and entered text are vertically centered with the leading glyph and submit action.
The Windows landing page follows the macOS composition: no extra Search title or explanatory
subtitle above discovery; a centered field with a leading search glyph and explicit submit
action; a visible horizontal native single-selection category list; then recent-query cards
and colored browse cards. Recent queries use roughly 240-by-80 cards with a history glyph,
two-line titles and a Clear action in the section heading. Browse cards are about 150 high,
with a restrained color gradient, a large decorative native glyph and a bottom-leading title.
Explore is blue, Charts orange, Moods & genres purple and New releases pink. Their grid adapts
to available space without turning into window-wide strips. Contrast themes use system brushes.

All, Songs, Albums, Artists, Playlists and Videos form one native single-selection category
control. Selected state must be visible and accessible. macOS uses its native segmented picker;
other platforms use an appropriate native selection control or a linked native single-selection
group. A row of independent decorative buttons with no selection semantics is prohibited.
Do not simulate the macOS control with custom underline tabs. The category changes the upstream
query and cache key; it is not a client-side filter of whatever results happen to be loaded.

The field and selector float over the full-height results viewport without a fixed opaque
header or horizontal separator. Initial scroll-content clearance follows their measured height.
Suggestions float as a dismissible secondary layer and do not push results down. All categories
remain reachable at narrow widths. Preserve keyboard focus, query text and the chosen category
through loading and retries.

## Main player and volume interaction

The normal player order is Shuffle, Previous, Play/Pause, Next, Repeat; current artwork and
track title/subtitle above a thin timeline, the artwork at the playing cover's own shape, as
in the full player; then More, Lyrics, Queue and Volume. GPUI preserves the explicitly
rectangular dimensions in an artwork URL when choosing a size bucket. Square album art
keeps its familiar fill; a video or known rectangular track picture fits wholly inside the
existing player, mini-player, playlist and queue slots, and video shelves retain their
wide slot. A watch/playlist item labeled Song can still have a video-frame thumbnail: the
display fit changes, not its metadata or artwork source. The compact
layout may wrap persistent controls or omit secondary transport from its first row while
keeping its actions available. Lyrics and Queue remain visible in normal narrow layouts.
Do not silently drop them to make the bar fit. The idle state says Nothing playing and invites
choosing a track; it does not invent progress or leave a permanent preparation spinner.
While a requested track has not yet been heard, or the page reports it buffering, a progress
indicator takes Play/Pause's place in both the main and the full player; the button keeps working,
so a loading track can still be paused, and a pause the listener chose always shows as paused.
The indicator ends with the start watch (`playback::shows_loading` and `playback::start_watch`
in `goosic-shell-support`), so it can never become the permanent spinner forbidden above.

When the computer goes to sleep, Goosic pauses as though the listener had pressed Pause, and
waking it stays silent until they press Play. Without this the renderer resumes on its own: WebKit
treats sleep as an interruption and restarts what was playing when the Mac wakes, Power Nap's
dark wakes included, and nobody expects music from a laptop they just opened. macOS hears it from
`NSWorkspace.willSleepNotification`, Windows from the App SDK's `PowerManager` and Linux from
logind's `PrepareForSleep`. A pause the listener already chose is left alone.

That pause alone did not hold. It is a request to the page with only a moment before the machine
sleeps, so the page can pick up again after waking, and headphones that reconnect on wake send
Play through the system's media controls. So a song loaded when the computer slept stays held
after it wakes (`playback::SleepHold` in `goosic-shell-support`): if the page starts it on its
own, Goosic pauses it again, and a Play from the media controls or a headset is turned down until
the computer has been awake for 15 seconds. Pressing Play in Goosic, or choosing a song, always
plays and ends the hold.

The timeline is restrained during listening. Hover or scrubbing can reveal elapsed/remaining
time and a thicker track without enlarging the whole bar. Drag sends a bounded seek operation;
keyboard and assistive actions also adjust position. While seeking, live ticks must not pull
the thumb away from the pointer. Seeking and track changes honor advertisement and transition
restrictions. A pending command can show progress in its control while preserving the control's
geometry and symbol identity. A finite known timeline exposes its numeric range; an adjustable
one also accepts bounded absolute accessibility value requests in seconds. On native Linux,
verify the AT-SPI Value setter with a local fixture; on macOS/Windows verify their native range
controls. A read-only, ad-restricted or unknown-duration timeline must never seek from such a
request. An internal accessibility-tree test is not proof of a native adapter's behavior.

Clicking Volume opens a small material capsule as an overlay at the player's trailing side.
It contains the volume slider and a speaker that closes it on a second click. Opening or closing
must not resize the bar, add a row, move artwork or transport, switch the bar's responsive
layout, or open a separate popover window. The capsule temporarily covers panel icons; More
remains reachable in that layer and provides Lyrics and Up Next. Covered controls cannot receive
clicks or create duplicate accessibility targets. Restore the original visible controls on close.
Mute remains available through More, a context menu and accessible actions. Volume value is
synchronized across main, full, mini and system-facing presentations.

Every volume slider follows the same audio taper: the gain is the cube of the slider's position,
the rule `volume_gain` in `goosic-shell-support` states. Loudness is heard logarithmically, so a
slider that moved the gain in a straight line was already far too loud half way up. The player
and the saved preference hold the gain; the slider, its spoken percentage and keyboard or wheel
steps work in positions, which is what lets a saved volume open at the same place on every
platform. A drag stays smooth under the pointer: the knob follows the hand, the player hears it
at a bounded rate, and the player's own report of its volume never pulls the knob back while it
is held.

## One player outside the main window (GPUI)

The mini player is one window whose shape follows its size, so nobody has to know the name of a
mode or look for its switch. Drag a corner: under 240 tall it is the small card, above that it is
the cover, and from 860 by 480 it is the cover beside the lyrics, which is the full player in this
window and what to put on a second screen. The changes happen while the corner moves and never
touch playback. A pane opened under the card or the cover does not change which of them it is.

It opens at the size it was left, without the pane, and never larger than the screen has room
for. Until someone sizes it, it opens as the 320-point cover. More offers **Small Card**, **Large
Cover** and **Cover and Lyrics** for the keyboard and for anyone who would rather not drag; the
last opens the window again in the middle of the screen, because grown from a corner part of it
would be off. The large shape has two buttons in its corner, one that fills the screen and one
that goes back to the cover. There is no separate Listening Room.

## Lyrics, queue, full player and mini player

Lyrics and Up Next are secondary listening panes. In the normal shell, the toggles identify
which pane is open and permit closing it. Panels have their own scrolling, a readable heading
and meaningful empty/loading states. Opening a persistent panel changes available page space
once; do not animate every catalog row through a changing width.

The queue identifies its source, count and current track. It supports selection, reordering,
removal and clearing according to the shared model. A row click chooses that queue entry;
rendering the panel must not resolve a new station or replace the queue. Clear and Undo use
real snapshots/revisions. Clear Up Next removes only entries after the current one, preserving
history and playback. Undo remains available for ten seconds and expires on a queue revision
or listening-context change. Clearing invalidates pending radio replies so they cannot refill
the queue. GPUI keeps the deliberate Clear's recommendation suppression in its saved queue
across restart, without changing the global Autoplay preference or restoring Undo/radio state.
Explicitly enabling Autoplay again, undoing the clear, or starting/queuing something new
lifts that suppression. Progress reports do not reorder visible rows.

In GPUI the songs are the page. Up Next opens on the playing song, with what was already heard above
it, and its heading holds only **Clear**, which becomes Undo for as long as that is possible.
Pointing at an upcoming song shows **Play Next** and **Remove from Up Next** in place of its length;
dragging still moves it, and the keyboard finds both in the row's menu. All three GPUI presentations
use the same panel.

Songs the listener moved to the top, or asked to hear next, stay there when shuffle is turned on or
off: only what follows them changes order. A song moved somewhere further down is shuffled with the
rest. The rule is the shared queue engine's, so every shell follows it. It is why there is no
separate mode for keeping songs in place while shuffling.

In the GPUI player presentations, an empty Up Next centers its icon and explanatory text
within the available pane below its own heading. The enclosing inspector or mini/full player
already reserves clearance from transport chrome; the empty state adds no fictitious second
inset and remains readable in the short expanded mini player. Lyrics loading, missing and
failure messages likewise center in their own pane, keeping the existing **Try Again** action
visible and reachable when a lookup fails or finds nothing.

Typing while Up Next is open finds a song in it by title and artist; there is no button for it, and
Space still pauses. **Previous match** and **Next match** scroll to matching entries without
selecting a new song, playing it, or reordering the queue. Two copies of the same song remain
separate matches. The query is local to the panel, is not saved, and clears when the account changes.
Once the playing song is scrolled out of view, a small arrow in the heading points towards it and
returns the panel to that occurrence without starting music or changing the order. It is not shown
while the song is in view or during a search; manual scrolling never enables automatic follow.

On a later row of the queue, **Move to Play Next** brings that exact occurrence
directly behind the playing song. Right-click the row (or press Shift+F10 on the focused
row), then choose the command. It doesn't add a copy, start playback, or change history.
It isn't offered on the current, played or already-next row, or during repeat-one or
end-of-song sleep. A changed queue, playing song or account makes
an open command stale; reopen the row's menu instead.
The queue panel that opened the menu reveals the moved row so keyboard focus stays on
that occurrence even when it moved beyond the visible part of the list.

The queue survives a restart. It comes back positioned on the song the listener was on and
paused: restoring never plays, and the first sound still waits for the listener and the lease. A
queue returns only into the account it was built under, with the guest counted as an account of
its own. If the account read fails, GPUI may still browse anonymously, but it preserves the
checkpoint and does not restore or overwrite it until the identity is confirmed. A new queue the
listener chooses in the meantime supersedes the pending restore, still subject to account changes.
The file's format and rules are shared in `goosic_shell_support::saved_queue`, and the
engine restores through `Command::Restore`. Every shell does this: the GTK shell in
`$XDG_DATA_HOME/goosic/queue.json`, macOS in `Application Support/Goosic/queue.json` and Windows
in `%LOCALAPPDATA%\Goosic\queue.json`. Play on a restored queue starts the song it is on.

In GPUI an **Aa** button in the corner of the lyrics changes their size, where the change can be
seen: Standard, Large, Extra Large, and round to Standard again. It is there only when there are
words. It enlarges only the lyrics, and the size is the same in the side panel, the player window and
the full player. Lines rewrap to the column; changing size does not start playback, resume following
after a manual scroll, or change source timing.

Synced lyrics emphasize the active line and retain context above and below. Autoscroll follows
that line without resetting the entire lyric view on each clock sample; user exploration must
remain usable. Unsynced text is readable as text. Missing lyrics and failed lookup are distinct
states; a Lyrics action remains discoverable and explains unavailability. Seeking to a synced
line is available to keyboard and assistive users as well as through pointer input. During synced playback, contextual
lines use the Music-like soft blur, reduced opacity, subtle scale and viewport edge fades;
the active line stays sharp and prominent. Manual scrolling suspends following and makes
context sharp for exploration. A compact Resume lyrics action appears only while following
is suspended, without permanently displacing the lyric viewport. Choosing a line, or resuming, takes
the column there on the same spring as the next line does; it never jumps, except as the lyrics open.
A line out of sight may be drawn as an empty box, but the box takes exactly the line's place, or the
words shake while one lies at the edge of what is drawn. Keyboard-focused or hovered
lines stay readable, and increased contrast removes blur and edge fades. Unsynced lyrics stay
sharp. Resume does not start another playback session. The active line can use a subtle glow and
lift, while contextual blur increases with distance. Word highlighting requires real timestamps supplied by a source, including LRCLIB Lyricsfile.
Line-only lyrics highlight the whole active line; never estimate singing timing. Reduced motion uses static emphasis. The GPUI
shell offers no local timing import. See [LYRICS_TIMING.md](LYRICS_TIMING.md) for
the timing contract and current native adoption.

Full player is an immersive artwork-led surface with a dark readable treatment, even when the
browser is light. Its backdrop is the cover's own colours at their full depth, never veiled in grey, so a vivid
cover gives a vivid field. The cover has no frame. In GPUI the cover and the controls under it are
one group, in the middle of the window's leading half beside Lyrics or Up Next, and in the middle
of the window with both closed. The complete picture is shown and stays sharp: a portrait keeps its
top and bottom and a video keeps its width. The whole window is one picture made from the cover,
and nothing in it changes where the words begin. Pausing leaves the cover in place.

The shared `immersive` module positions the parts, and GPUI's layout is its `stage`.
The native SwiftUI player still starts its cover at the top leading corner and crops portraits
to a square. The WinUI shell keeps its framed cover until the GPUI shell replaces it.
Lyrics or Queue occupy the trailing column; the queue
there has a heading, a line between songs and a handle at each row's end to show it can be dragged.
On the Mac, Close and mini-player actions are grouped at the top leading edge, and Lyrics/Queue in a
bottom trailing capsule. Top and bottom chrome share material and
appearance. The top capsules are clear glass, as Music's are: a light wash and rim over the
background, never a dark plate. The volume lies under the transport, filled white rather than with the system
accent. In GPUI it has a clear capsule of its own at the top trailing edge, beside the caption
buttons where a system has them there, and the lyrics' text size stands beside the bottom capsule.
The two top capsules are dimmed a little inside, so that their white symbols show on a white cover.
Like and More are clear glass circles to match. Windows, which has no Liquid Glass, draws
the same capsule and circles as a translucent white fill and rim. Full-player lyrics on macOS scale
from 36 to 48 points with window height. Windows uses 48 points. The side panel stays at 25.
Beside the cover the lyrics take the window's full height, passing under the top controls and
fading out gradually toward the bottom edge, with the followed line about a third of the way
down, as Music's do. Native toolbar backing must not create an extra light plate behind dark capsules.
Small individual Like and More actions are circular, side by side after the track metadata;
More opens the playing song's menu. Switching presentation preserves the
same session, track, queue, volume, position and mounted playback host. Choosing a page from
the full player's track name menu, such as Go to Artist, closes the full player before the page opens,
because the page would otherwise load unseen behind it; from the mini player it also brings
the main window back.

The immersive backdrop derives its shapes from the current cached cover. Prepare a small
texture when the immersive player needs new artwork, applying a local warp and blur before
display. Grade the texture to retain saturated midtones and limit highlights behind white
text. Use the same texture at different orientations across the compositor layers so
warm and cool regions can appear in several places. Animate the finished artwork so the soft
colour boundaries travel visibly behind the controls over a few seconds. An off-centre pivot
creates that travel. Size the moving layer for the viewport so its edges stay outside the window
as it turns. Missing or unreadable artwork leaves the dark fallback.

A cover or its colour field may carry into a pending same-profile transition, but an
explicitly failed fetch or decode retires both the old image and its colours immediately.
The surface then falls back to its neutral base. The same failed URL is not fetched on
each drawing or playback tick; an explicit new track request, return to a page or
changed source can retry it. An account/profile transition or blocked session retires
old pixels before requesting any other cover, and a late decode cannot restore the
previous attempt. Reduced motion settles a successful replacement at once.

The artwork and backdrop read as one picture. In GPUI the cover carries on past its own edge the
way Apple's extended wallpapers do. Nobody should be able to say where it ends, so nothing changes
at the edge itself. The detail begins to fade about an eighth of the way in, over a copy of the
cover in the same place that is out of focus, and is gone by the edge. It fades and is not only
blurred, because a title near the edge can then still be read, if faintly. The part that stays sharp
is a squircle and not a square, since straight sides are found at once even in a blur, so lettering
pressed into a corner is what is lost. Past the edge the colours along it flow outwards as heat
would. Nothing in the cover is seen twice: a reflection, or a second and larger copy behind the
first, repeats a face or a word beside itself. Further out the cover's own colours spread over the
rest of the window. They start with those of the nearest side and go back across the cover with
distance, so the far side of the window has the colours of the cover's far side. If at least four
fifths of each of the four borders are nearly black, the whole backdrop stays that dark and still. In
GPUI it is the border's own near-black and not pure black, which would show where the cover ends. A
single dark side or a pair of letterbox bars keeps the colour field.

One song gives way to the next as one picture too. In GPUI the last cover draws back a little while
the next comes from slightly closer and settles, each on its own colours, and at every moment of the
change neither has an edge. The colours quicken as they change and take a few seconds to calm down.
The name goes up out of its place as the next rises into it, with the artist just behind. Songs skipped
quickly do not cut a change short: the cover on its way in arrives, faster, and only the last one
asked for follows it. With reduced motion the next song is simply there.

An album's or a playlist's page has the same cover without an edge, over the same colours, still
instead of drifting. The shade there is deeper than the full player's, because the words are small and
many, and it too lies over the cover and the colours as one. All of it goes up with the page.

White words have to be readable on this, and the darkening that takes is one shade over the cover
and its colours together. It is never a darker area behind the words. The shade begins well inside
the cover, takes nearly half the window to come in, and is as strong as the cover's lightest large
parts need, so a dark cover has none. It comes in the same way towards the controls.
The GPUI shell draws this field with `artwork_field` in `goosic-shell-support` at up to
30 frames per second during playback. The native SwiftUI player mirrors the edges once per
cover and moves the colours beneath them.

Stop decorative animation when the player is hidden or minimised, or when the effective motion preference suppresses it.
While playback is paused the backdrop holds still where it is, and
carries on from the same place on resume: a paused player draws nothing on a clock. The drift is
slow and the texture soft, so macOS asks Core Animation for at most 30 frames a second for it,
which looks the same and composites the window a quarter as often on a 120 Hz display; the
lyrics and every other animation keep the display's full rate. Windows' compositor takes no
such request and draws the drift at the display's rate.
The still image must keep lyrics and controls readable. During the full-player entrance, use the
main screen's already-rendered background, including its plain base when artwork is turned off
or unavailable. Prepare and start the immersive backdrop only after the entrance finishes, and
keep the main background visible until the new texture is ready. With motion off, the player
can prepare its still backdrop as soon as it opens. Browsing alone does not prepare this texture.

Before shipping, compare the old and new backdrop on macOS and Windows using the same square
cover, wide video thumbnail and window sizes. Check CPU, GPU, resident memory, and player
opening smoothness. Include a track change with the player closed and check that decorative
animation stops after minimising or turning on Reduce Motion, and that pausing holds the
backdrop where it is and resuming carries on without a jump.

The Mac app's mini player is Music's mini player: a small card that floats above other windows, 320 points
wide and 154 tall at rest. It is not the full player squeezed down, and it has no title band and
no "Back to Goosic" button. The top of the card shows a 40-point cover with the title and the
"Artist — Album" line beside it; below them sit a thin timeline with elapsed and remaining times,
then shuffle, previous, play or pause, next and repeat, the same five buttons the player bar has.
The window's own material is the background, so the card takes the desktop behind it.

Pointing at the card crossfades the title away and brings out the controls in its place: More in
a glass circle, and a glass capsule with Lyrics, Up Next and Volume. Leaving the card puts the
title back after about a third of a second, so a pointer passing over the edge does not flicker
it. Keyboard focus and VoiceOver reveal the controls too, because hover is not something they
can do. Volume turns the capsule into a slider and a mute button in place, growing from the
speaker's side, so nothing else in the card moves; leaving the card or Escape turns it back.
Lyrics or Up Next grows the window downward from its top edge, in about a third of a second, to
show that pane beneath the transport, and the pressed button is filled; pressing it again shrinks
the card back, and pressing the other swaps the pane without changing the window's size or
position. A height the person dragged it to is remembered for the next time it opens.
Before accepting the pane swap on a native desktop, drag the expanded card down to 320 by
360 points and up to 420 by 680, then switch Lyrics and Up Next in both directions, also with
Reduce Motion on. Neither switch may reposition the window or reset the chosen height.
The transport and panel then need to remain usable at the short height.

Show in Goosic in More returns to the full player in the main window. The cover does the same
from the keyboard; a pointer never reaches it, because pointing at the card brings More out in
its place. With reduced motion the crossfades and the resize happen at once.

macOS hides the traffic lights at rest and shows them with the controls, at the leading edge, and
More and the capsule sit at the trailing edge, as Music has them. Windows keeps its caption
buttons, which it draws at the trailing edge and does not let an app hide, so More and the capsule
sit at the leading edge there instead. Goosic has no AirPlay button and no artwork header in the
More menu, so both are left out of Music's design.

Always-on-top behavior is a native capability, not a recreated fake titlebar. Window close,
tray/background and explicit quit follow documented platform preferences; presentation changes
must not accidentally stop or restart playback. The account menu ends with Settings on every
system and never holds Quit: next to Settings it was pressed by mistake and ended the music. Quit is
in the menu bar on macOS, and in the tray menu and Settings on Windows and Linux.

## Settings, feedback and loading

**Share my taste** on Liked Music and History opens the Taste Card, next to the music it is made
from and only while there is some; Settings has no row for it. It is a private session-only draft
that fills itself, so what opens is a finished card. The card is the largest thing in the dialog and
is redrawn as picks change, so there is no separate preview step. Wide windows put it beside the
picks it is made from; narrow ones put it above them, with its actions at its side, and nothing is
left out. **Copy Image** is the prominent button, with Save Image and Copy Text under it. Goosic posts
nothing anywhere and says so there. On Linux GPUI's clipboard offers other apps nothing but text, so
Save Image is the prominent button and Copy Image is left out rather than failing.

The card is made from the active account's own Liked Music and History, read afresh as the dialog
opens. YouTube Music gives neither how often something was played nor when, only the newest likes
and what was played lately, so the card never says "most played" or "favourite". It is filled to
six of its eight places: up to two artists with several songs who come up most across both lists,
then songs that are in both, then the newest likes, then what was only played. Each artist gets
one song before any gets a second, a song comes once however many ids it has, and music videos
come after songs. The dialog says which lists the card was made from. If one fails or takes three
seconds longer than the other, the card is filled from the one there is; a late list adds to what
can be swapped in and never rearranges a card already on screen.

Pressing the picture of a pick Goosic found swaps it, which the picture shows under the pointer and
under keyboard focus and a line above the list says. It puts the next of their music in its place, an artist for an
artist, and comes round to the first again. Add Another brings the next pick. Adding by link is the
second way: a public YouTube Music song or artist reference with the listener's own words, open at
once only when there is no music to fill the card from. A guest, an empty library and a failed read
each say what is the matter, and a failed read offers Try Again. Everything works from the
keyboard: Return in the link moves to the words, and Return in the words adds the pick.

The image is a 4:5 portrait led by one photograph. It shows the artist of the first pick, or
whoever's song that is, edge to edge at the top, and going down it blurs and darkens into the colour
of its own lower part, where the words are. The first pick is large; the rest follow small and in
order, each song with whose it is beside it in a quieter tone, or beneath where there is no room.
Only the Goosic name and "My Taste Card" are added. It has no numbers, boxes or rules, and every
word is always shown whole. The list beside it carries the same pictures small, round for an artist
and square for a song, with a quiet glyph where there is none.

The photograph is the one on the artist's public page, read as that page is and through the same
artwork rules. The square portrait is preferred. A wide one is asked for as a square, and what
still comes wide is cut round its busiest part. One too small to stay sharp gives only its colours.
Whatever the photograph, what lies behind the words is held dark enough for white text at 4.5:1 or
better, the quiet words included. While it is on its way, when there is none and when it can't be
read, the words stand on a soft field of colour made from the picks' own words, so the card is
complete from the start and the same picks always give the same field. A photograph that failed is
asked for once more. Goosic's bundled faces draw the words, so Latin text is identical on every
system. The card is content, like artwork; the dialog around it keeps the neutral palette.

The card moves as one piece of work with the list beside it. While the music is read, a soft
neutral light passes slowly over the empty card and over quiet marks where the picks will be, which
also hold the dialog at its size. When the picks are known the colours open from among the words, and
the picks rise into place one after another, on the card and in the list in the same step. The
photograph comes up through the colours a little close and settles back into place. A swap crosses
only the words that changed, picks that move slide, and one photograph gives way to the next; every
change turns from where things are, so quick ones neither jump nor queue. The colours stir a little
after each change and lie still again within seven seconds. Then nothing is drawn again, and what
shows is the saved picture's own pixels made smaller, which is always a still. Save and Copy answer
on the button itself with a check, only once the file is written or the text is on the clipboard.
Performance mode leaves out the passing light and the stirring; under reduced motion every change is
in place at once.

What was read stays in memory for as long as the dialog is open. Names, canonical references and
that one public photograph go on the card: no dates, order of listening or account identifiers. The
text form shows exactly what Copy Text places on the clipboard, links included. The image holds just
the names and the photograph, and Save Image creates a new file in a location the listener selects.
Changing the picks makes the old image unavailable until the new one is drawn, and that or a change
of scope also invalidates an open file chooser. An existing file is never replaced. Goosic does not
upload either form or create a social profile, and does not check that a link is public. Saved files
stay where placed. The system clipboard may retain or sync copied text; Goosic does not clear or
revoke those copies. Closing the dialog, losing the known account scope or changing profiles
discards only the in-app draft and the lists it came from.

Changes apply as they are made and are saved by the shared model, so there is no Cancel or OK
behind which an edit could be lost. On macOS, Settings lives in its own window, apart from the
main window, so changing one never takes the user away from what is playing. It is the standard
Settings window, reached with ⌘, and from the account menu: a toolbar of tabs
(General, Playback, Accounts, Advanced) over right-aligned group labels with checkboxes and
pop-up menus, as Music's is, with neutral checkmarks.

On Windows, Settings is laid out as Apple Music for Windows lays it out, in the manner of the
Windows 11 Settings app: an index of full-width category cards (Account, General, Playback,
Windows, Updates, Advanced), each with an icon, a one-line description and a chevron, and each
opening its own page of setting cards. The title is a breadcrumb, "Settings › General", and
clicking "Settings" in it, or Back, returns to the categories; opening Settings from navigation
always lands on them. Cards brighten on hover and press with Windows' 83 ms fill fade, and a
category page slides in from the side it comes from, which the motion settings above disable.

Settings use readable groups with a label, concise explanation and native control.
Organize by connection/updates, playback, appearance or startup behavior, integrations,
advanced diagnostics and accounts as appropriate to actual capability. Do not distribute a
platform-only setting to another shell as a dead control. Shared settings such as autoplay,
shuffle, artwork background, explicit filtering, theme and reduced motion keep the same meaning.
On Air is an explicitly enabled, session-only exception to saved settings. Under Sharing, the
listener can copy the fixed local text-file path for a reader such as OBS. Its preview reports
what was actually written: only title and artist on one line, never artwork, lyrics, audio or
account data. Pausing, advertisements and buffering clear it, and switching accounts disables it.
File errors remain visible; a hard crash can leave stale text until the next launch.

Defaults, current values and persistence follow the shared model. Settings groups belong to
the content layer: use native grouped backgrounds or standard materials rather than applying
Liquid Glass to entire cards of explanatory text.

Initial loading uses geometry-matched skeletons. Refresh can keep valid cached content visible
with an honest stale/retry message. Authentication expiry is handled separately from a generic
network failure. Empty results, offline service, unavailable lyrics and unsupported features
have short specific messages and an actionable recovery where one exists. Do not expose raw
WebView errors, protocol codes, bridge tokens or stack traces in normal product flows; technical
detail belongs in Debug Mode and safe logs.

Notices float above the player, centred over it rather than over the window, without covering its controls. In GPUI's full player they stand at the window's foot, under the controls. A song with no line under its title keeps the row's height and stands its title in the middle. Important errors and expiring
sessions are perceivable without relying on a disappearing animation. Do not show success
before a confirmed mutation, turn an advertisement into an unexplained playback failure, or
use saved content to imply a successful refresh.

## Accessibility, motion and performance

The November 2 Apple Music video is a motion reference for page fades,
sidebar hover/selection feedback and native account-menu opening
and closing. Adapt those effects to existing Goosic destinations and controls; the clip does
not request new settings pages, Apple account actions or a different player placement. Added
motion excludes album artwork. Navigation and selection remain usable while effects run,
and system/app reduced motion and Efficiency mode disable added transitions.

The 03:15:05 recording is the corrected motion authority, inspected as 71 uncropped frames at
30 fps. The selected sidebar indicator stretches toward the destination, then its trailing
edge catches up and contracts; it is not a fixed-height line translating between tabs. A
segmented picker is different: its lift slides to the chosen segment in one piece on a short,
lightly sprung curve (340 ms), as the Mac's own picker does, and the words brighten with it. The
library's lists change under that picker without a page entrance: the new list starts at 35%
opacity, never from nothing, and settles over 280 ms with a 10-point rise. The
observed transition occupies about 0.47–0.80 seconds. The page title remains stationary while
section headings and individual content items rise and become visible, with smaller starting
offsets for headings than for cards and rows. The content entrance occupies roughly
0.80–1.03 seconds. Windows uses about 22 logical pixels for section headings and 44 for items,
with a 240 ms decelerating arrival, driven by actual view arrival rather than a delayed page-wide
fade or fabricated loading sequence. Rapid selection changes retarget the same indicator.
Skeletons appear only while the page has no content, including during cached or partial
refreshes; they must not remain above already loaded shelves. Independent artwork arrival
effects remain excluded. Reduced motion uses immediate final geometry and full opacity.

Feed navigation prepares the destination before replacing the current canvas. Commit one
complete response and run the arrival once; do not first animate cached shelves and then
clear/recreate them when a refresh completes. The current feed remains usable while fetching.
Newer navigation or an account change invalidates an earlier pending response. Failures have
an honest destination error/retry state instead of replaying the entrance or leaving a skeleton.

Every icon action has a meaningful accessible name, suitable native hit target and keyboard
path. Single-selection controls expose their selection; disabled actions reflect actual
availability. Focus is distinct from selection, visible but restrained, and dismissible where
appropriate. The timeline must not retain a large stuck blue outline. Escape and completed
pointer interaction clear its temporary focus cue. Typing into a field must not trigger
transport shortcuts. Use the platform's standard modifiers and native text editing behavior. On closing a question, restore keyboard focus to its
opener (the underlying trigger for a menu choice) only while that control is still rendered in the
same window and main/full-player face. Otherwise focus the visible window's own keyboard target;
never put focus into a second window. Verify this by keyboard on each native desktop, including a
replaced/removed opener and a face change while the dialog is open.
High contrast, reduced transparency, larger text and keyboard-only use are acceptance cases,
not reasons to omit the shared control hierarchy.

Play/Pause changes through native symbol replacement where available, with a modest equivalent
state transition on other systems. Other player controls share press/state feedback. Typical
current macOS control transitions are about 180–280 ms; native timing can adapt. Apply the most
restrictive request from system Reduce Motion and the app preference. Efficiency modes may
suppress decorative motion too. Do not animate layout on playback ticks or resize the whole
page for a small glyph transition. The macOS full player slides up from the bottom edge
as one surface, artwork included, over 300 ms with an ease-in-out curve. The stationary
viewport extends under the title bar so that crossing its edge never resizes the moving
artwork or rewraps the text. The native toolbar switches on animation completion. Reduced
Motion skips the slide.

Fetch, artwork decoding, palette sampling and blur must not block the UI thread. Use bounded
work queues, cached/downsampled artwork and targeted view invalidation. Avoid a whole-shell
refresh for every downloaded image or clock tick. Keep content lazy where it is long. Idle
catalog surfaces may release resources when safe; the active playback host and authority lease
must survive UI navigation, resizing, overlays and presentation switches. Fewer web processes
is not a justification to destroy an authenticated profile or a playing renderer.

## Native adaptation and evidence

This table is for the native apps. The GPUI shell's answers to the same rows follow it.

| Shared requirement | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Shell and window | SwiftUI/AppKit; native titlebar/split view | WinUI; native window integration | GTK 4; native desktop decorations, without libadwaita |
| Selection control | Native segmented picker | Native single-selection control | Linked native selection group |
| Floating chrome | Liquid Glass / native material | Supported Acrylic/Mica and theme fallback | Native theme with translucent/solid fallback |
| Icon vocabulary | SF Symbols | Native Windows icons | Native symbolic icon theme |
| Motion | Symbol/content transitions | Native/compositor state transitions | Native widget transitions where supported |
| Accessible behavior | Native accessibility semantics | UI Automation semantics | GTK accessibility semantics |

GTK must resolve the symbols for essential actions before building the shell. If the active
desktop icon theme lacks those symbols, use the Flatpak runtime's complete Adwaita symbolic
set for this application so Lyrics, Like and Explore remain recognizable. The native widget
theme, text scaling and appearance preferences still govern controls. A missing-image symbol
is not an acceptable fallback for an available action. The Linux alpha's diagnosed lookup
failures and correction are recorded in [LINUX_SHELL.md](LINUX_SHELL.md#linux-alpha-diagnostics-icons-lyrics-and-seeking).

These are implementation seams, not permission to change product composition or action meaning.
A platform without blur still has a floating capsule; a platform without SF Symbols still has
Play/Pause in the same role. Never reintroduce SwiftCrossUI or a view runtime shared with the
Mac to obtain parity. Shared rules belong in Rust/protocol contracts, and each native shell
renders them.

### The GPUI shell

On 2026-12-20 the owner chose one shell for Windows and Linux: `apps/goosic-gpui`, in Rust on
GPUI, with its glass drawn by SparkGlass ([GPUI_SHELL_PLAN.md](GPUI_SHELL_PLAN.md)). It replaces
the WinUI shell at full parity, and the GTK shell. On 2026-12-21 the owner made it the Mac's next
app too, which ends the rule above against a view runtime shared with the Mac: what the Mac keeps
is its own system behaviour, not its own screens. There it has AppKit's glass on macOS 26, a menu
bar, the Mac's keys and window buttons, Now Playing, and a window that closes without stopping the
music. The SwiftUI app stays the design reference, and stays the stable channel's Mac app until the
GPUI shell reaches parity; the betas ship the GPUI shell on every system. For the GPUI shell, the
table above reads:

- **Shell and window:** a GPUI window with no title bar of the system's. The page and the sidebar
  run up to the top edge, and a 52-point band there moves the window. The shell draws Minimize,
  Maximize and Close at the trailing corner on Windows, and on a Linux desktop that leaves the
  frame to the application, where it also draws the edges to resize by.
  What scrolls under the band has faded out before it reaches the buttons there, whatever the page
  stands on: its plain colour, the song's artwork, a photo, or an album's or artist's own colours.
- **Preview Windows:** in debug mode, Settings on the Mac offers a switch that draws and works the
  shell as on Windows, at once and without a restart: SparkGlass and its slider, AG Pro, the Control
  keys and how they are written, Goosic's own Minimize, Maximize and Close, and the places that
  follow from them. It is for finding faults in the shared shell early. The menu bar, the keys that
  edit text, media controls, sign-in, the tray and the graphics driver stay the Mac's, so it does not replace a
  check on Windows. Turning debug mode off ends it. What asks which system's ways to follow asks
  `goosic_gpui_kit::system::mac`; only what calls a system's API asks for the system itself.
- **Floating chrome:** AppKit's Liquid Glass on macOS 26 and later, unless a glass style of iOS 26 is
  chosen, and SparkGlass presets elsewhere,
  drawn as a solid surface under reduced transparency. Only what floats over the page is glass. A
  button that scrolls with the page is a translucent fill with a hairline, whatever its width and
  whichever of the two draws the glass. AppKit's stands between layers of the window, and with some
  of it in the page the player's changed layers as songs passed beneath it, was put up anew each time
  and flickered; SparkGlass has no such fault, and follows so that a page looks the same on every
  system. SparkGlass follows AppKit's glass at every position of the Liquid Glass slider, in light,
  dark and increased contrast; what it looks like is changed in the SparkGlass repository, never
  here. In a window that is not the active one the light goes off the glass and a thin dark outline
  is left, at once and without a fade, as AppKit's does. A menu with a window of its own and the
  mini player it belongs to keep their light together. The sidebar does not change yet. The button that appears on a cover under the pointer is white on a dark disc in either
  theme, because that fill cannot be seen on every cover.
- **Icons:** one set for every system, drawn for Goosic after the vocabulary the Mac takes from
  SF Symbols, which may not be shipped off Apple's platforms.
- **Motion:** the kit's named motions (`Motion` in `tokens.rs`). They follow Apple's
  [Animate with springs](https://developer.apple.com/videos/play/wwdc2023/10158/). Whatever moves or
  changes size is on a spring, described by how long it takes and how much it bounces, because a spring
  is the only curve that never breaks off its speed. It sets off from rest and comes to rest slowly.
  Interrupted, as when a menu is closed while it opens, a shelf's arrow is pressed twice or the next
  lyric line comes early, it goes on at the speed it had (`Course`), so nothing halts and starts again.
  What waits its turn, such as a lyric row, goes on with what it was doing until then. A spring does not
  bounce unless that says something: 0 for pages, panels, markers and closing, 0.15 for what should
  feel brisk, up to 0.3 for what is thrown or lands, and never more. Only light and colour that cross
  once, such as the backdrop and the glint, ease in and out. The springs' durations here stand in for
  the Mac's curves named above at the same pace; a spring is given as its period, so its number differs.
  Page sections rise into place, the sidebar's and the segmented controls' markers travel,
  panels, menus, dialogs and notices enter and leave, controls light and give under a press, and the
  lyrics follow the Mac's per-row spring. The way back is one drop of the player's glass
  (`return_menu.rs`). It stretches the player's end, is held by a neck that thins, and snaps free.
  Opening, it moves as iOS's own buttons do when they open into a menu, measured frame by frame. It
  swells, leaves the player on another neck, and grows both ways as it rises, round
  until it lands. It arrives a little high and a tenth too large and settles once, glass and rows as
  one piece. Closing, the rows go first. At rest the two are apart. The player paints both
  (`GlassJoin`), because two glasses drawn apart cannot run into each other. It paints them as one
  only while they touch or a neck holds them. The larger a glass is the more it softens and tints
  what lies beneath it, so one glass made of both would change the player for as long as its menu
  was open. Apart, each has the material of its own size. macOS makes that change in one step
  rather than by degrees, so the menu has to let go while it is small, or the player is seen to
  change with it. Its foot therefore rises on a path of its own, whatever the height of the menu,
  and the neck thins and breaks by itself at well under that size. It is never cut. How strongly joined glass
  bends what lies beneath it follows its thinnest part, so the drop is never thinner than the player
  while they are one: drawing itself in made everything seen through the player jump. The player must
  look the same in every frame of the opening and the closing. A light runs once
  around its rim when it arrives, is pointed at or opens. Its name comes up above it, clear of the
  player's buttons. Everything else that opens is the same liquid (`unfold.rs`). A menu comes
  out of what it belongs to (`origin.rs`) in one blend from the one to the other, never in stages. Its glass begins as the
  artwork of the card or the row that was pressed, wherever on it that was: in exactly that shape and
  carrying that very picture. Its place, its size, how round it is and all it holds are then always the
  same part of the way to the menu. The picture dissolves early, before the rows can be read, as the words, icons, faces and ticks come up
  through it, small and soft at first and always as large in the glass as they will be in the menu, so
  that none is ever cut off. A button or, as on an album's numbered rows, the pointer has no picture to
  begin as, and there the glass grows out of next to nothing. A new control that opens a menu marks
  its `Origin`. The glass itself is never faded: short of opaque, AppKit's does not blur, and it would
  pop as it got there. It runs a little past its place once and settles. The rows themselves are laid
  out from the first frame, so the pointer and the keyboard never wait. Closed, it goes the same way
  back into the artwork or the button, as a picture that takes no press. The rail and the panel it expands into are one
  piece of glass: collapsing, the panel gathers into the capsule, and expanding, the capsule spreads
  into the panel. What a docked sidebar takes from the page still moves without a swing. A
  closing menu asks, at every frame, whether what it came out of is still drawn. If it is, the menu folds
  into it wherever it is by then, even if the page has scrolled. If it is gone, covered, half out of
  sight or shows another picture, for whatever reason, the menu lets go of the picture and folds into
  nothing where it was opened. No kind of page or choice is named for this, so a new one needs nothing.
  Dialogs, Quick Search, the recent searches and notices are glass that grows in the same way
  (`Opening` in `overlay.rs`): a dialog out of the press that asked for it, or out of its own middle
  when it comes by itself, Quick Search out of its field, a notice out of the player. What they hold
  comes up as the glass grows, and is never seen past its edge. What closes is seen leaving, but it is
  out of the way at once: presses go through it and it holds no keyboard. A floating side panel comes in on
  a spring of the same family. A row of Up Next that is moved slides to its new place, a row's fill and its buttons light and dim
  under the pointer instead of switching, and tooltips fade in. The mini player's menu has a window of
  its own, and folds away before that window closes where the window leaves room round it; where the
  window itself is the menu's surface, as on Windows, it closes at once. No system bends an app's own drawing in
  its glass, so what moving glass holds is bent, softened and faded towards its edge by the kit, the same on all three (`lens.rs`). Text
  cannot be blurred here, so a distant lyric line is drawn a few times around its place to soften
  it, and the sung line's glow is made the same way; each word lifts and a held word's letters swell
  and glow in turn, as on the Mac (`lyrics_motion`). The column fades towards its ends a line at a
  time. The full player's artwork moves only while its song plays in the active window. Nothing asks
  for a frame once it has settled, and reduced motion settles at once.
- **Performance mode:** a three-option segmented control (`Auto`, `Off`, `On`) in Settings › General on every system, defaulting to `Auto` (follows the system Low Power Mode on macOS; active on battery, off on AC or desktop machines without a battery on Windows/Linux). Glass becomes a plain tint of the solid surface's colour that lets a little through (97 percent opaque; 60 for a round control or a control over artwork), with the same shape and hairline and no blur, lens or shadow. Lyrics keep their shading and the light that crosses the sung line, in half as many steps, and go without the softening and the glow. The full player's colours hold still. While Performance mode is active, the `Liquid Glass` slider is hidden from Settings › General. On macOS the `Reduce transparency` switch remains editable, so its separate accessibility preference survives changes in system Low Power Mode; on Windows/Linux it remains hidden when Performance mode is active (system-level Reduce Transparency still applies). Layout, controls and page motion do not change; Reduce Motion is a separate choice. It takes over WinUI's Efficiency mode, whose setting is brought over on the first start.
- **Reduce transparency:** replaces glass with solid surfaces for readability. While active (either by the app switch or the system setting), the `Liquid Glass` slider is hidden from Settings › General.
- **Graphics:** on computers with more than one physical GPU, Settings › General offers a segmented control with `Auto` (prefers discrete graphics while plugged in and integrated graphics on battery, falling back safely if a surface cannot be configured) followed by each detected hardware GPU. It is hidden on single-GPU machines and on Apple Silicon Macs, which keep the renderer’s platform default without a separate adapter discovery scan. GPU choice takes effect on restart; changing power sources does not switch the running renderer.
- **Scrolling and touch:** a wheel or trackpad moves only the axis it is scrolled along, so moving
  down a page never slides a shelf. Past an end the content stretches and springs back as an
  `NSScrollView`'s does, at the numbers measured from one on macOS 27.3: fingers pull it a fourteenth
  of the way they go, a fling carries on over the end by its speed and comes back within about half a
  second, and what is left of that fling does nothing more. The notches of a mouse wheel stop at the
  end, and a page that fits its window does not stretch. With Reduce
  Motion on, from the system or the app, nothing stretches and a bounce under way ends. A cover's
  colours go with the page. On a touchscreen a finger scrolls and drags sliders, and a long press
  opens the menu a right click does.
- **Pointer:** it stays an arrow over buttons, rows, cards and links, as in the Mac's own apps. Only
  text that can be edited and the window's edges change it.
- **Buttons over a cover:** a nearly solid disc in the appearance's own shade, without a rim, as the
  Mac's regular material looks there. The cover barely shows through it.
- **Accessibility:** AccessKit, which reaches UI Automation and AT-SPI.

The owner decided on 2026-12-20 that this shell takes the Mac's design whole: an earlier build that
mixed Windows' sizes and rows with the Mac's page read as neither. The SwiftUI shell is therefore
the reference for every size, and where this document or the WinUI shell differs, the Mac's value
wins. One thing is kept from Windows by the same decision, because the Mac's window never gets that
small: that the sidebar gives way to icons in a narrow window. How those look is the Mac's.

- **Type:** the Mac's styles. Page title 30 bold, shelf title 15 semibold, body and row titles 13,
  secondary row text 12, card titles 11, captions and card subtitles 10. Lines are 1.2 times the
  size, rounded up, which is what makes a page land where the Mac's does.
- **Expanded sidebar:** 212 wide at every window width. Entries are 32 high with a 6-point rounded
  selection fill and no marker, under 11-point headings. The account sits below a line across the
  whole panel, and its menu leads to Settings, which is not an entry. The one addition to the Mac's
  is a button level with the window's own that collapses the sidebar to the rail.
- **Rail:** below 1,008 points of window width the sidebar gives way as Windows' does, but the owner
  asked on December 21, 2026 for it to look like the Mac. It is a capsule of the player's glass, 52
  wide and no taller than its icons, with round 36-point entries whose fill marks the page; there is
  no brand letter, no leading marker and no Settings, which is in the account's menu. The account is
  a glass circle at the foot of the window. The button that expands the rail stands beside the
  window's own buttons on the Mac, and at the same height over the rail on Windows and Linux. It
  expands as a temporary overlay, the Mac's list on a floating panel.
- **Artist pages:** the picture runs under the rail to the window's edge. Only a docked sidebar, a
  column of its own, begins it further in.
- **Sidebar material:** regular glass, the same as the player's, square and without a shadow where
  the sidebar is docked. The SwiftUI shell's sidebar is that glass, and the owner asked on December
  30, 2026 for this one to match it: it follows the Liquid Glass setting, so towards clear a cover is
  still made out beneath it and towards tinted it is only soft colour. An earlier build asked AppKit
  for the glass of a split view's sidebar, which ignores that setting. The side panel is the same.
  AppKit draws it on macOS and SparkGlass elsewhere. Beside an album, a playlist or an artist the
  docked sidebar carries the page's own colours over it.
- **Search:** the Mac's page, with the field and the category picker floating over the results. Off
  the Mac they start below the title band, where the window's own buttons are. Songs are a list down
  the page, as on the Mac. The albums, artists or playlists of a chosen category are a grid, which
  the Mac draws as one sideways shelf: the results go on for as long as they are scrolled, and a
  page that never grew taller would keep asking for more by itself.
- **Lyrics and Up Next:** the Mac's 320-point inspector on the sidebar's material, flush with the
  trailing edge, with the switch between the two at its top. The page and the player make room for
  it. Below 820 points of window width it floats over the page instead and stops above the player,
  whose buttons close it.
- **Full player:** dark in either appearance. GPUI cannot mask a picture, so the cover and the
  margin it carries on into are drawn into a copy of it once for each song. The colours beyond are
  the field behind that copy, and both follow the same rule in `artwork_field`, so they meet without
  a line. The shade over both is a third small picture from the same module. It is made again only
  when the window, the song or the open panel changes. The colours drift slowly in place, more the
  further they are from the cover, and keep still with reduced motion. The lyrics are white with a
  little of the cover's colour, and plain white with increased contrast. Below 860 points of window width
  the lyrics take the cover's place instead of standing beside it. Escape, the cover or the arrow
  leaves it.
- **Mini player, small card:** the Mac's 320 by 154 card in a window of its own that keeps above the others.
  Pointing at it swaps the song's name for its controls, and Lyrics or Up Next opens under it.
  The card is see-through. Where the desktop behind it is blurred (macOS, Windows, and KDE Plasma on
  Wayland) a dark or light tint covers 0.58 of it. Other Linux desktops with a compositor cannot
  blur for an app, so the tint is 0.8 there, which keeps a busy desktop from fighting the text.
  With increased contrast it is 0.92. The window is solid with Reduce transparency or Performance
  mode on, and where the desktop cannot show through at all. The title keeps a contrast of 4.5,
  and the smaller grey text 3, over white and over black, and a test holds that. The window buttons
  come out with the controls and are each system's own. macOS shows its three at the leading edge.
  Windows and Linux have the main window's Minimize and Close in the top trailing corner, so More
  and the capsule stand at the leading edge there, with Volume first in the capsule. A Linux
  desktop that frames the window itself keeps its own buttons.
- **Mini player's More menu:** it has a window of its own, so it can reach past the mini player's
  edge, and it is the only panel there: nothing outlines the space round it. Drawn glass bends what
  is beneath it in the same window, so this menu has to be given the desktop. macOS 26 and later give
  it AppKit's Liquid Glass. On Windows it is SparkGlass, as every other menu is, over a picture of
  the screen taken as the menu opens. The picture stays in memory, is never written or sent, and is
  let go of when the menu closes, so what moves beneath the menu stands still in its glass. Where
  the picture cannot be had, and on older macOS and KDE Plasma on Wayland, the system blurs the
  desktop under the same tint as the small card. In both the window is exactly the menu's size, with
  the system's own corner and shadow. Other Linux desktops with a compositor cannot blur, so the
  menu is nearly solid there. It is solid with Reduce transparency or Performance mode on. The mini
  player shows no tooltips while its menu is open.
- **Mini player, large artwork:** how the mini player first opens, and what it is between the
  card and the full player's shape; see "One player outside the main window". At rest the
  window is the cover alone, 320 by 320 until it is sized. Pointing at it melts the cover's foot out of focus under
  the title, timeline and transport, and Goosic's moving artwork colours come up over it, as in the
  full player. The melted parts are held to a light of 112 of 255, whatever the cover, so white
  words and buttons can be read on them. Lyrics and Up Next open under the cover, on the same
  colours with no edge between, and Up Next begins with its Autoplay switch. The buttons are
  glass over the artwork on every system: AppKit's on macOS 26 and later, SparkGlass elsewhere.
  On the see-through card only AppKit's can be, because SparkGlass cannot bend the desktop, so the
  others have a tint there. Reduce transparency and Performance mode apply to both forms.
- **Mini player, volume:** the speaker shows the slider and hides it. It never mutes; only the
  slider, the keyboard and the menu's Mute change the sound.
- **Mini player, menu:** More and a right click open the menu in a window of its own, which may
  reach past the player's edges and stays on the screen. Escape, a press elsewhere, or leaving
  Goosic closes it. Where a desktop gives it no such window it opens inside the player. On Windows
  its glass follows the desktop beneath it while it is open. The pictures stay in memory and go with
  the menu. The menu stays in ordinary screenshots, but a recorder that uses Desktop Duplication
  does not see it.
- **Artwork behind the page:** the playing song's cover, blurred, under the page's own colour. In
  the dark that colour lies over it at 0.55, the Mac's value. In the light it is 0.78, because the
  Mac's text there is vibrant and this shell's is not, and grey text on a dark cover at 0.55 could
  not be read.
- **Settings:** a page in the window, where the Mac has a window of its own. Its entry is in the
  account's menu.
- **What's New and Changelog:** packaged builds open What's New once per version when the main
  window is ready, recording it as seen only after the dialog opens. What's New stays about the
  running build. The full Changelog (Settings → General → Changelog) opens on the newest stable
  release within the active channel's filter. Opening it from What's New keeps that issue if
  visible. One sheet holds a version index and one readable, scrollable release, not a stack
  of every release. All / Stable / Experimental remain available. A release stands on its own
  colours, over the whole sheet and dark enough everywhere for white words, whatever the window's
  appearance; nothing behind the sheet shows through it. There are no dividers, boxes or numbers. A
  stable release opens with a wide picture whose head and foot run into the page, as an artist's
  does, then its version, its own first line in large centred type, and its changes in one column:
  title, the line that says what it means for the listener, then the paragraph. A remark
  without such a line, as on what is still unchecked, keeps its place in smaller type. The picture shows what the
  release was about, from that release, with no real song or account in it; without one the page
  takes the icon's colours. Experimental builds keep their complete notes at one size over the same
  colours, with no picture. Releases cross-fade when another is chosen, and at once with reduced
  motion. The picture leaves with the scroll and fades, and the words pass under a bar of the sheet's
  own colours. At narrow widths the version index becomes a horizontal strip.
  Tab stays in the sheet; arrows select a version and the reader accepts page and arrow keys.
- **Christmas greeting:** Goosic says Merry Christmas over the whole window, once a year, from
  December 24 to 31 by the listener's own calendar (`christmas` in `goosic-shell-support`). It opens
  as the window does, or as it is come back to, and only when no dialog, menu or full player is open;
  what is open is let finish, so it follows What's New and never lies over it. Music goes on beneath
  it. Escape, Return or its one button ends it. Afterwards Settings › General offers it again until
  Twelfth Night, and in debug mode on any day. The notes of the release that brought it offer it too,
  with a View Greeting button under that change in What's New and in the Changelog, on any day; the
  notes come back as they were left. A line of `<!-- show: christmas -->` in the notes puts the
  button there. The scene is night in either appearance, as the full
  player is: a bauble in the icon's blue with its play mark, on a frosted bough hung from the window's
  top edge, with snow and lights that swell slowly and never blink. The words stand below the baubles
  at every window size, at the app's own type and never a decorative one, and no light lies behind
  them. Snow and lights hold still under reduced motion, in Performance mode and while another window
  is active, and nothing under the greeting is drawn while it is up. The picture is Goosic's own;
  `tools/christmas-artwork` makes it.
- **Liquid Glass slider:** the player, buttons and menus follow the same setting as macOS, clear to
  tinted, and the middle is the default. It is not a plain opacity: towards clear it lets more
  sharp detail through, and towards tinted it darkens in dark mode and lightens in light mode. The
  curve was measured from macOS 27.3 at five positions. Until it is moved in Settings, a Mac's own
  value is followed, and elsewhere the middle.
- **Glass style:** Settings › General offers the glass of iOS 27, which is the default, and the two of
  iOS 26, Clear and Tinted (the owner, December 30, 2026). Those are lit from the top left corner and
  the one opposite, have no dark outline and no slider, which is hidden while one is chosen. A docked
  sidebar or side panel is then a rounded sheet that stands 8 points inside its column, with its rows
  inside the sheet and an album's or artist's own colours round and through it rather than laid over
  it. AppKit has only the glass of the system it comes with, so on a Mac SparkGlass draws these two,
  and nothing else about the app changes. Under reduced transparency and in Performance mode the row
  is hidden and the surfaces are as they were. The tones were taken from pictures of iOS 26 and macOS
  26; a large tinted surface over a bright page is an estimate.
- **Scrolled pages** fade out over the 52 points at the top, and run off the bottom edge.
- **Back** sits in the top band, level with the window's buttons, and only on a page that another
  page opened. A page the sidebar leads to has none.
- **Shelves:** 158 cards 16 apart with a 24 gutter; a grid's gaps are 18 and 22. Two 30-point
  arrows beside the title move three cards. Quick picks are columns of four 300-point songs, and
  moods and genres are 48-point tiles with a coloured stripe.
- **Player:** the cover and the song sit over a thin timeline that thickens and shows the times
  under the pointer. Skip is a pair of triangles each way.
- **Search field radius: 8,** the Windows correction; the Mac keeps its capsule.
- **Tertiary text: the primary colour at 45 %.** No source names one yet.

These live in `apps/goosic-gpui/goosic-gpui-kit/src/tokens.rs`.

### Audit of the native apps

This audit covers the SwiftUI, WinUI and GTK apps and is kept as the record of where they differ. It
is not a work list: those apps receive fixes only, and the GPUI shell's gaps are in
[`PARITY.md`](../apps/goosic-gpui/PARITY.md) and [`MAC_PARITY.md`](../apps/goosic-gpui/MAC_PARITY.md).
It combines static source review, the user's macOS screenshots and corrections, and
synthetic GTK desktop captures from the October 9 parity branch. Earlier Linux observations
came from origin/platform/linux at fc0a31e. Captures establish fixture rendering, not live
Windows/Linux playback or the user's visual acceptance; macOS acceptance remains separate.

| Area | Evidence and present difference | Required parity work |
| --- | --- | --- |
| Floating composition | Mac overlay search/player; Windows layered content/player; GTK Overlay shell | Preserve scrolling beneath chrome and initial content clearance in every shell |
| Search control | Mac segmented Picker; Windows independent filter buttons; GTK parity branch has floating grouped native toggles | Give all shells the same floating pill/selector composition and native single-selection semantics |
| Volume | Mac corrected overlay; Windows fixed speaker capsule; GTK parity branch uses a homogeneous stack to cover utility icons while More and the speaker remain reachable | Keep geometry fixed; verify native assistive-technology behavior |
| Player bar | Mac 740-wide capsule; Windows now the same width, with a Like button the Mac bar does not have, and it stays in place beside an opening panel until the panel would reach it; GTK parity branch has the same capsule width and native controls | Decide whether Like belongs in the bar on every platform; verify GTK text scaling |
| Lyrics | Mac and Windows use contextual opacity/blur, supplied-end rests, interlude dots, per-row following on SwiftUI spring curves, a glow on the sung line, seekable lines with a pointer highlight, and timed-lyrics import; Windows sweeps each character with a feathered edge but has no word lift or held-note swell, which a TextBlock cannot draw; GTK emphasizes synced lines with manual-follow suspension and line seeking | Word lift and swell on Windows need a custom text renderer; adopt native motion on GTK (parity #159); see LYRICS_TIMING.md |
| Density | Mac standard art 158; Windows palette card token 196; GTK artwork/card sizing differs | Compare at equivalent scaling and align perceived density to the current reference |
| Navigation/inspector | Mac native split regions; Windows adaptive columns/overlays; GTK parity branch adapts navigation and panels down to a 480-pixel window | Preserve native hit areas and verify text scaling and desktop contrast |
| Full/mini presentation | Mac and Windows immersive players, with the cover at its picture's own shape in the player bar and full player; GTK parity branch has an expanded dark cover/lyrics/queue surface with inspected synthetic captures | GTK mini player and live presentation acceptance remain pending |
| Accessibility/material | Windows has explicit HighContrast brushes; Mac reduced-motion/material paths; GTK native/theme paths | Verify actual keyboard, contrast, transparency and scaling behavior on each desktop |

Primary source map: macOS NativeMacApp.swift, NativeMacCatalogSurface.swift,
NativeMacFullPlayer.swift and NativeMacCachedImage.swift under
apps/goosic-swift/Sources/GoosicSwift/Platform/macOS; Windows MainWindow.xaml,
MainWindow.Layout.cs, MainWindow.Motion.cs and Styles/Palette.xaml under
apps/goosic-windows/Goosic.Windows; Linux src/shell.rs, src/ui.rs, src/player_bar.rs and src/ui.css
on the platform/linux ref above. [CONTENT_PARITY.md](CONTENT_PARITY.md) and
[FEATURE_PARITY.md](FEATURE_PARITY.md) record content and feature capability separately.

## Required implementation and review practice

Before editing, identify the affected design sections and inspect the corresponding controls
in the other shells. A current discrepancy is a parity gap to record,
not a precedent for introducing another interpretation. Change the specification and the
implementation together, on a branch cut from `development`.
Avoid copying presentation constants into several unrelated files; use each shell's existing
shared theme/layout definitions when applying a token.

Use representative, non-private fixture content: mixed shelves, long names, explicit tracks,
missing artwork, partial pages, empty results, an expired account and a playing queue. Compare
the same states on each platform, while allowing its native font and material rendering.

| Acceptance case | What must be inspected |
| --- | --- |
| Wide / narrow / short window | No clipped essential controls; Lyrics and Queue visible in the normal bar |
| Search before/after submit and scrolling | Pill, single selected category, no opaque header/divider, results pass beneath controls |
| Volume closed/open/closed | Bar bounds and artwork/transport positions unchanged; overlay usable; covered targets inactive |
| Panel and full/mini switches | Correct selected pane; session/queue preserved; no whole-page layout animation |
| Light / dark / pale and dark cover | Readable labels and coherent material, especially full-player top/bottom capsules |
| Keyboard / assistive technology / larger text | Reachable actions, focus and selection semantics, usable timelines, no text-shortcut collision |
| Reduced motion / transparency / contrast | Supported native fallback, stable layout, no lost action or meaning |
| Loading / refresh / offline / expired / partial / ad | Honest state, appropriate recovery, no fake success or stale signed-in claim |

Run the repository's required tests and focused platform checks for changed code. Record what
was actually inspected. Successful compilation and tests do not prove visual parity. If the
user owns live testing, finish the implementation and checks, provide the rebuild instruction,
and explicitly leave visual acceptance pending. Do not silently claim a screenshot match.

The September 30 macOS quality corrections add adaptive collection headers, measured player
clearance, native keyboard row navigation, accessible lyrics with optional following, compact
player volume and a return route, connected theme preferences, recoverable login errors, and
revision-bound queue clear/undo. These are implementation changes, not proof of live visual
acceptance. The native macOS acceptance matrix remains required; Windows and GTK adaptations
must retain the same behavior where their implementation still differs.

The October 9 Linux parity pass is implemented on `feature/linux/windows-parity`, synchronized
with the shared 0.2.7 trunk. Native GTK captures with synthetic content cover expanded cover,
lyrics and queue, responsive browsing and light/dark presentation. Queue editing/undo and
breakpoints have offline tests. Search clearance lives inside the virtualized content, and
volume opens without changing the bar's bounds. These checks do not establish live audio,
account mutation, screen-reader, word-timing or mini-player acceptance; [LINUX_SHELL.md](LINUX_SHELL.md)
records remaining work and the reproducible desktop fixture.
