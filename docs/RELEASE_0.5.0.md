# Goosic 0.5.0

One Goosic, on every desktop. Now stable on Mac and Windows, and for the first time on Linux.

0.5.0 is the app from 0.5.0 beta 6, unchanged. Copies on Stable are offered it through the usual update prompt. It replaces the separate Mac and Windows apps that 0.4.9 shipped.

## A new app, everywhere

The same design on your Mac, your PC and your Linux desktop.

Goosic used to be a different app on each system. This release replaces them with one, built around the Mac's design. On macOS 26 and later the bars, menus and sidebar use Apple's own Liquid Glass. Windows, Linux and earlier Macs draw their glass with SparkGlass.

## The full player melts into the artwork

The whole cover, and its colors around it.

The full player shows the entire cover, with its edges softened into a slowly moving background made from its own colors. Lyrics follow the song, and light sweeps through each word where the song has word timing. Reduce Motion turns the movement off.

## Albums, playlists and artists, in full color

The cover sets the scene.

Covers have lost their frame. Their colors run on behind the songs and through the sidebar, and an artist's photo blends into the page below it. Folded, the sidebar becomes a slim floating capsule of icons.

## Songs that find their way back

Goosic tries again, then tells you.

When the player's page goes silent in the middle of a song, Goosic loads the song again where it was. Offline, it keeps your song instead of running through the queue. After three songs in a row that will not play, it stops skipping.

## Performance mode

Full effects plugged in. Simpler ones on battery.

Set Performance mode to Auto, Off or On in Settings, under General. Auto uses simpler materials and fewer effects while the computer runs on battery, and brings the rest back when you plug in.

## Keep your favorites close

Your music, one click away.

The sidebar holds up to 30 pinned albums, artists and playlists for the current profile. Hide the destinations you don't use. Search inside Up Next to find a song you already queued, or choose **Play as Detour** to hear one song and return to your place.

## Linux, stable at last

One file. Open it and listen.

The Linux app is a single AppImage that carries what it needs and updates itself when you keep it in a folder you can write to. Coming from the Flatpak, open the AppImage once and it copies your accounts, sign-ins and settings. The Flatpak stays until you remove it. Windows and Linux are set in AG Pro, Goosic's own cut of the open Inter typeface.

## Known limits

- **Windows and Linux:** the system's media controls offer only what the built-in web player gives them. On Windows, 0.4.9 did more here.
- **Everywhere:** you cannot edit a playlist's description.
- **Everywhere:** signed in, a song played from an album page can show no artist. This is fixed for 0.6.
- **Linux:** the app needs an x86_64 system with glibc 2.35 or later, such as Ubuntu 22.04.

If you rely on any of these, stay on 0.4.9 for now.

## What still needs a live check

The automated tests pass on macOS, Windows and Linux. The app was looked at by hand on a Mac during the betas, and parts of earlier betas on a Windows 11 laptop. In the final beta, the Mac download was opened and kept running, and one person used it on a Windows 11 laptop without trouble. Beta 5 could lose a finished Google sign-in on Windows. Beta 6 fixed that and an automated Windows test covers it, but the PC where it first failed has not tried the fix yet. Updating to the new app was rehearsed from 0.4.8 beta 7 with test accounts, not from 0.4.9. Intel Macs, Macs older than macOS 26, screen readers and more than one display have not been tried.

## Downloads and installation

The universal macOS ZIP supports Apple silicon and Intel Macs on macOS 14 or later. Move Goosic to Applications. The app is signed ad hoc. If macOS refuses the first launch, use **System Settings › Privacy & Security › Open Anyway**.

On Windows, use the x64 installer, or fully extract the portable ZIP. The installer is unsigned. If SmartScreen intervenes, choose **More info**, then **Run anyway**.

On Linux, the AppImage is unsigned. Download it and run:

    chmod +x Goosic-0.5.0-linux-x86_64.AppImage
    ./Goosic-0.5.0-linux-x86_64.AppImage

SHA-256 checksums accompany every download.
