"""Portable helpers shared by the NOVA OS development commands.

Standard library only. This module provides paths, host detection, tool
discovery, subprocess execution and logging. It does not build, test or
modify project files by itself.
"""

from __future__ import annotations

import hashlib
import platform
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

BUILD = ROOT / "build"

# Local build artifacts are split into three sibling collections. The
# production collection is reserved for owner-approved public releases and is
# intentionally empty until a release is approved. Ordinary builds produce the
# current testing candidate in build/testing/ only.
PRODUCTION = BUILD / "production"
TESTING = BUILD / "testing"
# Historical name kept for candidate-focused code and tests. It is an alias for
# the testing collection.
CANDIDATE = TESTING

ISO_ROOT = TESTING / "iso-root"
CANDIDATE_ISO = TESTING / "nova-os-uefi-candidate.iso"
PREVIOUS_ISO = TESTING / "nova-os-uefi-previous.iso"
TESTING_PREVIOUS_ISO = PREVIOUS_ISO
BUILDING_ISO = TESTING / "nova-os-uefi-building.iso"
CHECKSUM_FILE = TESTING / "nova-os-uefi-candidate.iso.sha256"
CANDIDATE_MANIFEST = TESTING / "nova-os-uefi-candidate.json"
PREVIOUS_CHECKSUM_FILE = TESTING / "nova-os-uefi-previous.iso.sha256"
PREVIOUS_MANIFEST = TESTING / "nova-os-uefi-previous.json"
PREVIOUS_VALIDATION_REPORT = TESTING / "nova-os-uefi-previous.validation.json"
VALIDATION_REPORT = TESTING / "nova-os-uefi-candidate.validation.json"

# One production ISO carries one default entry and the normal kernel only.
BOOT_ENTRIES = (
    {
        "key": "normal",
        "label": "NOVA OS",
        "kernel": "nova-kernel",
        "features": (),
    },
)

BOOT_ENTRY_BY_KEY = {entry["key"]: entry for entry in BOOT_ENTRIES}
BOOT_ENTRY_INDEX = {
    entry["key"]: index + 1 for index, entry in enumerate(BOOT_ENTRIES)
}

# Development-only diagnostic kernels. They are never packaged in the
# production ISO; the automated QEMU harness builds temporary single-entry
# test images outside the repository from these definitions.
DIAGNOSTIC_ENTRIES = (
    {
        "key": "storage_probe",
        "label": "NOVA OS - Storage Probe Test",
        "kernel": "nova-kernel-storage-probe",
        "features": ("storage-probe-test",),
    },
    {
        "key": "storage_write",
        "label": "NOVA OS - Storage Write Test",
        "kernel": "nova-kernel-storage-write",
        "features": ("storage-write-test",),
    },
    {
        "key": "exception",
        "label": "NOVA OS - CPU Exception Test",
        "kernel": "nova-kernel-exception",
        "features": ("exception-test",),
    },
    {
        "key": "page_fault",
        "label": "NOVA OS - Page-Fault Test",
        "kernel": "nova-kernel-page-fault",
        "features": ("page-fault-test",),
    },
    {
        "key": "block",
        "label": "NOVA OS - Block Device Test",
        "kernel": "nova-kernel-block",
        "features": ("block-test",),
    },
)

DIAGNOSTIC_ENTRY_BY_KEY = {
    entry["key"]: entry for entry in DIAGNOSTIC_ENTRIES
}

# Explicit runtime-asset allowlist. Keys are ISO paths and values are the only
# repository sources that may be copied for them. Repository branding, badges,
# documentation and font README files are deliberately absent.
ISO_RUNTIME_ASSETS = {
    "assets/audio/startup/startup-chime.wav": "assets/audio/startup/startup-chime.wav",
    "assets/fonts/spleen/spleen-8x16.bdf": "assets/fonts/spleen/spleen-8x16.bdf",
    "assets/fonts/spleen/LICENSE": "assets/fonts/spleen/LICENSE",
    "assets/fonts/spleen/AUTHORS": "assets/fonts/spleen/AUTHORS",
}
RUNTIME_ASSETS = ISO_RUNTIME_ASSETS

