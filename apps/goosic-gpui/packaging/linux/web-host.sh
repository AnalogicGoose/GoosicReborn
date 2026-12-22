#!/bin/sh
# Starts goosic-web-host with the WebKitGTK and GStreamer that came in the AppImage, whose place
# changes with every launch. `exec` keeps the shell's pipes and its hold on the process.
usr=$(dirname "$(dirname "$(readlink -f "$0")")")
libs=$usr/lib/x86_64-linux-gnu
cache=${XDG_CACHE_HOME:-$HOME/.cache}/goosic
mkdir -p "$cache"

export GIO_MODULE_DIR="$libs/gio/modules"
export GSETTINGS_SCHEMA_DIR="$usr/share/glib-2.0/schemas"
export GST_PLUGIN_SYSTEM_PATH_1_0="$libs/gstreamer-1.0"
export GST_PLUGIN_PATH_1_0=
export GST_PLUGIN_SCANNER_1_0="$usr/libexec/gst-plugin-scanner"
export GST_REGISTRY_1_0="$cache/gstreamer-registry.bin"
loaders=$(echo "$libs"/gdk-pixbuf-2.0/*/loaders.cache.in)
if sed "s|@LIBS@|$libs|g" "$loaders" > "$cache/pixbuf-loaders.cache"; then
    export GDK_PIXBUF_MODULE_FILE="$cache/pixbuf-loaders.cache"
fi

# What this system does not have, from what came along (build-appimage.sh).
rm -rf "$cache/libraries"
missing=$(ldd "$usr/libexec/goosic-web-host" "$libs/gstreamer-1.0/libgstalsa.so" 2>/dev/null |
    awk '/not found/ { print $1 }' | sort -u)
# WebKit opens OpenGL ES by name, so nothing lists it. The rest go with it, since they work only among
# themselves; the driver behind them is still the system's.
PATH=$PATH:/sbin:/usr/sbin ldconfig -p 2>/dev/null | grep -q 'libGLESv2\.so\.2 ' ||
    missing="$missing libGLESv2.so.2 libGLdispatch.so.0 libEGL.so.1 libGL.so.1 libGLX.so.0 libOpenGL.so.0"
for name in $missing; do
    [ -e "$usr/lib/fallback/$name" ] || continue
    mkdir -p "$cache/libraries"
    ln -sf "$usr/lib/fallback/$name" "$cache/libraries/$name"
    # The second is for what these need in turn.
    export LD_LIBRARY_PATH="$cache/libraries:$usr/lib"
done

# WebKit's helpers are named from here (build-appimage.sh).
cd "$usr" || exit 1
exec "$usr/libexec/goosic-web-host" "$@"
