"""Boot a NOVA ISO under OVMF and check the kernel serial markers."""

from __future__ import annotations

import argparse
import binascii
import datetime
import hashlib
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import build
import project as p

MARKER_MANIFEST = p.ROOT / "core" / "boot_markers.json"
MARKER_SECTIONS = (
    "normal",
    "session",
    "terminal",
    "service",
    "storage_absent",
    "storage_probe",
    "storage_write",
    "exception",
    "page_fault",
    "driver",
    "dma",
    "block",
)


def load_markers():
    """Read the shared serial-marker manifest.

    ``scripts/windows/Test-NOVA.ps1`` reads the same file. Two hand-kept lists drifted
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
SESSION_MARKERS = MARKERS["session"]
TERMINAL_MARKERS = MARKERS["terminal"]
SERVICE_MARKERS = MARKERS["service"]
STORAGE_ABSENT_MARKERS = MARKERS["storage_absent"]
STORAGE_PROBE_MARKERS = MARKERS["storage_probe"]
STORAGE_WRITE_MARKERS = MARKERS["storage_write"]
EXCEPTION_MARKERS = MARKERS["exception"]
PAGE_FAULT_MARKERS = MARKERS["page_fault"]
DRIVER_MARKERS = MARKERS["driver"]
DMA_MARKERS = MARKERS["dma"]
BLOCK_MARKERS = MARKERS["block"]

# i440fx has no MCFG or ECAM aperture. The block test still checks the normal
# kernel path, but it cannot require the q35 ECAM markers.
BLOCK_EXCLUDED_PREFIXES = ("[ECAM]", "[ACPI] MCFG found:")
# The dedicated exception, page-fault and block kernels stop before the
# normal-product blocking/security/Terminal block in kernel/src/main.rs.
SCHED_BLOCKING_MARKER_PREFIXES = (
    "[SCHED] Blocking",
    "[SCHED] Immediate key read test",
    "[SCHED] Keyboard copy fault",
    "[SCHED] Keyboard revocation test",
    "[SCHED] Blocked saved frame",
    "[SCHED] Blocked frame corruption test",
    "[SCHED] Saved slot FPU state",
    "[SCHED] FPU state rejection test",
    "[SCHED] Sleep timer test",
    "[SCHED] Wait idle test",
    "[SCHED] Cleanup",
)
BLOCK_CAPACITY = re.compile(r"\[ATA\] Capacity:\s*(\d+) sectors")
BLOCK_STORAGE = re.compile(
    r"\[STORAGE\] Generic read-only block reader active:\s*(\d+) blocks of (\d+) bytes"
)
BLOCK_CHECKSUM = re.compile(
    r"\[ATA\] Sector (first|middle|last) LBA \d+ checksum: 0x([0-9a-f]+)"
)
BLOCK_SECTORS = 81920
BLOCK_BYTES = BLOCK_SECTORS * 512
GPT_LAST_USABLE_LBA = BLOCK_SECTORS - 34
GPT_BACKUP_ENTRIES_LBA = BLOCK_SECTORS - 33

# The partition-view test reads NOVA-DATA through its bounded view. The harness
# knows the image payload, so it recomputes every expected checksum instead of
# trusting the kernel report.
PARTITION_CHECKSUM = re.compile(
    r"\[PARTITION\] (Relative LBA 0|Middle block|Final block) checksum: 0x([0-9a-f]+)"
)
PARTITION_CONTENT = re.compile(r"\[PARTITION\] Partition content checksum: 0x([0-9a-f]+)")
PARTITION_FIRST_LBA = 513
PARTITION_LAST_LBA = 1023

# The three disposable FAT fixtures live in their own GPT partitions. These
# expected geometries are independent of the image generator: the harness
# compares every printed field against these literals.
FAT12_FIRST_LBA = 2048
FAT12_LAST_LBA = 2111
FAT16_FIRST_LBA = 2176
FAT16_LAST_LBA = 6338
FAT32_FIRST_LBA = 8192
FAT32_LAST_LBA = 74772

FAT_EXPECTED = {
    "FAT12": {
        "total_sectors": 64,
        "bytes_per_sector": 512,
        "sectors_per_cluster": 1,
        "clusters": 47,
        "reserved": 1,
        "fats": 2,
        "fat_sectors": 1,
        "root_entries": 224,
        "root_sectors": 14,
        "first_data_sector": 17,
        "data_sectors": 47,
        "fat_entry_capacity": 341,
        "root_cluster": "none",
        "active_fat": "none",
        "fsinfo": "absent",
        "backup": "absent",
    },
    "FAT16": {
        "total_sectors": 4163,
        "bytes_per_sector": 512,
        "sectors_per_cluster": 1,
        "clusters": 4096,
        "reserved": 1,
        "fats": 2,
        "fat_sectors": 17,
        "root_entries": 512,
        "root_sectors": 32,
        "first_data_sector": 67,
        "data_sectors": 4096,
        "fat_entry_capacity": 4352,
        "root_cluster": "none",
        "active_fat": "none",
        "fsinfo": "absent",
        "backup": "absent",
    },
    "FAT32": {
        "total_sectors": 66581,
        "bytes_per_sector": 512,
        "sectors_per_cluster": 1,
        "clusters": 65525,
        "reserved": 32,
        "fats": 2,
        "fat_sectors": 512,
        "root_entries": 0,
        "root_sectors": 0,
        "first_data_sector": 1056,
        "data_sectors": 65525,
        "fat_entry_capacity": 65536,
        "root_cluster": "2",
        "active_fat": "1",
        "fsinfo": "valid free=65500 next=2",
        "backup": "valid at 6",
    },
}

FAT_GEOMETRY = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) geometry: total sectors=(\d+), "
    r"bytes per sector=(\d+), sectors per cluster=(\d+), clusters=(\d+)\."
)
FAT_LAYOUT = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) layout: reserved=(\d+), FATs=(\d+), "
    r"FAT sectors=(\d+), root entries=(\d+), root sectors=(\d+), "
    r"first data sector=(\d+), data sectors=(\d+), FAT entry capacity=(\d+)\."
)
FAT_EXTENSIONS = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) extensions: root cluster=(none|\d+), "
    r"active FAT=(none|\d+), FSInfo=(absent|valid free=(?:\d+|unknown) "
    r"next=(?:\d+|unknown)), backup boot sector=(absent|valid at \d+)\."
)
FAT_TABLE = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) table: selected=(\d+), first sector=(\d+)\."
)
FAT_ENTRY = re.compile(r"\[FAT\] (FAT12|FAT16|FAT32) entry (\d+): (.+)\.")
FAT_CHAIN_OK = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) chain (\d+): length=(\d+) last=(\d+)\."
)
FAT_CHAIN_FAIL = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) chain (\d+): failed ([a-z-]+)\."
)
FAT_ROOT_ENTRY = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) root directory entry ([^:]+): "
    r"attr=0x([0-9a-f]+) cluster=(\d+) size=(\d+) long=(none|[0-9a-f,]+)\."
)
FAT_DIRECTORY_ENTRY = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) directory (\d+) entry ([^:]+): "
    r"attr=0x([0-9a-f]+) cluster=(\d+) size=(\d+) long=(none|[0-9a-f,]+)\."
)
FAT_ROOT_SUMMARY = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) root directory: entries=(\d+) "
    r"skipped=(\d+) clusters=(\d+) long=(\d+) terminator=(yes|no)\."
)
FAT_DIRECTORY_SUMMARY = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) directory (\d+): entries=(\d+) "
    r"skipped=(\d+) clusters=(\d+) long=(\d+) terminator=(yes|no)\."
)
FAT_MALFORMED = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) malformed directory (\d+): failed ([a-z-]+)\."
)
FAT_FILE = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) file ([A-Z0-9.]+): size=(\d+) chain=(\d+) "
    r"read=(\d+) checksum=0x([0-9a-f]+) head=([0-9a-f]+|none)\."
)
FAT_FILE_FAIL = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) malformed file ([A-Z0-9.]+): failed ([a-z-]+)\."
)
FAT_PATH = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) path ([a-z0-9-]+) -> ([A-Z0-9.]+): "
    r"size=(\d+) chain=(\d+) read=(\d+) checksum=0x([0-9a-f]+) head=([0-9a-f]+|none)\."
)
FAT_PATH_FAIL = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) path ([a-z0-9-]+): failed ([a-z0-9-]+)\."
)
FAT_MOUNT_SMALL = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) mount SMALL\.BIN: size=(\d+) read=(\d+) reads=(\d+) "
    r"offset=(\d+) checksum=0x([0-9a-f]+)\."
)
FAT_MOUNT_EMPTY = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) mount empty: size=(\d+) read=(\d+) checksum=0x([0-9a-f]+)\."
)
FAT_MOUNT_INTERLEAVED = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) mount interleaved: deep-size=(\d+) deep-read=(\d+) "
    r"deep-reads=(\d+) deep-checksum=0x([0-9a-f]+) inner-size=(\d+) inner-read=(\d+) "
    r"inner-reads=(\d+) inner-checksum=0x([0-9a-f]+)\."
)
FAT_MOUNT_FAILURES = re.compile(
    r"\[FAT\] (FAT12|FAT16|FAT32) mount failures: ([^\r\n]+)\."
)
FAT_MOUNT_FAILURE_TEXT = (
    "directory=is-directory, missing=not-found, bad-chain=bad-cluster, "
    "dot-dot=invalid-dot-dot, full=handle-table-full, stale=stale-handle"
)

FAT_TABLE_EXPECTED = {
    "FAT12": (0, 1),
    "FAT16": (0, 1),
    "FAT32": (1, 544),
}

FAT_ENTRY_EXPECTED = {
    "FAT12": {
        2: "next=3",
        3: "next=4",
        4: "end-of-chain",
        5: "free",
        6: "reserved",
        7: "bad",
        8: "next=8",
        12: "invalid-next=50",
        48: "end-of-chain",
    },
    "FAT16": {
        2: "next=3",
        3: "next=4",
        4: "end-of-chain",
        5: "free",
        6: "reserved",
        7: "bad",
        8: "next=8",
        12: "invalid-next=5000",
        4097: "end-of-chain",
    },
    "FAT32": {
        2: "next=3",
        3: "next=4",
        4: "end-of-chain",
        5: "free",
        6: "reserved",
        7: "bad",
        12: "invalid-next=70000",
        13: "next=2",
        65526: "end-of-chain",
    },
}

FAT_DIRECTORY_EXPECTED = {
    "FAT12": {
        "root": [
            ("HELLO.TXT", 0x20, 0, 0, "Café Menu.txt"),
            ("DATA.BIN", 0x20, 20, 5, None),
            ("SUBDIR", 0x10, 2, 0, None),
            ("SYSTEM.SYS", 0x27, 0, 0, None),
            ("TAIL.TXT", 0x20, 0, 0, "Cross Sector Long Name.txt"),
            ("SMALL.BIN", 0x20, 21, 13, None),
            ("MULTI.BIN", 0x20, 22, 1024, None),
            ("FRAG.BIN", 0x20, 24, 1100, None),
            ("EMPTY.BIN", 0x20, 0, 0, None),
            ("BADCHAIN.BIN", 0x20, 18, 600, None),
            ("BADDIR", 0x10, 7, 0, None),
        ],
        "root_summary": (11, 13, 0, 2, "yes"),
        "directory_start": 2,
        "directory": [
            (".", 0x10, 2, 0, None),
            ("..", 0x10, 0, 0, None),
            ("INNER.TXT", 0x20, 28, 300, "Rocket 🚀 Launch.bin"),
            ("NESTED", 0x10, 29, 0, None),
            ("LAST.BIN", 0x20, 0, 0, "A Rather Long Subdirectory Name.bin"),
        ],
        "directory_summary": (5, 31, 3, 2, "yes"),
        "malformed_start": 48,
        "malformed": "long-name-checksum",
    },
    "FAT16": {
        "root": [
            ("HELLO.TXT", 0x20, 0, 0, "Café Menu.txt"),
            ("DATA.BIN", 0x20, 20, 5, None),
            ("SUBDIR", 0x10, 2, 0, None),
            ("SYSTEM.SYS", 0x27, 0, 0, None),
            ("TAIL.TXT", 0x20, 0, 0, "Cross Sector Long Name.txt"),
            ("SMALL.BIN", 0x20, 21, 13, None),
            ("MULTI.BIN", 0x20, 22, 1024, None),
            ("FRAG.BIN", 0x20, 24, 1100, None),
            ("EMPTY.BIN", 0x20, 0, 0, None),
            ("BADCHAIN.BIN", 0x20, 18, 600, None),
            ("BADDIR", 0x10, 7, 0, None),
        ],
        "root_summary": (11, 13, 0, 2, "yes"),
        "directory_start": 2,
        "directory": [
            (".", 0x10, 2, 0, None),
            ("..", 0x10, 0, 0, None),
            ("INNER.TXT", 0x20, 28, 300, "Rocket 🚀 Launch.bin"),
            ("NESTED", 0x10, 29, 0, None),
            ("LAST.BIN", 0x20, 0, 0, "A Rather Long Subdirectory Name.bin"),
        ],
        "directory_summary": (5, 31, 3, 2, "yes"),
        "malformed_start": 48,
        "malformed": "long-name-checksum",
    },
    "FAT32": {
        "root": [
            ("HELLO.TXT", 0x20, 0, 0, "Café Menu.txt"),
            ("DATA.BIN", 0x20, 20, 5, None),
            ("SUBDIR", 0x10, 48, 0, None),
            ("SYSTEM.SYS", 0x27, 0, 0, None),
            ("TAIL.TXT", 0x20, 0, 0, "Cross Sector Long Name.txt"),
            ("SMALL.BIN", 0x20, 21, 13, None),
            ("MULTI.BIN", 0x20, 22, 1024, None),
            ("FRAG.BIN", 0x20, 24, 1100, None),
            ("EMPTY.BIN", 0x20, 0, 0, None),
            ("BADCHAIN.BIN", 0x20, 18, 600, None),
            ("BADDIR", 0x10, 7, 0, None),
        ],
        "root_summary": (11, 13, 2, 2, "yes"),
        "directory_start": 48,
        "directory": [
            (".", 0x10, 48, 0, None),
            ("..", 0x10, 0, 0, None),
            ("INNER.TXT", 0x20, 28, 300, "Rocket 🚀 Launch.bin"),
            ("NESTED", 0x10, 29, 0, None),
        ],
        "directory_summary": (4, 2, 1, 1, "yes"),
        "malformed_start": 49,
        "malformed": "long-name-checksum",
    },
}

FAT_CHAIN_EXPECTED = {
    "FAT12": {
        2: (3, 4),
        4: (1, 4),
        48: (1, 48),
        5: "free-cluster",
        6: "reserved-cluster",
        7: "bad-cluster",
        8: "traversal-limit",
        9: "traversal-limit",
        12: "invalid-next-cluster",
        14: "free-cluster",
        16: "reserved-cluster",
        18: "bad-cluster",
    },
    "FAT16": {
        2: (3, 4),
        4097: (1, 4097),
        5: "free-cluster",
        6: "reserved-cluster",
        7: "bad-cluster",
        12: "invalid-next-cluster",
        14: "free-cluster",
        16: "reserved-cluster",
        18: "bad-cluster",
    },
    "FAT32": {
        2: (3, 4),
        65526: (1, 65526),
        5: "free-cluster",
        6: "reserved-cluster",
        7: "bad-cluster",
        12: "invalid-next-cluster",
        14: "free-cluster",
        16: "reserved-cluster",
        18: "bad-cluster",
    },
}

# Ordinary boot must not touch ATA registers or print ATA, storage, GPT,
# partition or FAT progress. Only the block-test menu entry may emit these
# prefixes.
ATA_ACCESS_MARKER = "[ATA]"
STORAGE_ACCESS_MARKER = "[STORAGE]"
GPT_ACCESS_MARKER = "[GPT]"
PARTITION_ACCESS_MARKER = "[PARTITION]"
FAT_ACCESS_MARKER = "[FAT]"

# The Limine menu prints through the serial console because serial: yes is set
# in boot/limine/limine.conf. Wait for the target label before sending keys.
ANSI_ESCAPE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]")
LIMINE_BOOT_PATH = re.compile(r"boot\(\):/boot/limine/([A-Za-z0-9_-]+)")

# The PS/2 keyboard test waits for the harness to inject keys through the
# QEMU monitor after the kernel route is live. The expected events and byte
# counts are derived from the three monitor commands, not from kernel output.
KEYBOARD_READY = "[INPUT] PS/2 keyboard ready."
KEY_EVENT = re.compile(
    r"\[INPUT\] Key event: ([A-Za-z0-9]+) pressed=(yes|no) shift=(yes|no)\."
)
KEYBOARD_IRQ_COUNT = re.compile(r"\[INPUT\] Keyboard IRQ count: (\d+)")
KEYBOARD_SCANCODE_BYTES = re.compile(r"\[INPUT\] Scancode bytes: (\d+)")
KEYBOARD_KEY_EVENTS = re.compile(r"\[INPUT\] Key events: (\d+)")
KEYBOARD_UNSUPPORTED = re.compile(r"\[INPUT\] Unsupported bytes: (\d+)")
KEYBOARD_OVERFLOWS = re.compile(r"\[INPUT\] Queue overflows: (\d+)")
KEYBOARD_MODIFIERS = re.compile(
    r"\[INPUT\] Modifier state: shift=(yes|no) ctrl=(yes|no) alt=(yes|no)\."
)
SCHED_CREATED_A = re.compile(r"\[PROCESS\] Created PID (\d+): entry 0x6003a00000,")
SCHED_CREATED_B = re.compile(r"\[PROCESS\] Created PID (\d+): entry 0x6003b00000,")
SCHED_PREEMPTIONS = re.compile(r"\[SCHED\] User preemptions: (\d+)")
SCHED_EXIT_CODES = re.compile(r"\[SCHED\] User process exit codes: (\d+), (\d+)")
SPAWN_COUNTERS = re.compile(
    r"\[PROCESS\] Spawn test counters: spawned=(\d+), waited=(\d+), yielded=(\d+)"
)
SPAWNED_CHILD = re.compile(r"\[PROCESS\] Spawned PID (\d+) from PID (\d+)")
SPAWN_PARENT_CREATED = re.compile(r"\[PROCESS\] Created PID (\d+): entry 0x6003d00000,")
SPAWN_CHILD_CREATED = re.compile(r"\[PROCESS\] Created PID (\d+): entry 0x6003c00000,")
WAIT_PARENT_CREATED = re.compile(
    r"\[PROCESS\] Created PID (\d+): entry 0x6003c30000,"
)
CLEANUP_PARENT_CREATED = re.compile(
    r"\[PROCESS\] Created PID (\d+): entry 0x6003c40000,"
)
CLEANUP_BLOCKED_PARENT_CREATED = re.compile(
    r"\[PROCESS\] Created PID (\d+): entry 0x6003c60000,"
)
ORPHAN_PARENT_T_CREATED = re.compile(r"\[PROCESS\] Created PID (\d+): entry 0x6003e00000,")
ORPHAN_PARENT_U_CREATED = re.compile(r"\[PROCESS\] Created PID (\d+): entry 0x6003f00000,")
ORPHAN_CLEANUP = re.compile(
    r"\[PROCESS\] Orphan cleanup: reaped=(\d+), failed=(\d+), parent PID (\d+)"
)
ORPHAN_COUNTERS = re.compile(
    r"\[PROCESS\] Orphan lifecycle test counters: cycles=(\d+), reaped=(\d+), failed=(\d+)"
)
CONCURRENT_USER_FAULT = re.compile(r"\[SCHED\] Concurrent user fault:")
INVALID_USER_FRAME_FAULT = re.compile(
    r"\[SCHED\] Concurrent user fault: vector 0xd, error 0x0, address 0x0, RIP 0x([0-9a-f]+)"
)

SPAWN_TEST_CHILDREN = 7
ORPHAN_TEST_CYCLES = 4
SPAWNED_TOTAL = SPAWN_TEST_CHILDREN + ORPHAN_TEST_CYCLES
SPAWNED_CHILD_RUNS = SPAWN_TEST_CHILDREN + ORPHAN_TEST_CYCLES // 2

KEYBOARD_EXPECTED_EVENTS = [
    ("A", "yes", "no"),
    ("A", "no", "no"),
    ("B", "yes", "no"),
    ("B", "no", "no"),
    ("ShiftLeft", "yes", "yes"),
    ("X", "yes", "yes"),
    ("X", "no", "yes"),
    ("ShiftLeft", "no", "no"),
]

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


def _print_qemu_tails(stdout_path, stderr_path, limit=2000):
    for label, path in (
        ("QEMU standard error", stderr_path),
        ("QEMU standard output", stdout_path),
    ):
        if path.is_file():
            text = path.read_text(encoding="utf-8", errors="replace").strip()
            if text:
                p.info(label + " tail:")
                p.info(text[-limit:])


def _save_report_logs(report_dir, serial_path, stdout_path, stderr_path):
    """Copy logs to an explicit report directory, if one was requested."""
    if report_dir is None:
        return None

    report_dir.mkdir(parents=True, exist_ok=True)
    saved_serial = None
    for label, source in (
        ("serial", serial_path),
        ("QEMU standard output", stdout_path),
        ("QEMU standard error", stderr_path),
    ):
        if source.is_file():
            destination = report_dir / source.name
            shutil.copyfile(source, destination)
            p.info("Saved " + label + " log: " + str(destination))
            if label == "serial":
                saved_serial = destination
    return saved_serial


def _select_iso(argument):
    iso = Path(argument) if argument else p.CANDIDATE_ISO

    if not iso.is_file():
        raise p.ToolError(
            "No testing candidate ISO found at "
            + str(iso)
            + ". Run 'nova build' first. Diagnostic kernels are built into "
            "temporary isolated test images only by the boot harness."
        )

    return iso.resolve()


def _mode_key(args):
    if args.storage_probe_test:
        return "storage_probe"
    if args.storage_write_test:
        return "storage_write"
    if args.block_test:
        return "block"
    if args.page_fault_test:
        return "page_fault"
    if args.exception_test:
        return "exception"
    if args.driver_test:
        return "driver"
    if args.dma_test:
        return "dma"
    return "normal"


def _send_monitor(monitor, command):
    try:
        monitor.write((command + "\n").encode("ascii"))
        monitor.flush()
    except (BrokenPipeError, OSError) as error:
        raise p.ToolError(
            "QEMU monitor closed before the command could be sent: "
            + str(error)
        ) from error

    time.sleep(0.25)


_TERMINAL_PROMPT = "[TERMINAL] Prompt ready."
_SCHED_BLOCKING_WAIT_MARKER = "[SCHED] Blocking wait active: PID "
_SCHED_BLOCKING_FALLBACK_MARKER = "[SCHED] Blocking input timeout fallback."
# The normal kernel prints this line when the ring-3 security phase begins.
# Driver/DMA entries validate only the earlier boot self-tests, so the harness
# discards everything from the marked phase boundary onward to keep spawn and
# fault accounting deterministic when the kernel runs on into Terminal tests.
_SECURITY_PHASE_START = re.compile(
    r"^\[SEC\] Launching ring-3 security probe, PID \d+\.\s*$", re.MULTILINE
)
SCHED_BLOCKING_WAIT_ACTIVE = re.compile(
    r"\[SCHED\] Blocking wait active: PID (\d+), task (\d+)"
)
SCHED_BLOCKING_FAILED = re.compile(
    r"\[SCHED\] (?:Immediate key read test|Blocking input test|Keyboard copy fault test|"
    r"Keyboard revocation test|Blocked frame corruption test|Sleep timer test|"
    r"Wait idle test|Cleanup while sleeping test|Cleanup while blocked test|"
    r"FPU state rejection test|Blocking and timer tests) FAILED\."
)
SCHED_BLOCKING_REQUIRED = (
    "[SCHED] Blocking and timer tests started.",
    "[SCHED] Immediate key read test passed.",
    "[SCHED] Blocking input test started.",
    "[SCHED] Blocking wait active: PID ",
    "[SCHED] Blocking survivor progress.",
    "[SCHED] Blocking reader event delivered.",
    "[SCHED] Blocking input test passed.",
    "[SCHED] Keyboard copy fault preserved event.",
    "[SCHED] Keyboard copy fault test passed.",
    "[SCHED] Keyboard revocation test passed.",
    "[SCHED] Blocked saved frame rejected before resume.",
    "[SCHED] Blocked frame corruption test passed.",
    "[SCHED] Saved slot FPU state rejected before resume.",
    "[SCHED] FPU state rejection test passed.",
    "[SCHED] Sleep timer test passed.",
    "[SCHED] Wait idle test passed.",
    "[SCHED] Cleanup canceled sleeping wait.",
    "[SCHED] Cleanup while sleeping test passed.",
    "[SCHED] Cleanup canceled blocked wait.",
    "[SCHED] Cleanup while blocked test passed.",
    "[SCHED] Blocking and timer tests passed.",
)
SCHED_BLOCKING_ORDER = (
    "[SCHED] Blocking and timer tests started.",
    "[SCHED] Immediate key read test passed.",
    "[SCHED] Blocking input test started.",
    "[SCHED] Blocking wait active: PID ",
    "[SCHED] Blocking survivor progress.",
    "[SCHED] Blocking reader event delivered.",
    "[SCHED] Blocking input test passed.",
    "[SCHED] Keyboard copy fault preserved event.",
    "[SCHED] Keyboard copy fault test passed.",
    "[SCHED] Keyboard revocation test passed.",
    "[SCHED] Blocked saved frame rejected before resume.",
    "[SCHED] Blocked frame corruption test passed.",
    "[SCHED] Sleep timer test passed.",
    "[SCHED] Wait idle test passed.",
    "[SCHED] Cleanup canceled sleeping wait.",
    "[SCHED] Cleanup while sleeping test passed.",
    "[SCHED] Cleanup canceled blocked wait.",
    "[SCHED] Cleanup while blocked test passed.",
    "[SCHED] Saved slot FPU state rejected before resume.",
    "[SCHED] FPU state rejection test passed.",
    "[SCHED] Blocking and timer tests passed.",
)


class TerminalInputError(Exception):
    """A checked Terminal input step failed."""


_QEMU_KEYS = {
    " ": "spc",
    "!": "shift-1",
    '"': "shift-apostrophe",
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


def _terminal_key_name(character):
    if "a" <= character <= "z" or "0" <= character <= "9":
        return character
    if "A" <= character <= "Z":
        return "shift-" + character.lower()
    try:
        return _QEMU_KEYS[character]
    except KeyError as error:
        raise TerminalInputError(
            "No QEMU key mapping for Terminal character: " + repr(character)
        ) from error


def _send_monitor_quick(monitor, command, pause=0.05):
    try:
        monitor.write((command + "\n").encode("ascii"))
        monitor.flush()
    except (BrokenPipeError, OSError) as error:
        raise TerminalInputError(
            "QEMU monitor closed during Terminal input: " + str(error)
        ) from error

    time.sleep(pause)


def _serial_marker_count(serial_path, marker):
    if not serial_path.is_file():
        return 0

    return serial_path.read_text(encoding="utf-8", errors="replace").count(marker)


def _wait_serial_marker(serial_path, marker, previous, process, deadline):
    while time.monotonic() < deadline:
        if _serial_marker_count(serial_path, marker) > previous:
            return

        if process.poll() is not None:
            raise TerminalInputError(
                "QEMU exited before Terminal produced marker: " + marker
            )

        time.sleep(0.1)

    raise TerminalInputError("Timed out waiting for Terminal marker: " + marker)


def _type_terminal_line(monitor, serial_path, line, process, deadline):
    marker = "[TERMINAL] Command: " + line + "\n"
    previous = _serial_marker_count(serial_path, marker)

    for character in line:
        _send_monitor_quick(monitor, "sendkey " + _terminal_key_name(character) + " 25")

    _send_monitor_quick(monitor, "sendkey ret 40")
    _wait_serial_marker(serial_path, marker, previous, process, deadline)
    time.sleep(0.4)


def _send_terminal_sequence(monitor, serial_path, process, deadline):
    initial = [
        "help",
        'echo "Hello, NOVA!"',
        "echo 'quoted [42]'",
        "version",
        "about",
        "history",
        "nosuch",
        'echo "unterminated',
        "clear",
    ]

    for line in initial:
        _type_terminal_line(monitor, serial_path, line, process, deadline)

    shortcut_marker = "[TERMINAL] Ctrl+Alt+T received"
    previous = _serial_marker_count(serial_path, shortcut_marker)
    _send_monitor_quick(monitor, "sendkey ctrl-alt-t 50")
    _wait_serial_marker(
        serial_path, shortcut_marker, previous, process, deadline
    )
    time.sleep(0.4)

    for line in [
        'echo "After clear [OK]"',
        "system",
        "memory",
        "processes",
        "uptime",
        "history",
    ]:
        _type_terminal_line(monitor, serial_path, line, process, deadline)


POINTER_EVENT = re.compile(
    r"\[SESSION\] Pointer event dx=(-?\d+) dy=(-?\d+) buttons=(\d+) "
    r"wheel=(-?\d+) cursor=(\d+),(\d+)\."
)
SESSION_LAUNCH = re.compile(
    r"\[SESSION\] Launching native neutral session, PID (\d+)\."
)
SESSION_READY = re.compile(
    r"\[SESSION\] Neutral session ready, PID (\d+), ABI (0x[0-9a-f]+)\."
)


def _pointer_event_count(serial_path):
    if not serial_path.is_file():
        return 0
    text = serial_path.read_text(encoding="utf-8", errors="replace")
    return len(POINTER_EVENT.findall(text))


def _wait_pointer_event(serial_path, previous, process, deadline):
    while time.monotonic() < deadline:
        if _pointer_event_count(serial_path) > previous:
            return
        if process.poll() is not None:
            raise TerminalInputError("QEMU exited before a pointer event")
        time.sleep(0.1)
    raise TerminalInputError("Timed out waiting for a pointer event")


def _exercise_session_mouse(monitor, serial_path, process, deadline):
    """Inject real PS/2 mouse movement, buttons and wheel through QEMU."""
    steps = (
        ("mouse_move 40 25", "right/down movement"),
        ("mouse_button 1", "left button press"),
        ("mouse_button 0", "left button release"),
        ("mouse_button 2", "right button press"),
        ("mouse_button 0", "right button release"),
        ("mouse_move -25 -15", "left/up movement"),
        ("mouse_move 0 0 1", "wheel movement"),
    )

    for command, label in steps:
        previous = _pointer_event_count(serial_path)
        _send_monitor_quick(monitor, command, 0.1)
        _wait_pointer_event(serial_path, previous, process, deadline)
        time.sleep(0.2)


def _check_session(text, missing, expect_return):
    """Validate the neutral session, pointer input and explicit Terminal handoff."""
    launches = SESSION_LAUNCH.findall(text)
    ready = SESSION_READY.findall(text)
    expected_sessions = 2 if expect_return else 1

    if len(launches) != expected_sessions or len(ready) != expected_sessions:
        p.failed(
            "The neutral session lifecycle count was wrong: expected "
            + str(expected_sessions)
            + ", got launches="
            + str(len(launches))
            + ", ready="
            + str(len(ready))
            + "."
        )
        missing.append("neutral session lifecycle")
    elif any(
        launch_pid != ready_pid or int(abi, 16) != 0x0410
        for launch_pid, (ready_pid, abi) in zip(launches, ready)
    ):
        p.failed("A neutral session PID or syscall ABI version is inconsistent.")
        missing.append("neutral session PID and ABI consistency")
    else:
        p.ok(
            "Neutral session verified: "
            + str(len(launches))
            + " clean launch(es), ABI 0x0410, screen presented"
        )

    if expect_return:
        events = [
            tuple(int(value) for value in match)
            for match in POINTER_EVENT.findall(text)
        ]
        moved_right = any(event[0] > 0 for event in events)
        moved_down = any(event[1] > 0 for event in events)
        moved_left = any(event[0] < 0 for event in events)
        moved_up = any(event[1] < 0 for event in events)
        left_press = any(event[2] & 1 for event in events)
        right_press = any(event[2] & 2 for event in events)
        released = any(event[2] == 0 for event in events)
        wheel_seen = any(event[3] != 0 for event in events)
        positions = {(event[4], event[5]) for event in events}

        missing_pointer = []
        if len(events) < 7:
            missing_pointer.append("at least 7 pointer events")
        if not (moved_right and moved_down):
            missing_pointer.append("right/down pointer movement")
        if not (moved_left and moved_up):
            missing_pointer.append("left/up pointer movement")
        if not left_press or not right_press or not released:
            missing_pointer.append("left/right button press and release")
        if not wheel_seen:
            missing_pointer.append("wheel event")
        if len(positions) < 2:
            missing_pointer.append("cursor position changes")

        if missing_pointer:
            p.failed("The QEMU PS/2 mouse check failed: " + ", ".join(missing_pointer))
            missing.append("QEMU PS/2 mouse pointer events")
        else:
            p.ok(
                "QEMU PS/2 mouse verified: movement, buttons, wheel and cursor repaint ("
                + str(len(events))
                + " events)"
            )

    forbidden = (
        "[SESSION] PANIC",
        "[SESSION] Input poll failed",
        "[SESSION] Surface present failed",
        "[SESSION] SYS_GETPID failed",
        "[SESSION] Surface ownership was not granted",
    )
    bad = [item for item in forbidden if item in text]
    if bad:
        p.failed("The neutral session reported a failure: " + "; ".join(bad))
        missing.append("clean neutral session execution")
    else:
        p.ok("No neutral session failure markers.")

    first_session = text.find("[SESSION] Neutral session ready")
    terminal_launches = [
        match.start()
        for match in re.finditer(r"\[TERMINAL\] Launching native user-space Terminal", text)
    ]

    if not expect_return:
        if terminal_launches:
            p.failed("Terminal launched automatically on a boot that should end at the neutral session.")
            missing.append("no automatic Terminal launch")
        else:
            p.ok("Terminal was not launched automatically; the neutral session remained active")
        return

    shortcut = text.find("[SESSION] Terminal launch requested via Ctrl+Alt+T.")
    supervisor_request = text.find("[SVC] Neutral session requested explicit Terminal launch.")
    closed = text.find("[SVC] Terminal closed cleanly; returning to neutral session.")

    if (
        first_session < 0
        or shortcut < 0
        or supervisor_request < 0
        or closed < 0
        or len(terminal_launches) != 1
        or not (first_session < shortcut < supervisor_request < terminal_launches[0] < closed)
    ):
        p.failed(
            "Terminal was not gated behind the explicit neutral-session shortcut and clean close."
        )
        missing.append("explicit Terminal launch and return")
    else:
        second_ready = text.find("[SESSION] Neutral session ready", closed)
        later_terminal = text.find("[TERMINAL] Launching", closed)
        if second_ready < 0 or later_terminal >= 0:
            p.failed(
                "The neutral session did not resume cleanly after Terminal closed, or Terminal relaunched."
            )
            missing.append("neutral session resume after Terminal close")
        else:
            p.ok(
                "Terminal was absent on normal boot, launched only after Ctrl+Alt+T, "
                "closed cleanly, and the neutral session resumed"
            )


STARTUP_LAUNCH = re.compile(
    r"\[STARTUP\] Launching native startup, PID (\d+)\."
)
STARTUP_READY = re.compile(
    r"\[STARTUP\] Startup overlay ready, PID (\d+), ABI (0x[0-9a-f]+)\."
)


def _check_startup(text, missing):
    """Independently check the ring-3 startup overlay and handoff evidence."""
    launches = STARTUP_LAUNCH.findall(text)
    ready = STARTUP_READY.findall(text)
    supervisor_started = re.findall(
        r"\[SVC\] Supervisor started startup process PID (\d+)\.", text
    )
    ready_sent = text.count("[SVC] Supervisor sent startup READY.")
    complete = text.count("[STARTUP] Startup complete; handing off.")
    exited = text.count("[SVC] Supervisor observed startup exit 0.")

    if (
        len(launches) != 1
        or len(supervisor_started) != 1
        or len(ready) != 1
        or ready_sent != 1
        or complete != 1
        or exited != 1
    ):
        p.failed("The ring-3 startup overlay did not start, complete and hand off once.")
        missing.append("single startup overlay lifecycle")
    elif (
        launches[0] != ready[0][0]
        or launches[0] != supervisor_started[0]
        or int(ready[0][1], 16) != 0x0410
    ):
        p.failed("The startup overlay PID or syscall ABI version is inconsistent.")
        missing.append("startup PID and ABI consistency")
    else:
        p.ok(
            "Ring-3 startup overlay verified: PID "
            + ready[0][0]
            + ", ABI "
            + ready[0][1]
            + ", real progress, clean handoff"
        )

    failures = (
        "[STARTUP] PANIC",
        "[STARTUP] Startup TIMEOUT",
        "[STARTUP] Startup receive failed",
        "[STARTUP] Startup ERROR:",
        "[STARTUP] Surface present failed",
        "[SVC] Supervisor FAILED: startup",
    )
    bad = [item for item in failures if item in text]

    if bad:
        p.failed("The startup overlay reported a failure: " + "; ".join(bad))
        missing.append("clean startup overlay completion")
    else:
        p.ok("No startup overlay failure markers.")


def _check_terminal(text, missing):
    """Independently check the persistent Terminal and command evidence."""
    launches = re.findall(
        r"\[TERMINAL\] Launching native user-space Terminal, PID (\d+)\.", text
    )
    ready = re.findall(
        r"\[TERMINAL\] User-space Terminal ready, PID (\d+), ABI (0x[0-9a-f]+)",
        text,
    )
    prompts = text.count("[TERMINAL] Prompt ready.")

    if len(launches) != 1 or len(ready) != 1 or prompts != 1:
        p.failed(
            "The persistent Terminal did not start exactly once and render one prompt."
        )
        missing.append("single persistent Terminal start and prompt")
    elif launches[0] != ready[0][0] or int(ready[0][1], 16) != 0x0410:
        p.failed("The Terminal PID or syscall ABI version is inconsistent.")
        missing.append("Terminal PID and ABI consistency")
    else:
        p.ok(
            "Persistent Terminal verified: PID "
            + ready[0][0]
            + ", ABI "
            + ready[0][1]
            + ", one prompt, one process"
        )

    shortcut_input = text.count(
        "[INPUT] Shortcut Ctrl+Alt+T: Terminal focus requested (single instance)."
    )
    shortcut_app = text.count(
        "[TERMINAL] Ctrl+Alt+T received; Terminal already focused, single instance retained."
    )

    if shortcut_input != 2 or shortcut_app != 1:
        p.failed(
            "Ctrl+Alt+T was not recognized once to launch Terminal and once while focused in Terminal."
        )
        missing.append("Ctrl+Alt+T shortcut recognition")
    else:
        p.ok(
            "Ctrl+Alt+T launched Terminal from the neutral session and focused the existing Terminal without a duplicate"
        )

    close_input = text.count(
        "[INPUT] Shortcut Ctrl+Alt+Q: Terminal close requested."
    )
    close_app = text.count("[TERMINAL] Close shortcut received; exiting cleanly.")
    if close_input != 1 or close_app != 1:
        p.failed("Ctrl+Alt+Q did not close Terminal exactly once.")
        missing.append("Ctrl+Alt+Q Terminal close shortcut")
    else:
        p.ok("Ctrl+Alt+Q closed Terminal cleanly once")

    expected_lines = [
        "[TERMINAL] Help registry: about clear echo help history memory processes system uptime version",
        "[TERMINAL] Screen: Hello, NOVA!",
        "[TERMINAL] Screen: quoted [42]",
        "[TERMINAL] Screen: After clear [OK]",
        "[TERMINAL] Screen cleared.",
        "[TERMINAL] Unknown command handled safely.",
        "[TERMINAL] Invalid input rejected safely.",
        "[TERMINAL] System displayed.",
        "[TERMINAL] Memory displayed.",
        "[TERMINAL] Processes displayed.",
        "[TERMINAL] Uptime displayed.",
    ]
    missing_lines = [line for line in expected_lines if line not in text]

    if missing_lines:
        p.failed("Terminal command evidence is incomplete: " + "; ".join(missing_lines))
        missing.append("Terminal command evidence")
    else:
        p.ok("help/echo/clear/unknown/invalid and information command evidence matched")

    expected_output = [
        "NOVA OS 0.1 (kernel 0.0.1)",
        "Physical frames:",
        "Kernel heap:",
        "Processes (",
        "STATE running",
        "Uptime:",
        "seconds (TSC",
    ]
    output_missing = [item for item in expected_output if item not in text]

    if output_missing:
        p.failed(
            "Information command output is incomplete: " + "; ".join(output_missing)
        )
        missing.append("Terminal information command output")
    else:
        p.ok("system/memory/processes/uptime command output matched")

    help_commands = [
        "about",
        "clear",
        "echo",
        "help",
        "history",
        "memory",
        "processes",
        "system",
        "uptime",
        "version",
    ]
    help_missing = [
        name
        for name in help_commands
        if ("usage: " + name) not in text or ("  " + name + " ") not in text
    ]

    if help_missing:
        p.failed("help did not list usage for: " + ", ".join(help_missing))
        missing.append("help usage entries")
    else:
        p.ok("help displayed descriptions and usage for all ten registered commands")

    history_rows = re.findall(r"\[TERMINAL\] Screen:\s+(\d+)\s+(.+)", text)
    history_map = {}
    for number, entry in history_rows:
        history_map.setdefault(int(number), entry.strip())

    expected_history = {
        1: "help",
        2: 'echo "Hello, NOVA!"',
        3: "echo 'quoted [42]'",
        4: "version",
        5: "about",
        6: "history",
        7: "nosuch",
        8: 'echo "unterminated',
        9: "clear",
        10: 'echo "After clear [OK]"',
        11: "system",
        12: "memory",
        13: "processes",
        14: "uptime",
        15: "history",
    }
    history_missing = [
        number
        for number, entry in expected_history.items()
        if history_map.get(number) != entry
    ]

    if history_missing:
        p.failed("history did not report the expected bounded entries.")
        missing.append("history command entries")
    else:
        p.ok("history reported prior commands including after clear and invalid input")

    probe_passed = re.findall(
        r"\[SEC\] Security probe passed: (\d+) checks, (\d+) failed\.", text
    )
    probe_failed = (
        "[SEC] Probe FAIL" in text
        or "[SEC] Security probe PANIC" in text
        or "[TERMINAL-TEST] Surface ownership was not granted" in text
        or "[TERMINAL-TEST] Fault did not terminate" in text
        or "[TERMINAL-TEST] Live-owner child probe failed:" in text
        or "[TERMINAL-TEST] Live-owner child probe spawn failed:" in text
    )
    surface_denials = text.count(
        "[SEC] Unauthorized surface present denied: ERROR_PERMISSION."
    )
    keyboard_denials = text.count(
        "[SEC] Unauthorized keyboard read denied: ERROR_PERMISSION."
    )
    live_owner_passes = text.count(
        "[TERMINAL-TEST] Live-owner child probe passed: different PID denied surface and keyboard."
    )
    cross_owner_checks = text.count("[SEC] Cross-process ownership check passed: PID ")
    self_test_passes = text.count("[SEC] Security self-tests passed.")

    if (
        len(probe_passed) != 2
        or any(int(checks) != 43 or int(failed) != 0 for checks, failed in probe_passed)
        or surface_denials != 2
        or keyboard_denials != 2
        or live_owner_passes != 1
        or cross_owner_checks != 1
        or self_test_passes != 1
        or probe_failed
    ):
        p.failed(
            "The ring-3 security probe did not pass every malformed and unauthorized syscall check "
            "both unowned and while a live owner held the services."
        )
        missing.append("ring-3 security probe results")
    else:
        p.ok(
            "ring-3 security probe rejected malformed and unauthorized requests unowned and "
            "against a live owner: 43 checks, 0 failed (2 runs)"
        )

    survivors = text.count("[SEC] Survivor process ran after failed Terminal.")
    cleanup_failed = (
        "[SEC] Security probe cleanup verified: FAILED" in text
        or "[TERMINAL-TEST] Exit test cleanup verified: FAILED" in text
        or "[TERMINAL-TEST] Fault test cleanup verified: FAILED" in text
        or "[SEC] Survivor after exit cleanup verified: FAILED" in text
        or "[SEC] Survivor after fault cleanup verified: FAILED" in text
        or "[SEC] Security self-tests FAILED." in text
    )

    if survivors != 2 or cleanup_failed:
        p.failed(
            "Terminal exit/fault cleanup or the following survivor process check failed."
        )
        missing.append("Terminal exit/fault containment and survivor checks")
    else:
        p.ok(
            "intentional Terminal exit and contained user fault reclaimed resources, "
            "released ownership and allowed two survivor runs"
        )

    if "[TERMINAL] PANIC" in text or "[TERMINAL] Persistent Terminal ended" in text:
        p.failed("The Terminal panicked or ended during the interaction test.")
        missing.append("Terminal fault containment")
    else:
        p.ok("Terminal remained alive with no panic or fault after valid and invalid input")


def _temporary_vars(directory=None):
    handle, name = tempfile.mkstemp(
        prefix="nova-ovmf-vars-",
        suffix=".fd",
        dir=str(directory) if directory is not None else None,
    )
    os.close(handle)
    shutil.copyfile(p.OVMF_VARS, name)
    return Path(name)


def _stop_qemu(process):
    """Stop QEMU and wait for the process to exit."""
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
            p.warn("QEMU did not exit after kill.")


def _command(
    qemu,
    iso,
    serial_path,
    variables,
    display,
    device_test=False,
    machine="q35",
    block_disk=None,
    blkdebug_config=None,
):
    command = [
        str(qemu),
        "-accel",
        "tcg,tb-size=128",
        "-m",
        "512",
        "-machine",
        machine,
        "-cpu",
        "qemu64,+rdrand,+rdseed",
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

    # The monitor uses QEMU's stdin. This avoids a preallocated TCP port and
    # a connection race on slow Windows runners. The production image has one
    # auto-boot entry, so the monitor is used for injected keyboard input and
    # diagnostics, not menu selection. The loaded Limine kernel path is checked
    # independently after boot.
    command.extend(["-monitor", "stdio"])

    if device_test:
        # A disposable, emulated device. The test never uses host hardware.
        command.extend(["-device", "edu"])

    if block_disk is not None:
        # A disposable raw image on a legacy IDE channel. q35 has no built-in
        # legacy IDE function, so the isolated storage-probe fixture adds the
        # compatible PIIX3 IDE device while keeping the q35 ECAM/ACPI hardware
        # profile. The isolated block test uses the i440fx built-in channel.
        drive_file = block_disk.as_posix()
        if blkdebug_config is not None:
            # Keep both names relative and run QEMU from the fixture directory:
            # a Windows drive colon inside blkdebug:config:image is ambiguous.
            drive_file = (
                "blkdebug:"
                + Path(blkdebug_config).name
                + ":"
                + block_disk.name
            )
        if machine == "q35":
            # Attach the disk explicitly to the added PIIX3 IDE function; the
            # built-in q35 AHCI controller owns the default ide.0 bus.
            command.extend(
                [
                    "-device",
                    "piix3-ide,id=novaide",
                    "-drive",
                    "file=" + drive_file + ",format=raw,if=none,id=novadisk",
                    "-device",
                    "ide-hd,drive=novadisk,bus=novaide.0",
                ]
            )
        else:
            command.extend(
                [
                    "-drive",
                    "file="
                    + drive_file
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


def _check_keyboard(text, missing):
    """Check decoded PS/2 key events and counters from the keyboard test."""
    events = KEY_EVENT.findall(text)

    if events != KEYBOARD_EXPECTED_EVENTS:
        p.failed("The PS/2 keyboard event sequence does not match the injected keys.")
        missing.append("PS/2 keyboard event sequence")
    else:
        p.ok(
            "PS/2 keyboard event sequence matched: A, B and Shift+X make/break codes in order"
        )

    irq = KEYBOARD_IRQ_COUNT.findall(text)
    scancode_bytes = KEYBOARD_SCANCODE_BYTES.findall(text)
    event_count = KEYBOARD_KEY_EVENTS.findall(text)
    unsupported = KEYBOARD_UNSUPPORTED.findall(text)
    overflows = KEYBOARD_OVERFLOWS.findall(text)
    modifiers = KEYBOARD_MODIFIERS.findall(text)

    summary_ok = (
        len(irq) == 1
        and int(irq[0]) >= 1
        and scancode_bytes == ["8"]
        and event_count == ["8"]
        and unsupported == ["0"]
        and overflows == ["0"]
        and modifiers == [("no", "no", "no")]
    )

    if not summary_ok:
        p.failed("The PS/2 keyboard counters or final modifier state are invalid.")
        missing.append("PS/2 keyboard counters and modifier state")
    else:
        p.ok(
            "PS/2 keyboard counters matched: IRQ interrupts "
            + irq[0]
            + ", 8 scan-code bytes, 8 events, no overflow, modifiers released"
        )


def _check_scheduling_blocking(text, missing):
    """Check blocking, wake-up, timer, cleanup and FPU-containment markers."""
    counts = {marker: text.count(marker) for marker in SCHED_BLOCKING_REQUIRED}
    bad_counts = [marker for marker, count in counts.items() if count != 1]

    if bad_counts:
        p.failed(
            "The scheduler blocking tests did not print each required marker once: "
            + ", ".join(bad_counts)
        )
        missing.extend(bad_counts)
    else:
        p.ok(
            "Scheduler blocking and timer markers each appeared once "
            "(blocking input, copy fault, revocation, blocked frame, sleep, idle, "
            "sleeping cleanup, blocked cleanup, FPU)"
        )

    failed_markers = SCHED_BLOCKING_FAILED.findall(text)

    if failed_markers:
        p.failed(
            "A scheduler blocking test reported failure: "
            + ", ".join(failed_markers)
        )
        missing.append("scheduler blocking test pass")
    else:
        p.ok("No scheduler blocking test reported FAILED")

    fallback_count = text.count(_SCHED_BLOCKING_FALLBACK_MARKER)

    if fallback_count:
        p.failed(
            "The QEMU boot test used the blocking-input timeout fallback instead of injected keyboard input."
        )
        missing.append("injected keyboard input path without timeout fallback")
    else:
        p.ok(
            "Blocking input wake used injected keyboard input; timeout fallback was not used"
        )

    wait_active = SCHED_BLOCKING_WAIT_ACTIVE.findall(text)

    if len(wait_active) != 1:
        p.failed("The keyboard reader did not enter exactly one blocking wait.")
        missing.append("single keyboard blocking wait")
    else:
        pid_text, task_text = wait_active[0]
        if int(pid_text) == 0 or int(task_text) == 0:
            p.failed("The keyboard blocking wait reported PID 0 or task 0.")
            missing.append("valid keyboard blocking wait owner")
        else:
            p.ok(
                "Keyboard reader blocked: PID "
                + pid_text
                + ", task "
                + task_text
            )

    positions = [text.find(marker) for marker in SCHED_BLOCKING_ORDER]

    if any(position < 0 for position in positions) or positions != sorted(positions):
        p.failed("The scheduler blocking markers are missing or out of order.")
        missing.append("ordered scheduler blocking markers")
    else:
        p.ok(
            "Scheduler blocking order verified: reader blocked, survivor ran, "
            "event delivered, fault paths contained, sleep/idle passed"
        )


def _check_concurrent_user(
    text, missing, require_terminal_security=False, scheduler_blocking=False
):
    """Independently verify the concurrent user process preemption evidence."""
    created_a = SCHED_CREATED_A.findall(text)
    created_b = SCHED_CREATED_B.findall(text)
    preemptions = SCHED_PREEMPTIONS.findall(text)
    exit_codes = SCHED_EXIT_CODES.findall(text)

    if len(created_a) != 1 or len(created_b) != 1:
        p.failed("The concurrent user processes did not print one creation line each.")
        missing.append("concurrent user process creation lines")
    elif len(preemptions) != 1 or int(preemptions[0]) < 6:
        p.failed("The concurrent user test did not report at least six timer preemptions.")
        missing.append("concurrent user timer preemptions")
    elif len(exit_codes) != 1:
        p.failed("The concurrent user test did not print one exit-code pair.")
        missing.append("concurrent user exit codes")
    else:
        pid_a = int(created_a[0])
        pid_b = int(created_b[0])
        code_a, code_b = (int(exit_codes[0][0]), int(exit_codes[0][1]))

        if pid_a == pid_b or code_a != pid_a + 10 or code_b != pid_b + 10:
            p.failed("The concurrent user exit codes do not match PID + 10.")
            missing.append("concurrent user exit code derivation")
        else:
            p.ok(
                "Concurrent user processes verified: PIDs "
                + str(pid_a)
                + "/"
                + str(pid_b)
                + ", "
                + preemptions[0]
                + " timer preemptions, exit codes "
                + str(code_a)
                + "/"
                + str(code_b)
            )

    df_writes = text.count("[USER] DF=1 test")

    if df_writes != 2:
        p.failed("The DF=1 SYS_WRITE regression test did not produce two user outputs.")
        missing.append("DF=1 SYS_WRITE regression output")
    else:
        p.ok("DF=1 SYS_WRITE regression test produced one output per concurrent process.")

    fpu_markers = text.count("[SCHED] User FPU/SSE isolation: passed.")

    if fpu_markers != 1:
        p.failed("The user FPU/SSE isolation test did not report one pass.")
        missing.append("user FPU/SSE isolation")
    else:
        p.ok("User FPU/SSE isolation passed under timer preemption.")

    counters = SPAWN_COUNTERS.findall(text)
    spawned = SPAWNED_CHILD.findall(text)
    parent = SPAWN_PARENT_CREATED.findall(text)
    child = SPAWN_CHILD_CREATED.findall(text)
    orphan_t = ORPHAN_PARENT_T_CREATED.findall(text)
    orphan_u = ORPHAN_PARENT_U_CREATED.findall(text)
    wait_parents = WAIT_PARENT_CREATED.findall(text)
    sleep_cleanup_parents = CLEANUP_PARENT_CREATED.findall(text)
    blocked_cleanup_parents = CLEANUP_BLOCKED_PARENT_CREATED.findall(text)
    orphan_cleanups = ORPHAN_CLEANUP.findall(text)
    orphan_counters = ORPHAN_COUNTERS.findall(text)
    exit_test_pids = re.findall(
        r"\[TERMINAL-TEST\] Launching Terminal exit test, PID (\d+)\.", text
    )
    if require_terminal_security:
        has_terminal_security = True
        exit_test_launch_ok = len(exit_test_pids) == 1
    else:
        has_terminal_security = len(exit_test_pids) > 0
        exit_test_launch_ok = len(exit_test_pids) <= 1
    exit_test_pid = exit_test_pids[0] if len(exit_test_pids) == 1 else None
    spawn_passes = text.count("[PROCESS] Spawn test passed.")
    spawn_reclaimed = text.count("[PROCESS] Spawn test frames reclaimed: yes")
    orphan_passes = text.count("[PROCESS] Orphan lifecycle test passed.")
    orphan_reclaimed = text.count("[PROCESS] Orphan lifecycle test frames reclaimed: yes")
    ppid_exact = text.count("[USER] ppid exact")
    child_runs = text.count("[USER] spawn child")

    if len(counters) != 1 or len(parent) != 1:
        p.failed("The spawn test did not print one counter line and one spawn parent.")
        missing.append("spawn test evidence")
    elif counters[0][0] != str(SPAWN_TEST_CHILDREN) or counters[0][1] != str(
        SPAWN_TEST_CHILDREN
    ) or int(counters[0][2]) < 1:
        p.failed(
            "The spawn counters did not record "
            + str(SPAWN_TEST_CHILDREN)
            + " spawns, "
            + str(SPAWN_TEST_CHILDREN)
            + " waits and at least one yield."
        )
        missing.append("spawn test counters")
    elif (
        len(child) != SPAWNED_TOTAL
        or len(spawned)
        != SPAWNED_TOTAL
        + (1 if has_terminal_security else 0)
        + (3 if scheduler_blocking else 0)
    ):
        p.failed(
            "The spawn/orphan tests did not create and spawn exactly "
            + str(SPAWNED_TOTAL)
            + " test child images"
            + (" plus one Terminal live-owner probe child" if has_terminal_security else "")
            + (
                " plus one wait-idle child, one cleanup-sleeping child and one "
                "cleanup-blocked child"
                if scheduler_blocking
                else ""
            )
            + "."
        )
        missing.append("spawn process creation records")
    elif len(orphan_t) != ORPHAN_TEST_CYCLES // 2 or len(orphan_u) != ORPHAN_TEST_CYCLES // 2:
        p.failed("The orphan lifecycle test did not create its four parent images.")
        missing.append("orphan parent creation records")
    elif spawn_passes != 1 or spawn_reclaimed != 1:
        p.failed("The spawn test did not pass or did not reclaim its child frames.")
        missing.append("spawn test completion")
    elif orphan_passes != 1 or orphan_reclaimed != 1:
        p.failed(
            "The orphan lifecycle test did not pass or did not reclaim frames."
        )
        missing.append("orphan lifecycle test completion")
    elif orphan_counters != [
        (str(ORPHAN_TEST_CYCLES), str(ORPHAN_TEST_CYCLES), "0")
    ]:
        p.failed("The orphan lifecycle counters did not report four clean reaps.")
        missing.append("orphan lifecycle counters")
    else:
        spawn_parent = parent[0]
        orphan_parents = list(orphan_t) + list(orphan_u)
        expected_parents = set(orphan_parents) | {spawn_parent}
        wait_parent_set = set(wait_parents)
        sleep_cleanup_parent_set = set(sleep_cleanup_parents)
        blocked_cleanup_parent_set = set(blocked_cleanup_parents)
        test_spawned = [entry for entry in spawned if entry[1] in expected_parents]
        wait_spawned = [
            entry for entry in spawned if entry[1] in wait_parent_set
        ]
        sleep_cleanup_spawned = [
            entry for entry in spawned if entry[1] in sleep_cleanup_parent_set
        ]
        blocked_cleanup_spawned = [
            entry for entry in spawned if entry[1] in blocked_cleanup_parent_set
        ]
        live_probe_spawned = [
            entry
            for entry in spawned
            if entry[1] not in expected_parents
            and entry[1] not in wait_parent_set
            and entry[1] not in sleep_cleanup_parent_set
            and entry[1] not in blocked_cleanup_parent_set
        ]
        spawned_children = [entry[0] for entry in test_spawned]
        spawned_parents = [entry[1] for entry in test_spawned]
        child_set = set(child)
        wait_spawn_ok = (
            len(wait_parents) == 1
            and len(wait_spawned) == 1
            and wait_spawned[0][1] == wait_parents[0]
            and int(wait_spawned[0][0]) > int(wait_parents[0])
            if scheduler_blocking
            else not wait_parents and not wait_spawned
        )
        sleep_cleanup_spawn_ok = (
            len(sleep_cleanup_parents) == 1
            and len(sleep_cleanup_spawned) == 1
            and sleep_cleanup_spawned[0][1] == sleep_cleanup_parents[0]
            and int(sleep_cleanup_spawned[0][0]) > int(sleep_cleanup_parents[0])
            if scheduler_blocking
            else not sleep_cleanup_parents and not sleep_cleanup_spawned
        )
        blocked_cleanup_spawn_ok = (
            len(blocked_cleanup_parents) == 1
            and len(blocked_cleanup_spawned) == 1
            and blocked_cleanup_spawned[0][1] == blocked_cleanup_parents[0]
            and int(blocked_cleanup_spawned[0][0]) > int(blocked_cleanup_parents[0])
            if scheduler_blocking
            else not blocked_cleanup_parents and not blocked_cleanup_spawned
        )

        spawn_counts = {
            pid: sum(1 for child_pid, parent_pid in test_spawned if parent_pid == pid)
            for pid in expected_parents
        }
        cleanup_parents = [entry[2] for entry in orphan_cleanups]
        expected_orphan_cleanup_parents = set(orphan_parents) | (
            (sleep_cleanup_parent_set | blocked_cleanup_parent_set)
            if scheduler_blocking
            else set()
        )
        expected_orphan_cleanup_count = ORPHAN_TEST_CYCLES + (
            2 if scheduler_blocking else 0
        )

        if not wait_spawn_ok:
            p.failed(
                "The wait-idle test did not create exactly one parent and spawn one sleeping child."
                if scheduler_blocking
                else "An unexpected wait-parent spawn appeared without scheduler blocking tests."
            )
            missing.append("wait-idle test spawn ownership")
        elif not sleep_cleanup_spawn_ok:
            p.failed(
                "The cleanup-while-sleeping test did not create exactly one parent and spawn one sleeping child."
                if scheduler_blocking
                else "An unexpected cleanup-parent spawn appeared without scheduler blocking tests."
            )
            missing.append("cleanup-sleeping test spawn ownership")
        elif not blocked_cleanup_spawn_ok:
            p.failed(
                "The cleanup-while-blocked test did not create exactly one parent and spawn one blocked child."
                if scheduler_blocking
                else "An unexpected blocked-cleanup parent spawn appeared without scheduler blocking tests."
            )
            missing.append("cleanup-blocked test spawn ownership")
        elif has_terminal_security and (
            not exit_test_launch_ok
            or exit_test_pid is None
            or len(test_spawned) != SPAWNED_TOTAL
            or len(live_probe_spawned) != 1
            or live_probe_spawned[0][1] != exit_test_pid
            or int(live_probe_spawned[0][0]) <= int(exit_test_pid)
        ):
            p.failed(
                "The live-owner probe spawn was not the single extra child of the Terminal exit test."
            )
            missing.append("live-owner probe spawn ownership")
        elif not has_terminal_security and (
            not exit_test_launch_ok
            or len(test_spawned) != SPAWNED_TOTAL
            or live_probe_spawned
        ):
            p.failed(
                "An unexpected extra child spawn appeared without the Terminal security lifecycle."
            )
            missing.append("unexpected extra child spawn")
        elif (
            len(set(spawned_children)) != SPAWNED_TOTAL
            or set(spawned_children) != child_set
            or len(spawned_parents) != SPAWNED_TOTAL
            or set(spawned_parents) != expected_parents
        ):
            p.failed(
                "The spawned child PIDs do not match the child creation records and parent roots."
            )
            missing.append("spawn parent/child relationship")
        elif any(int(child_pid) <= int(parent_pid) for child_pid, parent_pid in spawned):
            p.failed("A spawned child PID was not greater than its parent PID.")
            missing.append("spawn PID ordering")
        elif spawn_counts.get(spawn_parent) != SPAWN_TEST_CHILDREN or any(
            spawn_counts.get(pid) != 1 for pid in orphan_parents
        ):
            p.failed("The spawn and orphan parent child counts do not match the tests.")
            missing.append("spawn per-parent child counts")
        elif len(orphan_cleanups) != expected_orphan_cleanup_count or any(
            reaped != "1" or failed != "0" for reaped, failed, _pid in orphan_cleanups
        ):
            p.failed("Every orphan/cleanup parent exit did not reap exactly one descendant cleanly.")
            missing.append("orphan cleanup records")
        elif set(cleanup_parents) != expected_orphan_cleanup_parents or len(set(cleanup_parents)) != len(
            expected_orphan_cleanup_parents
        ):
            p.failed("Orphan/cleanup parent PIDs do not match the expected parent images.")
            missing.append("orphan cleanup ownership")
        elif child_runs != SPAWNED_CHILD_RUNS or ppid_exact != SPAWNED_CHILD_RUNS:
            p.failed(
                "The exact-PPID child marker did not appear once for each scheduled child."
            )
            missing.append("exact SYS_GETPPID child verification")
        else:
            p.ok(
                "Spawn/wait/yield verified: parent PID "
                + spawn_parent
                + ", "
                + str(SPAWN_TEST_CHILDREN)
                + " sequential children, yields "
                + counters[0][2]
                + ", frames reclaimed"
            )
            p.ok(
                "Orphan/cleanup parent exits reaped "
                + str(expected_orphan_cleanup_count)
                + " descendants cleanly, and "
                + str(SPAWNED_CHILD_RUNS)
                + " scheduled children checked exact parent PIDs"
            )

    all_fault_lines = CONCURRENT_USER_FAULT.findall(text)
    all_faults = INVALID_USER_FRAME_FAULT.findall(text)
    invalid_frame_errors = [
        rip for rip in all_faults if 0x6003D80000 <= int(rip, 16) < 0x6003D81000
    ]
    saved_frame_errors = [rip for rip in all_faults if int(rip, 16) == 0x0000800000000000]
    invalid_start = text.count("[PROCESS] Invalid user frame test started.")
    invalid_passes = text.count("[PROCESS] Invalid user frame test passed.")
    invalid_reclaimed = text.count(
        "[PROCESS] Invalid user frame test frames reclaimed: yes"
    )

    if len(invalid_frame_errors) != 1:
        p.failed(
            "The invalid live timer-frame user stack pointer did not cause exactly one contained vector 0xd user fault."
        )
        missing.append("invalid user frame containment")
    elif invalid_start != 1 or invalid_passes != 1 or invalid_reclaimed != 1:
        p.failed("The invalid user frame test did not pass or reclaim its frames.")
        missing.append("invalid user frame test completion")
    else:
        p.ok(
            "Invalid live timer-frame user stack pointer contained: vector 0xd at RIP 0x"
            + invalid_frame_errors[0]
            + ", offending task terminated, frames reclaimed"
        )

    saved_start = text.count("[PROCESS] Invalid saved slot frame test started.")
    saved_passes = text.count("[PROCESS] Invalid saved slot frame test passed.")
    saved_reclaimed = text.count(
        "[PROCESS] Invalid saved slot frame test frames reclaimed: yes"
    )

    saved_rejections = text.count("[SCHED] Saved slot frame rejected before resume.")
    terminal_fault_lines = text.count("[SCHED] Concurrent user fault: vector 0xe,")
    terminal_fault_address = text.count(
        "[SCHED] Concurrent user fault: vector 0xe, error 0x6, address 0x6002000000,"
    )
    terminal_fault_status = text.count(
        "[TERMINAL-TEST] Terminal fault test: exit code 9223372036854775822, contained faults 1"
    )
    expected_fault_count = (3 if has_terminal_security else 2) + (
        2 if scheduler_blocking else 0
    )
    expected_invalid_faults = 2 + (2 if scheduler_blocking else 0)
    expected_terminal_faults = 1 if has_terminal_security else 0

    if (
        len(all_fault_lines) != expected_fault_count
        or len(all_faults) != expected_invalid_faults
        or terminal_fault_lines != expected_terminal_faults
        or terminal_fault_address != expected_terminal_faults
        or terminal_fault_status != expected_terminal_faults
        or len(saved_frame_errors) != 1
    ):
        p.failed(
            "The corrupted saved-slot resume frame did not cause exactly one contained vector 0xd user fault, "
            "the Terminal security lifecycle did not match its expected faults, or an unexpected concurrent-user fault occurred."
        )
        missing.append("invalid saved-slot frame containment")
    elif saved_start != 1 or saved_passes != 1 or saved_reclaimed != 1 or saved_rejections != 1:
        p.failed("The invalid saved-slot frame test did not pass or reclaim its frames.")
        missing.append("invalid saved-slot frame test completion")
    else:
        p.ok(
            "Corrupted saved-slot resume frame contained: vector 0xd at RIP 0x"
            + saved_frame_errors[0]
            + ", offending task terminated, frames reclaimed"
        )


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


def _gpt_header(current_lba, backup_lba, entries_lba, entries_crc, last_usable=GPT_LAST_USABLE_LBA):
    header = bytearray(512)
    struct.pack_into(
        "<8sIIIIQQQQ16sQIII",
        header,
        0,
        b"EFI PART",
        0x00010000,
        92,
        0,
        0,
        current_lba,
        backup_lba,
        34,
        last_usable,
        bytes([0x42]) * 16,
        entries_lba,
        128,
        128,
        entries_crc,
    )
    crc = binascii.crc32(header[:92]) & 0xFFFFFFFF
    struct.pack_into("<I", header, 16, crc)
    return header


def _partition_payload(lba, multiplier, step, bias):
    """Return one deterministic 512-byte payload block for an absolute LBA."""
    return bytes(
        (lba * multiplier + offset * step + bias) & 0xFF for offset in range(512)
    )


def _add_gpt_partition(entries, index, type_guid, unique_guid, first_lba, last_lba, label):
    """Write one GPT entry into the 128-entry array."""
    offset = index * 128
    entries[offset:offset + 16] = type_guid
    entries[offset + 16:offset + 32] = unique_guid
    struct.pack_into("<QQQ", entries, offset + 32, first_lba, last_lba, 0)
    encoded = label.encode("utf-16le")
    entries[offset + 56:offset + 56 + len(encoded)] = encoded


def _fat_boot_sector(
    *,
    total16,
    fat16,
    root_entries,
    total32=0,
    fat32=0,
    reserved=1,
    fats=2,
    sectors_per_cluster=1,
    ext_flags=0,
    fs_type_label=b"",
    fs_type_offset=54,
):
    """Build one deterministic 512-byte FAT boot sector from explicit fields."""
    sector = bytearray(512)
    struct.pack_into("<H", sector, 11, 512)
    sector[13] = sectors_per_cluster
    struct.pack_into("<H", sector, 14, reserved)
    sector[16] = fats
    struct.pack_into("<H", sector, 17, root_entries)
    struct.pack_into("<H", sector, 19, total16)
    sector[21] = 0xF8
    struct.pack_into("<H", sector, 22, fat16)
    struct.pack_into("<I", sector, 28, 0)
    struct.pack_into("<I", sector, 32, total32)
    struct.pack_into("<I", sector, 36, fat32)
    struct.pack_into("<H", sector, 40, ext_flags)
    if fs_type_label:
        if len(fs_type_label) != 8:
            raise ValueError("FAT filesystem type label must be 8 bytes")
        sector[fs_type_offset:fs_type_offset + 8] = fs_type_label
    sector[510:512] = b"\x55\xaa"
    return sector


def _fat32_boot_sector():
    """Build the FAT32 fixture's primary boot sector."""
    sector = _fat_boot_sector(
        total16=0,
        fat16=0,
        root_entries=0,
        total32=66581,
        fat32=512,
        reserved=32,
        ext_flags=0x0081,
        fs_type_label=b"FAT32   ",
        fs_type_offset=82,
    )
    struct.pack_into("<H", sector, 42, 0)
    struct.pack_into("<I", sector, 44, 2)
    struct.pack_into("<H", sector, 48, 1)
    struct.pack_into("<H", sector, 50, 6)
    return sector


