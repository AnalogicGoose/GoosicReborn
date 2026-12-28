<!-- channel: experimental -->
# Goosic 0.5.0 beta 6

Signing in on Windows, fixed.

Beta 6 is beta 5 with one fix in the app. Everything new in [beta 5](https://github.com/AnalogicGoose/GoosicReborn/releases/tag/v0.5.0-beta.5) is here too.

## Windows: your sign-in stays

Google says yes. Now Goosic does too.

Signing in on Windows no longer fails after Google has accepted you. Beta 5 could close the sign-in window and then say it couldn't finish, because Windows was still holding the new profile's files. Goosic now waits for them, for up to 20 seconds. If a sign-in still can't be kept, the log names the step that failed. macOS and Linux never had this fault.

## What still needs hands-on testing

An automated test on Windows reproduces the fault and passes with the fix. Nobody has yet signed in with a real Google account on an installed Windows copy of this build, so that is the check that matters most. Playback, updating from 0.4.9, the tray and waking from sleep also still need a try on real computers. Editing playlist descriptions is still unavailable, and Windows and Linux offer only the web player's system media controls. Signed in, a song played from an album page can show no artist; that is fixed for 0.6.

## Install the beta

Choose Experimental in Settings for beta updates. The Stable channel remains on 0.4.9 for macOS and Windows. To install manually, extract the universal Mac ZIP and move Goosic to Applications, or use the Windows x64 installer or extracted portable ZIP. The Mac app is ad hoc signed; the Windows installer and Linux AppImage are unsigned. Compare your download with its platform's SHA-256 checksum file.

On Linux, download the AppImage and run:

    chmod +x Goosic-0.5.0-beta.6-linux-x86_64.AppImage
    ./Goosic-0.5.0-beta.6-linux-x86_64.AppImage
