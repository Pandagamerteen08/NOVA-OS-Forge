"""Read-only FAT runtime-log extraction and repository mirroring.

This module reads NOVA OS application runtime logs from disposable FAT disk
images after a QEMU run. Live NOVA systems write logs under
``/system/runtime-logs/<component>/runtime.log`` (plus rotated files). The
harness mirrors those files, byte for byte, into the repository
``runtime-logs/<component>/`` tree.

The parser is deliberately bounded and read-only. It supports raw FAT12,
FAT16 and FAT32 volumes, MBR partitions and GPT partitions; VFAT long file
names; cluster chains with cycle and truncation checks. It never fabricates
or rewrites log content and never writes outside ``<repo_root>/runtime-logs``.
"""

from __future__ import annotations

import hashlib
import os
import re
import struct
from dataclasses import dataclass, field
from pathlib import Path
from typing import BinaryIO, Iterator

# Owner-approved component identifiers. These are also the only directories
# the mirror may create or prune inside <repo_root>/runtime-logs.
APPROVED_RUNTIME_LOG_COMPONENTS = frozenset(
    {
        "startup",
        "system",
        "session",
        "terminal",
        "files",
        "settings-app",
        "system-monitor",
        "package-manager",
        "help",
        "setup",
        "installer",
        "supervisor",
        "service-manager",
        "storage",
        "device-manager",
        "settings",
        "accounts",
        "package",
        "audio",
        "network",
        "display",
    }
)

RUNTIME_LOG_DIRECTORY = "runtime-logs"
_LOG_FILE_PATTERN = re.compile(r"^runtime\.log(?:\.\d+)?$", re.IGNORECASE)

MAX_FILE_BYTES = 16 * 1024 * 1024
MAX_RUNTIME_LOG_FILE_BYTES = 1024 * 1024
MAX_RUNTIME_LOG_TOTAL_BYTES = 16 * 1024 * 1024

_MAX_PARTITION_ENTRIES = 4096
_MAX_ENTRY_SIZE = 4096
_MAX_PARTITION_ENTRIES_BYTES = 16 * 1024 * 1024
_MAX_DIRECTORY_ENTRIES = 16_384
_MAX_PATH_DEPTH = 32
_MAX_NAME_BYTES = 255
_MAX_CLUSTER_BYTES = 32 * 1024

_FAT12_MAX_CLUSTERS = 4_084
_FAT16_MAX_CLUSTERS = 65_524
_FAT32_MAX_CLUSTERS = 0x0FFF_FFF5

_ATTR_VOLUME_ID = 0x08
_ATTR_DIRECTORY = 0x10
_ATTR_LFN = 0x0F
_LFN_LAST = 0x40
_LFN_MAX_SEQUENCE = 20


class FatImageError(ValueError):
    """Base error for malformed, truncated or unreadable FAT images."""


class FatFormatError(FatImageError):
    """The image does not contain a valid FAT structure."""


class FatBoundsError(FatImageError):
    """A bounded read would leave the image, volume or allocated structure."""


class FatNotFoundError(FatImageError):
    """A requested path does not exist in the FAT volume."""


class RuntimeLogMirrorError(FatImageError):
    """Mirroring would write outside the approved runtime-logs layout."""


@dataclass(frozen=True)
class _Geometry:
    bytes_per_sector: int
    sectors_per_cluster: int
    reserved_sectors: int
    fat_count: int
    root_entry_count: int
    fat_size_sectors: int
    total_sectors: int
    fat_type: int
    root_dir_sectors: int
    metadata_sectors: int
    cluster_count: int
    root_cluster: int

    @property
    def cluster_size(self) -> int:
        return self.bytes_per_sector * self.sectors_per_cluster


@dataclass(frozen=True)
class FatVolume:
    """One validated FAT volume found in an image."""

    offset: int
    length: int
    fat_type: int
    bytes_per_sector: int
    sectors_per_cluster: int
    total_sectors: int
    cluster_count: int
    root_cluster: int
    partition_index: int
    partition_kind: str
    _geometry: _Geometry = field(repr=False, compare=False)
    label: str = ""

    @property
    def cluster_size(self) -> int:
        return self._geometry.cluster_size

    def to_dict(self) -> dict:
        return {
            "offset": self.offset,
            "length": self.length,
            "fat_type": self.fat_type,
            "bytes_per_sector": self.bytes_per_sector,
            "sectors_per_cluster": self.sectors_per_cluster,
            "total_sectors": self.total_sectors,
            "cluster_count": self.cluster_count,
            "root_cluster": self.root_cluster,
            "partition_index": self.partition_index,
            "partition_kind": self.partition_kind,
            "label": self.label,
        }


@dataclass(frozen=True)
class _DirEntry:
    name: str
    is_directory: bool
    first_cluster: int
    size: int