def _fat32_fsinfo_sector():
    """Build the FAT32 fixture's FSInfo sector with valid cached values."""
    sector = bytearray(512)
    struct.pack_into("<I", sector, 0, 0x41615252)
    struct.pack_into("<I", sector, 484, 0x61417272)
    struct.pack_into("<I", sector, 488, 65500)
    struct.pack_into("<I", sector, 492, 2)
    struct.pack_into("<I", sector, 508, 0xAA550000)
    return sector


def _set_fat12_entry(table, index, value):
    """Write one packed FAT12 entry without changing its neighbour."""
    offset = index + index // 2

    if index & 1:
        table[offset] = (table[offset] & 0x0F) | ((value & 0x0F) << 4)
        table[offset + 1] = (value >> 4) & 0xFF
    else:
        table[offset] = value & 0xFF
        table[offset + 1] = (table[offset + 1] & 0xF0) | ((value >> 8) & 0x0F)


def _set_fat16_entry(table, index, value):
    """Write one little-endian FAT16 entry."""
    struct.pack_into("<H", table, index * 2, value)


def _set_fat32_entry(table, index, value):
    """Write one little-endian FAT32 entry."""
    struct.pack_into("<I", table, index * 4, value)


def _file_pattern(seed, length):
    """Return deterministic expected content for one file fixture."""
    return bytes((seed + index * 7) & 0xFF for index in range(length))


