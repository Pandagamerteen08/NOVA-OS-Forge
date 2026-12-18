#!/usr/bin/env python3
"""Generate, validate and refresh the custom NOVA SVG badges.

The repository does not use Shields.io, GitHub badge endpoints or any other
third-party badge service. Every badge is a NOVA-authored SVG rendered from the
manifest in this module and the machine-readable snapshot in
``assets/badges/data.json``.

Commands:

* ``python core/badges.py --check`` validates the snapshot, every generated
  SVG, SVG safety, the manifest inventory and the badge README references. It
  needs no network access and never writes files.
* ``python core/badges.py --render`` re-renders the SVGs from the existing
  ``data.json`` without network access. This is used after a static badge or
  manifest edit.
* ``python core/badges.py --update`` reads the GitHub repository, issues,
  commits, release and Actions APIs with ``GITHUB_TOKEN``, writes a new
  ``data.json`` and re-renders every SVG. Only changed files are written.

Only the Python standard library is used.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable, Dict, Iterable, List, Optional, Sequence, Tuple
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen
from xml.etree import ElementTree as ET
from xml.sax.saxutils import escape as xml_escape

ROOT = Path(__file__).resolve().parents[1]
BADGES_DIR = ROOT / "assets" / "badges"
DATA_PATH = BADGES_DIR / "data.json"

REPOSITORY = "Pandagamerteen08/NOVA-OS-Forge"
REPO_URL = "https://github.com/" + REPOSITORY
ACTIONS_URL = REPO_URL + "/actions/workflows/rust-check.yml"
WORKFLOW_FILE = "rust-check.yml"
WORKFLOW_NAME = "NOVA OS Validation"
API_BASE = "https://api.github.com"

# Design system. Every SVG uses the same dimensions, spacing, palette and
# typography so the collection reads as one NOVA visual language.
BADGE_WIDTH = 340
BADGE_HEIGHT = 56
LANGUAGE_PANEL_FILENAME = "generated/languages.svg"
LANGUAGE_PANEL_SLUG = "languages"
LANGUAGE_PANEL_WIDTH = 460
LANGUAGE_ROW_HEIGHT = 26
LANGUAGE_FOOTER_HEIGHT = 24
PALETTE = {
    "navy": "#101C3D",
    "panel": "#16264F",
    "border": "#2A3B6B",
    "text": "#FFFFFF",
    "muted": "#A9B8E8",
    "blue": "#2F5BFF",
    "gold": "#F2B84B",
    "coral": "#F05A47",
    "green": "#2EA043",
    "purple": "#6E4CFF",
    "teal": "#0F766E",
    "red": "#E05D44",
    "grey": "#6B7280",
}

# State words and accents are always paired with text: status never depends on
# colour alone. Only a completed run with conclusion "success" is green.
STATE_PRESENTATION = {
    "success": ("passing", "green"),
    "failure": ("failing", "red"),
    "timed_out": ("timed out", "red"),
    "startup_failure": ("startup failure", "red"),
    "action_required": ("action required", "red"),
    "cancelled": ("cancelled", "grey"),
    "skipped": ("skipped", "grey"),
    "neutral": ("neutral", "grey"),
    "stale": ("stale", "grey"),
    "queued": ("queued", "gold"),
    "pending": ("pending", "gold"),
    "running": ("running", "blue"),
    "missing": ("not run", "grey"),
    "unavailable": ("unavailable", "grey"),
}
FAILURE_STATES = frozenset(
    ("failure", "timed_out", "startup_failure", "action_required")
)
QUEUED_STATUSES = frozenset(("queued", "requested", "waiting", "pending"))

JOB_KEYS = (
    "host_windows",
    "host_linux",
    "host_macos",
    "qemu_windows",
    "qemu_linux",
    "freebsd_advisory",
)
JOB_NAMES = {
    "host_windows": "Host checks (windows-latest)",
    "host_linux": "Host checks (ubuntu-latest)",
    "host_macos": "Host checks (macos-latest)",
    "qemu_windows": "Consolidated QEMU boot validation (Windows)",
    "qemu_linux": "Consolidated QEMU boot validation (Linux)",
    "freebsd_advisory": "FreeBSD tooling check (advisory)",
}
HOST_JOB_KEYS = ("host_windows", "host_linux", "host_macos")
QEMU_JOB_KEYS = ("qemu_windows", "qemu_linux")

FORBIDDEN_TAGS = frozenset(
    (
        "script",
        "foreignObject",
        "image",
        "iframe",
        "object",
        "embed",
        "link",
        "style",
        "animate",
        "animateTransform",
        "set",
    )
)
FORBIDDEN_ATTRIBUTES = frozenset(("href", "src", "formaction", "action"))
FORBIDDEN_VALUE_PREFIXES = ("javascript:", "data:", "http://", "https://")
FORBIDDEN_URL = "img.shields.io"
SLUG_PATTERN = re.compile(r"^[a-z0-9][a-z0-9-]*$")
REPOSITORY_PATTERN = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")


class BadgeError(Exception):
    """A checked badge snapshot, render or update failure."""


@dataclass(frozen=True)
class StaticBadge:
    """One hand-authored fact rendered by the generator."""

    slug: str
    filename: str
    name: str
    label: str
    value: str
    accent: str
    icon: str
    category: str
    link: str
    source: str


@dataclass(frozen=True)
class DynamicBadge:
    """One GitHub-backed badge rendered by the generator."""

    slug: str
    filename: str
    name: str
    label: str
    category: str
    icon: str
    accent: str
    kind: str
    key: str
    link: str
    source: str


STATIC_BADGES: Tuple[StaticBadge, ...] = (
    StaticBadge(
        slug="status-experimental",
        filename="static/status-experimental.svg",
        name="Project status",
        label="PROJECT STATUS",
        value="pre-1.0 / experimental",
        accent="gold",
        icon="alert",
        category="status",
        link="PROJECT-STATUS.md",
        source="Project status document",
    ),
    StaticBadge(
        slug="platform-architecture",
        filename="static/platform-architecture.svg",
        name="Architecture",
        label="ARCHITECTURE",
        value="x86-64",
        accent="blue",
        icon="chip",
        category="platform",
        link="#current-target",
        source="Current target section of the root README",
    ),
    StaticBadge(
        slug="boot-uefi-limine",
        filename="static/boot-uefi-limine.svg",
        name="Boot method",
        label="BOOT",
        value="UEFI + Limine",
        accent="gold",
        icon="power",
        category="platform",
        link="#current-boot-method",
        source="Current boot method section of the root README",
    ),
    StaticBadge(
        slug="kernel-rust",
        filename="static/kernel-rust.svg",
        name="Kernel language",
        label="KERNEL",
        value="Rust no_std",
        accent="blue",
        icon="gear",
        category="platform",
        link="documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md",
        source="Language and toolchain plan",
    ),
    StaticBadge(
        slug="storage-read-only",
        filename="static/storage-read-only.svg",
        name="Storage",
        label="STORAGE",
        value="Read-only ATA + FAT",
        accent="gold",
        icon="disk",
        category="capability",
        link="documentation/storage/STORAGE-ARCHITECTURE.md",
        source="Storage architecture",
    ),
    StaticBadge(
        slug="filesystem-fat",
        filename="static/filesystem-fat.svg",
        name="Filesystem",
        label="FILESYSTEM",
        value="FAT12 / FAT16 / FAT32",
        accent="gold",
        icon="folder",
        category="capability",
        link="documentation/filesystems/FAT-DIRECTORIES.md",
        source="FAT directories documentation",
    ),
    StaticBadge(
        slug="terminal-native",
        filename="static/terminal-native.svg",
        name="Terminal",
        label="TERMINAL",
        value="10 native commands",
        accent="blue",
        icon="terminal",
        category="capability",
        link="documentation/terminal/TERMINAL-IMPLEMENTATION.md",
        source="Terminal implementation documentation",
    ),
    StaticBadge(
        slug="security-boundary",
        filename="static/security-boundary.svg",
        name="Security boundary",
        label="SECURITY",
        value="Validated syscall boundary",
        accent="coral",
        icon="shield",
        category="capability",
        link="documentation/syscalls/SYSCALL-ENTRY.md",
        source="Syscall entry documentation",
    ),
    StaticBadge(
        slug="docs-index",
        filename="static/docs-index.svg",
        name="Documentation",
        label="DOCS",
        value="Documentation index",
        accent="purple",
        icon="book",
        category="docs",
        link="documentation/README.md",
        source="Documentation index",
    ),
    StaticBadge(
        slug="docs-license",
        filename="static/docs-license.svg",
        name="Documentation licence",
        label="DOCS LICENSE",
        value="CC BY 4.0",
        accent="purple",
        icon="certificate",
        category="docs",
        link="LICENSES.md",
        source="Licence summary",
    ),
    StaticBadge(
        slug="roadmap",
        filename="static/roadmap.svg",
        name="Roadmap",
        label="ROADMAP",
        value="Milestone plan",
        accent="teal",
        icon="map",
        category="community",
        link="ROADMAP.md",
        source="Project roadmap",
    ),
    StaticBadge(
        slug="contributing",
        filename="static/contributing.svg",
        name="Contributing",
        label="CONTRIBUTE",
        value="Guide available",
        accent="green",
        icon="heart",
        category="community",
        link="CONTRIBUTING.md",
        source="Contributing guide",
    ),
    StaticBadge(
        slug="security-policy",
        filename="static/security-policy.svg",
        name="Security policy",
        label="SECURITY POLICY",
        value="Private reporting",
        accent="coral",
        icon="lock",
        category="community",
        link="SECURITY.md",
        source="Security policy",
    ),
    StaticBadge(
        slug="milestone-kernel",
        filename="static/milestone-kernel.svg",
        name="Kernel foundation milestone",
        label="MILESTONE",
        value="Kernel foundation",
        accent="gold",
        icon="flag",
        category="milestone",
        link="documentation/reports/KERNEL-COMPLETION-REPORT.md",
        source="Kernel completion report",
    ),
    StaticBadge(
        slug="milestone-terminal",
        filename="static/milestone-terminal.svg",
        name="Terminal hardening milestone",
        label="MILESTONE",
        value="Terminal hardening",
        accent="blue",
        icon="flag",
        category="milestone",
        link="documentation/terminal/TERMINAL-IMPLEMENTATION.md",
        source="Terminal implementation documentation",
    ),
)

DYNAMIC_BADGES: Tuple[DynamicBadge, ...] = (
    DynamicBadge(
        slug="repo-stars",
        filename="generated/repo-stars.svg",
        name="Repository stars",
        label="STARS",
        category="repository",
        icon="star",
        accent="blue",
        kind="metric",
        key="stars",
        link=REPO_URL,
        source="GitHub repository API",
    ),
    DynamicBadge(
        slug="repo-forks",
        filename="generated/repo-forks.svg",
        name="Repository forks",
        label="FORKS",
        category="repository",
        icon="fork",
        accent="teal",
        kind="metric",
        key="forks",
        link=REPO_URL + "/forks",
        source="GitHub repository API",
    ),
    DynamicBadge(
        slug="repo-open-issues",
        filename="generated/repo-open-issues.svg",
        name="Open issues",
        label="OPEN ISSUES",
        category="repository",
        icon="issue",
        accent="coral",
        kind="metric",
        key="open_issues",
        link=REPO_URL + "/issues",
        source="GitHub issues API (pull requests excluded)",
    ),
    DynamicBadge(
        slug="repo-license",
        filename="generated/repo-license.svg",
        name="Repository licence",
        label="LICENSE",
        category="repository",
        icon="license",
        accent="gold",
        kind="metric",
        key="license",
        link="LICENSE",
        source="GitHub repository API",
    ),
    DynamicBadge(
        slug="repo-last-commit",
        filename="generated/repo-last-commit.svg",
        name="Last commit",
        label="LAST COMMIT",
        category="repository",
        icon="commit",
        accent="blue",
        kind="metric",
        key="last_commit",
        link=REPO_URL + "/commits/main",
        source="GitHub commits API (badge refresh commits excluded)",
    ),
    DynamicBadge(
        slug="repo-release",
        filename="generated/repo-release.svg",
        name="Release status",
        label="RELEASE",
        category="repository",
        icon="tag",
        accent="gold",
        kind="metric",
        key="release",
        link=REPO_URL + "/releases",
        source="GitHub releases API",
    ),
    DynamicBadge(
        slug="validation-overall",
        filename="generated/validation-overall.svg",
        name="Complete validation status",
        label="COMPLETE VALIDATION",
        category="validation",
        icon="check",
        accent="blue",
        kind="validation",
        key="overall",
        link=ACTIONS_URL,
        source="GitHub Actions API (all tracked NOVA OS Validation jobs)",
    ),
    DynamicBadge(
        slug="validation-workflow",
        filename="generated/validation-workflow.svg",
        name="GitHub workflow result",
        label="WORKFLOW RESULT",
        category="validation",
        icon="check",
        accent="blue",
        kind="validation",
        key="workflow",
        link=ACTIONS_URL,
        source="GitHub Actions API (NOVA OS Validation workflow conclusion)",
    ),
    DynamicBadge(
        slug="validation-host-overall",
        filename="generated/validation-host-overall.svg",
        name="Host checks",
        label="HOST CHECKS",
        category="validation",
        icon="monitor",
        accent="blue",
        kind="validation",
        key="host_overall",
        link=ACTIONS_URL,
        source="GitHub Actions API (NOVA OS Validation host jobs)",
    ),
    DynamicBadge(
        slug="validation-host-windows",
        filename="generated/validation-host-windows.svg",
        name="Host checks: Windows",
        label="HOST \u00b7 WINDOWS",
        category="validation",
        icon="monitor_check",
        accent="blue",
        kind="validation",
        key="host_windows",
        link=ACTIONS_URL,
        source="GitHub Actions API (Host checks (windows-latest))",
    ),
    DynamicBadge(
        slug="validation-host-linux",
        filename="generated/validation-host-linux.svg",
        name="Host checks: Linux",
        label="HOST \u00b7 LINUX",
        category="validation",
        icon="monitor_check",
        accent="blue",
        kind="validation",
        key="host_linux",
        link=ACTIONS_URL,
        source="GitHub Actions API (Host checks (ubuntu-latest))",
    ),
    DynamicBadge(
        slug="validation-host-macos",
        filename="generated/validation-host-macos.svg",
        name="Host checks: macOS",
        label="HOST \u00b7 MACOS",
        category="validation",
        icon="monitor_check",
        accent="blue",
        kind="validation",
        key="host_macos",
        link=ACTIONS_URL,
        source="GitHub Actions API (Host checks (macos-latest))",
    ),
    DynamicBadge(
        slug="validation-qemu-overall",
        filename="generated/validation-qemu-overall.svg",
        name="QEMU/OVMF validation",
        label="QEMU/OVMF VALIDATION",
        category="validation",
        icon="monitor_check",
        accent="blue",
        kind="validation",
        key="qemu_overall",
        link="documentation/testing/TESTING-STRATEGY.md",
        source="GitHub Actions API (NOVA OS Validation QEMU jobs)",
    ),
    DynamicBadge(
        slug="validation-qemu-windows",
        filename="generated/validation-qemu-windows.svg",
        name="QEMU/OVMF validation: Windows",
        label="QEMU/OVMF \u00b7 WINDOWS",
        category="validation",
        icon="monitor_check",
        accent="blue",
        kind="validation",
        key="qemu_windows",
        link="documentation/testing/TESTING-STRATEGY.md",
        source="GitHub Actions API (Consolidated QEMU boot validation (Windows))",
    ),
    DynamicBadge(
        slug="validation-qemu-linux",
        filename="generated/validation-qemu-linux.svg",
        name="QEMU/OVMF validation: Linux",
        label="QEMU/OVMF \u00b7 LINUX",
        category="validation",
        icon="monitor_check",
        accent="blue",
        kind="validation",
        key="qemu_linux",
        link="documentation/testing/TESTING-STRATEGY.md",
        source="GitHub Actions API (Consolidated QEMU boot validation (Linux))",
    ),
    DynamicBadge(
        slug="validation-freebsd-advisory",
        filename="generated/validation-freebsd-advisory.svg",
        name="FreeBSD advisory check",
        label="FREEBSD \u00b7 ADVISORY",
        category="validation",
        icon="monitor",
        accent="blue",
        kind="validation",
        key="freebsd_advisory",
        link=ACTIONS_URL,
        source="GitHub Actions API (FreeBSD tooling check (advisory))",
    ),
)

# Original geometric 24x24 icons. `{accent}` is replaced with the badge accent
# colour for small filled details; no third-party logos or icon sets are used.
ICONS: Dict[str, str] = {
    "star": '<path d="M12 2.5l2.9 6 6.6.9-4.8 4.6 1.2 6.5L12 17.4 6.1 20.5l1.2-6.5L2.5 9.4l6.6-.9z"/>',
    "fork": '<circle cx="6" cy="5" r="2.2"/><circle cx="6" cy="19" r="2.2"/><circle cx="18" cy="12" r="2.2"/><path d="M6 7.2v9.6M8.2 5h3.3c3 0 4.3 2 4.3 4.5V12"/>',
    "issue": '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5v5.5"/><circle cx="12" cy="16.5" r="1" fill="{accent}" stroke="none"/>',
    "license": '<path d="M6 2.5h9l4 4V21.5H6z"/><path d="M15 2.5v4h4M9 12h7M9 15.5h7M9 19h4"/>',
    "commit": '<circle cx="12" cy="12" r="3"/><path d="M3 12h6M15 12h6"/>',
    "tag": '<path d="M3 11.5V4.5a1.5 1.5 0 0 1 1.5-1.5h7L21 12.5 12.5 21z"/><circle cx="7.5" cy="7.5" r="1.3"/>',
    "check": '<circle cx="12" cy="12" r="9"/><path d="M7.5 12.2l3 3 6-6.5"/>',
    "monitor": '<rect x="2.5" y="3.5" width="19" height="13" rx="2"/><path d="M8 21h8M12 16.5V21"/>',
    "monitor_check": '<rect x="2.5" y="3.5" width="19" height="13" rx="2"/><path d="M8 21h8M12 16.5V21M8 9.5l2.7 2.7 4.8-5.2"/>',
    "alert": '<path d="M12 3l9.5 17H2.5z"/><path d="M12 9v4.5"/><circle cx="12" cy="16.8" r="1" fill="{accent}" stroke="none"/>',
    "chip": '<rect x="6.5" y="6.5" width="11" height="11" rx="2"/><path d="M9 3v3.5M15 3v3.5M9 17.5V21M15 17.5V21M3 9h3.5M3 15h3.5M17.5 9H21M17.5 15H21"/>',
    "power": '<path d="M12 2.5v8"/><path d="M6.2 6.4a8.5 8.5 0 1 0 11.6 0"/>',
    "gear": '<circle cx="12" cy="12" r="3.2"/><path d="M12 2.5v4M12 17.5v4M2.5 12h4M17.5 12h4M5.3 5.3l2.8 2.8M15.9 15.9l2.8 2.8M18.7 5.3l-2.8 2.8M8.1 15.9l-2.8 2.8"/>',
    "disk": '<ellipse cx="12" cy="5.5" rx="8" ry="2.7"/><path d="M4 5.5v13c0 1.5 3.6 2.7 8 2.7s8-1.2 8-2.7v-13M4 12c0 1.5 3.6 2.7 8 2.7s8-1.2 8-2.7"/>',
    "folder": '<path d="M3 6.5a2 2 0 0 1 2-2h4l2 2.5h8a2 2 0 0 1 2 2V18a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
    "terminal": '<rect x="2.5" y="4" width="19" height="16" rx="2"/><path d="M6.5 9l3 3-3 3M12 15h5.5"/>',
    "shield": '<path d="M12 2.5l8 3v6c0 5-3.4 8.3-8 10-4.6-1.7-8-5-8-10v-6z"/><path d="M8.5 12l2.5 2.5 4.5-5"/>',
    "book": '<path d="M3.5 5.5c3-1.5 6-1.5 8.5 0 2.5-1.5 5.5-1.5 8.5 0v13c-3-1.5-6-1.5-8.5 0-2.5-1.5-5.5-1.5-8.5 0z"/><path d="M12 5.5v13"/>',
    "certificate": '<rect x="4" y="3" width="16" height="14" rx="2"/><path d="M8 7.5h8M8 11h5"/><circle cx="16" cy="16" r="3"/><path d="M14.5 18.5l-1 3 2.5-1.2 2.5 1.2-1-3"/>',
    "map": '<path d="M3 6l6-2 6 2 6-2v14l-6 2-6-2-6 2z"/><path d="M9 4v14M15 6v14"/>',
    "heart": '<path d="M12 20s-7-4.3-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.7-7 10-7 10z"/>',
    "lock": '<rect x="4.5" y="10.5" width="15" height="10.5" rx="2"/><path d="M8 10.5V7.5a4 4 0 0 1 8 0v3"/><circle cx="12" cy="15.5" r="1.3"/>',
    "flag": '<path d="M5 21V3.5M5 4.5h11l-2.2 4 2.2 4H5"/>',
}


class GitHubApiError(Exception):
    """A GitHub API request failed."""

    def __init__(self, path: str, message: str, status: Optional[int] = None):
        super().__init__(path + ": " + message)
        self.path = path
        self.status = status


def _local_name(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]


def _normalise_text(value: Any) -> str:
    text = "" if value is None else str(value)
    return " ".join(text.replace("\r", " ").replace("\n", " ").split())


def _text_xml(value: Any) -> str:
    return xml_escape(_normalise_text(value))


def _attr_xml(value: Any) -> str:
    return xml_escape(_normalise_text(value), {'"': "&quot;"})


def _accent_hex(accent: str) -> str:
    if accent not in PALETTE:
        raise BadgeError("unknown accent colour: " + str(accent))
    return PALETTE[accent]


def build_badge_svg(
    slug: str,
    name: str,
    label: str,
    value: str,
    accent: str,
    icon: str,
    category: str,
    source: str,
) -> str:
    """Render one deterministic NOVA badge SVG."""
    if not SLUG_PATTERN.match(slug):
        raise BadgeError("invalid badge slug: " + repr(slug))
    if icon not in ICONS:
        raise BadgeError("unknown badge icon: " + repr(icon))
    accent_hex = _accent_hex(accent)
    title_id = slug + "-title"
    desc_id = slug + "-desc"
    clean_name = _normalise_text(name)
    clean_label = _normalise_text(label)
    clean_value = _normalise_text(value) or "unavailable"
    clean_category = _normalise_text(category)
    clean_source = _normalise_text(source)
    title_text = clean_name + ": " + clean_value
    desc_text = (
        "Custom NOVA SVG badge. "
        + clean_name
        + ": "
        + clean_value
        + ". Category: "
        + clean_category
        + ". Data source: "
        + clean_source
        + "."
    )
    icon_markup = ICONS[icon].replace("{accent}", accent_hex)
    font_family = "Verdana, Geneva, DejaVu Sans, Arial, sans-serif"
    lines = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="'
        + str(BADGE_WIDTH)
        + '" height="'
        + str(BADGE_HEIGHT)
        + '" viewBox="0 0 '
        + str(BADGE_WIDTH)
        + " "
        + str(BADGE_HEIGHT)
        + '" role="img" aria-labelledby="'
        + title_id
        + " "
        + desc_id
        + '">',
        '  <title id="' + title_id + '">' + _text_xml(title_text) + "</title>",
        '  <desc id="' + desc_id + '">' + _text_xml(desc_text) + "</desc>",
        '  <rect x="0.5" y="0.5" width="339" height="55" rx="10" fill="#101C3D" stroke="#2A3B6B"/>',
        '  <rect x="8" y="8" width="40" height="40" rx="8" fill="'
        + accent_hex
        + '" fill-opacity="0.20" stroke="'
        + accent_hex
        + '" stroke-width="2"/>',
        '  <g transform="translate(16 16)" fill="none" stroke="'
        + accent_hex
        + '" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">'
        + icon_markup
        + "</g>",
        '  <text x="60" y="22" fill="#A9B8E8" font-family="'
        + font_family
        + '" font-size="10" font-weight="700" letter-spacing="1.2">'
        + _text_xml(clean_label)
        + "</text>",
        '  <text x="60" y="41" fill="#FFFFFF" font-family="'
        + font_family
        + '" font-size="16" font-weight="700">'
        + _text_xml(clean_value)
        + "</text>",
        "</svg>",
        "",
    ]
    return "\n".join(lines)


def classify_workflow_state(status: Any, conclusion: Any) -> str:
    """Map GitHub Actions status/conclusion to one presentation state.

    Only ``status == completed`` and ``conclusion == success`` is a success.
    Missing, queued, running, cancelled, failed and unknown runs never become
    green.
    """
    if status is None and conclusion is None:
        return "missing"
    if not isinstance(status, str) or not status.strip():
        return "unavailable"
    status_norm = status.strip().lower()
    if status_norm == "completed":
        if not isinstance(conclusion, str) or not conclusion.strip():
            return "unavailable"
        conclusion_norm = conclusion.strip().lower()
        if conclusion_norm == "success":
            return "success"
        if conclusion_norm in FAILURE_STATES:
            return conclusion_norm
        if conclusion_norm in ("cancelled", "skipped", "neutral", "stale"):
            return conclusion_norm
        return "unavailable"
    if status_norm in QUEUED_STATUSES:
        return "queued"
    if status_norm == "in_progress":
        return "running"
    if status_norm in ("unavailable", "missing"):
        return status_norm
    return "unavailable"


def combine_states(states: Iterable[str]) -> str:
    """Combine several job states for an aggregate validation badge.

    Only a completed success for every contributing state can be green. A
    failure state wins over every other state; in-progress and queued states
    are never green; missing, unavailable, cancelled, skipped, stale and
    neutral states are all non-success words. The result is independent of
    the input ordering for mixed failure states.
    """
    items = []
    for state in states:
        if isinstance(state, str) and state in STATE_PRESENTATION:
            items.append(state)
        elif state == "pending":
            items.append(state)
        else:
            items.append("unavailable")
    if not items:
        return "missing"
    for state in (
        "failure",
        "timed_out",
        "startup_failure",
        "action_required",
    ):
        if state in items:
            return state
    if "running" in items:
        return "running"
    if "queued" in items or "pending" in items:
        return "queued"
    if all(state == "success" for state in items):
        return "success"
    if "unavailable" in items:
        return "unavailable"
    if "missing" in items:
        return "missing"
    if "cancelled" in items:
        return "cancelled"
    if "skipped" in items:
        return "skipped"
    if "stale" in items:
        return "stale"
    if "neutral" in items:
        return "neutral"
    return "unavailable"


def _missing_job_state(workflow_state: str) -> str:
    """Derive a missing job's state from the workflow state, never success."""
    if workflow_state == "queued":
        return "queued"
    if workflow_state == "running":
        return "pending"
    if workflow_state == "unavailable":
        return "unavailable"
    if workflow_state == "missing":
        return "missing"
    return "missing"


