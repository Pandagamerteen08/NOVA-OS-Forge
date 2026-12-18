"""Focused tests for the custom NOVA badge generator, safety and workflow."""

from __future__ import annotations

import copy
import json
import os
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock
from xml.etree import ElementTree as ET

sys.path.insert(0, str(Path(__file__).resolve().parent))

import badges

ROOT = Path(__file__).resolve().parents[1]
REPO = badges.REPOSITORY


def local_name(tag):
    return tag.rsplit("}", 1)[-1]


def sample_data():
    return {
        "schema": 1,
        "repository": REPO,
        "metrics": {
            "stars": 12,
            "forks": 3,
            "open_issues": 4,
            "license": "MIT",
            "last_commit": {
                "sha": "abcdef1234567890abcdef1234567890abcdef12",
                "short": "abcdef1",
                "date": "2026-01-02",
            },
            "release": "v1.2.3",
        },
        "languages": {
            "Rust": 2531760,
            "Python": 425647,
            "PowerShell": 9989,
            "Shell": 4835,
            "Linker Script": 3970,
        },
        "validation": {
            "workflow": "NOVA OS Validation",
            "run_id": 321,
            "status": "completed",
            "conclusion": "success",
            "head_sha": "abcdef1234567890abcdef1234567890abcdef12",
            "jobs": {
                "host_windows": {
                    "name": "Host checks (windows-latest)",
                    "status": "completed",
                    "conclusion": "success",
                },
                "host_linux": {
                    "name": "Host checks (ubuntu-latest)",
                    "status": "completed",
                    "conclusion": "success",
                },
                "host_macos": {
                    "name": "Host checks (macos-latest)",
                    "status": "completed",
                    "conclusion": "success",
                },
                "qemu_windows": {
                    "name": "Consolidated QEMU boot validation (Windows)",
                    "status": "completed",
                    "conclusion": "success",
                },
                "qemu_linux": {
                    "name": "Consolidated QEMU boot validation (Linux)",
                    "status": "completed",
                    "conclusion": "success",
                },
                "freebsd_advisory": {
                    "name": "FreeBSD tooling check",
                    "status": "completed",
                    "conclusion": "success",
                },
            },
        },
    }


def svg_texts(svg):
    root = ET.fromstring(svg)
    return [
        "".join(element.itertext())
        for element in root.iter()
        if local_name(element.tag) == "text"
    ]


def svg_value(svg):
    texts = svg_texts(svg)
    return texts[1] if len(texts) > 1 else ""


def assert_rendered_status(testcase, svg, value, color):
    """Assert both the visible status word and its accent stroke colour."""
    testcase.assertEqual(svg_value(svg), value)
    testcase.assertIn('stroke="' + color + '"', svg)


