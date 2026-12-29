# Branching

| Branch | Purpose |
| --- | --- |
| `development` | Integrates everything that ships: shared code, documentation, the GPUI shell, and the SwiftUI and WinUI apps. |
| `release/<x.y>` | Holds one version while it is made ready: its betas, its stable release and its patches. Takes fixes only. |
| `main` | Holds deployed versions and remains the default branch. |
| `platform/linux` | Keeps the GTK shell, which the GPUI shell on `development` replaced in 0.5.0. |

Start a short-lived `feature/<slug>` or `fix/<slug>` from `development` and open a pull
request back to it. A change that touches shared playback rules and several shells can
land in one pull request. The GPUI shell was built on `feature/gpui-shell`, which merged into
`development` for 0.5.0 beta 1 and takes no more work. `platform/macos` and `platform/windows` are
retired as well. Work on the superseded GTK shell, if any is ever needed, is cut from
`platform/linux` and merges back there.

A fix to a version that is in its betas or has shipped is the exception: cut it from
`release/<x.y>` and open it back there. The *Carry fixes forward* workflow then merges the release
branch into `development`. A branch cut from `development` must never be opened into a release
branch, because it brings the features merged since, and the Release train check refuses it. See
[The release cycle](RELEASING.md#the-release-cycle).

Update a work branch when its pull request needs new dependencies or has a conflict. Releases build
every platform from their release branch, so `platform/linux` no longer takes part in one. Keep
long-lived branch history intact.

## CI

Work branches run CI on pull requests. Push checks run on `development`, the release
branches, `main` and `platform/linux`, where the integrated trees live. A newer run for the same ref cancels the
older one.

CI tests GitHub's proposed merge. It compares that tree with the PR base and selects suites
from the changed paths. Documentation-only changes skip app builds. A change confined to
one shell runs that shell's checks, except the personal catalog reader runs both macOS and
Windows because both ship it. Changes to shared shell rules or the protocol run the Rust
workspace and all applicable shell suites, the GPUI shell's among them. When the comparison baseline is unavailable, CI
runs all applicable suites. Pull requests targeting GPUI-era `development` and pushes
to it exclude the discontinued AppKit and WinUI jobs while retaining the changed-path
Rust and GPUI suites. Other targets and deliberately requested full/cache runs keep
the previous selection policy.

The Rust matrix tests on Linux, macOS and Windows. Two more Rust jobs run on Linux beside
it. The performance job times the hot paths (the queue, pipe framing, bridge events, catalog
and lyrics parsing, and the service's start-up and round trip) in an optimised build, against
budgets with wide headroom, and most of its checks also compare a run with one ten times
larger, so an accidental quadratic fails on any runner. Those checks are `#[ignore]`d in the
ordinary suite because a debug build times the wrong thing; `make test-performance` runs them
locally. The coverage job measures line coverage and fails below a floor of 90%, a little
under today's figure, so that a large untested addition cannot land quietly; its per-file
table is on the run's summary page, and `make coverage` prints the same. macOS builds and
tests Swift against AppKit. Windows runs its presentation tests and builds WinUI. The GPUI workspace
is built and tested on Linux, macOS and Windows. On `platform/linux` alone, Linux also checks the GTK
shell and its Flatpak. GitHub records a `ci-passed/` tag
when CI ran the complete set of applicable build suites and the workflow's success criteria
were met. When the complete Rust and GPUI suites succeed on GPUI-era development,
CI uses a separate `ci-passed-gpui/` tag which only that development policy can reuse.
A later run for that exact Git tree can reuse the applicable result. A version freeze, a tree
whose only change from a passed one is the release version, is stamped `ci-version-only/`
instead and reuses its parent's result; a GPUI-only passport does not qualify for
that full version-freeze stamp; the release workflow tests it in full (see
[RELEASING.md](RELEASING.md#why-a-release-is-fast)). A full run is always available through
manual dispatch.

### Checks on the owner's own computers

GitHub's Mac runners are few, and a pull request could wait half an hour for one to run checks that
take a fast Mac a few minutes. So macOS and Windows are checked on the owner's own computers
whenever those are on, and GitHub does Linux:

```sh
sh tools/local-check.sh                      # for a pull request into development
sh tools/local-check.sh --base release/0.5   # for one into a release branch
```

Run it on a Mac for macOS and in Git Bash on Windows for Windows, **before** pushing the branch. It
merges the commit into its base just as GitHub will, runs that system's CI commands on the result in
a worktree of its own, `../GoosicReborn-localcheck`, and pushes a tag with that tree's hash,
`ci-local-macos/` or `ci-local-windows/`. CI looks for the tags first and leaves out each system that
has one. When the base moves on, the merged tree is a different one and the stamp no longer counts,
exactly as with `ci-passed/`; check again, or let GitHub do it. With no stamp nothing changes: every
system runs on GitHub, so a computer that is off never blocks anybody. A check for `development`
skips the retired native shells and is stamped `ci-local-gpui-macos/` or `ci-local-gpui-windows/`,
which no other base accepts. If a run had already started when the stamp arrived, re-run all its jobs.

These computers are deliberately not GitHub self-hosted runners. The repository is public, and a
runner takes its work from GitHub, so a stranger's pull request could end up running on the
owner's machine. Here nothing listens: a person or an assistant on that computer starts the check,
on a commit of this repository, and never on a fork's. The tests get a home folder of their own, so
they cannot reach the owner's Goosic settings or sign-ins.

The default branch writes shared build caches and runs weekly to refresh them. Feature
branches and pull requests restore those caches. Scheduled and manually dispatched builds
ignore passing-tree tags so the scheduled run can refresh the caches.

## Deployment

Deploy through a pull request from `release/<x.y>` into `main`. Use
[RELEASING.md](RELEASING.md) to freeze the version, request the release review and build
the draft. An urgent production fix can use a `hotfix/<slug>` branch from `main`. Merge the
fix into `main`, then bring it into the current release branch, which carries it into
`development`, before the next deployment.

## Pruning

The weekly pruning workflow deletes finished work branches after a week when their exact
commits are already in `development`, `main` or `platform/linux`. A `release/<x.y>` branch is kept,
since its version may still need a patch. Both ends of open pull
requests are protected. Manual runs default to a dry run and show the candidate branch
names and commit IDs.
