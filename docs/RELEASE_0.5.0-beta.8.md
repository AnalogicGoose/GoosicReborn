<!-- channel: experimental -->
# Goosic 0.5.0 beta 8

The 0.5 features, rebuilt around your music.

The features that arrived in the 0.5 betas worked, but you had to go looking for them in menus and Settings. Beta 8 moves each one to where you would use it, and removes the ones nobody needed. This work was planned for 0.6. It comes to 0.5 instead, and 0.5.0 will be built from it.

## Your photo, on the page itself

See it change as you choose it.

Home has a **Background** button. Pick Artwork, Solid or Photo, and the page behind changes at once. Fit it, dim it or swap it from the same bar, or simply drop a picture anywhere on the window.

Photos for single songs are gone. The first time beta 8 opens, Goosic deletes the copies it made of them. Your original pictures are not touched.

## Back to what you were playing

Try a song. Keep your queue.

Play something new and the queue it replaced waits above the player. One press brings it back, at the song and the moment you left. This replaces Play as Detour.

## Listen Later

One press, and it waits for you.

Point at a song, album or playlist and press the clock. Everything you keep is on its own page in the sidebar, ready to play. A song leaves the list once you have heard it to the end. What you saved in the Listening Inbox comes with you.

## One box for everything

Ctrl+K on Windows and Linux. ⌘K on a Mac.

Quick Search finds songs, your library, pages and commands together. Type "sleep 25" for a sleep timer of 25 minutes.

## Up Next is just the songs

Point, drag, done.

Point at a song to play it next or remove it. Start typing to find one. Songs you move to the top now keep their places when you turn shuffle on or off.

## A mini player that fits its window

Small, tall or wide.

Make it small for a card, taller for the large cover, or wide for the cover with its lyrics. It opens at the size you left it. The Listening Room is now part of it.

## Glass that looks like glass

Closer to Apple's, on every system.

Goosic draws its own glass on Windows, Linux and Macs before macOS 26. It now follows Apple's more closely at every setting of the Liquid Glass slider: it bends what lies beneath it, keeps softened detail, and has finer edges. On Windows, the mini player's More menu is made of it too, and follows what moves behind it. For that, Goosic looks at the screen under the menu while it is open; the pictures stay in memory and go when it closes. On macOS 26 and later, the glass is Apple's own, now in that menu as well. The second panel that showed around the menu is gone.

## Pin by dragging

Drop it where you want it.

Drag an album, artist or playlist onto the sidebar to pin it, and drag it out to unpin it. Pins show their covers. One you made earlier shows its icon until you pin it again.

## Who's listening?

Every account, with its picture.

The account menu shows the picture of each saved account and marks the one in use. If several people share your computer, Goosic can ask who is listening each time it opens. An account with YouTube Premium shows a badge.

## Goosic stays open

Three ways it could let you down, fixed.

When Windows restarts the graphics driver, Goosic now rebuilds its picture instead of closing. On a Mac, opening the mini player with ⌥⌘M or from the Window menu no longer closes Goosic, and the mini player stays in view when you switch to another app.

## The details

- **Go to Album** finds the album of many more songs, singles included.
- Songs that YouTube Music has disabled are dimmed, and Goosic passes over them instead of stalling.
- Songs played from an album page show their artist when you are signed in.
- The Library keeps your sort order, and its tabs no longer blink.
- The full player's cover sits evenly in its colors, and the player opens as you left it.
- Lyrics size is an **Aa** button in the lyrics. The Taste Card is made from Liked Music or History.
- Page headings fade out under the title bar instead of running through the sidebar button.
- Lyrics wait while an advertisement plays, and start with the song.
- Quit has moved from the account menu to Settings, away from accidental presses.
- Goosic can show short announcements, which you can turn off in Settings.
- Removed: Import Timed Lyrics, the Album spine and the Compact layout.

## What still needs hands-on testing

Automated tests pass on macOS, Windows and Linux, but most of this has not been used by hand. Dragging pins, sorting the Library and the Premium badge need a try with a signed-in account. This is also the first Mac version built with Xcode 27, so signing in and playing a song on a Mac matter most. If you go back to an earlier beta, it cannot read your Listen Later list, and some settings return to their defaults.

On Windows, the live glass of the mini player's More menu has been seen working on one PC. It has not been tried on a second display, with HDR or at another display scale. The rest of the new glass was compared with Apple's on a Mac, and nobody has looked at it closely on a Windows or Linux desktop yet.

An automated test on Windows takes the graphics device away from Goosic and has it start again. It also passes on a PC with a real graphics card, but nobody has put Goosic through a real graphics driver restart. Passkeys do not work in Google sign-in on a Mac. The lyrics fix for advertisements is covered by a test but has not been seen with a real one. Editing playlist descriptions is still unavailable, and Windows and Linux offer only the web player's system media controls.

## Install the beta

Choose Experimental in Settings for beta updates. The Stable channel remains on 0.4.9 for macOS and Windows. To install manually, extract the universal Mac ZIP and move Goosic to Applications, or use the Windows x64 installer or extracted portable ZIP. The Mac app is ad hoc signed; the Windows installer and Linux AppImage are unsigned. Compare your download with its platform's SHA-256 checksum file.

On Linux, download the AppImage and run:

    chmod +x Goosic-0.5.0-beta.8-linux-x86_64.AppImage
    ./Goosic-0.5.0-beta.8-linux-x86_64.AppImage
