"""Build and validate the production NOVA OS UEFI ISO.

The ISO contains one normal kernel, one Limine menu entry named ``NOVA OS``
and only the explicitly allowlisted runtime audio and font assets. It is
written to build/testing/ only. The build never writes the
``build/known good ISO/`` collection and never creates a production release.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import platform
import re
import shutil
from pathlib import Path

import project as p

REQUIRED_FILES = [
    "Cargo.toml",
    "Cargo.lock",
    "kernel/Cargo.toml",
    "kernel/linker.ld",
    "kernel/src/main.rs",
    "devtools/Cargo.toml",
    "assets/trust/nova-dev-root.pub",
    "boot/limine/limine.conf",
    "tools/limine/BOOTX64.EFI",
    "tools/limine/limine-uefi-cd.bin",
    *p.ISO_RUNTIME_ASSETS.values(),
]

MINIMUM_ISO_SIZE = 34816

MANIFEST_KIND = "production-iso"
KNOWN_GOOD_MANIFEST_KIND = "known-good-iso"
REQUIRED_BOOT_TESTS = (
    "normal",
    "storage_probe",
    "storage_write",
    "exception",
    "page_fault",
    "block",
    "driver",
    "dma",
)

# Exact runtime assets copied from the repository into the ISO root. Branding,
# badges, documentation, font README files and unrelated artwork are absent.
ISO_RUNTIME_ASSETS = dict(p.ISO_RUNTIME_ASSETS)

# Approved signed native `.nexe` artifacts packaged into the production ISO.
# Each entry wraps the exact ring-3 ELF payload built by kernel/build.rs. The
# startup executable sits in the ISO root; setup and installer live under
# /system; applications live under /system/apps with signed `.npkg` metadata.
ISO_NEXE_ARTIFACTS = {
    "startup.nexe": {
        "payload": "startup.elf",
        "id": "org.nova.startup",
        "display_name": "NOVA Startup",
        "package": False,
    },
    "system/setup.nexe": {
        "payload": "setup_service.elf",
        "id": "org.nova.setup",
        "display_name": "NOVA Setup",
        "package": False,
    },
    "system/installer.nexe": {
        "payload": "installer_service.elf",
        "id": "org.nova.installer",
        "display_name": "NOVA Installer",
        "package": False,
    },
    "system/apps/org.nova.terminal.nexe": {
        "payload": "terminal.elf",
        "id": "org.nova.terminal",
        "display_name": "NOVA Terminal",
        "package": True,
    },
    "system/apps/org.nova.settings.nexe": {
        "payload": "settings.elf",
        "id": "org.nova.settings",
        "display_name": "Settings",
        "package": True,
    },
    "system/apps/org.nova.help.nexe": {
        "payload": "help.elf",
        "id": "org.nova.help",
        "display_name": "Help",
        "package": True,
    },
    "system/apps/org.nova.files.nexe": {
        "payload": "files.elf",
        "id": "org.nova.files",
        "display_name": "Files",
        "package": True,
    },
    "system/apps/org.nova.system-monitor.nexe": {
        "payload": "system_monitor.elf",
        "id": "org.nova.system-monitor",
        "display_name": "System Monitor",
        "package": True,
    },
    "system/apps/org.nova.package-manager.nexe": {
        "payload": "package_manager.elf",
        "id": "org.nova.package-manager",
        "display_name": "Package Manager",
        "package": True,
    },
}
ISO_NEXE_FILES = set(ISO_NEXE_ARTIFACTS)
ISO_PACKAGE_FILES = {
    "system/packages/" + spec["id"] + ".npkg"
    for spec in ISO_NEXE_ARTIFACTS.values()
    if spec["package"]
}
NEXE_VERSION = "1.0.0"
# Stable external location for the development-only signing key. It is
# deliberately outside the repository and outside cleanup-managed run
# directories, and is never deleted by `nova clean`.
DEFAULT_DEV_SIGNING_KEY = (
    p.ROOT.parent / "Nova OS logs" / "nova-dev-keys" / "nova-dev-root.key"
)

# Exact static files that may enter the production ISO staging tree. A future
# OS asset must be added on purpose; a broad exclusion cannot hide it.
DIAGNOSTIC_STATIC_FILES = {
    "EFI/BOOT/BOOTX64.EFI",
    "boot/limine-uefi-cd.bin",
    "boot/limine/limine.conf",
}
ISO_STATIC_FILES = set(DIAGNOSTIC_STATIC_FILES) | set(ISO_RUNTIME_ASSETS)
ISO_GENERATED_FILES = {"boot.catalog"}

NORMAL_FORBIDDEN_MARKERS = (
    b"[ATA]",
    b"[GPT]",
    b"[PARTITION]",
    b"[FAT]",
    b"[STORAGE] Generic read-only block reader active: ",
    b"[TEST] Controlled CPU exception test build.",
    b"[TEST] Controlled page-fault test build.",
    b"[TEST] Storage probe test build.",
    b"[TEST] Storage write test build.",
    b"[TEST] Triggering invalid opcode (UD2).",
    b"[TEST] Triggering page fault at ",
    b"[TEST] IST 1 stack check: PASS",
    b"[SVC] Supervisor started storage probe PID ",
    b"[IPC] Storage probe started.",
    b"[STORAGE-WRITE] start",
)


def _timestamp():
    return datetime.datetime.now().strftime("%Y%m%d-%H%M%S")


def _version_line(tool, arguments):
    """Return the first non-empty version line, or None when unavailable."""
    if tool is None:
        return None

    try:
        completed = p.run(
            [str(tool)] + [str(item) for item in arguments],
            capture=True,
            check=False,
        )
    except p.ToolError:
        return None

    for line in (completed.stdout or "").splitlines():
        line = line.strip()
        if line:
            return line
    return None


def _toolchain_metadata(cargo, rustup, xorriso):
    """Collect toolchain identities without failing a build on optional tools."""
    rustc = p.find_tool("rustc")
    qemu = p.find_qemu()
    return {
        "cargo": _version_line(cargo, ["--version"]),
        "rustc": _version_line(rustc, ["-V"]),
        "rustup": _version_line(rustup, ["-V"]),
        "xorriso": _version_line(xorriso, ["--version"]),
        "qemu": _version_line(qemu, ["--version"]),
        "python": platform.python_version(),
    }


def _build_metadata():
    """Return build-host and timestamp metadata for the candidate manifest."""
    return {
        "timestamp_utc": datetime.datetime.now(datetime.timezone.utc).strftime(
            "%Y-%m-%dT%H:%M:%SZ"
        ),
        "host": p.host_description(),
        "platform_system": platform.system(),
        "platform_machine": platform.machine(),
        "python": platform.python_version(),
    }


def _source_file_records(paths):
    """Return deterministic size and hash metadata for boot source files."""
    records = []
    for iso_path, source in sorted(paths.items()):
        source_path = p.ROOT / source
        p.require_file(source_path, source)
        records.append(
            {
                "path": iso_path,
                "source": source,
                "sha256": p.sha256_file(source_path),
                "size": source_path.stat().st_size,
            }
        )
    return records


def _runtime_asset_records():
    """Return deterministic source, size and hash metadata for ISO assets."""
    return _source_file_records(ISO_RUNTIME_ASSETS)


def _boot_file_records():
    """Return SHA-256 and size metadata for the EFI, Limine and config files."""
    return _source_file_records(
        {
            "EFI/BOOT/BOOTX64.EFI": "tools/limine/BOOTX64.EFI",
            "boot/limine-uefi-cd.bin": "tools/limine/limine-uefi-cd.bin",
            "boot/limine/limine.conf": "boot/limine/limine.conf",
        }
    )


def _kernel_version():
    """Return the workspace package version used by the kernel crate."""
    text = (p.ROOT / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(
        r'(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"', text
    )
    if match is None:
        raise p.ToolError("Unable to read the workspace kernel version from Cargo.toml.")
    return match.group(1)


def _limine_version():
    """Return the pinned Limine version from the tracked Limine tool source."""
    source = p.ROOT / "tools" / "limine" / "limine.c"
    p.require_file(source, "tools/limine/limine.c")
    match = re.search(r'#define\s+LIMINE_VERSION\s+"([^"]+)"', source.read_text(encoding="utf-8"))
    if match is None:
        raise p.ToolError("Unable to read LIMINE_VERSION from tools/limine/limine.c.")
    return match.group(1)


def _candidate_manifest(
    output, digest, source_start, source_end, kernels, cargo, rustup, xorriso,
    nexe_artifacts=None,
):
    """Build the candidate manifest before the new ISO is promoted."""
    manifest = {
        "kind": MANIFEST_KIND,
        "iso": output.iso.name,
        "sha256": digest,
        "size": output.building.stat().st_size,
        "source_commit": source_end[0],
        "source_dirty": source_end[1],
        "source_revision_start": {
            "commit": source_start[0],
            "dirty": source_start[1],
        },
        "source_revision_end": {
            "commit": source_end[0],
            "dirty": source_end[1],
        },
        "build": _build_metadata(),
        "toolchain": _toolchain_metadata(cargo, rustup, xorriso),
        "kernel_version": _kernel_version(),
        "bootloader": {"name": "Limine", "version": _limine_version()},
        "entries": [kernels[entry["key"]] for entry in p.BOOT_ENTRIES],
        "boot_files": _boot_file_records(),
        "runtime_assets": _runtime_asset_records(),
    }
    if nexe_artifacts is not None:
        manifest["nexe_artifacts"] = list(nexe_artifacts)
    return manifest


def _checksum_record(digest, iso_name):
    """Return the exact POSIX ``sha256sum`` record for one ISO."""
    return digest + "  " + iso_name + "\n"


def _checksum_record_matches(path, digest, iso_name):
    """Check one checksum record, accepting legacy CRLF input."""
    path = Path(path)
    if not path.is_file():
        return False
    try:
        text = path.read_bytes().decode("utf-8")
    except (OSError, UnicodeDecodeError):
        return False
    return text.replace("\r\n", "\n") == _checksum_record(digest, iso_name)


class _Output:
    """Output locations for the one testing-candidate build."""

    def __init__(self):
        self.label = "production single-entry ISO"
        self.root = p.TESTING
        self.iso_root = p.ISO_ROOT
        self.iso = p.CANDIDATE_ISO
        self.previous = p.PREVIOUS_ISO
        self.previous_checksum = p.PREVIOUS_CHECKSUM_FILE
        self.previous_manifest = p.PREVIOUS_MANIFEST
        self.previous_validation = p.PREVIOUS_VALIDATION_REPORT
        self.validation = p.VALIDATION_REPORT
        self.building = p.BUILDING_ISO
        self.checksum = p.CHECKSUM_FILE
        self.manifest = p.CANDIDATE_MANIFEST
        self.building_checksum = output_sibling(self.checksum, ".building")
        self.building_manifest = output_sibling(self.manifest, ".building")
        self.nexe_staging = self.root / (
            "nexe-staging-" + _timestamp() + "-" + str(os.getpid())
        )
        self.payload_export = self.nexe_staging / "payloads"


def output_sibling(path, suffix):
    """Return a same-directory temporary path for atomic metadata writes."""
    path = Path(path)
    return path.with_name(path.name + suffix)


def _tools():
    """Find the host tools before any compile work starts."""
    cargo = p.find_tool("cargo")
    rustup = p.find_tool("rustup")
    xorriso = p.find_xorriso()

    missing = []
    for name, path, fallbacks in (
        ("cargo", cargo, ()),
        ("rustup", rustup, ()),
        ("xorriso", xorriso, p.xorriso_fallbacks()),
    ):
        if path:
            continue

        searched = "PATH"
        if fallbacks:
            searched += " and " + ", ".join(str(item) for item in fallbacks)

        missing.append(name + " (searched " + searched + ")")

    if missing:
        raise p.ToolError(
            "Required host tools were not found:\n - "
            + "\n - ".join(missing)
            + "\nInstall or restore the missing tool, then confirm with "
            "'nova env'."
        )

    return cargo, rustup, xorriso


def _kernel_binary():
    kernel = p.KERNEL_BINARY

    if not kernel.is_file():
        windows_kernel = kernel.with_suffix(".exe")
        if windows_kernel.is_file():
            kernel = windows_kernel

    if not kernel.is_file():
        raise p.ToolError(
            "Kernel compilation reported success, but the kernel binary was "
            "not found at "
            + str(kernel)
        )

    if kernel.stat().st_size == 0:
        raise p.ToolError("The compiled kernel binary is empty.")

    return kernel


def _expected_iso_paths():
    """Return the exact files an ISO stage may contain."""
    paths = set(ISO_STATIC_FILES) | set(ISO_NEXE_FILES) | set(ISO_PACKAGE_FILES)
    for entry in p.BOOT_ENTRIES:
        paths.add("boot/limine/" + entry["kernel"])
    return paths


def _parent_paths(paths):
    parents = set()
    for path in paths:
        parts = path.split("/")[:-1]
        for index in range(1, len(parts) + 1):
            parents.add("/".join(parts[:index]))
    return parents


def _diagnostic_expected_paths(entry):
    """Return the exact files one temporary diagnostic ISO may contain."""
    return set(DIAGNOSTIC_STATIC_FILES) | {
        "boot/limine/" + entry["kernel"]
    }


def _xorriso_path(path, cwd=None):
    """Return a path accepted by xorriso relative to the command working tree.

    MSYS2 xorriso on Windows rejects native ``D:/...`` absolute paths when
    opening source trees, while repository-relative and ``../`` paths work.
    For cross-device paths on Windows use the MSYS drive form (``/c/...``).
    """
    target = Path(path).resolve()
    base = Path(cwd).resolve() if cwd is not None else p.ROOT.resolve()
    try:
        return Path(os.path.relpath(target, base)).as_posix()
    except ValueError:
        if p.IS_WINDOWS and target.drive:
            drive = target.drive.rstrip(":").lower()
            rest = target.as_posix().split(":", 1)[-1].lstrip("/")
            return "/" + drive + "/" + rest
        return target.as_posix()


def _limine_menu_entries(config_text):
    """Return the Limine menu-entry lines in one configuration text."""
    return [
        line.strip()
        for line in config_text.splitlines()
        if line.strip().startswith("/")
    ]


def _validate_single_entry_config(config_text, expected_entry, forbid_diagnostics=False):
    """Check that a Limine configuration has one instant-boot entry."""
    expected_menu = "/" + expected_entry["label"]
    entries = _limine_menu_entries(config_text)
    if entries != [expected_menu]:
        raise p.ToolError(
            "The Limine configuration must contain exactly one menu entry: "
            + expected_menu
        )

    stripped = [line.strip() for line in config_text.splitlines()]
    expected_path = "boot():/boot/limine/" + expected_entry["kernel"]
    for required in (
        "timeout: 0",
        "default_entry: 1",
    ):
        if required not in stripped:
            raise p.ToolError(
                "The Limine configuration is missing required setting: " + required
            )

    menu_index = stripped.index(expected_menu)
    entry_lines = stripped[menu_index + 1 :]
    for required in (
        "path: " + expected_path,
        "paging_mode: 4level",
        "kaslr: no",
        "randomise_hhdm_base: no",
    ):
        if required not in entry_lines:
            raise p.ToolError(
                "The Limine configuration entry is missing required setting: " + required
            )

    path_lines = [line for line in entry_lines if line.startswith("path:")]
    expected_path_line = "path: " + expected_path
    if path_lines != [expected_path_line]:
        raise p.ToolError(
            "The Limine configuration must reference exactly one kernel path: "
            + expected_path
        )

    if forbid_diagnostics:
        for diagnostic in p.DIAGNOSTIC_ENTRIES:
            for forbidden in (diagnostic["label"], diagnostic["kernel"]):
                if forbidden in config_text:
                    raise p.ToolError(
                        "The production Limine configuration contains a diagnostic reference: "
                        + forbidden
                    )


def _diagnostic_limine_config(entry):
    """Build the single-entry Limine configuration for one temporary test ISO."""
    return (
        "# ============================================================\n"
        "# NOVA OS DEVELOPMENT-ONLY DIAGNOSTIC TEST IMAGE\n"
        "# Temporary test fixture; not part of the production ISO.\n"
        "# Bootloader: Limine 12.x; timeout: 0 boots the single entry instantly.\n"
        "# ============================================================\n"
        "\n"
        "timeout: 0\n"
        "default_entry: 1\n"
        "verbose: yes\n"
        "graphics: yes\n"
        "serial: yes\n"
        "\n"
        "/" + entry["label"] + "\n"
        "    protocol: limine\n"
        "    path: boot():/boot/limine/" + entry["kernel"] + "\n"
        "    comment: Development-only automated test kernel; not in the production ISO\n"
        "    resolution: 1024x768x32\n"
        "    paging_mode: 4level\n"
        "    kaslr: no\n"
        "    randomise_hhdm_base: no\n"
    )


def _validate_iso_staging(iso_root, allowed_paths=None):
    """Reject any staged file or directory outside the exact allowlist.

    This is the packaging boundary. For the production build it runs after the
    single kernel and approved runtime assets are staged and before xorriso
    reads the tree. The allowlist is exact, so documentation, branding and
    badges cannot enter the ISO unless a future change adds them on purpose.
    """
    allowed = _expected_iso_paths() if allowed_paths is None else set(allowed_paths)
    files = {
        path.relative_to(iso_root).as_posix()
        for path in iso_root.rglob("*")
        if path.is_file()
    }
    directories = {
        path.relative_to(iso_root).as_posix()
        for path in iso_root.rglob("*")
        if path.is_dir()
    }

    extra_files = sorted(files - allowed)
    missing_files = sorted(allowed - files)
    extra_directories = sorted(directories - _parent_paths(allowed))

    if extra_files:
        raise p.ToolError(
            "ISO staging contains files that are not part of the boot image: "
            + ", ".join(extra_files)
        )
    if missing_files:
        raise p.ToolError(
            "ISO staging is missing required boot files: "
            + ", ".join(missing_files)
        )
    if extra_directories:
        raise p.ToolError(
            "ISO staging contains directories that are not part of the boot image: "
            + ", ".join(extra_directories)
        )

    p.ok("ISO staging contains only approved boot files")


def _dev_signing_key():
    """Find the external development signing key. It is never in the repo."""
    configured = os.environ.get("NOVA_DEV_SIGNING_KEY")
    if configured:
        path = Path(configured).expanduser()
        if not path.is_file():
            raise p.ToolError(
                "NOVA_DEV_SIGNING_KEY does not point to a file: " + str(path)
            )
        if p.ROOT.resolve() in path.resolve().parents:
            raise p.ToolError(
                "The development signing key must stay outside the repository."
            )
        return path
    if DEFAULT_DEV_SIGNING_KEY.is_file():
        return DEFAULT_DEV_SIGNING_KEY
    raise p.ToolError(
        "Signed .nexe packaging requires the external development signing key. "
        "Set NOVA_DEV_SIGNING_KEY to the key file outside the repository."
    )


def _dev_trust_metadata():
    """Read the public development trust root fields used for verification."""
    path = p.ROOT / "assets/trust/nova-dev-root.pub"
    p.require_file(path, "assets/trust/nova-dev-root.pub")
    values = {}
    lines = path.read_text(encoding="utf-8").splitlines()
    if not lines or lines[0].strip() != "NOVA-TRUST-V1":
        raise p.ToolError("The development trust root has no NOVA-TRUST-V1 header.")
    for line in lines[1:]:
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if "=" not in line:
            raise p.ToolError("The development trust root has a malformed field.")
        name, value = line.split("=", 1)
        values[name] = value
    for field in ("key_id", "public_key"):
        if field not in values:
            raise p.ToolError("The development trust root is missing " + field + ".")
    if not re.fullmatch(r"[0-9]+", values["key_id"]) or not re.fullmatch(
        r"[0-9a-f]{64}", values["public_key"]
    ):
        raise p.ToolError("The development trust root fields are malformed.")
    return values["key_id"], values["public_key"]


def _dev_trust_spec():
    key_id, public_key = _dev_trust_metadata()
    return key_id + ":" + public_key + ":all"


def _build_devtools(cargo, output):
    """Build the host packing tool once and return its executable path."""
    p.section("Native development tools")
    p.require_file(p.ROOT / "devtools/Cargo.toml", "devtools/Cargo.toml")
    p.run([cargo, "build", "--manifest-path", str(p.ROOT / "devtools/Cargo.toml")])
    binary = p.ROOT / "devtools" / "target" / "debug" / (
        "nova-devtools.exe" if p.IS_WINDOWS else "nova-devtools"
    )
    if not binary.is_file():
        raise p.ToolError("nova-devtools build did not produce " + str(binary))
    output.devtools = binary
    return binary


def _write_nexe_manifest(path, spec):
    text = (
        'id = "' + spec["id"] + '"\n'
        'version = "' + NEXE_VERSION + '"\n'
        'arch = "x86-64"\n'
        'display_name = "' + spec["display_name"] + '"\n'
        "permissions = []\n"
        "dependencies = []\n"
    )
    p.write_text_lf(path, text)


def _write_npkg_manifest(path, spec, app_nexe_sha256):
    text = (
        'id = "' + spec["id"] + '"\n'
        'version = "' + NEXE_VERSION + '"\n'
        'arch = "x86-64"\n'
        "permissions = []\n"
        "dependencies = []\n"
        "\n"
        "[[files]]\n"
        'path = "apps/' + spec["id"] + '.nexe"\n'
        'sha256 = "' + app_nexe_sha256 + '"\n'
        "mode = 493\n"
    )
    p.write_text_lf(path, text)


def _parse_tool_fields(text):
    fields = {}
    for line in text.splitlines():
        if "=" in line:
            name, value = line.split("=", 1)
            fields[name.strip()] = value.strip()
    return fields


def _verify_devtools_container(
    devtools, kind, path, trust_spec, expected_key_id, expected_payload=None
):
    verified = p.run(
        [str(devtools), "verify", kind, str(path), "--trust", trust_spec],
        capture=True,
        check=False,
    )
    if verified.returncode != 0 or "status=ok" not in (verified.stdout or ""):
        raise p.ToolError(
            "Signed " + kind + " verification failed for " + str(path)
        )
    fields = _parse_tool_fields(verified.stdout or "")
    if fields.get("key_id") != str(expected_key_id):
        raise p.ToolError(
            "Signed " + kind + " uses an unexpected key ID: " + str(path)
        )
    if fields.get("unsigned_dev") != "false":
        raise p.ToolError(
            "Signed " + kind + " is development-unsigned: " + str(path)
        )
    if expected_payload is not None:
        inspected = p.run(
            [str(devtools), "inspect", kind, str(path)],
            capture=True,
            check=True,
        )
        info = _parse_tool_fields(inspected.stdout or "")
        if info.get("payload_sha256") != expected_payload:
            raise p.ToolError(
                "Signed " + kind + " payload does not match its source ELF: " + str(path)
            )
    return fields


def _build_nexe_artifacts(devtools, signing_key, output):
    """Sign built ELF payloads as native containers and stage them in the ISO."""
    p.section("Signed .nexe packaging")
    key_id, _ = _dev_trust_metadata()
    trust_spec = _dev_trust_spec()
    staging = output.nexe_staging
    for directory in (
        staging / "manifests",
        staging / "built",
        staging / "npkg-roots",
    ):
        directory.mkdir(parents=True, exist_ok=True)

    records = []
    app_records = {}
    for iso_path in sorted(ISO_NEXE_ARTIFACTS):
        spec = ISO_NEXE_ARTIFACTS[iso_path]
        payload = output.payload_export / spec["payload"]
        if not payload.is_file():
            raise p.ToolError(
                "The kernel build did not export the .nexe source payload "
                + spec["payload"]
            )
        payload_sha = p.sha256_file(payload)
        manifest_path = staging / "manifests" / (spec["id"] + ".nexe.toml")
        _write_nexe_manifest(manifest_path, spec)
        built_path = staging / "built" / iso_path
        built_path.parent.mkdir(parents=True, exist_ok=True)
        packed = p.run(
            [
                str(devtools),
                "pack",
                "nexe",
                "--manifest",
                str(manifest_path),
                "--payload",
                str(payload),
                "--out",
                str(built_path),
                "--key",
                str(signing_key),
            ],
            capture=True,
            check=False,
        )
        if packed.returncode != 0 or not built_path.is_file():
            raise p.ToolError(
                "Failed to sign " + iso_path + ": " + (packed.stdout or "").strip()
            )
        _verify_devtools_container(
            devtools, "nexe", built_path, trust_spec, key_id, payload_sha
        )
        destination = output.iso_root / iso_path
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(built_path, destination)
        record = {
            "path": iso_path,
            "kind": "nexe",
            "id": spec["id"],
            "version": NEXE_VERSION,
            "payload_source": spec["payload"],
            "payload_sha256": payload_sha,
            "sha256": p.sha256_file(built_path),
            "size": built_path.stat().st_size,
            "key_id": int(key_id),
            "signed": True,
        }
        records.append(record)
        if spec["package"]:
            app_records[iso_path] = (spec, built_path, record)
        p.ok("Signed and staged /" + iso_path)

    # The window-management test executable is launched in production-style
    # builds too, so it gets its own signed container embedded in the kernel
    # without being placed in the approved ISO layout.
    extra_spec = {
        "payload": "window_test.elf",
        "id": "org.nova.window-test",
        "display_name": "NOVA Window Test",
    }
    extra_payload = output.payload_export / extra_spec["payload"]
    if not extra_payload.is_file():
        raise p.ToolError(
            "The kernel build did not export the embedded .nexe source payload "
            + extra_spec["payload"]
        )
    extra_sha = p.sha256_file(extra_payload)
    extra_manifest = staging / "manifests" / (extra_spec["id"] + ".nexe.toml")
    _write_nexe_manifest(extra_manifest, extra_spec)
    extra_built = staging / "built-embedded" / "window-test.nexe"
    extra_built.parent.mkdir(parents=True, exist_ok=True)
    packed = p.run(
        [
            str(devtools),
            "pack",
            "nexe",
            "--manifest",
            str(extra_manifest),
            "--payload",
            str(extra_payload),
            "--out",
            str(extra_built),
            "--key",
            str(signing_key),
        ],
        capture=True,
        check=False,
    )
    if packed.returncode != 0 or not extra_built.is_file():
        raise p.ToolError(
            "Failed to sign embedded window-test.nexe: "
            + (packed.stdout or "").strip()
        )
    _verify_devtools_container(
        devtools, "nexe", extra_built, trust_spec, key_id, extra_sha
    )
    p.ok("Signed embedded container for window-test")

    for iso_path in sorted(app_records):
        spec, built_path, record = app_records[iso_path]
        spec_sha = record["sha256"]
        package_root = staging / "npkg-roots" / spec["id"]
        package_app = package_root / "apps" / (spec["id"] + ".nexe")
        package_app.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(built_path, package_app)
        package_manifest = staging / "manifests" / (spec["id"] + ".npkg.toml")
        _write_npkg_manifest(package_manifest, spec, spec_sha)
        package_iso = "system/packages/" + spec["id"] + ".npkg"
        package_built = staging / "built" / package_iso
        package_built.parent.mkdir(parents=True, exist_ok=True)
        packed = p.run(
            [
                str(devtools),
                "pack",
                "npkg",
                "--manifest",
                str(package_manifest),
                "--root",
                str(package_root),
                "--out",
                str(package_built),
                "--key",
                str(signing_key),
            ],
            capture=True,
            check=False,
        )
        if packed.returncode != 0 or not package_built.is_file():
            raise p.ToolError(
                "Failed to sign " + package_iso + ": " + (packed.stdout or "").strip()
            )
        _verify_devtools_container(
            devtools, "npkg", package_built, trust_spec, key_id
        )
        destination = output.iso_root / package_iso
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(package_built, destination)
        records.append(
            {
                "path": package_iso,
                "kind": "npkg",
                "id": spec["id"],
                "version": NEXE_VERSION,
                "app_nexe_path": iso_path,
                "app_nexe_sha256": spec_sha,
                "sha256": p.sha256_file(package_built),
                "size": package_built.stat().st_size,
                "key_id": int(key_id),
                "signed": True,
            }
        )
        p.ok("Signed and staged /" + package_iso)
    return records


def _validate_iso_nexe_artifacts(xorriso, devtools, iso, records, trust_spec):
    """Extract and verify signed containers from the final ISO image."""
    if not isinstance(records, list) or not records:
        raise p.ToolError(
            "Production ISO validation requires signed artifact records."
        )
    expected_paths = set(ISO_NEXE_FILES) | set(ISO_PACKAGE_FILES)
    by_path = {}
    for record in records:
        if not isinstance(record, dict):
            raise p.ToolError("A production ISO signed artifact record is invalid.")
        relative = record.get("path")
        if not isinstance(relative, str) or relative not in expected_paths or relative in by_path:
            raise p.ToolError(
                "A production ISO signed artifact record has an unexpected path."
            )
        by_path[relative] = record
    if set(by_path) != expected_paths:
        raise p.ToolError(
            "Production ISO signed artifact records are incomplete."
        )
    for record in records:
        if record.get("kind") == "nexe":
            if not record.get("payload_sha256"):
                raise p.ToolError(
                    "Signed executable record is missing payload_sha256: "
                    + record["path"]
                )
        elif record.get("kind") == "npkg":
            app_path = record.get("app_nexe_path")
            app = by_path.get(app_path)
            if app is None or app.get("kind") != "nexe":
                raise p.ToolError(
                    "Signed package record does not reference a staged executable: "
                    + record["path"]
                )
            if record.get("id") != app.get("id"):
                raise p.ToolError(
                    "Signed package id does not match its executable: "
                    + record["path"]
                )
            if record.get("app_nexe_sha256") != app.get("sha256"):
                raise p.ToolError(
                    "Signed package executable digest does not match the staged .nexe: "
                    + record["path"]
                )
        else:
            raise p.ToolError(
                "Production ISO signed artifact kind is invalid: "
                + str(record.get("path"))
            )
    temporary = p.external_tempdir("nova-nexe-iso-")
    try:
        for record in records:
            relative = record["path"]
            target = temporary / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            extracted = p.run(
                [
                    str(xorriso),
                    "-osirrox",
                    "on",
                    "-indev",
                    _xorriso_path(iso, cwd=temporary),
                    "-extract",
                    "/" + relative,
                    relative,
                ],
                cwd=str(temporary),
                capture=True,
                check=False,
            )
            if extracted.returncode != 0 or not target.is_file():
                raise p.ToolError(
                    "Could not extract signed artifact from ISO: /" + relative
                )
            if p.sha256_file(target) != record["sha256"]:
                raise p.ToolError(
                    "ISO artifact hash does not match the signed staging record: /"
                    + relative
                )
            expected_payload = (
                record.get("payload_sha256")
                if record["kind"] == "nexe"
                else None
            )
            _verify_devtools_container(
                devtools,
                record["kind"],
                target,
                trust_spec,
                record["key_id"],
                expected_payload,
            )
        p.ok(
            "ISO signed .nexe and .npkg artifacts verified: "
            + str(len(records))
        )
    finally:
        shutil.rmtree(temporary, ignore_errors=True)


def _stage_static(iso_root):
    if iso_root.exists():
        shutil.rmtree(iso_root)

    (iso_root / "EFI" / "BOOT").mkdir(parents=True, exist_ok=True)
    (iso_root / "boot" / "limine").mkdir(parents=True, exist_ok=True)

    shutil.copy2(p.LIMINE_BOOT, iso_root / "EFI" / "BOOT" / "BOOTX64.EFI")
    shutil.copy2(p.LIMINE_CD, iso_root / "boot" / "limine-uefi-cd.bin")
    shutil.copy2(
        p.LIMINE_CONF,
        iso_root / "boot" / "limine" / "limine.conf",
    )

    for iso_path, source in ISO_RUNTIME_ASSETS.items():
        source_path = p.ROOT / source
        p.require_file(source_path, source)
        destination = iso_root / iso_path
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source_path, destination)

    p.ok("ISO staging files and approved runtime assets prepared")


def _kernel_contains(path, marker):
    return marker in path.read_bytes()


def _validate_kernel_isolation(entry, kernel):
    """Fail when a test feature leaks into the wrong kernel."""
    key = entry["key"]

    if key == "normal":
        for marker in NORMAL_FORBIDDEN_MARKERS:
            if _kernel_contains(kernel, marker):
                raise p.ToolError(
                    "The normal kernel contains test-only code: "
                    + marker.decode("ascii", errors="replace")
                )
        return

    required = {
        "exception": b"[TEST] Controlled CPU exception test build.",
        "page_fault": b"[TEST] Controlled page-fault test build.",
        "block": b"[ATA] Primary master probe started.",
        "storage_probe": b"[TEST] Storage probe test build.",
        "storage_write": b"[TEST] Storage write test build.",
    }[key]
    forbidden = {
        "exception": (
            b"[TEST] Controlled page-fault test build.",
            b"[TEST] Storage probe test build.",
            b"[TEST] Storage write test build.",
            b"[ATA] Primary master probe started.",
            b"[STORAGE] Generic read-only block reader active: ",
            b"[PARTITION]",
            b"[FAT]",
        ),
        "page_fault": (
            b"[TEST] Controlled CPU exception test build.",
            b"[TEST] Storage probe test build.",
            b"[TEST] Storage write test build.",
            b"[ATA] Primary master probe started.",
            b"[STORAGE] Generic read-only block reader active: ",
            b"[PARTITION]",
            b"[FAT]",
        ),
        "block": (
            b"[TEST] Controlled CPU exception test build.",
            b"[TEST] Controlled page-fault test build.",
            b"[TEST] Storage probe test build.",
            b"[TEST] Storage write test build.",
        ),
        "storage_probe": (
            b"[TEST] Controlled CPU exception test build.",
            b"[TEST] Controlled page-fault test build.",
            b"[TEST] Storage write test build.",
            b"[ATA] Primary master probe started.",
            b"[STORAGE] Generic read-only block reader active: ",
            b"[PARTITION]",
            b"[FAT]",
        ),
        "storage_write": (
            b"[TEST] Controlled CPU exception test build.",
            b"[TEST] Controlled page-fault test build.",
            b"[TEST] Storage probe test build.",
            b"[ATA] Primary master probe started.",
            b"[STORAGE] Generic read-only block reader active: ",
            b"[PARTITION]",
            b"[FAT]",
        ),
    }[key]

    if not _kernel_contains(kernel, required):
        raise p.ToolError(
            "The " + key + " kernel does not contain its required test marker."
        )

    if key == "block" and not _kernel_contains(
        kernel, b"[STORAGE] Generic read-only block reader active: "
    ):
        raise p.ToolError(
            "The block kernel does not contain the generic storage marker."
        )

    if key == "block" and not _kernel_contains(kernel, b"[GPT] Protective MBR valid."):
        raise p.ToolError("The block kernel does not contain the GPT validation marker.")

    if key == "block" and not _kernel_contains(
        kernel, b"[PARTITION] Bounded partition view active."
    ):
        raise p.ToolError(
            "The block kernel does not contain the partition-view marker."
        )

    if key == "block" and not _kernel_contains(
        kernel, b"[FAT] Read-only FAT validation complete."
    ):
        raise p.ToolError("The block kernel does not contain the FAT validation marker.")

    for marker in forbidden:
        if _kernel_contains(kernel, marker):
            raise p.ToolError(
                "The " + key + " kernel contains another test configuration: "
                + marker.decode("ascii", errors="replace")
            )


def _validate_signed_embedding(kernel, staging):
    """Check that a staged kernel embeds the exact signed startup container."""
    kernel = Path(kernel)
    staging = Path(staging)
    startup = staging / "built" / "startup.nexe"
    if not startup.is_file():
        raise p.ToolError("Signed startup.nexe staging artifact is missing.")
    if not kernel.is_file():
        raise p.ToolError("Signed-embedding kernel binary is missing.")
    data = kernel.read_bytes()
    if startup.read_bytes() not in data:
        raise p.ToolError(
            "The production kernel does not embed the signed startup.nexe container."
        )
    if b"[NEXE-TEST] valid=" not in data:
        raise p.ToolError(
            "The production kernel does not contain the .nexe verification self-test."
        )


def _build_kernels(cargo, output):
    kernels = {}
    seen = {}

    for entry in p.BOOT_ENTRIES:
        arguments = [
            cargo,
            "build",
            "-p",
            "nova-kernel",
            "--target",
            p.KERNEL_TARGET,
        ]

        for feature in entry["features"]:
            arguments.extend(["--features", feature])

        p.section("Kernel: " + entry["label"])
        p.run(arguments)

        kernel = _kernel_binary()
        _validate_kernel_isolation(entry, kernel)

        digest = p.sha256_file(kernel)
        if digest in seen and seen[digest] != entry["key"]:
            raise p.ToolError(
                "Two kernels have the same hash: "
                + seen[digest]
                + " and "
                + entry["key"]
            )

        seen[digest] = entry["key"]
        destination = output.iso_root / "boot" / "limine" / entry["kernel"]
        shutil.copy2(kernel, destination)

        kernels[entry["key"]] = {
            "key": entry["key"],
            "label": entry["label"],
            "kernel": entry["kernel"],
            "features": list(entry["features"]),
            "sha256": digest,
            "size": destination.stat().st_size,
        }

        p.ok("Kernel compiled and staged: " + entry["kernel"])
        p.info("Kernel size: " + str(destination.stat().st_size) + " bytes")
        p.info("Kernel SHA-256: " + digest)

    return kernels


def _generate_iso_tree(xorriso, iso_root, building_iso):
    """Create one ISO image from an already validated staging tree."""
    iso_root = Path(iso_root)
    building_iso = Path(building_iso)

    if building_iso.exists():
        building_iso.unlink()

    arguments = [
        str(xorriso),
        "-as",
        "mkisofs",
        "-R",
        "-r",
        "-J",
        "-V",
        "NOVA_OS",
        "-e",
        "boot/limine-uefi-cd.bin",
        "-no-emul-boot",
        "--efi-boot-part",
        "--efi-boot-image",
        "--protective-msdos-label",
        "-o",
        _xorriso_path(building_iso),
        _xorriso_path(iso_root),
    ]

    p.run(arguments)

    if not building_iso.is_file():
        raise p.ToolError(
            "xorriso reported success, but the temporary ISO was not created."
        )


def _generate_iso(xorriso, output):
    _generate_iso_tree(xorriso, output.iso_root, output.building)


def _iso_files(xorriso, iso):
    """Return the regular-file paths that xorriso sees in one ISO."""
    listing = p.run(
        [
            str(xorriso),
            "-indev",
            _xorriso_path(iso),
            "-find",
            "/",
            "-type",
            "f",
        ],
        capture=True,
        check=False,
    )

    if listing.returncode != 0:
        raise p.ToolError("Unable to enumerate the ISO files.")

    files = set()
    for line in (listing.stdout or "").splitlines():
        line = line.strip()
        if line.startswith("'") and line.endswith("'"):
            files.add(line[1:-1].lstrip("/"))

    if not files:
        raise p.ToolError("The ISO file enumeration is empty.")

    return files


def _validate_iso_files(xorriso, iso, expected_paths=None):
    """Verify that the ISO contains only the exact approved file set."""
    files = _iso_files(xorriso, iso)
    expected = (
        _expected_iso_paths() if expected_paths is None else set(expected_paths)
    )
    allowed = expected | ISO_GENERATED_FILES

    missing = sorted(expected - files)
    unexpected = sorted(files - allowed)

    if missing:
        raise p.ToolError(
            "The ISO is missing required boot files: " + ", ".join(missing)
        )
    if unexpected:
        raise p.ToolError(
            "The ISO contains files that are not part of the boot image: "
            + ", ".join(unexpected)
        )

    p.ok("ISO contains only approved boot and runtime asset files")


def _validate_iso_size_and_signature(iso):
    """Check the minimum size and ISO9660 volume descriptor signature."""
    iso = Path(iso)

    if iso.stat().st_size < MINIMUM_ISO_SIZE:
        raise p.ToolError("Generated ISO is unexpectedly small.")

    with open(iso, "rb") as handle:
        handle.seek(32769)
        signature = handle.read(5)

    if signature != b"CD001":
        raise p.ToolError(
            "Generated file does not contain the expected ISO9660 signature."
        )

    p.ok("ISO9660 signature validation")


def _extract_limine_config(xorriso, iso):
    """Extract and return /boot/limine/limine.conf from one ISO."""
    temporary = p.external_tempdir("nova-iso-config-")
    try:
        extracted = p.run(
            [
                str(xorriso),
                "-osirrox",
                "on",
                "-indev",
                _xorriso_path(iso, cwd=temporary),
                "-extract",
                "/boot/limine/limine.conf",
                "limine.conf",
            ],
            cwd=str(temporary),
            capture=True,
            check=False,
        )

        if extracted.returncode != 0:
            raise p.ToolError("Unable to extract limine.conf from the ISO.")

        extracted_path = temporary / "limine.conf"
        if not extracted_path.is_file():
            raise p.ToolError("The extracted Limine configuration is missing.")

        return extracted_path.read_text(encoding="utf-8")
    finally:
        shutil.rmtree(temporary, ignore_errors=True)


def _validate_el_torito(xorriso, iso):
    """Check that the ISO has a UEFI El Torito boot image."""
    el_torito = p.run(
        [
            str(xorriso),
            "-indev",
            _xorriso_path(iso),
            "-report_el_torito",
            "plain",
        ],
        capture=True,
        check=False,
    )

    if el_torito.returncode != 0:
        raise p.ToolError("Unable to read the El Torito record.")

    output_text = el_torito.stdout or ""

    if "El Torito boot img" not in output_text:
        raise p.ToolError("The generated ISO has no El Torito boot image.")

    if "UEFI" not in output_text:
        raise p.ToolError("The El Torito boot image is not marked as UEFI.")

    p.ok("El Torito UEFI boot record present")


def _validate_hybrid_uefi(xorriso, iso):
    """Check that the ISO is also a GPT disk image with a UEFI ESP partition.

    El Torito UEFI covers optical/QEMU boot. The embedded GPT EFI system
    partition makes the same ISO directly writable to a USB drive as a
    standalone UEFI boot image.
    """
    report = p.run(
        [
            str(xorriso),
            "-indev",
            _xorriso_path(iso),
            "-report_system_area",
            "plain",
        ],
        capture=True,
        check=False,
    )

    if report.returncode != 0:
        raise p.ToolError("Unable to read the ISO system area.")

    output_text = report.stdout or ""
    lines = [line.strip() for line in output_text.splitlines()]
    summaries = [
        line for line in lines if line.startswith("System area summary:")
    ]

    if len(summaries) != 1 or "GPT" not in summaries[0]:
        raise p.ToolError(
            "The generated ISO has no hybrid GPT system area for direct USB boot."
        )

    if "protective-msdos-label" not in summaries[0]:
        raise p.ToolError(
            "The generated ISO has no protective MBR for direct USB boot."
        )

    efi_paths = [
        line
        for line in lines
        if line.startswith("GPT partition path")
        and line.endswith("/boot/limine-uefi-cd.bin")
    ]
    if not efi_paths:
        raise p.ToolError(
            "The generated ISO has no GPT EFI system partition with the Limine EFI image."
        )

    if "EFI boot partition" not in output_text:
        raise p.ToolError(
            "The generated ISO GPT layout has no EFI system partition."
        )

    p.ok("Hybrid GPT EFI system partition present for direct USB boot")


def _validate_iso(
    xorriso, iso, nexe_artifacts=None, devtools=None, trust_spec=None
):
    """Validate the production ISO image and its single NOVA OS entry."""
    iso = Path(iso)
    entry = p.BOOT_ENTRIES[0]

    _validate_iso_size_and_signature(iso)
    _validate_iso_files(xorriso, iso)

    listing = p.run(
        [
            str(xorriso),
            "-indev",
            _xorriso_path(iso),
            "-ls",
            "/boot/limine",
        ],
        capture=True,
        check=False,
    )

    if listing.returncode != 0:
        raise p.ToolError("Unable to list the ISO contents.")

    listing_text = listing.stdout or ""
    for expected_entry in p.BOOT_ENTRIES:
        if expected_entry["kernel"] not in listing_text:
            raise p.ToolError(
                "The generated ISO does not contain boot/limine/"
                + expected_entry["kernel"]
            )

    if "limine.conf" not in listing_text:
        raise p.ToolError("The generated ISO has no Limine configuration.")

    p.ok("The single production kernel binary is present in the ISO")

    config_text = p.LIMINE_CONF.read_text(encoding="utf-8")
    _validate_single_entry_config(config_text, entry, forbid_diagnostics=True)

    extracted_text = _extract_limine_config(xorriso, iso)
    _validate_single_entry_config(extracted_text, entry, forbid_diagnostics=True)

    p.ok("ISO Limine menu has exactly one NOVA OS entry and the production kernel path")
    if not nexe_artifacts:
        raise p.ToolError(
            "Signed artifact verification requires staged signed artifact records."
        )
    if devtools is None or trust_spec is None:
        raise p.ToolError(
            "Signed artifact verification requires the devtools binary and trust root."
        )
    _validate_iso_nexe_artifacts(
        xorriso, devtools, iso, nexe_artifacts, trust_spec
    )
    _validate_el_torito(xorriso, iso)
    _validate_hybrid_uefi(xorriso, iso)


def _validate_diagnostic_iso(xorriso, iso, entry):
    """Validate one temporary single-entry development test ISO."""
    iso = Path(iso)

    _validate_iso_size_and_signature(iso)
    _validate_iso_files(xorriso, iso, _diagnostic_expected_paths(entry))

    extracted_text = _extract_limine_config(xorriso, iso)
    _validate_single_entry_config(extracted_text, entry)

    p.ok("Diagnostic ISO menu has exactly one entry and the test kernel path")
    _validate_el_torito(xorriso, iso)
    _validate_hybrid_uefi(xorriso, iso)


def build_diagnostic_iso(entry_key, output_root):
    """Build one temporary diagnostic test ISO outside the repository.

    The image contains only the requested development kernel, Limine and the
    single-entry generated configuration. It never touches build/testing/ or
    the known-good collection. The caller owns the external output directory
    and must remove it after the test.
    """
    entry = p.DIAGNOSTIC_ENTRY_BY_KEY.get(entry_key)
    if entry is None:
        raise p.ToolError("Unknown diagnostic kernel: " + str(entry_key))

    output_root = Path(output_root).expanduser().resolve()
    try:
        output_root.relative_to(p.ROOT.resolve())
    except ValueError:
        pass
    else:
        raise p.ToolError(
            "Diagnostic ISO output must be outside the repository: "
            + str(output_root)
        )

    cargo = p.find_tool("cargo")
    if cargo is None:
        raise p.ToolError("cargo was not found. Install Rust.")
    xorriso = p.find_xorriso()
    if xorriso is None:
        raise p.ToolError("xorriso was not found. Install xorriso.")

    p.require_file(p.LIMINE_BOOT, "tools/limine/BOOTX64.EFI")
    p.require_file(p.LIMINE_CD, "tools/limine/limine-uefi-cd.bin")

    if output_root.exists() and not output_root.is_dir():
        raise p.ToolError(
            "Diagnostic ISO output path is not a directory: " + str(output_root)
        )
    output_root.mkdir(parents=True, exist_ok=True)

    iso_root = output_root / "diagnostic-iso-root"
    iso = output_root / ("nova-diagnostic-" + entry_key + ".iso")
    if iso_root.exists():
        shutil.rmtree(iso_root)

    (iso_root / "EFI" / "BOOT").mkdir(parents=True, exist_ok=True)
    (iso_root / "boot" / "limine").mkdir(parents=True, exist_ok=True)
    shutil.copy2(p.LIMINE_BOOT, iso_root / "EFI" / "BOOT" / "BOOTX64.EFI")
    shutil.copy2(p.LIMINE_CD, iso_root / "boot" / "limine-uefi-cd.bin")
    p.write_text_lf(
        iso_root / "boot" / "limine" / "limine.conf",
        _diagnostic_limine_config(entry),
    )

    arguments = [
        str(cargo),
        "build",
        "-p",
        "nova-kernel",
        "--target",
        p.KERNEL_TARGET,
    ]
    for feature in entry["features"]:
        arguments.extend(["--features", feature])

    p.section("Diagnostic kernel: " + entry["label"])
    p.run(arguments)

    kernel = _kernel_binary()
    _validate_kernel_isolation(entry, kernel)
    destination = iso_root / "boot" / "limine" / entry["kernel"]
    shutil.copy2(kernel, destination)

    p.section("Diagnostic ISO staging boundary")
    _validate_iso_staging(iso_root, _diagnostic_expected_paths(entry))

    p.section("Diagnostic ISO generation")
    _generate_iso_tree(xorriso, iso_root, iso)

    p.section("Diagnostic ISO validation")
    _validate_diagnostic_iso(xorriso, iso, entry)

    p.ok("Diagnostic test ISO created: " + entry["label"])
    return iso.resolve()


# The promotion command uses the same structural validator as the build.
validate_iso = _validate_iso


def _write_optional_report(path, label):
    """Write the accumulated log only when the caller requests a report path."""
    if path is None:
        return

    target = Path(path).expanduser()
    try:
        p.write_text_lf(target, p.log_text())
        p.info(label + " report: " + str(target))
    except OSError as error:
        p.warn("Could not write the " + label.lower() + " report: " + str(error))


def _write_json_file(path, data):
    """Write one JSON metadata file with stable two-space formatting and LF."""
    p.write_text_lf(path, json.dumps(data, indent=2, sort_keys=True) + "\n")


def _previous_manifest(current_manifest, previous_name):
    """Return the previous-testing manifest derived from the current one."""
    if not isinstance(current_manifest, dict):
        raise p.ToolError("The current testing manifest is not a JSON object.")
    previous = dict(current_manifest)
    previous["iso"] = previous_name
    return previous


def _rotate_previous_testing(output, old_digest, old_size):
    """Preserve the replaced testing ISO with matching checksum and manifest.

    The previous backup keeps the same source provenance as the current
    manifest and validation evidence, with only ``iso`` updated to the backup
    filename. Missing or mismatched current metadata is rejected before the
    current ISO is replaced so the previous record cannot silently drift.
    """
    p.require_file(output.manifest, "Current testing manifest")
    current_manifest = _promotion_read_json(
        output.manifest, "Current testing manifest"
    )
    _validate_candidate_manifest(current_manifest, old_digest, old_size)
    if not _checksum_record_matches(
        output.checksum, old_digest, output.iso.name
    ):
        raise p.ToolError(
            "The current testing checksum file is missing, malformed or does not match."
        )

    shutil.copy2(output.iso, output.previous)
    _verify_promotion_file(
        output.previous, old_digest, old_size, "Previous testing ISO"
    )

    previous_manifest = _previous_manifest(
        current_manifest, output.previous.name
    )
    _validate_candidate_manifest(
        previous_manifest,
        old_digest,
        old_size,
        iso_name=output.previous.name,
    )
    p.write_text_lf(
        output.previous_checksum,
        _checksum_record(old_digest, output.previous.name),
    )
    temporary_manifest = output_sibling(output.previous_manifest, ".building")
    try:
        _write_json_file(temporary_manifest, previous_manifest)
        os.replace(temporary_manifest, output.previous_manifest)
    finally:
        if temporary_manifest.exists():
            try:
                temporary_manifest.unlink()
            except OSError:
                pass

    if output.validation.is_file():
        try:
            evidence = _promotion_read_json(
                output.validation, "Current testing validation record"
            )
        except p.ToolError:
            evidence = None
        if (
            isinstance(evidence, dict)
            and evidence.get("sha256") == old_digest
            and evidence.get("size") == old_size
        ):
            previous_evidence = dict(evidence)
            previous_evidence["iso"] = str(output.previous.resolve())
            temporary_validation = output_sibling(
                output.previous_validation, ".building"
            )
            try:
                _write_json_file(temporary_validation, previous_evidence)
                os.replace(temporary_validation, output.previous_validation)
            finally:
                if temporary_validation.exists():
                    try:
                        temporary_validation.unlink()
                    except OSError:
                        pass
        elif output.previous_validation.exists():
            output.previous_validation.unlink()
    elif output.previous_validation.exists():
        output.previous_validation.unlink()


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova build",
        description=(
            "Check formatting, build the production kernel, generate the "
            "single-entry NOVA OS UEFI ISO with approved runtime assets, "
            "validate it and promote it to the build/testing/ candidate "
            "location. The known-good collection is never written."
        ),
    )
    parser.add_argument(
        "--report",
        metavar="PATH",
        help="write the build log to PATH (no report file is written by default)",
    )
    args = parser.parse_args(argv)
    report_path = Path(args.report) if args.report else None

    output = _Output()
    source_start = p.source_revision()
    p.clear_log()

    try:
        p.info("NOVA OS build")
        p.info("Mode: " + output.label + " (stored in build/testing/)")
        p.info("Host: " + p.host_description())
        p.info("Project: " + str(p.ROOT))

        cargo, rustup, xorriso = _tools()
        p.ok("cargo: " + str(cargo))
        p.ok("rustup: " + str(rustup))
        p.ok("xorriso: " + str(xorriso))

        p.section("Required project files")
        for relative in REQUIRED_FILES:
            p.require_file(p.ROOT / relative, relative)
            p.ok(relative)

        p.section("Rust target")
        targets = p.run(
            [rustup, "target", "list", "--installed"],
            capture=True,
            check=False,
        )
        if targets.returncode != 0:
            raise p.ToolError("Unable to inspect installed Rust targets.")
        installed = [line.strip() for line in (targets.stdout or "").splitlines()]
        if p.KERNEL_TARGET not in installed:
            raise p.ToolError(
                "Required target " + p.KERNEL_TARGET + " is not installed."
            )
        p.ok(p.KERNEL_TARGET)

        p.section("Rust formatting")
        formatting = p.run([cargo, "fmt", "--all", "--", "--check"], check=False)
        if formatting.returncode != 0:
            raise p.ToolError(
                "Rust formatting check failed. No new ISO was generated."
            )
        p.ok("Rust formatting")

        p.section("ISO staging")
        output.root.mkdir(parents=True, exist_ok=True)
        for stale in output.root.glob("nexe-staging-*"):
            if stale.is_dir():
                shutil.rmtree(stale, ignore_errors=True)
        devtools = _build_devtools(cargo, output)
        signing_key = _dev_signing_key()
        trust_spec = _dev_trust_spec()
        _stage_static(output.iso_root)

        p.section("Kernel compilation")
        previous_export = os.environ.get("NOVA_PAYLOAD_EXPORT_DIR")
        previous_signed = os.environ.pop("NOVA_SIGNED_NEXE_DIR", None)
        output.payload_export.mkdir(parents=True, exist_ok=True)
        os.environ["NOVA_PAYLOAD_EXPORT_DIR"] = str(output.payload_export)
        try:
            kernels = _build_kernels(cargo, output)
        finally:
            if previous_export is None:
                os.environ.pop("NOVA_PAYLOAD_EXPORT_DIR", None)
            else:
                os.environ["NOVA_PAYLOAD_EXPORT_DIR"] = previous_export
            if previous_signed is not None:
                os.environ["NOVA_SIGNED_NEXE_DIR"] = previous_signed

        nexe_artifacts = _build_nexe_artifacts(devtools, signing_key, output)

        p.section("Signed .nexe embedding kernel build")
        previous_signed = os.environ.get("NOVA_SIGNED_NEXE_DIR")
        previous_export_second = os.environ.pop("NOVA_PAYLOAD_EXPORT_DIR", None)
        os.environ["NOVA_SIGNED_NEXE_DIR"] = str(output.nexe_staging)
        try:
            kernels = _build_kernels(cargo, output)
        finally:
            if previous_export_second is not None:
                os.environ["NOVA_PAYLOAD_EXPORT_DIR"] = previous_export_second
            if previous_signed is None:
                os.environ.pop("NOVA_SIGNED_NEXE_DIR", None)
            else:
                os.environ["NOVA_SIGNED_NEXE_DIR"] = previous_signed
        for entry in p.BOOT_ENTRIES:
            staged_kernel = output.iso_root / "boot" / "limine" / entry["kernel"]
            _validate_signed_embedding(staged_kernel, output.nexe_staging)
        p.ok("Production kernel embeds the verified signed .nexe containers")

        p.section("ISO staging boundary")
        _validate_iso_staging(output.iso_root)

        p.section("ISO generation")
        _generate_iso(xorriso, output)

        p.section("ISO validation")
        _validate_iso(
            xorriso, output.building, nexe_artifacts, devtools, trust_spec
        )

        digest = p.sha256_file(output.building)
        source_end = p.source_revision()
        if source_start != source_end:
            raise p.ToolError(
                "The source revision changed during the build (start "
                + str(source_start)
                + ", end "
                + str(source_end)
                + "). No new ISO was promoted."
            )

        checksum = _checksum_record(digest, output.iso.name)
        manifest = _candidate_manifest(
            output, digest, source_start, source_end, kernels,
            cargo, rustup, xorriso, nexe_artifacts=nexe_artifacts,
        )

        # Prepare both metadata files before replacing the ISO so a write
        # error cannot leave a new candidate with stale metadata.
        p.write_text_lf(output.building_checksum, checksum)
        _write_json_file(output.building_manifest, manifest)

        p.section("Promote validated ISO")
        if output.iso.is_file():
            old_digest = p.sha256_file(output.iso)
            old_size = output.iso.stat().st_size
            _rotate_previous_testing(output, old_digest, old_size)
            p.info("[KEPT] Previous testing ISO: " + str(output.previous))
            p.info(
                "[KEPT] Previous testing metadata: "
                + str(output.previous_manifest)
            )

        os.replace(output.building, output.iso)

        if not output.iso.is_file():
            raise p.ToolError(
                "The validated ISO could not be promoted to the candidate "
                "location."
            )

        if p.sha256_file(output.iso) != digest:
            raise p.ToolError(
                "The candidate ISO does not match the validated temporary ISO."
            )

        try:
            os.replace(output.building_checksum, output.checksum)
            os.replace(output.building_manifest, output.manifest)
        except OSError as error:
            raise p.ToolError(
                "The candidate metadata could not be promoted: " + str(error)
            ) from error

        if p.VALIDATION_REPORT.exists():
            try:
                p.VALIDATION_REPORT.unlink()
            except OSError as error:
                raise p.ToolError(
                    "Could not remove stale boot-test evidence: " + str(error)
                ) from error

        p.ok("Testing candidate ISO created")
        p.info("Testing candidate ISO: " + str(output.iso))
        p.info("Size: " + str(output.iso.stat().st_size) + " bytes")
        p.info("SHA-256: " + digest)
        p.info("Checksum file: " + str(output.checksum))
        p.info("Manifest: " + str(output.manifest))
        p.info("")
        p.info("BUILD COMPLETED")
        return 0

    except p.ToolError as error:
        p.info("")
        p.info("BUILD FAILED")
        p.info(str(error))
        p.info("No new ISO was promoted. The previous candidate is unchanged.")
        return 1

    finally:
        for temporary in (
            output.building,
            output.building_checksum,
            output.building_manifest,
        ):
            if temporary.exists():
                try:
                    temporary.unlink()
                except OSError:
                    pass
        _write_optional_report(report_path, "Build")


def _promotion_read_json(path, label):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        raise p.ToolError(label + " is missing: " + str(path))
    except ValueError as error:
        raise p.ToolError(label + " is not valid JSON: " + str(error))


_SHA256_HEX = re.compile(r"^[0-9a-f]{64}$")


def _validate_manifest_runtime_assets(manifest):
    """Validate the exact runtime-asset list recorded in the manifest."""
    assets = manifest.get("runtime_assets")
    expected = p.ISO_RUNTIME_ASSETS
    if not isinstance(assets, list) or len(assets) != len(expected):
        raise p.ToolError(
            "The candidate manifest must list exactly "
            + str(len(expected))
            + " runtime assets."
        )

    seen = set()
    for asset in assets:
        if not isinstance(asset, dict):
            raise p.ToolError("A candidate manifest runtime asset is not an object.")
        path = asset.get("path")
        source = asset.get("source")
        if not isinstance(path, str) or path not in expected or path in seen:
            raise p.ToolError(
                "The candidate manifest has an unexpected runtime asset path."
            )
        if source != expected[path]:
            raise p.ToolError(
                "The candidate manifest runtime asset source does not match: "
                + path
            )
        digest = asset.get("sha256")
        if not isinstance(digest, str) or not _SHA256_HEX.fullmatch(digest):
            raise p.ToolError(
                "The candidate manifest runtime asset SHA-256 is malformed: " + path
            )
        size = asset.get("size")
        if isinstance(size, bool) or not isinstance(size, int) or size <= 0:
            raise p.ToolError(
                "The candidate manifest runtime asset size is invalid: " + path
            )
        seen.add(path)

    if seen != set(expected):
        raise p.ToolError(
            "The candidate manifest is missing required runtime assets."
        )


def _validate_manifest_nexe_artifacts(manifest):
    """Validate signed artifact records when present in a manifest."""
    if "nexe_artifacts" not in manifest:
        return
    artifacts = manifest.get("nexe_artifacts")
    expected = set(ISO_NEXE_FILES) | set(ISO_PACKAGE_FILES)
    if not isinstance(artifacts, list) or len(artifacts) != len(expected):
        raise p.ToolError(
            "The candidate manifest must list exactly "
            + str(len(expected))
            + " signed artifacts."
        )
    seen = set()
    for artifact in artifacts:
        if not isinstance(artifact, dict):
            raise p.ToolError("A candidate manifest signed artifact is not an object.")
        path = artifact.get("path")
        if not isinstance(path, str) or path not in expected or path in seen:
            raise p.ToolError(
                "The candidate manifest has an unexpected signed artifact path."
            )
        kind = artifact.get("kind")
        if (path.endswith(".nexe") and kind != "nexe") or (
            path.endswith(".npkg") and kind != "npkg"
        ):
            raise p.ToolError(
                "The candidate manifest signed artifact kind is invalid: " + path
            )
        for field in ("sha256", "payload_sha256", "app_nexe_sha256"):
            value = artifact.get(field)
            if value is not None and (
                not isinstance(value, str) or not _SHA256_HEX.fullmatch(value)
            ):
                raise p.ToolError(
                    "The candidate manifest signed artifact " + field
                    + " is malformed: " + path
                )
        size = artifact.get("size")
        if isinstance(size, bool) or not isinstance(size, int) or size <= 0:
            raise p.ToolError(
                "The candidate manifest signed artifact size is invalid: " + path
            )
        key_id = artifact.get("key_id")
        if isinstance(key_id, bool) or not isinstance(key_id, int) or key_id <= 0:
            raise p.ToolError(
                "The candidate manifest signed artifact key ID is invalid: " + path
            )
        if artifact.get("signed") is not True:
            raise p.ToolError(
                "The candidate manifest signed artifact is not marked signed: " + path
            )
        seen.add(path)
    if seen != expected:
        raise p.ToolError(
            "The candidate manifest is missing required signed artifacts."
        )
    by_path = {artifact["path"]: artifact for artifact in artifacts}
    for artifact in artifacts:
        if artifact["kind"] == "npkg":
            app = by_path.get(artifact.get("app_nexe_path"))
            if app is None or app.get("kind") != "nexe":
                raise p.ToolError(
                    "The candidate manifest package does not reference a listed executable: "
                    + artifact["path"]
                )
            if artifact.get("id") != app.get("id"):
                raise p.ToolError(
                    "The candidate manifest package id does not match its executable: "
                    + artifact["path"]
                )
            if artifact.get("app_nexe_sha256") != app.get("sha256"):
                raise p.ToolError(
                    "The candidate manifest package digest does not match its executable: "
                    + artifact["path"]
                )


def _validate_candidate_manifest(
    manifest, candidate_hash, candidate_size, iso_name=None
):
    """Validate the candidate manifest schema and its identity fields."""
    if not isinstance(manifest, dict):
        raise p.ToolError("The candidate manifest is not a JSON object.")
    if manifest.get("kind") != MANIFEST_KIND:
        raise p.ToolError("The candidate manifest has an unexpected kind.")
    expected_iso = p.CANDIDATE_ISO.name if iso_name is None else iso_name
    if manifest.get("iso") != expected_iso:
        raise p.ToolError("The candidate manifest names a different ISO file.")
    if manifest.get("sha256") != candidate_hash:
        raise p.ToolError("The candidate manifest hash does not match.")
    if (
        isinstance(manifest.get("size"), bool)
        or not isinstance(manifest.get("size"), int)
        or manifest.get("size") != candidate_size
    ):
        raise p.ToolError("The candidate manifest size does not match.")

    entries = manifest.get("entries")
    if not isinstance(entries, list) or len(entries) != len(p.BOOT_ENTRIES):
        raise p.ToolError(
            "The candidate manifest must list exactly "
            + str(len(p.BOOT_ENTRIES))
            + " kernel entries."
        )

    for entry, expected in zip(entries, p.BOOT_ENTRIES):
        if not isinstance(entry, dict):
            raise p.ToolError("A candidate manifest kernel entry is not an object.")
        if (
            entry.get("key") != expected["key"]
            or entry.get("kernel") != expected["kernel"]
            or entry.get("label") != expected["label"]
            or entry.get("features") != list(expected["features"])
        ):
            raise p.ToolError(
                "The candidate manifest kernel entry does not match: "
                + str(expected["key"])
            )
        digest = entry.get("sha256")
        if not isinstance(digest, str) or not _SHA256_HEX.fullmatch(digest):
            raise p.ToolError(
                "The candidate manifest kernel SHA-256 is malformed: "
                + str(expected["key"])
            )
        size = entry.get("size")
        if isinstance(size, bool) or not isinstance(size, int) or size <= 0:
            raise p.ToolError(
                "The candidate manifest kernel size is invalid: "
                + str(expected["key"])
            )

    _validate_manifest_runtime_assets(manifest)
    _validate_manifest_nexe_artifacts(manifest)

    for field in ("build", "toolchain"):
        if field in manifest and not isinstance(manifest[field], dict):
            raise p.ToolError(
                "The candidate manifest field '" + field + "' must be an object."
            )

    start = manifest.get("source_revision_start")
    end = manifest.get("source_revision_end")
    if start is not None or end is not None:
        if not isinstance(start, dict) or not isinstance(end, dict):
            raise p.ToolError(
                "The candidate manifest source revision range is incomplete."
            )
        for label, revision in (("start", start), ("end", end)):
            if revision.get("commit") != manifest.get("source_commit"):
                raise p.ToolError(
                    "The candidate manifest " + label + " commit does not match."
                )
            if revision.get("dirty") != manifest.get("source_dirty"):
                raise p.ToolError(
                    "The candidate manifest " + label + " dirty flag does not match."
                )
        if start != end:
            raise p.ToolError(
                "The candidate manifest recorded a source change during the build."
            )


_COMMIT_HEX = re.compile(r"^[0-9a-f]{40}$")


def _known_good_metadata_paths(iso_path):
    """Return the checksum and manifest paths beside a known-good ISO."""
    path = Path(iso_path)
    return path.with_name(path.name + ".sha256"), path.with_suffix(".json")


def _known_good_manifest(
    iso_name,
    role,
    digest,
    size,
    provenance,
    source_commit=None,
    source_dirty=None,
):
    """Create the provenance manifest for one known-good ISO version."""
    return {
        "kind": KNOWN_GOOD_MANIFEST_KIND,
        "iso": iso_name,
        "role": role,
        "sha256": digest,
        "size": size,
        "source_commit": source_commit,
        "source_dirty": source_dirty,
        "provenance": provenance,
    }


def _validate_known_good_manifest(
    manifest, iso_name, digest, size, role=None
):
    """Validate a known-good provenance manifest against the ISO identity."""
    if not isinstance(manifest, dict):
        raise p.ToolError("The known-good manifest is not a JSON object.")
    if manifest.get("kind") != KNOWN_GOOD_MANIFEST_KIND:
        raise p.ToolError("The known-good manifest has an unexpected kind.")
    if manifest.get("iso") != iso_name:
        raise p.ToolError("The known-good manifest names a different ISO file.")
    if manifest.get("sha256") != digest:
        raise p.ToolError("The known-good manifest hash does not match.")
    manifest_size = manifest.get("size")
    if (
        isinstance(manifest_size, bool)
        or not isinstance(manifest_size, int)
        or manifest_size != size
    ):
        raise p.ToolError("The known-good manifest size does not match.")
    manifest_role = manifest.get("role")
    if manifest_role not in ("current", "previous"):
        raise p.ToolError("The known-good manifest role is invalid.")
    if role is not None and manifest_role != role:
        raise p.ToolError("The known-good manifest role does not match.")
    source_commit = manifest.get("source_commit")
    if source_commit is not None and (
        not isinstance(source_commit, str)
        or not _COMMIT_HEX.fullmatch(source_commit)
    ):
        raise p.ToolError("The known-good manifest source commit is malformed.")
    source_dirty = manifest.get("source_dirty")
    if source_dirty is not None and not isinstance(source_dirty, bool):
        raise p.ToolError("The known-good manifest source dirty flag is invalid.")
    provenance = manifest.get("provenance")
    if not isinstance(provenance, str) or not provenance.strip():
        raise p.ToolError("The known-good manifest provenance is missing.")


def _write_known_good_metadata(iso_path, manifest, digest):
    """Write checksum and manifest beside one known-good ISO version."""
    path = Path(iso_path)
    checksum_path, manifest_path = _known_good_metadata_paths(path)
    p.write_text_lf(checksum_path, _checksum_record(digest, path.name))
    temporary_manifest = output_sibling(manifest_path, ".building")
    try:
        _write_json_file(temporary_manifest, manifest)
        os.replace(temporary_manifest, manifest_path)
    finally:
        if temporary_manifest.exists():
            try:
                temporary_manifest.unlink()
            except OSError:
                pass


def _restore_optional_file(path, data):
    """Restore one optional metadata file to bytes, or remove it when absent."""
    if data is None:
        if path.exists():
            path.unlink()
        return
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = output_sibling(path, ".restore")
    try:
        temporary.write_bytes(data)
        os.replace(temporary, path)
    finally:
        if temporary.exists():
            try:
                temporary.unlink()
            except OSError:
                pass


def _verify_promotion_file(path, expected_hash, expected_size, label):
    if not path.is_file():
        raise p.ToolError(label + " is missing: " + str(path))

    actual_hash = p.sha256_file(path)
    actual_size = path.stat().st_size

    if actual_hash != expected_hash:
        raise p.ToolError(
            label + " hash mismatch: expected " + expected_hash
            + ", got " + actual_hash
        )

    if actual_size != expected_size:
        raise p.ToolError(
            label + " size mismatch: expected " + str(expected_size)
            + ", got " + str(actual_size)
        )


def _promotion_backup_path(old_hash):
    fixed = p.KNOWN_GOOD_PREVIOUS_ISO

    if not fixed.exists():
        return fixed

    if p.sha256_file(fixed) == old_hash:
        return fixed

    # Never overwrite a different recoverable version. Keep a hash-named copy.
    return p.KNOWN_GOOD_DIR / (
        "nova-os-uefi-previous-" + old_hash[:12] + ".iso"
    )


def _restore_known_good(backup, old_hash, old_size):
    restore = p.TESTING / "nova-os-uefi-known-good-restore.iso"

    shutil.copy2(backup, restore)
    _verify_promotion_file(restore, old_hash, old_size, "Known-good restore copy")
    os.replace(restore, p.KNOWN_GOOD_ISO)
    _verify_promotion_file(
        p.KNOWN_GOOD_ISO,
        old_hash,
        old_size,
        "Restored known-good ISO",
    )


def promote_main(argv=None):
    """Promote only a structurally valid and fully boot-tested candidate."""
    parser = argparse.ArgumentParser(
        prog="nova promote-known-good",
        description=(
            "Promote the testing candidate only after all eight required "
            "boot tests and the full suite have passed."
        ),
    )
    parser.add_argument(
        "--report",
        metavar="PATH",
        help="write the promotion log to PATH (no report file is written by default)",
    )
    args = parser.parse_args(argv)
    p.clear_log()
    p.info("")
    p.info("NOVA OS known-good promotion")
    p.info("Host: " + p.host_description())

    try:
        return _promote_known_good()
    except p.ToolError as error:
        p.failed(str(error))
        return 1
    finally:
        _write_optional_report(Path(args.report) if args.report else None, "Promotion")


def _promote_known_good():
    candidate = p.CANDIDATE_ISO
    if not candidate.is_file():
        raise p.ToolError(
            "The testing candidate is missing: " + str(candidate)
        )

    candidate_hash = p.sha256_file(candidate)
    candidate_size = candidate.stat().st_size

    p.section("Candidate identity")
    p.ok("Candidate exists: " + str(candidate))
    p.info("SHA-256: " + candidate_hash)
    p.info("Size: " + str(candidate_size) + " bytes")

    if not _checksum_record_matches(p.CHECKSUM_FILE, candidate_hash, candidate.name):
        raise p.ToolError(
            "The candidate checksum file is missing, malformed or does not match."
        )
    p.ok("Candidate checksum record matches")

    manifest = _promotion_read_json(p.CANDIDATE_MANIFEST, "Candidate manifest")
    _validate_candidate_manifest(manifest, candidate_hash, candidate_size)
    p.ok("Candidate manifest matches the ISO and schema")

    current_commit, current_dirty = p.source_revision()
    if current_commit is None:
        raise p.ToolError(
            "Cannot verify the candidate source commit: Git metadata is unavailable."
        )
    if current_dirty:
        raise p.ToolError(
            "The working tree has uncommitted changes. Commit and rebuild before promotion."
        )

    evidence = _promotion_read_json(
        p.VALIDATION_REPORT, "Boot-test evidence"
    )
    if evidence.get("sha256") != candidate_hash:
        raise p.ToolError("The boot-test evidence belongs to a different ISO.")
    if evidence.get("size") != candidate_size:
        raise p.ToolError(
            "The boot-test evidence size belongs to a different ISO."
        )

    for label, data in (
        ("Candidate manifest", manifest),
        ("Boot-test evidence", evidence),
    ):
        if data.get("source_commit") != current_commit:
            raise p.ToolError(
                label + " source commit does not match clean HEAD."
            )
        if data.get("source_dirty") is not False:
            raise p.ToolError(
                label + " was produced from a dirty or unrecorded working tree."
            )
    p.ok("Candidate and evidence source commit match clean HEAD: " + current_commit)

    tests = evidence.get("tests")
    if not isinstance(tests, dict):
        raise p.ToolError("The boot-test evidence has no test results.")

    for name in REQUIRED_BOOT_TESTS:
        if tests.get(name) != "passed":
            raise p.ToolError("Required boot test did not pass: " + name)
    p.ok("All eight required boot tests passed for this ISO")

    xorriso = p.find_xorriso()
    if not xorriso:
        raise p.ToolError(
            "xorriso was not found. ISO structure cannot be checked."
        )

    p.section("Independent ISO validation")
    validate_iso(xorriso, candidate)
    p.ok("ISO structure, UEFI boot record and the single NOVA OS entry validated")

    p.section("Preserve current known-good")
    if not p.KNOWN_GOOD_ISO.is_file():
        raise p.ToolError(
            "The existing known-good ISO is missing: " + str(p.KNOWN_GOOD_ISO)
        )

    old_hash = p.sha256_file(p.KNOWN_GOOD_ISO)
    old_size = p.KNOWN_GOOD_ISO.stat().st_size
    p.info("Current known-good: " + str(p.KNOWN_GOOD_ISO))
    p.info("Current SHA-256: " + old_hash)
    p.info("Current size: " + str(old_size) + " bytes")

    if not _checksum_record_matches(
        p.KNOWN_GOOD_CHECKSUM_FILE, old_hash, p.KNOWN_GOOD_ISO.name
    ):
        raise p.ToolError(
            "The current known-good checksum file is missing, malformed or does not match."
        )
    p.ok("Current known-good checksum record matches")

    existing_manifest = None
    if p.KNOWN_GOOD_MANIFEST.is_file():
        existing_manifest = _promotion_read_json(
            p.KNOWN_GOOD_MANIFEST, "Current known-good manifest"
        )
        _validate_known_good_manifest(
            existing_manifest,
            p.KNOWN_GOOD_ISO.name,
            old_hash,
            old_size,
            role="current",
        )
        p.ok("Current known-good manifest matches the ISO and schema")
    else:
        p.warn(
            "Current known-good manifest is missing; the preserved previous "
            "manifest will record that provenance is unavailable."
        )

    backup = _promotion_backup_path(old_hash)

    if backup.exists():
        _verify_promotion_file(
            backup, old_hash, old_size, "Existing known-good backup"
        )
        p.ok(
            "Existing known-good backup is byte-for-byte valid: "
            + str(backup)
        )
    else:
        backup.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(p.KNOWN_GOOD_ISO, backup)
        _verify_promotion_file(backup, old_hash, old_size, "Known-good backup")
        p.ok("Known-good backup verified: " + str(backup))

    if existing_manifest is not None:
        backup_manifest = dict(existing_manifest)
        backup_manifest["iso"] = backup.name
        backup_manifest["role"] = "previous"
        backup_manifest["provenance"] = (
            "Preserved as the previous known-good ISO when a newer validated "
            "testing candidate was promoted. Source provenance is retained "
            "from the prior current known-good manifest."
        )
    else:
        backup_manifest = _known_good_manifest(
            backup.name,
            "previous",
            old_hash,
            old_size,
            "Preserved existing known-good ISO replaced during owner-approved "
            "promotion; original manifest, source commit and build provenance "
            "were not available locally.",
        )
    _validate_known_good_manifest(
        backup_manifest, backup.name, old_hash, old_size, role="previous"
    )
    _write_known_good_metadata(backup, backup_manifest, old_hash)
    p.ok("Previous known-good checksum and manifest written: " + str(backup))

    new_manifest = _known_good_manifest(
        p.KNOWN_GOOD_ISO.name,
        "current",
        candidate_hash,
        candidate_size,
        "Promoted from a validated testing candidate after all eight required "
        "boot tests and independent ISO validation passed.",
        source_commit=manifest.get("source_commit"),
        source_dirty=manifest.get("source_dirty"),
    )
    new_manifest["promoted_from"] = p.relative_posix(candidate)
    for field in (
        "entries",
        "runtime_assets",
        "nexe_artifacts",
        "build",
        "toolchain",
        "source_revision_start",
        "source_revision_end",
    ):
        if field in manifest:
            new_manifest[field] = manifest[field]
    _validate_known_good_manifest(
        new_manifest,
        p.KNOWN_GOOD_ISO.name,
        candidate_hash,
        candidate_size,
        role="current",
    )

    p.section("Stage validated candidate")
    old_checksum_bytes = (
        p.KNOWN_GOOD_CHECKSUM_FILE.read_bytes()
        if p.KNOWN_GOOD_CHECKSUM_FILE.is_file()
        else None
    )
    old_manifest_bytes = (
        p.KNOWN_GOOD_MANIFEST.read_bytes()
        if p.KNOWN_GOOD_MANIFEST.is_file()
        else None
    )
    building_files = (
        p.KNOWN_GOOD_BUILDING_ISO,
        p.KNOWN_GOOD_BUILDING_CHECKSUM,
        p.KNOWN_GOOD_BUILDING_MANIFEST,
    )
    for temporary in building_files:
        if temporary.exists():
            temporary.unlink()

    try:
        shutil.copy2(candidate, p.KNOWN_GOOD_BUILDING_ISO)
        _verify_promotion_file(
            p.KNOWN_GOOD_BUILDING_ISO,
            candidate_hash,
            candidate_size,
            "Staged known-good candidate",
        )
        p.write_text_lf(
            p.KNOWN_GOOD_BUILDING_CHECKSUM,
            _checksum_record(candidate_hash, p.KNOWN_GOOD_ISO.name),
        )
        _write_json_file(p.KNOWN_GOOD_BUILDING_MANIFEST, new_manifest)
        p.ok("Staged candidate matches the validated ISO")

        p.section("Replace known-good")
        os.replace(p.KNOWN_GOOD_BUILDING_ISO, p.KNOWN_GOOD_ISO)

        try:
            _verify_promotion_file(
                p.KNOWN_GOOD_ISO,
                candidate_hash,
                candidate_size,
                "Promoted known-good ISO",
            )

            os.replace(
                p.KNOWN_GOOD_BUILDING_CHECKSUM,
                p.KNOWN_GOOD_CHECKSUM_FILE,
            )
            os.replace(
                p.KNOWN_GOOD_BUILDING_MANIFEST,
                p.KNOWN_GOOD_MANIFEST,
            )
            if not _checksum_record_matches(
                p.KNOWN_GOOD_CHECKSUM_FILE,
                candidate_hash,
                p.KNOWN_GOOD_ISO.name,
            ):
                raise p.ToolError(
                    "Promoted known-good checksum verification failed."
                )
            promoted_manifest = _promotion_read_json(
                p.KNOWN_GOOD_MANIFEST, "Promoted known-good manifest"
            )
            _validate_known_good_manifest(
                promoted_manifest,
                p.KNOWN_GOOD_ISO.name,
                candidate_hash,
                candidate_size,
                role="current",
            )
            p.ok("Promoted known-good checksum and manifest written")

            _verify_promotion_file(
                backup,
                old_hash,
                old_size,
                "Preserved previous known-good",
            )
            backup_checksum, backup_manifest = _known_good_metadata_paths(
                backup
            )
            if not _checksum_record_matches(
                backup_checksum, old_hash, backup.name
            ):
                raise p.ToolError(
                    "Previous known-good checksum verification failed."
                )
            preserved_manifest = _promotion_read_json(
                backup_manifest, "Previous known-good manifest"
            )
            _validate_known_good_manifest(
                preserved_manifest,
                backup.name,
                old_hash,
                old_size,
                role="previous",
            )
            p.ok("Previous known-good checksum and manifest remain valid")
        except Exception as error:
            _restore_known_good(backup, old_hash, old_size)
            try:
                _restore_optional_file(
                    p.KNOWN_GOOD_CHECKSUM_FILE, old_checksum_bytes
                )
                _restore_optional_file(
                    p.KNOWN_GOOD_MANIFEST, old_manifest_bytes
                )
            except OSError:
                p.warn("Could not restore all known-good metadata files.")
            p.failed(
                "Promotion verification failed. The previous known-good was restored."
            )
            raise p.ToolError(
                "Known-good promotion failed after replacement: " + str(error)
            ) from error
    finally:
        for temporary in building_files:
            if temporary.exists():
                try:
                    temporary.unlink()
                except OSError:
                    pass

    _verify_promotion_file(
        backup, old_hash, old_size, "Preserved previous known-good"
    )
    _verify_promotion_file(
        p.KNOWN_GOOD_ISO,
        candidate_hash,
        candidate_size,
        "Final known-good ISO",
    )
    p.ok("Previous known-good remains recoverable: " + str(backup))
    p.ok("Final known-good ISO matches the validated candidate")

    p.info("")
    p.info("KNOWN-GOOD PROMOTION PASSED")
    p.info("Known-good ISO: " + str(p.KNOWN_GOOD_ISO))
    p.info("Known-good SHA-256: " + candidate_hash)
    p.info("Known-good manifest: " + str(p.KNOWN_GOOD_MANIFEST))
    p.info("Previous version: " + str(backup))
    p.info("Previous SHA-256: " + old_hash)
    p.info("Required tests: " + ", ".join(REQUIRED_BOOT_TESTS))
    p.info("Driver test: " + str(tests.get("driver")))
    p.info("DMA test: " + str(tests.get("dma")))
    return 0
