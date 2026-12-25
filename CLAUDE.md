# CLAUDE.md

The instructions for working in this repository live in **[AGENTS.md](AGENTS.md)**. Read it
before making a change; it is short, and everything in it is load-bearing.

@AGENTS.md

It is kept in `AGENTS.md` rather than here so that every assistant reads the same file. Two
copies would drift, and the half that drifts is always the one someone forgot to update.

If you are about to write code, these things from that file decide what you do before you
touch anything:

1. **Which branch this belongs on.** Cut a short-lived `feature/<slug>` or `fix/<slug>` from
   `development` and open the pull request back into it, whatever platform the change is for.
   A fix to a version in its betas or already shipped is cut from `release/<x.y>` instead.
   `main` is deployment only, and `platform/linux` only keeps the superseded GTK shell.
2. **What is not yours to change.** `goosic-core` is the single playback authority, the
   service's stdout is protocol-only, catalog reads are anonymous, credentials never cross
   the protocol, advertisements are reported and never bypassed, and code ported from the old
   Goosic keeps its GPL notice.
3. **Tidy the clone when the branch list gets noisy.** Finished branches are pruned from the
   remote every week, so local branches whose upstream is gone pile
   up. `AGENTS.md` has the one-liner; it uses `git branch -d`, which refuses to delete
   anything unmerged.
4. **No job is done on one platform.** A change a person can see or hear is finished only
   when both macOS and Windows have it, in one pull request into `development` when they can be
   reviewed together. The only exemption is a change that exists solely for one operating
   system's API. The GPUI shell (`apps/goosic-gpui`) covers macOS, Windows and Linux in one
   codebase; the SwiftUI and WinUI apps it replaces receive fixes only. Section 8 of `AGENTS.md`
   has the steps.
5. **Work in your own checkout.** Run `sh tools/agent-worktree.sh claude <branch>` and work
   from the directory it prints. The main checkout is the user's, and other assistants have
   theirs; section 9 of `AGENTS.md` says what stays shared.
6. **Features and fixes have a lane each.** Features go into `development`, which is always open.
   Fixes to the version being released go into `release/<x.y>`, on a branch cut from it, and are
   carried into `development` by a workflow. Scripts check both, and the waits before a release;
   only the user may approve an override. Section 10 of `AGENTS.md` has the rules.
7. **Finish a fix before finding another bug, and close an issue only with its proof.** Section 11
   of `AGENTS.md` has the rules for bug hunts.
8. **`make test` must pass**, and CI repeats it on Linux, macOS, and Windows. Code behind a
   `#if` is invisible to the compiler you are running, so a green local build proves less
   than it looks.