FAT_FILE_CONTENT = {
    "SMALL.BIN": b"NOVA-OS-FILE!",
    "MULTI.BIN": _file_pattern(5, 1024),
    "FRAG.BIN": _file_pattern(11, 1100),
    "EMPTY.BIN": b"",
}

FAT_FILE_CHAINS = {
    "SMALL.BIN": 1,
    "MULTI.BIN": 2,
    "FRAG.BIN": 4,
    "EMPTY.BIN": 0,
}

FAT_INNER_CONTENT = _file_pattern(17, 300)
FAT_DEEP_CONTENT = _file_pattern(23, 600)
FAT_LEAF_CONTENT = _file_pattern(29, 17)

FAT_PATH_EXPECTED = {
    "root-short": ("SMALL.BIN", FAT_FILE_CONTENT["SMALL.BIN"], FAT_FILE_CHAINS["SMALL.BIN"]),
    "root-long": ("HELLO.TXT", b"", 0),
    "one-dir-short": ("INNER.TXT", FAT_INNER_CONTENT, 1),
    "one-dir-long": ("INNER.TXT", FAT_INNER_CONTENT, 1),
    "nested": ("DEEP.BIN", FAT_DEEP_CONTENT, 2),
    "deep": ("LEAF.BIN", FAT_LEAF_CONTENT, 1),
}

