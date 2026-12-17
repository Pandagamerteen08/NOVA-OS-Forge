//! Hardware abstraction layer for NOVA OS.
//!
//! This crate contains portable, host-testable hardware contracts and bounded
//! value types. Kernel drivers implement these traits; portable policy crates
//! and tests consume them without performing port I/O, MMIO or DMA.
//!
//! The crate is `no_std`, allocation-free and contains no `unsafe` code.
//! Implementations must validate callers and return [`Error`] instead of
//! panicking on input-derived conditions.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod audio;
pub mod block;
pub mod display;
pub mod input;
pub mod interrupt;
pub mod net;
pub mod power;

pub use audio::{AudioDirection, AudioEndpointInfo, AudioFormat, AudioTransport};
pub use block::{BlockDevice, BlockGeometry};
pub use display::{Framebuffer, FramebufferInfo, PixelFormat};
pub use input::{InputDevice, InputEvent, KeyModifiers};
pub use interrupt::{InterruptController, InterruptLine, TimerDevice};
pub use net::{NetworkDeviceInfo, PacketTransport};
pub use power::{BatteryInfo, PowerController, PowerSnapshot, ThermalZone};

/// Module name used by the workspace scaffold checks.
pub const MODULE_NAME: &str = "hal";

/// Stable identifier for one discovered device.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct DeviceId(pub u32);

/// Physical address in the platform address space.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct PhysicalAddress(pub u64);

impl PhysicalAddress {
    /// Adds a byte offset with checked arithmetic.
    pub const fn checked_add(self, offset: u64) -> Option<Self> {
        match self.0.checked_add(offset) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}

/// Errors returned by hardware contracts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// A caller supplied an invalid argument.
    InvalidArgument,
    /// A caller buffer is too small for the operation.
    BufferTooSmall,
    /// The operation is not supported by this device or implementation.
    NotSupported,
    /// The device is absent, removed or not ready.
    NotReady,
    /// The device is busy with another operation.
    Busy,
    /// The request exceeds a hardware or contract limit.
    LimitExceeded,
    /// The device rejected the request or returned an I/O error.
    Io,
    /// The caller does not have the required access right.
    PermissionDenied,
    /// The device would be used outside its initialized state.
    BadState,
    /// The device did not complete the operation in time.
    Timeout,
    /// A checked resource or geometry calculation overflowed.
    Overflow,
}

/// Result type used by HAL contracts.
pub type Result<T> = core::result::Result<T, Error>;

/// Access rights requested for a device resource.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccessRights(u32);

impl AccessRights {
    /// No access.
    pub const NONE: Self = Self(0);
    /// Read access to registers or memory.
    pub const READ: Self = Self(1 << 0);
    /// Write access to registers or memory.
    pub const WRITE: Self = Self(1 << 1);
    /// Bus-master DMA access.
    pub const DMA: Self = Self(1 << 2);
    /// Interrupt routing and acknowledgement.
    pub const IRQ: Self = Self(1 << 3);
    /// MMIO register access.
    pub const MMIO: Self = Self(1 << 4);
    /// Port I/O access.
    pub const IO: Self = Self(1 << 5);

    /// Builds a checked rights set. Unknown bits are rejected.
    pub const fn from_bits(bits: u32) -> Option<Self> {
        if bits & !((1 << 6) - 1) != 0 {
            None
        } else {
            Some(Self(bits))
        }
    }

    /// Returns the raw rights bits.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Returns the union of two rights sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns true when every requested right is present.
    pub const fn contains(self, required: Self) -> bool {
        self.0 & required.0 == required.0
    }

    /// Returns true when any right is shared.
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Returns true when no right is present.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Kind of platform resource owned by a device.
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

/// One claimed or discovered platform resource.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resource {
    /// Resource kind.
    pub kind: ResourceKind,
    /// Inclusive base address or interrupt number.
    pub base: u64,
    /// Number of units (bytes for MMIO/IO, one for IRQ, arbitrary for DMA).
    pub length: u64,
}

impl Resource {
    /// Builds a resource and checks that a non-empty range does not overflow.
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

/// Direction of a DMA buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaDirection {
    /// Device reads the buffer.
    ToDevice,
    /// Device writes the buffer.
    FromDevice,
    /// Device reads and writes the buffer.
    Bidirectional,
}

/// A bounded DMA region descriptor. The platform owns allocation and IOMMU
/// policy; the HAL only describes the validated region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaRegion {
    /// Physical base address.
    pub address: PhysicalAddress,
    /// Byte length.
    pub length: u64,
    /// Transfer direction.
    pub direction: DmaDirection,
    /// Required alignment in bytes.
    pub alignment: u64,
}

