# The artist page hero

An artist page opens with the artist's own picture, in the manner of an Apple Music artist page,
rather than a heading over a list. [UI_DESIGN.md](UI_DESIGN.md) is the product contract for what
that looks like; this document is how it is built. The SwiftUI, WinUI, GTK and GPUI shells all have
it; the GPUI shell's is `apps/goosic-gpui/goosic-gpui/src/hero.rs`. The macOS version, in
`apps/goosic-swift/Sources/GoosicSwift/Platform/macOS/NativeMacArtistHero.swift` and the artist
branch of `NativeMacCatalogPage`, is the reference when a sentence here is not enough.

## Where the data comes from

YouTube Music describes an artist in the page's header, not in its shelves, and the previous
Goosic's artist picture came from a shelf, which is why it was often an album cover or a
low-resolution square. `goosic-catalog` now reads the header itself, in
`crates/goosic-catalog/src/parse.rs` (`artist_header`), and sends it as the optional `artist`
field of the artist page's `CatalogPage`:

```json
"artist": {
  "banner": "https://lh3.googleusercontent.com/…=w2880-h1200-p-l90-rj",
  "portrait": "https://lh3.googleusercontent.com/…=w1080-h1080-l90-rj",
  "audience": "28.9M monthly audience",
  "description": "…",
  "subscribers": "1.62M"
}
```

Every member is optional and the whole field is absent from any page that is not an artist's,
so an older shell ignores it and a newer shell treats each missing member as missing rather
than guessing. `banner` is the wide picture, asked of the image host at 2880 by 1200 whatever
size the header listed; `portrait` is a square picture, which the header carries when it has no
banner or alongside one in its visual variant, asked for at 1080. The text members are
upstream's own, already formatted for display, and are shown as they are. The page's own
`thumbnail` now comes from the same header, so an artist's picture never comes from a shelf.

The protocol version did not change; the field is additive and optional, like `nextCursor`
before it. A shell must keep the header across a continuation: the first page carries it and
later pages do not, which `PageView::appending` in `goosic-shell-support` and
`CatalogPageView.appending` in Swift already do.

## The two shared rules

Two decisions are numbers rather than drawing, and three shells computing them three ways would
give one artist three different pages, so they live in `goosic-shell-support::hero`
(`crates/goosic-shell-support/src/hero.rs`), and every shell asks it:
the GPUI and GTK shells directly, the SwiftUI and WinUI ones through `goosic-shell-support-ffi`.

`hero::height(width)` is the hero's height for the width of the content area: the banner's own
2.4 proportion, never shorter than 360 and never taller than 620, in the same units as the
width. A narrow window keeps the name and buttons on the picture; a wide one is not all picture.

`hero::tint(rgba, width, height)` is the colour the page takes. A shell decodes the banner, or
the portrait when there is no banner, into a small RGBA bitmap, 48 pixels wide in proportion is
plenty, with its first row at the picture's top. The rule averages the bottom quarter in linear
light and darkens the result, never lightens it, until its relative luminance is at most 0.18,
which keeps white text over it at 4.5:1. It answers `None` for a bitmap smaller than it claims.
Sample off the UI thread and only once the picture is in the artwork cache; until then the page
uses the default colour, sRGB (61, 13, 31), a deep wine that reads as "no picture yet" rather
than as an artist's colour.

## Drawing it

The hero is two layers. The picture is in the page's background, fixed at the top of the content
area, and does not scroll. The name and buttons are the first thing in the scrolling content, a
transparent block of the same height, so they scroll up over the picture. Both span the content
area edge to edge: no leading padding, no rounded corners, and they run under the transparent
toolbar to the window's top, ignoring the same safe-area edges so the two line up. In order from
back to front the picture layer holds the page colour; the banner, scaled to fill and anchored
at its top, so a taller hero crops from the foot and keeps faces; and a vertical scrim.

