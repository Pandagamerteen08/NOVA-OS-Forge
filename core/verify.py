"""Verify repository structure, naming, task references and ignore rules."""

from __future__ import annotations

import argparse
import json
import os
import re

import badges
import links
import media
import project as p

REQUIRED_FILES = [
    "README.md",
    "PROJECT-STATUS.md",
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "rustfmt.toml",
    ".gitignore",
    ".gitattributes",
    ".cargo/config.toml",
    "kernel/Cargo.toml",
    "kernel/linker.ld",
    "kernel/src/lib.rs",
    "kernel/src/main.rs",
    "crates/boot-protocol/Cargo.toml",
    "crates/boot-protocol/src/lib.rs",
    "crates/graphics/Cargo.toml",
    "crates/graphics/src/lib.rs",
    "crates/graphics/src/tests.rs",
    "boot/limine/limine.conf",
    ".vscode/extensions.json",
    ".vscode/tasks.json",
    "scripts/README.md",
    "scripts/unix/README.md",
    "scripts/unix/nova.sh",
    "scripts/unix/boot-test.sh",
    "scripts/unix/build.sh",
    "scripts/unix/check.sh",
    "scripts/unix/check-all.sh",
    "scripts/unix/clean.sh",
    "scripts/unix/env.sh",
    "scripts/unix/format.sh",
    "scripts/unix/promote.sh",
    "scripts/unix/run-host-checks.sh",
    "scripts/unix/test.sh",
    "scripts/unix/verify.sh",
    "scripts/unix/vm.sh",
    "scripts/windows/README.md",
    "scripts/windows/nova.ps1",
    "scripts/windows/Build-NOVA.ps1",
    "scripts/windows/Check-Environment.ps1",
    "scripts/windows/Check-Workspace.ps1",
    "scripts/windows/Clean.ps1",
    "scripts/windows/Format.ps1",
    "scripts/windows/Run-NOVA-VM.ps1",
    "scripts/windows/Test.ps1",
    "scripts/windows/Test-NOVA.ps1",
    "scripts/windows/Verify-Project.ps1",
    "core/README.md",
    "core/cli.py",
    "core/boot_markers.json",
    "CONTRIBUTING.md",
    "CODE_OF_CONDUCT.md",
    "SECURITY.md",
    "LICENSES.md",
    "licenses/CC-BY-4.0.txt",
    "tools/README.md",
    "tools/limine/BOOTX64.EFI",
    "tools/limine/limine-uefi-cd.bin",
    "tools/limine/limine-tool-windows-x86/limine.exe",
    "tools/ovmf/x64/code.fd",
    "tools/ovmf/x64/vars.fd",
    "documentation/storage/STORAGE-ARCHITECTURE.md",
    "documentation/storage/BLOCK-DEVICE.md",
    "documentation/storage/GPT.md",
    "documentation/storage/PARTITION-VIEW.md",
    "documentation/hardware/HARDWARE.md",
    "documentation/FUTURE-DIRECTIONS.md",
]

SKIPPED_DIRECTORIES = {".git", "target", ".freebuff", "build", "__pycache__"}
# GitHub reads issue templates only from ".github/ISSUE_TEMPLATE". The name is
# fixed by GitHub, so it is the single allowed exception to the lowercase rule.
ALLOWED_UPPERCASE_DIRECTORIES = {".github/ISSUE_TEMPLATE"}
PAYLOAD_IGNORE_RULE = re.compile(r"^!?\*\.(efi|fd|bin)$")
# GitHub Linguist's canonical language name is "Linker Script". Git attribute
# values cannot contain spaces, and Linguist's overrides documentation says to
# replace whitespace in a language name with hyphens in .gitattributes.
LINKER_ATTRIBUTE = "*.ld text eol=lf linguist-language=Linker-Script linguist-detectable=true"
SHELL_ATTRIBUTE = "*.sh text eol=lf linguist-language=Shell linguist-detectable=true"
SCRIPT_REFERENCE = re.compile(r"scripts[\\/]([A-Za-z0-9_\-]+\.ps1)")
WORKSPACE_PREFIX = "${workspaceFolder}"
SCRIPT_ROOT_ALLOWED = {".gitkeep", "README.md", "unix", "windows"}


def _check_required_files():
    missing = []
    for relative in REQUIRED_FILES:
        if not (p.ROOT / relative).is_file():
            missing.append(relative)
    return missing


def _unexpected_scripts_root_entries():
    root = p.ROOT / "scripts"
    return sorted(name for name in os.listdir(root) if name not in SCRIPT_ROOT_ALLOWED)


