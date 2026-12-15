"""Generate the tracked-file physical line-count report.

The report is separate from ``documentation/LANGUAGES.md``. The language page
answers "which languages and how many bytes"; this report answers "how many
physical lines are in each tracked text file".

The inventory is ``git ls-files``. A tracked file is excluded only when its
content is binary (NUL byte or a high control-byte ratio). ``.gitkeep``
placeholders are tracked empty text files and are included with zero lines.
The report includes itself by solving for its own line count.

Git attributes are not used as an exclusion filter. In particular, a file
marked ``linguist-detectable=false`` is still counted when its content is text.
That keeps vendored text visible in the third-party category.

Run ``python core/line_counts.py`` to write the report and
``python core/line_counts.py --check`` to fail when it is stale.
"""

from __future__ import annotations

import argparse
import os
import subprocess
from dataclasses import dataclass
from pathlib import Path

import languages
import project as p

REPORT_PATH = p.ROOT / "documentation" / "reports" / "PROJECT-LINE-COUNTS.md"
REPORT_RELATIVE = "documentation/reports/PROJECT-LINE-COUNTS.md"

PLACEHOLDER = ".gitkeep"

CATEGORY_KERNEL = "Kernel source"
CATEGORY_CRATES = "Shared Rust crates"
CATEGORY_HOST = "Host-side development and build tools"
CATEGORY_CONFIG = "Build configuration and repository configuration"
CATEGORY_THIRD_PARTY = "Third-party and vendored material"
CATEGORY_DOCS = "Documentation"
CATEGORY_OTHER = "Other tracked text files"

CATEGORIES = (
    CATEGORY_KERNEL,
    CATEGORY_CRATES,
    CATEGORY_HOST,
    CATEGORY_CONFIG,
    CATEGORY_THIRD_PARTY,
    CATEGORY_DOCS,
    CATEGORY_OTHER,
)

CATEGORY_ORDER = {name: index for index, name in enumerate(CATEGORIES)}

ROOT_DOCS = {
    "AGENTS.md",
    "CHANGELOG.md",
    "CITATION.cff",
    "CODE_OF_CONDUCT.md",
    "CONTRIBUTING.md",
    "LICENSE",
    "LICENSES.md",
    "NOTICE",
    "PROJECT-STATUS.md",
    "README.md",
    "ROADMAP.md",
    "SECURITY.md",
}

ROOT_CONFIG = {
    ".editorconfig",
    ".gitattributes",
    ".gitignore",
    ".markdownlint-cli2.jsonc",
    "Cargo.lock",
    "Cargo.toml",
    "Makefile",
    "rust-toolchain.toml",
    "rustfmt.toml",
}

METADATA_PREFIXES = (
    "**Source commit:**",
    "**Source commit date:**",
    "**Generation date:**",
    "**Working tree dirty:**",
)

DOCUMENT_SUFFIXES = {".md", ".txt", ".rst"}


@dataclass(frozen=True)
class Entry:
    """One tracked text file and its physical line count."""

    path: str
    category: str
    extension: str
    lines: int


@dataclass(frozen=True)
class BinaryEntry:
    """One tracked binary file, excluded from line totals."""

    path: str
    size: int


def _tracked_files():
    """Return the tracked inventory through the existing language helper."""
    return languages._tracked_files()


def _is_placeholder(path):
    return path == PLACEHOLDER or path.endswith("/" + PLACEHOLDER)


def _is_binary(data):
    """Return True when the content looks binary.

    A NUL byte is decisive. Otherwise, a high ratio of non-text control bytes
    catches firmware and image formats that do not contain NUL in the sample.
    UTF-8 text, including non-ASCII prose, is not rejected.
    """
    if b"\x00" in data:
        return True
    sample = data[:8192]
    if not sample:
        return False
    allowed = {8, 9, 10, 12, 13}
    controls = sum(1 for byte in sample if byte < 32 and byte not in allowed)
    return controls * 100 > len(sample) * 30


def _count_lines(data):
    """Count physical lines after normalizing CRLF and lone CR to LF."""
    text = data.replace(b"\r\n", b"\n").replace(b"\r", b"\n")
    if not text:
        return 0
    lines = text.count(b"\n")
    if not text.endswith(b"\n"):
        lines += 1
    return lines


