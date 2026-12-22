#!/bin/sh
# Moves the lockfiles of the shells with a workspace of their own onto a release version.
#
# Usage: sh tools/align-linux-version.sh <x.y.z | x.y.z-beta.N>
#
# Run it from the top of a checkout; tools/bump-version.sh does. The GPUI shell, and the GTK shell on
# platform/linux, are Cargo workspaces of their own and lock the two shared crates they link,
# goosic-protocol and goosic-shell-support, at the root workspace's version. No other file moves.
set -eu

new=${1:-}
if ! printf '%s\n' "$new" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[1-9][0-9]?)?$'; then
    echo "Usage: sh tools/align-linux-version.sh <x.y.z | x.y.z-beta.N>" >&2
    exit 2
fi
for lock in apps/goosic-gpui/Cargo.lock apps/goosic-linux/Cargo.lock; do
[ -f "$lock" ] || continue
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
done