def _wrong_platform_launchers():
    problems = []

    for name in sorted(os.listdir(p.ROOT / "scripts" / "unix")):
        if name.lower().endswith((".ps1", ".psm1", ".psd1")):
            problems.append("scripts/unix/" + name)

    for name in sorted(os.listdir(p.ROOT / "scripts" / "windows")):
        if name.lower().endswith((".sh", ".bash", ".zsh")) or name == "nova":
            problems.append("scripts/windows/" + name)

    return problems


def _redundant_placeholders():
    """Return tracked .gitkeep files that sit beside real tracked content."""
    tracked = p.tracked_files()
    placeholders = sorted(
        path
        for path in tracked
        if path == ".gitkeep" or path.endswith("/.gitkeep")
    )
    redundant = []
    for placeholder in placeholders:
        directory = placeholder.rsplit("/", 1)[0] if "/" in placeholder else ""
        prefix = directory + "/" if directory else ""
        meaningful = [
            path
            for path in tracked
            if path.startswith(prefix)
            and os.path.basename(path) not in (".gitkeep", ".gitignore")
        ]
        if meaningful:
            redundant.append(placeholder)
    return redundant


def _uppercase_directories():
    offenders = []
    for current, directories, _files in os.walk(p.ROOT):
        directories[:] = [
            name for name in directories if name not in SKIPPED_DIRECTORIES
        ]
        for name in directories:
            if not any(character.isupper() for character in name):
                continue
            relative = os.path.relpath(os.path.join(current, name), p.ROOT)
            if relative.replace(os.sep, "/") in ALLOWED_UPPERCASE_DIRECTORIES:
                continue
            offenders.append(str(os.path.join(current, name)))
    return offenders


def _workspace_paths(value):
    found = []
    if isinstance(value, dict):
        for item in value.values():
            found.extend(_workspace_paths(item))
    elif isinstance(value, list):
        for item in value:
            found.extend(_workspace_paths(item))
    elif isinstance(value, str):
        if WORKSPACE_PREFIX in value:
            found.append(value)
    return found


def _broken_task_paths(tasks_text):
    try:
        tasks = json.loads(tasks_text)
    except ValueError:
        return [".vscode/tasks.json is not valid JSON"]

    broken = []
    for raw in _workspace_paths(tasks):
        relative = raw.split(WORKSPACE_PREFIX, 1)[1]
        relative = relative.replace("\\", "/").lstrip("/")
        if not relative:
            continue
        if not (p.ROOT / relative).exists():
            broken.append(relative)
    return broken


MARKER_MANIFEST = p.ROOT / "core" / "boot_markers.json"
MARKER_SECTIONS = (
    "normal",
    "terminal",
    "service",
    "exception",
    "page_fault",
    "driver",
    "dma",
    "block",
)
MARKER_HARNESSES = ("core/test_boot.py", "scripts/windows/Test-NOVA.ps1")


