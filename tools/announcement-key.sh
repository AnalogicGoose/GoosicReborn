#!/bin/sh
# Makes the key that signs announcements, once. The private half goes straight into the
# repository's ANNOUNCEMENTS_PRIVATE_KEY secret and, on a Mac, into the login Keychain as a backup,
# because GitHub never gives a secret back. It is never shown or written to a plain file. The
# public half is written into the source, for the next build of the apps. Run by the owner, from
# the repository's root, with `gh` signed in. See docs/ANNOUNCEMENTS.md.
set -eu

keychain_service=goosic-announcements-key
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

echo "The private key is in the repository's secrets."

# The backup comes last: if it fails, the new key already works. The key reaches `security` on its
# standard input, since arguments are visible to every process, and is read back to be sure.
if [ "$(uname)" = Darwin ]; then
    printf 'add-generic-password -U -a "%s" -s %s -w %s\n' \
        "$(id -un)" "$keychain_service" "$private" | security -i >/dev/null 2>&1 || true
    kept=$(security find-generic-password -a "$(id -un)" -s "$keychain_service" -w 2>/dev/null) \
        || kept=
    if [ "$kept" != "$private" ]; then
        echo "The login Keychain did not keep a backup. Unlock it and run this again with" >&2
        echo "--replace before $public_file is merged." >&2
        exit 1
    fi
    echo "A backup is in the login Keychain, as $keychain_service."
fi
echo "Commit $public_file through a pull request into development."
