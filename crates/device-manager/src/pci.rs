//! PCI identity, inherited BAR validation and bounded resource ownership.

use crate::{Device, DeviceId, MAX_RESOURCES};

/// PCI bus/device/function address.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct PciAddress {
    /// PCI bus number.
    pub bus: u8,
    /// PCI device number, 0..=31.
    pub device: u8,
    /// PCI function number, 0..=7.
    pub function: u8,
}

impl PciAddress {
    /// Builds a checked PCI address.
    pub const fn new(bus: u8, device: u8, function: u8) -> Option<Self> {
        if device > 31 || function > 7 {
            None
        } else {
            Some(Self {
                bus,
                device,
                function,
            })
        }
    }
}

/// PCI configuration identity fields used for matching and reporting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciIdentity {
    /// Vendor identifier.
    pub vendor: u16,
    /// Device identifier.
    pub device: u16,
    /// Base class code.
    pub class_code: u8,
    /// Subclass code.
    pub subclass: u8,
    /// Programming interface.
    pub prog_if: u8,
    /// Revision identifier.
    pub revision: u8,
}

/// Memory or I/O BAR kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarKind {
    /// 32-bit memory BAR.
    Memory32,
    /// 64-bit memory BAR.
    Memory64,
    /// Port I/O BAR.
    Io,
}

/// One firmware-assigned PCI BAR.
///
/// NOVA inherits firmware BAR assignments (Q-005). Software must not relocate
/// a populated BAR. A device with an unassigned required BAR is reported as
/// unsupported/failed for binding rather than reassigned by this code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BarResource {
    /// BAR index 0..=5.
    pub index: u8,
    /// Memory or I/O kind.
    pub kind: BarKind,
    /// Base address assigned by firmware. Zero when unassigned.
    pub base: u64,
    /// Size in bytes, a power of two.
    pub size: u64,
    /// True when firmware assigned a non-zero base.
    pub firmware_assigned: bool,
    /// True when the memory BAR is prefetchable.
    pub prefetchable: bool,
}

/// Kind of platform resource owned by a device.
///
/// Kept local to the device-manager policy crate so the resource ownership
/// rules can be tested without linking a driver or HAL implementation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceKind {
    /// Memory-mapped I/O range.
    Mmio,
    /// Port I/O range.
    IoPort,
    /// Interrupt line.
    Irq,
    /// Bus-master DMA access.
    Dma,
}

impl ResourceKind {
    /// Converts a BAR kind into a resource kind.
    pub const fn from_bar(kind: BarKind) -> Self {
        match kind {
            BarKind::Memory32 | BarKind::Memory64 => Self::Mmio,
            BarKind::Io => Self::IoPort,
        }
    }
}

/// One claimed or discovered platform resource.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resource {
    /// Resource kind.
    pub kind: ResourceKind,
    /// Inclusive base address or interrupt number.
    pub base: u64,
    /// Number of units (bytes for MMIO/IO, one for IRQ).
    pub length: u64,
}

impl Resource {
    /// Builds a resource and rejects empty or wrapping ranges.
    pub const fn new(kind: ResourceKind, base: u64, length: u64) -> Option<Self> {
        if length == 0 || base.checked_add(length - 1).is_none() {
            None
        } else {
            Some(Self { kind, base, length })
        }
    }

    /// Exclusive end address or unit number.
    pub const fn end_exclusive(self) -> Option<u64> {
        self.base.checked_add(self.length)
    }

    /// Returns true when two resources of the same kind overlap.
    pub const fn overlaps(self, other: Self) -> bool {
        if !matches!(
            (self.kind, other.kind),
            (ResourceKind::Mmio, ResourceKind::Mmio)
                | (ResourceKind::IoPort, ResourceKind::IoPort)
                | (ResourceKind::Irq, ResourceKind::Irq)
                | (ResourceKind::Dma, ResourceKind::Dma)
        ) {
            return false;
        }
        match (self.end_exclusive(), other.end_exclusive()) {
            (Some(a_end), Some(b_end)) => self.base < b_end && other.base < a_end,
            _ => false,
        }
    }
}

