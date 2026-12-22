#!/bin/sh
# Succeeds when the only change from <before> to <after> is the release version, as
# tools/bump-version.sh makes it, apart from documentation.
#
#   sh tools/version-only-change.sh <before> <after>
#
# CI uses this to skip rebuilding a version freeze: the tree before it already passed, and the
# freeze moves a version string and adds notes, which cannot break a build. The release workflow
# still tests the frozen tree in full, beside packaging, so nothing ships untested.
#
# "Only the version" is checked line by line rather than trusted from file names: every changed
# line outside documentation must be a line of <before> with the old version replaced by the new
# one, in the files bump-version.sh writes, and nowhere else.
set -eu

before=${1:?usage: version-only-change.sh <before> <after>}
after=${2:?usage: version-only-change.sh <before> <after>}

version_at() {
    git show "$1:Cargo.toml" | sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\([^"]*\)"/\1/p'
}
old=$(version_at "$before")
new=$(version_at "$after")
if [ -z "$old" ] || [ -z "$new" ] || [ "$old" = "$new" ]; then
    echo "The workspace version did not move."
    exit 1
fi

# The files bump-version.sh writes. Anything else changing, documentation aside, is real work.
versioned="Cargo.toml Cargo.lock apps/goosic-gpui/Cargo.lock apps/goosic-linux/Cargo.lock apps/goosic-windows/build-installer.ps1 apps/goosic-windows/package.ps1 tools/package-macos.sh"
for file in $(git diff --name-only --no-renames "$before" "$after"); do
    case "$file" in
        docs/*) continue ;;
    esac
    case "$file" in
        */*) ;;
        *.md) continue ;;
    esac
    case " $versioned " in
        *" $file "*) ;;
        *)
            echo "$file changed, and it is not a version default."
            exit 1
            ;;
    esac
done

# Each removed line, with the old version replaced by the new one, must be the added line in the
# same place. Comparing whole lists keeps the order, so a moved or extra line fails too.
o=$(printf '%s' "$old" | sed 's/[].[^$*\/]/\\&/g')
# shellcheck disable=SC2086
changes=$(git diff -U0 --no-color "$before" "$after" -- $versioned)
removed=$(printf '%s\n' "$changes" | grep '^-' | grep -v '^---' | sed 's/^-//' | sed "s/$o/$new/g")
added=$(printf '%s\n' "$changes" | grep '^+' | grep -v '^+++' | sed 's/^+//')
if [ "$removed" != "$added" ]; then
    echo "A versioned file changed in more than its version."
    exit 1
fi
echo "Only the version moved, $old to $new."
