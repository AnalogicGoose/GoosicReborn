#!/usr/bin/env python3
"""Refuse commits signed with a made-up address, which GitHub may credit to a stranger.

    python3 tools/check-commit-identity.py <base> <head>

GitHub reads `NAME@users.noreply.github.com` as "the account called NAME". The 0.5.0-beta.5
freeze was signed `noreply@users.noreply.github.com`, and a stranger whose account is called
`noreply` became a contributor. This reads the author, committer and co-authors of every commit
in base..head and refuses:

- a GitHub noreply address without the account's number in front, which is how one is made up;
- any other `noreply` address that is not one of the known ones below;
- the domains reserved for examples and tests.

It works offline, so it cannot tell whether a well-formed address belongs to its author.
"""
import re
import subprocess
import sys

GITHUB_NOREPLY = "@users.noreply.github.com"
NUMBERED = re.compile(r"\d+\+[^@\s]+")
KNOWN = {
    "noreply@anthropic.com",  # Claude
    "noreply@github.com",  # merges made on github.com
    # The retired propagation workflow. Older branches still carry its commits; no account
    # has the name today, so it credits nobody. Do not use it for anything new.
    "goosic-propagate@users.noreply.github.com",
}
NOREPLY_NAMES = {"noreply", "no-reply", "no.reply", "donotreply", "do-not-reply"}
RESERVED = re.compile(r"(^|\.)(example(\.(com|net|org))?|invalid|test|localhost)$")

# In history before this check. Branches that lack it may still meet it in a pull request.
EXEMPT = {"c71aa42772679cff428c6a4eca52d58bec76f2a9"}


def problem(address):
    """Say what is wrong with an address, or return None."""
    address = address.strip().lower()
    if address in KNOWN:
        return None
    name, at, domain = address.rpartition("@")
    if not (name and at and domain):
        return "is not an email address"
    if address.endswith(GITHUB_NOREPLY):
        if NUMBERED.fullmatch(name):
            return None
        return f"credits whoever owns the GitHub account '{name}'"
    if name in NOREPLY_NAMES:
        return "is a noreply address nobody here is known to use"
    if RESERVED.search(domain):
        return "is a placeholder"
    return None


def git(*args):
    return subprocess.run(
        ("git", *args), check=True, stdout=subprocess.PIPE, encoding="utf-8", errors="replace"
    ).stdout


def check(base, head):
    """Return one line for each bad address in base..head."""
    found = []
    log = git(
        "log", "--reverse",
        "--format=%H%n%ae%n%ce%n%(trailers:key=Co-authored-by,valueonly)%x00", f"{base}..{head}",
    )
    for entry in log.split("\0")[:-1]:
        # `git log` puts a line break between entries, ahead of every one but the first.
        sha, author, committer, *trailers = entry.removeprefix("\n").split("\n")
        if sha in EXEMPT:
            continue
        people = [("author", author), ("committer", committer)]
        for trailer in filter(str.strip, trailers):
            match = re.search(r"<([^<>]*)>\s*$", trailer)
            people.append(("co-author", match.group(1) if match else trailer))
        for role, address in people:
            reason = problem(address)
            if reason:
                found.append(f"{sha[:10]} {role} <{address}> {reason}")
    return found


def main(argv):
    if len(argv) != 3:
        print("usage: check-commit-identity.py <base> <head>", file=sys.stderr)
        return 2
    found = check(argv[1], argv[2])
    if not found:
        print("Every new commit is signed with a usable address.")
        return 0
    for line in found:
        print(line)
    print(
        "\nSign commits with the identity already configured in the clone (AGENTS.md, section 6).\n"
        "Correct these on this branch before merging; after the merge the credit is permanent."
    )
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv))