class _Reader:
    """Bounded random-access reader over one image file."""

    def __init__(self, stream: BinaryIO, size: int):
        self.stream = stream
        self.size = size

    def read(self, offset: int, length: int) -> bytes:
        if offset < 0 or length < 0 or offset > self.size or length > self.size - offset:
            raise FatBoundsError(
                f"read of {length} bytes at offset {offset} leaves the image"
            )
        self.stream.seek(offset)
        data = self.stream.read(length)
        if len(data) != length:
            raise FatBoundsError(
                f"short read at offset {offset}: wanted {length}, got {len(data)}"
            )
        return data


def _u16(data: bytes, offset: int) -> int:
    return struct.unpack_from("<H", data, offset)[0]


def _u32(data: bytes, offset: int) -> int:
    return struct.unpack_from("<I", data, offset)[0]


def _u64(data: bytes, offset: int) -> int:
    return struct.unpack_from("<Q", data, offset)[0]


def _parse_fat_geometry(boot: bytes, extent_bytes: int) -> _Geometry:
    if len(boot) < 512:
        raise FatFormatError("FAT boot sector is shorter than 512 bytes")
    if boot[510:512] != b"\x55\xaa":
        raise FatFormatError("FAT boot sector signature is missing")

    bytes_per_sector = _u16(boot, 11)
    if bytes_per_sector not in (512, 1024, 2048, 4096):
        raise FatFormatError(
            f"unsupported FAT bytes-per-sector value: {bytes_per_sector}"
        )

    sectors_per_cluster = boot[13]
    if (
        sectors_per_cluster == 0
        or sectors_per_cluster & (sectors_per_cluster - 1) != 0
        or sectors_per_cluster > 128
    ):
        raise FatFormatError(
            f"invalid FAT sectors-per-cluster value: {sectors_per_cluster}"
        )
    cluster_size = bytes_per_sector * sectors_per_cluster
    if cluster_size > _MAX_CLUSTER_BYTES:
        raise FatFormatError(f"FAT cluster size is above 32 KiB: {cluster_size}")

    reserved_sectors = _u16(boot, 14)
    if reserved_sectors == 0:
        raise FatFormatError("FAT reserved-sector count is zero")
    fat_count = boot[16]
    if fat_count == 0 or fat_count > 2:
        raise FatFormatError(f"invalid FAT copy count: {fat_count}")
    root_entry_count = _u16(boot, 17)
    total16 = _u16(boot, 19)
    media = boot[21]
    if media != 0xF0 and media < 0xF8:
        raise FatFormatError(f"invalid FAT media descriptor: 0x{media:02x}")
    fat16 = _u16(boot, 22)
    total32 = _u32(boot, 32)
    fat32 = _u32(boot, 36)

    if fat16 == 0 and fat32 == 0:
        raise FatFormatError("FAT size is zero")
    if fat16 != 0 and fat32 != 0:
        raise FatFormatError("both FAT size fields are non-zero")
    layout_fat32 = fat16 == 0
    fat_size_sectors = fat32 if layout_fat32 else fat16
    if fat_size_sectors == 0:
        raise FatFormatError("FAT size is zero")

    if total16 == 0 and total32 == 0:
        raise FatFormatError("FAT total-sector count is zero")
    if total16 != 0 and total32 != 0:
        raise FatFormatError("both FAT total-sector fields are non-zero")
    if layout_fat32 and total16 != 0:
        raise FatFormatError("FAT32 volume has a non-zero 16-bit total-sector field")
    total_sectors = total16 if total16 != 0 else total32

    if layout_fat32:
        if root_entry_count != 0:
            raise FatFormatError("FAT32 volume has a fixed root-entry count")
        root_dir_sectors = 0
    else:
        if root_entry_count == 0:
            raise FatFormatError("FAT12/16 volume has no root-directory entries")
        root_dir_sectors = (root_entry_count * 32 + bytes_per_sector - 1) // bytes_per_sector

    metadata_sectors = (
        reserved_sectors + fat_count * fat_size_sectors + root_dir_sectors
    )
    if metadata_sectors >= total_sectors:
        raise FatFormatError("FAT data region is empty")

    data_sectors = total_sectors - metadata_sectors
    cluster_count = data_sectors // sectors_per_cluster
    if cluster_count == 0:
        raise FatFormatError("FAT volume has no data clusters")

    if cluster_count <= _FAT12_MAX_CLUSTERS:
        fat_type = 12
    elif cluster_count <= _FAT16_MAX_CLUSTERS:
        fat_type = 16
    else:
        fat_type = 32

    if layout_fat32 and fat_type != 32:
        raise FatFormatError(
            f"FAT32 layout calculated as FAT{fat_type} ({cluster_count} clusters)"
        )
    if not layout_fat32 and fat_type == 32:
        raise FatFormatError(
            f"FAT12/16 layout calculated as FAT32 ({cluster_count} clusters)"
        )
    if fat_type == 32 and cluster_count > _FAT32_MAX_CLUSTERS:
        raise FatFormatError("FAT32 cluster count is too large")

    fat_bytes = fat_size_sectors * bytes_per_sector
    if fat_type == 12:
        capacity_entries = (fat_bytes * 2) // 3
    elif fat_type == 16:
        capacity_entries = fat_bytes // 2
    else:
        capacity_entries = fat_bytes // 4
    required_entries = cluster_count + 2
    if capacity_entries < required_entries:
        raise FatFormatError(
            f"FAT table holds {capacity_entries} entries, needs {required_entries}"
        )

    total_bytes = total_sectors * bytes_per_sector
    if total_bytes > extent_bytes:
        raise FatBoundsError(
            f"FAT volume declares {total_bytes} bytes, extent has {extent_bytes}"
        )

    if fat_type == 32:
        root_cluster = _u32(boot, 44)
        if root_cluster < 2 or root_cluster > cluster_count + 1:
            raise FatFormatError(f"invalid FAT32 root cluster: {root_cluster}")
    else:
        root_cluster = 0

    return _Geometry(
        bytes_per_sector=bytes_per_sector,
        sectors_per_cluster=sectors_per_cluster,
        reserved_sectors=reserved_sectors,
        fat_count=fat_count,
        root_entry_count=root_entry_count,
        fat_size_sectors=fat_size_sectors,
        total_sectors=total_sectors,
        fat_type=fat_type,
        root_dir_sectors=root_dir_sectors,
        metadata_sectors=metadata_sectors,
        cluster_count=cluster_count,
        root_cluster=root_cluster,
    )