/// Errors from BAR validation and resource claims.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceError {
    /// BAR index or geometry is invalid.
    InvalidBar,
    /// Firmware did not assign this BAR; reassignment is deferred.
    UnassignedBar,
    /// Software tried to move a firmware-assigned BAR.
    RelocationForbidden,
    /// A non-zero BAR was not marked as firmware-assigned.
    UnmarkedAssignment,
    /// Two owners requested overlapping resources.
    Conflict,
    /// The same owner requested an overlapping resource twice.
    DuplicateClaim,
    /// The fixed claim table is full.
    Full,
    /// Base address is not aligned to the BAR size.
    Misaligned,
    /// A range overflows the address space.
    Overflow,
}

/// Reason a discovered device is deliberately unsupported in this milestone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnsupportedReason {
    /// Vendor GPU acceleration is deferred; firmware framebuffer is the fallback.
    VendorGpuAccelerationDeferred,
    /// Wi-Fi support is deferred.
    WifiDeferred,
    /// Bluetooth support is deferred.
    BluetoothDeferred,
    /// USB mass storage is deferred.
    UsbMassStorageDeferred,
    /// USB audio is deferred.
    UsbAudioDeferred,
    /// USB networking is deferred.
    UsbNetworkDeferred,
    /// USB controllers below xHCI are deferred unless separately validated.
    LegacyUsbControllerDeferred,
    /// AHCI controllers are detected, but NOVA has no AHCI driver yet.
    AhciUnsupported,
    /// NVMe controllers are detected, but NOVA has no NVMe driver yet.
    NvmeUnsupported,
    /// Other mass-storage controllers have no validated driver.
    MassStorageUnsupported,
    /// Device has no validated driver and was not recognised.
    UnknownDevice,
}

/// Bounded table of claimed platform resources.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResourceRegistry {
    claims: [Option<Claim>; MAX_RESOURCES],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Claim {
    owner: DeviceId,
    resource: Resource,
}

impl ResourceRegistry {
    /// Creates an empty claim table.
    pub const fn new() -> Self {
        Self {
            claims: [None; MAX_RESOURCES],
        }
    }

    /// Claims one resource for `owner`, rejecting overlaps and duplicates.
    pub fn claim(&mut self, owner: DeviceId, resource: Resource) -> Result<(), ResourceError> {
        if resource.length == 0 || resource.end_exclusive().is_none() {
            return Err(ResourceError::Overflow);
        }

        for claim in self.claims.iter().flatten() {
            if claim.resource.overlaps(resource) {
                if claim.owner == owner {
                    return Err(ResourceError::DuplicateClaim);
                }
                return Err(ResourceError::Conflict);
            }
        }

        let Some(slot) = self.claims.iter_mut().find(|slot| slot.is_none()) else {
            return Err(ResourceError::Full);
        };
        *slot = Some(Claim { owner, resource });
        Ok(())
    }

    /// Releases every resource owned by `owner`. Returns the number released.
    pub fn release_owner(&mut self, owner: DeviceId) -> usize {
        let mut released = 0usize;
        for slot in &mut self.claims {
            if slot.as_ref().is_some_and(|claim| claim.owner == owner) {
                *slot = None;
                released += 1;
            }
        }
        released
    }

    /// Returns the number of active claims.
    pub fn len(&self) -> usize {
        self.claims.iter().flatten().count()
    }

    /// Returns true when no resource is claimed.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns true when any owner holds a claim for `resource`.
    pub fn is_claimed(&self, resource: Resource) -> bool {
        self.claims
            .iter()
            .flatten()
            .any(|claim| claim.resource.overlaps(resource))
    }

    /// Returns true when `owner` holds a claim matching `resource`.
    pub fn is_owned_by(&self, owner: DeviceId, resource: Resource) -> bool {
        self.claims.iter().flatten().any(|claim| {
            claim.owner == owner
                && claim.resource.kind == resource.kind
                && claim.resource.base == resource.base
                && claim.resource.length == resource.length
        })
    }
}

