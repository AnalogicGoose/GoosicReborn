# Goosic 0.4.7

One player, everywhere. Now stable.

0.4.7 brings everything from its two experimental betas to the stable channel, along with one new
fix for the Mac's Now Playing. Copies on Stable are offered it through the usual update prompt.

## macOS: one song in Now Playing

The media keys always reach Goosic.

The Mac's Now Playing, in the menu bar and around the notch, now shows a single row for the song
that is playing, instead of a second "YouTube Music" row with a ten-second rewind button. Next
and Previous on the keyboard now skip songs while Goosic is in the background, without pausing
first. Every key press is still checked against what the player allows before it acts.

## The same queue on Mac and Windows

Search starts a station.

Playing a song from search or a shelf now starts a station from it on both platforms, and an
album, a playlist or an artist's songs play in order. Up Next, shuffle, repeat, radio, Clear and
Undo are decided by one shared engine instead of two copies that had drifted apart, which is
why a search result on the Mac used to queue only the songs beside it.

## The full player takes the cover's colours

The background moves with the music.

On Mac and Windows, the full player's background is made from the playing song's own cover:
blurred, slowly turning, and as bright as the artwork itself. It stops moving when the window is
hidden or when Reduce Motion is on.

## Clear glass controls and bigger lyrics

Lighter on top, easier to read.

The full player's buttons, volume and the Like and More buttons sit on clear glass that lets the
background show through. Lyrics beside the cover are larger, the same size on both platforms,
and fill the full height of the window.

## The song you chose, and everyone on it

Collaborations keep every artist.

A song by several artists shows all of them rather than only the first. And when YouTube Music
swaps a song for its music video before it starts, Goosic plays the song, as the web app does,
instead of skipping it.

## A stalled play recovers

Play means play.

When the official player drops a play request mid-load, Goosic asks once more, gives a silent
load a deadline instead of waiting forever, shows that the song is loading, and writes what
happened to the log.

## Advertisements hand back cleanly

The song picks up where it was.

When an advertisement ends and leaves the song paused, Goosic asks it to play again on Windows
too, once, and never against your own pause. A song has to be heard playing before its end can
move the queue on, on both platforms.

## One set of rules underneath

Same answer, whichever computer.

The volume curve, the time readout, seeking, which artwork may load, sign-in checks, the system
media controls and the page scripts come from one shared library on both platforms. On Windows
the player's clock reads 2:05 rather than 02:05, and the media overlay turns Next and Previous
off when there is nothing to skip to.

## macOS: full screen without the white band

The window stays clear edge to edge.

In full screen, the Mac's title bar area no longer turns into an opaque white strip above the
library and the full player.

## What still needs a live check

The Now Playing fix was checked live on a Mac with a development build; the packaged app has not
yet been checked by eye in the notch. The Windows background and glass have been checked by the
build, and play recovery has not had long listening sessions.

## Downloads and installation

Installed copies on 0.4.6 or later are offered this release through the usual update prompt. On
Windows, a copy on an experimental build from before 0.4.7 beta 2 may need this one installed
from the download below once.

The x64 installer and portable ZIP are available below. Extract the portable ZIP before
launching. The installer is unsigned. If SmartScreen intervenes, choose More info, then Run
anyway.

The universal macOS ZIP supports Apple silicon and Intel Macs. Move Goosic to Applications. The
app is signed ad hoc. If macOS refuses the first launch, use System Settings → Privacy &
Security → Open Anyway.

SHA-256 checksums accompany the Windows and macOS downloads.
