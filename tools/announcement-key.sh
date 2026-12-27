#!/bin/sh
# Makes the key that signs announcements, once. The private half goes straight into the
# repository's ANNOUNCEMENTS_PRIVATE_KEY secret and is never shown or written to disk; the public
# half is written into the source, for the next build of the apps. Run by the owner, from the
# repository's root, with `gh` signed in. See docs/ANNOUNCEMENTS.md.
set -eu

public_file=crates/goosic-shell-support/announcements.pub
[ -f "$public_file" ] || { echo "Run this from the repository's root." >&2; exit 1; }
if [ -s "$public_file" ] && [ "${1:-}" != "--replace" ]; then
    echo "There is already a key. Replacing it silences every copy built with the old one;" >&2
    echo "pass --replace if that is what you want." >&2
    exit 1
fi
gh auth status >/dev/null

cargo build --locked --quiet -p goosic-shell-support --example announcements
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
private=$(target/debug/examples/announcements keygen 2>"$work/public")
printf '%s' "$private" | gh secret set ANNOUNCEMENTS_PRIVATE_KEY
cp "$work/public" "$public_file"

echo "Done. The private key is in the repository's secrets."
echo "Commit $public_file through a pull request into development."