def make_temp_repo(directory):
    badges_dir = Path(directory) / "assets" / "badges"
    data = sample_data()
    badges.write_data(badges_dir / "data.json", data)
    badges.write_badges(badges_dir, data)
    lines = ["# Test badge inventory", ""]
    for relative in sorted(badges.expected_badges(data)):
        lines.append("`assets/badges/" + relative + "`")
    (badges_dir / "README.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
    return badges_dir, data


class FakeClient:
    def __init__(self, responses):
        self.responses = responses
        self.calls = []

    def get(self, path, allow_404=False):
        self.calls.append((path, allow_404))
        if path not in self.responses:
            if allow_404:
                return None
            raise badges.GitHubApiError(path, "missing fixture", 404)
        value = self.responses[path]
        if isinstance(value, Exception):
            raise value
        return value


def baseline_responses():
    return {
        "/repos/" + REPO: {
            "stargazers_count": 7,
            "forks_count": 2,
            "license": {"spdx_id": "GPL-3.0"},
        },
        "/repos/" + REPO + "/issues?state=open&per_page=100&page=1": [
            {"number": 1},
            {"number": 2, "pull_request": {"url": "https://example.invalid"}},
            {"number": 3},
        ],
        "/repos/" + REPO + "/commits?sha=main&per_page=100&page=1": [
            {
                "sha": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "commit": {
                    "message": "chore(badges): refresh custom badge data [skip ci]",
                    "committer": {"date": "2026-12-17T00:00:00Z"},
                },
            },
            {
                "sha": "abcdef1234567890abcdef1234567890abcdef12",
                "commit": {
                    "message": "feat: real project commit",
                    "committer": {"date": "2026-12-16T12:00:00Z"},
                },
            },
        ],
        "/repos/" + REPO + "/releases/latest": None,
        "/repos/" + REPO + "/languages": {
            "Rust": 2531760,
            "Python": 425647,
            "PowerShell": 9989,
            "Shell": 4835,
            "Linker Script": 3970,
        },
        "/repos/"
        + REPO
        + "/actions/workflows/rust-check.yml/runs?branch=main&per_page=1": {
            "workflow_runs": [
                {
                    "id": 321,
                    "status": "completed",
                    "conclusion": "success",
                    "head_sha": "abcdef1234567890abcdef1234567890abcdef12",
                }
            ]
        },
        "/repos/" + REPO + "/actions/runs/321/jobs?per_page=100": {
            "jobs": [
                {"name": "Host checks (windows-latest)", "status": "completed", "conclusion": "success"},
                {"name": "Host checks (ubuntu-latest)", "status": "completed", "conclusion": "success"},
                {"name": "Host checks (macos-latest)", "status": "completed", "conclusion": "success"},
                {
                    "name": "Consolidated QEMU boot validation (Windows)",
                    "status": "completed",
                    "conclusion": "success",
                },
                {
                    "name": "Consolidated QEMU boot validation (Linux)",
                    "status": "completed",
                    "conclusion": "success",
                },
                {
                    "name": "FreeBSD tooling check",
                    "status": "completed",
                    "conclusion": "success",
                },
            ]
        },
    }


class StateMappingTests(unittest.TestCase):
    def test_completed_success_is_the_only_success_state(self):
        cases = {
            ("completed", "success"): "success",
            ("completed", "failure"): "failure",
            ("completed", "timed_out"): "timed_out",
            ("completed", "startup_failure"): "startup_failure",
            ("completed", "action_required"): "action_required",
            ("completed", "cancelled"): "cancelled",
            ("completed", "skipped"): "skipped",
            ("completed", "neutral"): "neutral",
            ("completed", "stale"): "stale",
            ("queued", None): "queued",
            ("requested", None): "queued",
            ("waiting", None): "queued",
            ("pending", None): "queued",
            ("in_progress", None): "running",
            (None, None): "missing",
            ("completed", None): "unavailable",
            ("unavailable", None): "unavailable",
            ("mystery", None): "unavailable",
            (None, "success"): "unavailable",
            ("in_progress", "success"): "running",
        }
        for (status, conclusion), expected in cases.items():
            with self.subTest(status=status, conclusion=conclusion):
                self.assertEqual(
                    badges.classify_workflow_state(status, conclusion), expected
                )

    def test_only_passing_uses_green(self):
        for state, (word, accent) in badges.STATE_PRESENTATION.items():
            with self.subTest(state=state):
                self.assertTrue(word)
                if state == "success":
                    self.assertEqual(accent, "green")
                    self.assertEqual(word, "passing")
                else:
                    self.assertNotEqual(accent, "green")
                    self.assertNotEqual(word, "passing")

    def test_queued_running_failed_and_cancelled_are_never_success(self):
        for status, conclusion in [
            ("queued", None),
            ("requested", None),
            ("in_progress", None),
            ("completed", "failure"),
            ("completed", "timed_out"),
            ("completed", "cancelled"),
            ("completed", "skipped"),
            ("unknown", None),
        ]:
            state = badges.classify_workflow_state(status, conclusion)
            self.assertNotEqual(state, "success")
            word, accent = badges.STATE_PRESENTATION[state]
            self.assertNotEqual(accent, "green")
            self.assertNotEqual(word, "passing")

    def test_combine_states(self):
        self.assertEqual(badges.combine_states(["success", "success"]), "success")
        self.assertEqual(badges.combine_states(["success", "failure"]), "failure")
        self.assertEqual(badges.combine_states(["success", "timed_out"]), "timed_out")
        self.assertEqual(badges.combine_states(["success", "running"]), "running")
        self.assertEqual(badges.combine_states(["success", "queued"]), "queued")
        self.assertEqual(badges.combine_states(["success", "pending"]), "queued")
        self.assertEqual(badges.combine_states(["success", "cancelled"]), "cancelled")
        self.assertEqual(badges.combine_states(["success", "skipped"]), "skipped")
        self.assertEqual(badges.combine_states(["success", "missing"]), "missing")
        self.assertEqual(badges.combine_states(["success", "unavailable"]), "unavailable")
        self.assertEqual(badges.combine_states(["success", "neutral"]), "neutral")
        self.assertEqual(badges.combine_states(["success", "stale"]), "stale")
        self.assertEqual(badges.combine_states(["success", "action_required"]), "action_required")
        self.assertEqual(badges.combine_states(["success", "startup_failure"]), "startup_failure")
        self.assertEqual(badges.combine_states(["failure", "unavailable"]), "failure")
        self.assertEqual(badges.combine_states(["running", "failure"]), "failure")
        self.assertEqual(badges.combine_states(["timed_out", "failure"]), "failure")
        self.assertEqual(badges.combine_states(["missing", "cancelled"]), "missing")
        self.assertEqual(badges.combine_states([]), "missing")


class ValidationResolutionTests(unittest.TestCase):
    def test_baseline_all_success(self):
        states = badges.resolve_validation_states(sample_data())
        for key in [
            "overall",
            "workflow",
            "host_overall",
            "qemu_overall",
            "host_windows",
            "host_linux",
            "host_macos",
            "qemu_windows",
            "qemu_linux",
            "freebsd_advisory",
        ]:
            self.assertEqual(states[key], "success", key)

    def test_queued_run_with_missing_jobs_is_not_success(self):
        data = sample_data()
        data["validation"]["status"] = "queued"
        data["validation"]["conclusion"] = None
        data["validation"]["jobs"] = {key: None for key in badges.JOB_KEYS}
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "queued")
        self.assertEqual(states["workflow"], "queued")
        for key in badges.JOB_KEYS:
            self.assertEqual(states[key], "queued", key)
        self.assertEqual(states["host_overall"], "queued")
        self.assertEqual(states["qemu_overall"], "queued")

    def test_in_progress_run_with_missing_jobs_is_pending_not_success(self):
        data = sample_data()
        data["validation"]["status"] = "in_progress"
        data["validation"]["conclusion"] = None
        data["validation"]["jobs"] = {key: None for key in badges.JOB_KEYS}
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "running")
        self.assertEqual(states["workflow"], "running")
        for key in badges.JOB_KEYS:
            self.assertEqual(states[key], "pending", key)
        self.assertEqual(states["host_overall"], "queued")

    def test_failed_run_is_failing(self):
        data = sample_data()
        data["validation"]["status"] = "completed"
        data["validation"]["conclusion"] = "failure"
        data["validation"]["jobs"]["host_linux"]["conclusion"] = "failure"
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "failure")
        self.assertEqual(states["workflow"], "failure")
        self.assertEqual(states["host_linux"], "failure")
        self.assertEqual(states["host_overall"], "failure")
        self.assertEqual(states["qemu_overall"], "success")

    def test_one_skipped_job_prevents_aggregate_success(self):
        data = sample_data()
        data["validation"]["jobs"]["host_macos"]["conclusion"] = "skipped"
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "skipped")
        self.assertEqual(states["workflow"], "success")
        self.assertEqual(states["host_macos"], "skipped")
        self.assertEqual(states["host_overall"], "skipped")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "skipped", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-host-overall.svg"], "skipped", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "passing", "#2EA043"
        )

    def test_cancelled_job_prevents_aggregate_success(self):
        data = sample_data()
        data["validation"]["jobs"]["qemu_linux"]["conclusion"] = "cancelled"
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "cancelled")
        self.assertEqual(states["workflow"], "success")
        self.assertEqual(states["qemu_linux"], "cancelled")
        self.assertEqual(states["qemu_overall"], "cancelled")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "cancelled", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-qemu-linux.svg"], "cancelled", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-qemu-overall.svg"], "cancelled", "#6B7280"
        )

    def test_api_failure_state_is_unavailable(self):
        data = sample_data()
        data["validation"]["status"] = "unavailable"
        data["validation"]["conclusion"] = None
        data["validation"]["jobs"] = {
            key: {
                "name": badges.JOB_NAMES[key],
                "status": "unavailable",
                "conclusion": None,
            }
            for key in badges.JOB_KEYS
        }
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "unavailable")
        self.assertEqual(states["workflow"], "unavailable")
        for key in badges.JOB_KEYS:
            self.assertEqual(states[key], "unavailable", key)
        self.assertEqual(states["host_overall"], "unavailable")
        self.assertEqual(states["qemu_overall"], "unavailable")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "unavailable", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "unavailable", "#6B7280"
        )

    def test_missing_run_is_not_run(self):
        data = sample_data()
        data["validation"]["status"] = "missing"
        data["validation"]["conclusion"] = None
        data["validation"]["run_id"] = None
        data["validation"]["jobs"] = {key: None for key in badges.JOB_KEYS}
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "missing")
        self.assertEqual(states["workflow"], "missing")
        self.assertEqual(states["host_windows"], "missing")
        self.assertEqual(states["host_overall"], "missing")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "not run", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "not run", "#6B7280"
        )

    def test_freebsd_failure_with_successful_workflow_is_complete_failure(self):
        data = sample_data()
        data["validation"]["conclusion"] = "success"
        data["validation"]["jobs"]["freebsd_advisory"]["conclusion"] = "failure"
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "failure")
        self.assertEqual(states["workflow"], "success")
        self.assertEqual(states["host_overall"], "success")
        self.assertEqual(states["qemu_overall"], "success")
        self.assertEqual(states["freebsd_advisory"], "failure")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "failing", "#E05D44"
        )
        self.assertIn("COMPLETE VALIDATION", svg_texts(svgs["generated/validation-overall.svg"]))
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "passing", "#2EA043"
        )
        self.assertIn("WORKFLOW RESULT", svg_texts(svgs["generated/validation-workflow.svg"]))
        assert_rendered_status(
            self, svgs["generated/validation-host-overall.svg"], "passing", "#2EA043"
        )
        assert_rendered_status(
            self, svgs["generated/validation-qemu-overall.svg"], "passing", "#2EA043"
        )
        assert_rendered_status(
            self, svgs["generated/validation-freebsd-advisory.svg"], "failing", "#E05D44"
        )
        self.assertIn(
            "FREEBSD \u00b7 TOOLING",
            svg_texts(svgs["generated/validation-freebsd-advisory.svg"]),
        )

    def test_all_six_jobs_success_is_complete_passing(self):
        data = sample_data()
        svgs = badges.expected_badges(data)
        for path in (
            "generated/validation-overall.svg",
            "generated/validation-workflow.svg",
            "generated/validation-host-overall.svg",
            "generated/validation-qemu-overall.svg",
            "generated/validation-host-windows.svg",
            "generated/validation-host-linux.svg",
            "generated/validation-host-macos.svg",
            "generated/validation-qemu-windows.svg",
            "generated/validation-qemu-linux.svg",
            "generated/validation-freebsd-advisory.svg",
        ):
            with self.subTest(path=path):
                assert_rendered_status(self, svgs[path], "passing", "#2EA043")
                self.assertIn("passing", svgs[path])
        self.assertIn(
            "FREEBSD \u00b7 TOOLING",
            svg_texts(svgs["generated/validation-freebsd-advisory.svg"]),
        )

    def test_required_job_failure_wins_over_passing_jobs(self):
        data = sample_data()
        data["validation"]["conclusion"] = "success"
        data["validation"]["jobs"]["host_linux"]["conclusion"] = "failure"
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "failure")
        self.assertEqual(states["host_overall"], "failure")
        self.assertEqual(states["workflow"], "success")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "failing", "#E05D44"
        )
        assert_rendered_status(
            self, svgs["generated/validation-host-overall.svg"], "failing", "#E05D44"
        )
        assert_rendered_status(
            self, svgs["generated/validation-host-linux.svg"], "failing", "#E05D44"
        )

    def test_required_job_running_blocks_complete_success(self):
        data = sample_data()
        data["validation"]["status"] = "in_progress"
        data["validation"]["conclusion"] = None
        data["validation"]["jobs"]["host_windows"] = {
            "name": badges.JOB_NAMES["host_windows"],
            "status": "in_progress",
            "conclusion": None,
        }
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "running")
        self.assertEqual(states["workflow"], "running")
        self.assertEqual(states["host_windows"], "running")
        self.assertEqual(states["host_overall"], "running")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "running", "#2F5BFF"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "running", "#2F5BFF"
        )
        assert_rendered_status(
            self, svgs["generated/validation-host-overall.svg"], "running", "#2F5BFF"
        )
        assert_rendered_status(
            self, svgs["generated/validation-host-windows.svg"], "running", "#2F5BFF"
        )
        self.assertNotIn("#2EA043", svgs["generated/validation-overall.svg"])

    def test_missing_job_is_not_run_and_blocks_success(self):
        data = sample_data()
        del data["validation"]["jobs"]["qemu_linux"]
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["qemu_linux"], "missing")
        self.assertEqual(states["qemu_overall"], "missing")
        self.assertEqual(states["overall"], "missing")
        self.assertEqual(states["workflow"], "success")
        self.assertEqual(states["host_overall"], "success")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-qemu-linux.svg"], "not run", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-qemu-overall.svg"], "not run", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "not run", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-host-overall.svg"], "passing", "#2EA043"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "passing", "#2EA043"
        )

    def test_incomplete_workflow_with_all_jobs_success_is_not_green(self):
        for status, expected, color in (
            ("in_progress", "running", "#2F5BFF"),
            ("queued", "queued", "#F2B84B"),
        ):
            with self.subTest(status=status):
                data = sample_data()
                data["validation"]["status"] = status
                data["validation"]["conclusion"] = None
                states = badges.resolve_validation_states(data)
                self.assertEqual(states["overall"], expected)
                self.assertEqual(states["workflow"], expected)
                self.assertEqual(states["host_overall"], "success")
                self.assertEqual(states["qemu_overall"], "success")
                svgs = badges.expected_badges(data)
                assert_rendered_status(
                    self, svgs["generated/validation-overall.svg"], expected, color
                )
                assert_rendered_status(
                    self, svgs["generated/validation-workflow.svg"], expected, color
                )
                self.assertNotIn("#2EA043", svgs["generated/validation-overall.svg"])

    def test_timeout_startup_action_required_neutral_and_stale_are_not_green(self):
        cases = {
            "timed_out": ("timed out", "#E05D44"),
            "startup_failure": ("startup failure", "#E05D44"),
            "action_required": ("action required", "#E05D44"),
            "neutral": ("neutral", "#6B7280"),
            "stale": ("stale", "#6B7280"),
        }
        for conclusion, (word, color) in cases.items():
            with self.subTest(conclusion=conclusion):
                data = sample_data()
                data["validation"]["jobs"]["host_macos"]["conclusion"] = conclusion
                states = badges.resolve_validation_states(data)
                self.assertEqual(states["overall"], conclusion)
                self.assertEqual(states["host_macos"], conclusion)
                self.assertEqual(states["host_overall"], conclusion)
                self.assertEqual(states["workflow"], "success")
                svgs = badges.expected_badges(data)
                assert_rendered_status(
                    self, svgs["generated/validation-overall.svg"], word, color
                )
                assert_rendered_status(
                    self, svgs["generated/validation-host-overall.svg"], word, color
                )
                assert_rendered_status(
                    self, svgs["generated/validation-host-macos.svg"], word, color
                )
                assert_rendered_status(
                    self, svgs["generated/validation-workflow.svg"], "passing", "#2EA043"
                )

    def test_jobs_api_failure_with_successful_workflow_is_unavailable_not_green(self):
        responses = baseline_responses()
        responses["/repos/" + REPO + "/actions/runs/321/jobs?per_page=100"] = (
            badges.GitHubApiError("jobs", "simulated", 500)
        )
        data, errors = badges.collect_snapshot(FakeClient(responses), REPO)
        self.assertTrue(any("validation jobs" in error for error in errors))
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["workflow"], "success")
        self.assertEqual(states["overall"], "unavailable")
        self.assertEqual(states["host_overall"], "unavailable")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "unavailable", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "passing", "#2EA043"
        )
        assert_rendered_status(
            self, svgs["generated/validation-host-overall.svg"], "unavailable", "#6B7280"
        )
        self.assertNotIn("#2EA043", svgs["generated/validation-overall.svg"])

    def test_newer_validation_run_replaces_older_run(self):
        responses = baseline_responses()
        responses[
            "/repos/"
            + REPO
            + "/actions/workflows/rust-check.yml/runs?branch=main&per_page=1"
        ] = {
            "workflow_runs": [
                {
                    "id": 322,
                    "status": "in_progress",
                    "conclusion": None,
                    "head_sha": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                },
                {
                    "id": 321,
                    "status": "completed",
                    "conclusion": "success",
                    "head_sha": "abcdef1234567890abcdef1234567890abcdef12",
                },
            ]
        }
        responses["/repos/" + REPO + "/actions/runs/322/jobs?per_page=100"] = {
            "jobs": [
                {
                    "name": badges.JOB_NAMES[key],
                    "status": "completed",
                    "conclusion": "success",
                }
                for key in badges.JOB_KEYS
            ]
        }
        responses["/repos/" + REPO + "/actions/runs/321/jobs?per_page=100"] = {
            "jobs": []
        }
        client = FakeClient(responses)
        data, errors = badges.collect_snapshot(client, REPO)
        self.assertEqual(errors, [])
        self.assertEqual(data["validation"]["run_id"], 322)
        self.assertEqual(data["validation"]["status"], "in_progress")
        self.assertEqual(data["validation"]["head_sha"], "b" * 40)
        called_paths = [path for path, _allow_404 in client.calls]
        self.assertIn("/repos/" + REPO + "/actions/runs/322/jobs?per_page=100", called_paths)
        self.assertNotIn(
            "/repos/" + REPO + "/actions/runs/321/jobs?per_page=100", called_paths
        )
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["workflow"], "running")
        self.assertEqual(states["overall"], "running")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "running", "#2F5BFF"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "running", "#2F5BFF"
        )


