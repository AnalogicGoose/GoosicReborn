<!-- channel: experimental -->
# Goosic 0.4.8 beta 6

An experimental release for macOS, Windows and Linux. Stable stays at 0.4.7.

## From the song to the artist

Click the playing song’s name or the line underneath it to open Go to Album and Go to Artist. The same menu works in the player bar, full player and mini player. These links have moved out of More.

Opening an artist from your saved songs now leads to their public artist page. Goosic recognises the special links in Library Artists, including links saved before this update.

## Your playlists keep their covers

Album and playlist pages use the collection’s own artwork. On Windows, the sidebar passes the cover along when you open a playlist. A music note holds its place while the picture loads or when there’s no cover.

## Lyrics that follow the recording

On Mac, the side panel and full player share one clock. Lyrics wait during buffering and follow short seeks more closely. If the recording has a different length from the catalogue listing, Goosic checks for a better match. You can retry a failed lookup without changing songs.

Mac and Windows spend less time redrawing lyrics on high refresh rate screens. Across all three desktops, the full player avoids drawing parts of the page hidden behind it.

## A more familiar Linux library

Long lists load as you scroll. The new menus, collection headers and player controls follow the Mac layout more closely. Use the wheel over the volume slider to adjust the level in any player view.

## A fresh start for radio

Switching accounts discards recommendations still arriving for the previous account. After clearing Up Next, adding a song or turning autoplay back on lets recommendations resume. On Mac, update checks wait for the saved channel preference.

## Testing

The shared catalogue returned the artist page for a previously rejected library link in a live check. Automated checks cover the queue, lyrics and catalogue changes. The new player menus, live account switching and visual performance still need hands-on testing on each desktop.

## Try the beta

Choose Experimental in Settings to receive beta updates.

For a manual installation, use the Windows installer or portable ZIP, or unzip the
universal Mac build and move Goosic to Applications. On Linux, install the x86_64
Flatpak bundle:

    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak install --user Goosic-0.4.8-beta.6-linux-x86_64.flatpak
    flatpak run io.github.analogicgoose.Goosic

The Mac app is ad hoc signed and the Windows installer and Linux bundle are unsigned, so
your system may ask you to confirm the first launch. The Linux bundle is not on Flathub.
Each download has its SHA-256 checksum in the release's checksum files.
