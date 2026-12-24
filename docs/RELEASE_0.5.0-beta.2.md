<!-- channel: experimental -->
# Goosic 0.5.0 beta 2

Lighter on your battery, and Windows gets its buttons back. An experimental release for macOS, Windows and Linux. Stable stays at 0.4.8.

## Windows: the buttons at the top work

Click them, and they do what they say.

In beta 1, Collapse sidebar, Back and the mini player's buttons did nothing on Windows, and clicking one quickly could maximize the window. Windows was taking those clicks for its own title bar. Now the buttons get them, and the rest of the strip still moves the window.

## The same look, for less work

Goosic redraws only what changed.

A moving lyric no longer redraws the whole window, long songs lay out only the lines near what you see, and on Windows the app sleeps when there is nothing to draw. On the Windows laptop we tested, Goosic used about 80% less processor time sitting idle, and roughly a quarter less with lyrics or the full player open. On the Mac we tested, lyrics and the full player took about half the processor power they did in beta 1. These are short measurements on two computers, not battery tests.

## Performance mode

A plainer Goosic, when you want to save more.

Turn on Performance mode in Settings, General, and a flat tint takes the place of the glass, lyrics lose their blur and glow, and the full player's colors hold still. It is off until you choose it.

## The whole cover, in the full player

Nothing cropped.

The full player now shows the entire cover, with its edges softened into the moving colors around it.

## Mac: a sidebar that matches the system

Apple's own sidebar glass.

On macOS 26 and later, the sidebar and the lyrics and Up Next panel now use the same glass Apple uses for sidebars, so they stand apart from the page as they do in other Mac apps.

## What is not here yet

- **Windows and Linux:** closing the window ends Goosic, there is no tray icon, and the system's media controls offer only what the built-in web player gives them.
- **Everywhere:** you cannot edit a playlist's description.
- **Linux:** the app needs an x86_64 system with glibc 2.35 or later, such as Ubuntu 22.04.

If you rely on any of these, stay on 0.4.8 for now.

## Testing

The Windows buttons were clicked with a real mouse pointer on a Windows 11 laptop, in a build from before the fix and one with it. The lyrics, the full player and Performance mode were looked at on the same laptop, and the new sidebar and Performance mode on a Mac. All of that used stand-in playback. Still to be tried by hand: real songs with a real account in this version, the packaged downloads, a real Linux desktop with sound, an Intel Mac, screen readers, and more than one display.

## Try the beta

Choose Experimental in Settings to receive beta updates. Installed copies that already follow Experimental are offered this one.

For a manual installation, use the Windows installer or portable ZIP, or unzip the universal Mac build and move Goosic to Applications. On Linux:

    chmod +x Goosic-0.5.0-beta.2-linux-x86_64.AppImage
    ./Goosic-0.5.0-beta.2-linux-x86_64.AppImage

The Mac app is ad hoc signed, and the Windows installer and the AppImage are unsigned, so your system may ask you to confirm the first launch. Each download has its SHA-256 checksum in the release's checksum files.
