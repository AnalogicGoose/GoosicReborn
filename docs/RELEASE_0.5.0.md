# Goosic 0.5.0

One player for Mac, Windows and Linux.

Goosic brings the same search, queue and mini player to all three desktops. Linux joins the stable channel for the first time. If you’ve been using beta 8, you already have the features in this release.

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

## Pin your favourites

Drag an album, artist or playlist to the sidebar.

Each profile keeps its own pins, so your favourites are waiting when you switch back.

## Pick up where you left off

Try a song without losing the evening’s playlist.

When you play something that replaces your queue, look above the player. One click brings back the previous queue at the point you left it. In Up Next, type to find a track or drag it to the top. It stays there when you switch shuffle on or off.

## Listen Later

Save an album while another one plays.

Point to a song, album or playlist and select the clock. You’ll find your picks in Listen Later in the sidebar. A saved song leaves the list once you’ve heard it to the end.

## Quick Search

Find a song or set a timer from the same box.

Press ⌘K on Mac or Ctrl+K on Windows and Linux. Search your library, jump to a page or type “sleep 25” to stop playback in 25 minutes.

## A mini player that fits your desk

Make room for the lyrics.

Stretch the window sideways to see lyrics alongside the cover, make it taller for larger artwork or shrink it to a card. It remembers the size you chose.

## Your photo on Home

Drop a picture onto the window to see it behind your music.

Use Background on Home to adjust the fit and brightness, switch to artwork or choose a solid colour. If you used individual song photos in a beta, Goosic removes its own copies. Your originals stay where they are.

## Installing 0.5.0

You’ll need macOS 14 or later, Windows 10 version 1809 or later, or x86_64 Linux with glibc 2.35 or later. Check the SHA-256 checksum for your platform before opening the download.

- **Mac** — Extract the universal ZIP and move Goosic to Applications. The app is ad hoc signed, so macOS may block the first launch.
- **Windows** — Run the unsigned x64 installer or extract the portable ZIP. Portable copies tell you about updates and leave installation to you.
- **Linux** — Download the unsigned x86_64 AppImage to a writable folder and run the commands below. If you used the Flatpak, opening the AppImage copies your accounts, cookies and settings once. The Flatpak stays installed until you remove it. Future updates replace the AppImage.

```sh
chmod +x Goosic-0.5.0-linux-x86_64.AppImage
./Goosic-0.5.0-linux-x86_64.AppImage
```

## Known limitations

Google sign-in on Mac does not support passkeys. Windows and Linux rely on the web player for system media controls. Editing playlist descriptions is unavailable. If a background photo leaves part of the page uncovered, [text can show through the title bar](https://github.com/AnalogicGoose/GoosicReborn/issues/649).

When signed in, you may see a missing artist name on songs played from an album page. Windows users moving from 0.4.9 will have fewer system media controls.

## What still needs a live check

The beta upgrade rehearsal used test accounts on 0.4.8 beta 7. A direct upgrade from 0.4.9 still needs verification, as do Intel Macs, versions of macOS before 26, screen readers and multiple displays. Signed-in library sorting, dragging pins and Mac sign-in and playback also need hands-on checks with the final build.
