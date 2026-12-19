<!-- channel: experimental -->
# Goosic 0.4.7 Linux alpha 2

Songs that play to the end. An experimental release.

This alpha fixes the Linux app stopping songs partway through, and makes it lighter on computers
without graphics acceleration. It is a pre-release: copies of the Linux alpha are offered it, and
the Mac and Windows apps never are.

## Songs play past the first minute

No more "Something went wrong".

YouTube Music checks the player before it serves a song beyond its opening. The Linux app
introduced itself as Safari on a Mac while everything else the page could see said Linux, and
YouTube turned that check down, so songs stopped about forty seconds in. It now introduces itself
as Safari on Linux, as GNOME Web does, and the same songs play to the end.

## Any volume, all the way through

Turn it down without cutting it off.

Below full volume, the guard that keeps a song from starting loud and the system's audio kept
correcting each other hundreds of times a second. The window froze, and the song stalled twenty to
thirty seconds in. The guard now leaves the audio system's rounding alone and steps in only for a
real jump, and YouTube's own volume control follows yours.

## Change songs whenever you like

The next song, every time.

Choosing another song while one was playing could lock the player until Goosic was restarted.
Goosic now pauses the old song before loading the new one. If the player crashes, or a song's page
still has not loaded after twenty seconds, Goosic starts that song again once, and says so if it
fails a second time.

## Lighter on the processor

Smooth without a graphics card.

When GTK draws on the processor, as it does without working graphics acceleration, glass is drawn
solid, the cover behind the full player and the Mini Player holds still, and only what changed is
drawn again. In the test session, with a song playing, the app used about 40 percent of one core
with its window open and about 1 percent with it closed.

## Closing the window, on any desktop

The music keeps playing, or the window stays.

Goosic now reads the desktop's answer when it asks to run in the background. If the desktop says
no, closing the window minimises it instead of hiding it, so music is never left playing with
nothing on screen to bring it back.

## What still needs a live check

Tested under WSL; your desktop decides.

This build played as a guest in Fedora 45 under WSL at 20 percent volume: past the first minute,
seeking by keyboard and by clicking, skipping in the middle of a song, moving on at the end of each
song, and with the window closed. Playback while signed in, a desktop other than WSL, recovery from
a crashed or stuck player, and a desktop that refuses to let Goosic run in the background have not
been checked live. Please report what you find with your distribution, desktop and graphics
hardware.

## Downloads and installation

Linux is offered as an x86_64 Flatpak bundle, `Goosic-0.4.7-linux-alpha.2-linux-x86_64.flatpak`.
It needs Flatpak and the Flathub remote; the GNOME 50 runtime is installed from Flathub on first
install if it is missing. The bundle is not signed, and it is not on Flathub.

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
sha256sum -c SHA256SUMS-linux.txt
flatpak install --user Goosic-0.4.7-linux-alpha.2-linux-x86_64.flatpak
flatpak run io.github.analogicgoose.Goosic
```

Run the checksum command in the folder holding both downloads. Copies of an earlier Linux alpha
offer this release in the app. To update by hand, run `flatpak install --user --reinstall` with the
new file name; your settings and sign-ins are kept. To remove Goosic, run
`flatpak uninstall --user io.github.analogicgoose.Goosic`; add `--delete-data` to remove its
settings and sign-ins as well.