def _try_volume(
    reader: _Reader,
    offset: int,
    extent_bytes: int,
    partition_index: int,
    partition_kind: str,
    label: str,
) -> FatVolume | None:
    if extent_bytes < 512:
        return None
    try:
        boot = reader.read(offset, 512)
    except FatBoundsError:
        if offset == 0 and partition_kind == "raw":
            raise
        raise FatBoundsError(
            f"{partition_kind} partition {partition_index} starts outside the image"
        )
    try:
        geometry = _parse_fat_geometry(boot, extent_bytes)
    except FatFormatError:
        return None
    return FatVolume(
        offset=offset,
        length=geometry.total_sectors * geometry.bytes_per_sector,
        fat_type=geometry.fat_type,
        bytes_per_sector=geometry.bytes_per_sector,
        sectors_per_cluster=geometry.sectors_per_cluster,
        total_sectors=geometry.total_sectors,
        cluster_count=geometry.cluster_count,
        root_cluster=geometry.root_cluster,
        partition_index=partition_index,
        partition_kind=partition_kind,
        label=label,
        _geometry=geometry,
    )


def _find_gpt_volumes(reader: _Reader, file_size: int) -> list[FatVolume]:
    if file_size < 1024:
        raise FatBoundsError("GPT image is shorter than two 512-byte sectors")
    if reader.read(512, 8) != b"EFI PART":
        raise FatFormatError("protective MBR has no GPT header signature")
    header = reader.read(512, 92)
    header_size = _u32(header, 12)
    if header_size < 92 or header_size > 512:
        raise FatFormatError(f"invalid GPT header size: {header_size}")
    if file_size < 512 + header_size:
        raise FatBoundsError("GPT header is truncated")
    header = reader.read(512, header_size)
    entries_lba = _u64(header, 72)
    entry_count = _u32(header, 80)
    entry_size = _u32(header, 84)
    if entry_count == 0 or entry_count > _MAX_PARTITION_ENTRIES:
        raise FatFormatError(f"invalid GPT partition entry count: {entry_count}")
    if entry_size < 128 or entry_size > _MAX_ENTRY_SIZE:
        raise FatFormatError(f"invalid GPT partition entry size: {entry_size}")
    entries_bytes = entry_count * entry_size
    if entries_bytes > _MAX_PARTITION_ENTRIES_BYTES:
        raise FatBoundsError("GPT partition entry table is too large")
    entries_offset = entries_lba * 512
    if entries_offset > file_size or entries_bytes > file_size - entries_offset:
        raise FatBoundsError("GPT partition entry table leaves the image")
    entries = reader.read(entries_offset, entries_bytes)
    disk_sectors = file_size // 512

    volumes: list[FatVolume] = []
    for index in range(entry_count):
        entry = entries[index * entry_size : (index + 1) * entry_size]
        if entry[:16] == b"\x00" * 16:
            continue
        first_lba = _u64(entry, 32)
        last_lba = _u64(entry, 40)
        if first_lba > last_lba:
            raise FatFormatError(
                f"GPT partition {index} has reversed LBA bounds"
            )
        if first_lba < 2 or last_lba >= disk_sectors:
            raise FatBoundsError(
                f"GPT partition {index} leaves the {disk_sectors}-sector image"
            )
        label = entry[56:128].decode("utf-16le", errors="replace").split("\x00", 1)[0]
        start = first_lba * 512
        extent = (last_lba - first_lba + 1) * 512
        volume = _try_volume(reader, start, extent, index, "gpt", label)
        if volume is not None:
            volumes.append(volume)
    return volumes