def resolve_validation_states(data: Dict[str, Any]) -> Dict[str, str]:
    """Resolve every validation badge state from the snapshot.

    ``workflow`` is the actual GitHub workflow conclusion. ``overall`` is the
    complete validation aggregate of all tracked jobs plus workflow
    completeness, so a failed job cannot be hidden by continue-on-error.
    """
    validation = data.get("validation") if isinstance(data, dict) else {}
    if not isinstance(validation, dict):
        validation = {}
    workflow = classify_workflow_state(
        validation.get("status"), validation.get("conclusion")
    )
    states: Dict[str, str] = {"workflow": workflow}
    jobs = validation.get("jobs")
    if not isinstance(jobs, dict):
        jobs = {}
    for key in JOB_KEYS:
        job = jobs.get(key)
        if isinstance(job, dict):
            states[key] = classify_workflow_state(
                job.get("status"), job.get("conclusion")
            )
        else:
            states[key] = _missing_job_state(workflow)
    job_states = [states[key] for key in JOB_KEYS]
    states["overall"] = combine_states(job_states + [workflow])
    states["host_overall"] = combine_states(
        [states[key] for key in HOST_JOB_KEYS]
    )
    states["qemu_overall"] = combine_states(
        [states[key] for key in QEMU_JOB_KEYS]
    )
    return states


