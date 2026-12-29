<!-- channel: experimental -->
# Goosic 0.5.0 beta 7

Two ways Goosic could close on its own, fixed.

Beta 7 is beta 6 with two fixes in the app. Everything new in [beta 5](https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.5.0-beta.5) and the Windows sign-in fix from [beta 6](https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.5.0-beta.6) are here too.

## Windows: Goosic stays open

The graphics driver restarts. Goosic should carry on.

Windows sometimes restarts the graphics driver while apps are running. Beta 6 closed when that happened on one laptop. Goosic now rebuilds its picture without the step that failed, and tries again until the graphics card is back.

## The mini player opens from the keyboard

Press the shortcut. Get the mini player.

On a Mac, opening the mini player with ⌥⌘M or from the Window menu closed Goosic instead. It now opens as it should. Pressing the same shortcut inside the mini player, on any system, had the same fault, and now leaves it open.

## What still needs hands-on testing

Automated tests cover the rule behind this fix, but nobody has yet put this build through a real graphics reset on Windows, so that is the check that matters most. The beta 6 sign-in fix has been tried with a real Google account on one Windows 11 laptop, where the account was still signed in after a restart. The PC where sign-in first failed has not tried it. Updating from 0.4.9, the tray and waking from sleep also still need a try on real computers. Editing playlist descriptions is still unavailable, and Windows and Linux offer only the web player's system media controls. Signed in, a song played from an album page can show no artist; that is fixed for 0.6.

## Install the beta

Choose Experimental in Settings for beta updates. The Stable channel remains on 0.4.9 for macOS and Windows. To install manually, extract the universal Mac ZIP and move Goosic to Applications, or use the Windows x64 installer or extracted portable ZIP. The Mac app is ad hoc signed; the Windows installer and Linux AppImage are unsigned. Compare your download with its platform's SHA-256 checksum file.

On Linux, download the AppImage and run:

    chmod +x Goosic-0.5.0-beta.7-linux-x86_64.AppImage
    ./Goosic-0.5.0-beta.7-linux-x86_64.AppImage