def _find_mbr_volumes(
    reader: _Reader, file_size: int, sector0: bytes
) -> list[FatVolume]:
    fat_mbr_types = {0x01, 0x04, 0x06, 0x0B, 0x0C, 0x0E}
    volumes: list[FatVolume] = []
    for index in range(4):
        entry_offset = 446 + index * 16
        partition_type = sector0[entry_offset + 4]
        first_lba = _u32(sector0, entry_offset + 8)
        sector_count = _u32(sector0, entry_offset + 12)
        if partition_type == 0 or sector_count == 0:
            continue
        if partition_type not in fat_mbr_types:
            continue
        start = first_lba * 512
        length = sector_count * 512
        if start > file_size or length > file_size - start:
            raise FatBoundsError(
                f"MBR partition {index} leaves the {file_size}-byte image"
            )
        volume = _try_volume(reader, start, length, index, "mbr", "")
        if volume is not None:
            volumes.append(volume)
    return volumes


def find_volumes(image_path: str | os.PathLike[str]) -> list[FatVolume]:
    """Return all validated FAT volumes in a raw, MBR or GPT disk image."""

    path = Path(image_path)
    file_size = path.stat().st_size
    if file_size < 512:
        return []
    with path.open("rb") as stream:
        reader = _Reader(stream, file_size)
        raw = _try_volume(reader, 0, file_size, 0, "raw", "")
        if raw is not None:
            return [raw]

        sector0 = reader.read(0, 512)
        if sector0[510:512] != b"\x55\xaa":
            return []

        has_protective = any(
            sector0[446 + index * 16 + 4] == 0xEE for index in range(4)
        )
        has_gpt_header = file_size >= 1024 and reader.read(512, 8) == b"EFI PART"
        if has_protective or has_gpt_header:
            if has_protective and not has_gpt_header:
                raise FatFormatError("protective MBR has no GPT header at LBA 1")
            return _find_gpt_volumes(reader, file_size)
        return _find_mbr_volumes(reader, file_size, sector0)


def _is_eoc(geometry: _Geometry, value: int) -> bool:
    if geometry.fat_type == 12:
        return value >= 0xFF8
    if geometry.fat_type == 16:
        return value >= 0xFFF8
    return value & 0x0FFF_FFFF >= 0x0FFF_FFF8


def _is_bad(geometry: _Geometry, value: int) -> bool:
    if geometry.fat_type == 12:
        return value == 0xFF7
    if geometry.fat_type == 16:
        return value == 0xFFF7
    return value & 0x0FFF_FFFF == 0x0FFF_FFF7


def _read_fat_entry(
    reader: _Reader, volume: FatVolume, cluster: int
) -> int:
    geometry = volume._geometry
    max_cluster = volume.cluster_count + 1
    if cluster < 2 or cluster > max_cluster:
        raise FatFormatError(f"FAT cluster {cluster} is outside the volume")
    fat_start = volume.offset + geometry.reserved_sectors * geometry.bytes_per_sector
    fat_bytes = geometry.fat_size_sectors * geometry.bytes_per_sector
    if geometry.fat_type == 12:
        byte_offset = cluster + cluster // 2
        if byte_offset + 2 > fat_bytes:
            raise FatBoundsError("FAT12 entry leaves the FAT table")
        raw = reader.read(fat_start + byte_offset, 2)
        value = int.from_bytes(raw, "little")
        return (value >> 4) & 0xFFF if cluster & 1 else value & 0xFFF
    if geometry.fat_type == 16:
        byte_offset = cluster * 2
        if byte_offset + 2 > fat_bytes:
            raise FatBoundsError("FAT16 entry leaves the FAT table")
        return _u16(reader.read(fat_start + byte_offset, 2), 0)
    byte_offset = cluster * 4
    if byte_offset + 4 > fat_bytes:
        raise FatBoundsError("FAT32 entry leaves the FAT table")
    return _u32(reader.read(fat_start + byte_offset, 4), 0) & 0x0FFF_FFFF


def _cluster_offset(volume: FatVolume, cluster: int) -> int:
    geometry = volume._geometry
    max_cluster = volume.cluster_count + 1
    if cluster < 2 or cluster > max_cluster:
        raise FatFormatError(f"FAT cluster {cluster} is outside the volume")
    data_start = (
        volume.offset + geometry.metadata_sectors * geometry.bytes_per_sector
    )
    offset = data_start + (cluster - 2) * geometry.cluster_size
    if offset + geometry.cluster_size > volume.offset + volume.length:
        raise FatBoundsError(f"FAT cluster {cluster} leaves the volume")
    return offset


