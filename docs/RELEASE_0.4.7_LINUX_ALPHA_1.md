<!-- channel: experimental -->
# Goosic 0.4.7 Linux alpha 1

Linux catches up. An experimental release.

This alpha brings the Linux app level with Goosic 0.4.7 on Mac and Windows. It is built from the
same shared code as 0.4.7 and adds, in GTK's own way, what the Linux app was missing. It is a
pre-release: copies of the Linux alpha are offered it, and the Mac and Windows apps never are.

## Built from 0.4.7

The same Goosic, on every desktop.

The Linux app now carries every shared change since 0.4.3, including the queue rules, the song
you chose playing even when YouTube Music swaps in another version, and the update channels. The
pink accent is retired for a neutral one, and covers keep their own shape instead of being drawn
square.

## One queue, everywhere

Next, shuffle and repeat behave the same.

The queue now runs on the same shared engine as the Mac and Windows apps. A song you ask for is
watched until it really starts, a song YouTube stops is shown as stopped rather than paused, and
playback picks up again after an advertisement. When the computer goes to sleep, Goosic pauses.

## The full player, like Music

The cover's colours, behind clear glass.

The full player's background is made from the playing cover, its controls sit on clear glass,
and lyrics are larger and fill the full height of the window. Reduced motion holds the background
still.

## Pages that are already there

Open a page, and it's ready.

Albums, artists and playlists you have opened are kept between launches and refreshed quietly
in the background, and your Library fills in after you sign in. A collection counts its songs the
way the Mac app does, a playlist can be sorted and shows its albums in a column, and a page's Play
button pauses and resumes its own list. An artist's top songs end with Show all.

## Your sidebar, your way

Pin what you play most.

The sidebar can now be edited, and playlists, albums and songs can be pinned to it. Right-click a
song, a card, a sidebar playlist or the window for the same menus as on the Mac, or use the Menu
key or Shift+F10.

## Quietly there

At login, in the background, in a notification.

Settings can start Goosic at login, quietly and without a window. When the window is hidden, a
notification names the new song. Settings also chooses between Stable and Experimental updates,
as on the Mac and Windows. Lyrics are now looked up by the length of the song that actually plays.

## What still needs a live check

Tests pass; your desktop decides.

Every change was built and tested and its layout was drawn on a headless display, but none was
checked against YouTube Music on a live desktop. Playback, lyrics from the service, the new-song
notification, starting at login, sleep, and right-clicking with a real mouse still need that
check. Please report what you find with your distribution, desktop and graphics hardware.

## Downloads and installation

Linux is offered as an x86_64 Flatpak bundle, `Goosic-0.4.7-linux-alpha.1-linux-x86_64.flatpak`.
It needs Flatpak and the Flathub remote; the GNOME 50 runtime is installed from Flathub on first
install if it is missing. The bundle is not signed, and it is not on Flathub.

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
sha256sum -c SHA256SUMS-linux.txt
flatpak install --user Goosic-0.4.7-linux-alpha.1-linux-x86_64.flatpak
flatpak run io.github.analogicgoose.Goosic
```

Run the checksum command in the folder holding both downloads. To update from 0.4.3 Linux alpha
1, run `flatpak install --user --reinstall` with the new file name; your settings and sign-ins
are kept. To remove Goosic, run `flatpak uninstall --user io.github.analogicgoose.Goosic`; add
`--delete-data` to remove its settings and sign-ins as well.
