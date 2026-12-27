# Releasing

There are two kinds of build here, and only one of them is a deployment.

A **deployment** is a release branch → `main`, described in [BRANCHING.md](BRANCHING.md). It is what
"shipped" means, and it happens when the trunk is coherent on every platform it claims.

A **test build** is a download for platform acceptance that no installed copy is offered. A push to
`test-build/<anything>` makes one of every package; see *Replacing the native apps with the GPUI
shell*. Earlier ones were published as `-macos-alpha.N` and `-linux-alpha.N` pre-releases.

Every release carries all three platforms under one tag: the macOS app, the Windows installer
and portable ZIP, and the Linux AppImage. Since 0.5.0 beta 1 all of them are the GPUI shell, built
from the tag. A beta is experimental on all three, and its notes say what each platform's acceptance evidence is.

## The release cycle

A release is a train that leaves on a schedule. The shape is borrowed from Apple, which is reported
to build its systems in milestones of four weeks of coding followed by four of convergence, when the
features are integrated and stabilised. Goosic keeps the shape but not the length, because its own
history says the work moves in hours, not weeks. Of the 152 feature and fix pull requests merged
into `development` up to 0.4.8 beta 7, half merged within 12 minutes of being opened and three
quarters within an hour. Work arrives in bursts: a busy day merges five to twenty-four pull
requests, and quiet days sit between them. So a train is measured in days.

It has two lanes. **Features go into `development`, which is always open.** **Fixes to the version
about to ship go into its release branch, `release/<x.y>`.** Until 24 December 2026 there was one:
`development` froze at a beta, and every finished feature waited for the stable release. The owner
builds features with one assistant while the others fix, so the freeze stopped half of the work to
protect the other half, which a branch of its own does without stopping anything.

What the history also shows is where the time was missing. Twenty stable releases came out between
21 September and 26 November, one every three to four days, and several needed a correction straight
away: 0.2.6 came 23 minutes after 0.2.5, 0.4.0 five hours after 0.3.2, and 0.4.5 eighteen hours
after 0.4.4. The one release that settled was 0.4.7. Its last beta came out on 26 November, only a
handful of small changes followed over ten days, and it shipped as stable on 6 December. 0.4.8 went
the other way. A feature merged eleven minutes after beta 1 froze, and seven betas followed in six
days, each one both fixing the last and adding something new, beta 7 a whole new mini player. A beta
that adds features cannot become the stable release, because nobody has used its new parts yet. The
building was never slow; the settling was skipped.

**Building goes on in `development` all the time.** Features merge as they are finished, each with
both macOS and Windows parts, as AGENTS.md requires. When enough has gathered,
`sh tools/release.sh <x.y>.0-beta.1` cuts `release/<x.y>` from `development`, freezes the version
there and publishes the first beta on the experimental channel. `development` carries straight on
with the version after.

**From then until the stable release, the release branch takes fixes only.** A fix makes the release
do what its notes already say. Any change a person would notice that the notes do not mention is a
feature, however small, and goes into `development`. A fix is cut from the release branch, never
from `development`, because a branch cut there brings every feature merged since:

```sh
sh tools/agent-worktree.sh codex fix/<slug> release/<x.y>
```

**Every fix is carried into `development`.** Each push to a release branch starts the *Carry fixes
forward* workflow, which opens a pull request from it into `development` and merges it once CI
passes. When both lanes changed the same lines the workflow fails and leaves the pull request open.
Whoever made the fix then cuts `fix/carry-<x.y>` from `development`, merges the release branch into
it, and asks whoever built the feature when it is not plain what the fix means there. Never settle
it by dropping one side. `sh tools/release.sh carry <x.y>` does the same as the workflow by hand,
and a new release branch cannot be cut while an older one holds a fix `development` lacks.

**A bug belongs to one lane and one owner.** If the beta has it, it is fixed on the release branch.
If only `development` has it, it came with a feature that has not shipped, and whoever builds that
feature fixes it there. It is claimed on its GitHub issue before work starts, so two assistants
never fix the same thing. A stable version's bug is fixed on the same branch and ships as the next
patch, which has betas of its own; the branch stays for that and is not pruned.

**The fix days are for hands-on use.** Install the packaged beta on a Mac and a Windows machine
and listen to it, because CI cannot see a release the way a listener does. Each bug found gets a
fix, and the fixes go out as at most one beta a day, so every beta has had some listening before
the next replaces it. Each beta's notes say what was checked by hand and what was not.