def _iter_cluster_chain(
    reader: _Reader, volume: FatVolume, start_cluster: int
) -> Iterator[int]:
    geometry = volume._geometry
    max_cluster = volume.cluster_count + 1
    if start_cluster < 2 or start_cluster > max_cluster:
        raise FatFormatError(f"invalid FAT chain start cluster: {start_cluster}")
    seen: set[int] = set()
    cluster = start_cluster
    while True:
        if cluster in seen:
            raise FatFormatError(f"FAT cluster chain cycle at cluster {cluster}")
        if len(seen) >= volume.cluster_count:
            raise FatFormatError("FAT cluster chain exceeds the volume")
        seen.add(cluster)
        yield cluster
        value = _read_fat_entry(reader, volume, cluster)
        masked = value & 0x0FFF_FFFF if geometry.fat_type == 32 else value
        if _is_eoc(geometry, masked):
            return
        if masked == 0 or _is_bad(geometry, masked) or masked < 2 or masked > max_cluster:
            raise FatFormatError(
                f"invalid FAT chain entry 0x{masked:x} after cluster {cluster}"
            )
        cluster = masked


def _root_slots(reader: _Reader, volume: FatVolume) -> Iterator[bytes]:
    geometry = volume._geometry
    if geometry.fat_type == 32:
        for cluster in _iter_cluster_chain(reader, volume, geometry.root_cluster):
            data = reader.read(_cluster_offset(volume, cluster), geometry.cluster_size)
            for offset in range(0, len(data), 32):
                yield data[offset : offset + 32]
        return
    root_start = (
        volume.offset
        + (
            geometry.reserved_sectors
            + geometry.fat_count * geometry.fat_size_sectors
        )
        * geometry.bytes_per_sector
    )
    root_bytes = geometry.root_entry_count * 32
    root_end = root_start + geometry.root_dir_sectors * geometry.bytes_per_sector
    if root_start > volume.offset + volume.length or root_end > volume.offset + volume.length:
        raise FatBoundsError("FAT root directory leaves the volume")
    data = reader.read(root_start, root_bytes)
    for offset in range(0, len(data), 32):
        yield data[offset : offset + 32]


def _directory_slots(
    reader: _Reader, volume: FatVolume, first_cluster: int
) -> Iterator[bytes]:
    geometry = volume._geometry
    for cluster in _iter_cluster_chain(reader, volume, first_cluster):
        data = reader.read(_cluster_offset(volume, cluster), geometry.cluster_size)
        for offset in range(0, len(data), 32):
            yield data[offset : offset + 32]


def _lfn_checksum(short_name: bytes) -> int:
    checksum = 0
    for byte in short_name:
        checksum = (((checksum & 1) << 7) | (checksum >> 1)) + byte
        checksum &= 0xFF
    return checksum


def _lfn_units(entry: bytes) -> list[int]:
    offsets = (1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30)
    return [int.from_bytes(entry[offset : offset + 2], "little") for offset in offsets]


def _decode_short_name(short: bytes, case_flags: int) -> str:
    if len(short) != 11:
        return ""
    raw = bytearray(short)
    if raw[0] == 0x05:
        raw[0] = 0xE5
    base = bytes(raw[:8]).rstrip(b" ")
    ext = bytes(raw[8:11]).rstrip(b" ")
    base_text = base.decode("latin-1")
    ext_text = ext.decode("latin-1")
    if case_flags & 0x08:
        base_text = base_text.lower()
    if case_flags & 0x10:
        ext_text = ext_text.lower()
    return f"{base_text}.{ext_text}" if ext_text else base_text


def _valid_entry_name(name: str) -> bool:
    if not name or len(name.encode("utf-8", errors="replace")) > _MAX_NAME_BYTES:
        return False
    if name in (".", ".."):
        return False
    if any(ord(character) < 0x20 for character in name):
        return False
    if any(character in name for character in "/\\\x00"):
        return False
    return True


def _parse_directory_entries(slots: Iterator[bytes]) -> Iterator[_DirEntry]:
    lfn_units: dict[int, list[int]] = {}
    lfn_total = 0
    lfn_expected = 0
    lfn_checksum = 0
    lfn_valid = False
    count = 0

    def reset_lfn() -> None:
        nonlocal lfn_units, lfn_total, lfn_expected, lfn_checksum, lfn_valid
        lfn_units = {}
        lfn_total = 0
        lfn_expected = 0
        lfn_checksum = 0
        lfn_valid = False

    for slot in slots:
        count += 1
        if count > _MAX_DIRECTORY_ENTRIES:
            raise FatFormatError("FAT directory has too many entries")
        first = slot[0]
        if first == 0x00:
            break
        if first == 0xE5:
            reset_lfn()
            continue
        attr = slot[11]
        if attr & 0x3F == _ATTR_LFN:
            raw_ordinal = first
            ordinal = raw_ordinal & 0x1F
            if ordinal == 0 or ordinal > _LFN_MAX_SEQUENCE:
                reset_lfn()
                continue
            if raw_ordinal & _LFN_LAST:
                lfn_units = {}
                lfn_total = ordinal
                lfn_expected = ordinal
                lfn_checksum = slot[13]
                lfn_valid = True
            if (
                not lfn_valid
                or ordinal != lfn_expected
                or slot[12] != 0
                or _u16(slot, 26) != 0
                or slot[13] != lfn_checksum
            ):
                reset_lfn()
                continue
            lfn_units[ordinal] = _lfn_units(slot)
            lfn_expected -= 1
            continue

        short_name = slot[:11]
        long_name = None
        if lfn_valid and lfn_expected == 0 and lfn_checksum == _lfn_checksum(short_name):
            units: list[int] = []
            for ordinal in range(1, lfn_total + 1):
                units.extend(lfn_units.get(ordinal, []))
            end = len(units)
            for index, unit in enumerate(units):
                if unit in (0x0000, 0xFFFF):
                    end = index
                    break
            try:
                candidate = bytes().join(
                    unit.to_bytes(2, "little") for unit in units[:end]
                ).decode("utf-16le", errors="strict")
            except UnicodeDecodeError:
                candidate = ""
            if _valid_entry_name(candidate):
                long_name = candidate
        reset_lfn()

        if attr & _ATTR_VOLUME_ID:
            continue
        name = long_name if long_name is not None else _decode_short_name(short_name, slot[12])
        if not _valid_entry_name(name):
            continue
        first_cluster = (_u16(slot, 20) << 16) | _u16(slot, 26)
        size = _u32(slot, 28)
        yield _DirEntry(
            name=name,
            is_directory=bool(attr & _ATTR_DIRECTORY),
            first_cluster=first_cluster,
            size=size,
        )


