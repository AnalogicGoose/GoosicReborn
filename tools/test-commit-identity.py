#!/usr/bin/env python3
"""Exercise the commit identity check on addresses and on a disposable repository, offline."""
import importlib.util
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("check-commit-identity.py")
spec = importlib.util.spec_from_file_location("commit_identity", SCRIPT)
identity = importlib.util.module_from_spec(spec)
spec.loader.exec_module(identity)

GOOD = "1234+someone@users.noreply.github.com"
BAD = "noreply@users.noreply.github.com"


class Addresses(unittest.TestCase):
    def test_identities_in_use_pass(self):
        for address in (
            GOOD,
            "someone@gmail.com",
            "noreply@anthropic.com",
            "codex@openai.com",
            "noreply@github.com",
            "goosic-propagate@users.noreply.github.com",
            "41898282+github-actions[bot]@users.noreply.github.com",
            # mac-feed.yml signs with this number; refusing it would stop the Mac update feed.
            "41898094+github-actions[bot]@users.noreply.github.com",
        ):
            self.assertIsNone(identity.problem(address), address)

    def test_made_up_addresses_fail(self):
        for address in (
            BAD,
            BAD.upper(),
            "codex@users.noreply.github.com",
            "+someone@users.noreply.github.com",
            "noreply@goosic.app",
            "no-reply@openai.com",
            "you@example.com",
            "ci@example.invalid",
            "root@localhost",
            "nobody",
            "",
        ):
            self.assertIsNotNone(identity.problem(address), address)


class Range(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="goosic-identity-")
        self.addCleanup(temp.cleanup)
        self.repo = temp.name
        self.git("init", "-q")
        # Bad history before the pull request must never fail it.
        self.base = self.commit(BAD, BAD)

    def git(self, *args, **env):
        return subprocess.check_output(
            ("git", *args), cwd=self.repo, env={**os.environ, **env}, text=True
        ).strip()

    def commit(self, author, committer, message="fixture"):
        self.git(
            "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", message,
            GIT_AUTHOR_NAME="a", GIT_AUTHOR_EMAIL=author,
            GIT_COMMITTER_NAME="c", GIT_COMMITTER_EMAIL=committer,
        )
        return self.git("rev-parse", "HEAD")

    def check(self):
        return subprocess.run(
            (sys.executable, str(SCRIPT), self.base, "HEAD"),
            cwd=self.repo, stdout=subprocess.PIPE, text=True,
        )

    def test_good_commits_pass_over_bad_history(self):
        self.commit(GOOD, "noreply@github.com")
        self.commit(GOOD, GOOD, "change\n\nCo-authored-by: Claude <noreply@anthropic.com>")
        self.assertEqual(self.check().returncode, 0)

    def test_each_role_is_checked(self):
        for role, args in (
            ("author", (BAD, GOOD)),
            ("committer", (GOOD, BAD)),
            ("co-author", (GOOD, GOOD, f"change\n\nCo-authored-by: Someone <{BAD}>")),
        ):
            self.git("reset", "-q", "--hard", self.base)
            self.commit(*args)
            self.commit(GOOD, GOOD)
            result = self.check()
            self.assertEqual(result.returncode, 1, role)
            self.assertIn(f"{role} <{BAD}> credits whoever owns", result.stdout)
            self.assertEqual(result.stdout.count(BAD), 1, role)


if __name__ == "__main__":
    unittest.main()
