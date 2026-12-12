"""Verify repository structure, naming, task references and ignore rules."""

from __future__ import annotations

import argparse
import json
import os
import re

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
    "scripts/Build-NOVA.ps1",
    "scripts/Check-Environment.ps1",
    "scripts/Check-Workspace.ps1",
    "scripts/Clean.ps1",
    "scripts/Format.ps1",
    "scripts/Report-Toolchains.ps1",
    "scripts/Run-NOVA-VM.ps1",
    "scripts/Test.ps1",
    "scripts/Test-NOVA.ps1",
    "scripts/Verify-Project.ps1",
    "scripts/nova",
    "scripts/nova.ps1",
    "scripts/core/cli.py",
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
    "documentation/hardware/HARDWARE.md",
    "documentation/FUTURE-DIRECTIONS.md",
]

SKIPPED_DIRECTORIES = {".git", "target", ".freebuff", "build", "__pycache__"}
# GitHub reads issue templates only from ".github/ISSUE_TEMPLATE". The name is
# fixed by GitHub, so it is the single allowed exception to the lowercase rule.
ALLOWED_UPPERCASE_DIRECTORIES = {".github/ISSUE_TEMPLATE"}
PAYLOAD_IGNORE_RULE = re.compile(r"^!?\*\.(efi|fd|bin)$")
LINKER_ATTRIBUTE = "*.ld text eol=lf linguist-language=Linker-Script linguist-detectable=true"
SCRIPT_REFERENCE = re.compile(r"scripts[\\/]([A-Za-z0-9_\-]+\.ps1)")
WORKSPACE_PREFIX = "${workspaceFolder}"


def _check_required_files():
    missing = []
    for relative in REQUIRED_FILES:
        if not (p.ROOT / relative).is_file():
            missing.append(relative)
    return missing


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


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova verify",
        description=(
            "Check required files, directory naming, VS Code task paths and "
            "the .gitignore rules for tracked boot payloads."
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

    offenders = _uppercase_directories()
    if offenders:
        p.failed("Directories below the repository root must be lowercase:")
        for name in offenders:
            p.failed(" - " + name)
        problems.append("directory naming")
    else:
        p.ok("Directory names follow the lowercase convention.")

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
            + " (Linguist uses hyphens instead of spaces in language names)."
        )
        problems.append("linker script visibility")
    else:
        p.ok("Linker script is explicitly classified and visible to Git.")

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
