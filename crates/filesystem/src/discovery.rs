//! Host-testable partition discovery and signature classification.
//!
//! Signature detection is an untrusted hint. It never grants mount
//! permission and never reads or writes filesystem metadata. The state bits
//! and refusal codes below match the storage protocol values; the storage
//! service asserts that match at compile time.

use crate::format_registry::{self, FormatId};

/// Partition state bit: the GPT entry was discovered and validated.
pub const PARTITION_DISCOVERED: u32 = 1 << 0;
/// Partition state bit: the GPT partition table entry passed validation.
pub const PARTITION_TABLE_VALIDATED: u32 = 1 << 1;
/// Partition state bit: a known filesystem signature was detected.
pub const PARTITION_SIGNATURE_DETECTED: u32 = 1 << 2;
/// Partition state bit: the signature maps to a known format entry.
pub const PARTITION_FORMAT_RECOGNIZED: u32 = 1 << 3;
/// Partition state bit: the recognized format is enabled at runtime.
pub const PARTITION_FORMAT_SUPPORTED: u32 = 1 << 4;
/// Partition state bit: primary filesystem metadata parsed and validated.
pub const PARTITION_METADATA_VALIDATED: u32 = 1 << 5;
/// Partition state bit: a mount grant exists for this volume.
pub const PARTITION_MOUNT_PERMITTED: u32 = 1 << 6;
/// Partition state bit: the volume is currently mounted read-only.
pub const PARTITION_MOUNTED_RO: u32 = 1 << 7;
/// Partition state bit: the volume is currently mounted read/write.
pub const PARTITION_MOUNTED_RW: u32 = 1 << 8;
/// Partition state bit: mount or metadata validation failed.
pub const PARTITION_MOUNT_FAILED: u32 = 1 << 9;
/// Partition state bit: mount was refused by policy or a table limit.
pub const PARTITION_MOUNT_REFUSED: u32 = 1 << 10;
/// Partition state bit: another partition already uses the derived identity.
pub const PARTITION_DUPLICATE_ID: u32 = 1 << 11;
/// Partition state bit: the recognized format exists but is disabled.
pub const PARTITION_FORMAT_DISABLED: u32 = 1 << 12;

/// Refusal code: no refusal.
pub const REFUSAL_NONE: u32 = 0;
/// Refusal code: damaged metadata.
pub const REFUSAL_DAMAGED: u32 = 8;
/// Refusal code: known but disabled format.
pub const REFUSAL_UNSUPPORTED_FORMAT: u32 = 9;
/// Refusal code: unrecognized format.
pub const REFUSAL_UNRECOGNIZED: u32 = 10;
/// Refusal code: volume unmounted.
pub const REFUSAL_UNMOUNTED: u32 = 13;
/// Refusal code: metadata validation or mount failed.
pub const REFUSAL_MOUNT_FAILED: u32 = 14;
/// Refusal code: another partition uses the same derived identity.
pub const REFUSAL_DUPLICATE_ID: u32 = 15;
/// Refusal code: no free volume slot remains.
pub const REFUSAL_SLOT_LIMIT: u32 = 16;

/// Value of `volume_index` when no mount slot exists.
pub const VOLUME_INDEX_NONE: u32 = 0xffff_ffff;

/// Maximum non-slot partitions appended to opcode 22's five-entry reply.
pub const MAX_APPENDED_PARTITIONS: usize = 5;

