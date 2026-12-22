# Goosic 0.4.8

A smaller player, a steadier one. Now stable on Mac and Windows.

0.4.8 brings everything from its seven betas to the stable channel for macOS and Windows,
unchanged from 0.4.8 beta 7. Copies on Stable are offered it through the usual update prompt.

## A mini player that stays out of the way

Small enough to keep on screen all day.

The mini player is now a small card that floats above your other windows. It shows the cover,
the song and artist, a thin timeline, and the same five controls as the player bar: shuffle,
previous, play, next and repeat. Point at the card and More, Lyrics, Up Next and Volume fade
in. Lyrics and Up Next make the window taller to show that panel underneath, and remember the
height you drag it to. Show in Goosic takes you back to the full player. On Windows, the
buttons sit on the left because the window's close button is on the right.

## Songs that stall get another chance

A frozen song tries again before it gives up.

When a song stops moving while the page still says it is playing, Goosic nudges it in place up
to twice, then reloads it once at the same point, and only then tells you it stopped. A song
that has stopped no longer shows as loading forever.

## From the song to the artist

One click from what's playing.

Click the playing song's name or the line beneath it to open Go to Album and Go to Artist, in
the player bar, the full player and the mini player. Opening an artist from your saved songs
leads to their public artist page. Album and playlist pages show the collection's own cover,
with a music note in its place while the picture loads.

## Paused stays paused

Open the lid to silence.

Goosic pauses when your computer goes to sleep, and a song stays paused when it wakes.
Headphones that reconnect on wake can no longer start the music: a Play from a headset, the
media keys or Control Center is turned down for the first 15 seconds after waking. Pressing
Play in Goosic always plays straight away. On Windows, the system's Play and Pause now do
exactly what they say instead of each toggling.

## Your queue is still there tomorrow

Quit and come back to the same music.

Goosic keeps your queue when you quit and brings it back the next time you open it.

## Lyrics that follow the recording

The right line, at the right moment.

On the Mac, lyrics move one row at a time, long lines wrap inside the player, and the side
panel and full player share one clock. They wait during buffering and follow short seeks more
closely, and when a recording's length differs from the catalogue's, Goosic looks for a better
match. A failed lookup can be retried without changing songs. On Windows, lyrics follow the song
more closely after a short seek, a pause for buffering or a change in the song's length.

## Lighter while it plays

Less work for your computer.

On the Mac, the player page runs with the JavaScript JIT again, so playback takes a small share
of the processor, and lyrics and the backdrop stop animating when the window can't be seen.
Both apps hold the backdrop still while a song is paused and spend less time redrawing on high
refresh rate screens. Long playlists and big searches arrive with less work.

## Discord shows what you're playing

Your status, on Mac too.

With Discord status turned on in Settings, the Mac now shows "Listening to Goosic" with the
song, artist, cover and time bar, as Windows does. Opening or restarting Discord after Goosic
brings the song back within about 15 seconds.

## Updates that find you, and a way back

A fresh copy, one click away.

Windows now learns about new releases from a published list ordered by build number, as the
Mac does, so it recognises every beta and release. Windows Settings gains Reinstall latest,
and the Mac gains Download Latest beside Check for Updates. None of them ever offers an older
release. Switching accounts now drops recommendations still arriving for the previous one.

## Known issue on Windows

One fix waits for 0.5.0.

On Windows, going back to a long list you had already opened, such as a big playlist, can stop
it from loading more songs as you scroll. This is fixed only in 0.5.0.

## What still needs a live check

The mini player was tried by hand on a Mac and a Windows 11 PC, and two problems found that
way were fixed in beta 7. Automated checks cover the queue, lyrics, catalogue, mini player sizes
and stalled-song recovery. Light appearance, Macs older than macOS 26, real
stalls during long listening, the new player menus and live account switching have not had
long hands-on use.

## Linux

0.4.8 is a release for macOS and Windows only. There is no Linux package of it, and Linux has
no stable release yet. Linux stays on the Experimental channel, where 0.5.0 beta 1 brings the
new app as an AppImage. The last 0.4.8 Flatpak remains available in 0.4.8 beta 7.

## Downloads and installation

Installed copies on Stable are offered this release through the usual update prompt. Copies on Experimental move on to 0.5.0 beta 1 instead, and copies already on 0.5.0
beta 1 are not offered 0.4.8.

The x64 installer and portable ZIP are available below. Extract the portable ZIP before
launching. The installer is unsigned. If SmartScreen intervenes, choose More info, then Run
anyway.

The universal macOS ZIP supports Apple silicon and Intel Macs. Move Goosic to Applications. The
app is signed ad hoc. If macOS refuses the first launch, use System Settings → Privacy &
Security → Open Anyway.

SHA-256 checksums accompany the Windows and macOS downloads.
