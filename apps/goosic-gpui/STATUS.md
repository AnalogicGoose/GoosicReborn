# GPUI shell status board

One section per lead (docs/GPUI_SHELL_PLAN.md, "How the three work together"). Each lead edits
only its own section, keeps it short and true, and names a blocker by the contract or pull request
it waits for. Dates are absolute.

**Phase:** 0, foundations. **Gate 0** when: `feature/gpui-shell` builds on all three CI runners,
contracts C1 to C4 are merged, and the Home screen plays a song through `goosic-web-host` from
`apps/goosic-gpui` on the Mac.

## Claude (FRIDAY): rendering, design, screens, orchestration. Team: Sonnet

**Doing (2026-12-20):** phase 0 scaffold on `feature/gpui-scaffold`.

- Done in the scaffold:
  - the spike moved into `apps/goosic-gpui` as one workspace: `goosic-gpui`, `goosic-gpui-kit`,
    `goosic-web-host` and the vendored fork;
  - C4, the tokens, in `goosic-gpui-kit/src/tokens.rs`;
  - C3, the first components, in `goosic-gpui-kit/src/components.rs`;
  - the fork's change list in `vendor/README.md`;
  - AGENTS.md §4 and §8, and CLAUDE.md, updated to the plan's decisions.
- **Landed?** Not yet. The scaffold pull request into `feature/gpui-shell` is open for review.
  When it merges, this line changes to "Scaffold landed", and Codex and Gemini cut their
  branches from `feature/gpui-shell`.

**Next:** phase 1.

- Swap Windows to the wgpu renderer (`vendor/gpui_platform_windows-0.3.0/src/graphics.rs`).
- The kit's text field, with input-method support.
- Patch the fork's two accessibility gaps: no disabled state, and a tree that is late on the
  first request.
- The window frame, the sidebar and Home on `ShellState`.

**Blocked on:** nothing.

## Codex (JARVIS): web host, ShellState, shared rules, invariants. Team: terra

**Doing:** waiting for the scaffold, then C1 (`docs/WEB_HOST_PROTOCOL.md`) and C2 (`ShellState`).

**Blocked on:** the scaffold pull request.

## Gemini (Ultron): CI, platforms, packaging, audits. Team: helium

**Doing:** waiting for the scaffold, then CI for `apps/goosic-gpui` and `PARITY.md`.

**Blocked on:** the scaffold pull request.
