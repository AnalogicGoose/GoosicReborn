<!-- channel: experimental -->
# Goosic 0.5.0 beta 3

Every page takes on the colors of its music. An experimental release for macOS, Windows and Linux. Stable stays at 0.4.8.

## Albums, playlists and artists, in full color

The cover sets the scene.

Covers have lost their frame. The whole picture stays sharp, its edges melt into the page, and its colors run on behind the songs and through the sidebar. Artist pages keep their large photo, which now blends into the page below it.

## A new Changelog

Every release, on a page of its own.

A stable release now opens under a wide picture whose colors fill the sheet, with its changes in one easy column. Betas keep their plain notes.

## Windows and Linux: the music stays on

Close the window. Keep listening.

Closing the window no longer ends Goosic. It keeps playing, and an icon in the system tray brings it back or quits it. A new version now announces itself in a window of its own.

## Songs that find their way back

Goosic tries again, then tells you.

When the player's page goes silent in the middle of a song, Goosic loads the song again where it was. Offline, it keeps your song instead of running through the queue. After three songs in a row that will not play, it stops skipping. Play after a stop goes on from the same place, and if the player itself fails to restart, Goosic tries again before asking you to.

## The right lyrics, more often

Matched to the version you hear.

Lyrics are now looked up by the length of the recording that is playing, not only the one listed. If a second look finds nothing better, the words you have stay.

## Settings that survive

A damaged file no longer costs you everything.

If a power cut damages the settings file, Goosic sets it aside and starts a new one that remembers your choices again. A stable copy and a beta open together no longer write over each other's unfinished files.

## Small things, put right

- Space pauses the music after you choose a song, instead of starting it again.
- Return no longer confirms deleting a playlist when it was meant for something else.
- An artist's top songs no longer appear or queue twice.
- Jumping back near the end of a song no longer risks skipping to the next one.
- Small changes to the volume take effect.
- If your accounts cannot be read, Goosic says so and offers Retry, instead of showing you as a guest.
- Signed in, albums and playlists show album covers instead of video stills where YouTube Music supplies them.
- An artist without songs still shows their About page.
- On the Mac, a stopped song leaves Now Playing.
- On the Mac, the player's glass no longer flickers as a page scrolls beneath it.
- Pages and the sidebar are no longer redrawn each time a playing song moves on.
- On Linux, the tray icon appears even when the desktop's tray starts after Goosic, and accounts from the earlier Flatpak come over more reliably.
- On Linux, the mini player belongs to Goosic in the desktop's list of apps.

## What is not here yet

- **Windows and Linux:** the system's media controls offer only what the built-in web player gives them.
- **Everywhere:** you cannot edit a playlist's description.
- **Linux:** the app needs an x86_64 system with glibc 2.35 or later, such as Ubuntu 22.04.

If you rely on any of these, stay on 0.4.8 for now.

## Testing

The new pages and the Changelog were looked at on a Mac, in light and dark. The automated tests pass on macOS, Windows and Linux. Still to be tried by hand: the new look on a real Windows or Linux screen, the recovery of real songs, playing with the window closed on a real Linux desktop, an Intel Mac, screen readers, and more than one display.

## Try the beta

Choose Experimental in Settings to receive beta updates. Installed copies that already follow Experimental are offered this one.

For a manual installation, use the Windows installer or portable ZIP, or unzip the universal Mac build and move Goosic to Applications. On Linux:

    chmod +x Goosic-0.5.0-beta.3-linux-x86_64.AppImage
    ./Goosic-0.5.0-beta.3-linux-x86_64.AppImage

The Mac app is ad hoc signed, and the Windows installer and the AppImage are unsigned, so your system may ask you to confirm the first launch. Each download has its SHA-256 checksum in the release's checksum files.
