<!-- channel: experimental -->
# Goosic 0.4.8 beta 3

An experimental update for Mac, Windows and Linux. Stable remains on 0.4.7.

Updates that find you, and a way back when something breaks.

## Windows finds every beta

Updates arrive by build number, not by name.

Windows now learns about new releases from a published update list ordered by build number,
the way the Mac always has, instead of reading each release's name. That fixes copies that
could not recognise a beta and called themselves up to date. If your Windows copy is on
0.4.7 beta 1, it still cannot see this beta: install it by hand once, and later betas will
reach you on their own.

## Reinstall when something goes wrong

A fresh copy, one click away.

Windows Settings gains **Reinstall latest**, which downloads the newest release again and
reopens Goosic. Linux Settings gains **Reinstall Latest…**, which opens the newest Flatpak
even when your copy already reports that version. On the Mac, **Download Latest…** sits
beside Check for Updates and opens the newest release on GitHub, since the Mac updater will
not reinstall the version already running. None of them ever offers an older release.

## Linux uses the same update list

One list, three apps.

The Linux app reads the same update list as Windows, through the same rule, so all three
platforms agree on which release is newest for your channel. A Linux alpha copy still
compares versions by name until it installs a beta or a release.

## Less work on big pages

Long playlists and big searches arrive with less effort.

Goosic reads the messages from its playback service without searching the same bytes again
and again. Frames arrive exactly as before. On Windows, a large page now creates a small
fraction of the temporary memory it used to. Day to day the difference is a few milliseconds
per page rather than something you will see, and it matters most on long playlists and big
search results.

## Try the beta

Choose Experimental in Settings to receive beta updates.

For a manual installation, use the Windows installer or portable ZIP, or unzip the
universal Mac build and move Goosic to Applications. On Linux, install the x86_64
Flatpak bundle:

    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak install --user Goosic-0.4.8-beta.3-linux-x86_64.flatpak
    flatpak run io.github.analogicgoose.Goosic

The Mac app is ad hoc signed and the Windows installer and Linux bundle are unsigned, so
your system may ask you to confirm the first launch. The Linux bundle is not on Flathub.
Each download has its SHA-256 checksum in the release's checksum files.
