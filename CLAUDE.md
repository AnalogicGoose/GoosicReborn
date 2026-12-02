# CLAUDE.md

The instructions for working in this repository live in **[AGENTS.md](AGENTS.md)**. Read it
before making a change; it is short, and everything in it is load-bearing.

@AGENTS.md

It is kept in `AGENTS.md` rather than here so that every assistant reads the same file. Two
copies would drift, and the half that drifts is always the one someone forgot to update.

If you are about to write code, these things from that file decide what you do before you
touch anything:

1. **Which branch this belongs on.** Shared, macOS and Windows work starts from
   `development` and targets it in a pull request. Linux-only work starts from and targets
   `platform/linux`; shared contracts land on `development` first. See `docs/BRANCHING.md`.
2. **What is not yours to change.** `goosic-core` is the single playback authority, the
   service's stdout is protocol-only, catalog reads are anonymous, credentials never cross
   the protocol, advertisements are reported and never bypassed, and code ported from the old
   Goosic keeps its GPL notice.
3. **Tidy the clone when the branch list gets noisy.** Finished branches are pruned from the
   remote, so local branches whose upstream is gone pile up. `AGENTS.md` has the one-liner;
   it uses `git branch -d`, which refuses to delete anything unmerged.
4. **No job is done on one platform.** A change a person can see or hear is finished only
   when both macOS and Windows have it. Shared rules and both native implementations can land
   together in one pull request to `development`. The only exemption is a change that exists
   solely for one operating system's API. Linux is out of scope for now and is not ported to
   unless the user asks. Section 8 of `AGENTS.md` has the steps.
5. **Work in your own checkout.** Run `sh tools/agent-worktree.sh claude <branch>` and work
   from the directory it prints. The main checkout is the user's, and other assistants have
   theirs; section 9 of `AGENTS.md` says what stays shared.
6. **Test the change.** `make test` must pass for application code. Documentation-only changes
   need appropriate document checks; CI selects suites by affected paths. Code behind a `#if`
   is invisible to the compiler you are running, so a green local build proves less than it looks.
