//! Explicit installation target discovery and selection.

use crate::InstallError;

/// Maximum disks tracked by the installer catalog.
pub const MAX_DISKS: usize = 8;
/// Maximum bytes in a disk model name.
pub const MAX_DISK_MODEL: usize = 32;
/// Maximum partitions shown per disk.
pub const MAX_PARTITIONS_PER_DISK: usize = 16;

/// Storage bus of a disk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiskBus {
    Ata,
    Ahci,
    Nvme,
    /// USB mass storage is deliberately deferred and is never installable.
    Usb,
}

impl DiskBus {
    /// Returns true when the bus is a validated installation target.
    pub const fn is_supported(self) -> bool {
        matches!(self, Self::Ata | Self::Ahci | Self::Nvme)
    }

    /// User-facing bus name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ata => "ATA",
            Self::Ahci => "AHCI (SATA)",
            Self::Nvme => "NVMe",
            Self::Usb => "USB (deferred)",
        }
    }
}

/// Detected partition type, read-only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartitionKind {
    Empty,
    Esp,
    NovaFs,
    Foreign,
    Recovery,
}

/// One existing partition summary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PartitionEntry {
    pub start_lba: u64,
    pub end_lba: u64,
    pub kind: PartitionKind,
}

/// Read-only marker for an existing operating system or boot entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OsMarker {
    name: [u8; MAX_DISK_MODEL],
    len: u8,
    is_boot_entry: bool,
}

impl OsMarker {
    /// Creates a bounded OS marker from a UTF-8 name.
    pub fn new(name: &str, is_boot_entry: bool) -> Result<Self, InstallError> {
        let bytes = name.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_DISK_MODEL {
            return Err(InstallError::InvalidArgument);
        }
        let mut buffer = [0u8; MAX_DISK_MODEL];
        buffer[..bytes.len()].copy_from_slice(bytes);
        Ok(Self {
            name: buffer,
            len: bytes.len() as u8,
            is_boot_entry,
        })
    }

    /// Returns the marker name text.
    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len as usize]).unwrap_or("")
    }

    /// True when a boot entry refers to this OS.
    pub const fn is_boot_entry(&self) -> bool {
        self.is_boot_entry
    }
}

/// Read-only description of one candidate disk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiskTarget {
    model: [u8; MAX_DISK_MODEL],
    model_len: u8,
    pub bus: DiskBus,
    pub capacity_bytes: u64,
    pub read_only: bool,
    pub validated: bool,
    partitions: [Option<PartitionEntry>; MAX_PARTITIONS_PER_DISK],
    os_markers: [Option<OsMarker>; 4],
}

impl DiskTarget {
    /// Builds a disk target with no partitions or OS markers.
    pub fn new(
        model: &str,
        bus: DiskBus,
        capacity_bytes: u64,
        read_only: bool,
        validated: bool,
    ) -> Result<Self, InstallError> {
        let bytes = model.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_DISK_MODEL || capacity_bytes == 0 {
            return Err(InstallError::InvalidArgument);
        }
        let mut model_bytes = [0u8; MAX_DISK_MODEL];
        model_bytes[..bytes.len()].copy_from_slice(bytes);
        Ok(Self {
            model: model_bytes,
            model_len: bytes.len() as u8,
            bus,
            capacity_bytes,
            read_only,
            validated,
            partitions: [None; MAX_PARTITIONS_PER_DISK],
            os_markers: [None; 4],
        })
    }

    /// Model name text.
    pub fn model(&self) -> &str {
        core::str::from_utf8(&self.model[..self.model_len as usize]).unwrap_or("")
    }

    /// Capacity in decimal gigabytes (truncated).
    pub const fn capacity_gb_decimal(&self) -> u64 {
        self.capacity_bytes / 1_000_000_000
    }

    /// Capacity in IEC GiB (truncated).
    pub const fn capacity_gib(&self) -> u64 {
        self.capacity_bytes / (1024 * 1024 * 1024)
    }

    /// Adds a partition summary. Existing data is never modified.
    pub fn add_partition(&mut self, entry: PartitionEntry) -> Result<(), InstallError> {
        if entry.end_lba < entry.start_lba {
            return Err(InstallError::InvalidArgument);
        }
        for slot in &mut self.partitions {
            if slot.is_none() {
                *slot = Some(entry);
                return Ok(());
            }
        }
        Err(InstallError::Capacity)
    }

    /// Adds a read-only OS marker.
    pub fn add_os_marker(&mut self, marker: OsMarker) -> Result<(), InstallError> {
        for slot in &mut self.os_markers {
            if slot.is_none() {
                *slot = Some(marker);
                return Ok(());
            }
        }
        Err(InstallError::Capacity)
    }

    /// Existing partitions.
    pub fn partitions(&self) -> impl Iterator<Item = &PartitionEntry> {
        self.partitions.iter().flatten()
    }

    /// Existing read-only OS markers.
    pub fn os_markers(&self) -> impl Iterator<Item = &OsMarker> {
        self.os_markers.iter().flatten()
    }

    /// Returns true when this disk can be selected as an installation target.
    pub fn is_selectable(&self) -> bool {
        self.validated && self.bus.is_supported() && !self.read_only && self.capacity_bytes > 0
    }
}

/// Bounded catalog of discovered disks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiskCatalog {
    disks: [Option<DiskTarget>; MAX_DISKS],
    selected: Option<usize>,
}

impl Default for DiskCatalog {
    fn default() -> Self {
        Self::new()
    }
}

impl DiskCatalog {
    /// Empty catalog with no selection.
    pub const fn new() -> Self {
        Self {
            disks: [None; MAX_DISKS],
            selected: None,
        }
    }