class MetricFormattingTests(unittest.TestCase):
    def test_metric_values_format_zero_and_nonzero(self):
        values = badges._metric_values(sample_data())
        self.assertEqual(values["stars"], "12")
        self.assertEqual(values["forks"], "3")
        self.assertEqual(values["open_issues"], "4")
        self.assertEqual(values["license"], "MIT")
        self.assertEqual(values["last_commit"], "abcdef1 \u00b7 2026-01-02")
        self.assertEqual(values["release"], "v1.2.3")

    def test_zero_is_zero_and_missing_is_unavailable(self):
        data = sample_data()
        data["metrics"].update(
            {
                "stars": 0,
                "forks": None,
                "open_issues": -1,
                "license": "",
                "last_commit": None,
                "release": None,
            }
        )
        values = badges._metric_values(data)
        self.assertEqual(values["stars"], "0")
        self.assertEqual(values["forks"], "unavailable")
        self.assertEqual(values["open_issues"], "unavailable")
        self.assertEqual(values["license"], "unavailable")
        self.assertEqual(values["last_commit"], "unavailable")
        self.assertEqual(values["release"], "unavailable")

    def test_boolean_counts_are_not_numbers(self):
        data = sample_data()
        data["metrics"]["stars"] = True
        self.assertEqual(badges._metric_values(data)["stars"], "unavailable")

    def test_last_commit_falls_back_to_sha(self):
        data = sample_data()
        data["metrics"]["last_commit"] = {
            "sha": "1234567890abcdef",
            "short": "",
            "date": "",
        }
        self.assertEqual(badges._metric_values(data)["last_commit"], "1234567")


