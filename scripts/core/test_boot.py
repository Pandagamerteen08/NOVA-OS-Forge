"""Boot a NOVA ISO under OVMF and check the kernel serial markers."""

from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

import project as p

MARKER_MANIFEST = p.ROOT / "scripts" / "core" / "boot_markers.json"
MARKER_SECTIONS = ("normal", "exception", "page_fault", "driver", "dma", "block")


def load_markers():
    """Read the shared serial-marker manifest.

    ``scripts/Test-NOVA.ps1`` reads the same file. Two hand-kept lists drifted
    once and the Windows boot jobs demanded markers the kernel no longer
    prints, so the manifest is now the only place a marker is written.
    """
    try:
        data = json.loads(MARKER_MANIFEST.read_text(encoding="utf-8"))
    except FileNotFoundError:
        raise p.ToolError("The boot marker manifest is missing: " + str(MARKER_MANIFEST))
    except ValueError as error:
        raise p.ToolError(
            "The boot marker manifest is not valid JSON: " + str(error)
        )

    sections = {}

    for name in MARKER_SECTIONS:
        entries = data.get(name)

        if not isinstance(entries, list) or not entries:
            raise p.ToolError(
                "boot_markers.json has no non-empty '" + name + "' list."
            )

        pairs = []

        for entry in entries:
            text = entry.get("text") if isinstance(entry, dict) else None
            label = entry.get("description") if isinstance(entry, dict) else None

            if not isinstance(text, str) or not text:
                raise p.ToolError(
                    "boot_markers.json entry without text in '" + name + "'."
                )

            if not isinstance(label, str) or not label:
                raise p.ToolError(
                    "boot_markers.json entry without a description: " + text
                )

            pairs.append((text, label))

        sections[name] = pairs

    return sections


MARKERS = load_markers()
REQUIRED_MARKERS = MARKERS["normal"]
EXCEPTION_MARKERS = MARKERS["exception"]
PAGE_FAULT_MARKERS = MARKERS["page_fault"]
DRIVER_MARKERS = MARKERS["driver"]
DMA_MARKERS = MARKERS["dma"]
BLOCK_MARKERS = MARKERS["block"]

# i440fx has no MCFG or ECAM aperture. The block test still checks the normal
# kernel path, but it cannot require the q35 ECAM markers.
BLOCK_EXCLUDED_PREFIXES = ("[ECAM]", "[ACPI] MCFG found:")
BLOCK_CAPACITY = re.compile(r"\[ATA\] Capacity:\s*(\d+) sectors")
BLOCK_CHECKSUM = re.compile(
    r"\[ATA\] Sector (first|middle|last) LBA \d+ checksum: 0x([0-9a-f]+)"
)
BLOCK_SECTORS = 2048
BLOCK_BYTES = BLOCK_SECTORS * 512

PCI_DISCOVERED = re.compile(r"\[PCI\] Devices discovered:\s*(\d+)")
PCI_STORED = re.compile(r"\[PCI\] Devices stored:\s*(\d+)")
INSTRUCTION_POINTER = re.compile(r"\[EXCEPTION\] Instruction pointer: 0x([0-9a-f]+)")
PROCESSOR_FLAGS = re.compile(r"\[EXCEPTION\] Processor flags: 0x([0-9a-f]+)")
PAGE_FAULT_ADDRESS = re.compile(r"\[EXCEPTION\] Page fault address: 0x([0-9a-f]+)")
PAGE_FAULT_ERROR = re.compile(r"\[EXCEPTION\] Page-fault error: 0x([0-9a-f]+)")

PAGE_FAULT_ADDRESS_VALUE = 0xFFFFC80000000000

FRAMES_BEFORE = re.compile(r"\[LOADER\] Frames before processes:\s*(\d+)")
FRAMES_AFTER = re.compile(r"\[PROCESS\] Frames after processes:\s*(\d+)")


def _check_frame_reclamation(text, missing):
    """Require the free-frame count to survive the whole process test.

    The process tests create, fault and destroy processes. A leak shows up as
    a smaller count afterwards, so the two printed numbers must be equal.
    """
    before = FRAMES_BEFORE.search(text)
    after = FRAMES_AFTER.search(text)

    if not before or not after:
        p.failed("The boot log does not report frames before and after the process tests.")
        missing.append("frame count around the process tests")
        return

    if before.group(1) != after.group(1):
        p.failed(
            "Process tests leaked frames: "
            + before.group(1)
            + " before, "
            + after.group(1)
            + " after."
        )
        missing.append("equal frame counts around the process tests")
        return

    p.ok("Free frames before and after the process tests: " + before.group(1))


