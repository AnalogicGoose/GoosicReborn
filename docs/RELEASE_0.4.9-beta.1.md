<!-- channel: experimental -->
# Goosic 0.4.9 beta 1

A first look at Christmas on the native Mac and Windows players.

## A greeting on your time

Open Goosic during Christmas week and a frosted bough greets you.

From December 24 through December 31, the Mac and Windows apps offer the greeting once a year,
using the date where you are. It appears over the main window when it can do so without
interrupting a menu, another dialog or the player you have open. Choose **Back to the Music**
to dismiss it. The greeting does not ask playback to pause or switch tracks.

## Take another look

The lights stay up a little longer in Settings.

Choose **Settings › General › View Greeting** from December 1 through January 6. The bauble is
Goosic blue in light and dark appearance alike. Snow and lights are designed to hold still
with reduced motion, macOS Low Power Mode or Windows Efficiency mode.

## What has been checked

The Mac app opened its greeting by itself in the original hands-on test. Foreground motion,
Escape, reduced motion and reopening from Settings still need a Mac check. The 394 Windows presentation tests passed. The first screenshot run showed a missing Windows
App Runtime notice, not the greeting; a separate self-contained debug launch never exposed a
verifiable Goosic window. Neither is visual acceptance of the packaged Windows build.

## Downloads and installation

This is a proposed Experimental-channel test, not a stable update. No beta package or update
feed is being published by this change. A newer 0.5 installation should not be downgraded to try it. The current stable download
is [Goosic 0.4.8](https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.4.8).
Linux development continues on the experimental 0.5 line; this maintenance release does
not introduce a Linux build.

For a published Mac build, extract the universal ZIP and move Goosic to Applications. If
macOS blocks the first open, use **System Settings › Privacy & Security › Open Anyway**.
On Windows, use the x64 installer or fully extract the portable ZIP; SmartScreen may show
**More info › Run anyway** for these unsigned downloads. Verify the release’s SHA-256
checksums before installing.