FAT_PATH_FAIL_EXPECTED = {
    "missing": "not-found",
    "through-file": "not-a-directory",
    "malformed-directory": "directory-bad-cluster",
    "open-directory": "is-directory",
    "open-root": "is-directory",
    "bad-file-chain": "file-bad-cluster",
    "dot-dot": "invalid-dot-dot",
}


def _fat12_tables():
    """Return the two FAT12 copies used by the chain fixture."""
    valid = bytearray(512)
    _set_fat12_entry(valid, 0, 0xFF8)
    _set_fat12_entry(valid, 1, 0xFFF)
    for index, value in (
        (2, 3), (3, 4), (4, 0xFFF), (5, 0), (6, 0xFF0), (7, 0xFF7),
        (8, 8), (9, 10), (10, 9), (12, 50),             (14, 15), (15, 0), (16, 17), (17, 0xFF2),
            (18, 19), (19, 0xFF7), (20, 0xFFF), (48, 0xFFF), (49, 0xFFF),
            (21, 0xFFF), (22, 23), (23, 0xFFF), (24, 27), (25, 26), (26, 0xFFF), (27, 25),
            (28, 0xFFF), (29, 0xFFF), (30, 31), (31, 0xFFF), (32, 0xFFF), (33, 0xFFF),

    ):
        _set_fat12_entry(valid, index, value)

    other = bytearray(512)
    _set_fat12_entry(other, 0, 0xFF8)
    _set_fat12_entry(other, 1, 0xFFF)
    _set_fat12_entry(other, 2, 0xFF7)
    return valid, other


def _fat16_tables():
    """Return the two FAT16 copies used by the chain fixture."""
    valid = bytearray(17 * 512)
    _set_fat16_entry(valid, 0, 0xFFF8)
    _set_fat16_entry(valid, 1, 0xFFFF)
    for index, value in (
        (2, 3), (3, 4), (4, 0xFFFF), (5, 0), (6, 0xFFF0),
        (7, 0xFFF7), (8, 8), (12, 5000), (14, 15), (15, 0),
        (16, 17), (17, 0xFFF2), (18, 19), (19, 0xFFF7),
        (20, 0xFFFF), (48, 0xFFFF), (49, 0xFFFF), (4097, 0xFFFF),
        (21, 0xFFFF), (22, 23), (23, 0xFFFF), (24, 27), (25, 26), (26, 0xFFFF), (27, 25),
        (28, 0xFFFF), (29, 0xFFFF), (30, 31), (31, 0xFFFF), (32, 0xFFFF), (33, 0xFFFF),
    ):
        _set_fat16_entry(valid, index, value)

    other = bytearray(valid)
    _set_fat16_entry(other, 2, 0xFFF7)
    return valid, other


def _fat32_tables():
    """Return the two FAT32 copies; the active copy is copy one."""
    inactive = bytearray(512 * 512)
    _set_fat32_entry(inactive, 0, 0x0FFFFFF8)
    _set_fat32_entry(inactive, 1, 0x0FFFFFFF)
    _set_fat32_entry(inactive, 2, 0x0FFFFFF7)

    active = bytearray(512 * 512)
    _set_fat32_entry(active, 0, 0x0FFFFFF8)
    _set_fat32_entry(active, 1, 0x0FFFFFFF)
    for index, value in (
        (2, 3), (3, 4), (4, 0x0FFFFFFF), (5, 0), (6, 0x0FFFFFF0),
        (7, 0x0FFFFFF7), (12, 70000), (13, 0xA0000002),
        (14, 15), (15, 0), (16, 17), (17, 0x0FFFFFF2),
        (18, 19), (19, 0x0FFFFFF7), (20, 0x0FFFFFFF),
        (48, 0x0FFFFFFF), (49, 0x0FFFFFFF), (65526, 0x0FFFFFFF),
        (21, 0x0FFFFFFF), (22, 23), (23, 0x0FFFFFFF), (24, 27), (25, 26), (26, 0x0FFFFFFF), (27, 25),
        (28, 0x0FFFFFFF), (29, 0x0FFFFFFF), (30, 31), (31, 0x0FFFFFFF), (32, 0x0FFFFFFF), (33, 0x0FFFFFFF),
    ):
        _set_fat32_entry(active, index, value)

    return inactive, active


def _directory_entry(name, attributes, cluster=0, size=0):
    """Build one deterministic 32-byte directory entry."""
    entry = bytearray(32)
    entry[:11] = name
    entry[11] = attributes
    struct.pack_into("<H", entry, 20, (cluster >> 16) & 0xFFFF)
    struct.pack_into("<H", entry, 26, cluster & 0xFFFF)
    struct.pack_into("<I", entry, 28, size)
    return bytes(entry)


def _deleted_entry(name):
    """Build one deleted directory entry."""
    entry = bytearray(_directory_entry(name, 0x20))
    entry[0] = 0xE5
    return bytes(entry)


def _write_directory_sector(data, first_lba, relative_sector, entries):
    """Write directory slots into one sector, filling unused slots as deleted."""
    offset = (first_lba + relative_sector) * 512
    data[offset:offset + 512] = b"\xe5" * 512

    for slot, entry in enumerate(entries):
        if entry is None:
            continue

        start = offset + slot * 32
        data[start:start + 32] = entry


LFN_OFFSETS = (1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30)


def _short_name_checksum(name):
    """Return the FAT long-name checksum of one stored eleven-byte name."""
    total = 0

    for byte in name:
        total = (((total & 1) << 7) + (total >> 1) + byte) & 0xFF

    return total


def _lfn_slots(short_name, long_name):
    """Build the long-name slots for one short entry, in on-disk order."""
    encoded = long_name.encode("utf-16-le")
    units = [
        int.from_bytes(encoded[offset:offset + 2], "little")
        for offset in range(0, len(encoded), 2)
    ]
    count = (len(units) + 12) // 13 or 1
    padded = list(units)

    if len(units) % 13:
        padded.append(0)

    padded.extend([0xFFFF] * (count * 13 - len(padded)))
    checksum = _short_name_checksum(short_name)
    slots = []

    for ordinal in range(count, 0, -1):
        entry = bytearray(32)
        entry[0] = ordinal | (0x40 if ordinal == count else 0)
        entry[11] = 0x0F
        entry[13] = checksum

        for index, offset in enumerate(LFN_OFFSETS):
            struct.pack_into("<H", entry, offset, padded[(ordinal - 1) * 13 + index])

        slots.append(bytes(entry))

    return slots


def _root_slots(subdir_cluster):
    """Build the shared root layout up to and including its terminator."""
    slots = [
        _directory_entry(b"NOVA       ", 0x08),
        _deleted_entry(b"GONE    TXT"),
        *_lfn_slots(b"HELLO   TXT", "Café Menu.txt"),
        _directory_entry(b"HELLO   TXT", 0x20),
        _directory_entry(b"DATA    BIN", 0x20, 20, 5),
        _directory_entry(b"SUBDIR     ", 0x10, subdir_cluster, 0),
        _directory_entry(b"SYSTEM  SYS", 0x27),
    ]
    slots.extend(_deleted_entry(b"GONE    TXT") for _ in range(8))
    slots.extend(_lfn_slots(b"TAIL    TXT", "Cross Sector Long Name.txt"))
    slots.append(_directory_entry(b"TAIL    TXT", 0x20))
    slots.append(_directory_entry(b"SMALL   BIN", 0x20, 21, 13))
    slots.append(_directory_entry(b"MULTI   BIN", 0x20, 22, 1024))
    slots.append(_directory_entry(b"FRAG    BIN", 0x20, 24, 1100))
    slots.append(_directory_entry(b"EMPTY   BIN", 0x20, 0, 0))
    slots.append(_directory_entry(b"BADCHAINBIN", 0x20, 18, 600))
    slots.append(_directory_entry(b"BADDIR     ", 0x10, 7, 0))
    slots.append(bytes(32))
    return slots


def _subdir_slots(subdir_cluster):
    """Build dot entries and the long-name entry of one subdirectory."""
    slots = [
        _directory_entry(b".          ", 0x10, subdir_cluster),
        _directory_entry(b"..         ", 0x10),
    ]
    slots.extend(_lfn_slots(b"INNER   TXT", "Rocket 🚀 Launch.bin"))
    slots.append(_directory_entry(b"INNER   TXT", 0x20, 28, 300))
    slots.append(_directory_entry(b"NESTED     ", 0x10, 29, 0))
    return slots


def _nested_slots(subdir_cluster):
    """Build the second-level directory with its file and nested directory."""
    slots = [
        _directory_entry(b".          ", 0x10, 29),
        _directory_entry(b"..         ", 0x10, subdir_cluster),
        _directory_entry(b"DEEP    BIN", 0x20, 30, 600),
        _directory_entry(b"LEVEL2     ", 0x10, 32, 0),
    ]
    slots.append(bytes(32))
    return slots


def _level2_slots():
    """Build the third-level directory with its regular file."""
    slots = [
        _directory_entry(b".          ", 0x10, 32),
        _directory_entry(b"..         ", 0x10, 29),
        _directory_entry(b"LEAF    BIN", 0x20, 33, 17),
    ]
    slots.append(bytes(32))
    return slots


def _subdir_tail_slots():
    """Build the third sector of the FAT12 and FAT16 subdirectories."""
    slots = _lfn_slots(b"LAST    BIN", "A Rather Long Subdirectory Name.bin")
    slots.append(_directory_entry(b"LAST    BIN", 0x20))
    slots.append(bytes(32))
    return slots


def _malformed_slots():
    """Build a long-name sequence whose checksum cannot match its short entry."""
    slots = _lfn_slots(b"HELLO   TXT", "Wrong Checksum.txt")
    slots.append(_directory_entry(b"BADCHK  TXT", 0x20))
    slots.append(bytes(32))
    return slots


def _write_fat_directories(data):
    """Populate the FAT12, FAT16 and FAT32 root and subdirectory fixtures."""
    for variant, first_lba, subdir_cluster in (
        ("FAT12", FAT12_FIRST_LBA, 2),
        ("FAT16", FAT16_FIRST_LBA, 2),
        ("FAT32", FAT32_FIRST_LBA, 48),
    ):
        info = FAT_EXPECTED[variant]
        first_data = info["first_data_sector"]

        if variant == "FAT32":
            first_root = first_data
        else:
            first_root = info["reserved"] + info["fats"] * info["fat_sectors"]

        root = _root_slots(subdir_cluster)
        _write_directory_sector(data, first_lba, first_root, root[:16])
        _write_directory_sector(data, first_lba, first_root + 1, root[16:])

        subdir = first_data + subdir_cluster - 2
        subdir_slots = _subdir_slots(subdir_cluster)

        if variant == "FAT32":
            _write_directory_sector(data, first_lba, subdir, subdir_slots + [bytes(32)])
        else:
            _write_directory_sector(data, first_lba, subdir, subdir_slots)
            _write_directory_sector(data, first_lba, subdir + 1, [])
            _write_directory_sector(data, first_lba, subdir + 2, _subdir_tail_slots())

        _write_directory_sector(
            data, first_lba, first_data + 29 - 2, _nested_slots(subdir_cluster)
        )
        _write_directory_sector(data, first_lba, first_data + 32 - 2, _level2_slots())

        malformed_cluster = 49 if variant == "FAT32" else 48
        _write_directory_sector(
            data, first_lba, first_data + malformed_cluster - 2, _malformed_slots()
        )