def _format_count(value: Any) -> str:
    if isinstance(value, bool) or not isinstance(value, int) or value < 0:
        return "unavailable"
    return str(value)


def _format_string(value: Any) -> str:
    if isinstance(value, str):
        clean = value.strip()
        if clean:
            return clean
    return "unavailable"


def _format_last_commit(value: Any) -> str:
    if not isinstance(value, dict):
        return "unavailable"
    short = value.get("short")
    sha = value.get("sha")
    if not isinstance(short, str) or not short.strip():
        if isinstance(sha, str) and sha.strip():
            short = sha.strip()[:7]
        else:
            return "unavailable"
    clean_short = short.strip()
    date = value.get("date")
    if isinstance(date, str) and date.strip():
        return clean_short + " \u00b7 " + date.strip()
    return clean_short


def _language_entries(data: Dict[str, Any]) -> Optional[List[Tuple[str, int]]]:
    """Return sorted language byte counts, or None when data is unavailable."""
    languages = data.get("languages") if isinstance(data, dict) else None
    if not isinstance(languages, dict):
        return None
    entries: List[Tuple[str, int]] = []
    for name, value in languages.items():
        if not isinstance(name, str) or not name.strip():
            continue
        if isinstance(value, bool) or not isinstance(value, int) or value < 0:
            continue
        entries.append((name.strip(), value))
    entries.sort(key=lambda item: (-item[1], item[0].lower()))
    return entries


