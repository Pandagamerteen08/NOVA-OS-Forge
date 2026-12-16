#!/usr/bin/env python3
"""Capture a genuine QEMU framebuffer screenshot from the NOVA test ISO.

This helper is standard library only. It boots the consolidated ISO under
OVMF with the same accelerator and device settings as the boot-test harness,
selects one Limine menu entry through the QEMU monitor, waits for a serial
marker, asks QEMU for a PNG framebuffer dump with ``screendump`` and then
shuts the VM down cleanly.

The captured PNG is the real QEMU display surface. Serial logs are separate
evidence and must never be presented as display screenshots.
"""

from __future__ import annotations

import argparse
import hashlib
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

DEFAULT_ISO = ROOT / "build" / "candidate" / "nova-os-uefi-candidate.iso"
OVMF_CODE = ROOT / "tools" / "ovmf" / "x64" / "code.fd"
OVMF_VARS = ROOT / "tools" / "ovmf" / "x64" / "vars.fd"
QEMU_REPORTS = ROOT / "build" / "reports" / "qemu"

# Must match core/project.py BOOT_ENTRIES order and labels.
BOOT_ENTRIES = (
    ("normal", "NOVA OS - Normal Candidate"),
    ("exception", "NOVA OS - CPU Exception Test"),
    ("page_fault", "NOVA OS - Page-Fault Test"),
    ("block", "NOVA OS - Block Device Test"),
)

DEFAULT_MARKER = "[GRAPHICS] NOVA screen rendered."
ANSI_ESCAPE = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")


class CaptureError(Exception):
    """A checked capture step failed."""


def _find_qemu():
    found = shutil.which("qemu-system-x86_64")
    if found:
        return Path(found)

    fallbacks = []
    if platform.system() == "Windows":
        fallbacks = [
            "C:/Program Files/qemu/qemu-system-x86_64.exe",
            "C:/Program Files/qemu/qemu-system-x86_64w.exe",
        ]
    elif platform.system() == "Darwin":
        fallbacks = [
            "/opt/homebrew/bin/qemu-system-x86_64",
            "/usr/local/bin/qemu-system-x86_64",
            "/Applications/QEMU.app/Contents/MacOS/qemu-system-x86_64",
        ]
    else:
        fallbacks = [
            "/usr/bin/qemu-system-x86_64",
            "/usr/local/bin/qemu-system-x86_64",
        ]

    for candidate in fallbacks:
        path = Path(candidate)
        if path.is_file():
            return path

    return None


def _entry(index_or_key):
    text = str(index_or_key).strip()
    if text.isdigit():
        number = int(text)
        if 1 <= number <= len(BOOT_ENTRIES):
            return number - 1, BOOT_ENTRIES[number - 1]
    for position, entry in enumerate(BOOT_ENTRIES):
        if entry[0] == text:
            return position, entry
    keys = ", ".join(entry[0] for entry in BOOT_ENTRIES)
    raise CaptureError(
        "Unknown Limine entry '"
        + text
        + "'. Use one of: "
        + keys
        + ", or an entry number 1-4."
    )


def _send_monitor(monitor, command):
    try:
        monitor.write((command + "\n").encode("ascii"))
        monitor.flush()
    except (BrokenPipeError, OSError) as error:
        raise CaptureError(
            "QEMU monitor closed before the command could be sent: " + str(error)
        ) from error
    time.sleep(0.25)


def _visible_serial(serial_path):
    if not serial_path.is_file():
        return ""
    return ANSI_ESCAPE.sub(
        "", serial_path.read_text(encoding="utf-8", errors="replace")
    )


def _wait_for_text(serial_path, text, deadline, process):
    while time.monotonic() < deadline:
        if text in _visible_serial(serial_path):
            return True
        if process.poll() is not None:
            raise CaptureError(
                "QEMU exited with code "
                + str(process.returncode)
                + " before the serial text appeared: "
                + text
            )
        time.sleep(0.2)

    return False


def _stop_qemu(process):
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.kill()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            pass


def _tail(path, limit=2000):
    if not path.is_file():
        return ""
    text = path.read_text(encoding="utf-8", errors="replace").strip()
    return text[-limit:]