class FixtureCollectionTests(unittest.TestCase):
    def test_fixture_payloads_build_the_snapshot(self):
        client = FakeClient(baseline_responses())
        data, errors = badges.collect_snapshot(client, REPO)
        self.assertEqual(errors, [])
        self.assertEqual(data["metrics"]["stars"], 7)
        self.assertEqual(data["metrics"]["forks"], 2)
        self.assertEqual(data["metrics"]["open_issues"], 2)
        self.assertEqual(data["metrics"]["license"], "GPL-3.0")
        self.assertEqual(data["metrics"]["last_commit"]["short"], "abcdef1")
        self.assertEqual(data["metrics"]["last_commit"]["date"], "2026-12-16")
        self.assertEqual(data["metrics"]["release"], "unreleased")
        self.assertEqual(data["languages"]["Rust"], 2531760)
        self.assertEqual(data["languages"]["Linker Script"], 3970)
        self.assertEqual(data["validation"]["run_id"], 321)
        self.assertEqual(data["validation"]["status"], "completed")
        self.assertEqual(data["validation"]["conclusion"], "success")
        self.assertEqual(
            data["validation"]["jobs"]["freebsd_advisory"]["status"], "completed"
        )
        self.assertTrue(
            any("issues?state=open" in path for path, _ in client.calls)
        )

    def test_prerelease_and_missing_release(self):
        responses = baseline_responses()
        responses["/repos/" + REPO + "/releases/latest"] = {
            "tag_name": "v0.1.0-rc1",
            "prerelease": True,
        }
        data, errors = badges.collect_snapshot(FakeClient(responses), REPO)
        self.assertEqual(errors, [])
        self.assertEqual(data["metrics"]["release"], "v0.1.0-rc1 (pre-release)")
        del responses["/repos/" + REPO + "/releases/latest"]
        data, errors = badges.collect_snapshot(FakeClient(responses), REPO)
        self.assertEqual(errors, [])
        self.assertEqual(data["metrics"]["release"], "unreleased")

    def test_license_null_and_noassertion_are_none(self):
        responses = baseline_responses()
        responses["/repos/" + REPO]["license"] = None
        data, _ = badges.collect_snapshot(FakeClient(responses), REPO)
        self.assertEqual(data["metrics"]["license"], "none")
        responses["/repos/" + REPO]["license"] = {"spdx_id": "NOASSERTION"}
        data, _ = badges.collect_snapshot(FakeClient(responses), REPO)
        self.assertEqual(data["metrics"]["license"], "none")

    def test_api_failures_become_unavailable_never_success(self):
        responses = {
            path: badges.GitHubApiError(path, "simulated API failure", 503)
            for path in baseline_responses()
        }
        client = FakeClient(responses)
        data, errors = badges.collect_snapshot(client, REPO)
        self.assertTrue(errors)
        self.assertIsNone(data["metrics"]["stars"])
        self.assertIsNone(data["metrics"]["forks"])
        self.assertIsNone(data["metrics"]["open_issues"])
        self.assertIsNone(data["metrics"]["license"])
        self.assertIsNone(data["metrics"]["last_commit"])
        self.assertIsNone(data["metrics"]["release"])
        self.assertIsNone(data["languages"])
        self.assertEqual(data["validation"]["status"], "unavailable")
        for key in badges.JOB_KEYS:
            self.assertEqual(data["validation"]["jobs"][key]["status"], "unavailable")
        svgs = badges.expected_badges(data)
        self.assertEqual(svg_value(svgs["generated/repo-stars.svg"]), "unavailable")
        self.assertIn("#6B7280", svgs["generated/repo-stars.svg"])
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "unavailable", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "unavailable", "#6B7280"
        )
        self.assertNotIn("#2EA043", svgs["generated/validation-overall.svg"])
        self.assertEqual(svg_value(svgs["generated/languages.svg"]), "unavailable")
        self.assertIn("GitHub Languages API data is unavailable.", svgs["generated/languages.svg"])
        self.assertNotIn("Rust", svgs["generated/languages.svg"])

    def test_jobs_api_failure_marks_jobs_unavailable_but_keeps_run_failure(self):
        responses = baseline_responses()
        responses["/repos/" + REPO + "/actions/runs/321/jobs?per_page=100"] = (
            badges.GitHubApiError("jobs", "simulated", 500)
        )
        responses["/repos/" + REPO + "/actions/workflows/rust-check.yml/runs?branch=main&per_page=1"] = {
            "workflow_runs": [
                {
                    "id": 321,
                    "status": "completed",
                    "conclusion": "failure",
                    "head_sha": "abcdef1",
                }
            ]
        }
        data, errors = badges.collect_snapshot(FakeClient(responses), REPO)
        self.assertTrue(any("validation jobs" in error for error in errors))
        self.assertEqual(data["validation"]["status"], "completed")
        self.assertEqual(data["validation"]["conclusion"], "failure")
        self.assertEqual(data["validation"]["jobs"]["host_windows"]["status"], "unavailable")
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "failure")
        self.assertEqual(states["workflow"], "failure")
        self.assertEqual(states["host_windows"], "unavailable")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "failing", "#E05D44"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "failing", "#E05D44"
        )

    def test_job_missing_from_api_response_is_not_run_and_not_green(self):
        responses = baseline_responses()
        jobs_path = "/repos/" + REPO + "/actions/runs/321/jobs?per_page=100"
        responses[jobs_path]["jobs"] = [
            job
            for job in responses[jobs_path]["jobs"]
            if job["name"] != badges.JOB_NAMES["qemu_linux"]
        ]
        data, errors = badges.collect_snapshot(FakeClient(responses), REPO)
        self.assertEqual(errors, [])
        self.assertIsNone(data["validation"]["jobs"]["qemu_linux"])
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["qemu_linux"], "missing")
        self.assertEqual(states["qemu_overall"], "missing")
        self.assertEqual(states["overall"], "missing")
        self.assertEqual(states["workflow"], "success")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-qemu-linux.svg"], "not run", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "not run", "#6B7280"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "passing", "#2EA043"
        )

    def test_invalid_language_payload_becomes_unavailable(self):
        for payload in (["Rust"], {"Rust": -1}, {"Rust": True}, {"": 1}):
            with self.subTest(payload=payload):
                responses = baseline_responses()
                responses["/repos/" + REPO + "/languages"] = payload
                data, errors = badges.collect_snapshot(FakeClient(responses), REPO)
                self.assertTrue(any("languages:" in error for error in errors))
                self.assertIsNone(data["languages"])
                svg = badges.expected_badges(data)["generated/languages.svg"]
                self.assertEqual(svg_value(svg), "unavailable")

    def test_no_workflow_runs_is_missing_not_unavailable(self):
        responses = baseline_responses()
        responses[
            "/repos/"
            + REPO
            + "/actions/workflows/rust-check.yml/runs?branch=main&per_page=1"
        ] = {"workflow_runs": []}
        data, errors = badges.collect_snapshot(FakeClient(responses), REPO)
        self.assertEqual(errors, [])
        self.assertEqual(data["validation"]["status"], "missing")
        self.assertIsNone(data["validation"]["jobs"]["host_windows"])
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "missing")
        self.assertEqual(states["host_windows"], "missing")

    def test_queued_run_from_api_is_queued(self):
        responses = baseline_responses()
        responses[
            "/repos/"
            + REPO
            + "/actions/workflows/rust-check.yml/runs?branch=main&per_page=1"
        ] = {
            "workflow_runs": [
                {
                    "id": 321,
                    "status": "queued",
                    "conclusion": None,
                    "head_sha": "abcdef1",
                }
            ]
        }
        responses["/repos/" + REPO + "/actions/runs/321/jobs?per_page=100"] = {
            "jobs": [
                {
                    "name": badges.JOB_NAMES[key],
                    "status": "queued",
                    "conclusion": None,
                }
                for key in badges.JOB_KEYS
            ]
        }
        data, errors = badges.collect_snapshot(FakeClient(responses), REPO)
        self.assertEqual(errors, [])
        states = badges.resolve_validation_states(data)
        self.assertEqual(states["overall"], "queued")
        self.assertEqual(states["workflow"], "queued")
        for key in badges.JOB_KEYS:
            self.assertEqual(states[key], "queued")
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "queued", "#F2B84B"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "queued", "#F2B84B"
        )


