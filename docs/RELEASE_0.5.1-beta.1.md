<!-- channel: experimental -->
# Goosic 0.5.1 beta 1

Everything built since 0.5.0, on the 0.5 line.

This beta carries the work merged into development since the stable 0.5.0 release: menus that open from what you pressed, a queue that is kept, clearer words, better lyrics, and fixes for small windows. Nothing here has been used on a real Windows PC or Linux desktop yet, so this is an experimental beta.

## One blend for every menu

Menus open out of what you pressed.

Menus, dialogs, Quick Search and notices now grow out of the control that opened them and fold back into it, on springs that keep their speed when you interrupt them. A menu whose cover has gone folds away where it was opened, instead of floating over the next page.

## The way back keeps every queue

Every queue you left is one press away.

Press the round piece of glass beside the player and it opens into a list of the queues you left, newest first, each with the song and the moment you stopped at. Goosic keeps the last twenty for each account, even after you quit. Every queue you replace is kept, however briefly it played, and Clear can be undone.

## The cover is the page

The full player and album pages take their colors from the cover.

The full player has a new layout, with the cover and the controls together. The cover dissolves into colors carried on from its own border across the whole window, and one song's cover melts into the next. Album and playlist pages are lit by their cover's border in the same way.

## Lyrics that stay put

A song without lyrics no longer hides the next song's.

When one song has no lyrics, the following songs still get theirs, and the lyrics button searches again. The column no longer shakes when a line out of sight reaches its edge. Lyrics also settle at half a device pixel as they scroll, and stop moving at once when Reduce Motion is on.

## The best timed lyrics

A copy that follows each word, where one exists.

When the exact match for a song does not follow every word, Goosic also asks the lyrics search, for at most four seconds. It shows a copy timed more closely only when that copy is for the same song: within two seconds of the recording's length, and sharing at least seven in ten of its different words. Remixes, translations and other songs are turned away, and the exact match is shown when nothing better qualifies.

## Words you can read

Clear over photos, covers and glass.

Home's small names get a soft shade where a photo is bright, and none where it is calm. Words on the player, the sidebar, the lyrics and Up Next have no shade behind them, because the glass already softens what is under it. Search's filter names and its hint stay readable over bright and dark covers, and the window no longer shows a dark rim over a song's colors. A photo behind the pages has a Blur slider beside Dim.

## Small windows and floating panels

Nothing is cut off, and every album lines up.

A long artist name fits in two lines, clear of the portrait. What's New always keeps its headline and buttons. The floating Lyrics and Up Next panels have round corners, a whole shadow, and readable words. A click in a search field lands where the pointer is. About opens under the row of buttons. An unavailable song leaves its place in the album's column.

## Glass and scrolling like the Mac app

The sidebar follows the Liquid Glass setting.

Sidebar and side-panel glass now follow the Liquid Glass setting, as the SwiftUI app's did. The pointer stays an arrow over buttons, rows, cards and links, and changes only over editable text and window edges. Scrolling stretches past the end of a page and springs back, and a mouse wheel stops at the end. With Reduce Motion on, nothing stretches. Buttons over a cover are nearly solid discs without a rim. On Windows and Linux, floating glass goes flat while you are in another app, as it does on a Mac.

## Keyboard and queue details

Arrows reach the player's shortcuts while a control has focus.

When a segmented control has focus, the arrow keys with a modifier reach the window's transport shortcuts. Typing in Queue Find is protected in the mini, main and full players. Menu actions that are out of date are ignored, and keyboard selection is more stable in long menus.

## The details

- Quick Search sizes its results to the space the window has.
- Each redraw does less work. No speed figure was measured for this beta.
- On a Mac in debug mode, Preview Windows draws the shell as on Windows, so layout faults show before a Windows build exists. It does not replace a check on Windows.

## What still needs a live check

Nobody has used this beta on a real Windows PC or a Linux desktop. Both build and pass their automated tests, but nobody has seen this version running there.

The scrolling was tested with simulated gestures, not with a trackpad, so its feel under fingers is not checked. Several changes were merged while their own checks in the running app were still to do, including the lyric and Quick Search sizing, the text-field hit testing and the redraw changes. Changing the Liquid Glass setting while the app is open has not been checked either.

Goosic froze once on a Mac during development, just after the sidebar was opened and Search was pressed. A likely cause was changed, but the freeze was never reproduced, so it is not confirmed fixed. If it happens to you, please report it.

Google sign-in on a Mac still does not support passkeys. Windows and Linux still rely on the web player for system media controls. Editing playlist descriptions is still unavailable.

## Install the beta

Choose **Experimental** in Settings to receive beta updates. The Stable channel stays on 0.5.0. To install by hand, extract the universal Mac ZIP and move Goosic to Applications, or use the Windows x64 installer or the portable ZIP. The Mac app is ad hoc signed, and the Windows installer and Linux AppImage are unsigned. Compare each download with its platform's SHA-256 checksum file before opening it.

On Linux, download the AppImage to a folder you can write to and run:

    chmod +x Goosic-0.5.1-beta.1-linux-x86_64.AppImage
    ./Goosic-0.5.1-beta.1-linux-x86_64.AppImage