def capture(args):
    iso = Path(args.iso).resolve()
    output = Path(args.output).resolve()
    marker = args.marker or DEFAULT_MARKER
    timeout = float(args.timeout)
    menu_timeout = float(args.menu_timeout)

    if not iso.is_file():
        raise CaptureError("ISO not found: " + str(iso))
    if not OVMF_CODE.is_file() or not OVMF_VARS.is_file():
        raise CaptureError(
            "OVMF firmware files are missing under tools/ovmf/x64/."
        )

    qemu = _find_qemu()
    if qemu is None:
        raise CaptureError("qemu-system-x86_64 was not found. Install QEMU.")

    entry_index, (entry_key, entry_label) = _entry(args.entry)
    output.parent.mkdir(parents=True, exist_ok=True)

    if args.serial_log:
        serial_path = Path(args.serial_log).resolve()
    else:
        stamp = time.strftime("%Y%m%d-%H%M%S")
        QEMU_REPORTS.mkdir(parents=True, exist_ok=True)
        serial_path = QEMU_REPORTS / (
            "capture-" + entry_key + "-" + stamp + ".log"
        )
    serial_path.parent.mkdir(parents=True, exist_ok=True)
    if serial_path.exists():
        serial_path.unlink()

    if output.exists():
        output.unlink()

    temporary = tempfile.TemporaryDirectory(prefix="nova-capture-")
    temp_dir = Path(temporary.name)
    variables = temp_dir / "vars.fd"
    stdout_path = temp_dir / "qemu-stdout.log"
    stderr_path = temp_dir / "qemu-stderr.log"
    shutil.copyfile(OVMF_VARS, variables)

    command = [
        str(qemu),
        "-accel",
        "tcg,tb-size=128",
        "-m",
        "512",
        "-machine",
        args.machine,
        "-serial",
        "file:" + serial_path.as_posix(),
        "-nic",
        "none",
        "-no-reboot",
        "-drive",
        "if=pflash,format=raw,unit=0,readonly=on,file="
        + OVMF_CODE.as_posix(),
        "-drive",
        "if=pflash,format=raw,unit=1,file=" + variables.as_posix(),
        "-boot",
        "order=d",
        "-cdrom",
        iso.as_posix(),
        "-monitor",
        "stdio",
        "-display",
        args.display,
    ]

    if args.edu:
        command.extend(["-device", "edu"])
    if args.block_disk:
        disk = Path(args.block_disk).resolve()
        if not disk.is_file():
            temporary.cleanup()
            raise CaptureError("Block disk not found: " + str(disk))
        command.extend(
            [
                "-drive",
                "file="
                + disk.as_posix()
                + ",format=raw,if=ide,index=0,media=disk",
            ]
        )

    process = None
    monitor = None

    try:
        with open(stdout_path, "w", encoding="utf-8") as out, open(
            stderr_path, "w", encoding="utf-8"
        ) as err:
            process = subprocess.Popen(
                command,
                cwd=str(ROOT),
                stdin=subprocess.PIPE,
                stdout=out,
                stderr=err,
            )
            monitor = process.stdin
            if monitor is None:
                raise CaptureError("QEMU did not provide a monitor pipe.")

            if not _wait_for_text(
                serial_path,
                entry_label,
                time.monotonic() + menu_timeout,
                process,
            ):
                raise CaptureError(
                    "The Limine serial menu did not show '"
                    + entry_label
                    + "' before the menu deadline."
                )

            for _ in range(entry_index):
                _send_monitor(monitor, "sendkey down 100")
            _send_monitor(monitor, "sendkey ret 100")

            if not _wait_for_text(
                serial_path, marker, time.monotonic() + timeout, process
            ):
                raise CaptureError(
                    "Serial marker did not appear before the timeout: "
                    + marker
                    + ". Check the serial log: "
                    + str(serial_path)
                )

            if args.settle > 0:
                time.sleep(args.settle)

            _send_monitor(
                monitor, "screendump " + output.as_posix() + " -f png"
            )

            deadline = time.monotonic() + 10.0
            while time.monotonic() < deadline:
                if output.is_file() and output.stat().st_size > 0:
                    break
                if process.poll() is not None:
                    break
                time.sleep(0.2)

            if not output.is_file() or output.stat().st_size == 0:
                raise CaptureError(
                    "QEMU did not write the PNG screenshot. Ensure the "
                    "selected entry reaches a graphical framebuffer, or try "
                    "--display gtk on a desktop session. QEMU stderr tail:\n"
                    + _tail(stderr_path)
                    + "\nQEMU stdout tail:\n"
                    + _tail(stdout_path)
                )

            try:
                _send_monitor(monitor, "quit")
            except CaptureError:
                pass
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                _stop_qemu(process)
    finally:
        _stop_qemu(process)
        if monitor is not None:
            try:
                monitor.close()
            except OSError:
                pass
        temporary.cleanup()

    digest = hashlib.sha256(output.read_bytes()).hexdigest()
    size = output.stat().st_size

    print("QEMU framebuffer screenshot captured.")
    print("ISO: " + str(iso))
    print("Entry: " + entry_key + " (" + entry_label + ")")
    print("Marker: " + marker)
    print("Screenshot: " + str(output))
    print("Size: " + str(size) + " bytes")
    print("SHA-256: " + digest)
    print("Serial log: " + str(serial_path))
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=(
            "Boot the consolidated NOVA ISO in QEMU, select a Limine entry, "
            "wait for a serial marker and save a genuine framebuffer PNG "
            "with the QEMU monitor screendump command."
        )
    )
    parser.add_argument(
        "--iso",
        default=str(DEFAULT_ISO),
        help="Consolidated ISO path (default: %(default)s)",
    )
    parser.add_argument(
        "--entry",
        default="normal",
        help="Limine entry key or 1-based index: normal, exception, "
        "page_fault, block (default: normal)",
    )
    parser.add_argument(
        "--marker",
        default=DEFAULT_MARKER,
        help="Serial marker to wait for before capture (default: %(default)s)",
    )
    parser.add_argument(
        "--output",
        required=True,
        help="PNG output path, for example media/screenshots/boot/boot-normal.png",
    )
    parser.add_argument(
        "--serial-log",
        help="Serial log path (default: build/reports/qemu/capture-<entry>-<time>.log)",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=90.0,
        help="Seconds to wait for the serial marker (default: 90)",
    )
    parser.add_argument(
        "--menu-timeout",
        type=float,
        default=20.0,
        help="Seconds to wait for the Limine serial menu (default: 20)",
    )
    parser.add_argument(
        "--settle",
        type=float,
        default=0.5,
        help="Seconds to wait after the marker before screendump (default: 0.5)",
    )
    parser.add_argument(
        "--machine",
        default="q35",
        help="QEMU machine type (default: q35)",
    )
    parser.add_argument(
        "--display",
        default="none",
        help="QEMU display backend (default: none; gtk needs a desktop session)",
    )
    parser.add_argument(
        "--edu",
        action="store_true",
        help="Attach the emulated QEMU edu device (driver and DMA entries)",
    )
    parser.add_argument(
        "--block-disk",
        help="Optional disposable raw disk image for the block entry",
    )
    args = parser.parse_args(argv)

    try:
        return capture(args)
    except CaptureError as error:
        print("[capture] " + str(error), file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