def _format_language_percent(byte_count: int, total: int) -> str:
    """Format a language share with GitHub's one-decimal presentation.

    The ratio is kept in exact integers and rounded half-up to tenths of a
    percent, so the rendered value does not drift from GitHub's one-decimal
    language display. A detected language that would round to zero is shown
    as ``<0.1%`` instead of a misleading zero.
    """
    if total <= 0:
        return "unavailable"
    if byte_count <= 0:
        return "0%"
    # Tenths of a percent, rounded half-up using exact integer arithmetic.
    tenths = (byte_count * 2000 + total) // (2 * total)
    if tenths == 0:
        return "<0.1%"
    return "{}.{}%".format(tenths // 10, tenths % 10)


def build_languages_svg(data: Dict[str, Any]) -> str:
    """Render the complete GitHub Languages API list as one NOVA panel."""
    entries = _language_entries(data)
    unavailable = entries is None
    if entries is None:
        entries = []
    total = sum(value for _name, value in entries)
    accent_hex = _accent_hex("grey" if unavailable else "blue")
    if unavailable:
        value_text = "unavailable"
        height = 104
    elif not entries:
        value_text = "0 detected"
        height = 104
    else:
        value_text = "{} detected \u00b7 {:,} bytes".format(len(entries), total)
        height = BADGE_HEIGHT + len(entries) * LANGUAGE_ROW_HEIGHT + LANGUAGE_FOOTER_HEIGHT
    title_text = "NOVA OS languages: " + value_text
    if unavailable:
        desc_text = (
            "Custom NOVA SVG language panel. GitHub Languages API data is "
            "unavailable. Data source: GitHub Languages API."
        )
    elif not entries:
        desc_text = (
            "Custom NOVA SVG language panel. No language data was returned. "
            "Data source: GitHub Languages API."
        )
    else:
        details = "; ".join(
            "{} {:,} bytes ({})".format(
                name, byte_count, _format_language_percent(byte_count, total)
            )
            for name, byte_count in entries
        )
        desc_text = (
            "Custom NOVA SVG language panel. All detected languages: "
            + details
            + ". Data source: GitHub Languages API."
        )
    font_family = "Verdana, Geneva, DejaVu Sans, Arial, sans-serif"
    icon_markup = ICONS["book"].replace("{accent}", accent_hex)
    lines = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="'
        + str(LANGUAGE_PANEL_WIDTH)
        + '" height="'
        + str(height)
        + '" viewBox="0 0 '
        + str(LANGUAGE_PANEL_WIDTH)
        + " "
        + str(height)
        + '" role="img" aria-labelledby="'
        + LANGUAGE_PANEL_SLUG
        + "-title "
        + LANGUAGE_PANEL_SLUG
        + '-desc">',
        '  <title id="' + LANGUAGE_PANEL_SLUG + '-title">' + _text_xml(title_text) + "</title>",
        '  <desc id="' + LANGUAGE_PANEL_SLUG + '-desc">' + _text_xml(desc_text) + "</desc>",
        '  <rect x="0.5" y="0.5" width="'
        + str(LANGUAGE_PANEL_WIDTH - 1)
        + '" height="'
        + str(height - 1)
        + '" rx="10" fill="#101C3D" stroke="#2A3B6B"/>',
        '  <rect x="8" y="8" width="40" height="40" rx="8" fill="'
        + accent_hex
        + '" fill-opacity="0.20" stroke="'
        + accent_hex
        + '" stroke-width="2"/>',
        '  <g transform="translate(16 16)" fill="none" stroke="'
        + accent_hex
        + '" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">'
        + icon_markup
        + "</g>",
        '  <text x="60" y="22" fill="#A9B8E8" font-family="'
        + font_family
        + '" font-size="10" font-weight="700" letter-spacing="1.2">LANGUAGES</text>',
        '  <text x="60" y="41" fill="#FFFFFF" font-family="'
        + font_family
        + '" font-size="16" font-weight="700">'
        + _text_xml(value_text)
        + "</text>",
    ]
    if unavailable or not entries:
        message = (
            "GitHub Languages API data is unavailable."
            if unavailable
            else "No language data was returned."
        )
        lines.append(
            '  <text x="60" y="74" fill="#A9B8E8" font-family="'
            + font_family
            + '" font-size="11">'
            + _text_xml(message)
            + "</text>"
        )
    else:
        for index, (name, byte_count) in enumerate(entries):
            top = BADGE_HEIGHT + index * LANGUAGE_ROW_HEIGHT
            baseline = top + 18
            percent = _format_language_percent(byte_count, total)
            lines.extend(
                [
                    '  <line x1="16" y1="'
                    + str(top)
                    + '" x2="'
                    + str(LANGUAGE_PANEL_WIDTH - 16)
                    + '" y2="'
                    + str(top)
                    + '" stroke="#2A3B6B" stroke-width="1"/>',
                    '  <text x="60" y="'
                    + str(baseline)
                    + '" fill="#FFFFFF" font-family="'
                    + font_family
                    + '" font-size="12" font-weight="700">'
                    + _text_xml(name)
                    + "</text>",
                    '  <text x="300" y="'
                    + str(baseline)
                    + '" fill="#A9B8E8" font-family="'
                    + font_family
                    + '" font-size="11" text-anchor="end">'
                    + _text_xml("{:,} B".format(byte_count))
                    + "</text>",
                    '  <text x="'
                    + str(LANGUAGE_PANEL_WIDTH - 16)
                    + '" y="'
                    + str(baseline)
                    + '" fill="'
                    + accent_hex
                    + '" font-family="'
                    + font_family
                    + '" font-size="11" font-weight="700" text-anchor="end">'
                    + _text_xml(percent)
                    + "</text>",
                ]
            )
    footer_line = height - 22
    lines.extend(
        [
            '  <line x1="16" y1="'
            + str(footer_line)
            + '" x2="'
            + str(LANGUAGE_PANEL_WIDTH - 16)
            + '" y2="'
            + str(footer_line)
            + '" stroke="#2A3B6B" stroke-width="1"/>',
            '  <text x="60" y="'
            + str(height - 8)
            + '" fill="#A9B8E8" font-family="'
            + font_family
            + '" font-size="9">Source: GitHub Languages API \u00b7 all detected languages shown</text>',
            "</svg>",
            "",
        ]
    )
    return "\n".join(lines)


