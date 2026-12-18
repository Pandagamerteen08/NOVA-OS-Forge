#!/usr/bin/env python3
"""Capture a genuine QEMU framebuffer screenshot from the production NOVA ISO.

This helper is standard library only. It boots the production ISO under OVMF
with the same accelerator and device settings as the boot-test harness. The
single NOVA OS entry starts automatically (Limine timeout 0), so no menu input
is needed. It waits for a serial marker, asks QEMU for a PNG framebuffer dump
with ``screendump`` and then shuts the VM down cleanly.

The captured PNG is the real QEMU display surface. Serial logs are separate
evidence and must never be presented as display screenshots.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import project as p

ROOT = Path(__file__).resolve().parents[1]

DEFAULT_ISO = p.CANDIDATE_ISO
OVMF_CODE = ROOT / "tools" / "ovmf" / "x64" / "code.fd"
OVMF_VARS = ROOT / "tools" / "ovmf" / "x64" / "vars.fd"

# Must match core/project.py BOOT_ENTRIES. The production ISO has one entry.
BOOT_ENTRIES = (("normal", "NOVA OS"),)

DEFAULT_MARKER = "[GRAPHICS] NOVA screen rendered."
DEFAULT_TERMINAL_MARKER = "[TERMINAL] Prompt ready."
ANSI_ESCAPE = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")

# QEMU monitor sendkey names for terminal characters. Keep this in sync with
# the key map used by ``core/test_boot.py`` for Terminal input tests.
_QEMU_KEYS = {
    " ": "spc",
    "!": "shift-1",
    '\"': "shift-apostrophe",
    "'": "apostrophe",
    "[": "bracket_left",
    "]": "bracket_right",
    ",": "comma",
    ".": "dot",
    "-": "minus",
    "_": "shift-minus",
    ":": "shift-semicolon",
    ";": "semicolon",
    "/": "slash",
    "\\": "backslash",
    "?": "shift-slash",
    "=": "equal",
    "+": "shift-equal",
    "<": "shift-comma",
    ">": "shift-dot",
    "(": "shift-9",
    ")": "shift-0",
}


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
        "Unknown boot entry '"
        + text
        + "'. The production ISO has one entry: "
        + keys
        + " (number 1)."
    )


def _external_tempdir():
    """Create a temporary capture directory outside the repository.

    Windows captures use D:/ when available so temporary evidence stays off
    the system drive; all other hosts use the platform temporary directory.
    """
    base = None
    if platform.system() == "Windows" and Path("D:/").is_dir():
        base = "D:/".rstrip("/") + "/"
    return Path(tempfile.mkdtemp(prefix="nova-capture-", dir=base))


def _terminal_key_name(character):
    if "a" <= character <= "z" or "0" <= character <= "9":
        return character
    if "A" <= character <= "Z":
        return "shift-" + character.lower()
    try:
        return _QEMU_KEYS[character]
    except KeyError as error:
        raise CaptureError(
            "No QEMU key mapping for Terminal character: " + repr(character)
        ) from error


def _send_monitor(monitor, command):
    try:
        monitor.write((command + "\n").encode("ascii"))
        monitor.flush()
    except (BrokenPipeError, OSError) as error:
        raise CaptureError(
            "QEMU monitor closed before the command could be sent: " + str(error)
        ) from error
    time.sleep(0.25)


def _send_monitor_quick(monitor, command, pause=0.05):
    try:
        monitor.write((command + "\n").encode("ascii"))
        monitor.flush()
    except (BrokenPipeError, OSError) as error:
        raise CaptureError(
            "QEMU monitor closed during Terminal input: " + str(error)
        ) from error
    time.sleep(pause)


def _visible_serial(serial_path):
    if not serial_path.is_file():
        return ""
    return ANSI_ESCAPE.sub(
        "", serial_path.read_text(encoding="utf-8", errors="replace")
    )


def _marker_count(serial_path, marker):
    return _visible_serial(serial_path).count(marker)


def _wait_for_marker_count(serial_path, marker, previous_count, deadline, process):
    while time.monotonic() < deadline:
        if _marker_count(serial_path, marker) > previous_count:
            return True
        if process.poll() is not None:
            raise CaptureError(
                "QEMU exited with code "
                + str(process.returncode)
                + " before the serial marker appeared: "
                + marker.strip()
            )
        time.sleep(0.1)
    return False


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
    commands = list(getattr(args, "command", None) or [])
    after_marker = getattr(args, "after_marker", None)
    marker = getattr(args, "marker", None) or (
        DEFAULT_TERMINAL_MARKER if commands else DEFAULT_MARKER
    )
    timeout = float(args.timeout)

    if not iso.is_file():
        raise CaptureError("ISO not found: " + str(iso))

    for line in commands:
        if not line or not line.strip():
            raise CaptureError("Terminal command line must not be empty.")
        if "\n" in line or "\r" in line:
            raise CaptureError(
                "Terminal command line must not contain a newline."
            )
        for character in line:
            _terminal_key_name(character)
    if not OVMF_CODE.is_file() or not OVMF_VARS.is_file():
        raise CaptureError(
            "OVMF firmware files are missing under tools/ovmf/x64/."
        )

    qemu = _find_qemu()
    if qemu is None:
        raise CaptureError("qemu-system-x86_64 was not found. Install QEMU.")

    _entry_index, (entry_key, entry_label) = _entry(args.entry)
    output.parent.mkdir(parents=True, exist_ok=True)

    temp_dir = _external_tempdir()
    if args.serial_log:
        serial_path = Path(args.serial_log).expanduser().resolve()
        serial_path.parent.mkdir(parents=True, exist_ok=True)
        if serial_path.exists():
            serial_path.unlink()
    else:
        serial_path = temp_dir / ("capture-" + entry_key + ".log")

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
            shutil.rmtree(temp_dir, ignore_errors=True)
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
        staged_png = temp_dir / "screendump.png"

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

            # Limine timeout: 0 boots the single NOVA OS entry automatically.
            # The monitor is used only for Terminal input and screendump.
            if not _wait_for_text(
                serial_path, marker, time.monotonic() + timeout, process
            ):
                raise CaptureError(
                    "Serial marker did not appear before the timeout: "
                    + marker
                    + "."
                )

            for line in commands:
                command_marker = "[TERMINAL] Command: " + line + "\n"
                previous_count = _marker_count(serial_path, command_marker)

                for character in line:
                    _send_monitor_quick(
                        monitor,
                        "sendkey " + _terminal_key_name(character) + " 25",
                    )
                _send_monitor_quick(monitor, "sendkey ret 40")

                if not _wait_for_marker_count(
                    serial_path,
                    command_marker,
                    previous_count,
                    time.monotonic() + timeout,
                    process,
                ):
                    raise CaptureError(
                        "Terminal did not report the command marker before the "
                        "timeout: "
                        + command_marker.strip()
                        + "."
                    )

                # Let the Terminal render the command output before the next
                # command or the final framebuffer dump.
                time.sleep(0.4)

            if after_marker:
                if not _wait_for_text(
                    serial_path,
                    after_marker,
                    time.monotonic() + timeout,
                    process,
                ):
                    raise CaptureError(
                        "Serial marker did not appear before the timeout: "
                        + after_marker
                        + "."
                    )

            if args.settle > 0:
                time.sleep(args.settle)

            _send_monitor(
                monitor, "screendump " + staged_png.as_posix() + " -f png"
            )

            deadline = time.monotonic() + 10.0
            while time.monotonic() < deadline:
                if staged_png.is_file() and staged_png.stat().st_size > 0:
                    break
                if process.poll() is not None:
                    break
                time.sleep(0.2)

            if not staged_png.is_file() or staged_png.stat().st_size == 0:
                raise CaptureError(
                    "QEMU did not write the PNG screenshot. Ensure the ISO "
                    "reaches a graphical framebuffer, or try "
                    "--display gtk on a desktop session. QEMU stderr tail:\n"
                    + _tail(stderr_path)
                    + "\nQEMU stdout tail:\n"
                    + _tail(stdout_path)
                )

            # Copy into a temporary sibling in the destination directory and
            # replace atomically only after the complete temp screendump exists.
            sibling_fd, sibling_name = tempfile.mkstemp(
                prefix=".nova-capture-", suffix=".png.tmp", dir=str(output.parent)
            )
            os.close(sibling_fd)
            sibling_path = Path(sibling_name)
            try:
                shutil.copyfile(staged_png, sibling_path)
                if sibling_path.stat().st_size != staged_png.stat().st_size:
                    raise CaptureError(
                        "The staged screenshot changed during atomic replacement."
                    )
                os.replace(sibling_path, output)
            finally:
                if sibling_path.exists():
                    try:
                        sibling_path.unlink()
                    except OSError:
                        pass

            try:
                _send_monitor(monitor, "quit")
            except CaptureError:
                pass
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                _stop_qemu(process)
    except CaptureError as error:
        tail = _tail(serial_path, 2000)
        detail = str(error)
        if tail:
            detail += "\nSerial log tail:\n" + tail
        if args.serial_log:
            detail += "\nSerial log: " + str(serial_path)
        raise CaptureError(detail) from error
    finally:
        _stop_qemu(process)
        if monitor is not None:
            try:
                monitor.close()
            except OSError:
                pass
        shutil.rmtree(temp_dir, ignore_errors=True)

    digest = hashlib.sha256(output.read_bytes()).hexdigest()
    size = output.stat().st_size

    print("QEMU framebuffer screenshot captured.")
    print("ISO: " + str(iso))
    print("Entry: " + entry_key + " (" + entry_label + ")")
    print("Marker: " + marker)
    if commands:
        print("Terminal commands: " + "; ".join(commands))
    if after_marker:
        print("After marker: " + after_marker)
    print("Screenshot: " + str(output))
    print("Size: " + str(size) + " bytes")
    print("SHA-256: " + digest)
    if args.serial_log:
        print("Serial log: " + str(serial_path))
    else:
        print("Serial log: temporary (cleaned up; use --serial-log PATH to keep)")
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=(
            "Boot the production NOVA ISO in QEMU, wait for the single NOVA OS "
            "entry to start automatically, wait for a serial marker and save "
            "a genuine framebuffer PNG with the QEMU monitor screendump "
            "command. With --command, type each Terminal command through the "
            "monitor and wait for its serial confirmation before capture."
        )
    )
    parser.add_argument(
        "--iso",
        default=str(DEFAULT_ISO),
        help="Production-format testing candidate ISO path (default: %(default)s)",
    )
    parser.add_argument(
        "--entry",
        default="normal",
        help="Production boot entry key or index; only normal (1) exists (default: normal)",
    )
    parser.add_argument(
        "--marker",
        default=None,
        help="Serial marker to wait for before typing or capture (default: "
        + DEFAULT_MARKER
        + "; with --command, "
        + DEFAULT_TERMINAL_MARKER
        + ")",
    )
    parser.add_argument(
        "--command",
        action="append",
        default=[],
        metavar="LINE",
        help="Terminal command line to type before screendump; repeat for "
        "multiple commands. Use the production boot entry and the Terminal prompt marker.",
    )
    parser.add_argument(
        "--after-marker",
        default=None,
        help="Optional serial marker to wait for after all --command lines and "
        "before screendump",
    )
    parser.add_argument(
        "--output",
        required=True,
        help="PNG output path, for example media/screenshots/boot/boot-normal.png",
    )
    parser.add_argument(
        "--serial-log",
        help=(
            "optional persistent serial log path for deliberate evidence "
            "capture (default: temporary log in system temp; on Windows under "
            "D:/ when available; removed after capture)"
        ),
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
        help=(
            "deprecated and ignored: the production ISO has one entry and "
            "Limine timeout 0 boots it without a menu"
        ),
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
        help="Attach the emulated QEMU edu device (driver and DMA tests)",
    )
    parser.add_argument(
        "--block-disk",
        help="Optional disposable raw disk image for diagnostic block tests",
    )
    args = parser.parse_args(argv)

    try:
        return capture(args)
    except CaptureError as error:
        print("[capture] " + str(error), file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