impl DmaRegion {
    /// Validates range, alignment and length.
    pub fn validate(&self) -> Result<()> {
        if self.length == 0 || self.alignment == 0 || !self.alignment.is_power_of_two() {
            return Err(Error::InvalidArgument);
        }
        self.address
            .0
            .checked_add(self.length)
            .ok_or(Error::Overflow)?;
        if !self.address.0.is_multiple_of(self.alignment) {
            return Err(Error::InvalidArgument);
        }
        Ok(())
    }

    /// Returns true when `[address, address + length)` lies inside this region.
    pub fn contains_range(&self, address: PhysicalAddress, length: u64) -> Result<bool> {
        self.validate()?;
        if length == 0 {
            return Err(Error::InvalidArgument);
        }
        let end = address.0.checked_add(length).ok_or(Error::Overflow)?;
        let region_end = self
            .address
            .0
            .checked_add(self.length)
            .ok_or(Error::Overflow)?;
        Ok(address.0 >= self.address.0 && end <= region_end)
    }
}

/// A bounded MMIO window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MmioRegion {
    /// Physical base address.
    pub base: PhysicalAddress,
    /// Window length in bytes.
    pub length: u64,
}

impl MmioRegion {
    /// Validates a non-empty, non-wrapping window.
    pub const fn new(base: u64, length: u64) -> Option<Self> {
        match base.checked_add(length) {
            Some(_) if length != 0 => Some(Self {
                base: PhysicalAddress(base),
                length,
            }),
            _ => None,
        }
    }

    /// Checks that `[offset, offset + width)` is inside the window.
    pub const fn contains(&self, offset: u64, width: u64) -> bool {
        if width == 0 {
            return false;
        }
        match offset.checked_add(width) {
            Some(end) => end <= self.length,
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_rights_enforce_known_bits_and_subsets() {
        assert_eq!(AccessRights::from_bits(0), Some(AccessRights::NONE));
        assert!(AccessRights::from_bits(1 << 31).is_none());
        let all = AccessRights::READ
            .union(AccessRights::WRITE)
            .union(AccessRights::DMA);
        assert!(all.contains(AccessRights::READ));
        assert!(all.contains(AccessRights::WRITE.union(AccessRights::READ)));
        assert!(!all.contains(AccessRights::IRQ));
        assert!(all.intersects(AccessRights::DMA));
        assert!(!AccessRights::NONE.intersects(AccessRights::READ));
        assert!(AccessRights::NONE.is_empty());
    }

    #[test]
    fn resources_reject_empty_and_overflowing_ranges() {
        assert!(Resource::new(ResourceKind::Mmio, 0x1000, 0).is_none());
        assert!(Resource::new(ResourceKind::Mmio, u64::MAX, 2).is_none());
        let range = Resource::new(ResourceKind::Mmio, 0x1000, 0x100).unwrap();
        assert_eq!(range.end_exclusive(), Some(0x1100));
    }

    #[test]
    fn resource_overlap_is_kind_specific() {
        let a = Resource::new(ResourceKind::Mmio, 0x1000, 0x100).unwrap();
        let b = Resource::new(ResourceKind::Mmio, 0x1080, 0x100).unwrap();
        let c = Resource::new(ResourceKind::Mmio, 0x1100, 0x10).unwrap();
        let io = Resource::new(ResourceKind::IoPort, 0x1000, 0x100).unwrap();
        let irq = Resource::new(ResourceKind::Irq, 1, 1).unwrap();
        assert!(a.overlaps(b));
        assert!(!a.overlaps(c));
        assert!(!a.overlaps(io));
        assert!(!irq.overlaps(Resource::new(ResourceKind::Irq, 2, 1).unwrap()));
    }

    #[test]
    fn dma_region_validates_alignment_bytes_and_bounds() {
        let region = DmaRegion {
            address: PhysicalAddress(0x1000),
            length: 0x2000,
            direction: DmaDirection::Bidirectional,
            alignment: 0x1000,
        };
        assert_eq!(region.validate(), Ok(()));
        assert_eq!(
            region.contains_range(PhysicalAddress(0x2000), 0x100),
            Ok(true)
        );
        assert_eq!(
            region.contains_range(PhysicalAddress(0x2f80), 0x100),
            Ok(false)
        );
        assert_eq!(
            DmaRegion {
                alignment: 3,
                ..region
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            DmaRegion {
                length: 0,
                ..region
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            DmaRegion {
                address: PhysicalAddress(u64::MAX - 1),
                length: 4,
                ..region
            }
            .validate(),
            Err(Error::Overflow)
        );
    }

    #[test]
    fn mmio_region_checks_offset_and_width() {
        let window = MmioRegion::new(0x1000, 0x100).unwrap();
        assert!(window.contains(0, 4));
        assert!(window.contains(0xfc, 4));
        assert!(!window.contains(0xfc, 8));
        assert!(!window.contains(0, 0));
        assert!(!window.contains(u64::MAX, 2));
        assert!(MmioRegion::new(u64::MAX, 2).is_none());
        assert!(MmioRegion::new(0, 0).is_none());
    }
}