def _metric_values(data: Dict[str, Any]) -> Dict[str, str]:
    metrics = data.get("metrics") if isinstance(data, dict) else {}
    if not isinstance(metrics, dict):
        metrics = {}
    return {
        "stars": _format_count(metrics.get("stars")),
        "forks": _format_count(metrics.get("forks")),
        "open_issues": _format_count(metrics.get("open_issues")),
        "license": _format_string(metrics.get("license")),
        "last_commit": _format_last_commit(metrics.get("last_commit")),
        "release": _format_string(metrics.get("release")),
    }


def _validation_definition_value(
    badge: DynamicBadge, states: Dict[str, str]
) -> Tuple[str, str]:
    state = states.get(badge.key, "unavailable")
    value, accent = STATE_PRESENTATION.get(
        state, STATE_PRESENTATION["unavailable"]
    )
    return value, accent


def expected_badges(data: Dict[str, Any]) -> Dict[str, str]:
    """Return every expected badge as ``relative path -> SVG text``."""
    expected: Dict[str, str] = {}
    metrics = _metric_values(data)
    states = resolve_validation_states(data)
    for badge in STATIC_BADGES:
        expected[badge.filename] = build_badge_svg(
            badge.slug,
            badge.name,
            badge.label,
            badge.value,
            badge.accent,
            badge.icon,
            badge.category,
            badge.source,
        )
    for badge in DYNAMIC_BADGES:
        if badge.kind == "metric":
            value = metrics.get(badge.key, "unavailable")
            accent = "grey" if value == "unavailable" else badge.accent
        else:
            value, accent = _validation_definition_value(badge, states)
        expected[badge.filename] = build_badge_svg(
            badge.slug,
            badge.name,
            badge.label,
            value,
            accent,
            badge.icon,
            badge.category,
            badge.source,
        )
    expected[LANGUAGE_PANEL_FILENAME] = build_languages_svg(data)
    return expected


def validate_data(data: Any) -> List[str]:
    """Validate the machine-readable badge snapshot."""
    issues: List[str] = []
    if not isinstance(data, dict):
        return ["data.json must contain a JSON object"]
    if data.get("schema") != 1 or isinstance(data.get("schema"), bool):
        issues.append("schema must be the integer 1")
    repository = data.get("repository")
    if not isinstance(repository, str) or not REPOSITORY_PATTERN.match(repository):
        issues.append("repository must be an owner/name string")
    metrics = data.get("metrics")
    if not isinstance(metrics, dict):
        issues.append("metrics must be an object")
    else:
        for key in ("stars", "forks", "open_issues"):
            value = metrics.get(key)
            if value is not None and (
                isinstance(value, bool)
                or not isinstance(value, int)
                or value < 0
            ):
                issues.append("metrics." + key + " must be a non-negative integer or null")
        for key in ("license", "release"):
            value = metrics.get(key)
            if value is not None and (
                not isinstance(value, str) or not value.strip()
            ):
                issues.append("metrics." + key + " must be a non-empty string or null")
        commit = metrics.get("last_commit")
        if commit is not None:
            if not isinstance(commit, dict):
                issues.append("metrics.last_commit must be an object or null")
            else:
                for key in ("sha", "short", "date"):
                    value = commit.get(key)
                    if not isinstance(value, str):
                        issues.append(
                            "metrics.last_commit."
                            + key
                            + " must be a string"
                        )
                if not str(commit.get("sha", "")).strip():
                    issues.append("metrics.last_commit.sha must not be empty")
                if not str(commit.get("short", "")).strip():
                    issues.append("metrics.last_commit.short must not be empty")
    if "languages" not in data:
        issues.append("languages is missing")
    else:
        languages = data.get("languages")
        if languages is not None:
            if not isinstance(languages, dict):
                issues.append("languages must be an object or null")
            else:
                for name, value in languages.items():
                    if not isinstance(name, str) or not name.strip():
                        issues.append("languages keys must be non-empty strings")
                    if (
                        isinstance(value, bool)
                        or not isinstance(value, int)
                        or value < 0
                    ):
                        issues.append(
                            "languages."
                            + str(name)
                            + " must be a non-negative integer"
                        )
    validation = data.get("validation")
    if not isinstance(validation, dict):
        issues.append("validation must be an object")
    else:
        workflow = validation.get("workflow")
        if not isinstance(workflow, str) or not workflow.strip():
            issues.append("validation.workflow must be a non-empty string")
        run_id = validation.get("run_id")
        if run_id is not None and (
            isinstance(run_id, bool) or not isinstance(run_id, int)
        ):
            issues.append("validation.run_id must be an integer or null")
        status = validation.get("status")
        if not isinstance(status, str) or not status.strip():
            issues.append("validation.status must be a non-empty string")
        conclusion = validation.get("conclusion")
        if conclusion is not None and not isinstance(conclusion, str):
            issues.append("validation.conclusion must be a string or null")
        head_sha = validation.get("head_sha")
        if head_sha is not None and not isinstance(head_sha, str):
            issues.append("validation.head_sha must be a string or null")
        jobs = validation.get("jobs")
        if not isinstance(jobs, dict):
            issues.append("validation.jobs must be an object")
        else:
            for key in JOB_KEYS:
                if key not in jobs:
                    issues.append("validation.jobs." + key + " is missing")
                    continue
                job = jobs[key]
                if job is None:
                    continue
                if not isinstance(job, dict):
                    issues.append("validation.jobs." + key + " must be an object or null")
                    continue
                name = job.get("name")
                if not isinstance(name, str) or not name.strip():
                    issues.append("validation.jobs." + key + ".name must be a non-empty string")
                status_value = job.get("status")
                if not isinstance(status_value, str) or not status_value.strip():
                    issues.append("validation.jobs." + key + ".status must be a non-empty string")
                conclusion_value = job.get("conclusion")
                if conclusion_value is not None and not isinstance(conclusion_value, str):
                    issues.append("validation.jobs." + key + ".conclusion must be a string or null")
    return issues