class RenderingTests(unittest.TestCase):
    def test_expected_badges_are_deterministic_and_complete(self):
        data = sample_data()
        first = badges.expected_badges(data)
        second = badges.expected_badges(copy.deepcopy(data))
        self.assertEqual(first, second)
        self.assertEqual(len(first), 32)
        static = [path for path in first if path.startswith("static/")]
        generated = [path for path in first if path.startswith("generated/")]
        self.assertEqual(len(static), 15)
        self.assertEqual(len(generated), 17)
        for relative, svg in first.items():
            slug = Path(relative).stem
            self.assertEqual(badges.validate_svg(svg, slug), [], relative)

    def test_static_and_dynamic_values_render(self):
        data = sample_data()
        svgs = badges.expected_badges(data)
        self.assertEqual(svg_value(svgs["generated/repo-stars.svg"]), "12")
        self.assertEqual(svg_value(svgs["generated/repo-forks.svg"]), "3")
        self.assertEqual(svg_value(svgs["generated/repo-open-issues.svg"]), "4")
        self.assertEqual(svg_value(svgs["generated/repo-license.svg"]), "MIT")
        self.assertEqual(
            svg_value(svgs["generated/repo-last-commit.svg"]),
            "abcdef1 \u00b7 2026-01-02",
        )
        self.assertEqual(svg_value(svgs["generated/repo-release.svg"]), "v1.2.3")
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "passing", "#2EA043"
        )
        self.assertIn(
            "COMPLETE VALIDATION", svg_texts(svgs["generated/validation-overall.svg"])
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "passing", "#2EA043"
        )
        self.assertIn(
            "WORKFLOW RESULT", svg_texts(svgs["generated/validation-workflow.svg"])
        )
        self.assertEqual(svg_value(svgs["static/terminal-native.svg"]), "10 native commands")
        self.assertEqual(svg_value(svgs["static/platform-architecture.svg"]), "x86-64")
        self.assertEqual(
            svg_value(svgs["static/status-experimental.svg"]),
            "pre-1.0 / experimental",
        )

    def test_language_panel_lists_every_language_with_bytes_and_percentages(self):
        data = sample_data()
        svg = badges.expected_badges(data)["generated/languages.svg"]
        self.assertEqual(badges.validate_svg(svg, "languages"), [])
        texts = svg_texts(svg)
        self.assertIn("LANGUAGES", texts)
        self.assertIn("5 detected \u00b7 2,976,201 bytes", texts)
        for name, byte_text, percent in (
            ("Rust", "2,531,760 B", "85.1%"),
            ("Python", "425,647 B", "14.3%"),
            ("PowerShell", "9,989 B", "0.3%"),
            ("Shell", "4,835 B", "0.2%"),
            ("Linker Script", "3,970 B", "0.1%"),
        ):
            with self.subTest(language=name):
                self.assertIn(name, texts)
                self.assertIn(byte_text, texts)
                self.assertIn(percent, texts)
        self.assertIn("PowerShell", svg)
        self.assertIn("Shell", svg)
        self.assertIn("Linker Script", svg)
        self.assertIn("all detected languages shown", svg)

    def test_language_panel_unavailable_and_empty_states(self):
        data = sample_data()
        data["languages"] = None
        svg = badges.expected_badges(data)["generated/languages.svg"]
        self.assertEqual(svg_value(svg), "unavailable")
        self.assertIn("GitHub Languages API data is unavailable.", svg)
        self.assertIn("#6B7280", svg)
        self.assertEqual(badges.validate_svg(svg, "languages"), [])
        data["languages"] = {}
        svg = badges.expected_badges(data)["generated/languages.svg"]
        self.assertEqual(svg_value(svg), "0 detected")
        self.assertIn("No language data was returned.", svg)
        self.assertEqual(badges.validate_svg(svg, "languages"), [])

    def test_language_panel_tiny_percentage_never_rounds_to_zero(self):
        data = sample_data()
        data["languages"] = {"Rust": 999999, "Tiny": 1}
        svg = badges.expected_badges(data)["generated/languages.svg"]
        texts = svg_texts(svg)
        self.assertIn("<0.1%", texts)
        self.assertNotIn("0.0%", texts)
        self.assertEqual(badges.validate_svg(svg, "languages"), [])

    def test_language_percentage_uses_github_one_decimal_half_up_rounding(self):
        self.assertEqual(badges._format_language_percent(1125, 10000), "11.3%")
        self.assertEqual(badges._format_language_percent(1124, 10000), "11.2%")
        self.assertEqual(badges._format_language_percent(1126, 10000), "11.3%")
        self.assertEqual(badges._format_language_percent(125, 10000), "1.3%")
        self.assertEqual(badges._format_language_percent(1, 2000), "0.1%")
        self.assertEqual(badges._format_language_percent(1, 2001), "<0.1%")
        self.assertEqual(badges._format_language_percent(1, 1_000_000), "<0.1%")
        self.assertEqual(badges._format_language_percent(5, 5), "100.0%")
        self.assertEqual(badges._format_language_percent(0, 5), "0%")
        self.assertEqual(badges._format_language_percent(5, 0), "unavailable")

    def test_checked_in_language_data_uses_github_rounded_percentages(self):
        data = json.loads(badges.DATA_PATH.read_text(encoding="utf-8"))
        svg = badges.expected_badges(data)["generated/languages.svg"]
        texts = svg_texts(svg)
        entries = badges._language_entries(data)
        self.assertIsNotNone(entries)
        self.assertGreater(len(entries), 0)
        total = sum(value for _name, value in entries)
        self.assertIn(
            "{} detected \u00b7 {:,} bytes".format(len(entries), total), texts
        )
        for name, value in entries:
            with self.subTest(language=name):
                self.assertIn(name, texts)
                self.assertIn("{:,} B".format(value), texts)
                self.assertIn(
                    badges._format_language_percent(value, total), texts
                )
        self.assertEqual(badges.validate_svg(svg, "languages"), [])

    def test_validation_badges_show_queued_running_failing_and_cancelled(self):
        data = sample_data()
        data["validation"]["status"] = "completed"
        data["validation"]["conclusion"] = "failure"
        data["validation"]["jobs"]["host_windows"] = {
            "name": badges.JOB_NAMES["host_windows"],
            "status": "in_progress",
            "conclusion": None,
        }
        data["validation"]["jobs"]["host_linux"] = {
            "name": badges.JOB_NAMES["host_linux"],
            "status": "queued",
            "conclusion": None,
        }
        data["validation"]["jobs"]["host_macos"] = {
            "name": badges.JOB_NAMES["host_macos"],
            "status": "completed",
            "conclusion": "cancelled",
        }
        svgs = badges.expected_badges(data)
        assert_rendered_status(
            self, svgs["generated/validation-overall.svg"], "failing", "#E05D44"
        )
        assert_rendered_status(
            self, svgs["generated/validation-workflow.svg"], "failing", "#E05D44"
        )
        self.assertEqual(
            svg_value(svgs["generated/validation-host-windows.svg"]), "running"
        )
        self.assertIn("#2F5BFF", svgs["generated/validation-host-windows.svg"])
        self.assertEqual(
            svg_value(svgs["generated/validation-host-linux.svg"]), "queued"
        )
        self.assertIn("#F2B84B", svgs["generated/validation-host-linux.svg"])
        self.assertEqual(
            svg_value(svgs["generated/validation-host-macos.svg"]), "cancelled"
        )
        self.assertIn("#6B7280", svgs["generated/validation-host-macos.svg"])
        self.assertEqual(
            svg_value(svgs["generated/validation-host-overall.svg"]), "running"
        )

    def test_write_badges_only_writes_changed_files(self):
        with tempfile.TemporaryDirectory() as directory:
            badges_dir = Path(directory) / "assets" / "badges"
            data = sample_data()
            first = badges.write_badges(badges_dir, data)
            self.assertEqual(len(first), 32)
            self.assertEqual(badges.write_badges(badges_dir, data), [])
            target = badges_dir / "generated" / "repo-stars.svg"
            target.write_bytes(b"stale\n")
            second = badges.write_badges(badges_dir, data)
            self.assertEqual(second, ["generated/repo-stars.svg"])
            self.assertNotIn(b"\r\n", target.read_bytes())

    def test_hostile_text_is_xml_escaped(self):
        svg = badges.build_badge_svg(
            "hostile-test",
            "Bad & <Name>",
            'LABEL <x> & "q"',
            '<script>alert("x")</script> & "y"',
            "blue",
            "star",
            "test",
            "<source & data>",
        )
        self.assertEqual(badges.validate_svg(svg, "hostile-test"), [])
        self.assertNotIn("<script>", svg)
        self.assertIn("&lt;script&gt;", svg)
        self.assertIn("&amp;", svg)
        root = ET.fromstring(svg)
        elements = list(root.iter())
        titles = [el for el in elements if local_name(el.tag) == "title"]
        self.assertEqual(len(titles), 1)
        self.assertEqual(
            "".join(titles[0].itertext()),
            'Bad & <Name>: <script>alert("x")</script> & "y"',
        )

    def test_every_icon_renders_safely(self):
        for icon in sorted(badges.ICONS):
            with self.subTest(icon=icon):
                svg = badges.build_badge_svg(
                    "icon-" + icon.replace("_", "-"),
                    "Icon test",
                    "ICON",
                    icon,
                    "blue",
                    icon,
                    "test",
                    "test source",
                )
                self.assertEqual(
                    badges.validate_svg(svg, "icon-" + icon.replace("_", "-")),
                    [],
                )


