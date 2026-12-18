<!-- channel: experimental -->
# Goosic 0.4.8 beta 5

An experimental update for Mac, Windows and Linux. Stable remains on 0.4.7.

Linux moves onto the published SparkGlass release.

## Linux: SparkGlass as a real dependency

One stable release, no vendored copy.

The Linux shell now depends directly on the published `spark_glass` v0.1.0 release crate
instead of carrying its own copied files inside the repository. It pins the stable release
tag with default `gl` features only — never `experimental`, `reference`, or `test-features` —
so Macroquad and test windows stay out of the Flatpak bundle. The shell also uses SparkGlass's
fallible renderer setup (`GlGlassRenderer::try_new`) and shared tint scaling
(`preset_with_tint`), and desktop GLSL 1.50 translation and the non-stacking capsule outline
now live upstream.

This change has been verified by automated builds, tests, and the offline Flatpak build; it
still needs a live desktop visual check on Linux.

## Mac and Windows

Unchanged from 0.4.8 beta 4. Both platforms ship alongside Linux so every platform stays on
one version and carries the wake-pause and Discord status improvements from beta 4.

## Try the beta

Choose Experimental in Settings to receive beta updates.

For a manual installation, use the Windows installer or portable ZIP, or unzip the
universal Mac build and move Goosic to Applications. On Linux, install the x86_64
Flatpak bundle:

    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    flatpak install --user Goosic-0.4.8-beta.5-linux-x86_64.flatpak
    flatpak run io.github.analogicgoose.Goosic

The Mac app is ad hoc signed and the Windows installer and Linux bundle are unsigned, so
your system may ask you to confirm the first launch. The Linux bundle is not on Flathub.
Each download has its SHA-256 checksum in the release's checksum files.
