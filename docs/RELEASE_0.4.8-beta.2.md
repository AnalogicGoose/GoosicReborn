<!-- channel: experimental -->
# Goosic 0.4.8 beta 2

An experimental update for Mac, Windows and Linux. Stable remains on 0.4.7.

This is the first beta that ships on all three platforms at once, under one version.

## Lighter on your Mac while it plays

The player page runs with the JavaScript JIT again, so playback takes a small share of the
processor instead of a large one. Goosic also stops animating lyrics and the backdrop when
its window can't be seen, and holds the backdrop still while a song is paused. Windows
holds the backdrop still while paused too, and on all three platforms the player reports
its progress less often. Please tell us if anything about playback, Now Playing or the
media keys feels different.

## Your queue is still there tomorrow

On Mac and Windows, Goosic keeps your queue when you quit and brings it back the next
time you open it.

## Linux joins the beta

The Linux app now follows the Mac's layout and dark appearance screen by screen: the
album, playlist and artist pages, song rows, Up Next, full-player lyrics, Search and
Settings. Glass is drawn as Liquid Glass when your graphics allow it, with a switch in
Settings > Advanced to turn the light bending off for speed. Status messages now use
plain wording, and the technical ones show only with Debug mode on.

## Try the beta

Choose Experimental in Settings to receive beta updates.

**Testing the Linux alpha?** If your copy is on Stable, switch it to Experimental in
Settings > Updates. On Stable, the alpha is not offered this beta.

For a manual installation, use the Windows installer or portable ZIP, or unzip the
universal Mac build and move Goosic to Applications. On Linux, install the x86_64
Flatpak bundle:

    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak install --user Goosic-0.4.8-beta.2-linux-x86_64.flatpak
    flatpak run io.github.analogicgoose.Goosic

The Linux bundle is not signed and is not on Flathub. Check it against
`SHA256SUMS-linux.txt` if you like.