LEGACY_ISO = BUILD / "nova-os-uefi.iso"
# The exact directory name "known good ISO" is intentional. Both retained
# known-good ISOs and the legacy known-good contents were moved here.
KNOWN_GOOD_DIR = BUILD / "known good ISO"
KNOWN_GOOD_ISO = KNOWN_GOOD_DIR / "nova-os-uefi-working.iso"
KNOWN_GOOD_PREVIOUS_ISO = KNOWN_GOOD_DIR / "nova-os-uefi-previous.iso"
KNOWN_GOOD_CHECKSUM_FILE = (
    KNOWN_GOOD_DIR / "nova-os-uefi-working.iso.sha256"
)
KNOWN_GOOD_PREVIOUS_CHECKSUM_FILE = (
    KNOWN_GOOD_DIR / "nova-os-uefi-previous.iso.sha256"
)
KNOWN_GOOD_MANIFEST = KNOWN_GOOD_DIR / "nova-os-uefi-working.json"
KNOWN_GOOD_PREVIOUS_MANIFEST = KNOWN_GOOD_DIR / "nova-os-uefi-previous.json"
KNOWN_GOOD_BUILDING_ISO = (
    TESTING / "nova-os-uefi-known-good-building.iso"
)
KNOWN_GOOD_BUILDING_CHECKSUM = (
    TESTING / "nova-os-uefi-known-good-building.iso.sha256"
)
KNOWN_GOOD_BUILDING_MANIFEST = (
    TESTING / "nova-os-uefi-known-good-building.json"
)

# Legacy generated output locations. The tooling no longer writes routine
# reports or serial logs here; ``nova clean`` removes the old logs and keeps
# the validation record in build/testing/.
LEGACY_REPORTS = BUILD / "reports"
LEGACY_HISTORY = LEGACY_REPORTS / "history"
LEGACY_LATEST_BUILD_REPORT = LEGACY_REPORTS / "latest-build.txt"
LEGACY_QEMU_REPORTS = LEGACY_REPORTS / "qemu"
LEGACY_VALIDATION_REPORT = LEGACY_QEMU_REPORTS / "consolidated-validation.json"
LEGACY_PROMOTION_REPORT = LEGACY_REPORTS / "known-good-promotion.txt"

OVMF_DIR = ROOT / "tools" / "ovmf" / "x64"
OVMF_CODE = OVMF_DIR / "code.fd"
OVMF_VARS = OVMF_DIR / "vars.fd"
LIMINE_BOOT = ROOT / "tools" / "limine" / "BOOTX64.EFI"
LIMINE_CD = ROOT / "tools" / "limine" / "limine-uefi-cd.bin"
LIMINE_CONF = ROOT / "boot" / "limine" / "limine.conf"

KERNEL_TARGET = "x86_64-unknown-none"
KERNEL_BINARY = ROOT / "target" / KERNEL_TARGET / "debug" / "nova-kernel"

SYSTEM = platform.system()
IS_WINDOWS = SYSTEM == "Windows"
IS_MACOS = SYSTEM == "Darwin"
IS_LINUX = SYSTEM == "Linux"
IS_FREEBSD = SYSTEM.startswith("FreeBSD")


class ToolError(Exception):
    """A checked operation failed. The message is shown to the developer."""


_LOG = []


def emit(message=""):
    print(message)
    _LOG.append(str(message))


def clear_log():
    del _LOG[:]


def log_text():
    return "\n".join(_LOG) + "\n"


def section(title):
    emit("")
    emit("== " + title + " ==")


def info(message):
    emit(message)


def ok(message):
    emit("[PASS] " + message)


def warn(message):
    emit("[WARN] " + message)


def failed(message):
    text = "[FAIL] " + message
    print(text, file=sys.stderr)
    _LOG.append(text)


def host_description():
    """Return a short description of the host operating system."""
    machine = platform.machine()

    if IS_FREEBSD:
        return "FreeBSD " + platform.release() + " (" + machine + ")"

    if IS_LINUX:
        try:
            release = platform.freedesktop_os_release()
        except (AttributeError, OSError):
            release = {}
        name = release.get("PRETTY_NAME", "Linux " + platform.release())
        return name + " (" + machine + ")"

    if IS_MACOS:
        return "macOS " + platform.mac_ver()[0] + " (" + machine + ")"

    if IS_WINDOWS:
        return "Windows " + platform.release() + " (" + machine + ")"

    return SYSTEM + " " + platform.release() + " (" + machine + ")"


def run(args, cwd=ROOT, check=True, capture=False):
    """Run a command without a shell and keep its exit status."""
    arguments = [str(item) for item in args]
    emit("> " + " ".join(arguments))

    try:
        if capture:
            completed = subprocess.run(
                arguments,
                cwd=str(cwd),
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                errors="replace",
            )
            if completed.stdout:
                emit(completed.stdout.rstrip("\n"))
        else:
            completed = subprocess.run(arguments, cwd=str(cwd))
    except OSError as error:
        # A tool that was found can still fail to start, for example when a
        # shared library is missing. Report it as a checked failure, not as a
        # Python traceback.
        raise ToolError(
            "Could not run '"
            + arguments[0]
            + "': "
            + str(error)
            + ". The file exists but did not start."
        ) from error

    if check and completed.returncode != 0:
        raise ToolError(
            "Command failed with exit code "
            + str(completed.returncode)
            + ": "
            + " ".join(arguments)
        )

    return completed