def _write_fat_file_clusters(data):
    """Write deterministic file contents and guard bytes into the FAT fixtures."""
    small = FAT_FILE_CONTENT["SMALL.BIN"]
    multi = FAT_FILE_CONTENT["MULTI.BIN"]
    frag = FAT_FILE_CONTENT["FRAG.BIN"]

    for variant, first_lba in (
        ("FAT12", FAT12_FIRST_LBA),
        ("FAT16", FAT16_FIRST_LBA),
        ("FAT32", FAT32_FIRST_LBA),
    ):
        first_data = FAT_EXPECTED[variant]["first_data_sector"]

        def write_cluster(cluster, content, guard):
            offset = (first_lba + first_data + cluster - 2) * 512
            data[offset:offset + 512] = bytes([guard]) * 512
            data[offset:offset + len(content)] = content

        write_cluster(21, small, 0xAA)
        write_cluster(22, multi[:512], 0x00)
        write_cluster(23, multi[512:], 0x00)
        write_cluster(24, frag[:512], 0x00)
        write_cluster(27, frag[512:1024], 0x00)
        write_cluster(25, frag[1024:], 0xDD)
        write_cluster(26, b"", 0xCC)
        write_cluster(28, FAT_INNER_CONTENT, 0xEE)
        write_cluster(30, FAT_DEEP_CONTENT[:512], 0xCC)
        write_cluster(31, FAT_DEEP_CONTENT[512:], 0xCC)
        write_cluster(33, FAT_LEAF_CONTENT, 0xDD)


