
"""Summarise the tracked files in the project's own groups.

GitHub's language bar takes names from a fixed list, so a repository cannot add
a group such as "Configuration files". This command writes the project's own
summary instead. It counts every tracked file, with the group names the project
chooses, and it keeps two places in step:

- documentation/LANGUAGES.md, the full page.
- the block between the markers in README.md.

Every tracked file must match an explicit file-type and path rule. Unknown
file types and unclassified repository locations fail instead of silently
falling into an "Other" category.

Run it with --check to confirm that both files match the tree. CI runs that
form, so a stale page fails the build.
"""

from __future__ import annotations

import argparse
import fnmatch
import os
import subprocess
from urllib.parse import quote

import project as p

REPORT_PATH = p.ROOT / "documentation" / "LANGUAGES.md"
README_PATH = p.ROOT / "README.md"

START_MARKER = "<!-- languages:start -->"
END_MARKER = "<!-- languages:end -->"

PLACEHOLDER = ".gitkeep"

DOC_SUFFIXES = {".md", ".txt", ".rst"}
DOC_NAMES = {"LICENSE", "NOTICE", "COPYING", "AUTHORS", "CHANGELOG"}

BUILD_SUFFIXES = {
    ".toml",
    ".json",
    ".jsonc",
    ".yml",
    ".yaml",
    ".cfg",
    ".conf",
    ".ini",
    ".ld",
    ".lds",
    ".lock",
    ".cff",
}
BUILD_NAMES = {
    ".editorconfig",
    ".gitattributes",
    ".gitignore",
    "Cargo.lock",
    "rust-toolchain.toml",
    "rustfmt.toml",
    "CODEOWNERS",
}

MAKEFILE_NAMES = {"Makefile", "makefile", "GNUmakefile"}

SOURCE_SUFFIXES = {
    ".rs",
    ".s",
    ".asm",
    ".nasm",
    ".ps1",
    ".psm1",
    ".psd1",
    ".py",
    ".sh",
    ".bash",
    ".zsh",
    ".mk",
    ".mak",
    ".c",
    ".h",
    ".cc",
    ".cpp",
    ".cxx",
    ".hh",
    ".hpp",
    ".hxx",
    ".bdf",
}

# Payloads and images. They are counted, but they are left out of the second
# table, because a firmware image would hide every line of source code.
BINARY_SUFFIXES = {
    ".efi",
    ".bin",
    ".fd",
    ".exe",
    ".sys",
    ".iso",
    ".img",
    ".elf",
    ".svg",
    ".png",
}

# Every extension accepted by the repository accounting system must be
# explicitly listed in one of these sets.
KNOWN_SUFFIXES = (
    DOC_SUFFIXES
    | BUILD_SUFFIXES
    | SOURCE_SUFFIXES
    | BINARY_SUFFIXES
)

KNOWN_EXTENSIONLESS_NAMES = (
    DOC_NAMES
    | BUILD_NAMES
    | MAKEFILE_NAMES
    | {"nova"}
)

# Group order fixes the order of the tables.
GROUPS = [
    (
        "Kernel code",
        "Rust and assembly that becomes NOVA. Paths: `kernel/`, `crates/`.",
    ),
    (
        "User-space code",
        "Ring-3 applications and their support code. Paths: `userland/`.",
    ),
    (
        "Host tooling",
        "Build, test and verification code that runs on the development host. "
        "Paths: `scripts/`, `core/`.",
    ),
    (
        "Build and configuration",
        "Cargo files, workflow files, linker scripts and repository settings.",
    ),
    (
        "Third-party payloads",
        "Upstream files that NOVA did not write. Paths: `tools/`, "
        "`third-party/`, `licenses/`.",
    ),
    (
        "Documentation",
        "Markdown, plain text, licence text and original artwork.",
    ),
]