def find_tool(name, fallbacks=()):
    """Find an executable on PATH, then in the given fallback paths."""
    found = shutil.which(name)
    if found:
        return Path(found)

    for fallback in fallbacks:
        path = Path(fallback).expanduser()
        if path.is_file():
            return path

    return None


def xorriso_fallbacks():
    if IS_WINDOWS:
        return [SYS_MSYS_XORRISO]
    if IS_MACOS:
        return ["/opt/homebrew/bin/xorriso", "/usr/local/bin/xorriso"]
    return ["/usr/bin/xorriso", "/usr/local/bin/xorriso"]


def qemu_fallbacks():
    if IS_WINDOWS:
        return [
            "C:/Program Files/qemu/qemu-system-x86_64.exe",
            "C:/Program Files/qemu/qemu-system-x86_64w.exe",
        ]
    if IS_MACOS:
        return [
            "/opt/homebrew/bin/qemu-system-x86_64",
            "/usr/local/bin/qemu-system-x86_64",
            "/Applications/QEMU.app/Contents/MacOS/qemu-system-x86_64",
        ]
    if IS_FREEBSD:
        return ["/usr/local/bin/qemu-system-x86_64", "/usr/local/bin/qemu-system-x86_64"]
    return ["/usr/bin/qemu-system-x86_64", "/usr/local/bin/qemu-system-x86_64"]


def find_xorriso():
    return find_tool("xorriso", xorriso_fallbacks())


def find_qemu():
    return find_tool("qemu-system-x86_64", qemu_fallbacks())


def require_file(path, label=None):
    if not Path(path).is_file():
        raise ToolError("Required file is missing: " + (label or str(path)))


def write_text(path, text):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def write_text_lf(path, text):
    """Write UTF-8 text with LF line endings on every host.

    ``Path.write_text`` translates newlines on Windows. Checksum files and
    generated metadata are checked by ``sha256sum -c`` and other POSIX tools,
    so their line endings must be stable across hosts.
    """
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    normalized = text.replace("\r\n", "\n").replace("\r", "\n")
    with path.open("w", encoding="utf-8", newline="\n") as handle:
        handle.write(normalized)


def sha256_file(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def relative_posix(path):
    return Path(path).relative_to(ROOT).as_posix()


def external_tempdir(prefix="nova-"):
    """Create a temporary directory outside the repository checkout.

    Windows hosts use the existing ``D:/Nova OS logs`` directory when it
    exists so temporary artifacts stay inside the owner-approved write areas
    and never create new top-level directories on ``D:/``. Other hosts use the
    system temporary directory. The caller owns cleanup.
    """
    base = None
    if IS_WINDOWS:
        logs = Path("D:/Nova OS logs")
        if logs.is_dir():
            base = str(logs)
    return Path(tempfile.mkdtemp(prefix=prefix, dir=base))


def tracked_files(root=None):
    """Return every tracked path, as POSIX text, in stable order."""
    base = ROOT if root is None else Path(root)
    try:
        completed = subprocess.run(
            ["git", "ls-files", "-z"],
            cwd=str(base),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
        )
    except OSError as error:
        raise ToolError(
            "git ls-files could not start: " + str(error)
        ) from error
    if completed.returncode != 0:
        raise ToolError(
            "git ls-files failed. Run this command inside the repository."
        )
    text = completed.stdout.decode("utf-8", "replace")
    return sorted(item for item in text.split("\0") if item)


def source_revision():
    """Return (commit, dirty) for this checkout, or (None, None) if unknown."""
    try:
        commit = subprocess.run(
            ["git", "rev-parse", "HEAD"],
            cwd=ROOT,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
        )
        if commit.returncode != 0:
            return None, None
        status = subprocess.run(
            ["git", "status", "--porcelain"],
            cwd=ROOT,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
        )
        if status.returncode != 0:
            return None, None
        sha = commit.stdout.decode("utf-8", errors="replace").strip()
        return (sha or None), bool(status.stdout.strip())
    except OSError:
        return None, None


SYS_MSYS_XORRISO = "C:/msys64/usr/bin/xorriso.exe"