/// Detects an untrusted filesystem signature hint in a bounded partition
/// prefix.
///
/// exFAT and NTFS use their 8-byte OEM identifiers at offset 3. FAT12 and
/// FAT16 use `BS_FilSysType` at offset 54 (`0x36`) and FAT32 uses offset 82
/// (`0x52`). ext2/3/4 and XFS signatures are checked at their fixed
/// superblock offsets. Returns a [`FormatId`] protocol code or zero.
pub fn detect_signature(bytes: &[u8]) -> u32 {
    if bytes.len() >= 8 && &bytes[..8] == b"NOVAFS01" {
        return FormatId::NovaFs.code();
    }
    if bytes.len() >= 11 {
        if &bytes[3..11] == b"EXFAT   " {
            return FormatId::ExFat.code();
        }
        if &bytes[3..11] == b"NTFS    " {
            return FormatId::Ntfs.code();
        }
    }
    if bytes.len() >= 62 {
        if &bytes[54..62] == b"FAT12   " {
            return FormatId::Fat12.code();
        }
        if &bytes[54..62] == b"FAT16   " {
            return FormatId::Fat16.code();
        }
    }
    if bytes.len() >= 90 && &bytes[82..90] == b"FAT32   " {
        return FormatId::Fat32.code();
    }
    if bytes.len() >= 4 && &bytes[..4] == b"XFSB" {
        return FormatId::Xfs.code();
    }
    if bytes.len() >= 1082 && bytes[1080] == 0x53 && bytes[1081] == 0xEF {
        if bytes.len() >= 1128 {
            let compat = u32::from_le_bytes([bytes[1116], bytes[1117], bytes[1118], bytes[1119]]);
            let incompat = u32::from_le_bytes([bytes[1120], bytes[1121], bytes[1122], bytes[1123]]);
            let ro_compat =
                u32::from_le_bytes([bytes[1124], bytes[1125], bytes[1126], bytes[1127]]);
            if compat & 0x4 == 0 {
                return FormatId::Ext2.code();
            }
            if incompat & (0x40 | 0x80) != 0 || ro_compat & 0x8 != 0 {
                return FormatId::Ext4.code();
            }
            return FormatId::Ext3.code();
        }
        return FormatId::Ext4.code();
    }
    0
}

/// Discovery outcome for one validated GPT partition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PartitionOutcome {
    /// Discovery-derived stable 16-byte volume identifier, or zero.
    pub volume_id: [u8; 16],
    /// `PARTITION_*` state bits.
    pub state_bits: u32,
    /// Untrusted signature-detection hint, or zero.
    pub detected_fs: u32,
    /// Validated filesystem code, or zero before metadata validation.
    pub fs_type: u32,
    /// `REFUSAL_*` code.
    pub refusal: u32,
    /// Mount-slot index, or [`VOLUME_INDEX_NONE`].
    pub volume_index: u32,
}

impl PartitionOutcome {
    /// Empty placeholder used to initialize the fixed outcome array.
    pub const EMPTY: Self = Self {
        volume_id: [0; 16],
        state_bits: 0,
        detected_fs: 0,
        fs_type: 0,
        refusal: 0,
        volume_index: VOLUME_INDEX_NONE,
    };

    /// Starts one validated partition outcome.
    pub fn discovered() -> Self {
        Self {
            state_bits: PARTITION_DISCOVERED | PARTITION_TABLE_VALIDATED,
            ..Self::EMPTY
        }
    }

    /// Applies an untrusted signature hint and its recognition/support state.
    pub fn apply_signature(&mut self, detected: u32) {
        if detected == 0 {
            return;
        }
        self.state_bits |= PARTITION_SIGNATURE_DETECTED;
        self.detected_fs = detected;
        if let Some(id) = FormatId::from_code(detected)
            && id != FormatId::Unknown
        {
            self.state_bits |= PARTITION_FORMAT_RECOGNIZED;
            if format_registry::is_enabled_code(detected) {
                self.state_bits |= PARTITION_FORMAT_SUPPORTED;
            } else {
                self.state_bits |= PARTITION_FORMAT_DISABLED;
            }
        }
    }

    /// True when the signature maps to a known format entry.
    pub const fn is_recognized(&self) -> bool {
        self.state_bits & PARTITION_FORMAT_RECOGNIZED != 0
    }

    /// True when the recognized format exists but is disabled.
    pub const fn is_disabled(&self) -> bool {
        self.state_bits & PARTITION_FORMAT_DISABLED != 0
    }

    /// True when primary filesystem metadata parsed and validated.
    pub const fn is_validated(&self) -> bool {
        self.state_bits & PARTITION_METADATA_VALIDATED != 0
    }

    /// Records a recognized but disabled format. Does not mount or validate.
    pub fn mark_disabled_format(&mut self) {
        self.refusal = REFUSAL_UNSUPPORTED_FORMAT;
    }

