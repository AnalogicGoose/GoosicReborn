<!-- channel: experimental -->
# Goosic 0.5.0 beta 1

One Goosic, on every desktop. An experimental release for macOS, Windows and Linux. Stable stays at 0.4.7.

## A new app, everywhere

The same design on your Mac, your PC and your Linux desktop.

Goosic used to be three different apps. This beta replaces all three with one, drawn the same way on each system and built around the Mac's design. A change to it now reaches everyone at once. On macOS 26 and later the bars, menus and sidebar use Apple's own Liquid Glass. Windows, Linux and earlier Macs draw their glass with SparkGlass.

## The full player melts into the artwork

The cover fills the window, and its colors carry on.

The full player's cover now runs to the edge of the window and blends into a slowly moving background made from its own colors. Lyrics follow the song, light sweeps through each word where the song has word timing, and long notes swell letter by letter. Reduce Motion turns the movement off.

## A sidebar that floats

Out of the way until you want it.

Folded, the sidebar is a slim floating capsule of icons, only as tall as it needs to be, with your account in its own circle below. Artist photos run underneath it to the edge of the window.

## Quicker to open

On the Mac we tested, the window appears in about half the time.

Goosic's window came up in about 0.2 seconds, against 0.4 for the previous app, with fewer late frames while scrolling. The new app uses more memory than the previous Mac app, about 170 MB against 110 MB when idle. These are a few short measurements on one Mac.

## Linux is now an AppImage

One file. Open it and listen.

The Linux app is now a single file that carries what it needs, instead of a Flatpak. A Flatpak cannot replace itself, so this one step is yours: download the AppImage, allow it to run, and open it once. It copies your accounts, sign-ins and settings from the Flatpak, which stays installed until you remove it. Keep the file in a folder you can write to, such as your home folder, and later updates install from inside Goosic.

## What is not here yet

- **Windows and Linux:** closing the window ends Goosic, there is no tray icon, and the system's media controls offer only what the built-in web player gives them.
- **Everywhere:** you cannot edit a playlist's description.
- **Linux:** the app needs an x86_64 system with glibc 2.35 or later, such as Ubuntu 22.04.

If you rely on any of these, stay on 0.4.8 beta 7 for now.

## Testing

Updating from 0.4.8 beta 7 was rehearsed on a Mac and on a Windows machine, and an old Flatpak's data was carried over on Ubuntu, Fedora and Arch. The new app then replaced itself with another copy on all of them. Those rehearsals used test accounts. The Windows app was also tried by hand on a PC. Still to be tried by hand: the packaged Mac app with a real account, a real Linux desktop with sound, an Intel Mac, screen readers, and more than one display. On the Mac, everything seen so far was as a guest.

## Try the beta

Choose Experimental in Settings to receive beta updates. Installed Mac and Windows copies that already follow Experimental are offered this one.

For a manual installation, use the Windows installer or portable ZIP, or unzip the universal Mac build and move Goosic to Applications. On Linux:

    chmod +x Goosic-0.5.0-beta.1-linux-x86_64.AppImage
    ./Goosic-0.5.0-beta.1-linux-x86_64.AppImage

The Mac app is ad hoc signed, and the Windows installer and the AppImage are unsigned, so your system may ask you to confirm the first launch. Each download has its SHA-256 checksum in the release's checksum files.
