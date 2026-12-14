#!/bin/sh
# Moves the Linux shell's lockfile onto a release version.
#
# Usage: sh tools/align-linux-version.sh <x.y.z | x.y.z-beta.N>
#
# Run it from the top of a checkout. The GTK shell in apps/goosic-linux is its own Cargo workspace
# and locks the two shared crates it links, goosic-protocol and goosic-shell-support, at the
# root workspace's version. tools/bump-version.sh moves the root workspace, so after a release is
# merged into platform/linux this moves the shell's lock to match; the Flatpak builds offline
# from that lock. The shell itself reports the root workspace's version, read at build time, so
# no other file moves. Without apps/goosic-linux, as on development, it does nothing.
set -eu

new=${1:-}
if ! printf '%s\n' "$new" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[1-9][0-9]?)?$'; then
    echo "Usage: sh tools/align-linux-version.sh <x.y.z | x.y.z-beta.N>" >&2
    exit 2
fi
lock=apps/goosic-linux/Cargo.lock
[ -f "$lock" ] || exit 0

tmp=$(mktemp)
awk -v version="$new" '
    { print }
    /^name = "goosic-(protocol|shell-support)"$/ {
        if ((getline line) > 0) {
            if (line ~ /^version = "/) line = "version = \"" version "\""
            print line
        }
    }
' "$lock" > "$tmp"
cat "$tmp" > "$lock"
rm -f "$tmp"
