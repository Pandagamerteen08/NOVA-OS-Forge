"""Runtime acceptance harness for the NOVA OS pre-desktop milestone.

This module builds disposable disk images, boots the candidate ISO in QEMU
with those disks attached, injects keyboard input through the QEMU monitor,
and checks the serial markers and the files that the system wrote to disk.

Only regenerable temporary files are created, inside the configured
development log directory or a caller-supplied temporary directory. Nothing
here writes application runtime logs to the development log directory: live
runtime logs are mirrored into the repository ``runtime-logs/`` tree.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
import binascii
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import project as p  # noqa: E402
import runtime_logs  # noqa: E402
import test_boot  # noqa: E402

SECTOR = 512
FAT32_RESERVED = 32
FAT32_FATS = 2
FAT32_MIN_CLUSTERS = 65_525
FAT32_PREFERRED_MAX_CLUSTERS = 524_288

GPT_BASIC_DATA = bytes(
    [0xA2, 0xA0, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44,
     0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7]
)


class AcceptanceError(Exception):
    """A runtime acceptance check failed."""


def _lfn_checksum(short_name: bytes) -> int:
    total = 0
    for byte in short_name:
        total = (((total & 1) << 7) + (total >> 1) + byte) & 0xFF
    return total


def _short_name_for(name: str, used: set[bytes]) -> tuple[bytes, bool]:
    """Return the stored 11-byte short name and whether an LFN is needed."""
    upper = name.upper()
    stem, dot, ext = upper.partition(".")
    simple = (
        dot
        and name == upper
        and 1 <= len(stem) <= 8
        and 1 <= len(ext) <= 3
        and all(c.isalnum() or c in "_-~" for c in stem + ext)
    )
    if simple:
        short = (stem.ljust(8) + ext.ljust(3)).encode("ascii")
        if short not in used:
            used.add(short)
            return short, False
    base_chars = "".join(c for c in stem if c.isalnum())
    ext_chars = "".join(c for c in ext if c.isalnum())[:3]
    if not base_chars:
        base_chars = "FILE"
    for index in range(1, 1000):
        tail = "~%d" % index
        alias = base_chars[: 8 - len(tail)] + tail
        short = (alias.ljust(8) + ext_chars.ljust(3)).encode("ascii")
        if short not in used:
            used.add(short)
            return short, True
    raise AcceptanceError("could not allocate a short name for " + name)


def _lfn_slots(short_name: bytes, long_name: str) -> list[bytes]:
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
    checksum = _lfn_checksum(short_name)
    slots: list[bytes] = []
    for ordinal in range(count, 0, -1):
        entry = bytearray(32)
        entry[0] = ordinal | (0x40 if ordinal == count else 0)
        entry[11] = 0x0F
        entry[13] = checksum
        for index, offset in enumerate(
            (1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30)
        ):
            struct.pack_into("<H", entry, offset, padded[(ordinal - 1) * 13 + index])
        slots.append(bytes(entry))
    return slots


def _fat_layout(total_sectors: int, spc: int):
    if total_sectors <= FAT32_RESERVED:
        return None
    entries_guess = (total_sectors - FAT32_RESERVED) // spc + 2
    fat_size = (entries_guess * 4 + SECTOR - 1) // SECTOR
    for _ in range(8):
        metadata = FAT32_RESERVED + FAT32_FATS * fat_size
        if metadata >= total_sectors:
            return None
        clusters = (total_sectors - metadata) // spc
        needed = ((clusters + 2) * 4 + SECTOR - 1) // SECTOR
        if needed <= fat_size:
            if fat_size * SECTOR // 4 < clusters + 2:
                fat_size += 1
                continue
            return fat_size, clusters
        fat_size = needed
    return None


class _Dir:
    def __init__(self) -> None:
        self.children: dict[str, _Dir | bytearray] = {}
        self.cluster = 0
        self.clusters: list[int] = []


class _Fat32:
    """Minimal deterministic FAT32 image builder with long file names."""

    def __init__(self, total_sectors: int, *, label: str = "NOVA TEST") -> None:
        self.total = total_sectors
        self.label = label
        self.spc = 0
        self.fat_size = 0
        self.clusters = 0
        for spc in (1, 2, 4, 8, 16, 32, 64, 128):
            layout = _fat_layout(total_sectors, spc)
            if layout is None:
                continue
            fat_size, clusters = layout
            if FAT32_MIN_CLUSTERS <= clusters <= FAT32_PREFERRED_MAX_CLUSTERS:
                self.spc, self.fat_size, self.clusters = spc, fat_size, clusters
                break
        if not self.spc:
            raise AcceptanceError("volume size is not a valid FAT32 size")
        self.data_start = FAT32_RESERVED + FAT32_FATS * self.fat_size
        self.cluster_bytes = SECTOR * self.spc
        self.fat = [0] * (self.clusters + 2)
        self.fat[0] = 0x0FFFFFF8
        self.fat[1] = 0x0FFFFFFF
        self.next_cluster = 2
        self.data = bytearray(total_sectors * SECTOR)
        self.root = _Dir()

    def _allocate(self, count: int) -> list[int]:
        if self.next_cluster + count - 1 > self.clusters + 1:
            raise AcceptanceError("FAT32 fixture is full")
        result = list(range(self.next_cluster, self.next_cluster + count))
        self.next_cluster += count
        return result

    def add_file(self, path: str, content: bytes) -> None:
        parts = [part for part in path.split("/") if part]
        directory = self.root
        for part in parts[:-1]:
            child = directory.children.get(part)
            if child is None:
                child = _Dir()
                directory.children[part] = child
            if not isinstance(child, _Dir):
                raise AcceptanceError("path component is a file: " + part)
            directory = child
        if parts[-1] in directory.children:
            raise AcceptanceError("duplicate fixture path: " + path)
        directory.children[parts[-1]] = bytearray(content)

    def _entry_slots(self, name: str, used: set[bytes], is_dir: bool, cluster: int, size: int) -> list[bytes]:
        short, needs_lfn = _short_name_for(name, used)
        slots: list[bytes] = []
        if needs_lfn:
            slots.extend(_lfn_slots(short, name))
        entry = bytearray(32)
        entry[:11] = short
        entry[11] = 0x10 if is_dir else 0x20
        struct.pack_into("<H", entry, 20, (cluster >> 16) & 0xFFFF)
        struct.pack_into("<H", entry, 26, cluster & 0xFFFF)
        struct.pack_into("<I", entry, 28, size)
        slots.append(bytes(entry))
        return slots

    def build(self) -> bytes:
        # Directory entries need child clusters before parent rendering, so
        # allocate every directory's clusters first in a depth-first walk.
        self._allocate_directories(self.root)
        self._render(self.root)
        self._write_metadata()
        return bytes(self.data)

    def _allocate_directories(self, directory: _Dir) -> None:
        slots_per_cluster = self.cluster_bytes // 32
        used: set[bytes] = set()
        entries: list[tuple[str, _Dir | bytearray, list[bytes]]] = []
        for name in sorted(directory.children, key=lambda item: item.upper()):
            child = directory.children[name]
            if isinstance(child, _Dir):
                entry = self._entry_slots(name, used, True, 0, 0)
            else:
                entry = self._entry_slots(name, used, False, 0, len(child))
            entries.append((name, child, entry))
        total_slots = sum(len(item[2]) for item in entries) + 1
        count = max((total_slots + slots_per_cluster - 1) // slots_per_cluster, 1)
        # Allocate the root directory first so it occupies cluster 2.
        directory.clusters = self._allocate(count)
        directory.cluster = directory.clusters[0]
        for index in range(len(directory.clusters) - 1):
            self.fat[directory.clusters[index]] = directory.clusters[index + 1]
        self.fat[directory.clusters[-1]] = 0x0FFFFFFF
        directory._entries = entries  # type: ignore[attr-defined]
        for _name, child, _entry in entries:
            if isinstance(child, _Dir):
                self._allocate_directories(child)

    def _render(self, directory: _Dir) -> None:
        slots: list[bytes] = []
        for name, child, entry_slots in directory._entries:  # type: ignore[attr-defined]
            if isinstance(child, _Dir):
                self._render(child)
                entry = bytearray(entry_slots[-1])
                struct.pack_into("<H", entry, 20, (child.cluster >> 16) & 0xFFFF)
                struct.pack_into("<H", entry, 26, child.cluster & 0xFFFF)
                slots.extend(entry_slots[:-1])
                slots.append(bytes(entry))
                continue
            data = bytes(child)
            if data:
                count = (len(data) + self.cluster_bytes - 1) // self.cluster_bytes
                clusters = self._allocate(count)
                for index in range(len(clusters) - 1):
                    self.fat[clusters[index]] = clusters[index + 1]
                self.fat[clusters[-1]] = 0x0FFFFFFF
                for index, cluster in enumerate(clusters):
                    chunk = data[index * self.cluster_bytes:(index + 1) * self.cluster_bytes]
                    position = self.data_start * SECTOR + (cluster - 2) * self.cluster_bytes
                    self.data[position:position + len(chunk)] = chunk
                entry = bytearray(entry_slots[-1])
                struct.pack_into("<H", entry, 20, (clusters[0] >> 16) & 0xFFFF)
                struct.pack_into("<H", entry, 26, clusters[0] & 0xFFFF)
                entry_slots[-1] = bytes(entry)
            slots.extend(entry_slots)
        slots.append(bytes(32))
        raw = bytearray(len(directory.clusters) * self.cluster_bytes)
        for index, slot in enumerate(slots):
            raw[index * 32:(index + 1) * 32] = slot
        for index, cluster in enumerate(directory.clusters):
            start = index * self.cluster_bytes
            position = self.data_start * SECTOR + (cluster - 2) * self.cluster_bytes
            self.data[position:position + self.cluster_bytes] = raw[start:start + self.cluster_bytes]

    def _write_metadata(self) -> None:
        boot = bytearray(SECTOR)
        boot[0:3] = b"\xeb\x58\x90"
        boot[3:11] = b"NOVA OS "
        struct.pack_into("<H", boot, 11, SECTOR)
        boot[13] = self.spc
        struct.pack_into("<H", boot, 14, FAT32_RESERVED)
        boot[16] = FAT32_FATS
        struct.pack_into("<H", boot, 17, 0)
        struct.pack_into("<H", boot, 19, 0)
        boot[21] = 0xF8
        struct.pack_into("<H", boot, 22, 0)
        struct.pack_into("<H", boot, 24, 63)
        struct.pack_into("<H", boot, 26, 255)
        struct.pack_into("<I", boot, 28, 0)
        struct.pack_into("<I", boot, 32, self.total)
        struct.pack_into("<I", boot, 36, self.fat_size)
        struct.pack_into("<H", boot, 40, 0)
        struct.pack_into("<H", boot, 42, 0)
        struct.pack_into("<I", boot, 44, 2)
        struct.pack_into("<H", boot, 48, 1)
        struct.pack_into("<H", boot, 50, 6)
        boot[64] = 0x80
        boot[66] = 0x29
        struct.pack_into("<I", boot, 67, 0x4E4F5641)
        boot[71:82] = self.label.upper().encode("ascii", "replace")[:11].ljust(11, b" ")
        boot[82:90] = b"FAT32   "
        boot[510:512] = b"\x55\xaa"
        self.data[0:SECTOR] = boot
        self.data[6 * SECTOR:7 * SECTOR] = boot
        fsinfo = bytearray(SECTOR)
        struct.pack_into("<I", fsinfo, 0, 0x41615252)
        struct.pack_into("<I", fsinfo, 484, 0x61417272)
        struct.pack_into("<I", fsinfo, 488, 0xFFFFFFFF)
        struct.pack_into("<I", fsinfo, 492, 0xFFFFFFFF)
        struct.pack_into("<I", fsinfo, 508, 0xAA550000)
        self.data[SECTOR:2 * SECTOR] = fsinfo
        self.data[7 * SECTOR:8 * SECTOR] = fsinfo
        fat_bytes = bytearray(self.fat_size * SECTOR)
        for index, value in enumerate(self.fat):
            struct.pack_into("<I", fat_bytes, index * 4, value)
        for copy in range(FAT32_FATS):
            position = (FAT32_RESERVED + copy * self.fat_size) * SECTOR
            self.data[position:position + len(fat_bytes)] = fat_bytes


def build_fat32_disk(path: Path, size_bytes: int, files: dict[str, bytes], *, label: str = "NOVA TEST") -> None:
    """Create a GPT disk with one writable FAT32 partition and files."""
    total_sectors = size_bytes // SECTOR
    start_lba = 2048
    last_lba = total_sectors - 34
    partition_sectors = last_lba - start_lba + 1
    fat = _Fat32(partition_sectors, label=label)
    for name in sorted(files):
        fat.add_file(name, files[name])
    volume = fat.build()

    image = bytearray(total_sectors * SECTOR)
    mbr = bytearray(SECTOR)
    mbr[446 + 4] = 0xEE
    struct.pack_into("<I", mbr, 446 + 8, 1)
    struct.pack_into("<I", mbr, 446 + 12, total_sectors - 1)
    mbr[510:512] = b"\x55\xaa"
    image[0:SECTOR] = mbr
    entries = bytearray(128 * 128)
    entries[0:16] = GPT_BASIC_DATA
    entries[16:32] = bytes([0x5A]) * 16
    struct.pack_into("<QQQ", entries, 32, start_lba, last_lba, 0)
    label_bytes = "NOVA-SYS".encode("utf-16-le")
    entries[56:56 + len(label_bytes)] = label_bytes
    entries_crc = binascii.crc32(entries) & 0xFFFFFFFF

    def header(current: int, backup: int, entries_lba: int) -> bytes:
        raw = bytearray(SECTOR)
        struct.pack_into(
            "<8sIIIIQQQQ16sQIII", raw, 0, b"EFI PART", 0x00010000, 92, 0, 0,
            current, backup, 34, total_sectors - 34, bytes([0x42]) * 16,
            entries_lba, 128, 128, entries_crc,
        )
        struct.pack_into("<I", raw, 16, binascii.crc32(raw[:92]) & 0xFFFFFFFF)
        return bytes(raw)

    primary = header(1, total_sectors - 1, 2)
    backup_entries_lba = total_sectors - 33
    backup = header(total_sectors - 1, 1, backup_entries_lba)
    image[SECTOR:2 * SECTOR] = primary
    image[2 * SECTOR:2 * SECTOR + len(entries)] = entries
    image_start = backup_entries_lba * SECTOR
    image[image_start:image_start + len(entries)] = entries
    image[(total_sectors - 1) * SECTOR:total_sectors * SECTOR] = backup
    image[start_lba * SECTOR:start_lba * SECTOR + len(volume)] = volume
    path.write_bytes(image)


def _serial_wait(serial_path: Path, needles, timeout: float) -> str:
    deadline = time.monotonic() + timeout
    text = ""
    while time.monotonic() < deadline:
        if serial_path.is_file():
            text = serial_path.read_text(encoding="utf-8", errors="replace")
            if all(needle in text for needle in needles):
                return text
        time.sleep(0.3)
    return text


def _key(monitor, name: str, hold: int = 40) -> None:
    test_boot._send_monitor(monitor, "sendkey %s %d" % (name, hold))
    time.sleep(0.18)


def _type_text(monitor, text: str) -> None:
    for character in text:
        try:
            name = test_boot._terminal_key_name(character)
        except test_boot.TerminalInputError as error:
            raise AcceptanceError(str(error)) from error
        _key(monitor, name)


class QemuRun:
    def __init__(self, iso: Path | None, disk: Path | None, work: Path, *, machine: str = "q35",
                 extra_args=None, display: str = "none") -> None:
        self.iso = iso
        self.disk = disk
        self.work = work
        self.machine = machine
        self.extra_args = list(extra_args or [])
        self.display = display
        self.qemu = p.find_qemu()
        if not self.qemu:
            raise AcceptanceError("qemu-system-x86_64 was not found")
        self.stamp = time.strftime("%Y%m%d-%H%M%S")
        self.serial = work / ("serial-%s.log" % self.stamp)
        self.stdout_path = work / ("qemu-stdout-%s.log" % self.stamp)
        self.stderr_path = work / ("qemu-stderr-%s.log" % self.stamp)
        self.variables = test_boot._temporary_vars(work)
        self.process = None
        self.monitor = None
        self.out = None
        self.err = None

    def start(self) -> None:
        if self.iso is None:
            # Installed-disk boot: OVMF starts from the attached fixed disk
            # with no ISO or optical device present.
            command = [
                str(self.qemu), "-accel", "tcg,tb-size=128", "-m", "512",
                "-machine", self.machine, "-cpu", "qemu64,+rdrand,+rdseed",
                "-serial", "file:" + self.serial.as_posix(),
                "-nic", "none", "-no-reboot",
                "-drive", "if=pflash,format=raw,unit=0,readonly=on,file="
                + p.OVMF_CODE.as_posix(),
                "-drive", "if=pflash,format=raw,unit=1,file=" + self.variables.as_posix(),
                "-boot", "order=c", "-monitor", "stdio",
            ]
            if self.display:
                command.extend(["-display", self.display])
        else:
            command = test_boot._command(
                self.qemu, self.iso, self.serial, self.variables, self.display,
                False, self.machine, self.disk,
            )
        command.extend(self.extra_args)
        self.out = open(self.stdout_path, "w", encoding="utf-8")
        self.err = open(self.stderr_path, "w", encoding="utf-8")
        self.process = subprocess.Popen(
            command, cwd=str(p.ROOT), stdin=subprocess.PIPE,
            stdout=self.out, stderr=self.err,
        )
        self.monitor = self.process.stdin
        if self.monitor is None:
            raise AcceptanceError("QEMU did not provide a monitor pipe")

    def text(self) -> str:
        if self.serial.is_file():
            return self.serial.read_text(encoding="utf-8", errors="replace")
        return ""

    def wait(self, needles, timeout: float) -> str:
        return _serial_wait(self.serial, needles, timeout)

    def wait_count(self, needle: str, count: int, timeout: float) -> str:
        deadline = time.monotonic() + timeout
        text = ""
        while time.monotonic() < deadline:
            text = self.text()
            if text.count(needle) >= count:
                return text
            time.sleep(0.25)
        return text

    def stop(self) -> None:
        test_boot._stop_qemu(self.process)
        if self.monitor is not None:
            try:
                self.monitor.close()
            except OSError:
                pass
        for handle in (self.out, self.err):
            if handle is not None:
                try:
                    handle.close()
                except OSError:
                    pass
        if self.variables.exists():
            self.variables.unlink()

    def diagnostics(self) -> str:
        parts = []
        for label, path in (("stdout", self.stdout_path), ("stderr", self.stderr_path)):
            if path.is_file():
                content = path.read_text(encoding="utf-8", errors="replace").strip()
                if content:
                    parts.append(label + ":\n" + content[-1000:])
        return "\n".join(parts)


def _require(text: str, needles, label: str) -> None:
    missing = [needle for needle in needles if needle not in text]
    if missing:
        tail = "\n".join(text.splitlines()[-25:])
        raise AcceptanceError(
            label + " missing markers: " + repr(missing) + "\n--- serial tail ---\n" + tail
        )


def _parse_jsonl(data: bytes) -> list[dict]:
    records = []
    for line in data.decode("utf-8", errors="replace").splitlines():
        line = line.strip()
        if not line:
            continue
        records.append(json.loads(line))
    return records


def scenario_logging(iso: Path, work: Path, report: Path | None) -> dict:
    """Runtime logging on a writable FAT32 data volume, plus reboot rotation."""
    disk = work / "runtime-log.img"
    files = {
        "/system/setup-complete": b"1\n",
        "/users/notes.txt": b"user data preserved\n",
    }
    build_fat32_disk(disk, 34 * 1024 * 1024, files)
    runs = []
    for run in range(4):
        qemu = QemuRun(iso, disk, work)
        qemu.start()
        try:
            text = qemu.wait(
                ["[RUNTIME-LOG] storage ready; live logs at /system/runtime-logs",
                 "[SESSION] Neutral session ready"],
                timeout=120.0,
            )
            if "[SESSION] Neutral session ready" not in text:
                _require(text, ["[SESSION] Neutral session ready"], "run %d" % run)
            # The supervisor sends the session runtime-log record after the
            # session prints its ready line; let the synchronous IPC and the
            # log append finish before QEMU is stopped.
            time.sleep(3.0 if run == 0 else 1.5)
            text = qemu.text()
        finally:
            qemu.stop()
        _check_runtime_log_failures(text, "runtime-log run %d" % (run + 1))
        if report is not None:
            report.mkdir(parents=True, exist_ok=True)
            (report / ("runtime-log-boot%d.log" % (run + 1))).write_text(
                text, encoding="utf-8", errors="replace"
            )
        runs.append(text)
        if "[SESSION] Neutral session ready" not in text:
            _require(text, ["[SESSION] Neutral session ready"], "run %d" % run)
    mirror = runtime_logs.mirror_runtime_logs(disk, p.ROOT)
    log_dir = p.ROOT / "runtime-logs"
    components = sorted(
        path.name for path in log_dir.iterdir()
        if path.is_dir() and any(path.glob("runtime.log*"))
    )
    extracted = runtime_logs.extract_runtime_logs(disk)
    result = {
        "scenario": "logging",
        "runs": len(runs),
        "mirrored_files": mirror["written"],
        "components_with_logs": components,
        "extracted_keys": sorted(extracted),
    }
    def records(component: str, name: str = "runtime.log") -> list[dict]:
        key = component + "/" + name
        if key not in extracted:
            raise AcceptanceError("missing runtime log " + key)
        return _parse_jsonl(extracted[key])
    startup = records("startup")
    messages = [entry["message"] for entry in startup]
    if "NOVA BOOT OK" not in messages:
        raise AcceptanceError("startup log does not contain NOVA BOOT OK: " + repr(messages))
    system = records("system")
    if not any("logging service ready" in entry["message"] for entry in system):
        raise AcceptanceError("system log does not contain the logging service ready record")
    supervisor = records("supervisor")
    if not any("Supervisor started" in entry["message"] for entry in supervisor):
        raise AcceptanceError("supervisor log does not contain the supervisor ready record")
    session = records("session")
    if not any("Neutral session started" in entry["message"] for entry in session):
        raise AcceptanceError("session log does not contain the neutral session record")
    # Default verbosity: the supervisor debug record must be filtered out.
    if any(entry["level"] == "debug" for entry in supervisor):
        raise AcceptanceError("debug record persisted while the default level is Info")
    # Rotation at startup: four boots retain runtime.log plus .1 .. .3.
    supervisor_files = sorted(
        name for name in extracted
        if name.startswith("supervisor/")
    )
    if "supervisor/runtime.log.1" not in supervisor_files:
        raise AcceptanceError("startup rotation did not create runtime.log.1")
    if "supervisor/runtime.log.2" not in supervisor_files:
        raise AcceptanceError("second reboot did not create runtime.log.2")
    if "supervisor/runtime.log.3" not in supervisor_files:
        raise AcceptanceError("third reboot did not create runtime.log.3")
    if any(name.endswith(".4") for name in supervisor_files):
        raise AcceptanceError("more than three previous runs were retained")
    if len([name for name in extracted if name.startswith("supervisor/runtime.log.")]) > 3:
        raise AcceptanceError("unexpected supervisor rotated log count")
    if not mirror["written"]:
        raise AcceptanceError("runtime-logs mirror is empty")
    disk.unlink(missing_ok=True)
    result["ok"] = True
    return result


USER_DATA = b"user data preserved\n"


def _send(qemu, command: str, pause: float = 0.2) -> None:
    if qemu.monitor is None:
        raise AcceptanceError("QEMU monitor is unavailable")
    test_boot._send_monitor(qemu.monitor, command)
    if pause:
        time.sleep(pause)


def _await_session(qemu, timeout: float = 120.0, label: str = "boot") -> str:
    text = qemu.wait(["[SESSION] Neutral session ready"], timeout)
    if "[SESSION] Neutral session ready" not in text:
        _require(
            text + "\n" + qemu.diagnostics(),
            ["[SESSION] Neutral session ready"],
            label,
        )
    time.sleep(0.8)
    return qemu.text()


def _wait_count(qemu, needle: str, count: int, timeout: float, label: str) -> str:
    text = qemu.wait_count(needle, count, timeout)
    if text.count(needle) < count:
        _require(
            text + "\n" + qemu.diagnostics(),
            ["%s x%d" % (needle, count)],
            label,
        )
    return text


def _check_runtime_log_failures(text: str, label: str, allow_memory_only: bool = False) -> None:
    """Fail when the trusted logging service reports a dropped record.

    A dropped record means a real persistence write failed even when the
    remaining log checks happen to pass. Treat that as a scenario failure.
    Only an installer ISO boot, where no writable system volume exists until
    the installer formats the target, may report the memory-only fallback.
    """
    if allow_memory_only and "[RUNTIME-LOG] storage unavailable; memory-only mode" in text:
        allowed = (
            "[RUNTIME-LOG] self-log persistence failed status 23",
            "[RUNTIME-LOG] persistence failed status 23 (record dropped; service continues)",
        )
        text = "\n".join(
            line for line in text.splitlines()
            if not any(line.strip() == marker for marker in allowed)
        )
    markers = ("[RUNTIME-LOG] persistence failed", "failed component=")
    if any(marker in text for marker in markers):
        lines = [
            line for line in text.splitlines()
            if "[RUNTIME-LOG]" in line and "failed" in line
        ]
        raise AcceptanceError(
            label + ": runtime log persistence failure: " + repr(lines[:5])
        )


def _write_serial(report: Path | None, name: str, text: str,
                  allow_memory_only: bool = False) -> None:
    _check_runtime_log_failures(text, name, allow_memory_only)
    if report is not None:
        report.mkdir(parents=True, exist_ok=True)
        (report / name).write_text(text, encoding="utf-8", errors="replace")


def _disk_volume(disk: Path):
    volumes = runtime_logs.find_volumes(disk)
    if len(volumes) != 1:
        raise AcceptanceError("expected one FAT32 volume, found %d" % len(volumes))
    return volumes[0]


def _disk_read(disk: Path, volume, path: str):
    try:
        return runtime_logs.read_file(disk, volume, path)
    except runtime_logs.FatNotFoundError:
        return None


def _disk_expect(disk: Path, volume, path: str, expected: bytes, label: str) -> None:
    actual = _disk_read(disk, volume, path)
    if actual != expected:
        raise AcceptanceError(
            label + ": disk content mismatch for " + path + ": " + repr(actual)[:200]
        )


def _disk_text(disk: Path, volume, path: str, needles, label: str) -> str:
    content = _disk_read(disk, volume, path)
    if content is None:
        raise AcceptanceError(label + ": missing disk file " + path)
    text = content.decode("utf-8", errors="replace")
    missing = [needle for needle in needles if needle not in text]
    if missing:
        raise AcceptanceError(
            label + ": " + path + " missing " + repr(missing) + ": " + repr(text[:400])
        )
    return text


def _component_messages(extracted: dict, component: str, name: str = "runtime.log"):
    key = component + "/" + name
    if key not in extracted:
        raise AcceptanceError("missing runtime log " + key)
    return [entry["message"] for entry in _parse_jsonl(extracted[key])]


UI_APPS = [
    (
        "ctrl-alt-f",
        "files",
        "[FILES] Window mapped and first frame committed.",
        "[FILES] Closed by Escape.",
        ["Starting NOVA Files application", "Window mapped and first frame committed",
         "Closed by Escape"],
    ),
    (
        "ctrl-alt-h",
        "help",
        "[HELP] Window mapped and first frame committed.",
        "[HELP] Help closed by keyboard.",
        ["Starting NOVA Help application", "Window mapped and first frame committed",
         "Help closed by keyboard"],
    ),
    (
        "ctrl-alt-m",
        "system-monitor",
        "[SYS-MON] Window mapped and first frame committed.",
        "[SYS-MON] Closed by keyboard.",
        ["Starting NOVA System Monitor application", "Window mapped and first frame committed",
         "Closed by keyboard"],
    ),
    (
        "ctrl-alt-p",
        "package-manager",
        "[PKG-MGR] Window mapped and first frame committed.",
        "[PKG-MGR] Closed by Escape.",
        ["Starting NOVA Package Manager application", "Window mapped and first frame committed",
         "Closed by Escape"],
    ),
]


def scenario_ui(iso: Path, work: Path, report: Path | None) -> dict:
    """Built-in Apps, per-component runtime logs, Settings verbosity and reboot."""
    disk = work / "ui.img"
    build_fat32_disk(
        disk,
        34 * 1024 * 1024,
        {"/system/setup-complete": b"1\n", "/users/notes.txt": USER_DATA},
    )
    qemu = QemuRun(iso, disk, work)
    qemu.start()
    try:
        text = _await_session(qemu, 120.0, "ui boot 1")
        # Terminal at default Info: the debug parse record must be suppressed.
        _send(qemu, "sendkey ctrl-alt-t 50")
        text = qemu.wait(["[TERMINAL] Prompt ready."], 40.0)
        _require(text, ["[TERMINAL] Prompt ready."], "terminal prompt")
        _type_text(qemu.monitor, "version")
        _key(qemu.monitor, "ret")
        text = qemu.wait(["[TERMINAL] Version displayed."], 30.0)
        _require(text, ["[TERMINAL] Version displayed."], "terminal version command")
        _send(qemu, "sendkey ctrl-alt-q 50")
        text = qemu.wait(
            ["[TERMINAL] Close shortcut received; exiting cleanly.",
             "[SVC] Terminal closed cleanly; returning to neutral session."],
            30.0,
        )
        _require(
            text,
            ["[TERMINAL] Close shortcut received; exiting cleanly.",
             "[SVC] Terminal closed cleanly; returning to neutral session."],
            "terminal close",
        )
        sessions = 2
        text = _wait_count(
            qemu, "[SESSION] Neutral session ready", sessions, 40.0,
            "terminal return to neutral session",
        )
        for shortcut, component, ready, closed, _messages in UI_APPS:
            _send(qemu, "sendkey %s 50" % shortcut)
            text = qemu.wait([ready], 40.0)
            _require(text, [ready], "%s launch" % component)
            _key(qemu.monitor, "esc")
            text = qemu.wait([closed], 30.0)
            _require(text, [closed], "%s close" % component)
            sessions += 1
            text = _wait_count(
                qemu, "[SESSION] Neutral session ready", sessions, 40.0,
                "%s return to neutral session" % component,
            )
        # Settings: cycle runtime log level Info -> Debug and persist it.
        _send(qemu, "sendkey ctrl-alt-s 50")
        text = qemu.wait(["[SETTINGS-APP] Window mapped and first frame committed."], 40.0)
        _require(text, ["[SETTINGS-APP] Window mapped and first frame committed."],
                 "settings app launch")
        _key(qemu.monitor, "l")
        text = qemu.wait(
            ["[SETTINGS-APP] persisted runtime_log_level",
             "[SETTINGS] runtime log level file updated: Debug"],
            30.0,
        )
        _require(
            text,
            ["[SETTINGS-APP] persisted runtime_log_level",
             "[SETTINGS] runtime log level file updated: Debug"],
            "settings runtime log level change",
        )
        _key(qemu.monitor, "esc")
        text = qemu.wait(["[SETTINGS-APP] Closed by Escape."], 30.0)
        _require(text, ["[SETTINGS-APP] Closed by Escape."], "settings app close")
        sessions += 1
        text = _wait_count(
            qemu, "[SESSION] Neutral session ready", sessions, 40.0,
            "settings app return to neutral session",
        )
        time.sleep(1.0)
        text = qemu.text()
    finally:
        qemu.stop()
    _write_serial(report, "ui-boot1.log", text)
    volume = _disk_volume(disk)
    _disk_expect(disk, volume, "/system/runtime-log-level", b"Debug\n", "ui boot 1")
    _disk_expect(disk, volume, "/users/notes.txt", USER_DATA, "ui boot 1")
    extracted = runtime_logs.extract_runtime_logs(disk)
    expected = {
        "startup", "system", "supervisor", "session", "terminal",
        "files", "help", "system-monitor", "package-manager", "settings-app",
    }
    found = {key.split("/")[0] for key in extracted}
    missing = sorted(expected - found)
    if missing:
        raise AcceptanceError("ui boot 1 missing runtime log components: " + repr(missing))
    for key, data in extracted.items():
        component = key.split("/")[0]
        for entry in _parse_jsonl(data):
            if entry.get("component") != component:
                raise AcceptanceError("runtime log component mismatch in " + key)
            if entry.get("level") == "debug":
                raise AcceptanceError(
                    "debug record persisted at default Info in " + key + ": " + repr(entry)
                )
    terminal_messages = _component_messages(extracted, "terminal")
    for needle in ("Starting NOVA Terminal", "Terminal ready; prompt displayed",
                   "Close shortcut received; exiting cleanly"):
        if needle not in terminal_messages:
            raise AcceptanceError("terminal log missing " + repr(needle))
    if "Submitted command parsed" in terminal_messages:
        raise AcceptanceError("terminal debug record persisted at default Info")
    for _shortcut, component, _ready, _closed, messages in UI_APPS:
        actual = _component_messages(extracted, component)
        for needle in messages:
            if needle not in actual:
                raise AcceptanceError(component + " log missing " + repr(needle) + ": " + repr(actual))
    settings_actual = _component_messages(extracted, "settings-app")
    for needle in ("Starting NOVA Settings application", "Requesting runtime log level change",
                   "Closed by Escape"):
        if needle not in settings_actual:
            raise AcceptanceError("settings-app log missing " + repr(needle) + ": " + repr(settings_actual))
    startup_actual = _component_messages(extracted, "startup")
    if "NOVA BOOT OK" not in startup_actual:
        raise AcceptanceError("startup log missing NOVA BOOT OK")

    # Second boot on the same disk: verbosity and snapshot must persist.
    qemu = QemuRun(iso, disk, work)
    qemu.start()
    try:
        text = _await_session(qemu, 120.0, "ui boot 2")
        _require(
            text,
            ["[SETTINGS] loaded snapshot revision",
             "[SETTINGS] runtime log level file updated: Debug"],
            "ui boot 2 settings restore",
        )
        time.sleep(2.0)
        _send(qemu, "sendkey ctrl-alt-t 50")
        text = qemu.wait(["[TERMINAL] Prompt ready."], 40.0)
        _require(text, ["[TERMINAL] Prompt ready."], "terminal prompt boot 2")
        _type_text(qemu.monitor, "version")
        _key(qemu.monitor, "ret")
        text = qemu.wait(["[TERMINAL] Version displayed."], 30.0)
        _require(text, ["[TERMINAL] Version displayed."], "terminal version boot 2")
        _send(qemu, "sendkey ctrl-alt-q 50")
        text = qemu.wait(["[TERMINAL] Close shortcut received; exiting cleanly."], 30.0)
        _require(text, ["[TERMINAL] Close shortcut received; exiting cleanly."],
                 "terminal close boot 2")
        text = _wait_count(
            qemu, "[SESSION] Neutral session ready", 2, 40.0,
            "terminal return to session boot 2",
        )
        time.sleep(1.5)
        text = qemu.text()
    finally:
        qemu.stop()
    _write_serial(report, "ui-boot2.log", text)
    extracted = runtime_logs.extract_runtime_logs(disk)
    supervisor = _parse_jsonl(extracted["supervisor/runtime.log"])
    supervisor_debug = [entry for entry in supervisor if entry.get("level") == "debug"]
    if not any("Runtime logging endpoint resolved from the service registry" in entry["message"]
               for entry in supervisor_debug):
        raise AcceptanceError("supervisor debug record missing after verbosity persisted: "
                              + repr(supervisor))
    terminal = _parse_jsonl(extracted["terminal/runtime.log"])
    if not any(entry.get("level") == "debug" and entry["message"] == "Submitted command parsed"
               for entry in terminal):
        raise AcceptanceError("terminal debug record missing after verbosity persisted: "
                              + repr(terminal))
    terminal_previous = _parse_jsonl(extracted["terminal/runtime.log.1"])
    if not any(entry["message"] == "Starting NOVA Terminal" for entry in terminal_previous):
        raise AcceptanceError("terminal runtime.log.1 does not hold the previous boot")
    supervisor_previous = _parse_jsonl(extracted["supervisor/runtime.log.1"])
    if any(entry.get("level") == "debug" for entry in supervisor_previous):
        raise AcceptanceError("previous boot supervisor debug record should stay suppressed")
    mirror = runtime_logs.mirror_runtime_logs(disk, p.ROOT)
    if not mirror["written"]:
        raise AcceptanceError("runtime-logs mirror is empty after ui scenario")
    disk.unlink(missing_ok=True)
    return {
        "scenario": "ui",
        "boot1_components": sorted(found),
        "boot1_all_info_or_higher": True,
        "boot2_supervisor_debug": [entry["message"] for entry in supervisor_debug],
        "boot2_terminal_debug": [entry["message"] for entry in terminal
                                 if entry.get("level") == "debug"],
        "rotation_previous_boot": "terminal/runtime.log.1",
        "mirrored_files": mirror["written"],
        "ok": True,
    }


def _bundle_digest(entries) -> str:
    summary = bytearray(b"NOVIDUP1")
    for dest, data in entries:
        path_bytes = dest.encode("ascii")
        summary += struct.pack("<H", len(path_bytes))
        summary += path_bytes
        summary += struct.pack("<I", len(data))
        summary += hashlib.sha256(data).digest()
    return hashlib.sha256(bytes(summary)).hexdigest()


UPDATE_PAYLOAD = b"NOVA update payload version 2\n"
UPDATE_DEST = "/system/app.bin"
UPDATE_SOURCE = "/system/update/bundle/app.bin"


def _update_disk(disk: Path, extra_lines=None, entries=None) -> str:
    if entries is None:
        entries = [(UPDATE_DEST, UPDATE_SOURCE, UPDATE_PAYLOAD)]
    digest = _bundle_digest([(dest, data) for dest, _source, data in entries])
    files = {
        "/system/setup-complete": b"1\n",
        "/users/notes.txt": USER_DATA,
    }
    lines = ["version=2.0.0", "slot=B", "sha256=" + digest]
    for dest, source, data in entries:
        files[source] = data
        lines.append("file=" + dest + "|" + source)
    if extra_lines:
        lines.extend(extra_lines)
    files["/system/update/request"] = ("\n".join(lines) + "\n").encode("ascii")
    build_fat32_disk(disk, 34 * 1024 * 1024, files)
    return digest


def _update_boot(iso: Path, disk: Path, work: Path, report: Path | None, label: str,
                 needles, timeout: float = 150.0) -> str:
    qemu = QemuRun(iso, disk, work)
    qemu.start()
    try:
        wanted = list(needles) + ["[SESSION] Neutral session ready"]
        text = qemu.wait(wanted, timeout)
        if any(needle not in text for needle in wanted):
            _require(text + "\n" + qemu.diagnostics(), wanted, label)
        time.sleep(1.5)
        text = qemu.text()
    finally:
        qemu.stop()
    _write_serial(report, label + ".log", text)
    return text


def scenario_update(iso: Path, work: Path, report: Path | None) -> dict:
    """A/B update: stage/activate, healthy boot, rollback, interrupted staging."""
    digest = None
    # 1. Successful update across two boots.
    disk = work / "update-healthy.img"
    digest = _update_disk(disk)
    text = _update_boot(
        iso, disk, work, report, "update-stage",
        ["[UPDATE] initialized active=A", "[UPDATE] request-detected",
         "[UPDATE] staged slot=B files=1 bytes=%d" % len(UPDATE_PAYLOAD),
         "[UPDATE] activated pending=B rollback=A", "[UPDATE] result-written"],
    )
    for forbidden in ("[UPDATE] error:", "[UPDATE] rolled-back"):
        if forbidden in text:
            raise AcceptanceError("update stage emitted " + forbidden)
    volume = _disk_volume(disk)
    _disk_expect(disk, volume, "/slots/b/system/app.bin", UPDATE_PAYLOAD, "update stage")
    _disk_expect(disk, volume, "/users/notes.txt", USER_DATA, "update stage")
    _disk_expect(disk, volume, "/system/update/boot-slot", b"B\n", "update stage")
    _disk_expect(disk, volume, "/system/update/known-good", b"A\n", "update stage")
    if _disk_read(disk, volume, "/system/update/request") is not None:
        raise AcceptanceError("update request was not removed after staging")
    metadata = _disk_read(disk, volume, "/system/update/boot-metadata.bin")
    if metadata is None or len(metadata) != 128:
        raise AcceptanceError("update boot metadata missing or wrong size")
    _disk_text(
        disk, volume, "/system/update/result",
        ["status=staged", "op=update", "phase=staged", "active=A", "pending=B",
         "version=2.0.0", "files=1", "bytes=%d" % len(UPDATE_PAYLOAD),
         "sha256=" + digest, "user_data=preserved"],
        "update stage",
    )
    _update_boot(
        iso, disk, work, report, "update-healthy",
        ["[UPDATE] boot-attempt slot=B attempt=1",
         "[UPDATE] healthy active=B previous=A", "[UPDATE] result-written"],
    )
    _disk_expect(disk, volume, "/system/update/boot-slot", b"B\n", "update healthy")
    _disk_expect(disk, volume, "/system/update/known-good", b"B\n", "update healthy")
    _disk_expect(disk, volume, "/users/notes.txt", USER_DATA, "update healthy")
    _disk_text(
        disk, volume, "/system/update/result",
        ["status=healthy", "op=boot", "active=B", "previous=A",
         "version=2.0.0", "user_data=preserved"],
        "update healthy",
    )
    disk.unlink(missing_ok=True)

    # 2. Candidate failure and automatic rollback.
    disk = work / "update-rollback.img"
    _update_disk(disk, ["candidate_fail=1"])
    _update_boot(
        iso, disk, work, report, "update-fail-stage",
        ["[UPDATE] staged slot=B", "[UPDATE] activated pending=B rollback=A",
         "[UPDATE] result-written"],
    )
    volume = _disk_volume(disk)
    _disk_expect(disk, volume, "/system/update/fail-candidate", b"1\n", "update fail stage")
    _update_boot(
        iso, disk, work, report, "update-candidate-failed",
        ["[UPDATE] boot-attempt slot=B attempt=1",
         "[UPDATE] candidate-failed slot=B", "[UPDATE] result-written"],
    )
    _disk_text(
        disk, volume, "/system/update/result",
        ["status=candidate-failed", "op=boot", "slot=B", "rollback=A",
         "attempt=1", "user_data=preserved"],
        "update candidate failed",
    )
    _disk_expect(disk, volume, "/users/notes.txt", USER_DATA, "update candidate failed")
    _update_boot(
        iso, disk, work, report, "update-rollback",
        ["[UPDATE] rolled-back active=A failed=B", "[UPDATE] result-written"],
    )
    _disk_expect(disk, volume, "/system/update/boot-slot", b"A\n", "update rollback")
    _disk_expect(disk, volume, "/system/update/known-good", b"A\n", "update rollback")
    _disk_expect(disk, volume, "/users/notes.txt", USER_DATA, "update rollback")
    _disk_text(
        disk, volume, "/system/update/result",
        ["status=rolled_back", "op=boot", "active=A", "failed=B",
         "user_data=preserved"],
        "update rollback",
    )
    _update_boot(
        iso, disk, work, report, "update-rollback-idle",
        ["[UPDATE] idle active=A"],
    )
    _disk_expect(disk, volume, "/users/notes.txt", USER_DATA, "update rollback idle")
    disk.unlink(missing_ok=True)

    # 3. Interrupted staging must not alter boot metadata.
    disk = work / "update-stage-fault.img"
    # The write fault fails the second staged file; the first staged file must
    # be cleaned up so the slot never keeps a partial bundle.
    _update_disk(
        disk,
        ["fault=stage-write"],
        entries=[
            ("/system/first.bin", "/system/update/bundle/first.bin", b"first staged file\n"),
            ("/system/second.bin", "/system/update/bundle/second.bin", b"second staged file\n"),
        ],
    )
    text = _update_boot(
        iso, disk, work, report, "update-stage-fault",
        ["[UPDATE] initialized active=A", "[UPDATE] request-detected",
         "[UPDATE] error: stage ", "[UPDATE] result-written"],
    )
    for forbidden in ("[UPDATE] activated", "[UPDATE] rolled-back", "[UPDATE] boot-attempt"):
        if forbidden in text:
            raise AcceptanceError("interrupted staging emitted " + forbidden)
    volume = _disk_volume(disk)
    if _disk_read(disk, volume, "/slots/b/system/first.bin") is not None:
        raise AcceptanceError("interrupted staging left the first staged file behind")
    if _disk_read(disk, volume, "/slots/b/system/second.bin") is not None:
        raise AcceptanceError("interrupted staging left the second staged file behind")
    _disk_expect(disk, volume, "/system/update/boot-slot", b"A\n", "update stage fault")
    _disk_expect(disk, volume, "/system/update/known-good", b"A\n", "update stage fault")
    _disk_expect(disk, volume, "/users/notes.txt", USER_DATA, "update stage fault")
    _disk_text(
        disk, volume, "/system/update/result",
        ["status=error", "op=update", "phase=staging", "user_data=preserved"],
        "update stage fault",
    )
    text = _update_boot(
        iso, disk, work, report, "update-stage-fault-reboot",
        ["[UPDATE] request-detected", "[UPDATE] error: stage ",
         "[UPDATE] result-written"],
    )
    # On the second boot metadata must still decode with no pending update:
    # the interrupted request is retried and fails at staging again, and no
    # boot-attempt/rollback decision is made.
    if "[UPDATE] initialized active=A" in text:
        raise AcceptanceError("stage-fault reboot unexpectedly re-initialized metadata")
    if "[UPDATE] boot-attempt" in text or "[UPDATE] rolled-back" in text:
        raise AcceptanceError("interrupted staging changed boot metadata on reboot")
    _disk_expect(disk, volume, "/users/notes.txt", USER_DATA, "update stage fault reboot")
    disk.unlink(missing_ok=True)
    return {
        "scenario": "update",
        "healthy_update": "PASS",
        "candidate_failure_rollback": "PASS",
        "interrupted_staging": "PASS",
        "bundle_sha256": digest,
        "ok": True,
    }


def scenario_recovery(iso: Path, work: Path, report: Path | None) -> dict:
    """Recovery boot repairs corrupt boot metadata and preserves user data."""
    disk = work / "recovery.img"
    build_fat32_disk(
        disk,
        34 * 1024 * 1024,
        {
            "/system/setup-complete": b"1\n",
            "/users/notes.txt": USER_DATA,
            "/system/update/boot-metadata.bin": b"\xff" * 128,
            "/system/recovery/request": b"op=recover\n",
        },
    )
    qemu = QemuRun(iso, disk, work)
    qemu.start()
    try:
        needles = [
            "[RECOVERY] metadata-repaired active=A",
            "[RECOVERY] user-data-preserved",
            "[RECOVERY] result-written",
            "[SESSION] Neutral session ready",
        ]
        text = qemu.wait(needles, 150.0)
        if any(needle not in text for needle in needles):
            _require(text + "\n" + qemu.diagnostics(), needles, "recovery boot")
        time.sleep(1.0)
        text = qemu.text()
    finally:
        qemu.stop()
    _write_serial(report, "recovery-boot1.log", text)
    volume = _disk_volume(disk)
    _disk_expect(disk, volume, "/users/notes.txt", USER_DATA, "recovery boot")
    if _disk_read(disk, volume, "/system/recovery/request") is not None:
        raise AcceptanceError("recovery request was not removed")
    _disk_text(
        disk, volume, "/system/recovery/result",
        ["status=ok", "op=recover", "result=metadata-repaired", "active=A",
         "user_data=preserved"],
        "recovery boot",
    )
    metadata = _disk_read(disk, volume, "/system/update/boot-metadata.bin")
    if metadata is None or len(metadata) != 128 or metadata == b"\xff" * 128:
        raise AcceptanceError("recovery did not rewrite boot metadata")
    _disk_expect(disk, volume, "/system/update/boot-slot", b"A\n", "recovery boot")
    _disk_expect(disk, volume, "/system/update/known-good", b"A\n", "recovery boot")
    # Next boot: both services see a healthy recovered state.
    qemu = QemuRun(iso, disk, work)
    qemu.start()
    try:
        needles = ["[UPDATE] idle active=A", "[RECOVERY] idle",
                   "[SESSION] Neutral session ready"]
        text = qemu.wait(needles, 150.0)
        if any(needle not in text for needle in needles):
            _require(text + "\n" + qemu.diagnostics(), needles, "recovery boot 2")
        time.sleep(0.5)
        text = qemu.text()
    finally:
        qemu.stop()
    _write_serial(report, "recovery-boot2.log", text)
    _disk_expect(disk, volume, "/users/notes.txt", USER_DATA, "recovery boot 2")
    disk.unlink(missing_ok=True)
    return {
        "scenario": "recovery",
        "corrupt_metadata_repaired": "PASS",
        "user_data_preserved": "PASS",
        "next_boot_healthy": "PASS",
        "ok": True,
    }


def _extract_install_payload(iso: Path, work: Path) -> dict[str, bytes]:
    """Extract the boot files and signed /system payloads from the ISO."""
    payload_dir = work / "install-payload"
    if payload_dir.exists():
        shutil.rmtree(payload_dir)
    payload_dir.mkdir(parents=True)
    xorriso = p.find_xorriso()
    if not xorriso:
        raise AcceptanceError("xorriso was not found")
    command = [str(xorriso), "-osirrox", "on", "-indev", iso.as_posix()]
    for path in ("/EFI", "/boot", "/system"):
        command.extend(["-extract", path,
                        "install-payload/" + path.lstrip("/")])
    result = subprocess.run(command, capture_output=True, text=True, cwd=str(work))
    if result.returncode != 0:
        raise AcceptanceError("ISO payload extraction failed: " + result.stderr[-400:])
    files: dict[str, bytes] = {}
    for rel in ("EFI/BOOT/BOOTX64.EFI", "boot/limine/limine.conf",
                "boot/limine/nova-kernel"):
        source = payload_dir / rel
        if not source.is_file():
            raise AcceptanceError("ISO payload is missing " + rel)
        files["/" + rel] = source.read_bytes()
    system_root = payload_dir / "system"
    for path in sorted(system_root.rglob("*")):
        if path.is_file():
            rel = path.relative_to(payload_dir).as_posix()
            files["/" + rel] = path.read_bytes()
    if len(files) < 4 or not any(name.startswith("/system/") for name in files):
        raise AcceptanceError("ISO payload contains no /system files")
    return files


def _sparse_raw_disk(path: Path, size_bytes: int) -> None:
    with open(path, "wb") as handle:
        handle.truncate(size_bytes)


def scenario_install(iso: Path, work: Path, report: Path | None) -> dict:
    """Install to a disposable disk, boot the installed disk, run setup.

    1. Build a source payload disk from the ISO's boot files and /system
       payloads, plus a blank 1,220 MiB target disk.
    2. Boot the ISO with both disks on the legacy ATA channel, complete the
       installer with keyboard input, and stop after it reports completion.
    3. Verify the installed GPT/ESP files from the host.
    4. Boot the target disk alone under OVMF, confirm the signed setup spawn,
       complete first-run setup with keyboard input, and verify the neutral
       session plus persisted account and settings files.
    5. Boot the installed disk again and confirm setup is skipped.
    """
    payload = _extract_install_payload(iso, work)
    payload_bytes = sum(len(data) for data in payload.values())
    if payload_bytes > 48 * 1024 * 1024:
        raise AcceptanceError("ISO install payload exceeds the 64 MiB source fixture")
    source_disk = work / "install-source.img"
    build_fat32_disk(source_disk, 64 * 1024 * 1024, payload, label="NOVA SRC")
    target_disk = work / "install-target.img"
    target_size = 1220 * 1024 * 1024
    _sparse_raw_disk(target_disk, target_size)
    try:
        # Phase 1: boot the ISO and drive the native installer.
        qemu = QemuRun(
            iso, None, work, machine="pc",
            extra_args=[
                "-drive", "file=" + target_disk.as_posix()
                + ",format=raw,if=ide,index=0,media=disk",
                "-drive", "file=" + source_disk.as_posix()
                + ",format=raw,if=ide,index=1,media=disk",
            ],
        )
        qemu.start()
        try:
            text = qemu.wait(["[INSTALLER] layout validated"], 180.0)
            _require(text, ["[INSTALLER] layout validated",
                            "[INSTALLER] catalog target count=1 index=1 bus=ATA role=primary-master",
                            "[INSTALLER] catalog source count=1 index=1 bus=ATA role=primary-slave"],
                     "installer launch")
            if "[INSTALLER] REFUSED" in text:
                raise AcceptanceError("installer refused the disk pair: " + text[-600:])
            _key(qemu.monitor, "1")
            text = qemu.wait(["[INSTALLER] target selected"], 30.0)
            _require(text, ["[INSTALLER] target selected"], "installer target selection")
            _type_text(qemu.monitor, "install")
            _key(qemu.monitor, "ret")
            text = qemu.wait(["[INSTALLER] confirmed: typed INSTALL"], 30.0)
            _require(text, ["[INSTALLER] confirmed: typed INSTALL"], "installer confirmation")
            # Full five-partition install plus read-back verification performs
            # roughly 200,000 sector operations through emulated ATA PIO.
            text = qemu.wait(["[INSTALLER] write completed", "[INSTALLER] verified"], 1800.0)
            _require(text, ["[INSTALLER] write completed", "[INSTALLER] verified",
                            "[INSTALLER] boot files installed"], "installer write")
            if "[INSTALLER] FAILED" in text:
                raise AcceptanceError("installer failed: " + text[-800:])
            _key(qemu.monitor, "ret")
            text = qemu.wait(["[INSTALLER] complete; reboot required",
                              "[SVC] Installer completed successfully"], 30.0)
            _require(text, ["[INSTALLER] complete; reboot required",
                            "[SVC] Installer completed successfully"], "installer completion")
            time.sleep(0.5)
            text = qemu.text()
        finally:
            qemu.stop()
        _write_serial(report, "install-installer.log", text, allow_memory_only=True)

        # Phase 2: verify the installed disk image from the host.
        volumes = runtime_logs.find_volumes(target_disk)
        if len(volumes) != 1:
            raise AcceptanceError(
                "installed target should expose one FAT32 ESP, found %d" % len(volumes)
            )
        esp = volumes[0]
        _disk_expect(target_disk, esp, "/system/install-state", b"complete\n",
                     "installed disk")
        for rel in ("/EFI/BOOT/BOOTX64.EFI", "/boot/limine/limine.conf",
                    "/boot/limine/nova-kernel", "/system/setup.nexe",
                    "/system/apps/org.nova.terminal.nexe"):
            actual = _disk_read(target_disk, esp, rel)
            if actual != payload[rel]:
                raise AcceptanceError(
                    "installed disk content mismatch for " + rel
                    + ": got %s bytes, expected %d"
                    % (None if actual is None else len(actual), len(payload[rel]))
                )
        # Phase 3: boot the installed disk only and complete first-run setup.
        disk_args = [
            "-drive", "file=" + target_disk.as_posix()
            + ",format=raw,if=ide,index=0,media=disk",
        ]
        qemu = QemuRun(None, None, work, machine="pc", extra_args=disk_args)
        qemu.start()
        try:
            text = qemu.wait(["[SETUP] started"], 180.0)
            _require(text, ["[NEXE] Verified disk-backed signed setup.nexe from /system/setup.nexe.",
                            "[NEXE] Spawned PID", "[SETUP] started"],
                     "installed-disk setup launch")
            _key(qemu.monitor, "ret")
            text = qemu.wait(["[SETUP] step account"], 30.0)
            _require(text, ["[SETUP] step account"], "setup welcome")
            _type_text(qemu.monitor, "owner")
            _key(qemu.monitor, "tab")
            _type_text(qemu.monitor, "owner")
            _key(qemu.monitor, "tab")
            _type_text(qemu.monitor, "novapass1")
            _key(qemu.monitor, "ret")
            text = qemu.wait(["[SETUP] step region"], 30.0)
            _require(text, ["[SETUP] step region"], "setup account step")
            for marker in ("[SETUP] step display", "[SETUP] step privacy",
                           "[SETUP] step audio", "[SETUP] step review"):
                _key(qemu.monitor, "ret")
                text = qemu.wait([marker], 30.0)
                _require(text, [marker], "setup " + marker)
            _key(qemu.monitor, "ret")
            text = qemu.wait(["[SETUP] complete"], 240.0)
            _require(text, ["[SETUP] applying configuration", "[SETUP] complete",
                            "[SETUP] creating owner account", "[SETUP] persisting settings",
                            "[SETUP] writing completion marker"], "setup apply")
            if "[SETUP] FAILED" in text:
                raise AcceptanceError("setup failed: " + text[-800:])
            text = qemu.wait(["[SESSION] Neutral session ready"], 180.0)
            _require(text, ["[SESSION] Neutral session ready"], "setup to session")
            time.sleep(0.8)
            text = qemu.text()
        finally:
            qemu.stop()
        _write_serial(report, "install-first-run.log", text)
        _disk_expect(target_disk, esp, "/system/setup-complete", b"complete\n",
                     "first-run setup")
        settings = _disk_read(target_disk, esp, "/system/settings.bin")
        if not settings:
            raise AcceptanceError("first-run setup did not persist /system/settings.bin")
        accounts = _disk_read(target_disk, esp, "/system/accounts.bin")
        if not accounts:
            raise AcceptanceError("first-run setup did not persist /system/accounts.bin")

        # Phase 4: boot the installed disk again; setup must be skipped.
        qemu = QemuRun(None, None, work, machine="pc", extra_args=disk_args)
        qemu.start()
        try:
            text = qemu.wait(["[SVC] First-run setup marker present; normal boot.",
                              "[SESSION] Neutral session ready"], 180.0)
            _require(text, ["[SVC] First-run setup marker present; normal boot.",
                            "[SESSION] Neutral session ready"], "installed second boot")
            if "[SETUP] started" in text:
                raise AcceptanceError("setup ran again after setup-complete marker")
            # Launch one application from the installed disk and confirm the
            # kernel verified the disk-backed signed .nexe, not the embedded copy.
            _send(qemu, "sendkey ctrl-alt-h 50")
            text = qemu.wait(["[HELP] Window mapped and first frame committed."], 60.0)
            _require(text, ["[NEXE] Verified disk-backed signed help.nexe from /system/apps/org.nova.help.nexe.",
                            "[HELP] Window mapped and first frame committed."],
                     "installed-disk application launch")
            _key(qemu.monitor, "esc")
            text = qemu.wait(["[HELP] Help closed by keyboard."], 30.0)
            _require(text, ["[HELP] Help closed by keyboard."], "installed-disk application close")
            text = _wait_count(
                qemu, "[SESSION] Neutral session ready", 2, 40.0,
                "installed-disk return to neutral session",
            )
            time.sleep(0.5)
            text = qemu.text()
        finally:
            qemu.stop()
        _write_serial(report, "install-second-boot.log", text)
        _disk_expect(target_disk, esp, "/system/setup-complete", b"complete\n",
                     "installed second boot")
    finally:
        source_disk.unlink(missing_ok=True)
        target_disk.unlink(missing_ok=True)
    return {
        "scenario": "install",
        "installer_completed": "PASS",
        "installed_disk_verified": "PASS",
        "installed_disk_boot": "PASS",
        "signed_setup_spawn": "PASS",
        "disk_backed_setup": "PASS",
        "disk_backed_application": "PASS",
        "first_run_setup_complete": "PASS",
        "account_persisted": "PASS",
        "settings_persisted": "PASS",
        "second_boot_skips_setup": "PASS",
        "ok": True,
    }


def scenario_disk_nexe(iso: Path, work: Path, report: Path | None) -> dict:
    """Signed disk-backed .nexe: real launch and tampered-file rejection.

    1. Put the signed Help container on a disposable FAT32 disk and confirm
       the kernel verifies and launches it from the disk path.
    2. Put a tampered copy at the same path and confirm the kernel rejects it,
       the application does not start and the embedded copy is not used.
    """
    payload = _extract_install_payload(iso, work)
    help_bytes = payload.get("/system/apps/org.nova.help.nexe")
    if not help_bytes:
        raise AcceptanceError("ISO does not contain /system/apps/org.nova.help.nexe")
    marker = "[NEXE] Verified disk-backed signed help.nexe from /system/apps/org.nova.help.nexe."
    good = work / "disk-nexe-good.img"
    build_fat32_disk(good, 34 * 1024 * 1024, {
        "/system/setup-complete": b"1\n",
        "/system/apps/org.nova.help.nexe": help_bytes,
        "/users/notes.txt": USER_DATA,
    })
    qemu = QemuRun(iso, good, work)
    qemu.start()
    try:
        _await_session(qemu, 120.0, "disk-nexe valid boot")
        _send(qemu, "sendkey ctrl-alt-h 50")
        text = qemu.wait(["[HELP] Window mapped and first frame committed."], 60.0)
        _require(text, [marker, "[HELP] Window mapped and first frame committed."],
                 "disk-backed valid launch")
        _key(qemu.monitor, "esc")
        text = qemu.wait(["[HELP] Help closed by keyboard."], 30.0)
        _require(text, ["[HELP] Help closed by keyboard."], "disk-backed valid close")
        _wait_count(qemu, "[SESSION] Neutral session ready", 2, 40.0,
                    "disk-backed return to neutral session")
        time.sleep(0.5)
        text = qemu.text()
    finally:
        qemu.stop()
    _write_serial(report, "disk-nexe-valid.log", text)

    corrupt = bytearray(help_bytes)
    corrupt[len(corrupt) // 2] ^= 0x5A
    bad = work / "disk-nexe-tampered.img"
    build_fat32_disk(bad, 34 * 1024 * 1024, {
        "/system/setup-complete": b"1\n",
        "/system/apps/org.nova.help.nexe": bytes(corrupt),
        "/users/notes.txt": USER_DATA,
    })
    qemu = QemuRun(iso, bad, work)
    qemu.start()
    try:
        _await_session(qemu, 120.0, "disk-nexe tampered boot")
        _send(qemu, "sendkey ctrl-alt-h 50")
        text = qemu.wait(["[SVC] Application launch failed; returning to neutral session."], 60.0)
        _require(text, ["[NEXE] Rejected disk-backed signed help.nexe from /system/apps/org.nova.help.nexe",
                        "[SVC] Application launch failed; returning to neutral session."],
                 "disk-backed tampered rejection")
        if "[HELP] Window mapped" in text:
            raise AcceptanceError("tampered disk-backed executable was launched")
        if "[NEXE] Verified signed help.nexe container." in text:
            raise AcceptanceError("tampered disk-backed executable fell back to the embedded copy")
        _wait_count(qemu, "[SESSION] Neutral session ready", 2, 40.0,
                    "disk-backed tampered return to neutral session")
        time.sleep(0.5)
        text = qemu.text()
    finally:
        qemu.stop()
    _write_serial(report, "disk-nexe-tampered.log", text)
    return {
        "scenario": "disk-nexe",
        "disk_backed_launch": "PASS",
        "disk_backed_close": "PASS",
        "tampered_rejected": "PASS",
        "tampered_no_fallback": "PASS",
        "ok": True,
    }


def scenario_usb(iso: Path, work: Path, report: Path | None) -> dict:
    """xHCI USB keyboard/mouse bind, input, disconnect and re-attach."""
    disk = work / "usb.img"
    build_fat32_disk(
        disk,
        34 * 1024 * 1024,
        {"/system/setup-complete": b"1\n", "/users/notes.txt": USER_DATA},
    )
    args = [
        "-device", "qemu-xhci,id=novaxhci",
        "-device", "usb-kbd,id=novakbd",
        "-device", "usb-mouse,id=novamouse",
    ]
    qemu = QemuRun(iso, disk, work, extra_args=args)
    qemu.start()
    try:
        text = qemu.wait(
            ["[HW] USB xHCI bound: keyboard=yes", "[HW] USB xHCI mouse=yes",
             "[INPUT] USB HID attached port=", "[SESSION] Neutral session ready"],
            150.0,
        )
        _require(
            text + "\n" + qemu.diagnostics(),
            ["[HW] USB xHCI bound: keyboard=yes", "[HW] USB xHCI mouse=yes",
             "[INPUT] USB HID attached port=", "[SESSION] Neutral session ready"],
            "usb boot",
        )
        attached = text.count("[INPUT] USB HID attached port=")
        if attached < 2:
            raise AcceptanceError("expected keyboard and mouse attach markers: %d" % attached)
        time.sleep(0.5)
        text = qemu.text()
        key_lines_before = [line for line in text.splitlines()
                            if "[INPUT] USB key event code=" in line]
        _send(qemu, "sendkey a 50")
        text = _wait_count(
            qemu, "[INPUT] USB key event code=", len(key_lines_before) + 1, 15.0,
            "usb key event",
        )
        time.sleep(0.7)
        text = qemu.text()
        key_lines = [line for line in text.splitlines() if "[INPUT] USB key event code=" in line]
        key_presses = [line for line in key_lines[len(key_lines_before):] if " pressed=1 " in line]
        if len(key_presses) != 1:
            raise AcceptanceError(
                "expected one USB key press for sendkey a, got " + repr(key_lines[len(key_lines_before):])
            )
        ptr_before = len([line for line in text.splitlines()
                          if "[INPUT] USB pointer event dx=" in line])
        _send(qemu, "mouse_move 40 -25")
        _send(qemu, "mouse_button 1")
        _send(qemu, "mouse_button 0")
        text = _wait_count(
            qemu, "[INPUT] USB pointer event dx=", ptr_before + 1, 15.0,
            "usb pointer event",
        )
        time.sleep(0.5)
        text = qemu.text()
        ptr_lines = [line for line in text.splitlines() if "[INPUT] USB pointer event dx=" in line]
        if len(ptr_lines) <= ptr_before:
            raise AcceptanceError("mouse injection produced no USB pointer events")
        initial_pointer_events = len(ptr_lines) - ptr_before

        # Keyboard disconnect and re-attach.
        kbd_attach_before = text.count("kind=keyboard")
        _send(qemu, "device_del novakbd", 0.5)
        text = qemu.wait(["[INPUT] USB keyboard disconnected port="], 20.0)
        _require(text, ["[INPUT] USB keyboard disconnected port="], "usb keyboard disconnect")
        time.sleep(0.8)
        _send(qemu, "device_add usb-kbd,id=novakbd", 0.5)
        text = _wait_count(qemu, "kind=keyboard", kbd_attach_before + 1, 25.0,
                           "usb keyboard re-attach")
        time.sleep(1.0)
        text = qemu.text()
        key_lines_before = [line for line in text.splitlines()
                            if "[INPUT] USB key event code=" in line]
        _send(qemu, "sendkey a 50")
        text = _wait_count(
            qemu, "[INPUT] USB key event code=", len(key_lines_before) + 1, 15.0,
            "usb key event after re-attach",
        )
        time.sleep(0.7)
        text = qemu.text()
        key_lines = [line for line in text.splitlines() if "[INPUT] USB key event code=" in line]
        key_presses = [line for line in key_lines[len(key_lines_before):] if " pressed=1 " in line]
        if len(key_presses) != 1:
            raise AcceptanceError(
                "expected one USB key press after re-attach, got "
                + repr(key_lines[len(key_lines_before):])
            )

        # Mouse disconnect and re-attach.
        mouse_attach_before = text.count("kind=mouse")
        _send(qemu, "device_del novamouse", 0.5)
        text = qemu.wait(["[INPUT] USB mouse disconnected port="], 20.0)
        _require(text, ["[INPUT] USB mouse disconnected port="], "usb mouse disconnect")
        time.sleep(0.8)
        _send(qemu, "device_add usb-mouse,id=novamouse", 0.5)
        text = _wait_count(qemu, "kind=mouse", mouse_attach_before + 1, 25.0,
                           "usb mouse re-attach")
        time.sleep(1.0)
        text = qemu.text()
        ptr_before = len([line for line in text.splitlines()
                          if "[INPUT] USB pointer event dx=" in line])
        _send(qemu, "mouse_move 30 20")
        _send(qemu, "mouse_button 1")
        _send(qemu, "mouse_button 0")
        text = _wait_count(
            qemu, "[INPUT] USB pointer event dx=", ptr_before + 1, 15.0,
            "usb pointer event after re-attach",
        )
        time.sleep(0.5)
        text = qemu.text()
        ptr_lines = [line for line in text.splitlines() if "[INPUT] USB pointer event dx=" in line]
        final_pointer_events = len(ptr_lines) - ptr_before
        _write_serial(report, "usb.log", text)
    finally:
        qemu.stop()
    disk.unlink(missing_ok=True)
    return {
        "scenario": "usb",
        "initial_attach_markers": attached,
        "key_press_events": "PASS",
        "initial_pointer_events": initial_pointer_events,
        "keyboard_disconnect_reattach": "PASS",
        "mouse_disconnect_reattach": "PASS",
        "final_pointer_events": final_pointer_events,
        "qemu_args": args,
        "ok": True,
    }


def scenario_window(iso: Path, work: Path, report: Path | None) -> dict:
    """Native two-window test: mapping, frames, focus, routed input, clean close."""
    disk = work / "window.img"
    build_fat32_disk(
        disk,
        34 * 1024 * 1024,
        {"/system/setup-complete": b"1\n", "/users/notes.txt": USER_DATA},
    )
    qemu = QemuRun(iso, disk, work)
    qemu.start()
    try:
        text = _await_session(qemu, 120.0, "window boot")
        _send(qemu, "sendkey ctrl-alt-w 50")
        needles = [
            "[SESSION] Window test launch requested via Ctrl+Alt+W.",
            "[WINDOW-TEST] Two windows created and mapped.",
            "[WINDOW-TEST] First frames committed.",
            "[WINDOW-TEST] Focus gained window=",
        ]
        text = qemu.wait(needles, 60.0)
        if any(needle not in text for needle in needles):
            _require(text, needles, "window test launch")
        time.sleep(1.0)
        text = qemu.text()
        # Keyboard routing to the initially focused window (window 0).
        _send(qemu, "sendkey a 50")
        text = _wait_count(qemu, "[WINDOW-TEST] Key routed window=", 1, 15.0,
                           "window key routing")
        key_lines = [line for line in text.splitlines() if "[WINDOW-TEST] Key routed window=" in line]
        first_key_window = key_lines[0].split("window=")[1].split()[0]
        if first_key_window != "0":
            raise AcceptanceError("initial key routed to unexpected window: " + first_key_window)
        # Move the pointer into the right-hand window (cursor starts at centre)
        # and click it. The compositor routes pointer events on press/release
        # and during a captured drag; a plain move over a window has no app
        # event, so the click is what delivers the pointer report.
        _send(qemu, "mouse_move -60 -150")
        time.sleep(0.6)
        _send(qemu, "mouse_button 1")
        time.sleep(0.3)
        _send(qemu, "mouse_button 0")
        text = _wait_count(qemu, "[WINDOW-TEST] Pointer routed window=1", 1, 15.0,
                           "window pointer routing right")
        # Focus follows the click: key input now routes to window 1.
        _send(qemu, "sendkey b 50")
        text = _wait_count(qemu, "[WINDOW-TEST] Key routed window=1", 1, 15.0,
                           "window 1 key routing")
        # Move the pointer into the left-hand window and click it.
        _send(qemu, "mouse_move -300 -40")
        time.sleep(0.6)
        _send(qemu, "mouse_button 1")
        time.sleep(0.3)
        _send(qemu, "mouse_button 0")
        text = _wait_count(qemu, "[WINDOW-TEST] Pointer routed window=0", 1, 15.0,
                           "window pointer routing left")
        _send(qemu, "sendkey c 50")
        text = _wait_count(qemu, "[WINDOW-TEST] Key routed window=0", 2, 15.0,
                           "window 0 key routing after click")
        time.sleep(0.5)
        text = qemu.text()
        pointer_lines = [line for line in text.splitlines()
                         if "[WINDOW-TEST] Pointer routed window=" in line]
        routed = sorted({line.split("window=")[1].split()[0] for line in pointer_lines})
        if routed != ["0", "1"]:
            raise AcceptanceError(
                "pointer was not routed to both windows: " + repr(routed)
                + "\nlines: " + repr(pointer_lines)
            )
        key_lines = [line for line in text.splitlines() if "[WINDOW-TEST] Key routed window=" in line]
        key_windows = sorted({line.split("window=")[1].split()[0] for line in key_lines})
        if key_windows != ["0", "1"]:
            raise AcceptanceError(
                "key was not routed to both windows: " + repr(key_windows)
                + " (first was " + first_key_window + ")"
            )
        if "[WINDOW-TEST] Pointer event received." not in text or "[WINDOW-TEST] Key event received." not in text:
            raise AcceptanceError("window input event markers missing")
        focus_gained = text.count("[WINDOW-TEST] Focus gained window=")
        focus_lost = text.count("[WINDOW-TEST] Focus lost window=")
        if focus_lost < 1 or focus_gained < 2:
            raise AcceptanceError(
                "window focus markers incomplete: gained=%d lost=%d" % (focus_gained, focus_lost)
            )
        # Close the focused window, then the remaining window.
        _send(qemu, "sendkey ctrl-alt-q 50")
        text = _wait_count(qemu, "[WINDOW-TEST] Window closed index ", 1, 20.0,
                           "first window close")
        _send(qemu, "sendkey ctrl-alt-q 50")
        needles = [
            "[WINDOW-TEST] Window closed index ",
            "[WINDOW-TEST] Both windows closed cleanly.",
            "[SVC] Application ended; returning to neutral session.",
        ]
        text = qemu.wait(needles, 30.0)
        if text.count("[WINDOW-TEST] Window closed index ") < 2:
            raise AcceptanceError("both windows were not closed")
        _require(text, needles, "window close")
        text = _wait_count(qemu, "[SESSION] Neutral session ready", 2, 40.0,
                           "window test return to session")
        time.sleep(0.5)
        text = qemu.text()
        _write_serial(report, "window.log", text)
        _disk_expect(disk, _disk_volume(disk), "/users/notes.txt", USER_DATA,
                     "window test")
    finally:
        qemu.stop()
    disk.unlink(missing_ok=True)
    return {
        "scenario": "window",
        "two_windows_mapped": "PASS",
        "initial_frames_committed": "PASS",
        "focus_events": {"gained": focus_gained, "lost": focus_lost},
        "key_routed_windows": key_windows,
        "pointer_routed_windows": routed,
        "both_windows_closed_cleanly": "PASS",
        "ok": True,
    }


def scenario_audio(iso: Path, work: Path, report: Path | None) -> dict:
    """Intel HDA playback: default-off startup chime and enabled chime playback."""
    args = [
        "-audiodev", "none,id=novaaudio",
        "-device", "ich9-intel-hda,id=novahda",
        "-device", "hda-duplex,audiodev=novaaudio",
    ]
    disk = work / "audio-off.img"
    build_fat32_disk(
        disk,
        34 * 1024 * 1024,
        {"/system/setup-complete": b"1\n", "/users/notes.txt": USER_DATA},
    )
    qemu = QemuRun(iso, disk, work, extra_args=args)
    qemu.start()
    try:
        needles = [
            "[HW] Audio device bound (Intel HDA).",
            "[AUDIO] Ready 48000Hz stereo PCM16",
            "[AUDIO] Startup chime disabled (default off)",
        ]
        text = qemu.wait(needles + ["[SESSION] Neutral session ready"], 120.0)
        if any(needle not in text for needle in needles):
            _require(text + "\n" + qemu.diagnostics(), needles, "audio default-off boot")
        time.sleep(0.5)
        text = qemu.text()
        _write_serial(report, "audio-default-off.log", text)
    finally:
        qemu.stop()
    disk.unlink(missing_ok=True)
    disk = work / "audio-on.img"
    build_fat32_disk(
        disk,
        34 * 1024 * 1024,
        {
            "/system/setup-complete": b"1\n",
            "/users/notes.txt": USER_DATA,
            "/system/startup-sound": b"enabled=1\n",
        },
    )
    qemu = QemuRun(iso, disk, work, extra_args=args)
    qemu.start()
    try:
        needles = [
            "[HW] Audio device bound (Intel HDA).",
            "[AUDIO] Ready 48000Hz stereo PCM16",
            "[AUDIO] Startup chime played: frames=",
            "[AUDIO] playback complete",
        ]
        text = qemu.wait(needles + ["[SESSION] Neutral session ready"], 150.0)
        if any(needle not in text for needle in needles):
            _require(text + "\n" + qemu.diagnostics(), needles, "audio enabled boot")
        played = [line for line in text.splitlines()
                  if "[AUDIO] Startup chime played: frames=" in line]
        if not any("frames=480000" in line for line in played):
            raise AcceptanceError("unexpected startup chime frame count: " + repr(played))
        time.sleep(0.5)
        text = qemu.text()
        _write_serial(report, "audio-enabled.log", text)
        _disk_expect(disk, _disk_volume(disk), "/users/notes.txt", USER_DATA, "audio enabled")
    finally:
        qemu.stop()
    disk.unlink(missing_ok=True)
    return {
        "scenario": "audio",
        "default_off": "PASS",
        "enabled_chime_frames": 480000,
        "qemu_args": args,
        "ok": True,
    }


class _HostEchoPeers:
    """Loopback UDP and TCP echo peers for the QEMU user-network gateway.

    QEMU forwards guest traffic addressed to 10.0.2.2 to the host loopback
    interface, so binding these two ports on 127.0.0.1 gives the network
    service real echo endpoints for its UDP and TCP self-tests.
    """

    UDP_PORT = 4445
    TCP_PORT = 4444

    def __init__(self) -> None:
        self.stop_event = threading.Event()
        self.udp_echoes = 0
        self.tcp_echoes = 0
        self.errors: list[str] = []
        self.udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.tcp = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        try:
            self.udp.bind(("127.0.0.1", self.UDP_PORT))
            self.udp.settimeout(0.2)
            self.tcp.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            self.tcp.bind(("127.0.0.1", self.TCP_PORT))
            self.tcp.listen(4)
            self.tcp.settimeout(0.2)
        except OSError:
            self.close()
            raise
        self.threads = [
            threading.Thread(target=self._udp_loop, daemon=True),
            threading.Thread(target=self._tcp_loop, daemon=True),
        ]

    def start(self) -> "_HostEchoPeers":
        for thread in self.threads:
            thread.start()
        return self

    def close(self) -> None:
        self.stop_event.set()
        for thread in getattr(self, "threads", []):
            thread.join(timeout=2.0)
        for sock in (self.udp, self.tcp):
            try:
                sock.close()
            except OSError:
                pass

    def _udp_loop(self) -> None:
        while not self.stop_event.is_set():
            try:
                data, address = self.udp.recvfrom(2048)
            except socket.timeout:
                continue
            except OSError:
                break
            try:
                self.udp.sendto(data, address)
                self.udp_echoes += 1
            except OSError as error:
                self.errors.append("udp echo: " + str(error))

    def _tcp_loop(self) -> None:
        while not self.stop_event.is_set():
            try:
                connection, _address = self.tcp.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            threading.Thread(
                target=self._tcp_echo, args=(connection,), daemon=True
            ).start()

    def _tcp_echo(self, connection: socket.socket) -> None:
        with connection:
            connection.settimeout(3.0)
            try:
                while not self.stop_event.is_set():
                    data = connection.recv(2048)
                    if not data:
                        break
                    connection.sendall(data)
                    self.tcp_echoes += 1
            except OSError as error:
                if not self.stop_event.is_set():
                    self.errors.append("tcp echo: " + str(error))


def scenario_network(iso: Path, work: Path, report: Path | None) -> dict:
    """VirtIO-net runtime: link, DHCP, ARP, ICMP, UDP and TCP echo.

    The UDP and TCP echo self-tests must both succeed against independent
    host echo peers. A missing echo is a failure, not a partial pass.
    """
    disk = work / "network.img"
    build_fat32_disk(
        disk,
        34 * 1024 * 1024,
        {"/system/setup-complete": b"1\n", "/users/notes.txt": USER_DATA},
    )
    args = [
        "-netdev", "user,id=novanet",
        "-device", "virtio-net-pci,netdev=novanet,mac=52:54:00:12:34:56",
    ]
    peers = _HostEchoPeers().start()
    try:
        qemu = QemuRun(iso, disk, work, extra_args=args)
        qemu.start()
        try:
            needles = [
                "[NET] Ready mac=",
                "[NET] DHCP lease=",
                "[NET] ARP gateway=",
                "[NET] ICMP reply from ",
                "[NET] DNS resolved ",
                "[NET] UDP echo received",
                "[NET] TCP echo matched",
                "[NET] Self-test loop complete; serving status.",
                "[SESSION] Neutral session ready",
            ]
            text = qemu.wait(needles, 180.0)
            if any(needle not in text for needle in needles):
                _require(text + "\n" + qemu.diagnostics(), needles, "network boot")
            time.sleep(0.8)
            text = qemu.text()
            _write_serial(report, "network.log", text)
        finally:
            qemu.stop()
    finally:
        peers.close()
    disk.unlink(missing_ok=True)
    lines = text.splitlines()
    dhcp = [line for line in lines if "[NET] DHCP lease=" in line][0]
    icmp = [line for line in lines if "[NET] ICMP reply from " in line][0]
    warnings = [line for line in lines if "[NET]" in line and "warning" in line.lower()]
    udp_received = "[NET] UDP echo received" in text
    tcp_matched = "[NET] TCP echo matched" in text
    dns_resolved = [line for line in lines if "[NET] DNS resolved " in line]
    if not dns_resolved:
        raise AcceptanceError("network DNS lookup did not resolve via the DHCP DNS server")
    if not (udp_received and tcp_matched) or not (peers.udp_echoes and peers.tcp_echoes):
        raise AcceptanceError(
            "network UDP/TCP echo self-tests failed: udp=%s tcp=%s "
            "host_udp_echoes=%d host_tcp_echoes=%d errors=%r warnings=%r"
            % (udp_received, tcp_matched, peers.udp_echoes, peers.tcp_echoes,
               peers.errors, warnings)
        )
    return {
        "scenario": "network",
        "dhcp": dhcp,
        "icmp": icmp,
        "udp_echo": "received",
        "tcp_echo": "matched",
        "host_udp_echoes": peers.udp_echoes,
        "host_tcp_echoes": peers.tcp_echoes,
        "dns": dns_resolved[0],
        "ipv6": "not implemented at runtime (library only)",
        "qemu_args": args,
        "ok": True,
    }


def self_test(work: Path) -> None:
    """Check the FAT32 fixture builder and the mirror reader round trip."""
    disk = work / "selftest.img"
    files = {
        "/system/setup-complete": b"1\n",
        "/system/runtime-logs/startup/runtime.log": b'{"seq":1,"level":"info","component":"startup","message":"NOVA BOOT OK"}\n',
        "/system/runtime-logs/startup/runtime.log.1": b"previous run\n",
        "/users/notes.txt": b"user data preserved\n",
    }
    build_fat32_disk(disk, 34 * 1024 * 1024, files)
    try:
        volumes = runtime_logs.find_volumes(disk)
        if len(volumes) != 1:
            raise AcceptanceError("self-test expected one FAT32 volume")
        listed = runtime_logs.list_files(disk, volumes[0])
        expected = sorted(files)
        if listed != expected:
            raise AcceptanceError("self-test listing mismatch: " + repr(listed))
        for name, content in files.items():
            if runtime_logs.read_file(disk, volumes[0], name) != content:
                raise AcceptanceError("self-test content mismatch: " + name)
        extracted = runtime_logs.extract_runtime_logs(disk)
        if sorted(extracted) != ["startup/runtime.log", "startup/runtime.log.1"]:
            raise AcceptanceError("self-test runtime log extraction mismatch")
        if b"NOVA BOOT OK" not in extracted["startup/runtime.log"]:
            raise AcceptanceError("self-test runtime log content mismatch")
    finally:
        if disk.exists():
            disk.unlink()


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(prog="nova runtime-acceptance")
    parser.add_argument("--iso", default=str(p.CANDIDATE_ISO))
    parser.add_argument("--scenario", default="logging")
    parser.add_argument("--work-dir", default=None)
    parser.add_argument("--report-dir", default=None)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)
    work = (Path(args.work_dir).expanduser().resolve() if args.work_dir
            else Path(p.external_tempdir("nova-acceptance-")))
    report = Path(args.report_dir).expanduser().resolve() if args.report_dir else None
    work.mkdir(parents=True, exist_ok=True)
    try:
        if args.self_test:
            self_test(work)
            print("SELF TEST PASSED")
            return 0
        iso = Path(args.iso).expanduser().resolve()
        if not iso.is_file():
            print("ISO not found: " + str(iso), file=sys.stderr)
            return 1
        scenarios = {
            "logging": scenario_logging,
            "ui": scenario_ui,
            "update": scenario_update,
            "recovery": scenario_recovery,
            "install": scenario_install,
            "disk-nexe": scenario_disk_nexe,
            "usb": scenario_usb,
            "window": scenario_window,
            "audio": scenario_audio,
            "network": scenario_network,
        }
        if args.scenario not in scenarios:
            raise AcceptanceError("unknown scenario: " + args.scenario)
        result = scenarios[args.scenario](iso, work, report)
        result["iso_sha256"] = hashlib.sha256(iso.read_bytes()).hexdigest()
        print(json.dumps(result, indent=2, sort_keys=True))
        if result.get("partial"):
            print(
                "RUNTIME ACCEPTANCE PASSED (partial: "
                + str(result.get("partial_reason", "some checks were not verified"))
                + ")"
            )
        else:
            print("RUNTIME ACCEPTANCE PASSED")
        return 0
    except Exception as error:  # noqa: BLE001 - report every failure honestly
        print("RUNTIME ACCEPTANCE FAILED: " + str(error), file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