def _entries_for(
    reader: _Reader, volume: FatVolume, directory: _DirEntry | None
) -> Iterator[_DirEntry]:
    if directory is None:
        slots = _root_slots(reader, volume)
    else:
        if not directory.is_directory:
            raise FatFormatError(f"{directory.name} is not a directory")
        if directory.first_cluster == 0:
            return
        slots = _directory_slots(reader, volume, directory.first_cluster)
    yield from _parse_directory_entries(slots)


def _read_file_entry(
    reader: _Reader, volume: FatVolume, entry: _DirEntry, max_file_bytes: int
) -> bytes:
    if entry.is_directory:
        raise FatFormatError(f"{entry.name} is a directory")
    size = entry.size
    if size > max_file_bytes:
        raise FatBoundsError(
            f"{entry.name} is {size} bytes, above the {max_file_bytes}-byte limit"
        )
    if size == 0:
        return b""
    if entry.first_cluster < 2 or entry.first_cluster > volume.cluster_count + 1:
        raise FatFormatError(f"{entry.name} has an invalid first cluster")
    geometry = volume._geometry
    cluster_size = geometry.cluster_size
    remaining = size
    cluster = entry.first_cluster
    seen: set[int] = set()
    chunks: list[bytes] = []
    while remaining > 0:
        if cluster in seen:
            raise FatFormatError(f"FAT file chain cycle at cluster {cluster}")
        if len(seen) >= volume.cluster_count:
            raise FatFormatError(f"FAT file chain for {entry.name} is too long")
        seen.add(cluster)
        offset = _cluster_offset(volume, cluster)
        take = min(remaining, cluster_size)
        chunks.append(reader.read(offset, take))
        remaining -= take
        if remaining > 0:
            value = _read_fat_entry(reader, volume, cluster)
            masked = value & 0x0FFF_FFFF if geometry.fat_type == 32 else value
            if _is_eoc(geometry, masked):
                raise FatFormatError(
                    f"{entry.name} ends after {size - remaining} of {size} bytes"
                )
            if (
                masked == 0
                or _is_bad(geometry, masked)
                or masked < 2
                or masked > volume.cluster_count + 1
            ):
                raise FatFormatError(
                    f"{entry.name} has invalid chain entry 0x{masked:x}"
                )
            cluster = masked
    return b"".join(chunks)


def _split_path(path: str) -> list[str]:
    if not isinstance(path, str) or not path.startswith("/"):
        raise FatFormatError(f"FAT path must be absolute: {path!r}")
    if path == "/":
        return []
    parts = path[1:].split("/")
    for part in parts:
        if not part or part in (".", "..") or "\\" in part or "\x00" in part:
            raise FatFormatError(f"invalid FAT path: {path!r}")
    return parts


def _lookup(
    reader: _Reader, volume: FatVolume, path: str
) -> _DirEntry | None:
    parts = _split_path(path)
    if not parts:
        return None
    directory: _DirEntry | None = None
    for index, part in enumerate(parts):
        wanted = part.casefold()
        match = None
        for entry in _entries_for(reader, volume, directory):
            if entry.name.casefold() == wanted:
                match = entry
                break
        if match is None:
            raise FatNotFoundError(f"FAT path not found: {path}")
        if index == len(parts) - 1:
            return match
        if not match.is_directory:
            raise FatNotFoundError(f"FAT path component is not a directory: {path}")
        directory = match
    return None


