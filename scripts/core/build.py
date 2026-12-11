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


def _tools():
    cargo = p.find_tool("cargo")
    rustup = p.find_tool("rustup")
    xorriso = p.find_xorriso()

    missing = []
    for name, path in (("cargo", cargo), ("rustup", rustup), ("xorriso", xorriso)):
        if not path:
            missing.append(name)

    if missing:
        raise p.ToolError(
            "Required tools were not found: "
            + ", ".join(missing)
            + ". Run 'nova env' for details."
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


def _stage_iso(kernel):
    if p.ISO_ROOT.exists():
        shutil.rmtree(p.ISO_ROOT)

    (p.ISO_ROOT / "EFI" / "BOOT").mkdir(parents=True, exist_ok=True)
    (p.ISO_ROOT / "boot" / "limine").mkdir(parents=True, exist_ok=True)

    shutil.copy2(p.LIMINE_BOOT, p.ISO_ROOT / "EFI" / "BOOT" / "BOOTX64.EFI")
    shutil.copy2(p.LIMINE_CD, p.ISO_ROOT / "boot" / "limine-uefi-cd.bin")
    shutil.copy2(
        p.LIMINE_CONF,
        p.ISO_ROOT / "boot" / "limine" / "limine.conf",
    )
    shutil.copy2(kernel, p.ISO_ROOT / "boot" / "limine" / "nova-kernel")

    p.ok("ISO staging files prepared")


def _generate_iso(xorriso):
    if p.BUILDING_ISO.exists():
        p.BUILDING_ISO.unlink()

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
        p.relative_posix(p.BUILDING_ISO),
        p.relative_posix(p.ISO_ROOT),
    ]

    p.run(arguments)

    if not p.BUILDING_ISO.is_file():
        raise p.ToolError(
            "xorriso reported success, but the temporary ISO was not created."
        )


def _validate_iso(xorriso):
    iso = p.BUILDING_ISO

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

    output = el_torito.stdout or ""

    if "El Torito boot img" not in output:
        raise p.ToolError("The generated ISO has no El Torito boot image.")

    if "UEFI" not in output:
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
    parser.parse_args(argv)

    stamp = _timestamp()
    p.clear_log()

    try:
        p.info("NOVA OS build")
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
        p.run([cargo, "build", "-p", "nova-kernel", "--target", p.KERNEL_TARGET])
        kernel = _kernel_binary()
        p.ok("Kernel compilation")
        p.info("Kernel: " + str(kernel))
        p.info("Kernel size: " + str(kernel.stat().st_size) + " bytes")

        p.section("ISO staging")
        p.CANDIDATE.mkdir(parents=True, exist_ok=True)
        _stage_iso(kernel)

        p.section("ISO generation")
        _generate_iso(xorriso)

        p.section("ISO validation")
        _validate_iso(xorriso)

        digest = p.sha256_file(p.BUILDING_ISO)

        p.section("Promote validated ISO")
        if p.CANDIDATE_ISO.is_file():
            shutil.copy2(p.CANDIDATE_ISO, p.PREVIOUS_ISO)
            p.info("[KEPT] Previous candidate: " + str(p.PREVIOUS_ISO))

        os.replace(p.BUILDING_ISO, p.CANDIDATE_ISO)

        if not p.CANDIDATE_ISO.is_file():
            raise p.ToolError(
                "The validated ISO could not be promoted to the candidate "
                "location."
            )

        checksum = digest + "  nova-os-uefi-candidate.iso\n"
        p.write_text(p.CHECKSUM_FILE, checksum)

        p.ok("Candidate ISO created")
        p.info("Candidate ISO: " + str(p.CANDIDATE_ISO))
        p.info("Size: " + str(p.CANDIDATE_ISO.stat().st_size) + " bytes")
        p.info("SHA-256: " + digest)
        p.info("Checksum file: " + str(p.CHECKSUM_FILE))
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
        if p.BUILDING_ISO.exists():
            try:
                p.BUILDING_ISO.unlink()
            except OSError:
                pass
        _write_report(stamp)
