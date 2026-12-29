#!/usr/bin/env python3
"""Offline regression fixtures for the passing-tree gate. No GitHub calls or tags."""
import copy
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import unittest

PATH = Path(__file__).with_name("check-ci-seal.py")
SPEC = importlib.util.spec_from_file_location("check_ci_seal", PATH)
seal = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(seal)

RUN = 123
ATTEMPT = 2
BASE = dict(RUST="true", SWIFT="true", LINUX="false", WINDOWS="true", GPUI="true",
            GPUI_DEVELOPMENT="false", MACOS_LOCAL="false", WINDOWS_LOCAL="false")
DEVELOPMENT = dict(BASE, SWIFT="false", WINDOWS="false", GPUI_DEVELOPMENT="true")


def fixture(flags=BASE):
    jobs = []
    for number, name in enumerate(sorted(seal.expected_jobs(flags)), 1):
        jobs.append(dict(
            id=number, name=name, run_id=RUN, run_attempt=ATTEMPT,
            status="completed", conclusion="success",
            steps=[dict(name=seal.WINDOWS_TEST, status="completed", conclusion="success")]
            if name == seal.ADVISORY else [],
        ))
    # The seal itself is running, and unselected jobs may be skipped.
    jobs.extend([
        dict(id=90, name="Stamp this tree as passing", status="in_progress", conclusion=None, run_id=RUN),
        dict(id=91, name="Stamp this tree as a version freeze", status="completed", conclusion="skipped", run_id=RUN),
    ])
    return dict(total_count=len(jobs), jobs=jobs)


def job(data, name):
    return next(item for item in data["jobs"] if item["name"] == name)