def list_files(
    image_path: str | os.PathLike[str],
    volume: FatVolume,
) -> list[str]:
    """List all regular file paths in one volume, sorted lexicographically."""

    path = Path(image_path)
    file_size = path.stat().st_size
    if volume.offset + volume.length > file_size:
        raise FatBoundsError("volume exceeds the image size")
    results: list[str] = []
    visited_directories: set[int] = set()
    with path.open("rb") as stream:
        reader = _Reader(stream, file_size)

        def walk(directory: _DirEntry | None, prefix: str, depth: int) -> None:
            if depth > _MAX_PATH_DEPTH:
                raise FatFormatError("FAT directory depth exceeds the limit")
            if directory is not None:
                key = directory.first_cluster
                if key != 0:
                    if key in visited_directories:
                        raise FatFormatError(
                            f"FAT directory loop at cluster {key}"
                        )
                    visited_directories.add(key)
            for entry in _entries_for(reader, volume, directory):
                child = f"{prefix}/{entry.name}"
                if entry.is_directory:
                    walk(entry, child, depth + 1)
                else:
                    results.append(child)

        walk(None, "", 0)
    return sorted(results)


def read_file(
    image_path: str | os.PathLike[str],
    volume: FatVolume,
    path: str,
    *,
    max_file_bytes: int = MAX_FILE_BYTES,
) -> bytes:
    """Read one regular file by absolute FAT path."""

    image = Path(image_path)
    file_size = image.stat().st_size
    if volume.offset + volume.length > file_size:
        raise FatBoundsError("volume exceeds the image size")
    with image.open("rb") as stream:
        reader = _Reader(stream, file_size)
        entry = _lookup(reader, volume, path)
        if entry is None:
            raise FatNotFoundError(f"FAT path is the volume root: {path}")
        return _read_file_entry(reader, volume, entry, max_file_bytes)


def _approved_component(name: str) -> str | None:
    lowered = name.casefold()
    for approved in APPROVED_RUNTIME_LOG_COMPONENTS:
        if approved.casefold() == lowered:
            return approved
    return None


def _extract_with_sources(
    image_path: str | os.PathLike[str],
    partition_index: int | None,
    max_file_bytes: int,
    max_total_bytes: int,
) -> tuple[dict[str, bytes], dict[str, FatVolume]]:
    image = Path(image_path)
    file_size = image.stat().st_size
    volumes = find_volumes(image)
    if partition_index is not None:
        volumes = [volume for volume in volumes if volume.partition_index == partition_index]
    extracted: dict[str, bytes] = {}
    sources: dict[str, FatVolume] = {}
    total_bytes = 0
    with image.open("rb") as stream:
        reader = _Reader(stream, file_size)
        for volume in volumes:
            try:
                base = _lookup(reader, volume, "/system/runtime-logs")
            except FatNotFoundError:
                continue
            if base is None or not base.is_directory:
                continue
            for component_entry in _entries_for(reader, volume, base):
                if not component_entry.is_directory:
                    continue
                component = _approved_component(component_entry.name)
                if component is None:
                    continue
                for entry in _entries_for(reader, volume, component_entry):
                    if entry.is_directory:
                        continue
                    if not _LOG_FILE_PATTERN.fullmatch(entry.name):
                        continue
                    relative = f"{component}/{entry.name}"
                    if relative in extracted:
                        # Deterministic first-volume/first-entry wins when two
                        # volumes carry the same relative log path.
                        continue
                    data = _read_file_entry(reader, volume, entry, max_file_bytes)
                    total_bytes += len(data)
                    if total_bytes > max_total_bytes:
                        raise FatBoundsError(
                            f"runtime logs exceed the {max_total_bytes}-byte total limit"
                        )
                    extracted[relative] = data
                    sources[relative] = volume
    return extracted, sources


def extract_runtime_logs(
    image_path: str | os.PathLike[str],
    partition_index: int | None = None,
    *,
    max_file_bytes: int = MAX_RUNTIME_LOG_FILE_BYTES,
    max_total_bytes: int = MAX_RUNTIME_LOG_TOTAL_BYTES,
) -> dict[str, bytes]:
    """Return ``{component/filename: bytes}`` for live runtime logs.

    Only approved component directories and files named ``runtime.log`` or
    ``runtime.log.<digits>`` are returned. Missing volumes or a missing
    ``/system/runtime-logs`` tree yields an empty mapping without raising.
    Structural corruption raises a :class:`FatImageError`.
    """

    extracted, _ = _extract_with_sources(
        image_path, partition_index, max_file_bytes, max_total_bytes
    )
    return extracted


def _verify_component_target(mirror_root: Path, component: str) -> Path:
    component_dir = mirror_root / component
    if component_dir.is_symlink():
        raise RuntimeLogMirrorError(
            f"refusing to use symlinked runtime-logs component directory: {component}"
        )
    if component_dir.exists() and not component_dir.is_dir():
        raise RuntimeLogMirrorError(
            f"runtime-logs component path is not a directory: {component}"
        )
    return component_dir