def _timestamp():
    return datetime.datetime.now().strftime("%Y%m%d-%H%M%S")


def _select_iso(argument, exception_test, page_fault_test=False):
    if argument:
        iso = Path(argument)
    elif page_fault_test and p.PAGE_FAULT_ISO.is_file():
        iso = p.PAGE_FAULT_ISO
    elif exception_test and p.EXCEPTION_ISO.is_file():
        iso = p.EXCEPTION_ISO
    elif p.CANDIDATE_ISO.is_file():
        iso = p.CANDIDATE_ISO
    else:
        iso = p.LEGACY_ISO

    if not iso.is_file():
        raise p.ToolError(
            "No ISO image found at "
            + str(iso)
            + ". Run 'nova build"
            + (" --exception-test" if exception_test else "")
            + "' first."
        )

    return iso.resolve()


def _temporary_vars():
    handle, name = tempfile.mkstemp(prefix="nova-ovmf-vars-", suffix=".fd")
    os.close(handle)
    shutil.copyfile(p.OVMF_VARS, name)
    return Path(name)


def _command(
    qemu,
    iso,
    serial_path,
    variables,
    display,
    device_test=False,
    machine="q35",
    block_disk=None,
):
    command = [
        str(qemu),
        "-m",
        "512",
        "-machine",
        machine,
        "-serial",
        "file:" + serial_path.as_posix(),
        "-nic",
        "none",
        "-no-reboot",
        "-drive",
        "if=pflash,format=raw,unit=0,readonly=on,file="
        + p.OVMF_CODE.as_posix(),
        "-drive",
        "if=pflash,format=raw,unit=1,file=" + variables.as_posix(),
        "-boot",
        "order=d",
        "-cdrom",
        iso.as_posix(),
    ]

    command.extend(["-monitor", "none"])

    if device_test:
        # A disposable, emulated device. The test never uses host hardware.
        command.extend(["-device", "edu"])

    if block_disk is not None:
        # A disposable raw image on the i440fx primary IDE channel.
        command.extend(
            [
                "-drive",
                "file="
                + block_disk.as_posix()
                + ",format=raw,if=ide,index=0,media=disk",
            ]
        )

    if display:
        command.extend(["-display", display])

    return command


def _check_pci(text, missing):
    discovered = PCI_DISCOVERED.search(text)
    stored = PCI_STORED.search(text)

    if not discovered or not stored:
        p.failed("PCI device discovery returned no valid inventory.")
        missing.append("valid PCI device inventory")
        return

    found = int(discovered.group(1))
    kept = int(stored.group(1))

    if found > 0 and kept > 0 and kept <= found:
        p.ok("PCI devices discovered: " + str(found))
        p.ok("PCI devices stored: " + str(kept))
        return

    p.failed("PCI device discovery returned no valid inventory.")
    missing.append("valid PCI device inventory")


def _check_exception_details(text, missing):
    pointer = INSTRUCTION_POINTER.search(text)
    flags = PROCESSOR_FLAGS.search(text)

    if not pointer or int(pointer.group(1), 16) == 0:
        p.failed("The exception frame has no usable instruction pointer.")
        missing.append("instruction pointer value")
    else:
        p.ok("Exception instruction pointer: 0x" + pointer.group(1))

    if not flags or int(flags.group(1), 16) == 0:
        p.failed("The exception frame has no usable processor flags.")
        missing.append("processor flags value")
    else:
        p.ok("Exception processor flags: 0x" + flags.group(1))


def _check_page_fault_details(text, missing):
    address = PAGE_FAULT_ADDRESS.search(text)
    error = PAGE_FAULT_ERROR.search(text)

    if not address or int(address.group(1), 16) != PAGE_FAULT_ADDRESS_VALUE:
        p.failed("The page-fault handler did not report the controlled address.")
        missing.append("controlled fault address in CR2")
    else:
        p.ok("Page-fault address: 0x" + address.group(1))

    if not error or int(error.group(1), 16) != 0:
        p.failed("The page-fault handler did not report a not-present error code.")
        missing.append("not-present error code")
    else:
        p.ok("Page-fault error code: 0x" + error.group(1))


def _fnv1a(data):
    value = 0x811C9DC5

    for byte in data:
        value ^= byte
        value = (value * 0x01000193) & 0xFFFFFFFF

    return value


