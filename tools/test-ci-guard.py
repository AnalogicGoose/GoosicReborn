#!/usr/bin/env python3
"""Run the actual CI guard shell steps against disposable git trees, offline."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest

WORKFLOW = Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml"


def step(step_id):
    lines = WORKFLOW.read_text().splitlines()
    i = lines.index(f"                id: {step_id}")
    start = lines.index("                run: |", i + 1) + 1
    end = start
    while end < len(lines) and (not lines[end].strip() or lines[end].startswith("                    ")):
        end += 1
    return textwrap.dedent("\n".join(lines[start:end]))


def run(*args, cwd, env=None):
    return subprocess.check_output(args, cwd=cwd, env=env, text=True).strip()


class Guard(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="goosic-ci-policy-")
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name)
        self.git("init", "-q")
        self.git("config", "user.email", "test@example.invalid")
        self.git("config", "user.name", "CI policy test")
        # The origin and all refs are local; no network, credentials, or repository side effects.
        self.git("remote", "add", "origin", str(self.repo))
        self.put("apps/goosic-gpui/Cargo.toml")
        self.put("apps/goosic-linux/Cargo.toml")
        self.commit()
        self.base = self.git("rev-parse", "HEAD")
        self.env = os.environ.copy()
        self.output = self.repo.parent / (self.repo.name + ".output")
        self.addCleanup(self.output.unlink, missing_ok=True)

    def git(self, *args):
        return run("git", *args, cwd=self.repo)

    def put(self, filename, data="synthetic fixture\n"):
        path = self.repo / filename
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(data)

    def commit(self):
        self.git("add", ".")
        self.git("commit", "-qm", "fixture")

    def guard(self, step_id, **variables):
        self.output.write_text("")
        env = {**self.env, "GITHUB_OUTPUT": str(self.output), **variables}
        run("bash", "-e", "-o", "pipefail", "-c", step(step_id), cwd=self.repo, env=env)
        return dict(line.split("=", 1) for line in self.output.read_text().splitlines())

    def policy(self, event="pull_request", target="development", before=None):
        common = {"GITHUB_EVENT_NAME": event, "TARGET": target}
        scope = self.guard("scope", **common)["gpui-development"]
        before = self.base if before is None else before
        common.update(GPUI_DEVELOPMENT=scope, PUSH_BEFORE=before, PR_BASE=before)
        paths = self.guard("paths", **common)
        known = self.guard("tree", **common)["known-good"]
        return scope, tuple(paths[k] for k in ("rust", "swift", "linux", "windows", "gpui")), known

    def changed(self, filename):
        self.put(filename)
        self.commit()

    def test_shared_and_unknown_changes_are_gpui_only_on_development(self):
        self.changed("crates/goosic-protocol/src/test.rs")
        for event in ("pull_request", "push"):
            self.assertEqual(self.policy(event), ("true", ("true", "false", "false", "false", "true"), "false"))
        self.base = self.git("rev-parse", "HEAD")
        self.changed(".github/workflows/ci.yml")
        self.assertEqual(self.policy(), ("true", ("true", "false", "false", "false", "true"), "false"))
        self.assertEqual(self.policy(before="not-a-commit"), ("true", ("true", "false", "false", "false", "true"), "false"))

    def test_historical_linux_and_deployment_keep_original_checks(self):
        self.changed("crates/goosic-shell-support/src/test.rs")
        self.assertEqual(self.policy(target="platform/linux"), ("false", ("true", "true", "true", "true", "true"), "false"))
        self.assertEqual(self.policy(target="main"), ("false", ("true", "true", "false", "true", "true"), "false"))
        self.assertEqual(self.policy("push", "feature/gpui-shell"), ("false", ("true", "true", "false", "true", "true"), "false"))

    def test_docs_only_and_shell_only(self):
        self.changed("docs/notes.md")
        self.assertEqual(self.policy(), ("true", ("false", "false", "false", "false", "false"), "false"))
        self.base = self.git("rev-parse", "HEAD")
        self.changed("apps/goosic-gpui/src/test.rs")
        self.assertEqual(self.policy(), ("true", ("false", "false", "false", "false", "true"), "false"))

    def test_gpui_manifest_absent_keeps_historical_behavior(self):
        self.git("rm", "apps/goosic-gpui/Cargo.toml")
        self.commit()
        self.base = self.git("rev-parse", "HEAD")
        self.changed("crates/goosic-protocol/src/test.rs")
        self.assertEqual(self.policy(), ("false", ("true", "true", "false", "true", "false"), "false"))

    def test_scoped_passport_only_reuses_exact_gpui_development_tree(self):
        tree = self.git("rev-parse", "HEAD^{tree}")
        self.git("tag", "ci-passed-gpui/" + tree)
        self.assertEqual(self.policy()[2], "true")
        self.assertEqual(self.policy("push")[2], "true")
        self.assertEqual(self.policy(target="main")[2], "false")
        self.assertEqual(self.policy(target="platform/linux")[2], "false")
        self.changed("crates/goosic-protocol/src/test.rs")
        self.assertEqual(self.policy()[2], "false")

    def test_full_passport_still_works_and_manual_cache_runs_ignore_it(self):
        self.changed("crates/goosic-protocol/src/test.rs")
        tree = self.git("rev-parse", "HEAD^{tree}")
        self.git("tag", "ci-passed/" + tree)
        self.git("tag", "ci-passed-gpui/" + tree)
        for target in ("development", "main"):
            self.assertEqual(self.policy(target=target)[2], "true")
            for event in ("schedule", "workflow_dispatch"):
                self.assertEqual(self.policy(event, target, before=""), ("false", ("true", "true", "false", "true", "true"), "false"))

    def test_full_version_only_passport_still_works(self):
        tree = self.git("rev-parse", "HEAD^{tree}")
        self.git("tag", "ci-version-only/" + tree)
        self.assertEqual(self.policy()[2], "true")
        self.assertEqual(self.policy(target="main")[2], "true")
        self.assertEqual(self.policy("workflow_dispatch", "main", before="")[2], "false")

    def test_gpui_passport_never_qualifies_for_full_version_freeze(self):
        # The baseline can have only a GPUI stamp. A freeze must not convert it into a full one.
        tree = self.git("rev-parse", "HEAD^{tree}")
        self.git("tag", "ci-passed-gpui/" + tree)
        self.put("tools/version-only-change.sh", "#!/bin/sh\nexit 0\n")
        self.commit()
        self.assertEqual(self.guard("version", BEFORE=self.base)["only"], "false")
        self.git("tag", "ci-passed/" + tree, self.base)
        self.assertEqual(self.guard("version", BEFORE=self.base)["only"], "true")

    def local(self, event="pull_request", target="development"):
        common = {"GITHUB_EVENT_NAME": event, "TARGET": target}
        scope = self.guard("scope", **common)["gpui-development"]
        out = self.guard("local", GPUI_DEVELOPMENT=scope, **common)
        return out["macos"], out["windows"], json.loads(out["runners"])

    def test_local_stamps_leave_out_only_their_own_system_and_tree(self):
        everywhere = ("false", "false", ["ubuntu-latest", "macos-latest", "windows-latest"])
        tree = self.git("rev-parse", "HEAD^{tree}")
        self.assertEqual(self.local(), everywhere)
        self.git("tag", "ci-local-gpui-macos/" + tree)
        self.assertEqual(self.local(), ("true", "false", ["ubuntu-latest", "windows-latest"]))
        # A check without the native shell never counts where that shell is still built.
        self.assertEqual(self.local(target="main"), everywhere)
        self.git("tag", "ci-local-macos/" + tree)
        self.git("tag", "ci-local-windows/" + tree)
        for target in ("development", "main", "release/0.5"):
            self.assertEqual(self.local(target=target), ("true", "true", ["ubuntu-latest"]))
        for event in ("schedule", "workflow_dispatch"):
            self.assertEqual(self.local(event, "main"), everywhere)
        # It is not a full passport: Linux still has to pass on GitHub.
        self.assertEqual(self.policy()[2], "false")
        self.changed("crates/goosic-protocol/src/test.rs")
        self.assertEqual(self.local(), everywhere)


if __name__ == "__main__":
    unittest.main(verbosity=2)
