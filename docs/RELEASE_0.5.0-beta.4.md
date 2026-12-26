<!-- channel: experimental -->
# Goosic 0.5.0 beta 4

A little Christmas light, then back to your music. An experimental release for macOS, Windows and Linux. Stable is at 0.4.9.

## Merry Christmas

Goosic wishes you one, once a year.

Open Goosic between December 24 and 31 and a frosted bough comes down over the window, with a bauble in Goosic's blue and snow falling past it. It waits for anything you have open, never touches your music, and leaves with Escape, Return or one click. From December 1 to January 6 it is also in Settings, under General. Snow and lights hold still with Reduce Motion and in Performance mode.

<!-- show: christmas -->

## What is not here yet

- **Windows and Linux:** the system's media controls offer only what the built-in web player gives them.
- **Everywhere:** you cannot edit a playlist's description.
- **Linux:** the app needs an x86_64 system with glibc 2.35 or later, such as Ubuntu 22.04.

If you rely on any of these, stay on 0.4.9 for now.

## Testing

The greeting was looked at on a Mac, wide and narrow, in light and dark. The automated tests pass on macOS, Windows and Linux. Still to be tried by hand: the greeting on a real Windows or Linux screen, with music playing underneath, and with a screen reader.

## Try the beta

Choose Experimental in Settings to receive beta updates. Installed copies that already follow Experimental are offered this one.

For a manual installation, use the Windows installer or portable ZIP, or unzip the universal Mac build and move Goosic to Applications. On Linux:

    chmod +x Goosic-0.5.0-beta.4-linux-x86_64.AppImage
    ./Goosic-0.5.0-beta.4-linux-x86_64.AppImage

The Mac app is ad hoc signed, and the Windows installer and the AppImage are unsigned, so your system may ask you to confirm the first launch. Each download has its SHA-256 checksum in the release's checksum files.