def validate_svg(svg_text: str, expected_slug: Optional[str] = None) -> List[str]:
    """Check XML validity, required accessibility metadata and SVG safety."""
    issues: List[str] = []
    if not isinstance(svg_text, str) or not svg_text.strip():
        return ["SVG is empty"]
    upper = svg_text.upper()
    if "<!DOCTYPE" in upper or "<!ENTITY" in upper:
        issues.append("SVG must not contain a DOCTYPE or ENTITY declaration")
    try:
        root = ET.fromstring(svg_text)
    except ET.ParseError as error:
        return ["invalid XML: " + str(error)]
    if _local_name(root.tag) != "svg":
        issues.append("root element must be svg")
    if root.attrib.get("role") != "img":
        issues.append("root svg must have role=\"img\"")
    is_language_panel = expected_slug == LANGUAGE_PANEL_SLUG or (
        expected_slug is None
        and root.attrib.get("width") == str(LANGUAGE_PANEL_WIDTH)
    )
    if is_language_panel:
        if root.attrib.get("width") != str(LANGUAGE_PANEL_WIDTH):
            issues.append("language panel width must be " + str(LANGUAGE_PANEL_WIDTH))
        height_text = root.attrib.get("height", "")
        if not height_text.isdigit() or int(height_text) < BADGE_HEIGHT:
            issues.append("language panel height must be at least " + str(BADGE_HEIGHT))
        if root.attrib.get("viewBox") != "0 0 {} {}".format(
            LANGUAGE_PANEL_WIDTH, height_text
        ):
            issues.append("language panel viewBox must match its width and height")
    else:
        if root.attrib.get("width") != str(BADGE_WIDTH):
            issues.append("root svg width must be " + str(BADGE_WIDTH))
        if root.attrib.get("height") != str(BADGE_HEIGHT):
            issues.append("root svg height must be " + str(BADGE_HEIGHT))
        if root.attrib.get("viewBox") != "0 0 {} {}".format(BADGE_WIDTH, BADGE_HEIGHT):
            issues.append("root svg viewBox must be 0 0 340 56")
    ids: Dict[str, str] = {}
    title_elements: List[ET.Element] = []
    desc_elements: List[ET.Element] = []
    text_elements: List[ET.Element] = []
    for element in root.iter():
        tag = _local_name(element.tag)
        if tag in FORBIDDEN_TAGS:
            issues.append("forbidden SVG element: " + tag)
        if tag == "title":
            title_elements.append(element)
        elif tag == "desc":
            desc_elements.append(element)
        elif tag == "text":
            text_elements.append(element)
        if "id" in element.attrib:
            identifier = element.attrib.get("id", "")
            if identifier in ids:
                issues.append("duplicate SVG id: " + identifier)
            ids[identifier] = tag
        for attribute_name, attribute_value in element.attrib.items():
            local_name = _local_name(attribute_name)
            lower_name = local_name.lower()
            lower_value = attribute_value.lower()
            if lower_name.startswith("on"):
                issues.append("event handler attribute is not allowed: " + local_name)
            if local_name in FORBIDDEN_ATTRIBUTES or lower_name in FORBIDDEN_ATTRIBUTES:
                issues.append("external or active attribute is not allowed: " + local_name)
            for prefix in FORBIDDEN_VALUE_PREFIXES:
                if prefix in lower_value:
                    issues.append(
                        "forbidden URL or data scheme in attribute "
                        + local_name
                        + ": "
                        + attribute_value
                    )
                    break
            if lower_name == "style" and (
                "url(" in lower_value or "expression(" in lower_value
            ):
                issues.append("unsafe style attribute")
    if "aria-labelledby" not in root.attrib:
        issues.append("root svg must have aria-labelledby")
    if len(title_elements) != 1:
        issues.append("SVG must contain exactly one title element")
    if len(desc_elements) != 1:
        issues.append("SVG must contain exactly one desc element")
    if not text_elements:
        issues.append("SVG must contain text elements")
    title_id = ""
    desc_id = ""
    if len(title_elements) == 1:
        title_element = title_elements[0]
        title_id = title_element.attrib.get("id", "")
        if not title_id:
            issues.append("title element must have an id")
        if not "".join(title_element.itertext()).strip():
            issues.append("title element must not be empty")
    if len(desc_elements) == 1:
        desc_element = desc_elements[0]
        desc_id = desc_element.attrib.get("id", "")
        if not desc_id:
            issues.append("desc element must have an id")
        if not "".join(desc_element.itertext()).strip():
            issues.append("desc element must not be empty")
    aria = root.attrib.get("aria-labelledby", "").split()
    if title_id and title_id not in aria:
        issues.append("aria-labelledby must reference the title id")
    if desc_id and desc_id not in aria:
        issues.append("aria-labelledby must reference the desc id")
    if expected_slug is not None:
        if title_id != expected_slug + "-title":
            issues.append("title id does not match badge slug")
        if desc_id != expected_slug + "-desc":
            issues.append("desc id does not match badge slug")
    return issues


def _slug_for_filename(relative: str) -> str:
    return Path(relative).stem


def _manifest_issues() -> List[str]:
    issues: List[str] = []
    slugs: Dict[str, str] = {}
    filenames: Dict[str, str] = {}
    for badge in tuple(STATIC_BADGES) + tuple(DYNAMIC_BADGES):
        if not SLUG_PATTERN.match(badge.slug):
            issues.append("invalid badge slug: " + repr(badge.slug))
        if badge.slug in slugs:
            issues.append("duplicate badge slug: " + badge.slug)
        slugs[badge.slug] = badge.filename
        if badge.filename in filenames:
            issues.append("duplicate badge filename: " + badge.filename)
        filenames[badge.filename] = badge.slug
        if not badge.filename.startswith(("static/", "generated/")):
            issues.append("badge filename must be under static/ or generated/: " + badge.filename)
        if not badge.filename.endswith(".svg"):
            issues.append("badge filename must end with .svg: " + badge.filename)
        if badge.icon not in ICONS:
            issues.append("unknown icon for " + badge.slug + ": " + badge.icon)
        if badge.accent not in PALETTE:
            issues.append("unknown accent for " + badge.slug + ": " + badge.accent)
        if not badge.name.strip() or not badge.label.strip():
            issues.append("badge name and label must not be empty: " + badge.slug)
        if not badge.link.strip():
            issues.append("badge link target must not be empty: " + badge.slug)
        if not badge.source.strip():
            issues.append("badge source must not be empty: " + badge.slug)
        if FORBIDDEN_URL in badge.link.lower():
            issues.append("badge link must not use a third-party badge service: " + badge.slug)
    if LANGUAGE_PANEL_FILENAME in filenames:
        issues.append("language panel filename collides with a manifest badge")
    if LANGUAGE_PANEL_SLUG in slugs:
        issues.append("language panel slug collides with a manifest badge")
    if len(STATIC_BADGES) != 15:
        issues.append("static badge inventory must contain 15 badges")
    if len(DYNAMIC_BADGES) != 16:
        issues.append("dynamic badge inventory must contain 16 badges")
    return issues


def load_data(path: Optional[Path] = None) -> Dict[str, Any]:
    """Load data.json and raise BadgeError when it is unusable."""
    data_path = DATA_PATH if path is None else Path(path)
    if not data_path.is_file():
        raise BadgeError("badge data file is missing: " + str(data_path))
    try:
        text = data_path.read_text(encoding="utf-8")
        data = json.loads(text)
    except (OSError, ValueError) as error:
        raise BadgeError("cannot read valid badge JSON: " + str(error)) from error
    return data


def _write_if_changed(path: Path, content: str) -> bool:
    encoded = content.encode("utf-8")
    if path.is_file():
        try:
            if path.read_bytes() == encoded:
                return False
        except OSError:
            pass
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(encoded)
    return True


def write_data(path: Path, data: Dict[str, Any]) -> bool:
    """Write data.json in a deterministic format; return True when changed."""
    text = json.dumps(data, indent=2, sort_keys=True, ensure_ascii=False) + "\n"
    return _write_if_changed(path, text)


def write_badges(badges_dir: Path, data: Dict[str, Any]) -> List[str]:
    """Render every badge and write only changed files. Returns changed paths."""
    badges_dir = Path(badges_dir)
    expected = expected_badges(data)
    changed: List[str] = []
    for relative in sorted(expected):
        path = badges_dir / Path(*relative.split("/"))
        if _write_if_changed(path, expected[relative]):
            changed.append(relative)
    return changed