def _marker_manifest_problems():
    """Check the shared boot-marker manifest and its two readers.

    The Windows and Python harnesses once kept separate marker lists. They
    drifted, and three Windows jobs failed on markers the kernel had
    renamed even though the ISO built. The manifest is now the only place a
    marker is written, so a stale copy cannot come back.
    """
    try:
        data = json.loads(MARKER_MANIFEST.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return ["core/boot_markers.json is missing"]
    except ValueError:
        return ["core/boot_markers.json is not valid JSON"]

    problems = []

    for name in MARKER_SECTIONS:
        entries = data.get(name)

        if not isinstance(entries, list) or not entries:
            problems.append("boot_markers.json has no '" + name + "' list")
            continue

        seen = set()

        for entry in entries:
            text = entry.get("text") if isinstance(entry, dict) else None
            label = entry.get("description") if isinstance(entry, dict) else None

            if not isinstance(text, str) or not text:
                problems.append(
                    "boot_markers.json has a '" + name + "' entry without text"
                )
                continue

            if not isinstance(label, str) or not label:
                problems.append(
                    "boot_markers.json has an entry without a description: " + text
                )

            if text in seen:
                problems.append("boot_markers.json repeats a marker: " + text)

            seen.add(text)

    for harness in MARKER_HARNESSES:
        path = p.ROOT / harness

        if not path.is_file():
            problems.append(harness + " is missing")
            continue

        if "boot_markers.json" not in path.read_text(encoding="utf-8"):
            problems.append(
                harness + " does not read core/boot_markers.json"
            )

    return problems


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova verify",
        description=(
            "Check required files, directory naming, VS Code task paths, "
            "internal documentation links and the .gitignore rules for "
            "tracked boot payloads."
        ),
    )
    parser.parse_args(argv)

    problems = []

    p.info("NOVA OS project verification")
    p.info("Host: " + p.host_description())

    missing = _check_required_files()
    if missing:
        p.failed("Missing required project files:")
        for relative in missing:
            p.failed(" - " + relative)
        problems.append("missing files")
    else:
        p.ok("Required project files are present.")

    unexpected = _unexpected_scripts_root_entries()
    if unexpected:
        p.failed("The scripts root must contain only README.md, .gitkeep and "
                 "the platform folders:")
        for name in unexpected:
            p.failed(" - scripts/" + name)
        problems.append("scripts root layout")
    else:
        p.ok("The scripts root has no platform launchers.")

    wrong_platform = _wrong_platform_launchers()
    if wrong_platform:
        p.failed("Launchers are in the wrong platform folder:")
        for name in wrong_platform:
            p.failed(" - " + name)
        problems.append("platform launcher placement")
    else:
        p.ok("Platform launchers are in the correct folders.")

    offenders = _uppercase_directories()
    if offenders:
        p.failed("Directories below the repository root must be lowercase:")
        for name in offenders:
            p.failed(" - " + name)
        problems.append("directory naming")
    else:
        p.ok("Directory names follow the lowercase convention.")

    placeholders = _redundant_placeholders()
    if placeholders:
        p.failed("Tracked .gitkeep placeholders exist beside real content:")
        for placeholder in placeholders:
            p.failed(" - " + placeholder)
        problems.append("redundant placeholders")
    else:
        p.ok("No redundant .gitkeep placeholders are tracked.")

    tasks_path = p.ROOT / ".vscode" / "tasks.json"
    tasks_text = tasks_path.read_text(encoding="utf-8")

    broken = _broken_task_paths(tasks_text)
    legacy = sorted(set(SCRIPT_REFERENCE.findall(tasks_text)))
    for name in legacy:
        if not (p.ROOT / "scripts" / name).is_file():
            broken.append("scripts/" + name)

    if broken:
        p.failed("VS Code tasks reference paths that do not exist:")
        for name in sorted(set(broken)):
            p.failed(" - " + name)
        problems.append("task references")
    else:
        p.ok("VS Code task references are valid.")

    denied = []
    ignore_text = (p.ROOT / ".gitignore").read_text(encoding="utf-8")
    for line in ignore_text.splitlines():
        if PAYLOAD_IGNORE_RULE.match(line.strip()):
            denied.append(line.strip())

    attributes = (p.ROOT / ".gitattributes").read_text(encoding="utf-8")
    if LINKER_ATTRIBUTE not in attributes:
        p.failed("The linker-script language attribute is missing or unquoted.")
        p.failed(
            "Use: " + LINKER_ATTRIBUTE
            + " (Git attribute values cannot contain spaces; Linguist's"
            + " canonical name 'Linker Script' uses the hyphenated form"
            + " 'Linker-Script' in .gitattributes)."
        )
        problems.append("linker script visibility")
    else:
        p.ok("Linker script is explicitly classified and visible to Git.")

    if SHELL_ATTRIBUTE not in attributes:
        p.failed("The shell-script language attribute is missing or unquoted.")
        p.failed("Use: " + SHELL_ATTRIBUTE)
        problems.append("shell script visibility")
    else:
        p.ok("Shell scripts are explicitly classified and counted.")

    manifest_problems = _marker_manifest_problems()
    if manifest_problems:
        p.failed("The boot marker manifest is not usable:")
        for problem in manifest_problems:
            p.failed(" - " + problem)
        problems.append("boot marker manifest")
    else:
        p.ok("The boot marker manifest is valid and both harnesses read it.")

    badge_problems = badges.check_repository()
    if badge_problems:
        p.failed("The custom NOVA badge system has problems:")
        for problem in badge_problems:
            p.failed(" - " + problem)
        problems.append("custom badges")
    else:
        p.ok("Custom NOVA badges, SVG safety and inventory are current.")

    link_count, link_issues = links.check_repository()
    if link_issues:
        p.failed("Internal documentation links or anchors are broken:")
        for issue in link_issues:
            p.failed(" - " + links.format_issue(issue))
        problems.append("documentation links")
    else:
        p.ok(
            "Internal documentation links and anchors are valid ("
            + str(link_count)
            + " Markdown files)."
        )

    media_count, media_issues = media.check_repository()
    if media_issues:
        p.failed("Media assets, image references or indexes have problems:")
        for issue in media_issues:
            p.failed(" - " + issue)
        problems.append("media integrity")
    else:
        p.ok(
            "Media assets, image references and indexes are valid ("
            + str(media_count)
            + " assets)."
        )

    if denied:
        p.failed("The .gitignore file hides boot payloads that the build needs:")
        for line in denied:
            p.failed(" - " + line)
        p.failed("Limine and OVMF payloads are tracked project inputs.")
        problems.append("ignored payloads")
    else:
        p.ok("Boot payloads are not hidden by .gitignore.")

    if problems:
        return 1

    p.info("")
    p.info("PROJECT VERIFICATION PASSED")
    return 0
