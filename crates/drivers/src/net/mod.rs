//! Wired NIC controller primitives for NOVA OS.
//!
//! * [`virtio`] implements modern and legacy VirtIO-net queue setup and split
//!   virtqueue RX/TX descriptor handling.
//! * [`e1000e`] implements Intel 82574/e1000e register setup and legacy
//!   descriptor rings.
//!
//! Both modules are `no_std`, bounded and host-testable over simulated MMIO and
//! DMA. They do not map PCI BARs, allocate IRQ lines or prove QEMU or physical
//! network connectivity.

pub mod e1000e;
pub mod virtio;

use crate::dma_access::{DmaMemory, MmioAccess};

/// Combined MMIO and DMA bus used by NIC controllers.
pub trait NetBus: MmioAccess + DmaMemory {}

impl<T: MmioAccess + DmaMemory> NetBus for T {}

/// Six-byte Ethernet MAC address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MacAddress(pub [u8; 6]);

impl MacAddress {
    /// Broadcast address.
    pub const BROADCAST: Self = Self([0xff; 6]);

    /// Returns true when all six bytes are zero.
    pub const fn is_zero(&self) -> bool {
        self.0[0] == 0
            && self.0[1] == 0
            && self.0[2] == 0
            && self.0[3] == 0
            && self.0[4] == 0
            && self.0[5] == 0
    }

    /// Returns true when this is the broadcast address.
    pub const fn is_broadcast(&self) -> bool {
        self.0[0] == 0xff
            && self.0[1] == 0xff
            && self.0[2] == 0xff
            && self.0[3] == 0xff
            && self.0[4] == 0xff
            && self.0[5] == 0xff
    }

    /// Returns true when the multicast bit is set.
    pub const fn is_multicast(&self) -> bool {
        self.0[0] & 1 != 0
    }
}

/// Link state reported by a NIC.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkState {
    /// Link is down or not yet negotiated.
    Down,
    /// Link is up.
    Up,
}

/// Shared NIC error type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetError {
    /// Controller capability or queue count is invalid.
    InvalidCapability,
    /// The controller is not initialized or was reset.
    NotReady,
    /// A register transition timed out.
    Timeout,
    /// The device reported a failure status.
    DeviceFailed,
    /// Queue geometry, address or alignment is invalid.
    InvalidQueue,
    /// Ring memory overlaps or wraps.
    InvalidMemory,
    /// A DMA memory access failed.
    DmaFault,
    /// No free descriptor is available.
    RingFull,
    /// Ring index or descriptor chain is corrupted.
    CorruptDescriptor,
    /// Frame length or buffer address is invalid.
    InvalidFrame,
    /// The link is down.
    LinkDown,
    /// The requested feature is not supported by the device.
    UnsupportedFeature,
    /// PCI capability bytes are malformed.
    MalformedCapability,
}

impl NetError {
    /// Returns a short diagnostic description.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidCapability => "the NIC capability registers are invalid",
            Self::NotReady => "the NIC is not ready",
            Self::Timeout => "the NIC register transition timed out",
            Self::DeviceFailed => "the NIC reported a device failure",
            Self::InvalidQueue => "the NIC queue geometry is invalid",
            Self::InvalidMemory => "the NIC ring memory layout is invalid",
            Self::DmaFault => "a NIC DMA access failed",
            Self::RingFull => "the NIC descriptor ring is full",
            Self::CorruptDescriptor => "the NIC descriptor chain is corrupt",
            Self::InvalidFrame => "the NIC frame or buffer is invalid",
            Self::LinkDown => "the NIC link is down",
            Self::UnsupportedFeature => "the NIC does not support a required feature",
            Self::MalformedCapability => "the VirtIO PCI capability is malformed",
        }
    }
}