class SealTests(unittest.TestCase):
    def test_full_attempt_passes_and_expected_platforms_are_exact(self):
        self.assertFalse(seal.verify(fixture(), BASE, RUN, ATTEMPT))
        self.assertEqual(seal.expected_jobs(BASE), {
            "Decide what to build", "Rust (ubuntu-latest)", "Rust (macos-latest)",
            "Rust (windows-latest)", "Rust performance", "Rust coverage",
            "Shell JavaScript (offline)", "Shell (macOS, AppKit)", "Shell (Windows, WinUI)",
            "Shell (GPUI, ubuntu-latest)", "Shell (GPUI, macos-latest)", "Shell (GPUI, windows-latest)",
        })
        no_gpui = dict(BASE, GPUI="false")
        names = seal.expected_jobs(no_gpui)
        self.assertNotIn("Shell (GPUI, macos-latest)", names)
        self.assertNotIn("Shell (Linux, Flatpak)", names)
        self.assertFalse(seal.verify(fixture(no_gpui), no_gpui, RUN, ATTEMPT))
        linux = dict(BASE, LINUX="true")
        self.assertIn("Shell (Linux, Flatpak)", seal.expected_jobs(linux))
        self.assertFalse(seal.verify(fixture(linux), linux, RUN, ATTEMPT))
        with self.assertRaises(seal.EvidenceError):
            seal.verify(fixture(), linux, RUN, ATTEMPT)

    def test_gpui_development_leaves_out_only_the_retired_shells(self):
        retired = {"Shell (macOS, AppKit)", "Shell (Windows, WinUI)"}
        self.assertEqual(seal.expected_jobs(DEVELOPMENT), seal.expected_jobs(BASE) - retired)
        self.assertFalse(seal.verify(fixture(DEVELOPMENT), DEVELOPMENT, RUN, ATTEMPT))
        data = fixture(DEVELOPMENT)
        job(data, "Shell (GPUI, macos-latest)")["conclusion"] = "cancelled"
        with self.assertRaises(seal.EvidenceError):
            seal.verify(data, DEVELOPMENT, RUN, ATTEMPT)
        # Its evidence never counts for a target that still needs the native shells.
        with self.assertRaises(seal.EvidenceError):
            seal.verify(fixture(DEVELOPMENT), BASE, RUN, ATTEMPT)
        for flags in (dict(DEVELOPMENT, GPUI="false"), dict(DEVELOPMENT, SWIFT="true")):
            with self.assertRaises(seal.EvidenceError):
                seal.expected_jobs(flags)

    def test_locally_checked_systems_need_no_job_and_the_others_still_do(self):
        mac = {"Rust (macos-latest)", "Shell (GPUI, macos-latest)", "Shell (macOS, AppKit)"}
        windows = {seal.ADVISORY, "Shell (GPUI, windows-latest)", "Shell (Windows, WinUI)"}
        for local, gone in ((dict(MACOS_LOCAL="true"), mac), (dict(WINDOWS_LOCAL="true"), windows),
                            (dict(MACOS_LOCAL="true", WINDOWS_LOCAL="true"), mac | windows)):
            flags = dict(BASE, **local)
            self.assertEqual(seal.expected_jobs(flags), seal.expected_jobs(BASE) - gone)
            self.assertFalse(seal.verify(fixture(flags), flags, RUN, ATTEMPT))
            with self.assertRaises(seal.EvidenceError):
                seal.verify(fixture(flags), BASE, RUN, ATTEMPT)

    def test_cancelled_rust_mac_and_gpui_legs_never_pass(self):
        for name in ("Rust (macos-latest)", "Shell (GPUI, macos-latest)", "Shell (GPUI, windows-latest)"):
            for result in ("cancelled", "skipped", "failure", "timed_out", None):
                with self.subTest(name=name, result=result):
                    data = fixture()
                    job(data, name)["conclusion"] = result
                    with self.assertRaises(seal.EvidenceError):
                        seal.verify(data, BASE, RUN, ATTEMPT)

    def test_partial_attempt_missing_duplicate_and_in_progress_jobs_refused(self):
        data = fixture()
        data["jobs"].remove(job(data, "Rust (macos-latest)"))
        data["total_count"] -= 1
        with self.assertRaisesRegex(seal.EvidenceError, "Missing job"):
            seal.verify(data, BASE, RUN, ATTEMPT)
        data = fixture()
        data["jobs"].append(copy.deepcopy(job(data, "Rust (macos-latest)")))
        data["total_count"] += 1
        with self.assertRaisesRegex(seal.EvidenceError, "Duplicate"):
            seal.verify(data, BASE, RUN, ATTEMPT)
        data = fixture()
        job(data, "Rust (macos-latest)")["status"] = "queued"
        with self.assertRaisesRegex(seal.EvidenceError, "did not complete"):
            seal.verify(data, BASE, RUN, ATTEMPT)

    def test_windows_advisory_policy_requires_evidence_of_executed_test(self):
        for job_result in ("success", "failure"):
            data = fixture()
            evidence = job(data, seal.ADVISORY)
            evidence["conclusion"] = job_result
            evidence["steps"][0]["conclusion"] = "failure"
            self.assertTrue(seal.verify(data, BASE, RUN, ATTEMPT))
        for steps, result in (
            ([], "success"),
            (None, "failure"),
            ([], "cancelled"),
            ([dict(name=seal.WINDOWS_TEST, status="completed", conclusion="skipped")], "success"),
            ([dict(name=seal.WINDOWS_TEST, status="completed", conclusion="cancelled")], "success"),
        ):
            data = fixture()
            evidence = job(data, seal.ADVISORY)
            evidence["steps"], evidence["conclusion"] = steps, result
            with self.assertRaises(seal.EvidenceError):
                seal.verify(data, BASE, RUN, ATTEMPT)

    def test_wrong_run_attempt_invalid_guard_and_truncated_payload_refused(self):
        for field, value in (("run_id", RUN + 1), ("run_attempt", ATTEMPT - 1)):
            data = fixture()
            job(data, "Rust (macos-latest)")[field] = value
            with self.assertRaises(seal.EvidenceError):
                seal.verify(data, BASE, RUN, ATTEMPT)
        data = fixture()
        data["total_count"] += 1
        with self.assertRaisesRegex(seal.EvidenceError, "Incomplete"):
            seal.verify(data, BASE, RUN, ATTEMPT)
        for payload in (None, {}, {"jobs": "error", "total_count": 1}):
            with self.assertRaises(seal.EvidenceError):
                seal.verify(payload, BASE, RUN, ATTEMPT)
        for flags in ({}, dict(BASE, GPUI="error"), dict(BASE, RUST="false")):
            with self.assertRaises(seal.EvidenceError):
                seal.verify(fixture(), flags, RUN, ATTEMPT)

    def test_cli_and_failed_api_pipeline_fail_closed_without_printing_payload(self):
        env = {
            **os.environ,
            **{f"CI_GUARD_{name}": value for name, value in BASE.items()},
            "CI_GUARD_KNOWN_GOOD": "false",
            "GITHUB_RUN_ID": str(RUN),
            "GITHUB_RUN_ATTEMPT": str(ATTEMPT),
        }
        good = subprocess.run([sys.executable, "-B", str(PATH)], input=json.dumps(fixture()),
                              text=True, capture_output=True, env=env)
        self.assertEqual(good.returncode, 0)
        bad = subprocess.run([sys.executable, "-B", str(PATH)], input="untrusted_api_payload",
                             text=True, capture_output=True, env=env)
        self.assertNotEqual(bad.returncode, 0)
        self.assertNotIn("untrusted_api_payload", bad.stderr)
        # Even plausible successful JSON from a failed upstream API command cannot reach stamping.
        failed_api = subprocess.run(
            ["bash", "-c", 'set -euo pipefail; (cat; exit 22) | "$1" -B "$2"; echo STAMP',
             "fixture", sys.executable, str(PATH)], input=json.dumps(fixture()),
            text=True, capture_output=True, env=env,
        )
        self.assertNotEqual(failed_api.returncode, 0)
        self.assertNotIn("STAMP", failed_api.stdout)


if __name__ == "__main__":
    unittest.main()