class SvgSafetyTests(unittest.TestCase):
    def setUp(self):
        self.valid = badges.build_badge_svg(
            "safety-test",
            "Safety test",
            "SAFETY",
            "passing",
            "green",
            "check",
            "validation",
            "test source",
        )

    def test_valid_svg_passes(self):
        self.assertEqual(badges.validate_svg(self.valid, "safety-test"), [])

    def test_rejects_script_element(self):
        broken = self.valid.replace("</svg>", "  <script>alert(1)</script>\n</svg>")
        issues = badges.validate_svg(broken)
        self.assertTrue(any("forbidden SVG element: script" in issue for issue in issues))

    def test_rejects_foreign_object(self):
        broken = self.valid.replace(
            "</svg>",
            '  <foreignObject width="10" height="10"></foreignObject>\n</svg>',
        )
        issues = badges.validate_svg(broken)
        self.assertTrue(any("forbidden SVG element: foreignObject" in issue for issue in issues))

    def test_rejects_external_image_and_href(self):
        broken = self.valid.replace(
            "</svg>",
            '  <image href="https://evil.example/x.png" width="1" height="1"/>\n</svg>',
        )
        issues = badges.validate_svg(broken)
        self.assertTrue(any("forbidden SVG element: image" in issue for issue in issues))
        self.assertTrue(any("external or active attribute" in issue for issue in issues))
        self.assertTrue(any("forbidden URL" in issue for issue in issues))

    def test_rejects_event_handler(self):
        broken = self.valid.replace('role="img"', 'role="img" onload="alert(1)"')
        issues = badges.validate_svg(broken)
        self.assertTrue(any("event handler attribute" in issue for issue in issues))

    def test_rejects_style_url_and_data_scheme(self):
        broken = self.valid.replace(
            "</svg>",
            '  <rect style="fill:url(data:image/png;base64,AAAA)"/>\n</svg>',
        )
        issues = badges.validate_svg(broken)
        self.assertTrue(any("forbidden URL or data scheme" in issue for issue in issues))
        self.assertTrue(any("unsafe style attribute" in issue for issue in issues))

    def test_rejects_missing_title_desc_and_aria(self):
        without_title = re.sub(r"\s*<title[^>]*>.*?</title>", "", self.valid)
        self.assertTrue(
            any("exactly one title" in issue for issue in badges.validate_svg(without_title))
        )
        without_desc = re.sub(r"\s*<desc[^>]*>.*?</desc>", "", self.valid)
        self.assertTrue(
            any("exactly one desc" in issue for issue in badges.validate_svg(without_desc))
        )
        without_aria = self.valid.replace(' aria-labelledby="safety-test-title safety-test-desc"', "")
        self.assertTrue(
            any("aria-labelledby" in issue for issue in badges.validate_svg(without_aria))
        )

    def test_rejects_invalid_xml_and_doctype(self):
        self.assertTrue(
            any("invalid XML" in issue for issue in badges.validate_svg("<svg>"))
        )
        doctype = "<!DOCTYPE svg [<!ENTITY xxe SYSTEM \"file:///etc/passwd\">]>\n" + self.valid
        issues = badges.validate_svg(doctype)
        self.assertTrue(any("DOCTYPE" in issue for issue in issues))

    def test_rejects_wrong_dimensions_and_slug_mismatch(self):
        broken = self.valid.replace('width="340"', 'width="999"', 1)
        self.assertTrue(any("width" in issue for issue in badges.validate_svg(broken)))
        self.assertTrue(
            any("title id" in issue for issue in badges.validate_svg(self.valid, "other-slug"))
        )