    /// Records validated primary metadata for one enabled format.
    pub fn mark_metadata_validated(&mut self, fs_code: u32) {
        self.state_bits |= PARTITION_SIGNATURE_DETECTED
            | PARTITION_FORMAT_RECOGNIZED
            | PARTITION_FORMAT_SUPPORTED
            | PARTITION_METADATA_VALIDATED;
        self.detected_fs = fs_code;
        self.fs_type = fs_code;
    }

    /// Records a duplicate derived identity.
    pub fn mark_duplicate(&mut self) {
        self.state_bits |= PARTITION_DUPLICATE_ID;
        self.refusal = REFUSAL_DUPLICATE_ID;
    }

    /// Records that no volume slot remained for this validated partition.
    pub fn mark_slot_limit(&mut self) {
        self.state_bits |= PARTITION_MOUNT_REFUSED;
        self.refusal = REFUSAL_SLOT_LIMIT;
    }

    /// Records a metadata or mount failure for a recognized format.
    pub fn mark_mount_failed(&mut self) {
        self.state_bits |= PARTITION_MOUNT_FAILED;
        self.refusal = REFUSAL_MOUNT_FAILED;
    }

    /// Records corrupt metadata without marking validation or mount success.
    pub fn mark_damaged(&mut self) {
        self.state_bits |= PARTITION_MOUNT_FAILED;
        self.refusal = REFUSAL_DAMAGED;
    }

    /// Attaches a live mount slot and mount permission to this outcome.
    pub fn attach_mount(&mut self, volume_index: u32, fs_type: u32, refusal: u32) {
        self.volume_index = volume_index;
        self.fs_type = fs_type;
        self.state_bits |= PARTITION_MOUNT_PERMITTED;
        self.refusal = refusal;
    }

    /// Finalizes a non-slot outcome when no earlier refusal was recorded.
    pub fn finalize_unmounted(&mut self, read_ok: bool) {
        if self.refusal != REFUSAL_NONE || self.volume_index != VOLUME_INDEX_NONE {
            return;
        }
        if self.is_validated() || self.is_recognized() || !read_ok {
            self.mark_mount_failed();
        } else {
            self.refusal = REFUSAL_UNRECOGNIZED;
        }
    }

    /// Returns the format hint to mix into a fallback volume identity.
    pub const fn identity_hint(&self, detected: u32) -> u32 {
        if self.is_validated() || self.is_recognized() {
            detected
        } else {
            0
        }
    }

    /// Applies live mount state for opcode 23 enumeration.
    pub fn overlay_live_mount(&mut self, read_write: bool, refusal: u32) {
        self.state_bits |= PARTITION_MOUNT_PERMITTED;
        if read_write {
            self.state_bits |= PARTITION_MOUNTED_RW;
        } else {
            self.state_bits |= PARTITION_MOUNTED_RO;
        }
        self.refusal = refusal;
    }

    /// Applies unmounted tombstone state for opcode 23 enumeration.
    pub fn overlay_tombstone(&mut self) {
        self.state_bits &= !(PARTITION_MOUNTED_RO | PARTITION_MOUNTED_RW);
        self.refusal = REFUSAL_UNMOUNTED;
    }
}