def mirror_runtime_logs(
    image_path: str | os.PathLike[str],
    repo_root: str | os.PathLike[str],
    partition_index: int | None = None,
    *,
    max_file_bytes: int = MAX_RUNTIME_LOG_FILE_BYTES,
    max_total_bytes: int = MAX_RUNTIME_LOG_TOTAL_BYTES,
) -> dict:
    """Mirror live runtime logs from a FAT image into ``repo_root/runtime-logs``.

    The mirror is byte-exact. Only approved component directories and
    ``runtime.log`` / ``runtime.log.<digits>`` files are written. Stale mirrored
    log files are removed only from approved component directories and only if
    their names match that log pattern; README.md, .gitignore and every
    non-log file are left untouched. An image with no runtime logs returns an
    empty manifest and does not modify the existing mirror.
    """

    image = Path(image_path)
    root = Path(repo_root)
    extracted, sources = _extract_with_sources(
        image_path, partition_index, max_file_bytes, max_total_bytes
    )

    for relative in extracted:
        if "/" not in relative:
            raise RuntimeLogMirrorError(f"invalid mirrored log key: {relative}")
        component, name = relative.split("/", 1)
        if component not in APPROVED_RUNTIME_LOG_COMPONENTS:
            raise RuntimeLogMirrorError(f"unapproved runtime-log component: {component}")
        if not _LOG_FILE_PATTERN.fullmatch(name) or "/" in name or "\\" in name:
            raise RuntimeLogMirrorError(f"unapproved runtime-log file name: {name}")

    source_volumes: list[dict] = []
    seen_volume_offsets: set[int] = set()
    for volume in sources.values():
        if volume.offset not in seen_volume_offsets:
            seen_volume_offsets.add(volume.offset)
            source_volumes.append(volume.to_dict())

    if not extracted:
        return {
            "image": str(image),
            "files": [],
            "written": [],
            "removed": [],
            "volumes": source_volumes,
        }

    mirror_root = root / RUNTIME_LOG_DIRECTORY
    if mirror_root.is_symlink():
        raise RuntimeLogMirrorError("refusing to use a symlinked runtime-logs tree")
    if mirror_root.exists() and not mirror_root.is_dir():
        raise RuntimeLogMirrorError("runtime-logs path is not a directory")
    mirror_root.mkdir(parents=True, exist_ok=True)

    target_keys = set(extracted)
    removed: list[str] = []
    for component in sorted(APPROVED_RUNTIME_LOG_COMPONENTS):
        component_dir = _verify_component_target(mirror_root, component)
        if not component_dir.is_dir():
            continue
        with os.scandir(component_dir) as entries:
            for directory_entry in sorted(entries, key=lambda item: item.name):
                if not _LOG_FILE_PATTERN.fullmatch(directory_entry.name):
                    continue
                key = f"{component}/{directory_entry.name}"
                if key in target_keys:
                    continue
                if directory_entry.is_symlink():
                    raise RuntimeLogMirrorError(
                        f"refusing to remove symlinked log path: {key}"
                    )
                if not directory_entry.is_file(follow_symlinks=False):
                    continue
                Path(directory_entry.path).unlink()
                removed.append(key)

    files_manifest: list[dict] = []
    written: list[str] = []
    for relative in sorted(extracted):
        component, name = relative.split("/", 1)
        data = extracted[relative]
        component_dir = _verify_component_target(mirror_root, component)
        component_dir.mkdir(parents=True, exist_ok=True)
        if component_dir.is_symlink():
            # Re-check after creation in case of a concurrent replacement.
            raise RuntimeLogMirrorError(
                f"refusing to write through symlinked component directory: {component}"
            )
        destination = component_dir / name
        if destination.is_symlink():
            raise RuntimeLogMirrorError(
                f"refusing to overwrite symlinked runtime log: {relative}"
            )
        if destination.exists() and not destination.is_file():
            raise RuntimeLogMirrorError(
                f"runtime log destination is not a regular file: {relative}"
            )
        destination.write_bytes(data)
        repo_relative = f"{RUNTIME_LOG_DIRECTORY}/{relative}"
        written.append(repo_relative)
        volume = sources[relative]
        files_manifest.append(
            {
                "component": component,
                "name": name,
                "relative_path": relative,
                "repo_path": repo_relative,
                "bytes": len(data),
                "sha256": hashlib.sha256(data).hexdigest(),
                "partition_index": volume.partition_index,
                "partition_kind": volume.partition_kind,
                "volume_offset": volume.offset,
            }
        )

    return {
        "image": str(image),
        "files": files_manifest,
        "written": written,
        "removed": [f"{RUNTIME_LOG_DIRECTORY}/{key}" for key in sorted(removed)],
        "volumes": source_volumes,
    }


__all__ = [
    "APPROVED_RUNTIME_LOG_COMPONENTS",
    "FatBoundsError",
    "FatFormatError",
    "FatImageError",
    "FatNotFoundError",
    "FatVolume",
    "MAX_FILE_BYTES",
    "MAX_RUNTIME_LOG_FILE_BYTES",
    "MAX_RUNTIME_LOG_TOTAL_BYTES",
    "RUNTIME_LOG_DIRECTORY",
    "RuntimeLogMirrorError",
    "extract_runtime_logs",
    "find_volumes",
    "list_files",
    "mirror_runtime_logs",
    "read_file",
]