**The stable release follows three quiet days.** It ships when the last beta has been in daily
use for three days with no new bug against macOS or Windows, so the earliest a train can reach
stable is about a week after it started. The stable version is the same tree as that beta with
only the version changed, which is the version-only freeze described in *Why a release is fast*,
so what reaches stable listeners is exactly what was tested. A new bug restarts the three days
after its fix lands. If the quiet days do not come, the train is late, and building goes on beside
it. A late release is allowed to slip. What it may never do is grow.

**Each train has a GitHub milestone** named after its version. Anything in it that has not merged when
the release branch is cut moves to the next one. Work too large for one train stays on its feature
branch and merges only when it is complete on both platforms. Goosic has no runtime switch to hide a
half-built feature inside a release. Until one is built, unfinished work never merges into
`development`. Small features merged often also keep the two lanes from drifting far enough apart to
conflict.

**None of this is optional, and it is checked by machine.** `tools/release.sh` asks
`tools/release-train.sh` before every freeze. The check refuses a new version's first beta while the
previous version is still in its betas (a patch answers only to its own `x.y`), a beta less than a day after the one before it, and a
stable release less than three days after its last beta or with anything but documentation
changed on its release branch since that beta. The Release train workflow runs the same script on
every pull request. Into a release branch it refuses a `feature/` branch that changes `crates/`,
`apps/` or the Cargo files, and any branch that carries commits of `development`. An emergency the
owner approves can pass with `GOOSIC_TRAIN_OVERRIDE=<reason>` on the release command, or the
`train-override` label on a pull request. Section 10 of AGENTS.md says no assistant sets either on
its own. `sh tools/test-release-lanes.sh` rehearses all of it, a whole pretend release included, in
a throwaway repository, and the workflow runs that too.

0.4.8 was the first train with a feature freeze, and 0.5.0 is the first with a branch of its own.

## Making one

A release is one command and one click, run from any clean checkout on a Mac. The command can be
repeated: it finds what an earlier run already did and carries on, so a run cut short by a failed
check or a closed laptop is resumed by running it again.

1. **Write `docs/RELEASE_<version>.md`**, in the style described in AGENTS.md. It can sit
   uncommitted in the checkout; the next step commits it. Before freezing the release, update
   the README on its release branch, or on `development` before a first beta cuts one, for the version being shipped. Check its platform availability,
   downloads, installation instructions and features against the release. For a pre-release,
   identify it as experimental and retain the current stable version as the stable download.
2. **`sh tools/release.sh <version>`**, where the version is `x.y.z` or `x.y.z-beta.N`, carries the
   release to its draft. It first asks the updaters already published whether they would offer it
   (see *Asking installed copies first*) and warns if the last release never reached the Mac feed.
   It cuts `release/<x.y>` from development for a version's first beta, or uses the one there is. It
   cuts `release/<version>` from that for the freeze, runs `tools/bump-version.sh` there, adds the notes,
   and merges the freeze pull request when CI passes, which takes seconds when nothing but the
   version and documentation changed (see *Why a release is fast* below). It then opens the
   deploy pull request from `release/<x.y>` into main, asks Codex to review it, waits for the verdict,
   and ships when Codex found nothing: it merges the deploy pull request once its CI is green. A
   Codex finding stops it before shipping, with the review's link; fix what blocks the release, as
   *Codex reviews the release* says, and run the command again. `sh tools/release.sh prepare
   <version>` stops once the deploy pull request is open, and `sh tools/release.sh ship <version>`
   ships it after a person has read the review.
3. **The release workflow builds the draft.** It sees a version on main that has no tag, tags the
   merge `v<version>` itself, and then works on everything at once: it tests the tagged tree on
   macOS and Windows, builds the Windows installer and portable ZIP and the universal macOS app,
   verifies the Mac bundle's signature and architectures, builds the Linux AppImage, and asks the
   published updaters again. The draft, with the three checksum files, is made only when every one
   of those passed. A release missing one platform would still read as the release for all three,
   so there is no draft without all of them.
4. **Inspect the draft and publish it.** This stays a person's click on purpose: publication starts
   the `Update feed` workflow, which makes the Windows and Linux updaters offer the version, and
   nothing undoes that quietly. Describe each
   platform according to its actual release status and acceptance evidence.