class CheckTests(unittest.TestCase):
    def test_repository_check_passes_and_cli_check_passes(self):
        self.assertEqual(badges.check_repository(ROOT), [])
        with mock.patch("builtins.print"):
            self.assertEqual(badges.main(["--check"]), 0)

    def test_check_passes_on_clean_temp_repository(self):
        with tempfile.TemporaryDirectory() as directory:
            badges_dir, data = make_temp_repo(directory)
            self.assertEqual(
                badges.check_badges(badges_dir, data, require_readme=True), []
            )
            self.assertEqual(badges.check_badges(badges_dir, None, require_readme=True), [])

    def test_check_fails_for_stale_missing_and_unexpected_files(self):
        with tempfile.TemporaryDirectory() as directory:
            badges_dir, data = make_temp_repo(directory)
            target = badges_dir / "generated" / "repo-stars.svg"
            target.write_text(target.read_text(encoding="utf-8") + "\n", encoding="utf-8")
            issues = badges.check_badges(badges_dir, data, require_readme=True)
            self.assertTrue(any("stale" in issue for issue in issues))
        with tempfile.TemporaryDirectory() as directory:
            badges_dir, data = make_temp_repo(directory)
            (badges_dir / "generated" / "repo-forks.svg").unlink()
            issues = badges.check_badges(badges_dir, data, require_readme=True)
            self.assertTrue(any("missing generated badge file" in issue for issue in issues))
        with tempfile.TemporaryDirectory() as directory:
            badges_dir, data = make_temp_repo(directory)
            extra = badges.build_badge_svg(
                "extra-test",
                "Extra",
                "EXTRA",
                "value",
                "blue",
                "star",
                "test",
                "test",
            )
            (badges_dir / "generated" / "extra-test.svg").write_text(extra, encoding="utf-8")
            issues = badges.check_badges(badges_dir, data, require_readme=True)
            self.assertTrue(any("unexpected or unused badge file" in issue for issue in issues))

    def test_check_fails_for_stale_language_panel(self):
        with tempfile.TemporaryDirectory() as directory:
            badges_dir, data = make_temp_repo(directory)
            target = badges_dir / "generated" / "languages.svg"
            target.write_text(
                target.read_text(encoding="utf-8").replace("85.1%", "0.0%"),
                encoding="utf-8",
            )
            issues = badges.check_badges(badges_dir, data, require_readme=True)
            self.assertTrue(any("languages.svg" in issue and "stale" in issue for issue in issues))

    def test_language_panel_rejects_script_injection(self):
        data = sample_data()
        svg = badges.expected_badges(data)["generated/languages.svg"]
        broken = svg.replace("</svg>", "  <script>alert(1)</script>\n</svg>")
        issues = badges.validate_svg(broken, "languages")
        self.assertTrue(any("forbidden SVG element: script" in issue for issue in issues))

    def test_check_fails_for_unsafe_svg_and_bad_readme(self):
        with tempfile.TemporaryDirectory() as directory:
            badges_dir, data = make_temp_repo(directory)
            target = badges_dir / "static" / "roadmap.svg"
            target.write_text(
                target.read_text(encoding="utf-8").replace(
                    "</svg>", "  <script>alert(1)</script>\n</svg>"
                ),
                encoding="utf-8",
            )
            issues = badges.check_badges(badges_dir, data, require_readme=True)
            self.assertTrue(any("forbidden SVG element: script" in issue for issue in issues))
            self.assertTrue(any("stale" in issue for issue in issues))
            readme = badges_dir / "README.md"
            readme.write_text(
                readme.read_text(encoding="utf-8").replace(
                    "assets/badges/static/roadmap.svg", ""
                ),
                encoding="utf-8",
            )
            issues = badges.check_badges(badges_dir, data, require_readme=True)
            self.assertTrue(
                any("does not list badge inventory path" in issue for issue in issues)
            )

    def test_check_rejects_third_party_badge_url(self):
        with tempfile.TemporaryDirectory() as directory:
            badges_dir, data = make_temp_repo(directory)
            readme = badges_dir / "README.md"
            readme.write_text(
                readme.read_text(encoding="utf-8") + "https://img.shields.io/badge/x-y-red\n",
                encoding="utf-8",
            )
            issues = badges.check_badges(badges_dir, data, require_readme=True)
            self.assertTrue(any("third-party badge service" in issue for issue in issues))

    def test_data_validation(self):
        self.assertEqual(badges.validate_data(sample_data()), [])
        data = sample_data()
        data["schema"] = 2
        self.assertTrue(any("schema" in issue for issue in badges.validate_data(data)))
        data = sample_data()
        data["repository"] = "not a repo"
        self.assertTrue(any("repository" in issue for issue in badges.validate_data(data)))
        data = sample_data()
        data["metrics"]["stars"] = -1
        self.assertTrue(any("metrics.stars" in issue for issue in badges.validate_data(data)))
        data = sample_data()
        del data["validation"]["jobs"]["host_linux"]
        self.assertTrue(
            any("host_linux is missing" in issue for issue in badges.validate_data(data))
        )
        data = sample_data()
        del data["languages"]
        self.assertTrue(any("languages is missing" in issue for issue in badges.validate_data(data)))
        data = sample_data()
        data["languages"]["Rust"] = -1
        self.assertTrue(any("languages.Rust" in issue for issue in badges.validate_data(data)))
        data = sample_data()
        data["languages"]["Rust"] = True
        self.assertTrue(any("languages.Rust" in issue for issue in badges.validate_data(data)))
        data = sample_data()
        data["languages"] = []
        self.assertTrue(any("languages must be" in issue for issue in badges.validate_data(data)))

    def test_manifest_inventory_is_unique_and_complete(self):
        self.assertEqual(badges._manifest_issues(), [])
        slugs = [badge.slug for badge in badges.STATIC_BADGES + badges.DYNAMIC_BADGES]
        self.assertEqual(len(slugs), 31)
        self.assertEqual(len(set(slugs)), 31)
        self.assertNotIn(badges.LANGUAGE_PANEL_SLUG, slugs)
        self.assertNotIn(
            badges.LANGUAGE_PANEL_FILENAME,
            [badge.filename for badge in badges.STATIC_BADGES + badges.DYNAMIC_BADGES],
        )

    def test_no_third_party_badge_urls_in_assets(self):
        badges_dir = ROOT / "assets" / "badges"
        for path in sorted(badges_dir.rglob("*")):
            if path.is_file() and path.suffix.lower() in (".svg", ".md", ".json"):
                text = path.read_text(encoding="utf-8", errors="replace").lower()
                self.assertNotIn("img.shields.io", text, str(path))


