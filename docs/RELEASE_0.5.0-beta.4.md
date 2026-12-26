<!-- channel: experimental -->
# Goosic 0.5.0 beta 4

A little Christmas light, and a quicker way to the album. An experimental release for macOS, Windows and Linux. Stable is at 0.4.9.

## Merry Christmas

Goosic wishes you one, once a year.

Open Goosic between December 24 and 31 and a frosted bough comes down over the window, with a bauble in Goosic's blue and snow falling past it. It waits for anything you have open, never touches your music, and leaves with Escape, Return or one click. From December 1 to January 6 it is also in Settings, under General. Snow and lights hold still with Reduce Motion and in Performance mode.

<!-- show: christmas -->

## From the song to its album

One click on the artist's name.

Click the line under the song's title in the player to go to its album or its artist. The same two choices are in the song's own menu, always in the same place. They follow the song you clicked, even if the next one starts while the menu is open.

## Performance mode knows about the battery

Full effects plugged in. Simpler ones on battery.

Performance mode is now Auto, Off or On. Auto uses simpler materials and fewer effects while the computer runs on battery, and brings the rest back when you plug in. If you have changed settings in an earlier beta, yours stays as it was until you choose Auto. On a computer with two graphics processors, Goosic starts on the dedicated one when plugged in and the integrated one on battery, or on the one you choose in Settings.

## Paused means paused

The queue waits for you.

Goosic no longer moves on to the next song while it is paused or the computer is going to sleep. Undo after clearing Up Next goes away once you have moved to another song, so it cannot bring back a queue you left behind. On the Mac, the media keys now act only on the song that is really playing, and pressing Play or Pause twice does it once.

## A new icon on Linux

The same glossy Goosic, in the app list and the tray.

The AppImage now carries the icon the Mac and Windows apps have, instead of a flat stand-in.

## What is not here yet

- **Windows and Linux:** the system's media controls offer only what the built-in web player gives them.
- **Everywhere:** you cannot edit a playlist's description.
- **Linux:** the app needs an x86_64 system with glibc 2.35 or later, such as Ubuntu 22.04.

If you rely on any of these, stay on 0.4.9 for now.

## Testing

The greeting was looked at on a Mac, wide and narrow, in light and dark. Choosing between two graphics processors was tried on one Linux laptop. The automated tests pass on macOS, Windows and Linux. Still to be tried by hand: the greeting on a real Windows or Linux screen, with music playing underneath, and with a screen reader; the change between battery and power on a Mac and on Windows; and sleep in the middle of a song.

## Try the beta

Choose Experimental in Settings to receive beta updates. Installed copies that already follow Experimental are offered this one.

For a manual installation, use the Windows installer or portable ZIP, or unzip the universal Mac build and move Goosic to Applications. On Linux:

    chmod +x Goosic-0.5.0-beta.4-linux-x86_64.AppImage
    ./Goosic-0.5.0-beta.4-linux-x86_64.AppImage

The Mac app is ad hoc signed, and the Windows installer and the AppImage are unsigned, so your system may ask you to confirm the first launch. Each download has its SHA-256 checksum in the release's checksum files.
