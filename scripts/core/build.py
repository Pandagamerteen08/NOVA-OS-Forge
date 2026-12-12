"""Build the NOVA kernel and a validated UEFI ISO candidate."""

from __future__ import annotations

import argparse
import datetime
import os
import shutil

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


def _timestamp():
    return datetime.datetime.now().strftime("%Y%m%d-%H%M%S")


class _Output:
    """Output locations for one build mode."""

    def __init__(self, mode):
        if mode == "exception":
            self.label = "controlled exception test"
            self.root = p.EXCEPTION_DIR
            self.iso_root = p.EXCEPTION_ISO_ROOT
            self.iso = p.EXCEPTION_ISO
            self.previous = p.EXCEPTION_PREVIOUS_ISO
            self.building = p.EXCEPTION_BUILDING_ISO
            self.checksum = p.EXCEPTION_CHECKSUM_FILE
            self.features = ["--features", "exception-test"]
        elif mode == "page-fault":
            self.label = "controlled page-fault test"
            self.root = p.PAGE_FAULT_DIR
            self.iso_root = p.PAGE_FAULT_ISO_ROOT
            self.iso = p.PAGE_FAULT_ISO
            self.previous = p.PAGE_FAULT_PREVIOUS_ISO
            self.building = p.PAGE_FAULT_BUILDING_ISO
            self.checksum = p.PAGE_FAULT_CHECKSUM_FILE
            self.features = ["--features", "page-fault-test"]
        else:
            self.label = "normal"
            self.root = p.CANDIDATE
            self.iso_root = p.ISO_ROOT
            self.iso = p.CANDIDATE_ISO
            self.previous = p.PREVIOUS_ISO
            self.building = p.BUILDING_ISO
            self.checksum = p.CHECKSUM_FILE
            self.features = []

    def as_arguments(self):
        return [p.relative_posix(item) for item in (self.building, self.iso_root)]


def _tools():
    """Find the host tools the build needs, before any compile work starts.

    A missing tool stops the build with the tool name and every location that
    was searched, so the failing stage and the missing dependency are both
    identifiable from the message alone.
    """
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


def _stage_iso(kernel, iso_root):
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
    shutil.copy2(kernel, iso_root / "boot" / "limine" / "nova-kernel")

    p.ok("ISO staging files prepared")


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


def _validate_iso(xorriso, output):
    iso = output.building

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

    iso_argument = p.relative_posix(iso)

    listing = p.run(
        [xorriso, "-indev", iso_argument, "-ls", "/boot/limine"],
        capture=True,
        check=False,
    )

    if listing.returncode != 0:
        raise p.ToolError("Unable to list the ISO contents.")

    if "nova-kernel" not in (listing.stdout or ""):
        raise p.ToolError(
            "The generated ISO does not contain boot/limine/nova-kernel."
        )

    p.ok("Kernel present in ISO")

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


def _write_report(stamp):
    try:
        p.HISTORY.mkdir(parents=True, exist_ok=True)
        report = p.HISTORY / ("build-" + stamp + ".txt")
        p.write_text(report, p.log_text())
        shutil.copyfile(report, p.LATEST_BUILD_REPORT)
        p.info("Report: " + str(report))
    except OSError as error:
        p.warn("Could not write the build report: " + str(error))


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova build",
        description=(
            "Check formatting, build the freestanding kernel, generate a UEFI "
            "ISO, validate it and promote it to the candidate location."
        ),
    )
    parser.add_argument(
        "--exception-test",
        action="store_true",
        help=(
            "build the controlled CPU exception test ISO. It is written to "
            "build/exception-test/ and never replaces the normal candidate"
        ),
    )
    parser.add_argument(
        "--page-fault-test",
        action="store_true",
        help=(
            "build the controlled page-fault test ISO. It is written to "
            "build/page-fault-test/ and never replaces the normal candidate"
        ),
    )
    args = parser.parse_args(argv)

    if args.exception_test and args.page_fault_test:
        parser.error("choose only one test build")

    if args.page_fault_test:
        mode = "page-fault"
    elif args.exception_test:
        mode = "exception"
    else:
        mode = "normal"

    stamp = _timestamp()
    output = _Output(mode)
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

        p.section("Kernel compilation")
        p.run(
            [cargo, "build", "-p", "nova-kernel", "--target", p.KERNEL_TARGET]
            + output.features
        )
        kernel = _kernel_binary()
        p.ok("Kernel compilation")
        p.info("Kernel: " + str(kernel))
        p.info("Kernel size: " + str(kernel.stat().st_size) + " bytes")

        p.section("ISO staging")
        output.root.mkdir(parents=True, exist_ok=True)
        _stage_iso(kernel, output.iso_root)

        p.section("ISO generation")
        _generate_iso(xorriso, output)

        p.section("ISO validation")
        _validate_iso(xorriso, output)

        digest = p.sha256_file(output.building)

        p.section("Promote validated ISO")
        if output.iso.is_file():
            shutil.copy2(output.iso, output.previous)
            p.info("[KEPT] Previous candidate: " + str(output.previous))

        os.replace(output.building, output.iso)

        if not output.iso.is_file():
            raise p.ToolError(
                "The validated ISO could not be promoted to the candidate "
                "location."
            )

        checksum = digest + "  " + output.iso.name + "\n"
        p.write_text(output.checksum, checksum)

        p.ok("Candidate ISO created")
        p.info("Candidate ISO: " + str(output.iso))
        p.info("Size: " + str(output.iso.stat().st_size) + " bytes")
        p.info("SHA-256: " + digest)
        p.info("Checksum file: " + str(output.checksum))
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
        if output.building.exists():
            try:
                output.building.unlink()
            except OSError:
                pass
        _write_report(stamp)
