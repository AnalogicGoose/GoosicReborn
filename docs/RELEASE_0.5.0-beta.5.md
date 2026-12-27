<!-- channel: experimental -->
# Goosic 0.5.0 beta 5

Step out of an album for one song. Come back to the same place.

## Take a Detour

One request does not have to replace your queue.

Open a song's menu and choose **Play as Detour**. When that song ends, Goosic returns to the queue and position you left. You can also return early from the player menu.

## Keep a smaller player nearby

Let the cover fill a small window, or keep the controls on a compact card.

The mini player can switch between a large cover and the small card. Its menu opens in its own window where the desktop supports it, so the choices do not have to fit inside the card. For a second screen, **Listening Room** opens a movable view of the same session. It does not start a second stream.

## Keep your favorites close

Put an artist, an album and a playlist next to one another.

The sidebar holds up to 30 pins for the current profile. Pin an album or artist from its page or a catalog card, or pin a playlist you own. Reorder or unpin them with the keyboard. Hide the sidebar destinations you don't use; Home, Search and Settings stay within reach.

## Find the right song without starting over

Look inside the queue you already made.

Search Up Next by title or artist, choose **Show current song** to get back to the playing row, or use **Move to Play Next** to bring an upcoming entry forward without creating a second copy. The Library can show items alphabetically. Use **Find on this page** in Quick Actions to search the items already loaded on a supported page.

## Put the artwork or the lyrics first

Open the full player the way you like it.

Choose **Focus on artwork** or **Focus on lyrics** in Quick Actions, or set a default in Settings. Adjust the lyric text size independently. A personal photo can fill the browsing background or fit inside it; the official cover stays as it is.

## Make a Taste Card

Pick what you want someone else to see.

The card suggests picks from Liked Music and History. Remove, swap or add picks and preview the result before saving a PNG or copying the text. A card isn't a public profile: Goosic does not post it or share your history.

## Windows and Linux: a typeface of their own

Goosic, set in AG Pro.

The app on Windows and Linux now uses AG Pro, Goosic's own cut of the open Inter typeface, with a tighter version for large titles. The Mac keeps San Francisco, and pictures you share keep their own type. It still needs a look on real Windows and Linux screens.

## Under the surface

Scrolling a long queue and reading its playback controls no longer copy the entire queue. Library Find skips work for matches it already knows about, and timed lyrics and cover artwork avoid repeating the same work. The full player's backdrop still draws the same picture. For screen-reader users, filtering Quick Actions or release notes no longer lets an old selection activate a different item.

## What still needs hands-on testing

This is an experimental candidate for macOS, Windows and Linux. Automated checks exercise the shared playback rules and shell behavior; they do not prove an installed copy can sign in, play, wake from sleep or open a second window on a particular desktop. On this exact build, those checks are still needed on all three systems. On a Mac, also check media keys and the native save dialog. On Windows and Linux, check the tray and whether playback continues when the main window closes. Linux needs an x86_64 system with glibc 2.35 or later. Editing playlist descriptions is still unavailable, and Windows and Linux offer only the web player's system media controls.

## Install the beta

Choose Experimental in Settings for beta updates. The Stable channel remains on 0.4.9 for macOS and Windows. To install manually, extract the universal Mac ZIP and move Goosic to Applications, or use the Windows x64 installer or extracted portable ZIP. The Mac app is ad hoc signed; the Windows installer and Linux AppImage are unsigned. Compare your download with its platform's SHA-256 checksum file.

On Linux, download the AppImage and run:

    chmod +x Goosic-0.5.0-beta.5-linux-x86_64.AppImage
    ./Goosic-0.5.0-beta.5-linux-x86_64.AppImage
