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
install -Dm755 "$here/web-host.sh" "$app/usr/bin/goosic-web-host"
install -Dm644 "$here/$id.metainfo.xml" "$app/usr/share/metainfo/$id.metainfo.xml"
install -Dm644 -t "$app/usr/share/licenses/goosic" LICENSE LICENSE-GPL-3.0 THIRD_PARTY_NOTICES.md
strip "$app/usr/bin/goosic" "$app/usr/bin/goosic-service" "$app/usr/libexec/goosic-web-host"

# What WebKit and GTK load by name at run time, which no list of linked libraries shows.
libs=$app/usr/lib/x86_64-linux-gnu
mkdir -p "$libs/gstreamer-1.0" "$libs/gio/modules"
cp -a "$system/$webkit" "$libs/"
cp "$system/gio/modules/libgiognutls.so" "$libs/gio/modules/"
cp "$system"/gstreamer-1.0/libgst*.so "$libs/gstreamer-1.0/"
# Capture, network and visual plugins Goosic never uses, some of which pull in half a desktop.
( cd "$libs/gstreamer-1.0"
  rm -f libgst{gtk,qmlgl,jack,dv1394,shout2,video4linux2,ximagesrc,aasink,cacasink,twolame,lame,oss4,ossaudio}.so )
cp "$system/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner" "$app/usr/libexec/"
cp -a "$system/gdk-pixbuf-2.0" "$libs/"
install -Dm644 -t "$app/usr/share/glib-2.0/schemas" /usr/share/glib-2.0/schemas/org.gtk.Settings.*.xml
glib-compile-schemas "$app/usr/share/glib-2.0/schemas"

export NO_STRIP=1
"$tools/linuxdeploy" --appdir "$app" \
    --desktop-file "$here/$id.desktop" --icon-file "$here/$id.svg" \
    --executable "$app/usr/bin/goosic" --executable "$app/usr/bin/goosic-service" \
    --executable "$app/usr/libexec/goosic-web-host" \
    --executable "$app/usr/libexec/gst-plugin-scanner" \
    --deploy-deps-only "$libs/$webkit" \
    --deploy-deps-only "$libs/$webkit/injected-bundle" \
    --deploy-deps-only "$libs/gstreamer-1.0" \
    --deploy-deps-only "$libs/gio/modules" \
    --deploy-deps-only "$(dirname "$(find "$libs/gdk-pixbuf-2.0" -name 'libpixbufloader-*.so' | head -1)")"

# WebKit finds its own helpers by an absolute path from when it was built. `././` is as long as
# `/usr`, and web-host.sh starts it from the folder that makes it right.
library=$(readlink -f "$(find "$app/usr/lib" -name "lib$webkit.so.0" | head -1)")
sed -i "s|/usr/lib/x86_64-linux-gnu/$webkit|././lib/x86_64-linux-gnu/$webkit|g" "$library"
grep -aq "././lib/x86_64-linux-gnu/$webkit" "$library" || { echo "WebKit's helper path was not found in it" >&2; exit 1; }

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
ls -lh "$out"