How far the hero has scrolled drives the picture. Call it progress: the distance the hero's top
has moved above the content area's top, over the hero's height, held between 0 and 1. The
picture's blur radius is 30 points times progress over 0.5, capped at 30, so it is fully blurred
by the time half the hero has gone; its opacity is 1 less progress minus 0.3 over 0.6, held
between 0 and 1, so it starts dissolving at a third and has gone with the hero's foot. Blur
without letting the picture's edges turn transparent. With reduced transparency the radius is
0 and only the dissolve remains. Measure progress from something that keeps reporting after the
hero has left the screen: a virtualising list that recycles the hero's row stops telling you
where it is, and the picture snaps back to sharp. Redraw only the picture as progress changes,
never the song list, and round progress to hundredths so a scroll does not redraw it for every
point moved. The scrim goes from black at 20% at
the top, to clear at 22%, then through the page colour at 25% at the middle and 85% at 78%, to
the page colour at the foot, so the picture ends in the page rather than at an edge. With
increased contrast the stops are 35%, 55% and 95%; with reduced transparency the scrim is an
opaque band of the page colour across the lower half instead.

Over that, centred, sit the artist's name in a 52-point bold white weight, at most two lines and
allowed to shrink to 60% before truncating, upstream's audience line under it in white at 80%,
and the three buttons 14 points below with 26 between them. About and Subscribe are 46-point
circles of white at 16% with a hairline white border and a white symbol; Play is a 72-point
solid white circle with a black play or pause symbol. Play queues the top songs in order from
the first and pauses when those songs are already what is playing. About opens a popover, or a
flyout, with the name, the audience and subscriber count joined by a middle dot, and the
description as selectable text; it is disabled when there is neither. Subscribe is shown only
with an account and is filled when the account follows the artist; without an account its
place is an empty 46-point space, so Play stays centred.

The page behind the content takes the colour too, and the page is drawn in the dark appearance
over it, whatever the app's theme, since its text sits on a dark colour. For the hero's height
the background is the page colour unchanged, so the hero's foot meets the same colour wherever
it has scrolled; below that it deepens toward black at 55% at the bottom of the window. Change
the colour with a 0.45-second ease when it arrives, and without animation when the system or
the app asks for reduced motion. The colour belongs to the page key: clear it when the page
changes so one artist's colour does not linger on the next.

Without a banner, a portrait is drawn as a circle 52 points from the hero's top, its side the
hero's height less 290, between 80 and 240, which keeps it clear of the name at every height.
Without either picture the hero is the page colour alone. A song's cover or a video still is
never used in their place. After the hero, a "Top Songs" heading in the title style precedes
the songs, and the shelves follow as on any page. The page's usual heading is not drawn, because
the hero is the heading. Share and More stay in the toolbar as on every page; on an artist page
More gains Shuffle, which turns shuffle on and plays the top songs from a random one.

## In the other shells

The WinUI shell draws it in `MainWindow.ArtistHero.cs`, from `ViewModels/ShellViewModel.ArtistHero.cs`
and the `artist` field in `Service/CatalogModels.cs`. `Presentation/ArtistHero.cs` asks Rust for its
height and tint. The picture is a layer behind the page's `ScrollViewer`, because a
picture inside the scrolled content could not stay still while the text moves over it.

The GPUI shell calls `goosic_shell_support::hero` for the height and the tint, which it shows only
until the picture is ready. Behind the page it draws the field albums have, in `page_art.rs`, from
`goosic_shell_support::artwork_field`, in place of the scrim, the flat page colour and its deepening.
The banner's foot is drawn out and darkened in a copy of the picture once, in `bleed.rs`, because GPUI
cannot mask or blur one; a window so wide that the banner is taller than the hero shows its foot below the hero instead
of cropping it. The dissolve is the one above, without the blur. The picture runs
under the folded sidebar to the window's edge, which [UI_DESIGN.md](UI_DESIGN.md#the-gpui-shell)
asks for. The GTK shell, on `platform/linux`, does the same with its own widgets.

Since compilation is not a visual check on any platform, each shell's change should be looked
at on its own desktop against the two pictures in UI_DESIGN.md's description: a wide banner, and
a page with only a portrait.

## Not yet done

The header's own Shuffle and Mix buttons on YouTube Music start stations with ids of the form
`RDAO…` and `RDEM…`, which the service cannot play: `catalog.radio` starts only from a song. Until
a service request for an artist station exists, Shuffle shuffles the top songs and Start Radio
starts from the first of them. The subscribe button names a channel id that differs from the
artist's browse id; Subscribe uses the browse id, the same id the rest of the app knows the
artist by. And YouTube Music has no "Latest Release" block in the header that Apple Music
shows beside the songs, so none is drawn.
