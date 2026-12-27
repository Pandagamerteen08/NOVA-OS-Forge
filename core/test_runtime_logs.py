"""Focused tests for FAT runtime-log extraction and repository mirroring."""

from __future__ import annotations

import binascii
import hashlib
import struct
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import runtime_logs


def _lfn_checksum(short: bytes) -> int:
    checksum = 0
    for byte in short:
        checksum = (((checksum & 1) << 7) | (checksum >> 1)) + byte
        checksum &= 0xFF
    return checksum


def _split_name(name: str) -> tuple[str, str]:
    index = name.rfind(".")
    if index > 0:
        return name[:index], name[index + 1 :]
    return name, ""


def _sanitize(value: str) -> str:
    return "".join(
        character
        for character in value.upper()
        if character.isascii() and (character.isalnum() or character in "_-")
    )


def _short_entry(short: bytes, attr: int, first_cluster: int, size: int) -> bytes:
    entry = bytearray(32)
    entry[:11] = short
    entry[11] = attr
    struct.pack_into("<H", entry, 20, (first_cluster >> 16) & 0xFFFF)
    struct.pack_into("<H", entry, 26, first_cluster & 0xFFFF)
    struct.pack_into("<I", entry, 28, size)
    return bytes(entry)


def _lfn_entry(unit_list: list[int], ordinal: int, last: bool, checksum: int) -> bytes:
    entry = bytearray(32)
    entry[0] = ordinal | (0x40 if last else 0)
    entry[11] = 0x0F
    entry[12] = 0
    entry[13] = checksum
    offsets = (1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30)
    for index, offset in enumerate(offsets):
        unit = unit_list[index] if index < len(unit_list) else 0xFFFF
        struct.pack_into("<H", entry, offset, unit)
    return bytes(entry)


