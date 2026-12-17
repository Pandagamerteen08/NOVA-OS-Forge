"""Build one consolidated NOVA UEFI test ISO.

The ISO contains four independently compiled kernels and one Limine menu.
It is written to build/candidate/ only. The build never writes known-good.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import platform
import re
import shutil
import tempfile
from pathlib import Path

import project as p

REQUIRED_FILES = [
    "Cargo.toml",
    "Cargo.lock",
    "kernel/Cargo.toml",
    "kernel/linker.ld",
    "kernel/src/main.rs",
    "boot/limine/limine.conf",
    "tools/limine/BOOTX64.EFI",
    "tools/limine/limine-uefi-cd.bin",
]

MINIMUM_ISO_SIZE = 34816

# Exact files that may enter the ISO staging tree. Documentation, branding and
# badge assets are deliberately absent. A future OS asset must be added here
# on purpose; a broad exclusion cannot hide it.
ISO_STATIC_FILES = {
    "EFI/BOOT/BOOTX64.EFI",
    "boot/limine-uefi-cd.bin",
    "boot/limine/limine.conf",
}
ISO_GENERATED_FILES = {"boot.catalog"}

NORMAL_FORBIDDEN_MARKERS = (
    b"[ATA]",
    b"[GPT]",
    b"[PARTITION]",
    b"[FAT]",
    b"[STORAGE] Generic read-only block reader active: ",
    b"[TEST] Controlled CPU exception test build.",
    b"[TEST] Controlled page-fault test build.",
    b"[TEST] Triggering invalid opcode (UD2).",
    b"[TEST] Triggering page fault at ",
    b"[TEST] IST 1 stack check: PASS",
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


def _candidate_manifest(
    output, digest, source_start, source_end, kernels, cargo, rustup, xorriso
):
    """Build the candidate manifest before the new ISO is promoted."""
    return {
        "kind": "consolidated-test-iso",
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
        "entries": [kernels[entry["key"]] for entry in p.BOOT_ENTRIES],
    }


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
    """Output locations for the one consolidated build."""

    def __init__(self):
        self.label = "consolidated four-entry test"
        self.root = p.CANDIDATE
        self.iso_root = p.ISO_ROOT
        self.iso = p.CANDIDATE_ISO
        self.previous = p.PREVIOUS_ISO
        self.building = p.BUILDING_ISO
        self.checksum = p.CHECKSUM_FILE
        self.manifest = p.CANDIDATE_MANIFEST
        self.building_checksum = output_sibling(self.checksum, ".building")
        self.building_manifest = output_sibling(self.manifest, ".building")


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
    paths = set(ISO_STATIC_FILES)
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


def _validate_iso_staging(iso_root):
    """Reject any staged file that is not part of the boot image.

    This is the packaging boundary. It runs after the four kernels are staged
    and before xorriso reads the tree. The allowlist is exact, so assets,
    documentation and badges cannot enter the ISO unless a future change adds
    them here on purpose.
    """
    allowed = _expected_iso_paths()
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

    p.ok("ISO staging contains only boot and kernel files")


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

    p.ok("ISO staging files prepared")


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
    }[key]
    forbidden = {
        "exception": (
            b"[TEST] Controlled page-fault test build.",
            b"[ATA] Primary master probe started.",
            b"[STORAGE] Generic read-only block reader active: ",
            b"[PARTITION]",
            b"[FAT]",
        ),
        "page_fault": (
            b"[TEST] Controlled CPU exception test build.",
            b"[ATA] Primary master probe started.",
            b"[STORAGE] Generic read-only block reader active: ",
            b"[PARTITION]",
            b"[FAT]",
        ),
        "block": (
            b"[TEST] Controlled CPU exception test build.",
            b"[TEST] Controlled page-fault test build.",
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


def _generate_iso(xorriso, output):
    if output.building.exists():
        output.building.unlink()

    arguments = [
        xorriso,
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
        "-o",
        p.relative_posix(output.building),
        p.relative_posix(output.iso_root),
    ]

    p.run(arguments)

    if not output.building.is_file():
        raise p.ToolError(
            "xorriso reported success, but the temporary ISO was not created."
        )


def _iso_files(xorriso, iso):
    """Return the regular-file paths that xorriso sees in one ISO."""
    listing = p.run(
        [
            xorriso,
            "-indev",
            p.relative_posix(iso),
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


def _validate_iso_files(xorriso, iso):
    """Verify that the ISO contains only boot, kernel and catalogue files."""
    files = _iso_files(xorriso, iso)
    expected = _expected_iso_paths()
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

    p.ok("ISO contains only boot, kernel and boot-catalogue files")


def _validate_iso(xorriso, iso):
    """Validate an ISO image and its consolidated menu."""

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

    _validate_iso_files(xorriso, iso)

    iso_argument = p.relative_posix(iso)

    listing = p.run(
        [xorriso, "-indev", iso_argument, "-ls", "/boot/limine"],
        capture=True,
        check=False,
    )

    if listing.returncode != 0:
        raise p.ToolError("Unable to list the ISO contents.")

    listing_text = listing.stdout or ""
    for entry in p.BOOT_ENTRIES:
        if entry["kernel"] not in listing_text:
            raise p.ToolError(
                "The generated ISO does not contain boot/limine/"
                + entry["kernel"]
            )

    if "limine.conf" not in listing_text:
        raise p.ToolError("The generated ISO has no Limine configuration.")

    p.ok("All four kernel binaries are present in the ISO")

    config_text = p.LIMINE_CONF.read_text(encoding="utf-8")
    for entry in p.BOOT_ENTRIES:
        expected = "boot():/boot/limine/" + entry["kernel"]
        if expected not in config_text:
            raise p.ToolError(
                "The Limine configuration does not point at " + entry["kernel"]
            )

    extracted_text = ""
    with tempfile.TemporaryDirectory(prefix="nova-iso-config-") as temporary:
        extracted = p.run(
            [
                xorriso,
                "-osirrox",
                "on",
                "-indev",
                Path(iso).resolve().as_posix(),
                "-extract",
                "/boot/limine/limine.conf",
                "limine.conf",
            ],
            cwd=temporary,
            capture=True,
            check=False,
        )

        if extracted.returncode != 0:
            raise p.ToolError("Unable to extract limine.conf from the ISO.")

        extracted_path = Path(temporary) / "limine.conf"
        if not extracted_path.is_file():
            raise p.ToolError("The extracted Limine configuration is missing.")

        extracted_text = extracted_path.read_text(encoding="utf-8")

    for entry in p.BOOT_ENTRIES:
        if entry["label"] not in extracted_text:
            raise p.ToolError(
                "The ISO Limine menu is missing entry: " + entry["label"]
            )
        expected = "boot():/boot/limine/" + entry["kernel"]
        if expected not in extracted_text:
            raise p.ToolError(
                "The ISO Limine menu does not point at " + entry["kernel"]
            )

    p.ok("ISO Limine menu has four entries and correct kernel paths")

    el_torito = p.run(
        [xorriso, "-indev", iso_argument, "-report_el_torito", "plain"],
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


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova build",
        description=(
            "Check formatting, build four isolated kernels, generate one "
            "consolidated UEFI ISO, validate it and promote it to the "
            "candidate location. The known-good ISO is never written."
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
        p.info("Mode: " + output.label)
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
        _stage_static(output.iso_root)

        p.section("Kernel compilation")
        kernels = _build_kernels(cargo, output)

        p.section("ISO staging boundary")
        _validate_iso_staging(output.iso_root)

        p.section("ISO generation")
        _generate_iso(xorriso, output)

        p.section("ISO validation")
        _validate_iso(xorriso, output.building)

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
            cargo, rustup, xorriso,
        )

        # Prepare both metadata files before replacing the ISO so a write
        # error cannot leave a new candidate with stale metadata.
        p.write_text_lf(output.building_checksum, checksum)
        p.write_text_lf(
            output.building_manifest,
            json.dumps(manifest, indent=2, sort_keys=True) + "\n",
        )

        p.section("Promote validated ISO")
        if output.iso.is_file():
            old_digest = p.sha256_file(output.iso)
            shutil.copy2(output.iso, output.previous)
            if p.sha256_file(output.previous) != old_digest:
                raise p.ToolError(
                    "The previous candidate backup does not match the original."
                )
            p.info("[KEPT] Previous candidate: " + str(output.previous))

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

        p.ok("Consolidated ISO created")
        p.info("Candidate ISO: " + str(output.iso))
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


def _validate_candidate_manifest(manifest, candidate_hash, candidate_size):
    """Validate the candidate manifest schema and its identity fields."""
    if not isinstance(manifest, dict):
        raise p.ToolError("The candidate manifest is not a JSON object.")
    if manifest.get("kind") != "consolidated-test-iso":
        raise p.ToolError("The candidate manifest has an unexpected kind.")
    if manifest.get("iso") != p.CANDIDATE_ISO.name:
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
    restore = p.CANDIDATE / "nova-os-uefi-known-good-restore.iso"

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
            "Promote the consolidated candidate only after all six required "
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
            "The consolidated candidate is missing: " + str(candidate)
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

    for name in ("normal", "exception", "page_fault", "block", "driver", "dma"):
        if tests.get(name) != "passed":
            raise p.ToolError("Required boot test did not pass: " + name)
    p.ok("All six required boot tests passed for this ISO")

    xorriso = p.find_xorriso()
    if not xorriso:
        raise p.ToolError(
            "xorriso was not found. ISO structure cannot be checked."
        )

    p.section("Independent ISO validation")
    validate_iso(xorriso, candidate)
    p.ok("ISO structure, UEFI boot record and four menu entries validated")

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

    p.section("Stage validated candidate")
    if p.KNOWN_GOOD_BUILDING_ISO.exists():
        p.KNOWN_GOOD_BUILDING_ISO.unlink()

    shutil.copy2(candidate, p.KNOWN_GOOD_BUILDING_ISO)
    _verify_promotion_file(
        p.KNOWN_GOOD_BUILDING_ISO,
        candidate_hash,
        candidate_size,
        "Staged known-good candidate",
    )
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

        checksum_text = _checksum_record(candidate_hash, p.KNOWN_GOOD_ISO.name)
        p.write_text_lf(p.KNOWN_GOOD_BUILDING_CHECKSUM, checksum_text)
        os.replace(
            p.KNOWN_GOOD_BUILDING_CHECKSUM,
            p.KNOWN_GOOD_CHECKSUM_FILE,
        )
        p.ok("Promoted known-good checksum written")
    except Exception as error:
        _restore_known_good(backup, old_hash, old_size)
        p.failed("Promotion verification failed. The previous known-good was restored.")
        raise p.ToolError(
            "Known-good promotion failed after replacement: " + str(error)
        ) from error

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
    p.info("Previous version: " + str(backup))
    p.info("Previous SHA-256: " + old_hash)
    p.info("Required tests: normal, exception, page_fault, block, driver, dma")
    p.info("Driver test: " + str(tests.get("driver")))
    p.info("DMA test: " + str(tests.get("dma")))
    return 0