def check_badges(
    badges_dir: Path,
    data: Optional[Dict[str, Any]] = None,
    require_readme: bool = False,
) -> List[str]:
    """Validate the snapshot, rendered files, SVG safety and inventory."""
    badges_dir = Path(badges_dir)
    issues: List[str] = []
    issues.extend("manifest: " + issue for issue in _manifest_issues())
    if data is None:
        data_path = badges_dir / "data.json"
        if not data_path.is_file():
            return issues + ["data.json is missing"]
        try:
            data = json.loads(data_path.read_text(encoding="utf-8"))
        except (OSError, ValueError) as error:
            return issues + ["data.json is not valid JSON: " + str(error)]
    data_issues = validate_data(data)
    issues.extend("data.json: " + issue for issue in data_issues)
    if data_issues:
        return issues
    expected = expected_badges(data)
    for relative in sorted(expected):
        svg = expected[relative]
        slug = _slug_for_filename(relative)
        issues.extend(
            relative + ": " + issue for issue in validate_svg(svg, slug)
        )
        path = badges_dir / Path(*relative.split("/"))
        if not path.is_file():
            issues.append(relative + ": missing generated badge file")
            continue
        try:
            actual = path.read_text(encoding="utf-8")
        except OSError as error:
            issues.append(relative + ": cannot read file: " + str(error))
            continue
        if actual != svg:
            issues.append(relative + ": SVG is stale or differs from the manifest/data")
    allowed = set(expected)
    for subdirectory in ("static", "generated"):
        directory = badges_dir / subdirectory
        if not directory.is_dir():
            continue
        for path in sorted(directory.rglob("*.svg")):
            relative = path.relative_to(badges_dir).as_posix()
            if relative not in allowed:
                issues.append(relative + ": unexpected or unused badge file")
            else:
                try:
                    issues.extend(
                        relative + ": " + issue
                        for issue in validate_svg(
                            path.read_text(encoding="utf-8"),
                            _slug_for_filename(relative),
                        )
                    )
                except (OSError, UnicodeDecodeError) as error:
                    issues.append(relative + ": cannot read SVG: " + str(error))
    for path in sorted(badges_dir.rglob("*")):
        if not path.is_file() or path.suffix.lower() not in (".svg", ".md", ".json"):
            continue
        try:
            text = path.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        if FORBIDDEN_URL in text.lower():
            relative = path.relative_to(badges_dir).as_posix()
            issues.append(relative + ": contains a third-party badge service URL")
    if require_readme:
        readme = badges_dir / "README.md"
        if not readme.is_file():
            issues.append("README.md is missing")
        else:
            readme_text = readme.read_text(encoding="utf-8", errors="replace")
            for relative in sorted(expected):
                documented = "assets/badges/" + relative
                if documented not in readme_text:
                    issues.append(
                        "README.md does not list badge inventory path "
                        + documented
                    )
    return issues


def check_repository(root: Optional[Path] = None) -> List[str]:
    """Run the offline badge check against a repository root."""
    base = ROOT if root is None else Path(root)
    badges_dir = base / "assets" / "badges"
    try:
        data = load_data(badges_dir / "data.json")
    except BadgeError as error:
        return [str(error)]
    return check_badges(badges_dir, data, require_readme=True)


class GitHubClient:
    """Small standard-library GitHub REST client for badge refresh."""

    def __init__(
        self,
        token: str,
        api_base: str = API_BASE,
        opener: Callable[..., Any] = urlopen,
        sleep: Callable[[float], Any] = time.sleep,
    ):
        self.token = token
        self.api_base = api_base.rstrip("/")
        self.opener = opener
        self.sleep = sleep

    def get(self, path: str, allow_404: bool = False) -> Any:
        url = self.api_base + path
        headers = {
            "Accept": "application/vnd.github+json",
            "User-Agent": "NOVA-OS-Forge-custom-badge-updater",
            "X-GitHub-Api-Version": "2022-11-28",
        }
        if self.token:
            headers["Authorization"] = "Bearer " + self.token
        attempt = 0
        raw = b""
        while True:
            attempt += 1
            request = Request(url, headers=headers, method="GET")
            try:
                with self.opener(request, timeout=20) as response:
                    raw = response.read()
                break
            except HTTPError as error:
                if allow_404 and error.code == 404:
                    return None
                error_headers = getattr(error, "headers", None)
                remaining = (
                    error_headers.get("X-RateLimit-Remaining")
                    if error_headers is not None
                    else None
                )
                retry_after = (
                    error_headers.get("Retry-After")
                    if error_headers is not None
                    else None
                )
                if attempt < 2 and (
                    error.code == 429
                    or (error.code == 403 and str(remaining).strip() == "0")
                ):
                    try:
                        delay = float(retry_after) if retry_after is not None else 1.0
                    except (TypeError, ValueError):
                        delay = 1.0
                    if 0 <= delay <= 10:
                        self.sleep(delay)
                        continue
                raise GitHubApiError(
                    path,
                    "HTTP {} {}".format(
                        error.code, getattr(error, "reason", "request failed")
                    ),
                    status=error.code,
                )
            except (URLError, TimeoutError, OSError) as error:
                raise GitHubApiError(path, "request failed: " + str(error))
        try:
            return json.loads(raw.decode("utf-8"))
        except (UnicodeDecodeError, ValueError) as error:
            raise GitHubApiError(path, "invalid JSON response: " + str(error))


def _nonnegative_int(value: Any) -> Optional[int]:
    if isinstance(value, bool) or not isinstance(value, int) or value < 0:
        return None
    return value


def _fetch_open_issues(client: Any, repository: str) -> Optional[int]:
    count = 0
    for page in range(1, 11):
        batch = client.get(
            "/repos/"
            + repository
            + "/issues?state=open&per_page=100&page="
            + str(page)
        )
        if not isinstance(batch, list):
            raise GitHubApiError(
                "/repos/" + repository + "/issues", "response is not a list"
            )
        for item in batch:
            if isinstance(item, dict) and "pull_request" not in item:
                count += 1
        if len(batch) < 100:
            return count
    return count


def _fetch_last_commit(client: Any, repository: str) -> Optional[Dict[str, str]]:
    for page in range(1, 4):
        commits = client.get(
            "/repos/"
            + repository
            + "/commits?sha=main&per_page=100&page="
            + str(page)
        )
        if not isinstance(commits, list):
            raise GitHubApiError(
                "/repos/" + repository + "/commits", "response is not a list"
            )
        for item in commits:
            if not isinstance(item, dict):
                continue
            commit = item.get("commit")
            if not isinstance(commit, dict):
                continue
            message = commit.get("message")
            if isinstance(message, str) and message.startswith("chore(badges):"):
                continue
            sha = item.get("sha")
            if not isinstance(sha, str) or not sha.strip():
                continue
            committer = commit.get("committer")
            author = commit.get("author")
            date = ""
            if isinstance(committer, dict) and isinstance(committer.get("date"), str):
                date = committer["date"][:10]
            elif isinstance(author, dict) and isinstance(author.get("date"), str):
                date = author["date"][:10]
            return {
                "sha": sha.strip(),
                "short": sha.strip()[:7],
                "date": date,
            }
        if len(commits) < 100:
            break
    return None


def _unavailable_jobs() -> Dict[str, Optional[Dict[str, Any]]]:
    return {
        key: {"name": JOB_NAMES[key], "status": "unavailable", "conclusion": None}
        for key in JOB_KEYS
    }


def _fetch_validation(
    client: Any, repository: str
) -> Tuple[Dict[str, Any], List[str]]:
    validation: Dict[str, Any] = {
        "workflow": WORKFLOW_NAME,
        "run_id": None,
        "status": "unavailable",
        "conclusion": None,
        "head_sha": None,
        "jobs": _unavailable_jobs(),
    }
    runs = client.get(
        "/repos/"
        + repository
        + "/actions/workflows/"
        + WORKFLOW_FILE
        + "/runs?branch=main&per_page=1"
    )
    if not isinstance(runs, dict) or not isinstance(runs.get("workflow_runs"), list):
        raise GitHubApiError(
            "/repos/" + repository + "/actions/workflows/" + WORKFLOW_FILE,
            "workflow runs response is not usable",
        )
    run_list = runs.get("workflow_runs")
    if not run_list:
        validation["status"] = "missing"
        validation["jobs"] = {key: None for key in JOB_KEYS}
        return validation, []
    run = run_list[0]
    if not isinstance(run, dict):
        raise GitHubApiError("workflow run", "run record is not an object")
    run_id = run.get("id")
    validation["run_id"] = _nonnegative_int(run_id)
    status = run.get("status")
    validation["status"] = (
        status.strip() if isinstance(status, str) and status.strip() else "unavailable"
    )
    conclusion = run.get("conclusion")
    validation["conclusion"] = (
        conclusion.strip() if isinstance(conclusion, str) and conclusion.strip() else None
    )
    head_sha = run.get("head_sha")
    validation["head_sha"] = (
        head_sha.strip() if isinstance(head_sha, str) and head_sha.strip() else None
    )
    if validation["run_id"] is None:
        validation["status"] = "unavailable"
        return validation, []
    try:
        jobs_response = client.get(
            "/repos/"
            + repository
            + "/actions/runs/"
            + str(validation["run_id"])
            + "/jobs?per_page=100"
        )
    except GitHubApiError as error:
        validation["jobs"] = _unavailable_jobs()
        return validation, ["validation jobs: " + str(error)]
    if not isinstance(jobs_response, dict) or not isinstance(
        jobs_response.get("jobs"), list
    ):
        validation["jobs"] = _unavailable_jobs()
        return validation, ["validation jobs: response is not usable"]
    by_name: Dict[str, Dict[str, Any]] = {}
    for job in jobs_response.get("jobs"):
        if isinstance(job, dict) and isinstance(job.get("name"), str):
            by_name.setdefault(job["name"], job)
    jobs: Dict[str, Optional[Dict[str, Any]]] = {}
    for key in JOB_KEYS:
        name = JOB_NAMES[key]
        job = by_name.get(name)
        if job is None:
            jobs[key] = None
            continue
        job_status = job.get("status")
        job_conclusion = job.get("conclusion")
        jobs[key] = {
            "name": name,
            "status": (
                job_status.strip()
                if isinstance(job_status, str) and job_status.strip()
                else "unavailable"
            ),
            "conclusion": (
                job_conclusion.strip()
                if isinstance(job_conclusion, str) and job_conclusion.strip()
                else None
            ),
        }
    validation["jobs"] = jobs
    return validation, []