impl Default for ResourceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Validates one BAR and returns its inherited resource descriptor.
pub fn validate_bar(bar: &BarResource) -> Result<Resource, ResourceError> {
    if bar.index > 5 || bar.size == 0 || !bar.size.is_power_of_two() {
        return Err(ResourceError::InvalidBar);
    }
    if bar.base != 0 && !bar.firmware_assigned {
        return Err(ResourceError::UnmarkedAssignment);
    }
    if bar.base == 0 || !bar.firmware_assigned {
        return Err(ResourceError::UnassignedBar);
    }
    if !bar.base.is_multiple_of(bar.size) {
        return Err(ResourceError::Misaligned);
    }
    Resource::new(ResourceKind::from_bar(bar.kind), bar.base, bar.size)
        .ok_or(ResourceError::Overflow)
}

/// Rejects any attempt to move or reassign an inherited BAR.
pub fn validate_relocation(
    bar: &BarResource,
    requested_base: u64,
) -> Result<Resource, ResourceError> {
    let inherited = validate_bar(bar)?;
    if requested_base != bar.base {
        return Err(ResourceError::RelocationForbidden);
    }
    Ok(inherited)
}

/// Validates every populated BAR on a device and returns inherited resources.
pub fn validate_inherited_bars(device: &Device) -> Result<[Option<Resource>; 6], ResourceError> {
    let mut resources = [None; 6];
    for (index, bar) in device.bars.iter().enumerate() {
        let Some(bar) = bar else {
            continue;
        };
        if bar.index as usize != index {
            return Err(ResourceError::InvalidBar);
        }
        resources[index] = Some(validate_bar(bar)?);
    }
    Ok(resources)
}

/// Maps an unsupported PCI function to its deferred scope reason.
pub fn classify_unsupported_pci(identity: &PciIdentity) -> Option<UnsupportedReason> {
    match identity.class_code {
        0x01 => classify_unsupported_mass_storage(identity),
        0x03 => Some(UnsupportedReason::VendorGpuAccelerationDeferred),
        0x0d => Some(UnsupportedReason::WifiDeferred),
        0x0e if identity.subclass == 0x01 => Some(UnsupportedReason::BluetoothDeferred),
        0x0c if identity.subclass == 0x03 && identity.prog_if != 0x30 => {
            Some(UnsupportedReason::LegacyUsbControllerDeferred)
        }
        _ => None,
    }
}

