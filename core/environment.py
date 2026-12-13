"""Check the host tools, Rust components, payloads and source files."""

from __future__ import annotations

import argparse
import subprocess

import project as p

PAYLOADS = [
    "boot/limine/limine.conf",
    "tools/limine/BOOTX64.EFI",
    "tools/limine/limine-uefi-cd.bin",
    "tools/ovmf/x64/code.fd",
    "tools/ovmf/x64/vars.fd",
]

SOURCES = [
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "rustfmt.toml",
    ".cargo/config.toml",
    "kernel/Cargo.toml",
    "kernel/linker.ld",
    "documentation/development/LINKER-SCRIPT.md",
    "kernel/src/main.rs",
    "kernel/src/lib.rs",
    "crates/boot-protocol/Cargo.toml",
    "scripts/unix/nova.sh",
    "scripts/windows/nova.ps1",
    "core/cli.py",
]


def _install_hint(package):
    """Return host-specific package guidance for one missing tool."""
    if p.IS_WINDOWS:
        if package == "xorriso":
            return (
                "On Windows, MSYS2 provides it: "
                "C:\\msys64\\usr\\bin\\pacman.exe -S xorriso"
            )
        return "Install the QEMU project build and add qemu-system-x86_64 to PATH."

    if p.IS_MACOS:
        return "On macOS: brew install " + package

    if p.IS_FREEBSD:
        return "On FreeBSD: pkg install " + package

    return "On Debian or Ubuntu: sudo apt install " + (
        "xorriso" if package == "xorriso" else "qemu-system-x86"
    )


def _lines(completed):
    output = completed.stdout or ""
    return [line.strip() for line in output.splitlines() if line.strip()]


def _msys2_registers(package):
    """Return True when the MSYS2 package database lists the package.

    A package stays registered after its files are deleted, so a missing
    executable does not prove that the package was never installed. The
    answer changes the repair advice. This runs only when the tool is
    missing, and it changes nothing.
    """
    pacman = p.find_tool("pacman", ("C:/msys64/usr/bin/pacman.exe",))

    if not pacman:
        return False

    try:
        completed = subprocess.run(
            [str(pacman), "-Q", package],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    except OSError:
        return False

    return completed.returncode == 0


def _missing_xorriso_message():
    """Explain a missing xorriso, including a damaged MSYS2 package."""
    # Only MSYS2 reports a damaged package this way. Another host's pacman
    # must not be described as MSYS2.
    if p.IS_WINDOWS and _msys2_registers("xorriso"):
        return (
            "xorriso was not found. MSYS2 still registers the package as "
            "installed, so its files are missing or damaged. In an MSYS2 "
            "shell, run: pacman -S xorriso"
        )

    return "xorriso was not found. " + _install_hint("xorriso")


def _probe_tool(path, problems):
    """Confirm that a found tool starts and reports its version.

    A file can exist and still fail to start, for example when a library is
    missing. Existence alone does not prove that the tool is usable.
    """
    try:
        completed = subprocess.run(
            [str(path), "--version"],
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
        )
    except OSError as error:
        problems.append(
            "Found " + str(path) + " but it did not start: " + str(error)
        )
        return

    if completed.returncode != 0:
        problems.append(
            "Found "
            + str(path)
            + " but it did not start correctly (exit code "
            + str(completed.returncode)
            + ")."
        )
        return

    for line in (completed.stdout or "").splitlines():
        if line.strip():
            p.info("        " + line.strip())
            break


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova env",
        description=(
            "Check the host tools, Rust components, firmware payloads and "
            "source files that the NOVA build needs. This command changes "
            "nothing."
        ),
    )
    parser.parse_args(argv)

    problems = []
    warnings = []

    p.info("")
    p.info("NOVA OS environment check")
    p.info("Host: " + p.host_description())
    p.info("Project: " + str(p.ROOT))

    p.section("Rust toolchain")
    cargo = p.find_tool("cargo")
    rustc = p.find_tool("rustc")
    rustup = p.find_tool("rustup")

    for name, path in (("cargo", cargo), ("rustc", rustc), ("rustup", rustup)):
        if path:
            p.ok(name + ": " + str(path))
        else:
            problems.append(name + " was not found. Install the Rust toolchain.")

    if cargo:
        p.run([cargo, "--version"], capture=True, check=False)

    if rustup:
        targets = p.run(
            [rustup, "target", "list", "--installed"], capture=True, check=False
        )
        if targets.returncode != 0:
            problems.append("Unable to list installed Rust targets.")
        elif p.KERNEL_TARGET not in _lines(targets):
            problems.append(
                "Rust target "
                + p.KERNEL_TARGET
                + " is not installed. Run: rustup target add "
                + p.KERNEL_TARGET
            )
        else:
            p.ok("Rust target " + p.KERNEL_TARGET)

        components = p.run(
            [rustup, "component", "list", "--installed"],
            capture=True,
            check=False,
        )
        names = [line.split()[0] for line in _lines(components) if line.split()]

        if any(name.startswith("rustfmt") for name in names):
            p.ok("rustfmt component")
        else:
            problems.append("The rustfmt component is not installed.")

        if any(name.startswith("clippy") for name in names):
            p.ok("clippy component")
        else:
            warnings.append("The clippy component is not installed.")

    p.section("ISO and virtual machine tools")
    xorriso = p.find_xorriso()
    if xorriso:
        p.ok("xorriso: " + str(xorriso))
        _probe_tool(xorriso, problems)
    else:
        problems.append(_missing_xorriso_message())

    qemu = p.find_qemu()
    if qemu:
        p.ok("qemu-system-x86_64: " + str(qemu))
        _probe_tool(qemu, problems)
    else:
        problems.append(
            "qemu-system-x86_64 was not found. Install QEMU. "
            + _install_hint("qemu")
        )

    p.section("Boot payloads and firmware")
    for relative in PAYLOADS:
        path = p.ROOT / relative
        if path.is_file():
            p.ok(relative + " (" + str(path.stat().st_size) + " bytes)")
        else:
            problems.append("Required boot payload is missing: " + relative)

    p.section("Project structure")
    for relative in SOURCES:
        path = p.ROOT / relative
        if path.is_file():
            p.ok(relative)
        else:
            problems.append("Required project file is missing: " + relative)

    p.info("")
    if not problems:
        p.info("ENVIRONMENT CHECK PASSED")
        if warnings:
            p.info("Warnings: " + str(len(warnings)))
        return 0

    p.failed("ENVIRONMENT CHECK FAILED")
    for problem in problems:
        p.failed(" - " + problem)
    for warning in warnings:
        p.warn(warning)
    return 1
