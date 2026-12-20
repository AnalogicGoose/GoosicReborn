<!-- channel: experimental -->
# Goosic 0.4.8 beta 7

A smaller player, made to stay out of the way. An experimental release for macOS, Windows and Linux. Stable stays at 0.4.7.

## A mini player that stays out of the way

Small enough to keep on screen all day.

On Mac and Windows, the mini player is now a small card that floats above your other windows. It shows the cover, the song and artist, a thin timeline with the time played and the time left, and the same five controls as the player bar: shuffle, previous, play, next and repeat.

Point at the card and the song's name fades out. More and a small capsule with Lyrics, Up Next and Volume fade in. Volume becomes a slider right where the buttons were. Lyrics and Up Next make the window taller to show that panel underneath, and remember the height you drag it to. Show in Goosic, under More, takes you back to the full player. The controls also appear when you move through them with the keyboard or use a screen reader. With reduced motion on, they appear without the fade and the window resizes without animating.

The old mini player was the full player shrunk into a small window, with a title bar band and no shuffle or repeat. This one replaces it. On Windows, the buttons sit on the left because the window's close button is on the right.

## Songs that stall get another chance

A frozen song tries again before it gives up.

Sometimes a song stops moving while the page still says it is playing. Before, that showed as loading forever on Mac and Windows. Now Goosic nudges the song in place up to twice, then reloads it once at the same point, and only then tells you it stopped. A song that has stopped no longer shows as loading.

## Testing

The mini player was tried by hand on a Mac and on a Windows 11 PC. That covered pointing at the card, Lyrics and Up Next growing the window, the volume slider, and Show in Goosic. Two problems found in those checks are fixed in this beta. On Windows, Show in Goosic could restart the song as a new radio station. On Mac, closing Up Next could quit the app. Automated checks cover the mini player's sizes and timing, and the stalled-song recovery. Light appearance, Macs older than macOS 26, and real stalls during long listening still need hands-on testing.

## Try the beta

Choose Experimental in Settings to receive beta updates.

For a manual installation, use the Windows installer or portable ZIP, or unzip the
universal Mac build and move Goosic to Applications. On Linux, install the x86_64
Flatpak bundle:

    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak install --user Goosic-0.4.8-beta.7-linux-x86_64.flatpak
    flatpak run io.github.analogicgoose.Goosic

The Mac app is ad hoc signed and the Windows installer and Linux bundle are unsigned, so
your system may ask you to confirm the first launch. The Linux bundle is not on Flathub.
Each download has its SHA-256 checksum in the release's checksum files.