    /// Adds one discovered disk. Returns its catalog index.
    pub fn add(&mut self, disk: DiskTarget) -> Result<usize, InstallError> {
        for (index, slot) in self.disks.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(disk);
                return Ok(index);
            }
        }
        Err(InstallError::Capacity)
    }

    /// All discovered disks with their catalog indices.
    pub fn iter(&self) -> impl Iterator<Item = (usize, &DiskTarget)> {
        self.disks
            .iter()
            .enumerate()
            .filter_map(|(index, disk)| disk.as_ref().map(|disk| (index, disk)))
    }

    /// Number of discovered disks.
    pub fn len(&self) -> usize {
        self.disks.iter().filter(|disk| disk.is_some()).count()
    }

    /// True when no disk was discovered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Explicitly selects a disk. Invalid or read-only targets are rejected.
    pub fn select(&mut self, index: usize) -> Result<(), InstallError> {
        let disk = self
            .disks
            .get(index)
            .and_then(|disk| disk.as_ref())
            .ok_or(InstallError::NotSelected)?;
        if !disk.is_selectable() {
            return Err(InstallError::Unsupported);
        }
        self.selected = Some(index);
        Ok(())
    }

    /// Clears the explicit selection.
    pub fn clear_selection(&mut self) {
        self.selected = None;
    }

    /// Currently selected index, if any.
    pub fn selected_index(&self) -> Option<usize> {
        self.selected
    }

    /// Returns the selected, validated disk. There is never an automatic
    /// default selection.
    pub fn selected(&self) -> Result<&DiskTarget, InstallError> {
        let index = self.selected.ok_or(InstallError::NotSelected)?;
        let disk = self
            .disks
            .get(index)
            .and_then(|disk| disk.as_ref())
            .ok_or(InstallError::NotSelected)?;
        if !disk.is_selectable() {
            return Err(InstallError::Unsupported);
        }
        Ok(disk)
    }

    /// Side-by-side installation is allowed only when enough unallocated space
    /// exists and existing UEFI boot entries for the other OS are valid.
    /// NOVA never shrinks an existing filesystem automatically.
    pub fn side_by_side_eligible(
        &self,
        required_unallocated_bytes: u64,
        available_unallocated_bytes: u64,
        existing_boot_entries_valid: bool,
    ) -> bool {
        if self.selected.is_none() || !existing_boot_entries_valid {
            return false;
        }
        available_unallocated_bytes >= required_unallocated_bytes && required_unallocated_bytes > 0
    }

    /// Always false: automatic filesystem shrinking is forbidden.
    pub const fn auto_shrink_allowed(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(model: &str, bus: DiskBus) -> DiskTarget {
        DiskTarget::new(model, bus, 64_000_000_000, false, true).unwrap()
    }

    #[test]
    fn selection_is_explicit_and_never_automatic() {
        let mut catalog = DiskCatalog::new();
        catalog.add(disk("QEMU HARDDISK", DiskBus::Ahci)).unwrap();
        assert_eq!(catalog.selected(), Err(InstallError::NotSelected));
        assert!(!catalog.side_by_side_eligible(1024, 2048, true));
        catalog.select(0).unwrap();
        assert_eq!(catalog.selected().unwrap().model(), "QEMU HARDDISK");
    }

    #[test]
    fn read_only_and_usb_and_unvalidated_disks_are_rejected() {
        let mut catalog = DiskCatalog::new();
        catalog
            .add(DiskTarget::new("RO", DiskBus::Ahci, 10_000, true, true).unwrap())
            .unwrap();
        catalog.add(disk("USB", DiskBus::Usb)).unwrap();
        catalog
            .add(DiskTarget::new("BAD", DiskBus::Nvme, 10_000, false, false).unwrap())
            .unwrap();
        assert_eq!(catalog.select(0), Err(InstallError::Unsupported));
        assert_eq!(catalog.select(1), Err(InstallError::Unsupported));
        assert_eq!(catalog.select(2), Err(InstallError::Unsupported));
        assert_eq!(catalog.selected_index(), None);
    }

    #[test]
    fn partitions_and_os_markers_are_read_only_metadata() {
        let mut d = disk("NVMe", DiskBus::Nvme);
        d.add_partition(PartitionEntry {
            start_lba: 2048,
            end_lba: 4095,
            kind: PartitionKind::Esp,
        })
        .unwrap();
        d.add_os_marker(OsMarker::new("Other OS", true).unwrap())
            .unwrap();
        assert_eq!(d.partitions().count(), 1);
        let marker = d.os_markers().next().unwrap();
        assert_eq!(marker.name(), "Other OS");
        assert!(marker.is_boot_entry());
        assert_eq!(d.capacity_gb_decimal(), 64);
        assert_eq!(d.capacity_gib(), 59);
    }

    #[test]
    fn side_by_side_requires_unallocated_space_and_valid_entries() {
        let mut catalog = DiskCatalog::new();
        catalog.add(disk("Disk", DiskBus::Ata)).unwrap();
        catalog.select(0).unwrap();
        assert!(catalog.side_by_side_eligible(1024, 2048, true));
        assert!(!catalog.side_by_side_eligible(4096, 2048, true));
        assert!(!catalog.side_by_side_eligible(1024, 2048, false));
        assert!(!catalog.auto_shrink_allowed());
    }

    #[test]
    fn capacity_limits_are_enforced() {
        assert_eq!(
            DiskTarget::new("", DiskBus::Ahci, 100, false, true),
            Err(InstallError::InvalidArgument)
        );
        let mut catalog = DiskCatalog::new();
        for _ in 0..MAX_DISKS {
            catalog.add(disk("Disk", DiskBus::Ahci)).unwrap();
        }
        assert_eq!(
            catalog.add(disk("Extra", DiskBus::Ahci)),
            Err(InstallError::Capacity)
        );
    }
}
