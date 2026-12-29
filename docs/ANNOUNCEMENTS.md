# Announcements and feature switches

Since 0.6 the GPUI shell reads one small signed file while it runs, so the owner can tell listeners
something, or leave a broken feature off, without a new build. The file carries data and never code.
Anything that needs new code still needs an update, and the SwiftUI and WinUI apps, which take fixes
only, do not read it.

## Setting it up, once

Run `sh tools/announcement-key.sh` from the repository's root with `gh` signed in. It stores the
private key as the `ANNOUNCEMENTS_PRIVATE_KEY` Actions secret without showing it, and writes the
public key into `crates/goosic-shell-support/announcements.pub`, which goes into `development`
through a pull request. While that file is empty, a build asks for nothing. GitHub offers the form
described below only once `.github/workflows/announce.yml` is on `main`, which the 0.6 deployment
brings.

GitHub never shows a secret again once it is stored, so on a Mac the script also keeps a backup of
the private key in the login Keychain, under the name `goosic-announcements-key`. If the secret is
deleted, or the repository moves, put the same key back from that Mac:

```sh
security find-generic-password -s goosic-announcements-key -w | gh secret set ANNOUNCEMENTS_PRIVATE_KEY
```

Run it exactly like that, as one line: without the second half, the first prints the key.

## Publishing

Open **Actions → Publish announcement → Run workflow**. `announce` takes a title, a message, a last
day and optionally a link; the run's log prints the announcement's id. `remove` takes that id.
`switch-off` and `switch-on` take a feature: `lyrics` (no new lyrics lookups), `discordStatus`
(nothing is shared to Discord) or `libraryEdits` (no ratings, subscriptions or playlist changes).
Playback cannot be switched off from here; what plays is `goosic-core`'s to decide.

Running apps read the file shortly after launch and every four hours, and GitHub caches it for five
minutes, so a change is not instant. To see one before listeners do, tick **Preview only** and start
a build that carries the public key with `GOOSIC_ANNOUNCEMENTS_PREVIEW=1`.

The form can target one system. The file format can also limit an entry to a range of build numbers,
which the form does not offer yet.

## What a copy believes

The rules are `goosic_shell_support::announcements`. A file is read only when its Ed25519 signature
matches the built-in key, it is at most 64 KiB, and its sequence number is not older than the one
already held. A field or feature a build does not know costs only that entry. A title is at most 80
characters and a message 600, both plain text, and a link can only lead to Goosic's repository on
GitHub. Offline, or when the published file is bad, the last good copy holds; every announcement
has a last day, so none stays forever.

Rolling back is publishing again: remove the announcement or switch the feature on. Each publication
gets a higher number, so an old file cannot be replayed over a newer one on a copy that has seen it.
The `updates` branch keeps every version.

## Who can publish, and what listeners give away

Anyone who can run workflows or change them in this repository can publish, assistants included.
No assistant publishes or runs the key script unless the owner asks for that publication. If the key
leaks, `sh tools/announcement-key.sh --replace` makes a new one; copies built with the old key
keep believing it until they update.

The request carries no account, cookie, identifier or version, and which entries apply is decided on
the listener's computer. GitHub sees the address and time, as with update checks. There are no
statistics. **Settings → Show announcements** hides the cards. The file is still read with it off,
so that a switch for a broken feature reaches everyone.