def _encode_name(
    name: str,
    attr: int,
    first_cluster: int,
    size: int,
    used_short_names: set[bytes],
) -> bytes:
    base_raw, ext_raw = _split_name(name)
    base = _sanitize(base_raw)
    ext = _sanitize(ext_raw)
    exact = (
        bool(base)
        and bool(ext_raw) == bool(ext)
        and len(base_raw) <= 8
        and len(ext_raw) <= 3
        and name.upper() == name
        and name.count(".") <= 1
        and base_raw.upper() == base
        and ext_raw.upper() == ext
    )
    candidate = (base.ljust(8)[:8] + ext.ljust(3)[:3]).encode("ascii")
    if exact and candidate not in used_short_names:
        used_short_names.add(candidate)
        return _short_entry(candidate, attr, first_cluster, size)

    if (
        len(base_raw) <= 8
        and len(ext_raw) <= 3
        and base_raw.upper() == base
        and ext_raw.upper() == ext
        and base
        and candidate not in used_short_names
    ):
        short = candidate
    else:
        prefix_source = _sanitize(base_raw) or _sanitize(name.replace(".", "")) or "FILE"
        prefix = prefix_source[:6]
        extension = ext[:3] if ext_raw else ""
        number = 1
        while True:
            alias_base = f"{prefix}~{number}"
            short = (
                alias_base.ljust(8)[:8] + extension.ljust(3)[:3]
            ).encode("ascii")
            if short not in used_short_names:
                break
            number += 1
        short = (alias_base.ljust(8)[:8] + extension.ljust(3)[:3]).encode("ascii")
    used_short_names.add(short)

    units = [ord(character) for character in name]
    count = max(1, (len(units) + 12) // 13)
    if count > 20:
        raise ValueError("test name is too long for VFAT")
    checksum = _lfn_checksum(short)
    entries: list[bytes] = []
    for sequence in range(count, 0, -1):
        start = (sequence - 1) * 13
        chunk = units[start : start + 13]
        if len(chunk) < 13:
            if len(chunk) == 0 or start + len(chunk) == len(units):
                chunk = chunk + [0x0000]
            chunk = chunk + [0xFFFF] * (13 - len(chunk))
        entries.append(_lfn_entry(chunk, sequence, sequence == count, checksum))
    entries.append(_short_entry(short, attr, first_cluster, size))
    return b"".join(entries)


class _FatBuilder:
    """Build deterministic synthetic FAT12/16/32 volumes for parser tests."""

    def __init__(
        self,
        fat_type: int,
        *,
        total_sectors: int | None = None,
        sectors_per_cluster: int = 1,
        root_entries: int | None = None,
        fat_size_sectors: int | None = None,
        reserved: int | None = None,
        fats: int = 2,
    ):
        if fat_type == 32:
            self.reserved = 32 if reserved is None else reserved
            self.root_entries = 0 if root_entries is None else root_entries
            self.fat_size_sectors = 512 if fat_size_sectors is None else fat_size_sectors
            self.total_sectors = 66581 if total_sectors is None else total_sectors
            self.root_cluster = 2
        elif fat_type == 16:
            self.reserved = 1 if reserved is None else reserved
            self.root_entries = 512 if root_entries is None else root_entries
            self.fat_size_sectors = 20 if fat_size_sectors is None else fat_size_sectors
            self.total_sectors = 5053 if total_sectors is None else total_sectors
            self.root_cluster = 0
        elif fat_type == 12:
            self.reserved = 1 if reserved is None else reserved
            self.root_entries = 16 if root_entries is None else root_entries
            self.fat_size_sectors = 1 if fat_size_sectors is None else fat_size_sectors
            self.total_sectors = 103 if total_sectors is None else total_sectors
            self.root_cluster = 0
        else:
            raise ValueError("fat_type must be 12, 16 or 32")
        self.fat_type = fat_type
        self.fats = fats
        self.bytes_per_sector = 512
        self.sectors_per_cluster = sectors_per_cluster
        self.cluster_size = self.bytes_per_sector * self.sectors_per_cluster
        self.root_dir_sectors = (
            (self.root_entries * 32 + self.bytes_per_sector - 1) // self.bytes_per_sector
            if fat_type != 32
            else 0
        )
        self.metadata_sectors = (
            self.reserved + self.fats * self.fat_size_sectors + self.root_dir_sectors
        )
        self.cluster_count = (
            self.total_sectors - self.metadata_sectors
        ) // self.sectors_per_cluster
        self.total_bytes = self.total_sectors * self.bytes_per_sector
        self.files: dict[str, tuple[bytes, int]] = {}
        self.cycle_path: str | None = None
        self.cycle_file: str | None = None

    def add_file(self, path: str, data: bytes, *, declared_size: int | None = None) -> None:
        if not path.startswith("/") or path.endswith("/"):
            raise ValueError("test file path must be absolute")
        self.files[path] = (bytes(data), len(data) if declared_size is None else declared_size)

    def _eoc(self) -> int:
        return {12: 0xFFF, 16: 0xFFFF, 32: 0x0FFFFFFF}[self.fat_type]

    def _write_at(self, stream, offset: int, data: bytes) -> None:
        stream.seek(offset)
        stream.write(data)

    def write_into(self, stream, base_offset: int) -> None:
        directories = {"/"}
        for path in self.files:
            parent = path.rsplit("/", 1)[0] or "/"
            while parent:
                directories.add(parent)
                if parent == "/":
                    break
                parent = parent.rsplit("/", 1)[0] or "/"
        children_dirs: dict[str, list[str]] = {directory: [] for directory in directories}
        children_files: dict[str, list[str]] = {directory: [] for directory in directories}
        for directory in sorted(directories):
            if directory == "/":
                continue
            parent = directory.rsplit("/", 1)[0] or "/"
            children_dirs[parent].append(directory)
        for path in sorted(self.files):
            parent = path.rsplit("/", 1)[0] or "/"
            children_files[parent].append(path)

        next_cluster = 2

        def allocate(count: int) -> list[int]:
            nonlocal next_cluster
            if next_cluster + count - 1 > self.cluster_count + 1:
                raise ValueError("test FAT volume does not have enough clusters")
            clusters = list(range(next_cluster, next_cluster + count))
            next_cluster += count
            return clusters

        dir_chains: dict[str, list[int]] = {}
        if self.fat_type == 32:
            dir_chains["/"] = allocate(1)
            self.root_cluster = dir_chains["/"][0]
        for directory in sorted(directories - {"/"}):
            dir_chains[directory] = allocate(1)

        file_chains: dict[str, list[int]] = {}
        for path in sorted(self.files):
            data, _ = self.files[path]
            count = (len(data) + self.cluster_size - 1) // self.cluster_size if data else 0
            file_chains[path] = allocate(count) if count else []

        encoded_dirs: dict[str, bytes] = {}
        for directory in sorted(directories):
            used_short_names: set[bytes] = set()
            entries: list[bytes] = []
            if directory != "/":
                entries.append(_short_entry(b".          ", 0x10, dir_chains[directory][0], 0))
                parent = directory.rsplit("/", 1)[0] or "/"
                parent_cluster = (
                    dir_chains[parent][0]
                    if self.fat_type == 32 or parent != "/"
                    else 0
                )
                entries.append(_short_entry(b"..         ", 0x10, parent_cluster, 0))
            for child in sorted(children_dirs[directory], key=str.casefold):
                name = child.rsplit("/", 1)[1]
                entries.append(
                    _encode_name(
                        name,
                        0x10,
                        dir_chains[child][0],
                        0,
                        used_short_names,
                    )
                )
            for path in sorted(children_files[directory], key=str.casefold):
                name = path.rsplit("/", 1)[1]
                data, declared_size = self.files[path]
                first = file_chains[path][0] if file_chains[path] else 0
                entries.append(
                    _encode_name(name, 0x20, first, declared_size, used_short_names)
                )
            encoded = b"".join(entries)
            if directory == "/" and self.fat_type != 32:
                if len(encoded) > self.root_entries * 32:
                    raise ValueError("test root directory overflow")
            else:
                needed = max(1, (len(encoded) + self.cluster_size - 1) // self.cluster_size)
                if needed > len(dir_chains[directory]):
                    dir_chains[directory].extend(allocate(needed - len(dir_chains[directory])))
            encoded_dirs[directory] = encoded

        fat_values = [0] * (self.cluster_count + 2)
        fat_values[0] = {12: 0xFF8, 16: 0xFFF8, 32: 0x0FFFFFF8}[self.fat_type]
        fat_values[1] = self._eoc()
        all_chains = list(dir_chains.values()) + [
            chain for chain in file_chains.values() if chain
        ]
        for chain in all_chains:
            for index, cluster in enumerate(chain):
                fat_values[cluster] = chain[index + 1] if index + 1 < len(chain) else self._eoc()
        if self.cycle_path is not None:
            cluster = dir_chains[self.cycle_path][0]
            fat_values[cluster] = cluster
        if self.cycle_file is not None:
            cluster = file_chains[self.cycle_file][0]
            fat_values[cluster] = cluster

        fat_bytes_size = self.fat_size_sectors * self.bytes_per_sector
        fat_table = bytearray(fat_bytes_size)
        if self.fat_type == 12:
            for index, value in enumerate(fat_values):
                offset = index + index // 2
                if offset + 1 >= len(fat_table):
                    break
                if index & 1:
                    fat_table[offset] = (fat_table[offset] & 0x0F) | ((value & 0x0F) << 4)
                    fat_table[offset + 1] = (value >> 4) & 0xFF
                else:
                    fat_table[offset] = value & 0xFF
                    fat_table[offset + 1] = (fat_table[offset + 1] & 0xF0) | (
                        (value >> 8) & 0x0F
                    )
        elif self.fat_type == 16:
            for index, value in enumerate(fat_values):
                if index * 2 + 2 > len(fat_table):
                    break
                struct.pack_into("<H", fat_table, index * 2, value & 0xFFFF)
        else:
            for index, value in enumerate(fat_values):
                if index * 4 + 4 > len(fat_table):
                    break
                struct.pack_into("<I", fat_table, index * 4, value & 0x0FFFFFFF)

        boot = bytearray(512)
        boot[0:3] = b"\xeb\x58\x90"
        boot[3:11] = b"NOVA FAT"
        struct.pack_into("<H", boot, 11, self.bytes_per_sector)
        boot[13] = self.sectors_per_cluster
        struct.pack_into("<H", boot, 14, self.reserved)
        boot[16] = self.fats
        struct.pack_into("<H", boot, 17, self.root_entries)
        if self.fat_type == 32:
            struct.pack_into("<I", boot, 32, self.total_sectors)
            struct.pack_into("<H", boot, 22, 0)
            struct.pack_into("<I", boot, 36, self.fat_size_sectors)
            boot[21] = 0xF8
            struct.pack_into("<I", boot, 44, self.root_cluster)
            struct.pack_into("<H", boot, 48, 1)
            struct.pack_into("<H", boot, 50, 6)
            boot[42] = 0
            boot[40] = 0
        else:
            struct.pack_into("<H", boot, 19, self.total_sectors)
            boot[21] = 0xF8
            struct.pack_into("<H", boot, 22, self.fat_size_sectors)
        boot[510:512] = b"\x55\xaa"

        data_start = self.metadata_sectors * self.bytes_per_sector

        def cluster_offset(cluster: int) -> int:
            return base_offset + data_start + (cluster - 2) * self.cluster_size

        self._write_at(stream, base_offset, boot)
        for copy in range(self.fats):
            fat_offset = (
                base_offset
                + (self.reserved + copy * self.fat_size_sectors) * self.bytes_per_sector
            )
            self._write_at(stream, fat_offset, bytes(fat_table))
        if self.fat_type != 32:
            root_offset = (
                base_offset
                + (self.reserved + self.fats * self.fat_size_sectors)
                * self.bytes_per_sector
            )
            root_data = encoded_dirs["/"].ljust(self.root_dir_sectors * self.bytes_per_sector, b"\x00")
            self._write_at(stream, root_offset, root_data)
        for directory, chain in dir_chains.items():
            if directory == "/" and self.fat_type != 32:
                continue
            encoded = encoded_dirs[directory]
            written = 0
            for cluster in chain:
                chunk = encoded[written : written + self.cluster_size]
                if chunk:
                    self._write_at(stream, cluster_offset(cluster), chunk)
                written += len(chunk)
        for path, chain in file_chains.items():
            data, _ = self.files[path]
            written = 0
            for cluster in chain:
                chunk = data[written : written + self.cluster_size]
                if chunk:
                    self._write_at(stream, cluster_offset(cluster), chunk)
                written += len(chunk)

    def create_raw(self, path: Path) -> Path:
        with path.open("wb") as stream:
            stream.truncate(self.total_bytes)
            self.write_into(stream, 0)
        return path


def _write_mbr_disk(path: Path, builder: _FatBuilder, partition_index: int) -> Path:
    volume_sectors = builder.total_sectors
    start_lba = 64
    total_sectors = start_lba + volume_sectors
    mbr = bytearray(512)
    mbr[446 + 4] = 0x83
    struct.pack_into("<I", mbr, 446 + 8, 32)
    struct.pack_into("<I", mbr, 446 + 12, 16)
    entry = 446 + partition_index * 16
    mbr[entry + 4] = 0x06
    struct.pack_into("<I", mbr, entry + 8, start_lba)
    struct.pack_into("<I", mbr, entry + 12, volume_sectors)
    mbr[510:512] = b"\x55\xaa"
    with path.open("wb") as stream:
        stream.truncate(total_sectors * 512)
        stream.seek(0)
        stream.write(mbr)
        builder.write_into(stream, start_lba * 512)
    return path


def _write_gpt_disk(path: Path, builder: _FatBuilder, fat_slot: int) -> Path:
    volume_sectors = builder.total_sectors
    start_lba = 64
    backup_lba = start_lba + volume_sectors + 1
    total_sectors = backup_lba + 1
    entries = bytearray(128 * 128)
    entries[0:16] = bytes([0x11]) * 16
    entries[16:32] = bytes([0x22]) * 16
    struct.pack_into("<QQQ", entries, 32, 34, 63, 0)
    offset = fat_slot * 128
    entries[offset : offset + 16] = bytes(
        [
            0xA2,
            0xA0,
            0xD0,
            0xEB,
            0xE5,
            0xB9,
            0x33,
            0x44,
            0x87,
            0xC0,
            0x68,
            0xB6,
            0xB7,
            0x26,
            0x99,
            0xC7,
        ]
    )
    entries[offset + 16 : offset + 32] = bytes([0x33]) * 16
    struct.pack_into("<QQQ", entries, offset + 32, start_lba, start_lba + volume_sectors - 1, 0)
    label = "NOVA-DATA".encode("utf-16le")
    entries[offset + 56 : offset + 56 + len(label)] = label
    entries_crc = binascii.crc32(entries) & 0xFFFFFFFF

    header = bytearray(92)
    struct.pack_into(
        "<8sIIIIQQQQ16sQIII",
        header,
        0,
        b"EFI PART",
        0x00010000,
        92,
        0,
        0,
        1,
        backup_lba,
        34,
        backup_lba - 1,
        bytes([0x42]) * 16,
        2,
        128,
        128,
        entries_crc,
    )
    header_crc = binascii.crc32(header[:92]) & 0xFFFFFFFF
    struct.pack_into("<I", header, 16, header_crc)

    mbr = bytearray(512)
    mbr[446 + 4] = 0xEE
    struct.pack_into("<I", mbr, 446 + 8, 1)
    struct.pack_into("<I", mbr, 446 + 12, total_sectors - 1)
    mbr[510:512] = b"\x55\xaa"

    with path.open("wb") as stream:
        stream.truncate(total_sectors * 512)
        stream.seek(0)
        stream.write(mbr)
        stream.seek(512)
        stream.write(header)
        stream.seek(1024)
        stream.write(entries)
        builder.write_into(stream, start_lba * 512)
    return path


class FatImageTests(unittest.TestCase):
    def test_raw_fat32_reads_lfn_directories_and_chains(self):
        with tempfile.TemporaryDirectory() as tmp:
            image = Path(tmp) / "fat32.img"
            builder = _FatBuilder(32)
            builder.add_file("/system/runtime-logs/startup/runtime.log", b"boot line\n")
            builder.add_file(
                "/system/runtime-logs/startup/runtime.log.1", b"old boot\n"
            )
            builder.add_file(
                "/system/runtime-logs/startup/runtime.log.2", b"X" * 1500
            )
            builder.add_file(
                "/system/runtime-logs/settings-app/runtime.log", b"settings\n"
            )
            builder.add_file(
                "/system/runtime-logs/system-monitor/runtime.log", b"monitor\n"
            )
            builder.add_file(
                "/system/runtime-logs/package-manager/runtime.log", b"package\n"
            )
            builder.add_file(
                "/system/runtime-logs/terminal/notes.txt", b"not a log\n"
            )
            builder.add_file(
                "/system/runtime-logs/rogue/runtime.log", b"must be ignored\n"
            )
            builder.add_file(
                "/system/runtime-logs/startup/nested/runtime.log", b"nested\n"
            )
            builder.add_file("/README.TXT", b"read me\n")
            builder.create_raw(image)

            volumes = runtime_logs.find_volumes(image)
            self.assertEqual(len(volumes), 1)
            volume = volumes[0]
            self.assertEqual(volume.partition_kind, "raw")
            self.assertEqual(volume.partition_index, 0)
            self.assertEqual(volume.fat_type, 32)
            self.assertEqual(volume.offset, 0)
            self.assertEqual(volume.cluster_count, 65525)

            files = runtime_logs.list_files(image, volume)
            self.assertIn(
                "/system/runtime-logs/package-manager/runtime.log", files
            )
            self.assertIn("/system/runtime-logs/startup/runtime.log.2", files)
            self.assertEqual(
                runtime_logs.read_file(image, volume, "/README.TXT"), b"read me\n"
            )
            with self.assertRaises(runtime_logs.FatNotFoundError):
                runtime_logs.read_file(image, volume, "/missing.bin")

            extracted = runtime_logs.extract_runtime_logs(image)
            self.assertEqual(
                set(extracted),
                {
                    "startup/runtime.log",
                    "startup/runtime.log.1",
                    "startup/runtime.log.2",
                    "settings-app/runtime.log",
                    "system-monitor/runtime.log",
                    "package-manager/runtime.log",
                },
            )
            self.assertEqual(extracted["startup/runtime.log"], b"boot line\n")
            self.assertEqual(extracted["startup/runtime.log.2"], b"X" * 1500)
            self.assertNotIn("terminal/notes.txt", extracted)
            self.assertNotIn("rogue/runtime.log", extracted)
            self.assertNotIn("startup/nested/runtime.log", extracted)

    def test_fat12_raw_and_fat16_mbr_partition(self):
        with tempfile.TemporaryDirectory() as tmp:
            fat12 = Path(tmp) / "fat12.img"
            builder12 = _FatBuilder(12)
            builder12.add_file(
                "/system/runtime-logs/startup/runtime.log", b"fat12 boot\n"
            )
            builder12.create_raw(fat12)
            volumes12 = runtime_logs.find_volumes(fat12)
            self.assertEqual(len(volumes12), 1)
            self.assertEqual(volumes12[0].fat_type, 12)
            self.assertEqual(
                runtime_logs.extract_runtime_logs(fat12),
                {"startup/runtime.log": b"fat12 boot\n"},
            )

            mbr_disk = Path(tmp) / "mbr.img"
            builder16 = _FatBuilder(16)
            builder16.add_file(
                "/system/runtime-logs/terminal/runtime.log", b"fat16 terminal\n"
            )
            _write_mbr_disk(mbr_disk, builder16, partition_index=2)
            volumes16 = runtime_logs.find_volumes(mbr_disk)
            self.assertEqual(len(volumes16), 1)
            self.assertEqual(volumes16[0].partition_kind, "mbr")
            self.assertEqual(volumes16[0].partition_index, 2)
            self.assertEqual(volumes16[0].fat_type, 16)
            self.assertEqual(volumes16[0].offset, 64 * 512)
            self.assertEqual(
                runtime_logs.extract_runtime_logs(mbr_disk),
                {"terminal/runtime.log": b"fat16 terminal\n"},
            )
            self.assertEqual(
                runtime_logs.extract_runtime_logs(mbr_disk, partition_index=2),
                {"terminal/runtime.log": b"fat16 terminal\n"},
            )
            self.assertEqual(
                runtime_logs.extract_runtime_logs(mbr_disk, partition_index=0), {}
            )

    def test_fat16_extended_boot_parameters_are_not_read_as_fat32_geometry(self):
        with tempfile.TemporaryDirectory() as tmp:
            image = Path(tmp) / "fat16-ebp.img"
            builder = _FatBuilder(16)
            builder.add_file(
                "/system/runtime-logs/startup/runtime.log", b"fat16 ebp\n"
            )
            builder.create_raw(image)
            with image.open("r+b") as stream:
                # Non-zero extended boot parameters: drive number, reserved
                # byte, boot signature 0x29, volume serial, label and type.
                stream.seek(36)
                stream.write(b"\x80\x00\x29\x34\x12\x56\x78")
                stream.seek(43)
                stream.write(b"NO NAME    FAT16   ")
            volumes = runtime_logs.find_volumes(image)
            self.assertEqual(len(volumes), 1)
            self.assertEqual(volumes[0].fat_type, 16)
            self.assertEqual(
                runtime_logs.extract_runtime_logs(image),
                {"startup/runtime.log": b"fat16 ebp\n"},
            )

    def test_gpt_partition_is_selected_and_extracted(self):
        with tempfile.TemporaryDirectory() as tmp:
            image = Path(tmp) / "gpt.img"
            builder = _FatBuilder(32)
            builder.add_file(
                "/system/runtime-logs/help/runtime.log", b"gpt help\n"
            )
            _write_gpt_disk(image, builder, fat_slot=1)
            volumes = runtime_logs.find_volumes(image)
            self.assertEqual(len(volumes), 1)
            self.assertEqual(volumes[0].partition_kind, "gpt")
            self.assertEqual(volumes[0].partition_index, 1)
            self.assertEqual(volumes[0].label, "NOVA-DATA")
            self.assertEqual(volumes[0].offset, 64 * 512)
            self.assertEqual(
                runtime_logs.extract_runtime_logs(image, partition_index=1),
                {"help/runtime.log": b"gpt help\n"},
            )
            self.assertEqual(
                runtime_logs.extract_runtime_logs(image, partition_index=0), {}
            )

    def test_mirror_preserves_non_logs_and_replaces_stale_generated_logs(self):
        with tempfile.TemporaryDirectory() as tmp:
            image = Path(tmp) / "fat32.img"
            builder = _FatBuilder(32)
            builder.add_file(
                "/system/runtime-logs/startup/runtime.log", b"boot line\n"
            )
            builder.add_file(
                "/system/runtime-logs/startup/runtime.log.1", b"old boot\n"
            )
            builder.add_file(
                "/system/runtime-logs/settings-app/runtime.log", b"settings\n"
            )
            builder.add_file(
                "/system/runtime-logs/terminal/notes.txt", b"keep me\n"
            )
            builder.add_file(
                "/system/runtime-logs/rogue/runtime.log", b"ignore\n"
            )
            builder.create_raw(image)

            repo = Path(tmp) / "repo"
            logs = repo / "runtime-logs"
            (logs / "terminal").mkdir(parents=True)
            (logs / "files").mkdir(parents=True)
            (logs / "unknown").mkdir(parents=True)
            readme = b"# Runtime Logs\n"
            ignore = b"*\n"
            (logs / "README.md").write_bytes(readme)
            (logs / ".gitignore").write_bytes(ignore)
            (logs / "terminal" / "runtime.log.1").write_bytes(b"stale terminal\n")
            (logs / "terminal" / "keep.txt").write_bytes(b"local note\n")
            (logs / "terminal" / "runtime.log.old").write_bytes(b"not generated\n")
            (logs / "files" / "runtime.log").write_bytes(b"stale files\n")
            (logs / "unknown" / "runtime.log").write_bytes(b"untouched\n")

            manifest = runtime_logs.mirror_runtime_logs(image, repo)
            self.assertEqual(
                [entry["relative_path"] for entry in manifest["files"]],
                [
                    "settings-app/runtime.log",
                    "startup/runtime.log",
                    "startup/runtime.log.1",
                ],
            )
            self.assertEqual(
                manifest["written"],
                [
                    "runtime-logs/settings-app/runtime.log",
                    "runtime-logs/startup/runtime.log",
                    "runtime-logs/startup/runtime.log.1",
                ],
            )
            self.assertEqual(
                manifest["removed"],
                [
                    "runtime-logs/files/runtime.log",
                    "runtime-logs/terminal/runtime.log.1",
                ],
            )
            for entry in manifest["files"]:
                data = (repo / entry["repo_path"]).read_bytes()
                self.assertEqual(entry["bytes"], len(data))
                self.assertEqual(entry["sha256"], hashlib.sha256(data).hexdigest())
                self.assertEqual(entry["partition_kind"], "raw")

            self.assertEqual((logs / "README.md").read_bytes(), readme)
            self.assertEqual((logs / ".gitignore").read_bytes(), ignore)
            self.assertEqual((logs / "terminal" / "keep.txt").read_bytes(), b"local note\n")
            self.assertEqual(
                (logs / "terminal" / "runtime.log.old").read_bytes(), b"not generated\n"
            )
            self.assertEqual(
                (logs / "unknown" / "runtime.log").read_bytes(), b"untouched\n"
            )
            self.assertFalse((logs / "files" / "runtime.log").exists())
            self.assertFalse((logs / "terminal" / "runtime.log.1").exists())
            self.assertFalse((logs / "rogue").exists())
            self.assertEqual(
                (logs / "startup" / "runtime.log.2").exists(), False
            )
            self.assertEqual(
                (logs / "startup" / "runtime.log").read_bytes(), b"boot line\n"
            )
            self.assertEqual(
                (logs / "settings-app" / "runtime.log").read_bytes(), b"settings\n"
            )

            # A later run with only one component replaces old generated logs
            # while still preserving non-log files.
            second_image = Path(tmp) / "fat12.img"
            second = _FatBuilder(12)
            second.add_file(
                "/system/runtime-logs/terminal/runtime.log", b"new terminal\n"
            )
            second.create_raw(second_image)
            second_manifest = runtime_logs.mirror_runtime_logs(second_image, repo)
            self.assertEqual(
                second_manifest["written"], ["runtime-logs/terminal/runtime.log"]
            )
            self.assertEqual(
                second_manifest["removed"],
                [
                    "runtime-logs/settings-app/runtime.log",
                    "runtime-logs/startup/runtime.log",
                    "runtime-logs/startup/runtime.log.1",
                ],
            )
            self.assertFalse((logs / "startup" / "runtime.log").exists())
            self.assertFalse((logs / "settings-app" / "runtime.log").exists())
            self.assertEqual(
                (logs / "terminal" / "runtime.log").read_bytes(), b"new terminal\n"
            )
            self.assertEqual((logs / "terminal" / "keep.txt").read_bytes(), b"local note\n")
            self.assertEqual((logs / "README.md").read_bytes(), readme)

            # An image without runtime logs leaves the previous mirror intact.
            empty_image = Path(tmp) / "empty.img"
            empty = _FatBuilder(12)
            empty.add_file("/system/other.txt", b"nothing\n")
            empty.create_raw(empty_image)
            empty_manifest = runtime_logs.mirror_runtime_logs(empty_image, repo)
            self.assertEqual(empty_manifest["files"], [])
            self.assertEqual(empty_manifest["written"], [])
            self.assertEqual(empty_manifest["removed"], [])
            self.assertEqual(
                (logs / "terminal" / "runtime.log").read_bytes(), b"new terminal\n"
            )

    def test_truncation_and_cycle_fail_safely(self):
        with tempfile.TemporaryDirectory() as tmp:
            truncated_file = Path(tmp) / "truncated-file.img"
            builder = _FatBuilder(16)
            builder.add_file(
                "/system/runtime-logs/startup/runtime.log",
                b"short",
                declared_size=2048,
            )
            builder.create_raw(truncated_file)
            volumes = runtime_logs.find_volumes(truncated_file)
            self.assertEqual(len(volumes), 1)
            with self.assertRaises(runtime_logs.FatImageError):
                runtime_logs.extract_runtime_logs(truncated_file)

            cycle_image = Path(tmp) / "cycle.img"
            cycle = _FatBuilder(16)
            cycle.add_file(
                "/system/runtime-logs/startup/runtime.log", b"C" * 1024
            )
            cycle.cycle_file = "/system/runtime-logs/startup/runtime.log"
            cycle.create_raw(cycle_image)
            with self.assertRaises(runtime_logs.FatImageError):
                runtime_logs.extract_runtime_logs(cycle_image)

            truncated_volume = Path(tmp) / "truncated-volume.img"
            valid = Path(tmp) / "valid.img"
            valid_builder = _FatBuilder(16)
            valid_builder.add_file(
                "/system/runtime-logs/startup/runtime.log", b"valid\n"
            )
            valid_builder.create_raw(valid)
            data = valid.read_bytes()
            truncated_volume.write_bytes(data[:4096])
            with self.assertRaises(runtime_logs.FatImageError):
                runtime_logs.find_volumes(truncated_volume)

            bad_signature = Path(tmp) / "zero.img"
            bad_signature.write_bytes(b"\x00" * 1024)
            self.assertEqual(runtime_logs.find_volumes(bad_signature), [])

    def test_symlinked_component_directory_is_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            image = Path(tmp) / "fat12.img"
            builder = _FatBuilder(12)
            builder.add_file(
                "/system/runtime-logs/startup/runtime.log", b"safe\n"
            )
            builder.create_raw(image)
            repo = Path(tmp) / "repo"
            logs = repo / "runtime-logs"
            logs.mkdir(parents=True)
            outside = Path(tmp) / "outside"
            outside.mkdir()
            try:
                (logs / "startup").symlink_to(outside, target_is_directory=True)
            except (OSError, NotImplementedError):
                self.skipTest("symlink creation is not available")
            with self.assertRaises(runtime_logs.RuntimeLogMirrorError):
                runtime_logs.mirror_runtime_logs(image, repo)
            self.assertEqual(list(outside.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
