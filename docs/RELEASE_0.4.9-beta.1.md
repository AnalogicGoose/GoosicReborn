<!-- channel: experimental -->
# Goosic 0.4.9 beta 1: Christmas Update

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

On a [foreground Mac using the original native sheet](https://github.com/AnalogicGoose/GoosicReborn/actions/runs/51856805457), the snow moved with Reduce Motion off and held still with it on. The greeting opened automatically, Escape closed it, Settings opened it again, and Return dismissed it. It did not repeat after relaunch.

On the [packaged Windows app](https://github.com/AnalogicGoose/GoosicReborn/actions/runs/51855274347/job/160317343875), the bough, blue ornament and snow were visible in both a 1000×696 light window and a 640×640 dark window. The wide greeting animated; Efficiency mode held the narrow greeting still. Both keyboard dismissals worked and the greeting stayed dismissed after restarting. These checks used clean desktop sessions without an account or music playing.

## Downloads and installation

This is the Experimental-channel beta of the native 0.4 line for Mac and Windows, not a stable update. Find published packages and checksums on [Goosic releases](https://github.com/AnalogicGoose/GoosicReborn/releases). A newer 0.5 installation should not be downgraded to try this beta. Linux stays on the separate 0.5 line.

For macOS, extract the universal ZIP and move Goosic to Applications. If macOS blocks the
first open, use **System Settings › Privacy & Security › Open Anyway**. On Windows, use the
x64 installer or fully extract the portable ZIP. SmartScreen may show **More info › Run
anyway** for an unsigned download. Verify the release’s SHA-256 checksums before installing.