class WorkflowAndCliTests(unittest.TestCase):
    def test_workflow_has_required_triggers_permissions_and_loop_guards(self):
        workflow = (
            ROOT / ".github" / "workflows" / "badges.yml"
        ).read_text(encoding="utf-8")
        required = [
            "name: NOVA Custom Badges",
            "schedule:",
            "cron:",
            "workflow_run:",
            'workflows: ["NOVA OS Validation"]',
            "types: [requested, in_progress, completed]",
            "branches: [main]",
            "workflow_dispatch:",
            "permissions:",
            "contents: read",
            "contents: write",
            "actions: read",
            "issues: read",
            "concurrency:",
            "cancel-in-progress: true",
            "ref: main",
            "GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}",
            "Refresh badge and language snapshot and SVGs",
            "GitHub Languages API",
            "python3 core/badges.py --update",
            "python3 core/badges.py --check",
            "python3 -m unittest discover -s core -p 'test_badges.py'",
            "timeout-minutes: 10",
            "git diff --quiet -- assets/badges",
            "[ -z \"$(git status --porcelain -- assets/badges)\" ]",
            "outside=\"$(git diff --cached --name-only | grep -v '^assets/badges/' || true)\"",
            "Refusing to commit changes outside assets/badges:",
            "git fetch origin main",
            "main advanced during this badge refresh; refusing to overwrite newer data.",
            "chore(badges):",
            "[skip ci]",
            "github.event.workflow_run.event == 'push'",
            "github.event.workflow_run.head_branch == 'main'",
            "git push origin HEAD:main",
        ]
        for text in required:
            self.assertIn(text, workflow)
        self.assertNotIn("pull_request_target", workflow)
        self.assertNotIn("\n  push:", workflow)
        self.assertNotIn("shields.io", workflow.lower())
        self.assertNotIn("git pull --rebase origin main", workflow)
        self.assertNotIn("git push --force", workflow)

    def test_update_requires_token_without_network(self):
        with mock.patch.dict(os.environ, {}, clear=True), mock.patch("builtins.print"):
            self.assertEqual(badges.main(["--update"]), 1)

    def test_render_and_update_work_in_temporary_repository(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            badges_dir = root / "assets" / "badges"
            data = sample_data()
            self.assertTrue(badges.write_data(badges_dir / "data.json", data))
            self.assertEqual(badges.write_data(badges_dir / "data.json", data), False)
            self.assertEqual(len(badges.write_badges(badges_dir, data)), 32)
            self.assertEqual(badges.write_badges(badges_dir, data), [])
            client = FakeClient(baseline_responses())
            updated, errors, changed = badges.update_repository(
                root=root, client=client
            )
            self.assertEqual(errors, [])
            self.assertEqual(updated["metrics"]["stars"], 7)
            self.assertTrue(changed)
            self.assertEqual(len(badges.check_badges(badges_dir, updated)), 0)

    def test_render_cli_uses_existing_snapshot(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            badges_dir = root / "assets" / "badges"
            data = sample_data()
            badges.write_data(badges_dir / "data.json", data)
            with mock.patch.object(badges, "ROOT", root), mock.patch.object(
                badges, "BADGES_DIR", badges_dir
            ), mock.patch.object(badges, "DATA_PATH", badges_dir / "data.json"), mock.patch(
                "builtins.print"
            ):
                self.assertEqual(badges.main(["--render"]), 0)
            self.assertEqual(len(list((badges_dir / "generated").glob("*.svg"))), 17)
            self.assertEqual(len(list((badges_dir / "static").glob("*.svg"))), 15)


if __name__ == "__main__":
    unittest.main()