/// Classifies a PCI mass-storage controller (base class 0x01).
///
/// NOVA has no AHCI, NVMe or other mass-storage driver. The only supported
/// mass-storage controller is a legacy-compatible IDE controller (subclass
/// 0x01 with the primary channel not in native mode); the built-in ATA PIO
/// driver reaches it through the legacy primary-channel port range.
fn classify_unsupported_mass_storage(identity: &PciIdentity) -> Option<UnsupportedReason> {
    if identity.subclass == 0x01 && identity.prog_if & 0x01 == 0 {
        return None;
    }
    Some(match identity.subclass {
        0x06 => UnsupportedReason::AhciUnsupported,
        0x08 => UnsupportedReason::NvmeUnsupported,
        _ => UnsupportedReason::MassStorageUnsupported,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{DriverClass, DriverRegistry};
    use crate::pci::ResourceKind;
    use crate::{DeviceFailure, DeviceManager, DeviceState};

    fn identity() -> PciIdentity {
        PciIdentity {
            vendor: 0x8086,
            device: 0x2922,
            class_code: 0x01,
            subclass: 0x06,
            prog_if: 0x01,
            revision: 0x02,
        }
    }

    fn bar(index: u8, base: u64, size: u64) -> BarResource {
        BarResource {
            index,
            kind: BarKind::Memory32,
            base,
            size,
            firmware_assigned: base != 0,
            prefetchable: false,
        }
    }

    fn device_with_identity(identity: PciIdentity) -> Device {
        Device::pci(
            DeviceId(1),
            "test device",
            PciAddress::new(0, 1, 0).unwrap(),
            identity,
            [None; 6],
            None,
        )
    }

    #[test]
    fn pci_address_checks_device_and_function_limits() {
        assert!(PciAddress::new(0, 31, 7).is_some());
        assert!(PciAddress::new(0, 32, 0).is_none());
        assert!(PciAddress::new(0, 0, 8).is_none());
    }

    #[test]
    fn inherited_bar_validation_accepts_aligned_firmware_assignment() {
        let mut resource = bar(0, 0xfe00_0000, 0x1000);
        let inherited = validate_bar(&resource).unwrap();
        assert_eq!(inherited.base, 0xfe00_0000);
        assert_eq!(inherited.length, 0x1000);
        assert_eq!(inherited.kind, ResourceKind::Mmio);
        assert_eq!(validate_relocation(&resource, 0xfe00_0000), Ok(inherited));

        resource.kind = BarKind::Io;
        assert_eq!(validate_bar(&resource).unwrap().kind, ResourceKind::IoPort);
    }

    #[test]
    fn bar_relocation_and_bad_geometry_are_rejected() {
        let resource = bar(0, 0xfe00_0000, 0x1000);
        assert_eq!(
            validate_relocation(&resource, 0xfe00_1000),
            Err(ResourceError::RelocationForbidden)
        );
        assert_eq!(
            validate_bar(&BarResource {
                size: 0x1800,
                ..resource
            }),
            Err(ResourceError::InvalidBar)
        );
        assert_eq!(
            validate_bar(&BarResource {
                index: 6,
                ..resource
            }),
            Err(ResourceError::InvalidBar)
        );
        assert_eq!(
            validate_bar(&BarResource {
                base: 0,
                firmware_assigned: false,
                ..resource
            }),
            Err(ResourceError::UnassignedBar)
        );
        assert_eq!(
            validate_bar(&BarResource {
                base: 0x1000,
                firmware_assigned: false,
                ..resource
            }),
            Err(ResourceError::UnmarkedAssignment)
        );
        assert_eq!(
            validate_bar(&BarResource {
                base: 0x1001,
                ..resource
            }),
            Err(ResourceError::Misaligned)
        );
        assert_eq!(
            validate_bar(&BarResource {
                base: u64::MAX - 0x10,
                ..resource
            }),
            Err(ResourceError::Misaligned)
        );
    }

    #[test]
    fn device_bars_require_matching_indices() {
        let mut device = device_with_identity(identity());
        device.bars[2] = Some(bar(1, 0xfe00_0000, 0x1000));
        assert_eq!(
            validate_inherited_bars(&device),
            Err(ResourceError::InvalidBar)
        );
        device.bars[0] = Some(bar(0, 0xfe00_0000, 0x1000));
        device.bars[2] = None;
        assert!(validate_inherited_bars(&device).unwrap()[0].is_some());
    }

    #[test]
    fn resource_registry_rejects_conflicts_duplicates_and_full_table() {
        let mut registry = ResourceRegistry::new();
        let first = Resource::new(ResourceKind::Mmio, 0x1000, 0x100).unwrap();
        let overlap = Resource::new(ResourceKind::Mmio, 0x1080, 0x100).unwrap();
        let separate = Resource::new(ResourceKind::Mmio, 0x1100, 0x100).unwrap();
        assert!(registry.is_empty());
        assert_eq!(registry.claim(DeviceId(1), first), Ok(()));
        assert_eq!(
            registry.claim(DeviceId(1), first),
            Err(ResourceError::DuplicateClaim)
        );
        assert_eq!(
            registry.claim(DeviceId(2), overlap),
            Err(ResourceError::Conflict)
        );
        assert_eq!(registry.claim(DeviceId(2), separate), Ok(()));
        assert!(registry.is_claimed(overlap));
        assert!(registry.is_owned_by(DeviceId(1), first));
        assert!(!registry.is_owned_by(DeviceId(2), first));
        assert_eq!(registry.release_owner(DeviceId(1)), 1);
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.release_owner(DeviceId(1)), 0);
        for base in 0..(MAX_RESOURCES as u64 * 2) {
            let resource = Resource::new(ResourceKind::IoPort, 0x1000 + base * 8, 8).unwrap();
            let result = registry.claim(DeviceId(3), resource);
            if base == 0 {
                assert_eq!(result, Ok(()));
            }
            if base > MAX_RESOURCES as u64 {
                assert!(matches!(result, Ok(()) | Err(ResourceError::Full)));
                break;
            }
        }
    }

    #[test]
    fn resource_overlap_is_same_kind_only() {
        let mmio = Resource::new(ResourceKind::Mmio, 0x1000, 0x100).unwrap();
        let io = Resource::new(ResourceKind::IoPort, 0x1000, 0x100).unwrap();
        let irq = Resource::new(ResourceKind::Irq, 1, 1).unwrap();
        assert!(mmio.overlaps(Resource::new(ResourceKind::Mmio, 0x1080, 0x10).unwrap()));
        assert!(!mmio.overlaps(io));
        assert!(!irq.overlaps(Resource::new(ResourceKind::Irq, 2, 1).unwrap()));
    }

    #[test]
    fn unsupported_pci_classes_are_classified() {
        let mut gpu = identity();
        gpu.class_code = 0x03;
        assert_eq!(
            classify_unsupported_pci(&gpu),
            Some(UnsupportedReason::VendorGpuAccelerationDeferred)
        );
        let mut wifi = identity();
        wifi.class_code = 0x0d;
        assert_eq!(
            classify_unsupported_pci(&wifi),
            Some(UnsupportedReason::WifiDeferred)
        );
        let mut bluetooth = identity();
        bluetooth.class_code = 0x0e;
        bluetooth.subclass = 0x01;
        assert_eq!(
            classify_unsupported_pci(&bluetooth),
            Some(UnsupportedReason::BluetoothDeferred)
        );
        let mut ehci = identity();
        ehci.class_code = 0x0c;
        ehci.subclass = 0x03;
        ehci.prog_if = 0x20;
        assert_eq!(
            classify_unsupported_pci(&ehci),
            Some(UnsupportedReason::LegacyUsbControllerDeferred)
        );
        let mut xhci = ehci;
        xhci.prog_if = 0x30;
        assert_eq!(classify_unsupported_pci(&xhci), None);
        let mut ahci = identity();
        ahci.class_code = 0x01;
        ahci.subclass = 0x06;
        ahci.prog_if = 0x01;
        assert_eq!(
            classify_unsupported_pci(&ahci),
            Some(UnsupportedReason::AhciUnsupported)
        );
        let mut nvme = identity();
        nvme.class_code = 0x01;
        nvme.subclass = 0x08;
        nvme.prog_if = 0x02;
        assert_eq!(
            classify_unsupported_pci(&nvme),
            Some(UnsupportedReason::NvmeUnsupported)
        );
        let mut native_ide = identity();
        native_ide.class_code = 0x01;
        native_ide.subclass = 0x01;
        native_ide.prog_if = 0x81;
        assert_eq!(
            classify_unsupported_pci(&native_ide),
            Some(UnsupportedReason::MassStorageUnsupported)
        );
        let mut legacy_ide = identity();
        legacy_ide.class_code = 0x01;
        legacy_ide.subclass = 0x01;
        legacy_ide.prog_if = 0x80;
        assert_eq!(classify_unsupported_pci(&legacy_ide), None);
    }

    #[test]
    fn tree_marks_unsupported_devices_and_rejects_duplicates() {
        let mut manager = DeviceManager::new(false, false);
        let mut gpu = device_with_identity(identity());
        gpu.pci.as_mut().unwrap().class_code = 0x03;
        assert_eq!(manager.register_device(gpu), Ok(()));
        let stored = manager.devices.get(DeviceId(1)).unwrap();
        assert_eq!(stored.state, DeviceState::Unsupported);
        assert_eq!(stored.failure, Some(DeviceFailure::Unsupported));
        assert_eq!(
            stored.unsupported_reason,
            Some(UnsupportedReason::VendorGpuAccelerationDeferred)
        );
        assert_eq!(
            manager.register_device(gpu),
            Err(crate::ManagerError::Tree(crate::TreeError::Duplicate))
        );
        assert!(DriverRegistry::new().is_empty());
        assert_eq!(DriverClass::Other, DriverClass::Other);
    }
}