def _tracked_files():
    """Return every tracked path, as POSIX text, in stable order."""
    completed = subprocess.run(
        ["git", "ls-files", "-z"],
        cwd=str(p.ROOT),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if completed.returncode != 0:
        raise p.ToolError(
            "git ls-files failed. Run this command inside the repository."
        )
    text = completed.stdout.decode("utf-8", "replace")
    return sorted(item for item in text.split("\0") if item)


def classify(path):
    """Return the group name for one tracked path.

    Classification is intentionally fail-closed. A file must have a known
    extension or an explicitly recognized extensionless filename, and its
    repository location must match a known group.
    """
    name = path.rsplit("/", 1)[-1]
    suffix = os.path.splitext(name)[1].lower()

    # Documentation is identified by its explicit suffix or known filename.
    if suffix in DOC_SUFFIXES or name in DOC_NAMES:
        return "Documentation"

    # Build and configuration files are identified by explicit rules.
    if suffix in BUILD_SUFFIXES or name in BUILD_NAMES:
        return "Build and configuration"

    # Reject unknown file types before using directory-based classification.
    if suffix not in KNOWN_SUFFIXES and name not in KNOWN_EXTENSIONLESS_NAMES:
        raise p.ToolError(
            "Cannot classify tracked file '{}': unsupported file type. "
            "Add its suffix or filename to the explicit classification "
            "rules in core/languages.py.".format(path)
        )

    # Repository location determines the ownership group for recognized
    # source files, payloads, and other supported file types.
    if path.startswith(("kernel/", "crates/")):
        return "Kernel code"

    if path.startswith("userland/"):
        return "User-space code"

    if path.startswith(("scripts/", "core/")):
        return "Host tooling"

    if path.startswith(("tools/", "third-party/", "licenses/")):
        return "Third-party payloads"

    if path.startswith(("assets/", "media/")):
        # NOVA-authored artwork and genuine evidence screenshots are
        # documentation-adjacent. Their image suffixes are in
        # BINARY_SUFFIXES, so they are counted but not treated as source text.
        return "Documentation"

    # Everything that reaches this point is a source or payload file outside
    # the known groups. Repository-level configuration files never reach it,
    # because their exact names or suffixes are matched above.
    raise p.ToolError(
        "Cannot assign tracked file '{}' to a repository group. "
        "Add an explicit path classification rule in "
        "core/languages.py.".format(path)
    )


def _suffix_of(path):
    name = path.rsplit("/", 1)[-1]
    return os.path.splitext(name)[1].lower() or "no extension"


def _size_of(path, overrides):
    """Return the size of a file with CRLF line endings counted as LF.

    A Git checkout on Windows can hold CRLF where Linux holds LF, so the raw
    file size is not the same on every host. Counting normalised bytes keeps
    this page identical everywhere, which the CI check needs.
    """
    if path in overrides:
        return overrides[path]
    try:
        data = (p.ROOT / path).read_bytes()
    except OSError:
        return 0
    return len(data.replace(b"\r\n", b"\n"))


def gather(overrides=None):
    """Count files and bytes for every group.

    ``overrides`` supplies sizes for the two generated files, so the page can
    be measured with the size it will have after it is written.
    """
    overrides = overrides or {}
    totals = {}
    placeholders = 0

    for path in _tracked_files():
        if path.endswith("/" + PLACEHOLDER) or path == PLACEHOLDER:
            placeholders += 1
            continue

        size = _size_of(path, overrides)
        suffix = _suffix_of(path)

        entry = totals.setdefault(
            classify(path),
            {"files": 0, "bytes": 0, "text_bytes": 0, "suffixes": {}},
        )
        entry["files"] += 1
        entry["bytes"] += size
        if suffix not in BINARY_SUFFIXES:
            entry["text_bytes"] += size
        entry["suffixes"][suffix] = entry["suffixes"].get(suffix, 0) + 1

    return totals, placeholders


def _share(value, total):
    if total == 0:
        return "0.0%"
    return "{:.1f}%".format(value * 100.0 / total)


def _main_types(entry):
    ordered = sorted(entry["suffixes"].items(), key=lambda item: (-item[1], item[0]))
    return ", ".join("`" + suffix + "`" for suffix, _count in ordered[:3])


# The language rows and their order. A row is printed only when a tracked
# file of that language exists, so the table never invents an entry.
LANGUAGE_NAMES = [
    "Rust",
    "Assembly",
    "PowerShell",
    "Python",
    "Shell",
    "Makefile",
    "Linker Script",
    "C",
    "C++",
]

# Badge metadata for the languages that are actually counted in README.md.
# The label and link for a language that is not listed here are generated from
# the same language table, so a newly added language never needs a second
# inventory. The badge is only rendered when the language has tracked files.
LANGUAGE_BADGES = {
    "Rust": ("000000", "rust", "white", "https://www.rust-lang.org/"),
    "Assembly": ("6E4C13", None, None, "documentation/LANGUAGES.md"),
    "PowerShell": (
        "5391FE",
        "powershell",
        "white",
        "https://learn.microsoft.com/powershell/",
    ),
    "Python": ("3776AB", "python", "white", "https://www.python.org/"),
    "Shell": (
        "4EAA25",
        "gnubash",
        "white",
        "https://www.gnu.org/software/bash/",
    ),
    "Makefile": ("427819", None, None, "documentation/LANGUAGES.md"),
    "Linker Script": (
        "6E4C13",
        None,
        None,
        "documentation/development/LINKER-SCRIPT.md",
    ),
    "C": (
        "A8B9CC",
        "c",
        "white",
        "documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md",
    ),
    "C++": (
        "00599C",
        "cplusplus",
        "white",
        "documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md",
    ),
}


def _language_badge(name):
    """Return one large shields.io badge for a current language."""
    colour, logo, logo_colour, link = LANGUAGE_BADGES.get(
        name, ("101C3D", None, None, "documentation/LANGUAGES.md")
    )
    label = quote(name, safe="")
    url = "https://img.shields.io/badge/" + label + "-" + colour
    url += "?style=for-the-badge"

    if logo:
        url += "&logo=" + logo
    if logo_colour:
        url += "&logoColor=" + logo_colour

    return "[![" + name + "](" + url + ")](" + link + ")"


def _ordered_groups(totals):
    return [name for name, _text in GROUPS if name in totals]


def _language_of(path):
    """Return the language for one tracked path, or ``None``."""
    name = path.rsplit("/", 1)[-1]
    suffix = os.path.splitext(name)[1]
    lowered = suffix.lower()

    if lowered == ".rs":
        return "Rust"
    if lowered in (".s", ".asm", ".nasm"):
        return "Assembly"
    if lowered in (".ps1", ".psm1", ".psd1"):
        return "PowerShell"
    if lowered == ".py":
        return "Python"
    if lowered in (".sh", ".bash", ".zsh"):
        return "Shell"
    if name in ("Makefile", "makefile", "GNUmakefile") or lowered in (
        ".mk",
        ".mak",
    ):
        return "Makefile"
    if lowered in (".ld", ".lds"):
        return "Linker Script"
    if lowered in (".c", ".h"):
        return "C"
    if lowered in (".cc", ".cpp", ".cxx", ".hh", ".hpp", ".hxx"):
        return "C++"
    return None


def _excluded_patterns():
    """Return paths marked ``linguist-detectable=false``."""
    path = p.ROOT / ".gitattributes"
    try:
        text = path.read_text(encoding="utf-8")
    except OSError:
        return []

    patterns = []
    for line in text.splitlines():
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        parts = line.split()
        if "linguist-detectable=false" in parts[1:]:
            patterns.append(parts[0])
    return patterns


def _is_excluded(path, patterns):
    name = path.rsplit("/", 1)[-1]
    for pattern in patterns:
        if fnmatch.fnmatchcase(path, pattern):
            return True
        if "/" not in pattern and fnmatch.fnmatchcase(name, pattern):
            return True
    return False


def untracked_counted_files():
    """Return untracked paths that would change the summary once staged.

    ``git ls-files`` lists tracked files only. Any untracked file is invisible
    to the count, so a page generated before that file is staged looks current
    and then fails on every host after the commit. This check covers every
    file the summary counts, not only source files: the generated report and
    the boot marker manifest caused exactly that failure once.
    """
    try:
        completed = subprocess.run(
            ["git", "ls-files", "--others", "--exclude-standard", "-z"],
            cwd=str(p.ROOT),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
    except OSError:
        return []

    if completed.returncode != 0:
        return []

    text = completed.stdout.decode("utf-8", "replace")
    found = []

    for item in text.split("\0"):
        if not item or item.endswith("/"):
            continue
        if item == PLACEHOLDER or item.endswith("/" + PLACEHOLDER):
            continue
        found.append(item)

    return found


def gather_languages(overrides=None):
    """Count files and bytes for every fixed language row."""
    overrides = overrides or {}
    excluded = _excluded_patterns()
    totals = {name: {"files": 0, "bytes": 0} for name in LANGUAGE_NAMES}

    for path in _tracked_files():
        if path.endswith("/" + PLACEHOLDER) or path == PLACEHOLDER:
            continue

        language = _language_of(path)
        if language is None or _is_excluded(path, excluded):
            continue

        totals[language]["files"] += 1
        totals[language]["bytes"] += _size_of(path, overrides)

    return totals


def _source_total(languages):
    return sum(entry["bytes"] for entry in languages.values())


def _render_table(headers, rows, alignments):
    """Render one aligned Markdown table.

    The editor table formatter used by the project pads every column. Emitting
    the same layout keeps generated tables stable when the owner presses Enter
    in a table or uses a formatter command.
    """
    cells = [[str(cell) for cell in row] for row in rows]
    widths = [len(str(header)) for header in headers]

    for row in cells:
        for index, cell in enumerate(row):
            widths[index] = max(widths[index], len(cell))

    def _pad(text, width, alignment):
        if alignment == "right":
            return text.rjust(width)
        if alignment == "center":
            return text.center(width)
        return text.ljust(width)

    def _line(row):
        return "| " + " | ".join(
            _pad(cell, widths[index], alignments[index])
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

    lines = [_line(headers), "| " + " | ".join(separator) + " |"]
    lines.extend(_line(row) for row in cells)
    return lines


def render_languages(languages):
    total = _source_total(languages)
    total_files = sum(entry["files"] for entry in languages.values())
    rows = []

    for name in LANGUAGE_NAMES:
        entry = languages[name]

        # A language with no tracked file is not a language of this
        # repository. Listing it at zero would invent an entry.
        if entry["files"] == 0:
            continue

        rows.append(
            (
                name,
                format(entry["files"], ","),
                format(entry["bytes"], ","),
                _share(entry["bytes"], total),
            )
        )

    rows.append(
        (
            "**All source languages**",
            format(total_files, ","),
            format(total, ","),
            "100.0%",
        )
    )

    return _render_table(
        ("Language", "Files", "Bytes", "Share of source bytes"),
        rows,
        ("left", "right", "right", "right"),
    )


def _below_github_threshold(languages):
    """Return the languages GitHub's bar groups as "Other".

    GitHub shows a language only above 1% of counted bytes and groups the
    rest as "Other". Naming the affected languages here keeps the page
    accurate when the numbers move.
    """
    total = _source_total(languages)
    hidden = []

    for name in LANGUAGE_NAMES:
        entry = languages[name]

        if entry["files"] == 0 or total == 0:
            continue

        if entry["bytes"] * 100 < total:
            hidden.append(
                name
                + " ("
                + _share(entry["bytes"], total)
                + ")"
            )

    return hidden


def render_page(totals, languages, placeholders):
    total_files = sum(entry["files"] for entry in totals.values())
    total_bytes = sum(entry["bytes"] for entry in totals.values())
    total_text = sum(entry["text_bytes"] for entry in totals.values())

    lines = [
        "# Languages in this repository",
        "",
        "This page is generated. Do not edit it by hand. Run:",
        "",
        "```text",
        "python core/cli.py languages",
        "```",
        "",
        "GitHub's language bar takes names from a fixed list, so a repository",
        "cannot add a group such as \"Configuration files\". This page uses the",
        "project's own groups and names instead.",
        "",
        "## Languages",
        "",
        "Only a language with tracked source files is listed. Markdown, README",
        "and plain-text files are not counted, and neither are configuration,",
        "data or vendored files marked `linguist-detectable=false` in",
        "`.gitattributes`.",
        "",
    ]
    lines.extend(render_languages(languages))

    hidden = _below_github_threshold(languages)

    if hidden:
        lines.extend(
            [
                "",
                "GitHub groups every language below 1% of counted bytes under",
                "the name \"Other\". That covers "
                + ", ".join(hidden)
                + " here. GitHub",
                "counts and classifies each one correctly; this page is the",
                "accurate view.",
            ]
        )

    summary_rows = []

    for name in _ordered_groups(totals):
        entry = totals[name]
        summary_rows.append(
            (
                name,
                format(entry["files"], ","),
                format(entry["bytes"], ","),
                _share(entry["bytes"], total_bytes),
                _main_types(entry),
            )
        )

    summary_rows.append(
        (
            "**All counted files**",
            format(total_files, ","),
            format(total_bytes, ","),
            "100.0%",
            "",
        )
    )

    lines.extend(["", "## Summary", ""])
    lines.extend(
        _render_table(
            ("Group", "Files", "Bytes", "Share of tracked bytes", "Main types"),
            summary_rows,
            ("left", "right", "right", "right", "left"),
        )
    )

    lines.extend(
        [
            "",
            "## Without binary payloads",
            "",
            "Firmware and boot images are large. This table leaves out the",
            "binary types (`.efi`, `.bin`, `.fd`, `.exe`, `.sys`, `.iso`,",
            "`.img`, `.elf`, `.svg`, `.png`), so source and text are easier to compare.",
            "",
        ]
    )

    text_rows = []

    for name in _ordered_groups(totals):
        entry = totals[name]
        text_rows.append(
            (
                name,
                format(entry["files"], ","),
                format(entry["text_bytes"], ","),
                _share(entry["text_bytes"], total_text),
            )
        )

    text_rows.append(
        (
            "**All text and source**",
            format(sum(e["files"] for e in totals.values()), ","),
            format(total_text, ","),
            "100.0%",
        )
    )

    lines.extend(
        _render_table(
            ("Group", "Files", "Bytes", "Share of tracked bytes"),
            text_rows,
            ("left", "right", "right", "right"),
        )
    )

    lines.extend(["", "## What each group holds", ""])
    for name, description in GROUPS:
        if name in totals:
            lines.append("- **" + name + "**: " + description)

    lines.extend(
        [
            "",
            "## How the groups are decided",
            "",
            "Every tracked file must match an explicit classification rule.",
            "The rules are applied in this order:",
            "",
            "1. Documentation suffixes (`.md`, `.txt`, `.rst`) and known",
            "   documentation filenames are **Documentation**.",
            "2. Explicit build/configuration suffixes and filenames are",
            "   **Build and configuration**.",
            "3. Other files must use a recognized suffix or known extensionless",
            "   filename before directory-based classification is considered.",
            "4. `kernel/` and `crates/` are **Kernel code**.",
            "5. `userland/` is **User-space code**.",
            "6. `scripts/` and `core/` are **Host tooling**.",
            "7. `tools/`, `third-party/` and `licenses/` are",
            "   **Third-party payloads**.",
            "8. `assets/` and `media/` are **Documentation**: NOVA-authored",
            "   artwork such as `.svg` files, font sources such as `.bdf` files",
            "   and genuine evidence screenshots such as `.png` files are",
            "   counted, but their binary image suffixes are not source text.",
            "9. An unknown file type or unmatched repository location causes",
            "   generation to fail. There is no fallback `Other` group.",
            "",
            "New file types and new repository locations must therefore be",
            "added deliberately to the classification rules in",
            "`core/languages.py`.",
            "",
            "## Notes",
            "",
            "- `" + PLACEHOLDER + "` placeholders are not counted. There are "
            + format(placeholders, ",") + " of them.",
            "- Bytes are file sizes, not line counts.",
            "- This page measures the repository. It does not describe how far",
            "  each subsystem is implemented. See `PROJECT-STATUS.md` for that.",
            "",
            "[Back to top](#languages-in-this-repository)",
            "",
        ]
    )
    return "\n".join(lines)


def render_readme_block(languages):
    lines = [START_MARKER, ""]

    for name in LANGUAGE_NAMES:
        if languages[name]["files"] == 0:
            continue
        lines.append(_language_badge(name))

    lines.append("")
    lines.extend(render_languages(languages))
    lines.append("")
    lines.append(
        "Only languages with tracked source files are listed. Markdown, README"
    )
    lines.append(
        "and plain-text files are not counted, and neither are vendored files"
    )
    lines.append("marked `linguist-detectable=false` in `.gitattributes`.")
    lines.append("")
    lines.append(
        "Full page: [documentation/LANGUAGES.md](documentation/LANGUAGES.md)."
    )
    lines.append("")
    lines.append(END_MARKER)
    return "\n".join(lines)


def _replace_block(text, block):
    start = text.find(START_MARKER)
    end = text.find(END_MARKER)
    if start < 0 or end < 0 or end < start:
        raise p.ToolError(
            "README.md has no languages block. The markers "
            + START_MARKER
            + " and "
            + END_MARKER
            + " are required."
        )
    end += len(END_MARKER)
    return text[:start] + block + text[end:]


def _read(path):
    try:
        with open(path, "r", encoding="utf-8", newline="") as handle:
            return handle.read()
    except FileNotFoundError:
        return ""


def _write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def render_all():
    """Render both outputs until their own sizes stop changing.

    Both generated files are counted like every other file, and both change
    size when they are written. The loop repeats until the numbers settle.
    """
    current_readme = _read(README_PATH).replace("\r\n", "\n")
    overrides = {}
    page = ""
    readme = current_readme

    for _attempt in range(12):
        totals, placeholders = gather(overrides)
        languages = gather_languages(overrides)
        page = render_page(totals, languages, placeholders)
        readme = _replace_block(current_readme, render_readme_block(languages))
        # Count generated sizes with LF endings on every host. A Windows
        # checkout can hold CRLF in README.md, and using its raw size here
        # would make the committed page differ from a clean Linux checkout.
        wanted = {
            "documentation/LANGUAGES.md": len(
                page.replace("\r\n", "\n").encode("utf-8")
            ),
            "README.md": len(
                readme.replace("\r\n", "\n").encode("utf-8")
            ),
        }
        if wanted == overrides:
            break
        overrides = wanted

    return page, readme


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova languages",
        description=(
            "Write documentation/LANGUAGES.md and the README block from the "
            "tracked files. Use --check to fail when either file is stale."
        ),
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="do not write; exit 1 when a file is out of date",
    )
    arguments = parser.parse_args(argv)

    page, readme = render_all()

    page_ok = _read(REPORT_PATH).replace("\r\n", "\n") == page
    readme_ok = _read(README_PATH).replace("\r\n", "\n") == readme

    # An unstaged file is not in `git ls-files`, so the count would change
    # when the commit lands and break the CI check on every host. A page that
    # is current against this working tree is therefore not current against
    # the commit. Treat that as a failure, not a warning.
    pending = untracked_counted_files()

    if arguments.check:
        p.info("NOVA OS language summary")
        p.info("Host: " + p.host_description())

        if page_ok and readme_ok and not pending:
            p.ok("The language summary matches the tracked files.")
            return 0

        if not page_ok:
            p.failed("documentation/LANGUAGES.md is out of date.")
        if not readme_ok:
            p.failed("The README languages block is out of date.")

        if pending:
            p.failed(
                str(len(pending))
                + " untracked file(s) would change the summary once staged:"
            )
            for name in pending[:5]:
                p.failed(" - " + name)
            p.failed("Stage them, or add them to .gitignore, then regenerate.")

        p.info("Run: python core/cli.py languages")
        return 1

    if pending:
        p.warn(
            str(len(pending))
            + " untracked file(s) are not counted yet: "
            + ", ".join(pending[:5])
        )
        p.warn("Regenerate after they are staged, or the next commit is stale.")

    if page_ok:
        p.ok("documentation/LANGUAGES.md is already current.")
    else:
        _write(REPORT_PATH, page)
        p.ok("Wrote " + p.relative_posix(REPORT_PATH) + ".")

    if readme_ok:
        p.ok("The README languages block is already current.")
    else:
        _write(README_PATH, readme)
        p.ok("Updated the README languages block.")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