def _create_block_disk(directory=None):
    """Create a disposable 40 MiB GPT disk with FAT12, FAT16 and FAT32 volumes.

    NOVA-BOOT and NOVA-DATA keep their deterministic payloads. The three FAT
    partitions carry boot sectors, the FAT32 FSInfo and backup sectors, and
    deterministic FAT-table chains. The caller recomputes every expected
    checksum from the image, and the expected geometry and chain results come
    from independent fixture tables above.
    """
    handle, name = tempfile.mkstemp(
        prefix="nova-block-",
        suffix=".img",
        dir=str(directory) if directory is not None else None,
    )
    os.close(handle)
    image = Path(name)
    data = bytearray(BLOCK_BYTES)

    mbr = bytearray(512)
    mbr[446 + 4] = 0xEE
    struct.pack_into("<I", mbr, 446 + 8, 1)
    struct.pack_into("<I", mbr, 446 + 12, BLOCK_SECTORS - 1)
    mbr[510:512] = b"\x55\xaa"
    data[0:512] = mbr

    entries = bytearray(128 * 128)
    _add_gpt_partition(
        entries,
        0,
        bytes(
            [0xAF, 0x3D, 0xC6, 0x0F, 0x83, 0x84, 0x72, 0x47, 0x8E, 0x79, 0x3D, 0x69, 0xD8, 0x47, 0x7D, 0xE4]
        ),
        bytes([0x11]) * 16,
        34,
        511,
        "NOVA-BOOT",
    )
    _add_gpt_partition(
        entries,
        1,
        bytes(
            [0xA2, 0xA0, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44, 0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7]
        ),
        bytes([0x22]) * 16,
        PARTITION_FIRST_LBA,
        PARTITION_LAST_LBA,
        "NOVA-DATA",
    )
    _add_gpt_partition(
        entries,
        2,
        bytes([0x33]) * 16,
        bytes([0x43]) * 16,
        FAT12_FIRST_LBA,
        FAT12_LAST_LBA,
        "NOVA-FAT12",
    )
    _add_gpt_partition(
        entries,
        3,
        bytes([0x44]) * 16,
        bytes([0x54]) * 16,
        FAT16_FIRST_LBA,
        FAT16_LAST_LBA,
        "NOVA-FAT16",
    )
    _add_gpt_partition(
        entries,
        4,
        bytes([0x55]) * 16,
        bytes([0x65]) * 16,
        FAT32_FIRST_LBA,
        FAT32_LAST_LBA,
        "NOVA-FAT32",
    )

    entries_crc = binascii.crc32(entries) & 0xFFFFFFFF
    primary = _gpt_header(1, BLOCK_SECTORS - 1, 2, entries_crc)
    backup = _gpt_header(BLOCK_SECTORS - 1, 1, GPT_BACKUP_ENTRIES_LBA, entries_crc)

    data[1 * 512:2 * 512] = primary
    data[2 * 512:2 * 512 + len(entries)] = entries
    backup_entries_offset = GPT_BACKUP_ENTRIES_LBA * 512
    data[backup_entries_offset:backup_entries_offset + len(entries)] = entries
    data[(BLOCK_SECTORS - 1) * 512:BLOCK_SECTORS * 512] = backup

    # Deterministic payloads inside NOVA-BOOT and NOVA-DATA. The two formulas
    # differ so a view that reads the wrong partition shows a different checksum.
    for lba in range(34, 512):
        data[lba * 512:(lba + 1) * 512] = _partition_payload(lba, 31, 7, 0x11)

    for lba in range(PARTITION_FIRST_LBA, PARTITION_LAST_LBA + 1):
        data[lba * 512:(lba + 1) * 512] = _partition_payload(lba, 53, 3, 0x5A)

    fat12_boot = _fat_boot_sector(
        total16=64, fat16=1, root_entries=224, fs_type_label=b"FAT12   "
    )
    data[FAT12_FIRST_LBA * 512:(FAT12_FIRST_LBA + 1) * 512] = fat12_boot

    fat16_boot = _fat_boot_sector(
        total16=4163, fat16=17, root_entries=512, fs_type_label=b"FAT16   "
    )
    data[FAT16_FIRST_LBA * 512:(FAT16_FIRST_LBA + 1) * 512] = fat16_boot

    fat32_boot = _fat32_boot_sector()
    fat32_fsinfo = _fat32_fsinfo_sector()
    data[FAT32_FIRST_LBA * 512:(FAT32_FIRST_LBA + 1) * 512] = fat32_boot
    data[(FAT32_FIRST_LBA + 1) * 512:(FAT32_FIRST_LBA + 2) * 512] = fat32_fsinfo
    data[(FAT32_FIRST_LBA + 6) * 512:(FAT32_FIRST_LBA + 7) * 512] = fat32_boot

    fat12_valid, fat12_other = _fat12_tables()
    data[(FAT12_FIRST_LBA + 1) * 512:(FAT12_FIRST_LBA + 2) * 512] = fat12_valid
    data[(FAT12_FIRST_LBA + 2) * 512:(FAT12_FIRST_LBA + 3) * 512] = fat12_other

    fat16_valid, fat16_other = _fat16_tables()
    fat16_start = (FAT16_FIRST_LBA + 1) * 512
    data[fat16_start:fat16_start + len(fat16_valid)] = fat16_valid
    data[fat16_start + len(fat16_valid):fat16_start + len(fat16_valid) + len(fat16_other)] = fat16_other

    fat32_inactive, fat32_active = _fat32_tables()
    fat32_start = (FAT32_FIRST_LBA + 32) * 512
    data[fat32_start:fat32_start + len(fat32_inactive)] = fat32_inactive
    data[fat32_start + len(fat32_inactive):fat32_start + len(fat32_inactive) + len(fat32_active)] = fat32_active

    _write_fat_directories(data)
    _write_fat_file_clusters(data)

    image.write_bytes(data)

    blocks = PARTITION_LAST_LBA - PARTITION_FIRST_LBA + 1

    def partition_block(relative):
        start = (PARTITION_FIRST_LBA + relative) * 512
        return _fnv1a(bytes(data[start:start + 512]))

    middle_lba = BLOCK_SECTORS // 2
    expected = {
        "first": _fnv1a(data[0:512]),
        "middle": _fnv1a(data[middle_lba * 512:middle_lba * 512 + 512]),
        "last": _fnv1a(data[(BLOCK_SECTORS - 1) * 512:BLOCK_SECTORS * 512]),
        "partition_blocks": blocks,
        "partition_first": partition_block(0),
        "partition_middle": partition_block(blocks // 2),
        "partition_last": partition_block(blocks - 1),
        "partition_content": _fnv1a(
            bytes(data[PARTITION_FIRST_LBA * 512:(PARTITION_LAST_LBA + 1) * 512])
        ),
    }

    return image, expected


STORAGE_PROBE_EXTRA_LBAS = (74800, 74944, 75088)


def _create_storage_probe_disk(directory=None):
    """Create the storage-probe disk with five mounted FAT and three extra partitions.

    The base block-test fixture has three valid read-only FAT volumes. Three
    further valid FAT12 partitions exercise the five-volume slot limit; the
    FAT12 bytes are copied from the existing valid FAT12 partition.
    """
    image, expected = _create_block_disk(directory)
    data = bytearray(image.read_bytes())
    entries = bytearray(data[2 * 512:2 * 512 + 128 * 128])
    source = bytes(data[FAT12_FIRST_LBA * 512:(FAT12_LAST_LBA + 1) * 512])
    if len(source) != (FAT12_LAST_LBA - FAT12_FIRST_LBA + 1) * 512:
        raise ValueError("unexpected FAT12 fixture length")
    for offset, first_lba in enumerate(STORAGE_PROBE_EXTRA_LBAS):
        last_lba = first_lba + (FAT12_LAST_LBA - FAT12_FIRST_LBA)
        _add_gpt_partition(
            entries,
            5 + offset,
            bytes([0x36 + offset]) * 16,
            bytes([0x56 + offset]) * 16,
            first_lba,
            last_lba,
            "NOVA-FAT12-" + str(offset + 1),
        )
        data[first_lba * 512:(last_lba + 1) * 512] = source
    entries_crc = binascii.crc32(entries) & 0xFFFFFFFF
    primary = _gpt_header(1, BLOCK_SECTORS - 1, 2, entries_crc)
    backup = _gpt_header(
        BLOCK_SECTORS - 1, 1, GPT_BACKUP_ENTRIES_LBA, entries_crc
    )
    data[1 * 512:2 * 512] = primary
    data[2 * 512:2 * 512 + len(entries)] = entries
    backup_offset = GPT_BACKUP_ENTRIES_LBA * 512
    data[backup_offset:backup_offset + len(entries)] = entries
    data[(BLOCK_SECTORS - 1) * 512:BLOCK_SECTORS * 512] = backup
    image.write_bytes(data)
    return image


def _fat_match(pattern, variant, description, text, missing):
    matches = [match for match in pattern.finditer(text) if match.group(1) == variant]

    if len(matches) != 1:
        p.failed(
            "The FAT log does not report exactly one "
            + description
            + " line for "
            + variant
            + "."
        )
        missing.append(variant + " " + description)
        return None

    return matches[0]


def _check_fat(text, missing):
    for variant, expected in FAT_EXPECTED.items():
        geometry = _fat_match(FAT_GEOMETRY, variant, "geometry", text, missing)
        if geometry is not None:
            observed = tuple(int(value) for value in geometry.groups()[1:])
            desired = (
                expected["total_sectors"],
                expected["bytes_per_sector"],
                expected["sectors_per_cluster"],
                expected["clusters"],
            )
            if observed != desired:
                p.failed("The " + variant + " geometry does not match the fixture.")
                missing.append(variant + " geometry")
            else:
                p.ok(
                    variant
                    + " geometry: "
                    + str(desired[0])
                    + " sectors, "
                    + str(desired[3])
                    + " clusters"
                )

        layout = _fat_match(FAT_LAYOUT, variant, "layout", text, missing)
        if layout is not None:
            observed = tuple(int(value) for value in layout.groups()[1:])
            desired = (
                expected["reserved"],
                expected["fats"],
                expected["fat_sectors"],
                expected["root_entries"],
                expected["root_sectors"],
                expected["first_data_sector"],
                expected["data_sectors"],
                expected["fat_entry_capacity"],
            )
            if observed != desired:
                p.failed("The " + variant + " layout does not match the fixture.")
                missing.append(variant + " layout")
            else:
                p.ok(
                    variant
                    + " layout: first data sector "
                    + str(desired[5])
                    + ", FAT entry capacity "
                    + str(desired[7])
                )

        extensions = _fat_match(FAT_EXTENSIONS, variant, "extensions", text, missing)
        if extensions is not None:
            observed = extensions.groups()[1:]
            desired = (
                expected["root_cluster"],
                expected["active_fat"],
                expected["fsinfo"],
                expected["backup"],
            )
            if observed != desired:
                p.failed("The " + variant + " extensions do not match the fixture.")
                missing.append(variant + " extensions")
            else:
                p.ok(
                    variant
                    + " extensions: root cluster "
                    + desired[0]
                    + ", FSInfo "
                    + desired[2]
                    + ", backup boot sector "
                    + desired[3]
                )


def _check_fat_tables(text, missing):
    """Compare table, entry and chain results with independent literals."""
    for variant in ("FAT12", "FAT16", "FAT32"):
        tables = [
            match for match in FAT_TABLE.finditer(text) if match.group(1) == variant
        ]
        desired_table = FAT_TABLE_EXPECTED[variant]

        if len(tables) != 1 or (
            int(tables[0].group(2)), int(tables[0].group(3))
        ) != desired_table:
            p.failed("The " + variant + " selected FAT table is not the fixture value.")
            missing.append(variant + " selected FAT table")
        else:
            p.ok(
                variant
                + " selected FAT copy "
                + str(desired_table[0])
                + " at sector "
                + str(desired_table[1])
            )

        entries = {}
        duplicate_entry = False

        for match in FAT_ENTRY.finditer(text):
            if match.group(1) != variant:
                continue

            index = int(match.group(2))
            if index in entries:
                duplicate_entry = True
            entries[index] = match.group(3)

        desired_entries = FAT_ENTRY_EXPECTED[variant]
        if duplicate_entry or entries != desired_entries:
            p.failed("The " + variant + " FAT entry results do not match the fixture.")
            missing.append(variant + " FAT entries")
        else:
            p.ok(
                variant
                + " FAT entries matched: "
                + str(len(desired_entries))
                + " values"
            )

        chains = {}
        duplicate_chain = False

        for match in FAT_CHAIN_OK.finditer(text):
            if match.group(1) != variant:
                continue

            start = int(match.group(2))
            if start in chains:
                duplicate_chain = True
            chains[start] = (int(match.group(3)), int(match.group(4)))

        for match in FAT_CHAIN_FAIL.finditer(text):
            if match.group(1) != variant:
                continue

            start = int(match.group(2))
            if start in chains:
                duplicate_chain = True
            chains[start] = match.group(3)

        desired_chains = FAT_CHAIN_EXPECTED[variant]
        if duplicate_chain or chains != desired_chains:
            p.failed("The " + variant + " chain results do not match the fixture.")
            missing.append(variant + " cluster chains")
        else:
            p.ok(
                variant
                + " cluster chains matched: "
                + str(len(desired_chains))
                + " cases"
            )


def _fat_long_text(name):
    """Return the kernel's comma-separated UTF-16 units for one long name."""
    encoded = name.encode("utf-16-le")
    return ",".join(
        format(int.from_bytes(encoded[offset:offset + 2], "little"), "04x")
        for offset in range(0, len(encoded), 2)
    )


def _check_fat_directories(text, missing):
    """Compare directory enumeration with independent fixture literals."""
    for variant, expected in FAT_DIRECTORY_EXPECTED.items():
        desired_root = [
            (name, attributes, cluster, size, "none" if long is None else _fat_long_text(long))
            for (name, attributes, cluster, size, long) in expected["root"]
        ]
        root = [
            (
                match.group(2),
                int(match.group(3), 16),
                int(match.group(4)),
                int(match.group(5)),
                match.group(6),
            )
            for match in FAT_ROOT_ENTRY.finditer(text)
            if match.group(1) == variant
        ]
        root_summary = [
            match.groups()[1:]
            for match in FAT_ROOT_SUMMARY.finditer(text)
            if match.group(1) == variant
        ]

        if root != desired_root or len(root_summary) != 1:
            p.failed("The " + variant + " root directory does not match the fixture.")
            missing.append(variant + " root directory")
        else:
            observed = tuple(int(value) for value in root_summary[0][:4]) + (
                root_summary[0][4],
            )
            if observed != expected["root_summary"]:
                p.failed("The " + variant + " root directory summary is wrong.")
                missing.append(variant + " root directory summary")
            else:
                p.ok(
                    variant
                    + " root directory: "
                    + str(observed[0])
                    + " entries, "
                    + str(observed[2])
                    + " clusters, "
                    + str(observed[3])
                    + " long names"
                )

        start = expected["directory_start"]
        desired_directory = [
            (name, attributes, cluster, size, "none" if long is None else _fat_long_text(long))
            for (name, attributes, cluster, size, long) in expected["directory"]
        ]
        directory = [
            (
                match.group(3),
                int(match.group(4), 16),
                int(match.group(5)),
                int(match.group(6)),
                match.group(7),
            )
            for match in FAT_DIRECTORY_ENTRY.finditer(text)
            if match.group(1) == variant and int(match.group(2)) == start
        ]
        directory_summary = [
            match.groups()[2:]
            for match in FAT_DIRECTORY_SUMMARY.finditer(text)
            if match.group(1) == variant and int(match.group(2)) == start
        ]

        if directory != desired_directory or len(directory_summary) != 1:
            p.failed(
                "The " + variant + " subdirectory does not match the fixture."
            )
            missing.append(variant + " subdirectory")
        else:
            observed = tuple(int(value) for value in directory_summary[0][:4]) + (
                directory_summary[0][4],
            )
            if observed != expected["directory_summary"]:
                p.failed("The " + variant + " subdirectory summary is wrong.")
                missing.append(variant + " subdirectory summary")
            else:
                p.ok(
                    variant
                    + " subdirectory "
                    + str(start)
                    + ": "
                    + str(observed[0])
                    + " entries, "
                    + str(observed[2])
                    + " clusters, "
                    + str(observed[3])
                    + " long names"
                )

    malformed = {}
    duplicate = False

    for match in FAT_MALFORMED.finditer(text):
        key = match.group(1)
        value = (int(match.group(2)), match.group(3))

        if key in malformed:
            duplicate = True

        malformed[key] = value

    for variant, expected in FAT_DIRECTORY_EXPECTED.items():
        desired = (expected["malformed_start"], expected["malformed"])

        if duplicate or malformed.get(variant) != desired:
            p.failed(
                "The "
                + variant
                + " malformed long-name fixture was not rejected as expected."
            )
            missing.append(variant + " malformed long-name rejection")
        else:
            p.ok(
                variant
                + " malformed long name in directory "
                + str(desired[0])
                + " rejected: "
                + desired[1]
            )


def _check_fat_files(text, missing):
    """Compare streamed file contents with independent expected bytes."""
    for variant in ("FAT12", "FAT16", "FAT32"):
        observed = {}
        duplicate = False

        for match in FAT_FILE.finditer(text):
            if match.group(1) != variant:
                continue

            name = match.group(2)
            if name in observed:
                duplicate = True

            observed[name] = (
                int(match.group(3)),
                int(match.group(4)),
                int(match.group(5)),
                int(match.group(6), 16),
                match.group(7),
            )

        expected = {}

        for name, content in FAT_FILE_CONTENT.items():
            head = content[:16]
            expected[name] = (
                len(content),
                FAT_FILE_CHAINS[name],
                len(content),
                _fnv1a(content),
                head.hex() if head else "none",
            )

        if duplicate or observed != expected:
            p.failed(
                "The " + variant + " file-content results do not match the fixture."
            )
            missing.append(variant + " file contents")
        else:
            p.ok(
                variant
                + " file contents matched: "
                + ", ".join(
                    name + " (" + str(len(content)) + " bytes)"
                    for name, content in FAT_FILE_CONTENT.items()
                )
            )

        malformed = [
            (match.group(2), match.group(3))
            for match in FAT_FILE_FAIL.finditer(text)
            if match.group(1) == variant
        ]

        if malformed != [("BADCHAIN.BIN", "bad-cluster")]:
            p.failed(
                "The "
                + variant
                + " malformed file chain was not rejected before data reads."
            )
            missing.append(variant + " malformed file chain rejection")
        else:
            p.ok(
                variant
                + " malformed file chain BADCHAIN.BIN rejected: bad-cluster"
            )


def _check_fat_paths(text, missing):
    """Compare path resolution results with independent expected values."""
    for variant in ("FAT12", "FAT16", "FAT32"):
        observed = {}
        duplicate = False

        for match in FAT_PATH.finditer(text):
            if match.group(1) != variant:
                continue

            label = match.group(2)
            if label in observed:
                duplicate = True

            observed[label] = (
                match.group(3),
                int(match.group(4)),
                int(match.group(5)),
                int(match.group(6)),
                int(match.group(7), 16),
                match.group(8),
            )

        expected = {}

        for label, (name, content, chain) in FAT_PATH_EXPECTED.items():
            head = content[:16]
            expected[label] = (
                name,
                len(content),
                chain,
                len(content),
                _fnv1a(content),
                head.hex() if head else "none",
            )

        if duplicate or observed != expected:
            p.failed("The " + variant + " path file results do not match the fixture.")
            missing.append(variant + " path file results")
        else:
            p.ok(
                variant
                + " path file results matched: "
                + ", ".join(sorted(expected))
            )

        failures = [
            (match.group(2), match.group(3))
            for match in FAT_PATH_FAIL.finditer(text)
            if match.group(1) == variant
        ]
        desired_failures = sorted(FAT_PATH_FAIL_EXPECTED.items())

        if sorted(failures) != desired_failures:
            p.failed("The " + variant + " path failure results do not match the fixture.")
            missing.append(variant + " path failure results")
        else:
            p.ok(
                variant
                + " path failures matched: "
                + ", ".join(label for label, _ in desired_failures)
            )


def _check_fat_mounts(text, missing):
    """Compare mount handle reads with independent fixture expected values."""
    for variant in ("FAT12", "FAT16", "FAT32"):
        small = [
            match.groups()[1:]
            for match in FAT_MOUNT_SMALL.finditer(text)
            if match.group(1) == variant
        ]
        expected_small = (
            "13",
            "13",
            "2",
            "13",
            format(_fnv1a(FAT_FILE_CONTENT["SMALL.BIN"]), "x"),
        )

        if small != [expected_small]:
            p.failed("The " + variant + " mount SMALL.BIN result does not match the fixture.")
            missing.append(variant + " mount SMALL.BIN result")
        else:
            p.ok(variant + " mount SMALL.BIN matched: two-part read, checksum 0x" + expected_small[4])

        empty = [
            match.groups()[1:]
            for match in FAT_MOUNT_EMPTY.finditer(text)
            if match.group(1) == variant
        ]
        expected_empty = ("0", "0", format(_fnv1a(b""), "x"))

        if empty != [expected_empty]:
            p.failed("The " + variant + " mount empty-file result does not match the fixture.")
            missing.append(variant + " mount empty-file result")
        else:
            p.ok(variant + " mount empty long-name file matched: size=0 read=0")

        interleaved = [
            match.groups()[1:]
            for match in FAT_MOUNT_INTERLEAVED.finditer(text)
            if match.group(1) == variant
        ]
        expected_interleaved = (
            "600",
            "600",
            "4",
            format(_fnv1a(FAT_DEEP_CONTENT), "x"),
            "300",
            "300",
            "2",
            format(_fnv1a(FAT_INNER_CONTENT), "x"),
        )

        if interleaved != [expected_interleaved]:
            p.failed("The " + variant + " mount interleaved read result does not match the fixture.")
            missing.append(variant + " mount interleaved read result")
        else:
            p.ok(
                variant
                + " mount interleaved reads matched: DEEP.BIN and INNER.TXT checksums verified"
            )

        failures = [
            match.group(2)
            for match in FAT_MOUNT_FAILURES.finditer(text)
            if match.group(1) == variant
        ]

        if failures != [FAT_MOUNT_FAILURE_TEXT]:
            p.failed("The " + variant + " mount failure results do not match the fixture.")
            missing.append(variant + " mount failure results")
        else:
            p.ok(
                variant
                + " mount failures matched: directory, missing, bad-chain, dot-dot, table-full, stale"
            )

        closed = "[FAT] " + variant + " mount closed handles: 0."
        complete = "[FAT] " + variant + " read-only mount complete."

        if text.count(closed) != 1 or text.count(complete) != 1:
            p.failed("The " + variant + " mount completion markers are missing or duplicated.")
            missing.append(variant + " mount completion markers")
        else:
            p.ok(variant + " mount completion markers matched")


STORAGE_PROBE_SUMMARY = re.compile(
    r"\[IPC\] Storage probe: volumes=(\d+) dirs=(\d+) reads=(\d+) negative=(\d+)"
)


def _check_service(text, missing):
    """Independently check ordinary-boot storage service behavior.

    Ordinary boot starts the storage service, which must report its actual
    state (including no usable device) and enter its request loop. The
    supervisor must never launch the development storage probe or fail startup
    because the disposable test disk is absent.
    """
    required = (
        (
            "[SVC] Storage service: no device.",
            "storage service reported no usable ATA device",
        ),
        (
            "[SVC] Storage service volumes: 0",
            "storage service reported its actual zero-volume state",
        ),
        (
            "[SVC] Storage service ready.",
            "storage service entered its request loop without storage",
        ),
        (
            "[SVC] Supervisor storage state: no device.",
            "supervisor queried and reported the actual no-device state",
        ),
    )

    for marker, description in required:
        if marker in text:
            p.ok("Ordinary storage initialization: " + description)
        else:
            p.failed("Missing ordinary storage state marker: " + marker)
            missing.append(description)

    forbidden = (
        "[SVC] Supervisor started storage probe PID ",
        "[IPC] Storage probe",
        "[SVC] Supervisor FAILED",
        "[SVC] Storage service FAILED",
        "[SVC] Storage service handle grant invalid.",
        "[SVC] Storage probe reported a failure",
        "[SVC] PANIC",
    )
    bad = [item for item in forbidden if item in text]

    if bad:
        p.failed(
            "Ordinary boot launched the probe or reported a storage failure: "
            + "; ".join(bad)
        )
        missing.append("no storage probe or storage failure on ordinary boot")
    else:
        p.ok(
            "Ordinary boot did not launch the storage probe and reported no storage failure"
        )

    legacy_markers = (
        ATA_ACCESS_MARKER,
        STORAGE_ACCESS_MARKER,
        GPT_ACCESS_MARKER,
        PARTITION_ACCESS_MARKER,
        FAT_ACCESS_MARKER,
    )
    legacy_found = [item for item in legacy_markers if item in text]
    if legacy_found:
        p.failed(
            "Ordinary boot emitted legacy storage-test markers: "
            + "; ".join(legacy_found)
        )
        missing.append("no legacy storage-test markers on ordinary boot")
    else:
        p.ok("No legacy ATA, storage, GPT, partition or FAT test markers on ordinary boot.")


def _check_storage_probe(text, missing, block_disk, before_hash):
    """Check the isolated storage-probe diagnostic run with its disk fixture."""
    summary = STORAGE_PROBE_SUMMARY.search(text)

    if summary is None:
        p.failed("The isolated storage probe did not print its validated summary.")
        missing.append("storage probe summary")
    else:
        volumes = int(summary.group(1))
        directories = int(summary.group(2))
        reads = int(summary.group(3))
        negatives = int(summary.group(4))

        if volumes != 5 or directories != 4 or reads != 10 or negatives != 30:
            p.failed(
                "The storage probe counts do not match the fixture expectations: "
                + summary.group(0)
            )
            missing.append("storage probe positive and negative counts")
        else:
            p.ok(
                "Storage service verified through copy-through IPC: volumes="
                + str(volumes)
                + ", dirs="
                + str(directories)
                + ", reads="
                + str(reads)
                + ", negative="
                + str(negatives)
            )

    if "[IPC] Storage probe partitions=8 mounted=5 unrecognized=2 slot_limit=1" not in text:
        p.failed("The storage probe did not verify all eight partition discovery states.")
        missing.append("storage probe partition enumeration")
    else:
        p.ok(
            "Storage probe enumerated eight partitions: five read-only FAT "
            "volumes, two unrecognized partitions and one slot-limit FAT12 partition"
        )

    failures = (
        "[SVC] Supervisor FAILED",
        "[SVC] Storage service FAILED",
        "[SVC] Storage service handle grant invalid.",
        "[IPC] Storage probe FAILED",
        "[IPC] Storage probe PANIC",
        "[SVC] PANIC",
    )
    bad = [item for item in failures if item in text]

    if bad:
        p.failed("Storage service or probe reported a failure: " + "; ".join(bad))
        missing.append("clean storage service/probe completion")
    else:
        p.ok("No storage service, probe or supervisor failure markers.")

    legacy_markers = (
        ATA_ACCESS_MARKER,
        STORAGE_ACCESS_MARKER,
        GPT_ACCESS_MARKER,
        PARTITION_ACCESS_MARKER,
        FAT_ACCESS_MARKER,
    )
    legacy_found = [item for item in legacy_markers if item in text]
    if legacy_found:
        p.failed(
            "Diagnostic storage fixture emitted legacy storage-test markers: "
            + "; ".join(legacy_found)
        )
        missing.append("no legacy storage-test markers in diagnostic fixture")
    else:
        p.ok("No legacy ATA, storage, GPT, partition or FAT test markers in the fixture.")

    if block_disk is not None:
        after_hash = hashlib.sha256(block_disk.read_bytes()).hexdigest()

        if after_hash != before_hash:
            p.failed("The disposable probe disk changed during the read-only test.")
            missing.append("unchanged disposable probe disk image")
        else:
            p.ok("Disposable probe disk unchanged: " + after_hash)


def _check_block(text, missing, expected, image, before_hash):
    capacity = BLOCK_CAPACITY.search(text)

    if not capacity or int(capacity.group(1)) != BLOCK_SECTORS:
        p.failed("The ATA capacity is not the disposable image capacity.")
        missing.append("ATA capacity")
    else:
        p.ok("ATA capacity: " + capacity.group(1) + " sectors")

    storage = BLOCK_STORAGE.search(text)

    if (
        not storage
        or int(storage.group(1)) != BLOCK_SECTORS
        or int(storage.group(2)) != 512
    ):
        p.failed("The generic block reader did not report the expected geometry.")
        missing.append("generic block reader geometry")
    else:
        p.ok(
            "Generic block reader: "
            + storage.group(1)
            + " blocks of "
            + storage.group(2)
            + " bytes"
        )

    checksums = {match.group(1): int(match.group(2), 16) for match in BLOCK_CHECKSUM.finditer(text)}

    for label in ("first", "middle", "last"):
        if checksums.get(label) != expected[label]:
            p.failed("The ATA " + label + " sector checksum does not match the image.")
            missing.append("ATA " + label + " sector data")
        else:
            p.ok("ATA " + label + " sector checksum: 0x" + format(expected[label], "08x"))

    partition = {
        match.group(1): int(match.group(2), 16)
        for match in PARTITION_CHECKSUM.finditer(text)
    }
    partition_labels = (
        ("Relative LBA 0", "partition_first", "partition-relative block zero"),
        ("Middle block", "partition_middle", "partition middle block"),
        ("Final block", "partition_last", "partition final block"),
    )

    for label, key, description in partition_labels:
        if partition.get(label) != expected[key]:
            p.failed("The " + description + " checksum does not match the image.")
            missing.append(description + " checksum")
        else:
            p.ok("Partition " + description + ": 0x" + format(expected[key], "08x"))

    content = PARTITION_CONTENT.search(text)

    if not content or int(content.group(1), 16) != expected["partition_content"]:
        p.failed("The partition content checksum does not match the image.")
        missing.append("partition content checksum")
    else:
        p.ok(
            "Partition content checksum: 0x"
            + format(expected["partition_content"], "08x")
            + " over "
            + str(expected["partition_blocks"])
            + " blocks"
        )

    _check_fat(text, missing)
    _check_fat_tables(text, missing)
    _check_fat_directories(text, missing)
    _check_fat_files(text, missing)
    _check_fat_paths(text, missing)
    _check_fat_mounts(text, missing)

    after_hash = hashlib.sha256(image.read_bytes()).hexdigest()

    if before_hash != after_hash:
        p.failed("The disposable disk image changed during the read-only test.")
        missing.append("unchanged disposable disk image")
    else:
        p.ok("Disposable disk image unchanged: " + after_hash)


STORAGE_WRITE_TOTAL_SECTORS = 106496
STORAGE_WRITE_FAT_FIRST_LBA = 2048
STORAGE_WRITE_FAT_LAST_LBA = 68628
STORAGE_WRITE_NOVA_FIRST_LBA = 69632
STORAGE_WRITE_NOVA_LAST_LBA = 102399
STORAGE_WRITE_UNKNOWN_FIRST_LBA = 102400
STORAGE_WRITE_UNKNOWN_LAST_LBA = 102463
STORAGE_WRITE_DISABLED_FIRST_LBA = 102464
STORAGE_WRITE_DISABLED_LAST_LBA = 102527
STORAGE_WRITE_BAD_FAT_FIRST_LBA = 102528
STORAGE_WRITE_BAD_FAT_LAST_LBA = 102655
STORAGE_WRITE_BAD_NOVA_FIRST_LBA = 102656
STORAGE_WRITE_BAD_NOVA_LAST_LBA = 102911
STORAGE_WRITE_FAT32_SECTORS = 66581
STORAGE_WRITE_NOVA_BLOCKS = 4096
STORAGE_WRITE_PASS_LINE = (
    "[STORAGE-WRITE] PASS volumes=2 streams=2 bytes=73024 flushes=3 "
    "unmounts=2 faults=0 negatives=22"
)
STORAGE_WRITE_CONTINUATION_LINE = (
    "[STORAGE-WRITE] continuation fat_entries=71 nova_entries=16 pages>64=ok"
)
STORAGE_WRITE_IDENTITY = re.compile(
    r"\[STORAGE-WRITE\] identity auth=pass users=2 revoked=1 stale=rejected "
    r"foreign=rejected invalid=rejected admin=ok negatives=(\d+)"
)
STORAGE_WRITE_ACCOUNTS_BOOTSTRAP = re.compile(
    r"\[STORAGE-WRITE\] accounts bootstrap=pass negatives=(\d+)"
)
STORAGE_WRITE_ACCOUNTS = re.compile(
    r"\[STORAGE-WRITE\] accounts runtime auth=pass owner=created lock=pass "
    r"unlock=pass signout=pass negatives=(\d+)"
)
STORAGE_WRITE_PARTITIONS_LINE = "[STORAGE-WRITE] enumerate partitions=6 total=6"
STORAGE_WRITE_STATS = re.compile(
    r"\[STORAGE-WRITE\] STATS stack=(\d+) stack_limit=(\d+) samples=(\d+) "
    r"static=(\d+) static_limit=(\d+) cache=(\d+) open_files=(\d+) open_dirs=(\d+) "
    r"reply=(\d+) partitions=(\d+) volumes=(\d+)"
)
STORAGE_WRITE_REBOOT_LINE = "[STORAGE-WRITE] REBOOT volumes=2 files=2 bytes=73024"
STORAGE_WRITE_FAULT_LINE = "[STORAGE-WRITE] FAULT retained=2 mounted=2 dirty=2"
STORAGE_WRITE_FAULT_SUMMARY = (
    "[STORAGE-WRITE] FAULT volumes=2 failed_mutations=2 failed_flushes=4 "
    "refused_unmounts=3 negatives=10"
)
STORAGE_WRITE_IDENTITIES = re.compile(
    r"\[STORAGE-WRITE\] identities 0=([0-9a-f]{32}) 1=([0-9a-f]{32})"
)
STORAGE_WRITE_FAILURES = (
    "[STORAGE-WRITE] FAILED",
    "[ACCOUNTS] FAILED",
    "[SVC] Supervisor FAILED",
    "[SVC] Storage service FAILED",
    "[SVC] Storage service handle grant invalid.",
    "[SVC] PANIC",
)


def _create_storage_write_disk(directory, fault):
    """Create a disposable 52 MiB GPT disk with writable FAT32 and NovaFS.

    Partition 0 is a mirror-FAT FAT32 volume with one seeded file, so the
    fault boot can open and mutate an existing file without a metadata create.
    Partition 1 is a clean 4096-block NovaFS volume with an empty root.
    Normal labels use ``NOVA-WRITE-*`` and fault labels ``NOVA-FAULT-*``.
    """
    handle, name = tempfile.mkstemp(
        prefix="nova-storage-write-fault-" if fault else "nova-storage-write-",
        suffix=".img",
        dir=str(directory) if directory is not None else None,
    )
    os.close(handle)
    image = Path(name)
    total_sectors = STORAGE_WRITE_TOTAL_SECTORS
    data = bytearray(total_sectors * 512)

    mbr = bytearray(512)
    mbr[446 + 4] = 0xEE
    struct.pack_into("<I", mbr, 446 + 8, 1)
    struct.pack_into("<I", mbr, 446 + 12, total_sectors - 1)
    mbr[510:512] = b"\x55\xaa"
    data[0:512] = mbr

    entries = bytearray(128 * 128)
    label_prefix = "NOVA-FAULT-" if fault else "NOVA-WRITE-"
    guid_base = 0x80 if fault else 0x70
    _add_gpt_partition(
        entries,
        0,
        bytes([0xAB]) * 16,
        bytes([guid_base + 1]) * 16,
        STORAGE_WRITE_FAT_FIRST_LBA,
        STORAGE_WRITE_FAT_LAST_LBA,
        label_prefix + "FAT32",
    )
    _add_gpt_partition(
        entries,
        1,
        bytes([0xAC]) * 16,
        bytes([guid_base + 2]) * 16,
        STORAGE_WRITE_NOVA_FIRST_LBA,
        STORAGE_WRITE_NOVA_LAST_LBA,
        label_prefix + "NOVAFS",
    )
    _add_gpt_partition(
        entries,
        2,
        bytes([0xAD]) * 16,
        bytes([guid_base + 3]) * 16,
        STORAGE_WRITE_UNKNOWN_FIRST_LBA,
        STORAGE_WRITE_UNKNOWN_LAST_LBA,
        label_prefix + "UNKNOWN",
    )
    _add_gpt_partition(
        entries,
        3,
        bytes([0xAE]) * 16,
        bytes([guid_base + 4]) * 16,
        STORAGE_WRITE_DISABLED_FIRST_LBA,
        STORAGE_WRITE_DISABLED_LAST_LBA,
        label_prefix + "DISABLED",
    )
    _add_gpt_partition(
        entries,
        4,
        bytes([0xAF]) * 16,
        bytes([guid_base + 5]) * 16,
        STORAGE_WRITE_BAD_FAT_FIRST_LBA,
        STORAGE_WRITE_BAD_FAT_LAST_LBA,
        label_prefix + "BADFAT",
    )
    _add_gpt_partition(
        entries,
        5,
        bytes([0xB0]) * 16,
        bytes([guid_base + 6]) * 16,
        STORAGE_WRITE_BAD_NOVA_FIRST_LBA,
        STORAGE_WRITE_BAD_NOVA_LAST_LBA,
        label_prefix + "BADNOVA",
    )
    entries_crc = binascii.crc32(entries) & 0xFFFFFFFF
    last_usable = total_sectors - 34
    backup_entries_lba = total_sectors - 33
    primary = _gpt_header(1, total_sectors - 1, 2, entries_crc, last_usable)
    backup = _gpt_header(
        total_sectors - 1, 1, backup_entries_lba, entries_crc, last_usable
    )
    data[512:1024] = primary
    data[1024:1024 + len(entries)] = entries
    backup_offset = backup_entries_lba * 512
    data[backup_offset:backup_offset + len(entries)] = entries
    data[(total_sectors - 1) * 512:total_sectors * 512] = backup

    # FAT32 partition: reserved 32, two mirrored FATs of 512 sectors, 1 sector
    # clusters, 65525 clusters (FAT32 requires at least 65525).
    first = STORAGE_WRITE_FAT_FIRST_LBA
    boot = _fat_boot_sector(
        total16=0,
        fat16=0,
        root_entries=0,
        total32=STORAGE_WRITE_FAT32_SECTORS,
        fat32=512,
        reserved=32,
        fats=2,
        sectors_per_cluster=1,
        ext_flags=0,
        fs_type_label=b"FAT32   ",
        fs_type_offset=82,
    )
    struct.pack_into("<H", boot, 42, 0)
    struct.pack_into("<I", boot, 44, 2)
    struct.pack_into("<H", boot, 48, 1)
    struct.pack_into("<H", boot, 50, 6)
    fsinfo = bytearray(512)
    struct.pack_into("<I", fsinfo, 0, 0x41615252)
    struct.pack_into("<I", fsinfo, 484, 0x61417272)
    struct.pack_into("<I", fsinfo, 488, 65523)
    struct.pack_into("<I", fsinfo, 492, 4)
    struct.pack_into("<I", fsinfo, 508, 0xAA550000)
    data[first * 512:(first + 1) * 512] = boot
    data[(first + 1) * 512:(first + 2) * 512] = fsinfo
    data[(first + 6) * 512:(first + 7) * 512] = boot
    data[(first + 7) * 512:(first + 8) * 512] = fsinfo
    fat = bytearray(512 * 512)
    _set_fat32_entry(fat, 0, 0x0FFFFFF8)
    _set_fat32_entry(fat, 1, 0x0FFFFFFF)
    _set_fat32_entry(fat, 2, 0x0FFFFFFF)
    _set_fat32_entry(fat, 3, 0x0FFFFFFF)
    data[(first + 32) * 512:(first + 32) * 512 + len(fat)] = fat
    data[(first + 32 + 512) * 512:(first + 32 + 512) * 512 + len(fat)] = fat
    data_start = 32 + 2 * 512
    root_offset = (first + data_start + 2 - 2) * 512
    seed_slot = bytearray(32)
    seed_slot[0:11] = b"SEED    TXT"
    seed_slot[11] = 0x20
    struct.pack_into("<H", seed_slot, 26, 3)
    struct.pack_into("<I", seed_slot, 28, 4)
    data[root_offset:root_offset + 32] = seed_slot
    seed_offset = (first + data_start + 3 - 2) * 512
    data[seed_offset:seed_offset + 4] = b"seed"

    # NovaFS partition: 4096 4 KiB blocks, generation 1 in superblock slot 0,
    # empty root directory node in block 2. Unused slot 1 reads as unformatted.
    nova_offset = STORAGE_WRITE_NOVA_FIRST_LBA * 512
    superblock = bytearray(4096)
    superblock[0:8] = b"NOVAFS01"
    struct.pack_into("<I", superblock, 8, 1)
    struct.pack_into("<I", superblock, 12, 4096)
    struct.pack_into("<I", superblock, 16, STORAGE_WRITE_NOVA_BLOCKS)
    struct.pack_into("<I", superblock, 20, 0)
    struct.pack_into("<Q", superblock, 24, 1)
    struct.pack_into("<I", superblock, 32, 2)
    struct.pack_into("<I", superblock, 36, 0)
    struct.pack_into("<Q", superblock, 40, 2)
    struct.pack_into(
        "<I", superblock, 20, binascii.crc32(superblock) & 0xFFFFFFFF
    )
    root = bytearray(4096)
    root[0:4] = b"NOD1"
    struct.pack_into("<H", root, 4, 2)
    root[6] = 1
    root[7] = 0
    struct.pack_into("<H", root, 24, 0x17)
    struct.pack_into("<H", root, 26, 0)
    struct.pack_into("<Q", root, 48, 1)
    struct.pack_into("<I", root, 8, binascii.crc32(root) & 0xFFFFFFFF)
    data[nova_offset:nova_offset + 4096] = superblock
    data[nova_offset + 2 * 4096:nova_offset + 3 * 4096] = root

    # Non-slot partitions: an empty unknown partition, a disabled exFAT hint,
    # a FAT32 signature with invalid boot metadata, and a NovaFS partition with
    # both superblock slots carrying the magic but invalid checksums.
    disabled_sector = bytearray(512)
    disabled_sector[0:3] = b"\xeb\x76\x90"
    disabled_sector[3:11] = b"EXFAT   "
    disabled_sector[510:512] = b"\x55\xaa"
    data[
        STORAGE_WRITE_DISABLED_FIRST_LBA * 512:STORAGE_WRITE_DISABLED_FIRST_LBA * 512 + 512
    ] = disabled_sector
    bad_fat_sector = bytearray(512)
    bad_fat_sector[0:3] = b"\xeb\x58\x90"
    bad_fat_sector[82:90] = b"FAT32   "
    bad_fat_sector[510:512] = b"\x55\xaa"
    data[
        STORAGE_WRITE_BAD_FAT_FIRST_LBA * 512:STORAGE_WRITE_BAD_FAT_FIRST_LBA * 512 + 512
    ] = bad_fat_sector
    bad_nova_offset = STORAGE_WRITE_BAD_NOVA_FIRST_LBA * 512
    data[bad_nova_offset:bad_nova_offset + 8] = b"NOVAFS01"
    data[bad_nova_offset + 4096:bad_nova_offset + 4104] = b"NOVAFS01"

    image.write_bytes(data)
    return image


def _run_storage_write_boot(
    qemu, iso, run_temp, disk, label, timeout, stop_markers, blkdebug=None
):
    serial_path = run_temp / ("storage-write-" + label + "-serial.log")
    stdout_path = run_temp / ("storage-write-" + label + "-stdout.log")
    stderr_path = run_temp / ("storage-write-" + label + "-stderr.log")
    variables = _temporary_vars(run_temp)
    command = _command(
        qemu,
        iso,
        serial_path,
        variables,
        "none",
        False,
        "q35",
        disk,
        blkdebug,
    )
    process = None
    monitor = None
    text = ""
    try:
        with open(stdout_path, "w", encoding="utf-8") as out, open(
            stderr_path, "w", encoding="utf-8"
        ) as err:
            process = subprocess.Popen(
                command,
                cwd=str(run_temp if blkdebug is not None else p.ROOT),
                stdin=subprocess.PIPE,
                stdout=out,
                stderr=err,
            )
            monitor = process.stdin
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                time.sleep(0.5)
                if serial_path.is_file():
                    text = serial_path.read_text(encoding="utf-8", errors="replace")
                    if any(marker in text for marker in STORAGE_WRITE_FAILURES):
                        break
                    if all(marker in text for marker in stop_markers):
                        break
                if process.poll() is not None:
                    break
        if process.poll() is None:
            p.info("Stopping QEMU...")
            _stop_qemu(process)
    finally:
        _stop_qemu(process)
        if monitor is not None:
            try:
                monitor.close()
            except OSError:
                pass
        if variables.exists():
            variables.unlink()
    serial = ""
    if serial_path.is_file():
        serial = serial_path.read_text(encoding="utf-8", errors="replace")
    return serial, serial_path, stdout_path, stderr_path


def _save_storage_write_logs(report_dir, label, serial_path, stdout_path, stderr_path):
    if report_dir is None:
        return
    report_dir.mkdir(parents=True, exist_ok=True)
    for source in (serial_path, stdout_path, stderr_path):
        if source.is_file():
            shutil.copyfile(
                source, report_dir / ("storage-write-" + label + "-" + source.name)
            )


def _check_storage_write_boot(serial, missing, label, kernel_name):
    if not serial:
        p.failed("storage_write " + label + " produced no serial output.")
        missing.append("storage_write " + label + " serial output")
        return
    loaded = LIMINE_BOOT_PATH.search(ANSI_ESCAPE.sub("", serial))
    if not loaded or loaded.group(1) != kernel_name:
        actual = loaded.group(1) if loaded else "none"
        p.failed(
            "storage_write "
            + label
            + " loaded "
            + actual
            + " instead of "
            + kernel_name
            + "."
        )
        missing.append("storage_write " + label + " expected Limine kernel")
    else:
        p.ok("storage_write " + label + ": Limine loaded " + kernel_name)

    for marker, description in STORAGE_WRITE_MARKERS:
        if marker not in serial:
            p.failed("storage_write " + label + " missing marker: " + marker)
            missing.append("storage_write " + label + " " + description)
    bad = [marker for marker in STORAGE_WRITE_FAILURES if marker in serial]
    if bad:
        p.failed(
            "storage_write " + label + " reported failure markers: " + "; ".join(bad)
        )
        missing.append("storage_write " + label + " clean completion")
    else:
        p.ok("storage_write " + label + ": no probe, service or supervisor failure")


def _check_storage_write(args, qemu, run_temp, iso, report_dir):
    kernel_name = p.DIAGNOSTIC_ENTRY_BY_KEY["storage_write"]["kernel"]
    missing = []
    p.info("")
    p.info("NOVA OS writable storage QEMU test")
    p.info("QEMU: " + str(qemu))
    p.info("Timeout: " + str(args.timeout) + " seconds per boot")
    p.info(
        "Test mode: FAT32 + NovaFS streaming, flush, unmount, reboot and "
        "blkdebug flush-failure boots"
    )

    write_disk = _create_storage_write_disk(run_temp, False)
    before_hash = hashlib.sha256(write_disk.read_bytes()).hexdigest()
    p.info("Disposable writable disk: temporary (removed after the test)")

    serial1, serial1_path, stdout1, stderr1 = _run_storage_write_boot(
        qemu,
        iso,
        run_temp,
        write_disk,
        "boot1",
        args.timeout,
        [
            STORAGE_WRITE_PASS_LINE,
            "[SVC] Supervisor observed storage probe exit 0.",
        ],
    )
    _check_storage_write_boot(serial1, missing, "boot1", kernel_name)
    if STORAGE_WRITE_PASS_LINE not in serial1:
        p.failed("storage_write boot1 did not print the expected PASS summary.")
        missing.append("storage_write boot1 PASS summary")
    else:
        p.ok(
            "storage_write boot1: streaming, flush, unmount and negative counts matched"
        )
    if "[STORAGE-WRITE] enumerate mounted=2 rw=2 partitions=6" not in serial1:
        p.failed("storage_write boot1 did not verify mounted read-write partition states.")
        missing.append("storage_write boot1 mounted partition enumeration")
    else:
        p.ok(
            "storage_write boot1: partition enumeration reported two live mounted "
            "read-write volumes before unmount"
        )
    if "[STORAGE-WRITE] enumerate mounted=0 unmounted=2 appended=3" not in serial1:
        p.failed("storage_write boot1 did not verify unmounted tombstone enumeration.")
        missing.append("storage_write boot1 tombstone enumeration")
    else:
        p.ok(
            "storage_write boot1: volume enumeration returned two unmounted "
            "tombstones and three appended non-slot partitions"
        )
    if STORAGE_WRITE_CONTINUATION_LINE not in serial1:
        p.failed(
            "storage_write boot1 did not verify large-directory continuation, "
            "token rotation and stale-token rejection."
        )
        missing.append("storage_write boot1 directory continuation")
    else:
        p.ok(
            "storage_write boot1: FAT32 71-entry and NovaFS 16-entry directories "
            "paged completely, legacy LIST_DIR paginated, and stale, forged, "
            "foreign, closed-handle, replayed-cookie and max_entries=0 requests were rejected"
        )
    identity = STORAGE_WRITE_IDENTITY.search(serial1)
    if identity is None or int(identity.group(1)) < 20:
        p.failed(
            "storage_write boot1 did not verify kernel-authenticated callers and "
            "per-user storage authorization."
        )
        missing.append("storage_write boot1 caller identity authorization")
    else:
        p.ok(
            "storage_write boot1: kernel-authenticated System, user and administrator "
            "principals enforced grants, revocation, stale/foreign handles, forged and "
            "malformed identity rejection with "
            + identity.group(1)
            + " identity negatives"
        )
    if "principal_revoke=pass" not in serial1:
        p.failed(
            "storage_write boot1 did not verify kernel user-principal revocation and rebind."
        )
        missing.append("storage_write boot1 principal revocation")
    else:
        p.ok(
            "storage_write boot1: role-none bind revoked the user principal to "
            "Unauthenticated, denied storage, and rebound with a fresh session generation"
        )
    if "[STORAGE-WRITE] queued ipc gate=busy" not in serial1:
        p.failed(
            "storage_write boot1 did not prove with a kernel-observable gate that "
            "the helper's call was queued before revocation."
        )
        missing.append("storage_write boot1 queued IPC gate")
    else:
        p.ok(
            "storage_write boot1: the endpoint reported STATUS_BUSY to the probe "
            "send, proving the helper's call was queued before revocation"
        )
    if (
        "[STORAGE-WRITE] queued ipc call-busy=pass" not in serial1
        or "[STORAGE-WRITE] queued ipc call-retry=pass" not in serial1
    ):
        p.failed(
            "storage_write boot1 did not verify the STATUS_BUSY call-retry contract "
            "for the runtime logging race."
        )
        missing.append("storage_write boot1 queued IPC busy retry")
    else:
        p.ok(
            "storage_write boot1: a concurrent call on the occupied endpoint "
            "reported STATUS_BUSY without delivery, and the retried call cleared "
            "BUSY after the receiver drained the pending sender"
        )
    if (
        "[STORAGE-WRITE] queued ipc revocation=pass identity=unauthenticated "
        "transfer=pass generation=advanced"
        not in serial1
    ):
        p.failed(
            "storage_write boot1 did not verify that revoking a queued IPC sender "
            "delivers its current identity and revalidates queued handle transfers."
        )
        missing.append("storage_write boot1 queued IPC revocation")
    else:
        p.ok(
            "storage_write boot1: a sender revoked while its call was queued "
            "delivered the current unauthenticated identity, the queued transferred "
            "endpoint was revalidated and installed, and handle generation advanced on "
            "slot reuse"
        )
    if (
        "[STORAGE-WRITE] queued ipc delivery-rejections=defense-in-depth "
        "policy-tested peer-dead,stale-handle runtime=not-exercised"
        not in serial1
    ):
        p.failed(
            "storage_write boot1 did not print the honest label for the "
            "STATUS_PEER_DEAD and STATUS_STALE_HANDLE delivery rejection paths."
        )
        missing.append("storage_write boot1 queued IPC rejection label")
    else:
        p.ok(
            "storage_write boot1: the queued-IPC fixture labelled the peer-dead and "
            "stale-handle delivery rejections as defense-in-depth with portable "
            "policy tests and no runtime exercise"
        )
    accounts_bootstrap = STORAGE_WRITE_ACCOUNTS_BOOTSTRAP.search(serial1)
    accounts = STORAGE_WRITE_ACCOUNTS.search(serial1)
    if (
        accounts_bootstrap is None
        or int(accounts_bootstrap.group(1)) < 2
        or accounts is None
        or int(accounts.group(1)) < 5
    ):
        p.failed(
            "storage_write boot1 did not verify the real accounts service caller "
            "authorization handlers."
        )
        missing.append("storage_write boot1 accounts runtime authorization")
    else:
        p.ok(
            "storage_write boot1: real accounts service enforced System-only owner "
            "creation, sign-in, lock, unlock, sign-out and caller denials with "
            + accounts.group(1)
            + " runtime negatives"
        )
    if (
        "[STORAGE] reaped dead owner handles: 1" not in serial1
        or "[STORAGE-WRITE] cleanup fixture rerun after dead owner reaping" not in serial1
    ):
        p.failed(
            "storage_write boot1 did not reclaim a dead process's open handle before "
            "serving the verifier probe."
        )
        missing.append("storage_write boot1 dead-owner handle reaping")
    else:
        p.ok(
            "storage_write boot1: storage reaped the dead first-probe directory handle "
            "before the verifier probe, and the volume cleanly unmounted"
        )
    if (
        "[IDENTITY] revoked live user principals after authority handle close: 1" not in serial1
        or "[STORAGE-WRITE] authority handle close revoke=pass" not in serial1
    ):
        p.failed(
            "storage_write boot1 did not revoke a live user principal when the last "
            "IdentityAuthority handle was closed explicitly."
        )
        missing.append("storage_write boot1 last-authority handle-close revocation")
    else:
        p.ok(
            "storage_write boot1: kernel immediately lowered a bound user principal when "
            "the last IdentityAuthority handle was closed explicitly, rejected a stale "
            "second close and kept storage fail-closed"
        )
    if STORAGE_WRITE_PARTITIONS_LINE not in serial1:
        p.failed("storage_write boot1 did not verify partition enumeration after unmount.")
        missing.append("storage_write boot1 partition enumeration")
    else:
        p.ok(
            "storage_write boot1: all six partitions were enumerated with unmounted "
            "tombstone, unrecognized, disabled, mount-failed and damaged states"
        )
    stats = STORAGE_WRITE_STATS.search(serial1)
    if stats is None:
        p.failed("storage_write boot1 did not report measured storage service resources.")
        missing.append("storage_write boot1 resource statistics")
    else:
        (
            stack,
            stack_limit,
            samples,
            static_bytes,
            static_limit,
            cache_bytes,
            open_files,
            open_dirs,
            reply_bytes,
            stats_partitions,
            stats_volumes,
        ) = (int(value) for value in stats.groups())
        if not (
            0 < stack <= stack_limit == 81920
            and samples > 0
            and 0 < static_bytes <= static_limit <= 65536
            and cache_bytes == 0
            and open_files >= 1
            and open_dirs >= 2
            and 0 < reply_bytes <= 8192
            and stats_partitions == 6
            and stats_volumes == 2
        ):
            p.failed(
                "storage_write boot1 reported out-of-range resource statistics: "
                + stats.group(0)
            )
            missing.append("storage_write boot1 resource statistics bounds")
        else:
            p.ok(
                "storage_write boot1 measured stack="
                + str(stack)
                + " B of "
                + str(stack_limit)
                + " B ("
                + str(samples)
                + " samples), static tables="
                + str(static_bytes)
                + " B of "
                + str(static_limit)
                + " B, directory cache="
                + str(cache_bytes)
                + " B, open-file peak="
                + str(open_files)
                + ", open-dir peak="
                + str(open_dirs)
                + ", largest reply="
                + str(reply_bytes)
                + " B"
            )
    identities1 = STORAGE_WRITE_IDENTITIES.search(serial1)
    if identities1 is None:
        p.failed("storage_write boot1 did not report both volume identities.")
        missing.append("storage_write boot1 volume identities")
        ids1 = None
    else:
        ids1 = (identities1.group(1), identities1.group(2))
        if ids1[0] == ids1[1] or set(ids1[0]) == {"0"} or set(ids1[1]) == {"0"}:
            p.failed("storage_write boot1 reported duplicate or zero volume IDs.")
            missing.append("storage_write boot1 distinct volume IDs")
        else:
            p.ok(
                "storage_write boot1: volumes reported IDs "
                + ids1[0]
                + " and "
                + ids1[1]
            )
    after_boot1 = hashlib.sha256(write_disk.read_bytes()).hexdigest()
    if after_boot1 == before_hash:
        p.failed("storage_write boot1 did not change the writable disk.")
        missing.append("storage_write boot1 disk modification")
    else:
        p.ok("storage_write boot1: writable disk changed after persisted writes")
    _save_storage_write_logs(report_dir, "boot1", serial1_path, stdout1, stderr1)

    serial2, serial2_path, stdout2, stderr2 = _run_storage_write_boot(
        qemu,
        iso,
        run_temp,
        write_disk,
        "boot2",
        args.timeout,
        [
            STORAGE_WRITE_REBOOT_LINE,
            "[SVC] Supervisor observed storage probe exit 0.",
        ],
    )
    _check_storage_write_boot(serial2, missing, "boot2", kernel_name)
    if STORAGE_WRITE_REBOOT_LINE not in serial2:
        p.failed("storage_write boot2 did not verify reboot persistence.")
        missing.append("storage_write boot2 persistence summary")
    else:
        p.ok("storage_write boot2: both 36,512-byte files read back after reboot")
    identities2 = STORAGE_WRITE_IDENTITIES.search(serial2)
    if identities2 is None or ids1 is None:
        p.failed("storage_write boot2 did not report both volume identities.")
        missing.append("storage_write boot2 volume identities")
    elif (identities2.group(1), identities2.group(2)) != ids1:
        p.failed("storage_write volume IDs changed across reboot.")
        missing.append("storage_write volume identity stability across reboot")
    else:
        p.ok("storage_write: volume IDs identical across reboot")
    after_boot2 = hashlib.sha256(write_disk.read_bytes()).hexdigest()
    if after_boot2 != after_boot1:
        p.failed("storage_write reboot verification changed the disk image.")
        missing.append("storage_write boot2 read-only verification")
    else:
        p.ok("storage_write boot2: disk hash unchanged by read-only verification")
    _save_storage_write_logs(report_dir, "boot2", serial2_path, stdout2, stderr2)

    fault_disk = _create_storage_write_disk(run_temp, True)
    blkdebug = run_temp / "blkdebug-flush.cfg"
    blkdebug.write_text(
        '[inject-error]\n'
        'event = "flush_to_os"\n'
        'errno = "5"\n'
        'iotype = "flush"\n'
        'state = "1"\n',
        encoding="utf-8",
        newline="\n",
    )
    p.info("Fault injection: blkdebug flush_to_os returns EIO for every flush")
    serialf, serialf_path, stdoutf, stderrf = _run_storage_write_boot(
        qemu,
        iso,
        run_temp,
        fault_disk,
        "fault",
        args.timeout,
        [
            STORAGE_WRITE_FAULT_LINE,
            "[SVC] Supervisor observed storage probe exit 0.",
        ],
        blkdebug,
    )
    _check_storage_write_boot(serialf, missing, "fault", kernel_name)
    if (
        STORAGE_WRITE_FAULT_LINE not in serialf
        or STORAGE_WRITE_FAULT_SUMMARY not in serialf
    ):
        p.failed("storage_write fault boot did not print the expected refusal summary.")
        missing.append("storage_write fault refusal summary")
    else:
        p.ok(
            "storage_write fault: failed mutations, failed flushes and three "
            "refused unmounts left both mounts dirty and intact"
        )
    for marker, description in (
        (
            "[STORAGE] global flush volume 0 status 18",
            "global flush attempted volume 0 and reported I/O error",
        ),
        (
            "[STORAGE] global flush volume 1 status 18",
            "global flush continued to volume 1 and reported I/O error",
        ),
        (
            "[STORAGE] unmount refused dirty volume 0 status 18",
            "forced unmount of dirty FAT32 volume was refused",
        ),
        (
            "[STORAGE] unmount refused dirty volume 1 status 18",
            "forced unmount of dirty NovaFS volume was refused",
        ),
    ):
        if marker not in serialf:
            p.failed("storage_write fault missing service log: " + marker)
            missing.append("storage_write fault " + description)
        else:
            p.ok("storage_write fault: " + description)
    global0 = serialf.find("[STORAGE] global flush volume 0 status 18")
    global1 = serialf.find("[STORAGE] global flush volume 1 status 18")
    if global0 < 0 or global1 < 0 or global0 > global1:
        p.failed("global flush did not attempt volumes in order after a failure.")
        missing.append("storage_write global flush continuation order")
    else:
        p.ok("storage_write fault: global flush continuation order verified")
    _save_storage_write_logs(report_dir, "fault", serialf_path, stdoutf, stderrf)

    if missing:
        for label, serial in (
            ("boot1", serial1),
            ("boot2", serial2),
            ("fault", serialf),
        ):
            if serial:
                p.info("")
                p.info("Serial tail (" + label + "):")
                p.info("----------------------------------------")
                p.info("\n".join(serial.splitlines()[-80:]))
                p.info("----------------------------------------")
        p.info("")
        p.info("QEMU BOOT TEST FAILED")
        return 1
    p.info("")
    p.info("QEMU BOOT TEST PASSED")
    return 0



def _run_one(argv=None):
    run_temp = p.external_tempdir("nova-boot-")
    try:
        return _run_one_impl(argv, run_temp)
    finally:
        shutil.rmtree(run_temp, ignore_errors=True)


def _run_one_impl(argv, run_temp):
    parser = argparse.ArgumentParser(
        prog="nova boot-test",
        description=(
            "Boot the production NOVA OS ISO (one automatic entry) or build "
            "and boot an isolated temporary diagnostic test image under OVMF "
            "in QEMU, capture the serial log and check the required markers."
        ),
    )
    parser.add_argument("--iso", help="ISO to boot (default: candidate ISO)")
    parser.add_argument(
        "--timeout",
        type=int,
        default=180,
        help="seconds to wait for the markers (default: 180)",
    )
    parser.add_argument(
        "--all",
        action="store_true",
        help=(
            "run the production and isolated diagnostic boot tests "
            "sequentially with the same timeout"
        ),
    )
    parser.add_argument(
        "--storage-probe-test",
        action="store_true",
        help=(
            "build and boot an isolated storage-probe test image with a "
            "disposable eight-partition FAT disk including a slot-limit "
            "partition and require the probe markers"
        ),
    )
    parser.add_argument(
        "--storage-write-test",
        action="store_true",
        help=(
            "build and boot an isolated writable FAT32/NovaFS probe image "
            "across two persistence boots and one blkdebug flush-fault boot"
        ),
    )
    parser.add_argument(
        "--exception-test",
        action="store_true",
        help=(
            "build and boot an isolated exception-test image and require the "
            "exception, IST stack and descriptor markers"
        ),
    )
    parser.add_argument(
        "--page-fault-test",
        action="store_true",
        help=(
            "build and boot an isolated page-fault-test image and require "
            "the CR2, error-code and handler markers"
        ),
    )
    parser.add_argument(
        "--driver-test",
        action="store_true",
        help=(
            "boot the production kernel with a QEMU edu device and require "
            "the driver, MSI and cleanup markers"
        ),
    )
    parser.add_argument(
        "--dma-test",
        action="store_true",
        help=(
            "boot the production kernel with a QEMU edu device and require "
            "the bounded DMA round-trip markers"
        ),
    )
    parser.add_argument(
        "--block-test",
        action="store_true",
        help=(
            "build and boot an isolated block-device test image on i440fx "
            "with a disposable ATA disk and require the read-only sector markers"
        ),
    )
    parser.add_argument(
        "--report-dir",
        metavar="DIR",
        help=(
            "copy this run's serial and QEMU logs to DIR for explicit "
            "debugging or evidence capture"
        ),
    )
    parser.add_argument(
        "--show-serial",
        action="store_true",
        help="print the full serial output after a passing test",
    )
    args = parser.parse_args(argv)

    modes = (
        int(args.storage_probe_test)
        + int(args.storage_write_test)
        + int(args.exception_test)
        + int(args.page_fault_test)
        + int(args.driver_test)
        + int(args.dma_test)
        + int(args.block_test)
    )
    if modes > 1:
        parser.error("choose only one test mode")

    mode_key = _mode_key(args)
    production_mode = mode_key in ("normal", "driver", "dma")
    if production_mode:
        entry_key = "normal"
        entry = p.BOOT_ENTRY_BY_KEY[entry_key]
        entry_index = p.BOOT_ENTRY_INDEX[entry_key]
        iso = _select_iso(args.iso)
    else:
        if args.iso:
            raise p.ToolError(
                "Diagnostic tests build isolated temporary test images; "
                "--iso applies only to the production tests (normal, driver, DMA)."
            )
        entry_key = mode_key
        entry = p.DIAGNOSTIC_ENTRY_BY_KEY[entry_key]
        entry_index = 1
        iso = None

    qemu = p.find_qemu()
    if not qemu:
        raise p.ToolError("qemu-system-x86_64 was not found. Install QEMU.")

    p.require_file(p.OVMF_CODE, "tools/ovmf/x64/code.fd")
    p.require_file(p.OVMF_VARS, "tools/ovmf/x64/vars.fd")

    if not production_mode:
        iso = build.build_diagnostic_iso(entry_key, run_temp)
        p.info(
            "Diagnostic test image: temporary single-entry ISO (removed after the test)"
        )
    report_dir = Path(args.report_dir).resolve() if args.report_dir else None
    if mode_key == "storage_write":
        return _check_storage_write(args, qemu, run_temp, iso, report_dir)
    stamp = _timestamp() + "-" + mode_key
    serial_path = run_temp / ("boot-" + stamp + ".log")
    stdout_path = run_temp / ("qemu-stdout-" + stamp + ".log")
    stderr_path = run_temp / ("qemu-stderr-" + stamp + ".log")

    scheduler_blocking = mode_key in ("normal", "driver", "dma", "storage_probe")
    markers = list(REQUIRED_MARKERS)
    if mode_key == "block":
        markers = [
            marker
            for marker in markers
            if not marker[0].startswith(BLOCK_EXCLUDED_PREFIXES)
        ]
    if not scheduler_blocking:
        markers = [
            marker
            for marker in markers
            if not marker[0].startswith(SCHED_BLOCKING_MARKER_PREFIXES)
        ]
    if mode_key in ("normal", "storage_probe"):
        markers.extend(SERVICE_MARKERS)
        markers.extend(SESSION_MARKERS)
    if mode_key == "normal":
        markers.extend(TERMINAL_MARKERS)
    if mode_key == "normal":
        markers.extend(STORAGE_ABSENT_MARKERS)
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

    variables = _temporary_vars(run_temp)
    block_disk = None
    block_expected = None
    block_hash = None
    process = None
    exited_early = False
    monitor_pipe = None

    if mode_key == "block":
        block_disk, block_expected = _create_block_disk(run_temp)
        block_hash = hashlib.sha256(block_disk.read_bytes()).hexdigest()
        p.info("Disposable disk: temporary (removed after the test)")
    elif mode_key == "storage_probe":
        block_disk = _create_storage_probe_disk(run_temp)
        block_hash = hashlib.sha256(block_disk.read_bytes()).hexdigest()
        p.info("Disposable disk: temporary (removed after the test)")

    p.info("")
    p.info("NOVA OS QEMU boot test")
    p.info("Host: " + p.host_description())
    p.info("ISO: " + str(iso))
    p.info("Boot entry: " + str(entry_index) + " (" + entry["label"] + ")")
    p.info("QEMU: " + str(qemu))
    p.info("Serial log: temporary (use --report-dir DIR to keep logs)")
    if report_dir is not None:
        p.info("Report directory: " + str(report_dir))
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

    if args.storage_probe_test:
        p.info(
            "Test mode: isolated storage probe with disposable eight-partition FAT disk"
        )

    if args.storage_write_test:
        p.info("Test mode: isolated writable FAT32/NovaFS storage probe")

    try:
        command = _command(
            qemu,
            iso,
            serial_path,
            variables,
            "none",
            args.driver_test or args.dma_test,
            "pc" if mode_key == "block" else "q35",
            block_disk,
        )
        p.info("Starting QEMU...")

        with open(stdout_path, "w", encoding="utf-8") as out, open(
            stderr_path, "w", encoding="utf-8"
        ) as err:
            process = subprocess.Popen(
                command,
                cwd=str(p.ROOT),
                stdin=subprocess.PIPE,
                stdout=out,
                stderr=err,
            )
            monitor_pipe = process.stdin

            if monitor_pipe is None:
                raise p.ToolError("QEMU did not provide a monitor pipe.")

            # Every test image has a single entry with Limine timeout 0, so
            # Limine boots it automatically without showing or waiting on a
            # menu. The monitor is used only for injected keyboard input.
            deadline = time.monotonic() + args.timeout
            keyboard_sent = False
            keyboard_error = None
            scheduler_key_sent = False
            scheduler_error = None
            terminal_sent = False
            terminal_error = None
            mouse_sent = False
            mouse_error = None
            session_shortcut_sent = False
            session_shortcut_error = None
            terminal_close_sent = False
            terminal_close_error = None
            deadline_after_session = deadline

            while time.monotonic() < deadline:
                time.sleep(0.5)

                if serial_path.is_file():
                    current = serial_path.read_text(
                        encoding="utf-8", errors="replace"
                    )

                    if not keyboard_sent and KEYBOARD_READY in current:
                        keyboard_sent = True

                        try:
                            _send_monitor(monitor_pipe, "sendkey a 50")
                            _send_monitor(monitor_pipe, "sendkey b 50")
                            _send_monitor(monitor_pipe, "sendkey shift-x 50")
                        except p.ToolError as error:
                            keyboard_error = str(error)

                    if (
                        mode_key in ("normal", "driver", "dma", "storage_probe")
                        and not scheduler_key_sent
                        and _SCHED_BLOCKING_WAIT_MARKER in current
                    ):
                        scheduler_key_sent = True

                        try:
                            # Inject after the reader has entered its wait. The
                            # short hold keeps both make and break local to the
                            # test; the owner release and the next owner grant
                            # both clear the queue, so no event can leak into
                            # another keyboard test.
                            _send_monitor(monitor_pipe, "sendkey a 1")
                        except p.ToolError as error:
                            scheduler_error = str(error)

                    if (
                        mode_key == "normal"
                        and not mouse_sent
                        and "[SESSION] Neutral session ready" in current
                    ):
                        mouse_sent = True
                        deadline_after_session = time.monotonic() + 90.0
                        try:
                            _exercise_session_mouse(
                                monitor_pipe,
                                serial_path,
                                process,
                                deadline_after_session,
                            )
                        except (p.ToolError, TerminalInputError) as error:
                            mouse_error = str(error)

                    if (
                        mode_key == "normal"
                        and mouse_sent
                        and mouse_error is None
                        and not session_shortcut_sent
                        and _pointer_event_count(serial_path) >= 7
                    ):
                        session_shortcut_sent = True
                        try:
                            _send_monitor(monitor_pipe, "sendkey ctrl-alt-t 50")
                        except p.ToolError as error:
                            session_shortcut_error = str(error)

                    if (
                        mode_key == "normal"
                        and session_shortcut_sent
                        and session_shortcut_error is None
                        and not terminal_sent
                        and _TERMINAL_PROMPT in current
                    ):
                        terminal_sent = True
                        try:
                            _send_terminal_sequence(
                                monitor_pipe,
                                serial_path,
                                process,
                                time.monotonic() + 90.0,
                            )
                            terminal_close_sent = True
                            _send_monitor(monitor_pipe, "sendkey ctrl-alt-q 50")
                        except (p.ToolError, TerminalInputError) as error:
                            terminal_error = str(error)

                    ready_for_break = all(
                        text in current for text, _label in markers
                    )
                    if mode_key == "normal":
                        ready_for_break = (
                            ready_for_break
                            and terminal_close_sent
                            and current.count("[SESSION] Neutral session ready") >= 2
                            and "[SVC] Terminal closed cleanly; returning to neutral session."
                            in current
                        )

                    if ready_for_break:
                        break

                if process.poll() is not None:
                    exited_early = True
                    break

        if process.poll() is None:
            p.info("Stopping QEMU...")
            _stop_qemu(process)
    finally:
        _stop_qemu(process)
        if monitor_pipe is not None:
            try:
                monitor_pipe.close()
            except OSError:
                pass
        if variables.exists():
            variables.unlink()

    serial = ""
    if serial_path.is_file():
        serial = serial_path.read_text(encoding="utf-8", errors="replace")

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

        saved_serial = _save_report_logs(
            report_dir, serial_path, stdout_path, stderr_path
        )
        if saved_serial is not None:
            p.info("Serial log: " + str(saved_serial))
        return 1

    # Driver and DMA modes boot the normal kernel and stop once their own
    # marker set is present. The kernel can keep running into the Terminal
    # security tests during the harness polling interval, so ignore any partial
    # Terminal-security logs there; they are only required in normal mode and
    # must not make spawn/fault accounting nondeterministic.
    full_serial = serial
    if mode_key in ("driver", "dma"):
        security_start = _SECURITY_PHASE_START.search(serial)
        if security_start is not None:
            serial = serial[:security_start.start()]

    visible_serial = ANSI_ESCAPE.sub("", serial)
    expected_kernel = entry["kernel"]
    loaded_kernel = LIMINE_BOOT_PATH.search(visible_serial)
    missing = []

    if not loaded_kernel or loaded_kernel.group(1) != expected_kernel:
        actual = loaded_kernel.group(1) if loaded_kernel else "none"
        p.failed(
            "Limine loaded "
            + actual
            + " instead of the expected "
            + expected_kernel
            + "."
        )
        missing.append("expected Limine kernel " + expected_kernel)
    else:
        p.ok("Limine loaded kernel: " + expected_kernel)

    for text, label in markers:
        if text in serial:
            p.ok("Serial marker: " + label)
        else:
            p.failed("Missing serial marker: " + label)
            missing.append(text)

    _check_pci(serial, missing)
    _check_frame_reclamation(serial, missing)

    if keyboard_error is not None:
        p.failed("The PS/2 keyboard key injection failed: " + keyboard_error)
        missing.append("PS/2 keyboard key injection")
    else:
        _check_keyboard(serial, missing)

    if mode_key in ("normal", "storage_probe"):
        _check_startup(serial, missing)
        for label, error in (
            ("QEMU PS/2 mouse injection", mouse_error),
            ("neutral session Terminal shortcut injection", session_shortcut_error),
        ):
            if error is not None:
                p.failed("The " + label + " failed: " + error)
                missing.append(label)
        _check_session(
            serial,
            missing,
            expect_return=(mode_key == "normal"),
        )
        if mode_key == "normal":
            if terminal_error is not None:
                p.failed("The Terminal keyboard injection failed: " + terminal_error)
                missing.append("Terminal keyboard injection")
            else:
                _check_terminal(serial, missing)

    if scheduler_blocking:
        if scheduler_error is not None:
            p.failed(
                "The scheduler blocking test key injection failed: "
                + scheduler_error
            )
            missing.append("scheduler blocking key injection")
        else:
            _check_scheduling_blocking(serial, missing)

    _check_concurrent_user(
        serial,
        missing,
        require_terminal_security=mode_key in ("normal", "storage_probe"),
        scheduler_blocking=scheduler_blocking,
    )

    if args.exception_test:
        _check_exception_details(serial, missing)

    if args.page_fault_test:
        _check_page_fault_details(serial, missing)

    if mode_key == "block" and block_disk is not None and block_expected is not None:
        _check_block(serial, missing, block_expected, block_disk, block_hash)
    elif mode_key == "storage_probe" and block_disk is not None:
        _check_storage_probe(serial, missing, block_disk, block_hash)
    elif mode_key == "normal":
        _check_service(serial, missing)
    elif (
        ATA_ACCESS_MARKER in serial
        or STORAGE_ACCESS_MARKER in serial
        or GPT_ACCESS_MARKER in serial
        or PARTITION_ACCESS_MARKER in serial
        or FAT_ACCESS_MARKER in serial
    ):
        p.failed("Ordinary boot accessed an ATA, storage, GPT, partition or FAT device.")
        missing.append("no ATA, storage, GPT, partition or FAT access on ordinary boot")
    else:
        p.ok("No ATA or storage access on ordinary boot.")

    if missing or args.show_serial:
        p.info("")
        p.info("Serial output:")
        p.info("----------------------------------------")
        p.info(full_serial.rstrip())
        p.info("----------------------------------------")
    else:
        p.info("")
        p.info("Full serial output is available with --show-serial or --report-dir.")

    if missing:
        _print_qemu_tails(stdout_path, stderr_path)
        saved_serial = _save_report_logs(
            report_dir, serial_path, stdout_path, stderr_path
        )
        p.info("")
        p.info("QEMU BOOT TEST FAILED")
        if saved_serial is not None:
            p.info("Serial log: " + str(saved_serial))
        else:
            p.info("Temporary logs were removed after printing diagnostics.")
        return 1

    saved_serial = _save_report_logs(
        report_dir, serial_path, stdout_path, stderr_path
    )
    p.info("")
    p.info("QEMU BOOT TEST PASSED")
    if saved_serial is not None:
        p.info("Serial log: " + str(saved_serial))
    else:
        p.info("Logs are temporary and were cleaned up (use --report-dir DIR to keep them).")
    return 0


def _run_suite(argv):
    parser = argparse.ArgumentParser(
        prog="nova boot-test --all",
        description=(
            "Boot the production ISO and build/boot each isolated diagnostic "
            "test image sequentially. The suite writes validation evidence "
            "only after every test passes."
        ),
    )
    parser.add_argument(
        "--iso",
        help=(
            "Production-format ISO for normal/driver/DMA tests "
            "(default: build/testing/nova-os-uefi-candidate.iso)"
        ),
    )
    parser.add_argument(
        "--timeout",
        type=int,
        default=180,
        help="seconds to wait for each test's markers (default: 180)",
    )
    parser.add_argument(
        "--report-dir",
        metavar="DIR",
        help="copy each test's serial and QEMU logs to DIR for explicit diagnostics",
    )
    parser.add_argument(
        "--evidence",
        metavar="PATH",
        help=(
            "write validation evidence to PATH (default: testing candidate "
            "validation record for the candidate ISO; required for a custom ISO)"
        ),
    )
    args = parser.parse_args([item for item in argv if item != "--all"])

    iso = _select_iso(args.iso)
    before = p.sha256_file(iso)

    if args.evidence:
        evidence_path = Path(args.evidence).expanduser().resolve()
    elif iso == p.CANDIDATE_ISO.resolve():
        evidence_path = p.VALIDATION_REPORT
    else:
        raise p.ToolError(
            "A custom ISO boot-test suite requires --evidence PATH so it "
            "cannot overwrite candidate validation evidence."
        )

    if evidence_path.exists():
        evidence_path.unlink()

    tests = (
        ("normal", []),
        ("storage_probe", ["--storage-probe-test"]),
        ("storage_write", ["--storage-write-test"]),
        ("exception", ["--exception-test"]),
        ("page_fault", ["--page-fault-test"]),
        ("block", ["--block-test"]),
        ("driver", ["--driver-test"]),
        ("dma", ["--dma-test"]),
    )
    results = {}

    for name, option in tests:
        p.section("Boot test: " + name)
        child = ["--timeout", str(args.timeout)]
        if name in ("normal", "driver", "dma"):
            child.extend(["--iso", str(iso)])
        if args.report_dir:
            child.extend(
                ["--report-dir", str(Path(args.report_dir).expanduser().resolve())]
            )
        child.extend(option)
        results[name] = "passed" if _run_one(child) == 0 else "failed"

    after = p.sha256_file(iso)
    if before != after:
        p.failed("The production ISO changed during the test suite.")
        return 1

    failed = [name for name, result in results.items() if result != "passed"]
    if failed:
        p.failed("Failed boot tests: " + ", ".join(failed))
        p.info("No validation evidence was written. Promotion is blocked.")
        return 1

    source_commit, source_dirty = p.source_revision()
    evidence = {
        "iso": str(iso),
        "sha256": after,
        "size": iso.stat().st_size,
        "source_commit": source_commit,
        "source_dirty": source_dirty,
        "tests": results,
        "required_entries": [
            "normal",
            "storage_probe",
            "storage_write",
            "exception",
            "page_fault",
            "block",
            "driver",
            "dma",
        ],
    }
    evidence_path.parent.mkdir(parents=True, exist_ok=True)
    p.write_text_lf(
        evidence_path,
        json.dumps(evidence, indent=2, sort_keys=True) + "\n",
    )
    p.info("")
    p.info("Validation evidence: " + str(evidence_path))
    p.info("NOVA BOOT SUITE PASSED")
    return 0


def main(argv=None):
    arguments = list(sys.argv[1:] if argv is None else argv)

    if "--all" not in arguments:
        return _run_one(arguments)

    return _run_suite(arguments)