def _fetch_languages(client: Any, repository: str) -> Dict[str, int]:
    """Fetch the complete GitHub Languages API byte-count mapping."""
    path = "/repos/" + repository + "/languages"
    response = client.get(path)
    if not isinstance(response, dict):
        raise GitHubApiError(path, "response is not an object")
    languages: Dict[str, int] = {}
    for name, value in response.items():
        if not isinstance(name, str) or not name.strip():
            raise GitHubApiError(path, "language name is not a non-empty string")
        if isinstance(value, bool) or not isinstance(value, int) or value < 0:
            raise GitHubApiError(
                path, "language byte count for " + name + " is not a non-negative integer"
            )
        languages[name.strip()] = value
    return languages


def collect_snapshot(
    client: Any, repository: str = REPOSITORY
) -> Tuple[Dict[str, Any], List[str]]:
    """Fetch GitHub data into the badge snapshot. Never raises for API errors."""
    errors: List[str] = []
    metrics: Dict[str, Any] = {
        "stars": None,
        "forks": None,
        "open_issues": None,
        "license": None,
        "last_commit": None,
        "release": None,
    }
    try:
        repo_data = client.get("/repos/" + repository)
        if not isinstance(repo_data, dict):
            raise GitHubApiError("/repos/" + repository, "response is not an object")
        if "stargazers_count" in repo_data:
            metrics["stars"] = _nonnegative_int(repo_data.get("stargazers_count"))
        if "forks_count" in repo_data:
            metrics["forks"] = _nonnegative_int(repo_data.get("forks_count"))
        if "license" in repo_data:
            license_obj = repo_data.get("license")
            if isinstance(license_obj, dict):
                spdx = str(license_obj.get("spdx_id") or "").strip()
                metrics["license"] = (
                    spdx if spdx and spdx.upper() != "NOASSERTION" else "none"
                )
            else:
                metrics["license"] = "none"
    except GitHubApiError as error:
        errors.append("repository: " + str(error))
    try:
        metrics["open_issues"] = _fetch_open_issues(client, repository)
    except GitHubApiError as error:
        errors.append("open issues: " + str(error))
    try:
        metrics["last_commit"] = _fetch_last_commit(client, repository)
        if metrics["last_commit"] is None:
            errors.append("last commit: no non-badge commit was found")
    except GitHubApiError as error:
        errors.append("last commit: " + str(error))
    try:
        release = client.get(
            "/repos/" + repository + "/releases/latest", allow_404=True
        )
        if release is None:
            metrics["release"] = "unreleased"
        elif isinstance(release, dict):
            tag = release.get("tag_name")
            if not isinstance(tag, str) or not tag.strip():
                tag = release.get("name")
            if isinstance(tag, str) and tag.strip():
                clean_tag = tag.strip()
                if release.get("prerelease") and "(pre-release)" not in clean_tag:
                    metrics["release"] = clean_tag + " (pre-release)"
                else:
                    metrics["release"] = clean_tag
            else:
                metrics["release"] = "unreleased"
        else:
            raise GitHubApiError(
                "/repos/" + repository + "/releases/latest",
                "response is not an object",
            )
    except GitHubApiError as error:
        errors.append("release: " + str(error))
    languages: Optional[Dict[str, int]] = None
    try:
        languages = _fetch_languages(client, repository)
    except GitHubApiError as error:
        errors.append("languages: " + str(error))
    try:
        validation, validation_errors = _fetch_validation(client, repository)
        errors.extend(validation_errors)
    except GitHubApiError as error:
        errors.append("validation: " + str(error))
        validation = {
            "workflow": WORKFLOW_NAME,
            "run_id": None,
            "status": "unavailable",
            "conclusion": None,
            "head_sha": None,
            "jobs": _unavailable_jobs(),
        }
    snapshot = {
        "schema": 1,
        "repository": repository,
        "metrics": metrics,
        "languages": languages,
        "validation": validation,
    }
    return snapshot, errors


def update_repository(
    root: Optional[Path] = None,
    client: Optional[Any] = None,
    token: Optional[str] = None,
) -> Tuple[Dict[str, Any], List[str], List[str]]:
    """Fetch GitHub data, update data.json and render changed SVGs."""
    base = ROOT if root is None else Path(root)
    badges_dir = base / "assets" / "badges"
    data_path = badges_dir / "data.json"
    repository = REPOSITORY
    if data_path.is_file():
        try:
            existing = json.loads(data_path.read_text(encoding="utf-8"))
            if isinstance(existing, dict) and isinstance(
                existing.get("repository"), str
            ):
                if REPOSITORY_PATTERN.match(existing["repository"]):
                    repository = existing["repository"]
        except (OSError, ValueError):
            pass
    if client is None:
        token_value = token if token is not None else os.environ.get("GITHUB_TOKEN")
        if not token_value:
            raise BadgeError(
                "GITHUB_TOKEN is required for --update (the GitHub Actions "
                "workflow provides the built-in token)"
            )
        client = GitHubClient(token_value)
    data, errors = collect_snapshot(client, repository)
    changed: List[str] = []
    if write_data(data_path, data):
        changed.append("data.json")
    changed.extend(write_badges(badges_dir, data))
    return data, errors, changed


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(
        prog="python core/badges.py",
        description=(
            "Generate, check and refresh the custom NOVA SVG badge collection."
        ),
    )
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument(
        "--check",
        action="store_true",
        help="offline validation of data.json, SVGs, safety and inventory",
    )
    action.add_argument(
        "--render",
        action="store_true",
        help="render SVGs from the existing data.json without network access",
    )
    action.add_argument(
        "--update",
        action="store_true",
        help="fetch GitHub data with GITHUB_TOKEN, update data.json and SVGs",
    )
    args = parser.parse_args(argv)
    if args.check:
        issues = check_repository(ROOT)
        if issues:
            print("Custom badge check failed:", file=sys.stderr)
            for issue in issues:
                print(" - " + issue, file=sys.stderr)
            return 1
        total = len(STATIC_BADGES) + len(DYNAMIC_BADGES) + 1
        print(
            "Custom badge check passed: "
            + str(total)
            + " badges are current and safe."
        )
        return 0
    if args.render:
        try:
            data = load_data(DATA_PATH)
            data_issues = validate_data(data)
            if data_issues:
                raise BadgeError("; ".join(data_issues))
            changed = write_badges(BADGES_DIR, data)
        except (OSError, BadgeError) as error:
            print("Custom badge render failed: " + str(error), file=sys.stderr)
            return 1
        print("Rendered custom badges: " + str(len(changed)) + " file(s) changed.")
        return 0
    if args.update:
        try:
            _data, errors, changed = update_repository(ROOT)
        except (OSError, BadgeError) as error:
            print("Custom badge update failed: " + str(error), file=sys.stderr)
            return 1
        print("Updated custom badges: " + str(len(changed)) + " file(s) changed.")
        for error in errors:
            print("warning: " + error, file=sys.stderr)
        if errors:
            print(
                "API warnings were rendered as unavailable states, never as success.",
                file=sys.stderr,
            )
        return 0
    return 2


if __name__ == "__main__":
    sys.exit(main())
