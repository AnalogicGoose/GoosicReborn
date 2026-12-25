#!/bin/bash
# Builds Goosic's AppImage: one file that runs on any x86_64 Linux with glibc 2.35 or newer.
#
# Usage: bash apps/goosic-gpui/packaging/linux/build-appimage.sh <x.y.z | x.y.z-beta.N>
#
# Run it on Ubuntu 22.04, because a program needs at least the glibc it was built against. It
# leaves dist/Goosic-<version>-linux-x86_64.AppImage.
#
# WebKitGTK and GStreamer travel inside, because the web engine a distribution has may be of another
# version or absent. Only goosic-web-host uses them, so only it is started with their settings
# (web-host.sh); the shell and what it opens, a browser among them, keep the desktop's own.
set -euo pipefail

version=${1:?"Usage: build-appimage.sh <version>"}
version=${version#v}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[1-9][0-9]?)?$ ]] || { echo "Not a release version: $version" >&2; exit 2; }
[ "$(uname -sm)" = "Linux x86_64" ] || { echo "The AppImage is built on x86_64 Linux" >&2; exit 2; }

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
cd "$root"
id=io.github.analogicgoose.Goosic
system=/usr/lib/x86_64-linux-gnu
webkit=webkit2gtk-4.1
work=$root/target/appimage
app=$work/AppDir
tools=$work/tools
export APPIMAGE_EXTRACT_AND_RUN=1

fetch() {
    [ -x "$tools/$1" ] || curl -fsSL --retry 3 -o "$tools/$1" "$2"
    chmod +x "$tools/$1"
}
mkdir -p "$tools"
fetch linuxdeploy https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage
fetch appimagetool https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage

cargo build --release -p goosic-service
GOOSIC_VERSION=$version cargo build --release --manifest-path apps/goosic-gpui/Cargo.toml -p goosic-gpui -p goosic-web-host

rm -rf "$app"
install -Dm755 apps/goosic-gpui/target/release/goosic-gpui "$app/usr/bin/goosic"
install -Dm755 target/release/goosic-service "$app/usr/bin/goosic-service"
install -Dm755 apps/goosic-gpui/target/release/goosic-web-host "$app/usr/libexec/goosic-web-host"
install -Dm644 "$here/$id.metainfo.xml" "$app/usr/share/metainfo/$id.metainfo.xml"
install -Dm644 -t "$app/usr/share/licenses/goosic" LICENSE LICENSE-GPL-3.0 THIRD_PARTY_NOTICES.md
strip "$app/usr/bin/goosic" "$app/usr/bin/goosic-service" "$app/usr/libexec/goosic-web-host"

# What WebKit and GTK load by name at run time, which no list of linked libraries shows.
libs=$app/usr/lib/x86_64-linux-gnu
mkdir -p "$libs/gstreamer-1.0" "$libs/gio/modules"
cp -a "$system/$webkit" "$libs/"
cp "$system/gio/modules/libgiognutls.so" "$libs/gio/modules/"
# What WebKit plays a page's audio and video with. All of the plugins would bring barcode readers,
# cameras and half a desktop.
for plugin in alsa app audioconvert audiofx audiomixer audioparsers audiorate audioresample \
    audiotestsrc autodetect coreelements debugutilsbad gio icydemux id3demux interleave isomp4 \
    libav matroska mpegtsdemux mpg123 ogg opengl opus opusparse playback pulseaudio subparse \
    typefindfunctions videoconvert videofilter videoparsersbad videorate videoscale volume vorbis \
    vpx wavparse; do
    cp "$system/gstreamer-1.0/libgst$plugin.so" "$libs/gstreamer-1.0/" || echo "No GStreamer plugin: $plugin" >&2
done
cp "$system/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner" "$app/usr/libexec/"
cp -a "$system/gdk-pixbuf-2.0" "$libs/"
install -Dm644 -t "$app/usr/share/glib-2.0/schemas" /usr/share/glib-2.0/schemas/org.gtk.Settings.*.xml
glib-compile-schemas "$app/usr/share/glib-2.0/schemas"

# Every desktop has these, and its own fit its fonts and sound better. web-host.sh turns to them only
# where one is missing.
mkdir -p "$app/usr/lib/fallback"
cp -L "$system"/{libfribidi.so.0,libharfbuzz.so.0,libasound.so.2} "$app/usr/lib/fallback/"
# These hand calls to the graphics driver, and only among libraries of their own version.
cp -L "$system"/{libGLESv2.so.2,libGLdispatch.so.0,libEGL.so.1,libGL.so.1,libGLX.so.0,libOpenGL.so.0} \
    "$app/usr/lib/fallback/"

export NO_STRIP=1
"$tools/linuxdeploy" --appdir "$app" \
    --desktop-file "$here/$id.desktop" --icon-file "$here/$id.png" \
    --executable "$app/usr/bin/goosic" --executable "$app/usr/bin/goosic-service" \
    --deploy-deps-only "$app/usr/libexec" \
    --deploy-deps-only "$app/usr/lib/fallback" \
    --deploy-deps-only "$libs/$webkit" \
    --deploy-deps-only "$libs/$webkit/injected-bundle" \
    --deploy-deps-only "$libs/gstreamer-1.0" \
    --deploy-deps-only "$libs/gio/modules" \
    --deploy-deps-only "$(dirname "$(find "$libs/gdk-pixbuf-2.0" -name 'libpixbufloader-*.so' | head -1)")"

# The fallbacks stay as they are: web-host.sh says where theirs is, and OpenGL ES patches its own code
# as it runs, which an edited file does not survive.
# linuxdeploy says where the libraries are to what it copied, but not to what was already in place.
find "$app/usr/libexec" "$libs" -type f | while read -r file; do
    head -c4 "$file" | grep -q ELF || continue
    patchelf --set-rpath "\$ORIGIN/$(realpath --relative-to="$(dirname "$file")" "$app/usr/lib")" "$file"
done
install -Dm755 "$here/web-host.sh" "$app/usr/bin/goosic-web-host"

# WebKit finds its own helpers by an absolute path from when it was built. The path that replaces it
# must be exactly as long, or everything after it in the library moves; web-host.sh starts WebKit
# from the folder that makes it right.
library=$(readlink -f "$(find "$app/usr/lib" -name "lib$webkit.so.0" | head -1)")
size=$(stat -c %s "$library")
sed -i "s|/usr/lib/x86_64-linux-gnu/$webkit|././/lib/x86_64-linux-gnu/$webkit|g" "$library"
grep -aq "././/lib/x86_64-linux-gnu/$webkit" "$library" || { echo "WebKit's helper path was not found in it" >&2; exit 1; }
[ "$(stat -c %s "$library")" = "$size" ] || { echo "WebKit's library changed size" >&2; exit 1; }

# The picture loaders' list names each by its place on this machine; web-host.sh completes it.
loaders=$(find "$libs/gdk-pixbuf-2.0" -name loaders.cache)
sed "s|$system|@LIBS@|g" "$loaders" > "$loaders.in"
rm "$loaders"

install -Dm755 "$here/AppRun" "$app/AppRun"
mkdir -p dist
out=dist/Goosic-$version-linux-x86_64.AppImage
rm -f "$out"
ARCH=x86_64 VERSION=$version "$tools/appimagetool" --no-appstream "$app" "$out"
(cd dist && sha256sum "$(basename "$out")" > SHA256SUMS-linux.txt && cat SHA256SUMS-linux.txt)
# Anything still taken from this machine should be only what every desktop has.
find "$app" -type f -size +20M -exec ls -lh {} + | awk '{print $5, $9}'
ls -lh "$out"
