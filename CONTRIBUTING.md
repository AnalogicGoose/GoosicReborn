# Contributing to Goosic

Thank you for helping make Goosic better. Bug reports, documentation, testing, accessibility
feedback, and code are all welcome.

## Find something to work on

Search the [open issues](https://github.com/AnalogicGoose/GoosicReborn/issues) for an existing
report or idea. Issues labelled [good first issue](https://github.com/AnalogicGoose/GoosicReborn/labels/good%20first%20issue)
or [help wanted](https://github.com/AnalogicGoose/GoosicReborn/labels/help%20wanted) are a
good place to look when available. If you are planning a substantial change, open an issue to
discuss the approach first.

For a bug report, include your operating system, Goosic version, steps to reproduce, what you
expected, and what happened. Screenshots or logs can help; remove personal information,
credentials, cookies, and tokens before sharing them. Do not post credentials in a public issue.

## Set up and make a change

The [README](README.md#building-and-testing) lists the prerequisites and build commands.
The Rust workspace is shared; the macOS shell is in `apps/goosic-swift`, and the Windows shell
is in `apps/goosic-windows`. See the [Windows build notes](apps/goosic-windows/HANDOFF.md)
and [Linux shell notes](docs/LINUX_SHELL.md) for platform details.

Read [AGENTS.md](AGENTS.md) for project invariants and [docs/BRANCHING.md](docs/BRANCHING.md)
for the branch workflow. For shared work, branch from `development` and target it with your pull
request; Linux-only work targets `platform/linux`. Explain the problem, your change, and how you
tested it. Include screenshots or a recording for visual changes when possible.

For application code changes, run `make test` where supported, along with any relevant platform
checks. Changes that do not modify application code do not require app tests or builds; check
the changed material as appropriate. If a check needs a platform or account you do not have,
say what you could not verify in the pull request. The maintainers can help with next steps.
