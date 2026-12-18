<!-- channel: experimental -->
# Goosic 0.4.8 beta 4

An experimental update for Mac, Windows and Linux. Stable remains on 0.4.7.

Quiet when you wake your computer, and present on Discord.

## Paused stays paused

Open the lid to silence.

A song that was loaded when your computer went to sleep now stays paused when it wakes, on
Mac, Windows and Linux. If playback starts again on its own, Goosic pauses it. Headphones that
reconnect on wake, such as AirPods or other Bluetooth headsets, can no longer start the music:
a Play from a headset, the media keys or Control Center is turned down for the first 15 seconds
after waking. Pressing Play in Goosic, or choosing a song, always plays straight away.

On Windows and Linux, the system's media controls now do exactly what they say. Play plays and
Pause pauses, where before each one toggled, so a headset's Play could pause a song and its
Pause could start one.

## Discord shows what you're playing

Your status, on every platform.

With Discord status turned on in Settings, the Mac now shows "Listening to Goosic" with the
song, artist, cover and time bar, as Windows and Linux do. Before, the Mac never sent it. On
all three, opening Discord after Goosic, or restarting Discord, brings the song back within
about 15 seconds instead of waiting for the next song. On Windows, an error from Discord no
longer stops the status for the rest of the session. On Linux, short and long song details now
appear the same way they do on the other two.

## Try the beta

Choose Experimental in Settings to receive beta updates.

For a manual installation, use the Windows installer or portable ZIP, or unzip the
universal Mac build and move Goosic to Applications. On Linux, install the x86_64
Flatpak bundle:

    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak install --user Goosic-0.4.8-beta.4-linux-x86_64.flatpak
    flatpak run io.github.analogicgoose.Goosic

The Mac app is ad hoc signed and the Windows installer and Linux bundle are unsigned, so
your system may ask you to confirm the first launch. The Linux bundle is not on Flathub.
Each download has its SHA-256 checksum in the release's checksum files.