def _extension(path):
    name = path.rsplit("/", 1)[-1]
    return os.path.splitext(name)[1].lower() or "no extension"


def _category(path):
    """Assign one tracked path to a report category."""
    suffix = _extension(path)
    if _is_placeholder(path):
        return CATEGORY_OTHER
    if suffix in DOCUMENT_SUFFIXES and path.startswith(("core/", "scripts/")):
        return CATEGORY_DOCS
    if path.startswith("kernel/"):
        return CATEGORY_KERNEL
    if path.startswith("crates/"):
        return CATEGORY_CRATES
    if path.startswith(("core/", "scripts/")):
        return CATEGORY_HOST
    if path.startswith(("tools/", "third-party/", "licenses/")):
        return CATEGORY_THIRD_PARTY
    if path.startswith("documentation/") or path.startswith("assets/"):
        return CATEGORY_DOCS
    if path in ROOT_DOCS:
        return CATEGORY_DOCS
    if path.startswith((".github/", ".cargo/", ".vscode/", "boot/")):
        return CATEGORY_CONFIG
    if path in ROOT_CONFIG:
        return CATEGORY_CONFIG
    return CATEGORY_OTHER


def _read_bytes(path):
    try:
        return (p.ROOT / path).read_bytes()
    except OSError as error:
        raise p.ToolError(
            "Cannot read tracked file '{}': {}".format(path, error)
        ) from error


def collect(report_lines=None):
    """Return text entries, binary entries and placeholder paths.

    The generated report is included in its own inventory. ``report_lines``
    supplies its line count for the fixed-point rendering loop. When it is
    ``None``, the existing report is counted if present.
    """
    entries = []
    binaries = []
    placeholders = []
    tracked = list(_tracked_files())

    if REPORT_RELATIVE not in tracked:
        tracked.append(REPORT_RELATIVE)

    for path in sorted(tracked):
        if path == REPORT_RELATIVE:
            if report_lines is None:
                data = _read_bytes(path) if REPORT_PATH.exists() else b""
                lines = _count_lines(data)
            else:
                lines = report_lines
            entries.append(
                Entry(
                    path=path,
                    category=CATEGORY_DOCS,
                    extension=".md",
                    lines=lines,
                )
            )
            continue

        if _is_placeholder(path):
            placeholders.append(path)

        data = _read_bytes(path)
        if _is_binary(data):
            binaries.append(BinaryEntry(path=path, size=len(data)))
            continue

        entries.append(
            Entry(
                path=path,
                category=_category(path),
                extension=_extension(path),
                lines=_count_lines(data),
            )
        )

    entries.sort(key=lambda item: (CATEGORY_ORDER[item.category], item.path))
    binaries.sort(key=lambda item: item.path)
    placeholders.sort()
    return entries, binaries, placeholders


def _git_metadata():
    commit, dirty = p.source_revision()
    date = None
    try:
        completed = subprocess.run(
            ["git", "show", "-s", "--format=%cs", "HEAD"],
            cwd=str(p.ROOT),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
        )
        if completed.returncode == 0:
            date = completed.stdout.decode("utf-8", errors="replace").strip()
    except OSError:
        date = None
    return commit or "unknown", date or "unknown", dirty


def _format_number(value):
    return format(value, ",")


def _table(headers, rows, alignments):
    """Render one aligned Markdown table with deterministic padding."""
    cells = [[str(cell) for cell in row] for row in rows]
    widths = [len(str(header)) for header in headers]
    for row in cells:
        for index, cell in enumerate(row):
            widths[index] = max(widths[index], len(cell))

    def pad(text, width, alignment):
        if alignment == "right":
            return text.rjust(width)
        if alignment == "center":
            return text.center(width)
        return text.ljust(width)

    def line(row):
        return "| " + " | ".join(
            pad(cell, widths[index], alignments[index])
            for index, cell in enumerate(row)
        ) + " |"

    separator = []
    for index, width in enumerate(widths):
        alignment = alignments[index]
        if alignment == "right":
            separator.append("-" * (width - 1) + ":")
        elif alignment == "center":
            separator.append(":" + "-" * (width - 2) + ":")
        else:
            separator.append("-" * width)

    lines = [line(headers), "| " + " | ".join(separator) + " |"]
    lines.extend(line(row) for row in cells)
    return lines