/// Selects non-slot partition ordinals appended to opcode 22 in partition
/// order, up to the reply capacity.
pub fn appended_non_slot_indices(
    outcomes: &[PartitionOutcome],
    start_slot: usize,
    capacity: usize,
) -> ([usize; MAX_APPENDED_PARTITIONS], usize) {
    let mut indices = [0usize; MAX_APPENDED_PARTITIONS];
    let mut count = 0usize;
    let mut output = start_slot;
    for (position, outcome) in outcomes.iter().enumerate() {
        if output >= capacity || count >= MAX_APPENDED_PARTITIONS {
            break;
        }
        if outcome.volume_index != VOLUME_INDEX_NONE {
            continue;
        }
        indices[count] = position;
        count += 1;
        output += 1;
    }
    (indices, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boot_sector_with_type(type_offset: usize, label: &[u8; 8]) -> [u8; 512] {
        let mut sector = [0u8; 512];
        sector[0..3].copy_from_slice(&[0xEB, 0x3C, 0x90]);
        sector[3..11].copy_from_slice(b"mkfs.fat");
        // Minimal BPB fields shared by a valid FAT12/FAT16/FAT32 boot sector.
        sector[11..13].copy_from_slice(&512u16.to_le_bytes());
        sector[13] = 1;
        sector[14..16].copy_from_slice(&1u16.to_le_bytes());
        sector[16] = 2;
        sector[510] = 0x55;
        sector[511] = 0xAA;
        sector[type_offset..type_offset + 8].copy_from_slice(label);
        sector
    }

    #[test]
    fn detects_standard_fat12_fat16_and_fat32_type_labels() {
        let fat12 = boot_sector_with_type(54, b"FAT12   ");
        let fat16 = boot_sector_with_type(54, b"FAT16   ");
        let fat32 = boot_sector_with_type(82, b"FAT32   ");
        assert_eq!(detect_signature(&fat12), FormatId::Fat12.code());
        assert_eq!(detect_signature(&fat16), FormatId::Fat16.code());
        assert_eq!(detect_signature(&fat32), FormatId::Fat32.code());
    }

    #[test]
    fn rejects_oem_only_or_truncated_fat_labels_as_malformed() {
        // A FAT12 string in BS_OEMName (offset 3) is not a FAT12 signature.
        let mut malformed = boot_sector_with_type(54, b"FAT16   ");
        malformed[3..11].copy_from_slice(b"FAT12   ");
        assert_eq!(detect_signature(&malformed), FormatId::Fat16.code());

        let mut oem_only = [0u8; 512];
        oem_only[3..11].copy_from_slice(b"FAT12   ");
        assert_eq!(detect_signature(&oem_only), 0);

        let mut truncated = [0u8; 61];
        truncated[3..11].copy_from_slice(b"FAT12   ");
        assert_eq!(detect_signature(&truncated), 0);

        // Malformed/empty sectors do not match any signature.
        assert_eq!(detect_signature(&[0u8; 512]), 0);
        assert_eq!(detect_signature(&[0xFFu8; 512]), 0);
        assert_eq!(detect_signature(&[]), 0);
    }

    #[test]
    fn detects_disabled_foreign_formats_as_untrusted_hints() {
        let mut exfat = [0u8; 512];
        exfat[3..11].copy_from_slice(b"EXFAT   ");
        assert_eq!(detect_signature(&exfat), FormatId::ExFat.code());
        let mut ntfs = [0u8; 512];
        ntfs[3..11].copy_from_slice(b"NTFS    ");
        assert_eq!(detect_signature(&ntfs), FormatId::Ntfs.code());
        let mut ext = [0u8; 2048];
        ext[1080] = 0x53;
        ext[1081] = 0xEF;
        assert_eq!(detect_signature(&ext), FormatId::Ext2.code());
        ext[1116] = 0x04; // ext3 has the journal compat feature.
        assert_eq!(detect_signature(&ext), FormatId::Ext3.code());
        ext[1120] = 0x40; // extents incompat feature makes this ext4.
        assert_eq!(detect_signature(&ext), FormatId::Ext4.code());
        let mut xfs = [0u8; 512];
        xfs[0..4].copy_from_slice(b"XFSB");
        assert_eq!(detect_signature(&xfs), FormatId::Xfs.code());
        let mut nova = [0u8; 512];
        nova[0..8].copy_from_slice(b"NOVAFS01");
        assert_eq!(detect_signature(&nova), FormatId::NovaFs.code());
    }

    #[test]
    fn classifier_covers_every_partition_state() {
        // Unrecognized partition.
        let mut outcome = PartitionOutcome::discovered();
        outcome.apply_signature(0);
        outcome.finalize_unmounted(true);
        assert_eq!(
            outcome.state_bits,
            PARTITION_DISCOVERED | PARTITION_TABLE_VALIDATED
        );
        assert_eq!(outcome.refusal, REFUSAL_UNRECOGNIZED);
        assert_eq!(outcome.volume_index, VOLUME_INDEX_NONE);

        // Read failure on an unknown partition is a mount/probe failure.
        let mut read_failed = PartitionOutcome::discovered();
        read_failed.finalize_unmounted(false);
        assert_eq!(
            read_failed.state_bits,
            PARTITION_DISCOVERED | PARTITION_TABLE_VALIDATED | PARTITION_MOUNT_FAILED
        );
        assert_eq!(read_failed.refusal, REFUSAL_MOUNT_FAILED);

        // Disabled format: recognized, visible, never validated or mounted.
        let mut disabled = PartitionOutcome::discovered();
        disabled.apply_signature(FormatId::ExFat.code());
        assert!(disabled.is_recognized());
        assert!(disabled.is_disabled());
        disabled.mark_disabled_format();
        assert_eq!(disabled.detected_fs, FormatId::ExFat.code());
        assert_eq!(disabled.fs_type, 0);
        assert_eq!(
            disabled.state_bits,
            PARTITION_DISCOVERED
                | PARTITION_TABLE_VALIDATED
                | PARTITION_SIGNATURE_DETECTED
                | PARTITION_FORMAT_RECOGNIZED
                | PARTITION_FORMAT_DISABLED
        );
        assert_eq!(disabled.refusal, REFUSAL_UNSUPPORTED_FORMAT);
        assert!(!disabled.is_validated());

        // Recognized supported format whose metadata validation/mount failed.
        let mut failed = PartitionOutcome::discovered();
        failed.apply_signature(FormatId::Fat32.code());
        failed.finalize_unmounted(true);
        assert_eq!(
            failed.state_bits,
            PARTITION_DISCOVERED
                | PARTITION_TABLE_VALIDATED
                | PARTITION_SIGNATURE_DETECTED
                | PARTITION_FORMAT_RECOGNIZED
                | PARTITION_FORMAT_SUPPORTED
                | PARTITION_MOUNT_FAILED
        );
        assert_eq!(failed.fs_type, 0);
        assert_eq!(failed.detected_fs, FormatId::Fat32.code());
        assert_eq!(failed.refusal, REFUSAL_MOUNT_FAILED);

        // Corrupt NovaFS metadata: damaged, never validated or permitted.
        let mut damaged = PartitionOutcome::discovered();
        damaged.apply_signature(FormatId::NovaFs.code());
        damaged.mark_damaged();
        assert_eq!(
            damaged.state_bits,
            PARTITION_DISCOVERED
                | PARTITION_TABLE_VALIDATED
                | PARTITION_SIGNATURE_DETECTED
                | PARTITION_FORMAT_RECOGNIZED
                | PARTITION_FORMAT_SUPPORTED
                | PARTITION_MOUNT_FAILED
        );
        assert_eq!(damaged.refusal, REFUSAL_DAMAGED);
        assert!(!damaged.is_validated());
        assert_eq!(damaged.state_bits & PARTITION_MOUNT_PERMITTED, 0);

        // Duplicate identity is rejected after metadata validation, without a
        // slot or mount permission.
        let mut duplicate = PartitionOutcome::discovered();
        duplicate.apply_signature(FormatId::Fat12.code());
        duplicate.mark_metadata_validated(FormatId::Fat12.code());
        duplicate.mark_duplicate();
        assert_eq!(
            duplicate.state_bits,
            PARTITION_DISCOVERED
                | PARTITION_TABLE_VALIDATED
                | PARTITION_SIGNATURE_DETECTED
                | PARTITION_FORMAT_RECOGNIZED
                | PARTITION_FORMAT_SUPPORTED
                | PARTITION_METADATA_VALIDATED
                | PARTITION_DUPLICATE_ID
        );
        assert_eq!(duplicate.fs_type, FormatId::Fat12.code());
        assert_eq!(duplicate.detected_fs, FormatId::Fat12.code());
        assert_eq!(duplicate.volume_index, VOLUME_INDEX_NONE);
        assert_eq!(duplicate.refusal, REFUSAL_DUPLICATE_ID);
        assert_eq!(
            duplicate.state_bits
                & (PARTITION_MOUNT_PERMITTED | PARTITION_MOUNTED_RO | PARTITION_MOUNTED_RW),
            0
        );

        // Slot limit keeps validated metadata but refuses mount permission.
        let mut slot_limit = PartitionOutcome::discovered();
        slot_limit.apply_signature(FormatId::Fat16.code());
        slot_limit.mark_metadata_validated(FormatId::Fat16.code());
        slot_limit.mark_slot_limit();
        assert_eq!(
            slot_limit.state_bits,
            PARTITION_DISCOVERED
                | PARTITION_TABLE_VALIDATED
                | PARTITION_SIGNATURE_DETECTED
                | PARTITION_FORMAT_RECOGNIZED
                | PARTITION_FORMAT_SUPPORTED
                | PARTITION_METADATA_VALIDATED
                | PARTITION_MOUNT_REFUSED
        );
        assert_eq!(slot_limit.fs_type, FormatId::Fat16.code());
        assert_eq!(slot_limit.detected_fs, FormatId::Fat16.code());
        assert_eq!(slot_limit.refusal, REFUSAL_SLOT_LIMIT);
        assert_eq!(slot_limit.volume_index, VOLUME_INDEX_NONE);
        assert_eq!(
            slot_limit.state_bits
                & (PARTITION_MOUNT_PERMITTED | PARTITION_MOUNTED_RO | PARTITION_MOUNTED_RW),
            0
        );

        // Mounted read-only and read/write outcomes.
        let mut ro = PartitionOutcome::discovered();
        ro.apply_signature(FormatId::Fat12.code());
        ro.mark_metadata_validated(FormatId::Fat12.code());
        ro.attach_mount(0, FormatId::Fat12.code(), REFUSAL_NONE);
        ro.overlay_live_mount(false, REFUSAL_NONE);
        assert_eq!(
            ro.state_bits,
            PARTITION_DISCOVERED
                | PARTITION_TABLE_VALIDATED
                | PARTITION_SIGNATURE_DETECTED
                | PARTITION_FORMAT_RECOGNIZED
                | PARTITION_FORMAT_SUPPORTED
                | PARTITION_METADATA_VALIDATED
                | PARTITION_MOUNT_PERMITTED
                | PARTITION_MOUNTED_RO
        );
        let mut rw = PartitionOutcome::discovered();
        rw.apply_signature(FormatId::Fat32.code());
        rw.mark_metadata_validated(FormatId::Fat32.code());
        rw.attach_mount(1, FormatId::Fat32.code(), REFUSAL_NONE);
        rw.overlay_live_mount(true, REFUSAL_NONE);
        assert_ne!(rw.state_bits & PARTITION_MOUNTED_RW, 0);
        assert_eq!(rw.state_bits & PARTITION_MOUNTED_RO, 0);

        // Unmounted tombstone state clears mounted bits and reports unmounted.
        ro.overlay_tombstone();
        assert_eq!(
            ro.state_bits & (PARTITION_MOUNTED_RO | PARTITION_MOUNTED_RW),
            0
        );
        assert_eq!(ro.refusal, REFUSAL_UNMOUNTED);
        assert_ne!(ro.state_bits & PARTITION_MOUNT_PERMITTED, 0);
    }

    #[test]
    fn opcode_22_append_selects_only_non_slot_partitions_in_order() {
        let mut outcomes = [PartitionOutcome::EMPTY; 8];
        for (position, outcome) in outcomes.iter_mut().enumerate() {
            *outcome = PartitionOutcome::discovered();
            if position == 1 || position == 2 {
                // Mounted slots 0 and 1.
                outcome.apply_signature(FormatId::Fat32.code());
                outcome.mark_metadata_validated(FormatId::Fat32.code());
                outcome.attach_mount(position.saturating_sub(1) as u32, FormatId::Fat32.code(), 0);
            } else if position == 3 {
                outcome.apply_signature(FormatId::Fat12.code());
                outcome.mark_metadata_validated(FormatId::Fat12.code());
                outcome.mark_slot_limit();
            } else if position == 4 {
                outcome.apply_signature(FormatId::ExFat.code());
                outcome.mark_disabled_format();
            } else if position == 5 {
                outcome.apply_signature(FormatId::Fat32.code());
                outcome.finalize_unmounted(true);
            } else if position == 6 {
                outcome.apply_signature(FormatId::NovaFs.code());
                outcome.mark_damaged();
            } else {
                outcome.finalize_unmounted(true);
            }
        }
        let (indices, count) = appended_non_slot_indices(&outcomes, 2, 5);
        assert_eq!(count, 3);
        assert_eq!(&indices[..count], &[0, 3, 4]);
        // With only one mounted slot, four non-slot entries fit.
        let (indices, count) = appended_non_slot_indices(&outcomes, 1, 5);
        assert_eq!(count, 4);
        assert_eq!(&indices[..count], &[0, 3, 4, 5]);
    }
}