def _create_block_disk():
    handle, name = tempfile.mkstemp(prefix="nova-block-", suffix=".img")
    os.close(handle)
    image = Path(name)
    data = bytearray(BLOCK_BYTES)

    data[0:512] = bytes((index * 3 + 7) & 0xFF for index in range(512))
    data[1024 * 512:1024 * 512 + 512] = bytes(
        (index * 7 + 3) & 0xFF for index in range(512)
    )
    data[2047 * 512:2048 * 512] = bytes(
        (index * 13 + 11) & 0xFF for index in range(512)
    )

    image.write_bytes(data)
    expected = {
        "first": _fnv1a(data[0:512]),
        "middle": _fnv1a(data[1024 * 512:1024 * 512 + 512]),
        "last": _fnv1a(data[2047 * 512:2048 * 512]),
    }

    return image, expected


def _check_block(text, missing, expected, image, before_hash):
    capacity = BLOCK_CAPACITY.search(text)

    if not capacity or int(capacity.group(1)) != BLOCK_SECTORS:
        p.failed("The ATA capacity is not the disposable image capacity.")
        missing.append("ATA capacity")
    else:
        p.ok("ATA capacity: " + capacity.group(1) + " sectors")

    checksums = {match.group(1): int(match.group(2), 16) for match in BLOCK_CHECKSUM.finditer(text)}

    for label in ("first", "middle", "last"):
        if checksums.get(label) != expected[label]:
            p.failed("The ATA " + label + " sector checksum does not match the image.")
            missing.append("ATA " + label + " sector data")
        else:
            p.ok("ATA " + label + " sector checksum: 0x" + format(expected[label], "08x"))

    after_hash = hashlib.sha256(image.read_bytes()).hexdigest()

    if before_hash != after_hash:
        p.failed("The disposable disk image changed during the read-only test.")
        missing.append("unchanged disposable disk image")
    else:
        p.ok("Disposable disk image unchanged: " + after_hash)


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova boot-test",
        description=(
            "Boot a NOVA ISO under OVMF in QEMU, capture the serial log and "
            "check the required kernel markers."
        ),
    )
    parser.add_argument("--iso", help="ISO to boot (default: candidate ISO)")
    parser.add_argument(
        "--timeout",
        type=int,
        default=90,
        help="seconds to wait for the markers (default: 90)",
    )
    parser.add_argument(
        "--exception-test",
        action="store_true",
        help=(
            "boot the controlled exception test ISO and require the exception, "
            "IST stack and descriptor markers"
        ),
    )
    parser.add_argument(
        "--page-fault-test",
        action="store_true",
        help=(
            "boot the controlled page-fault test ISO and require the CR2, "
            "error-code and handler markers"
        ),
    )
    parser.add_argument(
        "--driver-test",
        action="store_true",
        help=(
            "boot the normal ISO with a QEMU edu device and require the "
            "driver, MSI and cleanup markers"
        ),
    )
    parser.add_argument(
        "--dma-test",
        action="store_true",
        help=(
            "boot the normal ISO with a QEMU edu device and require the "
            "bounded DMA round-trip markers"
        ),
    )
    parser.add_argument(
        "--block-test",
        action="store_true",
        help=(
            "boot an i440fx machine with a disposable ATA disk and require "
            "the read-only sector markers"
        ),
    )
    args = parser.parse_args(argv)

    modes = (
        int(args.exception_test)
        + int(args.page_fault_test)
        + int(args.driver_test)
        + int(args.dma_test)
        + int(args.block_test)
    )
    if modes > 1:
        parser.error("choose only one test mode")

    iso = _select_iso(args.iso, args.exception_test, args.page_fault_test)

    qemu = p.find_qemu()
    if not qemu:
        raise p.ToolError("qemu-system-x86_64 was not found. Install QEMU.")

    p.require_file(p.OVMF_CODE, "tools/ovmf/x64/code.fd")
    p.require_file(p.OVMF_VARS, "tools/ovmf/x64/vars.fd")

    p.QEMU_REPORTS.mkdir(parents=True, exist_ok=True)
    stamp = _timestamp()
    serial_path = p.QEMU_REPORTS / ("boot-" + stamp + ".log")
    latest_path = p.QEMU_REPORTS / "latest-boot.log"
    stdout_path = p.QEMU_REPORTS / ("qemu-stdout-" + stamp + ".log")
    stderr_path = p.QEMU_REPORTS / ("qemu-stderr-" + stamp + ".log")

    markers = list(REQUIRED_MARKERS)
    if args.block_test:
        markers = [
            marker
            for marker in markers
            if not marker[0].startswith(BLOCK_EXCLUDED_PREFIXES)
        ]
    if args.exception_test:
        markers.extend(EXCEPTION_MARKERS)
    if args.page_fault_test:
        markers.extend(PAGE_FAULT_MARKERS)
    if args.driver_test:
        markers.extend(DRIVER_MARKERS)
    if args.dma_test:
        markers.extend(DRIVER_MARKERS)
        markers.extend(DMA_MARKERS)
    if args.block_test:
        markers.extend(BLOCK_MARKERS)

    variables = _temporary_vars()
    block_disk = None
    block_expected = None
    block_hash = None
    process = None
    exited_early = False

    if args.block_test:
        block_disk, block_expected = _create_block_disk()
        block_hash = hashlib.sha256(block_disk.read_bytes()).hexdigest()
        p.info("Disposable disk: " + str(block_disk))

    p.info("")
    p.info("NOVA OS QEMU boot test")
    p.info("Host: " + p.host_description())
    p.info("ISO: " + str(iso))
    p.info("QEMU: " + str(qemu))
    p.info("Serial log: " + str(serial_path))
    p.info("Timeout: " + str(args.timeout) + " seconds")

    if args.exception_test:
        p.info("Test mode: controlled CPU exception (#UD, vector 6) and IST stacks")

    if args.page_fault_test:
        p.info("Test mode: controlled page fault (#PF, vector 14)")

    if args.driver_test:
        p.info("Test mode: QEMU edu driver, MMIO, MSI and cleanup")

    if args.dma_test:
        p.info("Test mode: QEMU edu driver and constrained DMA round trip")

    if args.block_test:
        p.info("Test mode: i440fx ATA PIO read-only disposable disk")

    try:
        command = _command(
            qemu,
            iso,
            serial_path,
            variables,
            "none",
            args.driver_test or args.dma_test,
            "pc" if args.block_test else "q35",
            block_disk,
        )
        p.info("Starting QEMU...")

        with open(stdout_path, "w", encoding="utf-8") as out, open(
            stderr_path, "w", encoding="utf-8"
        ) as err:
            process = subprocess.Popen(
                command, cwd=str(p.ROOT), stdout=out, stderr=err
            )

            deadline = time.monotonic() + args.timeout

            while time.monotonic() < deadline:
                time.sleep(0.5)

                if serial_path.is_file():
                    current = serial_path.read_text(
                        encoding="utf-8", errors="replace"
                    )

                    if all(text in current for text, _label in markers):
                        break

                if process.poll() is not None:
                    exited_early = True
                    break

        if process.poll() is None:
            p.info("Stopping QEMU...")
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
    finally:
        if process is not None and process.poll() is None:
            process.terminate()
        if variables.exists():
            variables.unlink()

    serial = ""
    if serial_path.is_file():
        serial = serial_path.read_text(encoding="utf-8", errors="replace")
        shutil.copyfile(serial_path, latest_path)

    if not serial:
        p.failed("QEMU produced no serial output.")
        p.failed("The ISO did not reach the NOVA kernel.")

        if exited_early and process is not None:
            p.info("QEMU exit code: " + str(process.returncode))

        for label, path in (
            ("QEMU standard error", stderr_path),
            ("QEMU standard output", stdout_path),
        ):
            if path.is_file():
                text = path.read_text(encoding="utf-8", errors="replace").strip()
                if text:
                    p.info(label + ":")
                    p.info(text)

        if block_disk is not None and block_disk.exists():
            block_disk.unlink()

        return 1

    missing = []
    for text, label in markers:
        if text in serial:
            p.ok("Serial marker: " + label)
        else:
            p.failed("Missing serial marker: " + label)
            missing.append(text)

    _check_pci(serial, missing)
    _check_frame_reclamation(serial, missing)

    if args.exception_test:
        _check_exception_details(serial, missing)

    if args.page_fault_test:
        _check_page_fault_details(serial, missing)

    if args.block_test and block_disk is not None and block_expected is not None:
        _check_block(serial, missing, block_expected, block_disk, block_hash)

        if block_disk.exists():
            block_disk.unlink()

    p.info("")
    p.info("Serial output:")
    p.info("----------------------------------------")
    p.info(serial.rstrip())
    p.info("----------------------------------------")

    if missing:
        p.info("")
        p.info("QEMU BOOT TEST FAILED")
        p.info("Serial log: " + str(serial_path))
        return 1

    p.info("")
    p.info("QEMU BOOT TEST PASSED")
    p.info("Serial log: " + str(serial_path))
    return 0