def _category_totals(entries):
    totals = {name: {"files": 0, "lines": 0} for name in CATEGORIES}
    for entry in entries:
        totals[entry.category]["files"] += 1
        totals[entry.category]["lines"] += entry.lines
    return totals


def _extension_totals(entries):
    totals = {}
    for entry in entries:
        item = totals.setdefault(entry.extension, {"files": 0, "lines": 0})
        item["files"] += 1
        item["lines"] += entry.lines
    return totals


def render_report(entries, binaries, placeholders, commit, date, dirty):
    """Render the complete report. The output is deterministic."""
    totals = _category_totals(entries)
    extensions = _extension_totals(entries)
    total_files = len(entries)
    total_lines = sum(entry.lines for entry in entries)
    source_lines = sum(
        totals[name]["lines"]
        for name in (CATEGORY_KERNEL, CATEGORY_CRATES, CATEGORY_HOST)
    )
    config_lines = totals[CATEGORY_CONFIG]["lines"]
    docs_lines = totals[CATEGORY_DOCS]["lines"]
    third_party_lines = totals[CATEGORY_THIRD_PARTY]["lines"]
    other_lines = totals[CATEGORY_OTHER]["lines"]
    dirty_text = "unknown" if dirty is None else ("yes" if dirty else "no")

    lines = [
        "# NOVA OS Project Line Counts",
        "",
        "This report is generated from the Git-tracked files. Do not edit it by",
        "hand. Run:",
        "",
        "```text",
        "python core/cli.py line-counts",
        "```",
        "",
        "Use `python core/cli.py line-counts --check` to fail when the committed",
        "report is stale.",
        "",
        "- **Source commit:** `" + commit + "`",
        "- **Source commit date:** " + date,
        "- **Generation date:** " + date + " (source commit date, UTC)",
        "- **Working tree dirty:** " + dirty_text,
        "",
        "The generation date is the source commit date so the report is",
        "deterministic. The report cannot contain the hash of the commit that",
        "adds it without changing that hash, so the commit and dirty fields are",
        "informational; `--check` verifies the measured content.",
        "",
        "## Totals",
        "",
    ]

    lines.extend(
        _table(
            ("Metric", "Value"),
            (
                ("Total tracked text files (included)", _format_number(total_files)),
                ("Total physical lines", _format_number(total_lines)),
                ("Total source-code lines", _format_number(source_lines)),
                (
                    "Total configuration and build-tooling lines",
                    _format_number(config_lines),
                ),
                ("Total documentation lines", _format_number(docs_lines)),
                (
                    "Total third-party text lines",
                    _format_number(third_party_lines),
                ),
                ("Total other tracked text lines", _format_number(other_lines)),
                ("Tracked binary files excluded", _format_number(len(binaries))),
                (
                    "Placeholder files included (0 lines)",
                    _format_number(len(placeholders)),
                ),
            ),
            ("left", "right"),
        )
    )

    lines.extend(["", "## Categories", ""])
    category_rows = []
    for name in CATEGORIES:
        category_rows.append(
            (
                name,
                _format_number(totals[name]["files"]),
                _format_number(totals[name]["lines"]),
            )
        )
    category_rows.append(
        (
            "**All included text files**",
            _format_number(total_files),
            _format_number(total_lines),
        )
    )
    lines.extend(
        _table(
            ("Category", "Files", "Lines"),
            category_rows,
            ("left", "right", "right"),
        )
    )

    lines.extend(["", "## Per-extension totals", ""])
    extension_rows = []
    for name in sorted(extensions):
        extension_rows.append(
            (
                "`" + name + "`",
                _format_number(extensions[name]["files"]),
                _format_number(extensions[name]["lines"]),
            )
        )
    lines.extend(
        _table(
            ("Extension", "Files", "Lines"),
            extension_rows,
            ("left", "right", "right"),
        )
    )

    lines.extend(["", "## Binary files excluded", ""])
    if binaries:
        binary_rows = [
            ("`" + item.path + "`", _format_number(item.size))
            for item in binaries
        ]
        lines.extend(
            _table(
                ("Path", "Bytes"),
                binary_rows,
                ("left", "right"),
            )
        )
    else:
        lines.append("None.")

    lines.extend(
        [
            "",
            "## Placeholder files",
            "",
            "There are "
            + _format_number(len(placeholders))
            + " tracked `.gitkeep` placeholder files. They are empty text files,",
            "counted as zero-line entries in the `Other tracked text files` category.",
            "",
            "## Counting methodology",
            "",
            "- The inventory is `git ls-files`; ignored and untracked files are",
            "  not counted.",
            "- CRLF and lone CR are normalized to LF before counting.",
            "- Physical lines include blank lines.",
            "- A final line without a trailing newline counts as one line.",
            "- Source-code lines are kernel source, shared crates and host-side",
            "  tools. Configuration, documentation, third-party and other text",
            "  are reported separately.",
            "- An empty text file counts as zero lines.",
            "- Binary files are detected by a NUL byte or a high ratio of",
            "  non-text control bytes. They are listed above and excluded from",
            "  line totals.",
            "- `.gitkeep` placeholders are tracked empty text files and are",
            "  included with zero lines in the other-text category.",
            "- This generated report includes itself. Its own line count is found",
            "  by a fixed-point rendering loop.",
            "",
            "## Git attributes and tracked files",
            "",
            "Git attributes are not used as an exclusion filter. A tracked file",
            "is excluded only by the binary, placeholder or self-report rules",
            "above. Files marked `linguist-detectable=false` are still counted",
            "when their content is text; for example, vendored Limine source",
            "remains visible in the third-party total. This report measures the",
            "repository, not GitHub's language bar.",
            "",
            "## Individual file inventory",
            "",
        ]
    )

    inventory_rows = [
        (
            entry.category,
            "`" + entry.path + "`",
            _format_number(entry.lines),
            "`" + entry.extension + "`",
        )
        for entry in entries
    ]
    lines.extend(
        _table(
            ("Category", "Path", "Lines", "Extension"),
            inventory_rows,
            ("left", "left", "right", "left"),
        )
    )

    lines.extend(
        [
            "",
            "[Back to top](#nova-os-project-line-counts)",
            "",
        ]
    )
    return "\n".join(lines)