5. **The Mac update feed workflow** puts the release in front of installed Macs, and publishing
   starts it. Publishing alone does not reach a Mac: every installed copy reads
   `updates/macos-alpha.xml` from `development`. The workflow runs `tools/release.sh feed`, which
   downloads the published ZIP, reads the app's `CFBundleVersion`, signs the ZIP with Sparkle's
   `sign_update` and the key in the `SPARKLE_PRIVATE_KEY` secret, checks the signature against
   the public key inside the downloaded app, adds an item to the feed, and merges it into
   `development` when CI is green. The item goes to the top, and a release whose build is not above
   the newest one there is refused, with one exception: a stable release that follows a beta of a
   later version, as 0.4.8 followed 0.5.0 beta 1, goes below those betas, as long as every item
   above it is on the experimental channel and no stable item is newer. Sparkle picks the highest
   build a copy's channels allow, wherever it sits, so copies on Stable are offered it and copies
   on Experimental, already past it, are not. Existing items are never edited, and
   `tools/check-mac-feed.sh` prints what every copy would be offered and refuses a feed that
   would offer the wrong update.
   Follow it with `gh run list --workflow "Mac update feed" --limit 1`. If it could not run, run
   it again from the Actions tab with the tag, or run `sh tools/release.sh feed <version>` on a
   Mac whose keychain holds the key; both do the same thing and both can be repeated.

The Mac feed also accepts the earlier `SPARKLE_ED_PRIVATE_KEY` secret when `SPARKLE_PRIVATE_KEY` is unset. For manual signing, `SPARKLE_ED_KEY_FILE` can point to an existing private key file. Both paths verify the signature against the app before updating the feed.

The script merges only after every check on a pull request has passed, and waits for them
itself. The branches have no required checks, so `gh pr merge --auto` would merge at once rather
than wait, which is why it is not part of the release. It works in a temporary worktree and never
touches the checkout it is started from.

The version is frozen before the deploy pull request opens. Version 0.3.0 was
renamed after its deploy pull request had opened, and the rename cost a second full round of CI.
`tools/bump-version.sh` moves the workspace version in `Cargo.toml` and the workspace's entries in
`Cargo.lock`, and the Windows and macOS packaging defaults; the release workflow reads the tag
and the notes file from the version, so it has nothing to edit. The bump does not update the
README; its release information must be reviewed and updated separately before the freeze. It
also leaves the protocol's own version, which shares numbers with a release but is not one, and lists
every line that still mentions the old version so a missed default is visible. Tagging in the
workflow rather than by hand means a deployment cannot be merged and then forgotten untagged, and
a push to main that is not a release — the CI workflow kept current there, a hotfix that did not
move the version — finds its version already tagged and builds nothing. A tag pushed by hand
still builds, for the rare release made another way.

The feed item's `sparkle:version` must equal the built app's `CFBundleVersion`, and
`sparkle:shortVersionString` the version as a person reads it ("0.4.7 beta 2"). Sparkle decides by the build number alone: an
item whose `sparkle:version` is higher than the app inside it makes every Mac download the update,
install it, and be offered it again. Skipping the feed looks like nothing at all: it stayed at
0.2.4 through later releases, and every Mac went on reporting 0.2.4 as the newest version, even
one already running something newer. Because the feed is read live, a correction reaches copies
already installed without anyone reinstalling. Without the private signing key, publish the manual
download and leave the signed feed unchanged. Never replace the key to get a release out: every
installed copy trusts only the public key it was built with, so a new key strands them all.

The two halves are built by scripts that also work locally, which is how they are debugged:

- `sh tools/package-macos.sh [version]` — builds `Goosic.app` for Apple silicon and Intel in one
  binary, with the service in `Contents/MacOS` beside the shell and the resource bundle in
  `Contents/Resources`, then zips it. It compiles the app icon from `apps/goosic-swift/Goosic.icon`
  with `actool`, which comes with Xcode 26 or later and not with the Command Line Tools, so select
  that Xcode first. The bundle carries `Assets.car`, from which macOS 26 draws the Dark, Clear and
  Tinted icons, and `Goosic.icns` for earlier releases. The release workflow and
  the GPUI test build pin Xcode 27.2, on GitHub's `xcode-27` runner, because `macos-latest` has no
  Xcode 27. The pin is a choice, not a default: AppKit picks some of its behavior from the SDK an
  app is built with, and not every `actool` compiles this icon (26.4 through 26.6 throw "Could not
  open Goosic.icon" on GitHub's runners). Before moving it, package the app with the new Xcode, see
  that the icon compiles, that `vtool -show-build` still says `minos 14.0` for both architectures,
  and that the app looks the same beside a build from the old one. CI still checks pull requests
  with the newest Xcode 26, so only a release or a `test-build/` branch exercises Xcode 27.
  `GOOSIC_MAC_SHELL=swift` packages the SwiftUI shell it replaced, in a zip whose name says so.
  `GOOSIC_MAC_ARCHS=arm64` builds one half, for a Mac without the other Rust target.
- `.\apps\goosic-windows\package.ps1 [-Version …]` — builds the GPUI shell, puts the
  release service and the web host beside it, and zips the folder; `-Shell winui` builds the shell it
  replaced. `bash apps/goosic-gpui/packaging/linux/build-appimage.sh <version>` makes the AppImage, on
  Ubuntu 22.04. The folder needs nothing installed: WebView2 is part of Windows.

Each carries its own copy of the service because that is how the shells find it. The macOS shell
looks beside its executable when `GOOSIC_SERVICE_PATH` is unset, which is the case for anything
opened from the Finder; the Windows shell has always looked beside its own executable first.

## Why a release is fast

A release used to take about forty minutes of waiting for ten minutes of work, and most of the
wait was not tests. Measured on 0.4.8 beta 3, the freeze pull request spent ten of its thirteen
minutes queued for a Mac runner before a two-minute job; the Linux pull request, which releases had
until 0.5.0, waited for the freeze before it began; the release workflow tested the tree for three minutes before it started
building it; and the Mac feed's one-line XML change ran the whole suite. Each of those is now
gone, without any check that decides whether a release is sound being skipped.

A freeze moves a version string over a tree that already passed. CI recognises one with
`tools/version-only-change.sh`, which accepts the change only if every changed line outside
documentation is a line of the passed tree with the old version replaced by the new, in the files
`bump-version.sh` writes. Such a tree skips the build jobs and is stamped `ci-version-only/<tree>`
rather than `ci-passed/<tree>`, because CI did not compile it, and the deployment's push to main,
which carries the same tree, skips them too. The tree is still tested in full: the release
workflow runs `make test` on macOS and the Rust and presentation tests on Windows in jobs of their
own beside packaging, and the draft waits for them. Files under `updates/`, the Mac feed, never
start a build.

Codex usually answers within four minutes. The script reads its verdict from the summary comment it
keeps on the pull request, whose hidden state names the reviewed commit, whether the review is
complete, and whether a finding is unresolved; a clean review leaves only that comment and a receipt,
so a wait for a pull request review would never end. The release workflow's packaging jobs restore Rust
and Swift build caches that each deployment, a push to main, refreshes.

## The Mac update key

Sparkle's private key is the one thing that lets a Mac trust an update, because Goosic is signed
ad hoc rather than with a Developer ID: its feed signature is the only proof of who published a
build. It is kept in two places. The `SPARKLE_PRIVATE_KEY` repository secret is what the
workflow signs with, so a release needs no particular Mac. The release Mac's keychain holds the
original, under "Private key for signing Sparkle updates", for the manual `feed` step.

Signing in CI was a deliberate trade. Windows and Linux updates are trusted on the strength of the
GitHub release and its checksum file, so anyone able to publish a release could already reach
those copies; keeping the Mac key off GitHub protected the Mac alone while tying every release to
one machine. With the key in a secret, the repository's own access controls protect all three
platforms equally, which makes two-factor sign-in on every account with write access the guard
that matters. The workflow passes the key to `sign_update` on standard input, never in a file or
an argument, and the secret reaches only the step that signs.

The key must also exist outside both places. If it is lost, no installed Mac can ever accept
another update, and every copy has to be downloaded again by hand. To put it in the secret, or to
make that backup, export it on the release Mac with Sparkle's `generate_keys -x <file>` from the
`bin` folder of `apps/goosic-swift/.build/artifacts/sparkle/Sparkle/`, save the file with
`gh secret set SPARKLE_PRIVATE_KEY < <file>`, keep a copy in a password manager or on encrypted
storage, and delete the exported file. Never paste the key into a chat, an issue or a log. A key
that does not match the app's `SUPublicEDKey` is refused by `tools/verify-sparkle-signature.swift`
before the feed changes, so a wrong secret fails the workflow instead of publishing an update no
Mac will install.

Publication starts the workflow from the copy inside the tag being published, so it signs
automatically from the first release that contains it, which is also the release that puts it on
`main`. GitHub offers a manual run only for a workflow on the default branch, so until that
release the manual `feed` step is the only way; after it, a missed publication can be run again
from the Actions tab with its tag.

## Stable and experimental releases

Every copy of Goosic follows one of two update channels, chosen in Settings and saved by the
service with the other preferences: **stable**, the default, and **experimental**. An
experimental release is an ordinary release marked as a GitHub pre-release.

Versions follow Apple's scheme. A plain `x.y.z` is a release, and `x.y.z-beta.N` is the Nth beta
of it, which a person reads as "0.4.7 beta 2": the tag is `v0.4.7-beta.2`, the notes are
`docs/RELEASE_0.4.7-beta.2.md`, and the GitHub release is titled "Goosic 0.4.7 beta 2". A beta
comes before the release it leads to, so 0.4.7 beta 2 is newer than 0.4.6 and older than 0.4.7,
and a beta is always experimental. This replaced an earlier rule that every experiment spent a
new plain number. That rule existed because the macOS build number was derived from the
version, the Windows Setup file was named after it, and every installed copy compared plain
triples; each of those now reads the beta too (the build number below, the Setup file
`Goosic-0.4.7-beta.2-windows-x64-setup.exe`, and `updates::parse_release_version`). Any other
suffix, such as `-linux-alpha.1`, still names a platform test build that the Mac and Windows
updaters never install.

The Linux app reads the same feed as Windows and is offered a release or a beta only when that
release carries an AppImage or, before 0.5.0, a `.flatpak`. It reports the root workspace's version, so a Linux copy built for
0.4.8 beta 2 calls itself that. A copy of a Linux alpha has no build number to compare, so it reads
GitHub's release list instead and is offered later alphas whatever its channel; once it installs a
beta or a release, it follows its channel like any other copy.

0.4.7 itself shipped as an experimental release under the plain tag `v0.4.7`, before betas had
numbers. The shared rule reads a plain tag marked as a pre-release as beta 1 of its version, so
a copy on 0.4.7 beta 2 is never offered it as the finished 0.4.7. The finished 0.4.7 needs that
tag, so before releasing it, move the beta's release to `v0.4.7-beta.1`. Windows copies installed
before betas existed compare plain triples only, so a copy of 0.4.7 beta 1, which calls itself
0.4.7, is offered no beta at all. It is updated once by hand, or by the next plain release after
0.4.7. Macs compare build numbers and were offered each beta normally.

To make one, start `docs/RELEASE_<version>.md` with the line `<!-- channel: experimental -->`. GitHub
does not render the comment, and `tools/release.sh` refuses a beta whose notes lack it. The release
workflow reads it (a beta tag counts as experimental on its own), creates the draft as a pre-release,
and leaves the last stable release marked as latest. After publication, the feed step
sees the pre-release flag and gives the Mac feed item `<sparkle:channel>experimental</sparkle:channel>`.

Which release a copy is offered is decided in `goosic-shell-support` and nowhere else. Windows and
Linux ask `update_feed::choose`, over the feed described next. macOS tells Sparkle which channels it
may install from through `updates::sparkle_channels`, and Sparkle skips any item whose channel is not
allowed. Copies older than 0.4.6 allow no channel, read
`releases/latest`, and so stay on stable without any change. Leaving the experimental channel never
downgrades: the copy keeps what it has until a stable release passes it.

## The Windows and Linux update feed

Windows and Linux read
[`releases.json` on the `updates` branch](https://raw.githubusercontent.com/AnalogicGoose/GoosicReborn/updates/releases.json),
which lists published releases by build number with each platform's download and its SHA-256. A copy
compares its own build number with the ones there and never interprets a version name it was sent.
That is the lesson of 0.4.7 beta 1: its Windows updater could read only `x.y.z`, so when releases
began to be called `x.y.z-beta.N` it reported itself up to date, and no release could correct it,
because the part that was wrong was the part that fetches releases.

Nobody writes the feed. `.github/workflows/update-feed.yml` builds it from GitHub's release list with
`update_feed::build_feed` whenever a release is published, edited, withdrawn or deleted, and once a
day in case a run failed. A draft is never in it, and a release whose files have no checksum from
GitHub is left out. It has a branch to itself because a commit to `development` would start CI and
race the pull requests merging there. Run the workflow by hand from the Actions page to rebuild the
feed at any time; withdrawing a bad release is enough to stop it being offered.

When the feed cannot be read, a copy fetches GitHub's release list and runs the same `build_feed` over
it, so a missing branch or an outage never looks like being up to date. The fields a copy reads are
frozen by the test `the_published_format_is_frozen`: add fields, but never rename one or change what
it means, because copies that learned the old meaning are out of reach.

Settings also offers a way out that does not depend on any comparison being right. Windows has
Reinstall latest, which installs the newest release of the chosen channel even when the copy already
reports it. The Mac, and the GPUI shell everywhere, open the
release page, because Sparkle will not install a build that is not above the running one. None of
them offers an older release. In the GPUI shell the page is a row of its own, *Trouble updating?*,
because beside the updater's button people took it for the update.

## Asking installed copies first

`sh tools/check-updaters.sh <version>` takes the update rules out of the last three published
versions, exactly as they were shipped, compiles each one, and asks whether it would offer the new
version: from the release list for versions up to 0.4.8 beta 2, and from the feed for later ones.
`tools/release.sh` runs it before the freeze, while the version's name can still change, and the
release workflow runs it again before making the draft. A failure means that people already running
Goosic would not hear of the release. Change the release so that they do, rather than skipping the
check; a fix to the updater reaches only those who can already see it. `GOOSIC_UPDATERS=6` asks
further back, where versions up to 0.4.7 beta 1 are known to miss every beta.

## Replacing the native apps with the GPUI shell

Since 0.5.0 beta 1 every release is the GPUI shell. It reaches people as an ordinary update to the app
they have, so each package keeps what that app's updater looks for.

On the Mac, the package keeps the bundle identifier, the feed and the signing key, and
WebKit files sign-ins by bundle identifier, so they stay where they are. On Windows,
`build-installer.ps1` keeps Setup's identity, its folder and the name
`Goosic.Windows.exe`, which shortcuts and taskbar pins open. Setup only ever adds files, so this one
removes WinUI's from its own folder, once the new app is in place and never before: a Setup that
fails halfway must leave a Goosic that opens. The shell goes on using the WebView2 profiles WinUI made.

Linux changes package, from a Flatpak to an AppImage, and a Flatpak cannot be replaced from inside.
An installed copy opens whatever the feed names for `linux-x86_64`, so it downloads the AppImage in
the browser; the person opens it, and it copies the Flatpak's accounts, cookies and settings once.
The Flatpak stays until they uninstall it. The release notes have to say so. From then on the
AppImage replaces itself.

A push to `test-build/<anything>` runs `.github/workflows/gpui-test-build.yml`, which builds every
package and rehearses the update on throwaway machines: the last released Setup is installed and
opened, the new one is started with the arguments the released app would use, and the scripts in
`apps/goosic-gpui/packaging/rehearsal` check what is left. It publishes nothing. The Mac's is done by
hand, with a copy of the released app under a test identifier, key and local feed.

## The macOS build number

Sparkle offers an update only when its `sparkle:version` is higher than the installed app's
`CFBundleVersion`, so that number has to rise with every release. It used to be typed into the
release workflow, and nobody raised it after 0.2.9: 0.2.10 and 0.3.0 both came out of CI as
build 7, the same as 0.2.9, so the feed could not offer 0.3.0 until its Mac ZIP was rebuilt by
hand from the tag as build 8 and replaced on the release.

`tools/package-macos.sh` derives it from the version, Apple-style: a version's builds rise
through its betas and end with the release. The number is (MAJOR × 10000 + MINOR × 100 + PATCH) ×
100, plus the beta number, or 99 for the release itself, so 0.4.7 beta 2 is build 40702, 0.4.7 is
40799 and 0.4.8 beta 1 is 40801. The bundle's `CFBundleShortVersionString` stays the plain
`0.4.7`, so the About window reads "Version 0.4.7 (40702)", and the feed's
`sparkle:shortVersionString` carries "0.4.7 beta 2", which is what Sparkle shows. A higher version
always gives a higher build, the same tag always gives the same build, so a retried workflow run
produces an identical app, and every number is above the 1 to 407 the feed carried before betas
existed (the earlier rule had no trailing two digits, so 0.4.7 was build 407). The scheme holds
while minor and patch stay below 100 and a beta is numbered 1 to 98, and the script refuses
anything else rather than producing a number that could go backwards. The same rule is
`updates::ReleaseVersion::build_number` in `goosic-shell-support`, which the Windows and Linux feed
is built with. A commit count was the alternative, but it depends on how much
history a checkout has and says nothing a person can read back to a release.

The release workflow then compares the packaged app's `CFBundleVersion` with the highest
`sparkle:version` in `updates/macos-alpha.xml` and fails if it is not above it, so a collision
stops the run instead of surfacing after publication. `GOOSIC_MACOS_BUILD_VERSION` still
overrides the derivation for the one case it cannot cover: two macOS builds of the same version,
such as a second `-macos-alpha` of one base version, where the later one needs a number above the
derived one.

## Codex reviews the release

Codex reviews the deployment. Automatic reviews are switched off for feature and fix pull
requests in the Codex settings (chatgpt.com/codex, Settings → Code review). Each connected
Codex account controls this setting for its own reviews.

The deploy pull request is where it reads instead. Its diff, `main...release/<x.y>`, is exactly
what changed since the last release, every platform together, so one review sees the whole of
what is about to ship and nothing that already has. `tools/release.sh` asks for the review when it
opens the deploy pull request, by commenting `@codex review` through `gh`, which posts as the
person running it. It has to come from a person's account linked to Codex: a comment written by a
workflow is not acted on, which is why this runs from the release Mac and not in CI. The script
waits for the verdict and ships only a clean one, reviewed at the deploy pull request's current
commit; when that commit moves after a review, it asks again. A
finding that blocks the release — it breaks what the release notes promise, loses data, or
crosses one of the invariants in AGENTS.md — is fixed on a `fix/` branch into the release
branch, which updates the open deploy pull request; ask for another review of the new commits if the fix
is not small. Any other finding goes into a `fix/` branch for the next version, as the next
section says, rather than holding the release.

A pull request that needs a second opinion before then can still ask for one with the same
comment. That is a choice made for that change, not the routine.

## Keeping the release moving

The freeze pull request merges as soon as its checks pass. The deploy pull request can reuse
CI's stamp if the exact combined tree already passed all applicable suites. The release workflow
tests and packages the tagged deployment.

Treat a review finding as the next patch unless it blocks what the release promises. A blocking
finding goes through a fix pull request into the release branch and updates the open deployment.

## What a tester has to click

Neither build is signed with a paid certificate, so each system asks once. This is worth saying
plainly in the message that goes with the download, because an unexplained "damaged" dialog reads
as a broken app rather than an unsigned one.

**macOS** signs the app ad hoc. The first open is refused; the person then goes to System Settings
→ Privacy & Security, where the refusal is listed, and presses Open Anyway. Dragging the app to
Applications first keeps it out of the quarantine that a Downloads folder applies on every launch.

**Windows** shows SmartScreen's blue "Windows protected your PC" box on the first run: More info →
Run anyway. Unzip the folder somewhere permanent before running it, because Windows runs a program
from inside a zip in a temporary copy that is thrown away, taking the account's sign-in with it.

## What 1.0 requires

A 0.x number tells a person that things may still move under them. 1.0 withdraws that warning,
so it is earned by evidence that the warning is no longer needed, not by a date or a feature
count. Green CI is necessary and nowhere near sufficient: CI proves the code compiles and its
rules hold, and every gate below is something CI cannot see.

**Every platform the release names has passed acceptance.** For macOS that means the acceptance
matrix in [UI_DESIGN.md](UI_DESIGN.md) inspected on a packaged build, and the open rows of
[`MAC_PARITY.md`](../apps/goosic-gpui/MAC_PARITY.md) closed. For Windows and Linux it means the
checks in [`PARITY.md`](../apps/goosic-gpui/PARITY.md) seen on real machines. Linux is either
accepted that way, or the 1.0 notes say plainly that Linux is not part of it. Shipping 1.0 with
Linux left out is honest; implying it is included is not. The rule is the one a deployment
already follows: a release claims only the platforms it has evidence for.

**No known bug is open against a platform the release names.** An issue labelled `bug` is either
fixed on `development`, or moved to a later milestone with a sentence in the release notes
saying what it does and how to avoid it. A fix sitting in an unmerged pull request counts as
open.

**The trunk has been quiet.** The last 0.x release before 1.0 is used for two weeks without a
new `bug` issue against a named platform. A new bug restarts the period after its fix lands.
Releases a few days apart are the sign this has not happened yet, because each one is a
correction of the last.

**An existing installation updates to it.** On a machine running the previous release, the
Windows updater offers 1.0 and installs it, and Sparkle does the same on a Mac, with the account
still signed in afterwards. This is checked on real installs, because the Mac half depends on
the hand-signed feed described above, which nothing in CI exercises. The feed is named
`macos-alpha.xml` and every installed copy reads it by that path, so its historical name
must not be renamed or moved: a copy that cannot find its feed never hears of another release.
If a new feed name is wanted, a release first ships the new address and the old feed keeps
pointing at that release.

**Signing is a recorded decision.** Either the builds are signed with paid certificates, so
neither Gatekeeper nor SmartScreen interrupts the first run, or 1.0 ships unsigned and its notes
carry the instructions under *What a tester has to click*. Both are defensible; finding out from
a user's "damaged app" report is not.

**One version everywhere.** The tag, the GitHub release, the version the app reports, and the
workspace `version` in `Cargo.toml` all read `1.0.0`, and the notes live in `RELEASE_1.0.0.md`
beside the earlier ones.

Not every piece of open work is a gate. The features under *Worth doing next* in
[FEATURE_PARITY.md](FEATURE_PARITY.md) can follow 1.0, because their absence does not make the app behave differently from what its notes promise.

## Version names

The name is the tag, the release, and what the app reports: `v0.5.0-beta.1` is "0.5.0 beta 1"
everywhere a person reads it. Keep them the same so a bug report names something findable. *Stable
and experimental releases* has the scheme.

The rest of this section records how platform alphas were made before every release carried all
three platforms. The September 30 macOS build is
`v0.2.4-macos-alpha.1`, with notes in [RELEASE_0.2.4_MACOS_ALPHA_1.md](RELEASE_0.2.4_MACOS_ALPHA_1.md).
It is a test build from the source snapshot containing the native macOS changes, not a
deployment to main. Tags containing `-macos-` deliberately do not run the combined release
workflow: build and verify the universal ZIP locally, publish its SHA-256 in
`SHA256SUMS-macos.txt`, then create a GitHub pre-release from the exact source tag. Leave the
stable Windows release as latest so its updater continues to find a Windows installer.

For a local universal build, install both Rust Apple targets and use the selected Xcode's SDK
and compiler. Set `MACOSX_DEPLOYMENT_TARGET=14.0` for the Rust service as well as the shell;
otherwise the service can inherit a newer build-host minimum. Assemble the app outside a
file-provider directory and inspect an extracted copy of the final ZIP; Finder metadata can
invalidate signatures after an earlier signing check. Verify both architectures,
bundle contents, minimum deployment versions and code signing before uploading. Sparkle is
available only when the bundle contains a valid feed URL and public key; a bundled framework
alone does not enable updates. For this alpha, use `GOOSIC_MACOS_BUILD_VERSION=2`; the first
alpha used build 1, so resetting the build number to `0.2.4` would prevent Sparkle from offering
the update. Sign the final ZIP using Sparkle's Keychain-backed `sign_update`, verify it against
the bundled public key, and update `updates/macos-alpha.xml` on development only after the
release assets are public. Never put a private signing key in source, output or the protocol.

A release website should list one entry per base product version and offer macOS and Windows
choices inside it. Preserve each platform's original tag, channel, notes and download URL;
grouping a macOS alpha with a Windows stable release must not describe both as stable or claim
that either received the other's changes. On GitHub, use a short product-version title and
platform sections/download links inside its notes; GitHub's sidebar does not expose custom
platform tabs. Attach later platform builds to the existing version entry rather than creating
another platform-named entry. Preserve platform source tags separately. A version without a platform build should show its
actual availability rather than borrowing an older download under the new version.
