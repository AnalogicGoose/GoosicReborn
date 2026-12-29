#!/usr/bin/env python3
"""Require evidence from each selected job, not GitHub's aggregate matrix result.

Read the JSON response of the current run's attempt-specific jobs endpoint from
stdin. No credentials, remote changes or build work happen in this verifier.
"""
import json
import os
import sys

FLAGS = ("RUST", "SWIFT", "LINUX", "WINDOWS", "GPUI", "GPUI_DEVELOPMENT",
         "MACOS_LOCAL", "WINDOWS_LOCAL")
ADVISORY = "Rust (windows-latest)"
WINDOWS_TEST = "Run cargo test --workspace"
OS_NAMES = ("ubuntu-latest", "macos-latest", "windows-latest")


class EvidenceError(ValueError):
    """A controlled diagnostic that contains no API payload."""


def expected_jobs(flags):
    if set(flags) != set(FLAGS) or any(value not in ("true", "false") for value in flags.values()):
        raise EvidenceError("Missing or invalid CI guard selection.")
    # GPUI development leaves the two retired native shells out; every other target needs them.
    development = flags["GPUI_DEVELOPMENT"] == "true"
    native = ("false", "false") if development else ("true", "true")
    required = ("RUST", "GPUI") if development else ("RUST",)
    if (flags["SWIFT"], flags["WINDOWS"]) != native or any(flags[n] != "true" for n in required):
        raise EvidenceError("The existing passing-tree seal conditions were not met.")
    names = {
        "Decide what to build",
        "Rust (ubuntu-latest)",
        "Rust (macos-latest)",
        ADVISORY,
        "Rust performance",
        "Rust coverage",
        "Shell JavaScript (offline)",
    }
    if not development:
        names.update(("Shell (macOS, AppKit)", "Shell (Windows, WinUI)"))
    if flags["GPUI"] == "true":
        names.update(f"Shell (GPUI, {os_name})" for os_name in OS_NAMES)
    if flags["LINUX"] == "true":
        names.update(("Shell (Linux, GTK 4, Rust)", "Shell (Linux, Flatpak)"))
    # A system the owner's own computer stamped for this exact tree has no jobs here.
    for flag, runner, shell in (
        ("MACOS_LOCAL", "macos-latest", "Shell (macOS, AppKit)"),
        ("WINDOWS_LOCAL", "windows-latest", "Shell (Windows, WinUI)"),
    ):
        if flags[flag] == "true":
            names -= {f"Rust ({runner})", f"Shell (GPUI, {runner})", shell}
    return names


def verify(payload, flags, run_id, attempt):
    """Return whether the explicitly advisory Windows test completed with failure."""
    if not isinstance(payload, dict):
        raise EvidenceError("Invalid workflow jobs evidence.")
    jobs, total = payload.get("jobs"), payload.get("total_count")
    # One API page holds all current CI jobs. Never accept a truncated response.
    if not isinstance(jobs, list) or type(total) is not int or total != len(jobs):
        raise EvidenceError("Incomplete workflow jobs evidence; refusing to stamp.")
    if run_id <= 0 or attempt <= 0:
        raise EvidenceError("Invalid workflow run or attempt.")
    expected = expected_jobs(flags)
    seen = {}
    job_ids = set()
    for job in jobs:
        if not isinstance(job, dict):
            raise EvidenceError("Invalid workflow job record.")
        name = job.get("name")
        if not isinstance(name, str):
            raise EvidenceError("Invalid workflow job name.")
        # Excludes the seal itself (necessarily in progress) and unselected suites.
        if name not in expected:
            continue
        if name in seen:
            raise EvidenceError(f"Duplicate job evidence: {name}.")
        job_id = job.get("id")
        if type(job_id) is not int or job_id <= 0 or job_id in job_ids:
            raise EvidenceError(f"Invalid or duplicate job identity: {name}.")
        job_ids.add(job_id)
        if type(job.get("run_id")) is not int or job["run_id"] != run_id:
            raise EvidenceError(f"Job belongs to a different run: {name}.")
        # The attempt-specific endpoint is the authority; some API versions also
        # include run_attempt, in which case contradictory evidence is refused.
        if "run_attempt" in job and (
            type(job["run_attempt"]) is not int or job["run_attempt"] != attempt
        ):
            raise EvidenceError(f"Job belongs to a different attempt: {name}.")
        seen[name] = job

    def conclusion(record):
        result = record.get("conclusion")
        return result if result in ("success", "failure", "cancelled", "skipped", "timed_out", "neutral", "action_required") else "unknown"

    advisory_failed = False
    for name in sorted(expected):
        job = seen.get(name)
        if job is None:
            raise EvidenceError(f"Missing job in this attempt: {name}; rerun all jobs.")
        if job.get("status") != "completed":
            raise EvidenceError(f"Job did not complete: {name}.")
        result = conclusion(job)
        if name != ADVISORY:
            if result != "success":
                raise EvidenceError(f"Required job {name}: {result}; refusing to stamp.")
            continue
        # Windows Rust is intentionally advisory in ci.yml. An actual failed test
        # remains advisory; a canceled, skipped, unstarted or setup-failed leg is
        # not a completed test. GitHub may report job success for an allowed failure.
        if result not in ("success", "failure"):
            raise EvidenceError(f"Advisory job {name}: {result}; refusing to stamp.")
        steps = job.get("steps")
        if not isinstance(steps, list):
            raise EvidenceError(f"No test-step evidence for {name}.")
        tests = [
            step for step in steps
            if isinstance(step, dict) and step.get("name") == WINDOWS_TEST
        ]
        if (
            len(tests) != 1
            or tests[0].get("status") != "completed"
            or conclusion(tests[0]) not in ("success", "failure")
        ):
            raise EvidenceError(f"Advisory test did not run to completion: {name}.")
        advisory_failed = result == "failure" or conclusion(tests[0]) == "failure"
    return advisory_failed


def main():
    try:
        flags = {name: os.environ[f"CI_GUARD_{name}"] for name in FLAGS}
        if os.environ.get("CI_GUARD_KNOWN_GOOD") != "false":
            raise EvidenceError("This attempt did not select a fresh build.")
        run_id = int(os.environ["GITHUB_RUN_ID"])
        attempt = int(os.environ["GITHUB_RUN_ATTEMPT"])
        advisory_failed = verify(json.load(sys.stdin), flags, run_id, attempt)
    except EvidenceError as error:
        print(error, file=sys.stderr)
        return 1
    except (KeyError, TypeError, ValueError):
        # Do not print malformed JSON, arbitrary environment values or API bodies.
        print("Unable to verify workflow jobs evidence.", file=sys.stderr)
        return 1
    if advisory_failed:
        print("Required jobs passed; advisory Windows Rust job/test reported failure after test execution.")
    else:
        print("Every selected required job and the advisory Windows Rust test passed.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