def _read_report():
    try:
        with open(REPORT_PATH, "r", encoding="utf-8", newline="") as handle:
            return handle.read()
    except FileNotFoundError:
        return ""


def _write_report(text):
    REPORT_PATH.parent.mkdir(parents=True, exist_ok=True)
    with open(REPORT_PATH, "w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def _report_label():
    try:
        return p.relative_posix(REPORT_PATH)
    except ValueError:
        return str(REPORT_PATH)


def _comparable(text):
    """Return report text without the informational source metadata."""
    normalized = text.replace("\r\n", "\n")
    kept = []
    for line in normalized.split("\n"):
        candidate = line[2:] if line.startswith("- ") else line
        if not candidate.startswith(METADATA_PREFIXES):
            kept.append(line)
    return "\n".join(kept)


def render_current_report():
    """Render the report with a fixed point for its own line count."""
    commit, date, dirty = _git_metadata()
    entries, binaries, placeholders = collect(report_lines=0)
    text = render_report(
        entries, binaries, placeholders, commit, date, dirty
    )
    for _attempt in range(12):
        report_lines = _count_lines(text.encode("utf-8"))
        entries, binaries, placeholders = collect(report_lines=report_lines)
        next_text = render_report(
            entries, binaries, placeholders, commit, date, dirty
        )
        if next_text == text:
            break
        text = next_text
    return text


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova line-counts",
        description=(
            "Write documentation/reports/PROJECT-LINE-COUNTS.md from the "
            "tracked files. Use --check to fail when it is stale."
        ),
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="do not write; exit 1 when the report is out of date",
    )
    arguments = parser.parse_args(argv)

    text = render_current_report()

    if arguments.check:
        p.info("NOVA OS project line counts")
        p.info("Host: " + p.host_description())
        if _comparable(_read_report()) == _comparable(text):
            p.ok("The line-count report matches the tracked files.")
            return 0
        p.failed("documentation/reports/PROJECT-LINE-COUNTS.md is out of date.")
        p.info("Run: python core/cli.py line-counts")
        return 1

    _write_report(text)
    p.ok("Wrote " + _report_label() + ".")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
