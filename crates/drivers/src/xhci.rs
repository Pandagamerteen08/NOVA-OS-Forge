//! Portable xHCI host-controller and USB enumeration primitives.
//!
//! This module contains the register layout, command/transfer/event TRB
//! encoding, ring state machines, BIOS/OS legacy handoff and strict USB
//! descriptor parsing needed to bring up HID boot keyboard and mouse devices.
//! It performs no port I/O or mapping; callers provide [`MmioAccess`] and
//! [`DmaMemory`] implementations. Host tests use simulated MMIO and DMA and
//! are not evidence of QEMU or physical USB operation.
//!
//! References: xHCI 1.0-1.2 register and TRB definitions, USB 2.0 chapter 9
//! descriptors and HID 1.11 boot protocol.

use crate::dma_access::{DmaMemory, MmioAccess};

/// Capability register offsets, relative to the MMIO window base.
pub const CAP_CAPLENGTH: usize = 0x00;
pub const CAP_HCIVERSION: usize = 0x02;
pub const CAP_HCSPARAMS1: usize = 0x04;
pub const CAP_HCSPARAMS2: usize = 0x08;
pub const CAP_HCSPARAMS3: usize = 0x0C;
pub const CAP_HCCPARAMS1: usize = 0x10;
pub const CAP_DBOFF: usize = 0x14;
pub const CAP_RTSOFF: usize = 0x18;
pub const CAP_HCCPARAMS2: usize = 0x1C;

/// Host-controller operational register offsets, relative to `caplength`.
pub const OP_USBCMD: usize = 0x00;
pub const OP_USBSTS: usize = 0x04;
pub const OP_PAGESIZE: usize = 0x08;
pub const OP_DNCTRL: usize = 0x14;
pub const OP_CRCR: usize = 0x18;
pub const OP_DCBAAP: usize = 0x30;
pub const OP_CONFIG: usize = 0x38;
/// First port register set offset within the operational region.
pub const OP_PORT_BASE: usize = 0x400;
/// Stride of one port register set.
pub const OP_PORT_STRIDE: usize = 0x10;

/// Runtime interrupter 0 register offsets, relative to `rtsoff`.
pub const RT_MFINDEX: usize = 0x00;
pub const RT_IR0_BASE: usize = 0x20;
pub const IR_IMAN: usize = 0x00;
pub const IR_IMOD: usize = 0x04;
pub const IR_ERSTSZ: usize = 0x08;
pub const IR_ERSTBA: usize = 0x10;
pub const IR_ERDP: usize = 0x18;

/// Port status and control register offsets within a port register set.
pub const PORTSC: usize = 0x00;
pub const PORTPMSC: usize = 0x04;
pub const PORTLI: usize = 0x08;
pub const PORTHLC: usize = 0x0C;

// USBCMD bits.
pub const USBCMD_RS: u32 = 1 << 0;
pub const USBCMD_HCRST: u32 = 1 << 1;
pub const USBCMD_INTE: u32 = 1 << 2;
pub const USBCMD_HSEE: u32 = 1 << 3;
pub const USBCMD_LHCRST: u32 = 1 << 7;

// USBSTS bits.
pub const USBSTS_HCH: u32 = 1 << 0;
pub const USBSTS_HSE: u32 = 1 << 2;
pub const USBSTS_EINT: u32 = 1 << 3;
pub const USBSTS_PCD: u32 = 1 << 4;
pub const USBSTS_SSS: u32 = 1 << 8;
pub const USBSTS_RSS: u32 = 1 << 9;
pub const USBSTS_SRE: u32 = 1 << 10;
pub const USBSTS_CNR: u32 = 1 << 11;
pub const USBSTS_HCE: u32 = 1 << 12;

// HCCPARAMS1 bits.
pub const HCC_AC64: u32 = 1 << 0;
pub const HCC_BNC: u32 = 1 << 1;
pub const HCC_CSZ: u32 = 1 << 2;
pub const HCC_PPC: u32 = 1 << 3;

// IR_IMAN bits.
pub const IMAN_IE: u32 = 1 << 0;
pub const IMAN_IP: u32 = 1 << 1;
pub const IMAN_EHB: u32 = 1 << 2;

// PORTSC bits.
pub const PORTSC_CCS: u32 = 1 << 0;
pub const PORTSC_PED: u32 = 1 << 1;
pub const PORTSC_OCA: u32 = 1 << 3;
pub const PORTSC_PR: u32 = 1 << 4;
pub const PORTSC_PLS_MASK: u32 = 0x0f << 5;
pub const PORTSC_PP: u32 = 1 << 9;
pub const PORTSC_PIC_MASK: u32 = 0x03 << 14;
pub const PORTSC_LWS: u32 = 1 << 16;
pub const PORTSC_CSC: u32 = 1 << 17;
pub const PORTSC_PEC: u32 = 1 << 18;
pub const PORTSC_WRC: u32 = 1 << 19;
pub const PORTSC_OCC: u32 = 1 << 20;
pub const PORTSC_PRC: u32 = 1 << 21;
pub const PORTSC_PLC: u32 = 1 << 22;
pub const PORTSC_CEC: u32 = 1 << 23;
pub const PORTSC_CAS: u32 = 1 << 24;
pub const PORTSC_WCE: u32 = 1 << 25;
pub const PORTSC_WDE: u32 = 1 << 26;
pub const PORTSC_WOE: u32 = 1 << 27;
pub const PORTSC_DR: u32 = 1 << 30;
pub const PORTSC_WPR: u32 = 1 << 31;
pub const PORTSC_CHANGE_BITS: u32 =
    PORTSC_CSC | PORTSC_PEC | PORTSC_WRC | PORTSC_OCC | PORTSC_PRC | PORTSC_PLC | PORTSC_CEC;

/// USBLEGSUP capability identifier.
pub const EXT_CAP_LEGACY_SUPPORT: u32 = 0x0002;
/// PCI config space USBLEGSUP offset when no extended capability list exists.
pub const PCI_USBLEGSUP: u8 = 0xDC;

/// Size of one Transfer Request Block in bytes.
pub const TRB_BYTES: usize = 16;
/// Total TRBs in one command ring, including its Link TRB.
pub const COMMAND_RING_TRBS: usize = 16;
/// Total TRBs in one transfer ring, including its Link TRB.
pub const TRANSFER_RING_TRBS: usize = 32;
/// TRBs in one event ring segment.
pub const EVENT_RING_TRBS: usize = 32;
/// Maximum ports supported by one controller object.
pub const MAX_PORTS: usize = 255;
/// Maximum slots supported by the xHCI specification.
pub const MAX_SLOTS: usize = 255;
/// Bounded polling iterations for controller register transitions.
pub const MMIO_POLL_LIMIT: usize = 2000;

// TRB types.
pub const TRB_NORMAL: u8 = 1;
pub const TRB_SETUP_STAGE: u8 = 2;
pub const TRB_DATA_STAGE: u8 = 3;
pub const TRB_STATUS_STAGE: u8 = 4;
pub const TRB_LINK: u8 = 6;
pub const TRB_ENABLE_SLOT: u8 = 9;
pub const TRB_DISABLE_SLOT: u8 = 10;
pub const TRB_ADDRESS_DEVICE: u8 = 11;
pub const TRB_CONFIGURE_ENDPOINT: u8 = 12;
pub const TRB_EVALUATE_CONTEXT: u8 = 13;
pub const TRB_RESET_ENDPOINT: u8 = 14;
pub const TRB_STOP_ENDPOINT: u8 = 15;
pub const TRB_SET_TR_DEQUEUE: u8 = 16;
pub const TRB_RESET_DEVICE: u8 = 17;
pub const TRB_NO_OP_CMD: u8 = 23;
pub const TRB_TRANSFER_EVENT: u8 = 32;
pub const TRB_COMMAND_COMPLETION: u8 = 33;
pub const TRB_PORT_STATUS_CHANGE: u8 = 34;
pub const TRB_HOST_CONTROLLER_EVENT: u8 = 37;
pub const TRB_MFINDEX_WRAP: u8 = 40;

// TRB control bits.
pub const TRB_CYCLE: u32 = 1 << 0;
pub const TRB_ENT: u32 = 1 << 1;
pub const TRB_ISP: u32 = 1 << 2;
pub const TRB_CHAIN: u32 = 1 << 4;
pub const TRB_IOC: u32 = 1 << 5;
pub const TRB_IDT: u32 = 1 << 6;
pub const TRB_BEI: u32 = 1 << 9;
pub const TRB_TYPE_SHIFT: u32 = 10;
pub const TRB_DIR_IN: u32 = 1 << 16;
pub const TRB_TRT_SHIFT: u32 = 16;

/// Command completion codes used by the driver.
pub const COMPLETION_SUCCESS: u8 = 1;
pub const COMPLETION_SHORT_PACKET: u8 = 13;
pub const COMPLETION_STALL: u8 = 6;
pub const COMPLETION_RING_FULL: u8 = 34;

/// Endpoint context types.
pub const EP_TYPE_CONTROL: u8 = 4;
pub const EP_TYPE_INTERRUPT_IN: u8 = 7;

/// USB descriptor types.
pub const USB_DESC_DEVICE: u8 = 1;
pub const USB_DESC_CONFIGURATION: u8 = 2;
pub const USB_DESC_INTERFACE: u8 = 4;
pub const USB_DESC_ENDPOINT: u8 = 5;

/// HID class codes.
pub const USB_CLASS_HID: u8 = 3;
pub const USB_HID_SUBCLASS_BOOT: u8 = 1;
pub const USB_HID_PROTOCOL_KEYBOARD: u8 = 1;
pub const USB_HID_PROTOCOL_MOUSE: u8 = 2;

// Standard requests.
pub const USB_REQ_GET_DESCRIPTOR: u8 = 0x06;
pub const USB_REQ_SET_CONFIGURATION: u8 = 0x09;
pub const USB_REQ_SET_IDLE: u8 = 0x0A;
pub const USB_REQ_SET_PROTOCOL: u8 = 0x0B;

/// Driver error type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum XhciError {
    /// Capability registers are internally inconsistent or unsupported.
    InvalidCapability,
    /// The controller is not an xHCI 1.x controller.
    UnsupportedVersion,
    /// No interrupter or no root-hub port is reported.
    MissingResource,
    /// A register transition did not complete within the bounded polling limit.
    Timeout,
    /// The controller halted unexpectedly.
    ControllerHalted,
    /// The controller reports a host-controller or host-system error.
    ControllerError,
    /// The controller is not ready for the requested state transition.
    NotReady,
    /// The controller is not running.
    NotRunning,
    /// The controller is already running or configured.
    AlreadyRunning,
    /// Ring addresses or memory regions are invalid or overlap.
    InvalidRings,
    /// A slot identifier is outside the controller range.
    InvalidSlot,
    /// A port identifier is outside the controller range.
    InvalidPort,
    /// No device is connected to the port.
    NotConnected,
    /// The port reset did not enable the port or timed out.
    ResetFailed,
    /// The command or transfer ring has no producer slot available.
    RingFull,
    /// DMA memory access failed.
    DmaFault,
    /// An event TRB had an impossible type or field.
    MalformedEvent,
    /// A USB descriptor or setup request was malformed.
    MalformedDescriptor,
    /// The legacy BIOS handoff did not complete.
    HandoffTimeout,
}

impl XhciError {
    /// Returns a short diagnostic description.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidCapability => "the xHCI capability registers are invalid",
            Self::UnsupportedVersion => "the controller is not an xHCI 1.x controller",
            Self::MissingResource => "the controller reports no interrupter or port",
            Self::Timeout => "the xHCI register transition timed out",
            Self::ControllerHalted => "the xHCI controller is halted",
            Self::ControllerError => "the xHCI controller reported an error",
            Self::NotReady => "the xHCI controller is not ready",
            Self::NotRunning => "the xHCI controller is not running",
            Self::AlreadyRunning => "the xHCI controller is already running",
            Self::InvalidRings => "the xHCI ring memory layout is invalid",
            Self::InvalidSlot => "the xHCI slot identifier is invalid",
            Self::InvalidPort => "the xHCI port identifier is invalid",
            Self::NotConnected => "no USB device is connected to the port",
            Self::ResetFailed => "the USB port reset failed",
            Self::RingFull => "the xHCI ring has no free producer slot",
            Self::DmaFault => "an xHCI DMA access failed",
            Self::MalformedEvent => "the xHCI event TRB is malformed",
            Self::MalformedDescriptor => "the USB descriptor is malformed",
            Self::HandoffTimeout => "the legacy BIOS did not release the controller",
        }
    }
}

/// Controller lifecycle observed by the driver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControllerState {
    /// Probed, not reset or configured.
    Probed,
    /// Reset complete, rings not configured.
    Reset,
    /// Rings configured and the controller is running.
    Running,
    /// Stopped with RS cleared.
    Stopped,
    /// A HCE or contained fault stopped normal operation.
    Faulted,
}

/// Legacy handoff result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HandoffResult {
    /// No legacy support capability was present.
    NotPresent,
    /// The BIOS semaphore was already clear.
    AlreadyOwned,
    /// The OS took ownership and the BIOS semaphore cleared.
    Acquired,
}

/// Decoded port status and change bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortStatus {
    /// Raw `PORTSC` value.
    pub raw: u32,
    /// Device connected (`CCS`).
    pub connected: bool,
    /// Port enabled (`PED`).
    pub enabled: bool,
    /// Port reset in progress (`PR`).
    pub resetting: bool,
    /// Port power is enabled (`PP`).
    pub powered: bool,
    /// Link state (`PLS`).
    pub link_state: u8,
    /// Connect status changed (`CSC`).
    pub connect_changed: bool,
    /// Port reset changed (`PRC`).
    pub reset_changed: bool,
    /// Any write-one-to-clear change bit is set.
    pub has_change: bool,
}

/// Observed connect/disconnect transition for a port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PortTransition {
    /// No change since the last observation.
    Unchanged,
    /// A device became connected.
    Connected,
    /// A device was disconnected.
    Disconnected,
}

/// One 16-byte Transfer Request Block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Trb {
    /// Parameter field.
    pub parameter: u64,
    /// Status field.
    pub status: u32,
    /// Control field.
    pub control: u32,
}

impl Trb {
    /// Creates a zero TRB.
    pub const fn zero() -> Self {
        Self {
            parameter: 0,
            status: 0,
            control: 0,
        }
    }

    /// Builds one TRB with the given type, cycle and extra control bits.
    pub const fn new(parameter: u64, status: u32, trb_type: u8, flags: u32) -> Self {
        Self {
            parameter,
            status,
            control: (flags & !(0x3f << TRB_TYPE_SHIFT)) | ((trb_type as u32) << TRB_TYPE_SHIFT),
        }
    }

    /// Decodes one TRB from 16 little-endian bytes.
    pub fn from_bytes(bytes: &[u8; TRB_BYTES]) -> Self {
        let parameter = u64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
        let status = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let control = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        Self {
            parameter,
            status,
            control,
        }
    }

    /// Encodes this TRB as 16 little-endian bytes.
    pub fn to_bytes(self) -> [u8; TRB_BYTES] {
        let mut bytes = [0u8; TRB_BYTES];
        bytes[0..8].copy_from_slice(&self.parameter.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.status.to_le_bytes());
        bytes[12..16].copy_from_slice(&self.control.to_le_bytes());
        bytes
    }

    /// Returns the cycle state bit.
    pub const fn cycle(self) -> bool {
        self.control & TRB_CYCLE != 0
    }

    /// Sets or clears the cycle bit.
    pub fn set_cycle(&mut self, cycle: bool) {
        if cycle {
            self.control |= TRB_CYCLE;
        } else {
            self.control &= !TRB_CYCLE;
        }
    }

    /// Returns the six-bit TRB type.
    pub const fn kind(self) -> u8 {
        ((self.control >> TRB_TYPE_SHIFT) & 0x3f) as u8
    }
}

/// Producer ring state for command and transfer rings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProducerRing {
    /// Physical base address of the ring.
    pub base: u64,
    /// Total TRBs including the terminal Link TRB.
    pub total_trbs: u16,
    /// Next usable producer index.
    pub enqueue: u16,
    /// Producer cycle state.
    pub cycle: bool,
    /// Number of TRBs queued since initialization.
    pub queued: u32,
}

impl ProducerRing {
    /// Number of usable TRBs before the Link TRB.
    pub const fn usable(&self) -> u16 {
        self.total_trbs.saturating_sub(1)
    }

    /// Initializes a ring in DMA memory and writes its Link TRB.
    pub fn initialize<D: DmaMemory>(
        base: u64,
        total_trbs: u16,
        dma: &mut D,
        cycle: bool,
    ) -> Result<Self, XhciError> {
        if base == 0
            || total_trbs < 2
            || !base.is_multiple_of(64)
            || !dma.fill(base, usize::from(total_trbs) * TRB_BYTES, 0)
        {
            return Err(XhciError::InvalidRings);
        }
        let link_index = total_trbs - 1;
        let link = Trb::new(
            0,
            0,
            TRB_LINK,
            TRB_CYCLE | (1 << 1), // Toggle Cycle
        );
        write_trb(dma, base, link_index, link)?;
        Ok(Self {
            base,
            total_trbs,
            enqueue: 0,
            cycle,
            queued: 0,
        })
    }

    /// Writes one TRB into the ring, wrapping over the Link TRB.
    ///
    /// The caller is responsible for checking ring-full conditions. Every
    /// queued TRB receives the current producer cycle state.
    pub fn push<D: DmaMemory>(&mut self, dma: &mut D, mut trb: Trb) -> Result<u64, XhciError> {
        if self.total_trbs < 2 {
            return Err(XhciError::InvalidRings);
        }
        if self.enqueue >= self.total_trbs - 1 {
            // Skip the Link TRB, toggle the producer cycle, and restart at 0.
            self.enqueue = 0;
            self.cycle = !self.cycle;
        }
        trb.set_cycle(self.cycle);
        let trb_phys = self
            .base
            .checked_add(u64::from(self.enqueue) * TRB_BYTES as u64)
            .ok_or(XhciError::InvalidRings)?;
        write_trb(dma, self.base, self.enqueue, trb)?;
        self.enqueue += 1;
        self.queued = self.queued.saturating_add(1);
        Ok(trb_phys)
    }

    /// Returns the physical address of the next producer slot.
    pub fn enqueue_address(&self) -> Option<u64> {
        if self.enqueue >= self.total_trbs.saturating_sub(1) {
            return None;
        }
        self.base
            .checked_add(u64::from(self.enqueue) * TRB_BYTES as u64)
    }
}

fn write_trb<D: DmaMemory>(dma: &mut D, base: u64, index: u16, trb: Trb) -> Result<(), XhciError> {
    let address = base
        .checked_add(u64::from(index) * TRB_BYTES as u64)
        .ok_or(XhciError::DmaFault)?;
    if dma.write_bytes(address, &trb.to_bytes()) {
        Ok(())
    } else {
        Err(XhciError::DmaFault)
    }
}

/// Physical memory regions configured for one controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct XhciMemory {
    /// Device Context Base Address Array.
    pub dcbaa: u64,
    /// Command ring base.
    pub command_ring: u64,
    /// Event Ring Segment Table base.
    pub event_ring_segment_table: u64,
    /// Event ring base.
    pub event_ring: u64,
}

impl XhciMemory {
    fn validate(&self, address_limit_4g: bool) -> Result<(), XhciError> {
        let regions = [
            (self.dcbaa, (MAX_SLOTS + 1) * 8),
            (self.command_ring, COMMAND_RING_TRBS * TRB_BYTES),
            (self.event_ring_segment_table, 16),
            (self.event_ring, EVENT_RING_TRBS * TRB_BYTES),
        ];
        for (index, (base, size)) in regions.iter().copied().enumerate() {
            if base == 0 || !base.is_multiple_of(64) || !(size as u64).is_multiple_of(16) {
                return Err(XhciError::InvalidRings);
            }
            let end = base
                .checked_add(size as u64)
                .ok_or(XhciError::InvalidRings)?;
            if address_limit_4g && end > 0x1_0000_0000 {
                return Err(XhciError::InvalidRings);
            }
            for (other_base, other_size) in regions.iter().copied().skip(index + 1) {
                let other_end = other_base
                    .checked_add(other_size as u64)
                    .ok_or(XhciError::InvalidRings)?;
                if base < other_end && other_base < end {
                    return Err(XhciError::InvalidRings);
                }
            }
        }
        Ok(())
    }
}

/// Decoded xHCI event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum XhciEvent {
    /// Command completion event.
    CommandCompletion {
        /// Command TRB pointer reported by the controller.
        command_trb: u64,
        /// Completion code.
        completion_code: u8,
        /// Slot identifier from the event control field.
        slot_id: u8,
    },
    /// Transfer event.
    Transfer {
        /// Completed transfer TRB pointer.
        trb_pointer: u64,
        /// Residual transfer length in bytes.
        residual_length: u32,
        /// Completion code.
        completion_code: u8,
        /// Endpoint identifier.
        endpoint_id: u8,
        /// Slot identifier.
        slot_id: u8,
    },
    /// Port status change event.
    PortStatusChange {
        /// Port identifier.
        port_id: u8,
    },
    /// Host-controller event.
    HostControllerEvent {
        /// Completion code.
        completion_code: u8,
    },
    /// Event type outside the bounded handled set.
    Unknown {
        /// Raw TRB type.
        trb_type: u8,
    },
}

/// Decodes one event TRB without advancing controller state.
pub fn decode_event(trb: Trb) -> Result<XhciEvent, XhciError> {
    match trb.kind() {
        TRB_COMMAND_COMPLETION => Ok(XhciEvent::CommandCompletion {
            command_trb: trb.parameter,
            completion_code: (trb.status >> 24) as u8,
            slot_id: (trb.control >> 24) as u8,
        }),
        TRB_TRANSFER_EVENT => Ok(XhciEvent::Transfer {
            trb_pointer: trb.parameter,
            residual_length: trb.status & 0x00ff_ffff,
            completion_code: (trb.status >> 24) as u8,
            endpoint_id: ((trb.control >> 16) & 0x1f) as u8,
            slot_id: (trb.control >> 24) as u8,
        }),
        TRB_PORT_STATUS_CHANGE => Ok(XhciEvent::PortStatusChange {
            port_id: ((trb.parameter >> 24) & 0xff) as u8,
        }),
        TRB_HOST_CONTROLLER_EVENT => Ok(XhciEvent::HostControllerEvent {
            completion_code: (trb.status >> 24) as u8,
        }),
        other if other == TRB_MFINDEX_WRAP => Ok(XhciEvent::Unknown { trb_type: other }),
        _ => Err(XhciError::MalformedEvent),
    }
}

/// USB device descriptor fields used for enumeration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceDescriptor {
    /// USB specification release in BCD format.
    pub usb_version: u16,
    /// Device class code.
    pub class: u8,
    /// Device subclass code.
    pub subclass: u8,
    /// Device protocol code.
    pub protocol: u8,
    /// Maximum packet size for endpoint zero.
    pub max_packet_size0: u8,
    /// Vendor identifier.
    pub vendor_id: u16,
    /// Product identifier.
    pub product_id: u16,
    /// Number of configurations.
    pub num_configurations: u8,
}

/// HID boot protocol selected by an interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HidBootProtocol {
    /// Boot keyboard protocol 1.
    Keyboard,
    /// Boot mouse protocol 2.
    Mouse,
}

/// One HID boot interface discovered in a configuration descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HidBootInterface {
    /// `bConfigurationValue` of the owning configuration.
    pub configuration_value: u8,
    /// `bInterfaceNumber`.
    pub interface_number: u8,
    /// Boot protocol.
    pub protocol: HidBootProtocol,
    /// Interrupt IN endpoint address (bit 7 set).
    pub interrupt_in_endpoint: u8,
    /// Interrupt IN maximum packet size.
    pub max_packet_size: u16,
    /// Poll interval in frames/microframes.
    pub interval: u8,
}

/// Top-level configuration descriptor summary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConfigurationInfo {
    /// `bConfigurationValue`.
    pub configuration_value: u8,
    /// Total bytes covered by the configuration.
    pub total_length: u16,
    /// Number of interface descriptors seen.
    pub interfaces: u8,
    /// Number of HID boot interfaces found.
    pub hid_boot_count: u8,
    /// First four HID boot interfaces.
    pub hid_boot: [Option<HidBootInterface>; 4],
}

impl ConfigurationInfo {
    const EMPTY: Self = Self {
        configuration_value: 0,
        total_length: 0,
        interfaces: 0,
        hid_boot_count: 0,
        hid_boot: [None; 4],
    };
}

/// Strict USB 2.0 device descriptor parser.
pub fn parse_device_descriptor(bytes: &[u8]) -> Result<DeviceDescriptor, XhciError> {
    if bytes.len() < 18 || bytes[0] != 18 || bytes[1] != USB_DESC_DEVICE {
        return Err(XhciError::MalformedDescriptor);
    }
    let max_packet_size0 = bytes[7];
    if !matches!(max_packet_size0, 8 | 16 | 32 | 64) {
        return Err(XhciError::MalformedDescriptor);
    }
    if bytes[17] == 0 {
        return Err(XhciError::MalformedDescriptor);
    }
    if u16::from_le_bytes([bytes[2], bytes[3]]) < 0x0110 {
        return Err(XhciError::MalformedDescriptor);
    }
    Ok(DeviceDescriptor {
        usb_version: u16::from_le_bytes([bytes[2], bytes[3]]),
        class: bytes[4],
        subclass: bytes[5],
        protocol: bytes[6],
        max_packet_size0,
        vendor_id: u16::from_le_bytes([bytes[8], bytes[9]]),
        product_id: u16::from_le_bytes([bytes[10], bytes[11]]),
        num_configurations: bytes[17],
    })
}

/// Strict USB configuration descriptor parser for HID boot interfaces.
type PendingEndpoint = (u8, u16, u8);
type PendingInterface = (u8, HidBootProtocol, Option<PendingEndpoint>);

pub fn parse_configuration_descriptor(bytes: &[u8]) -> Result<ConfigurationInfo, XhciError> {
    if bytes.len() < 9 || bytes[0] < 9 || bytes[1] != USB_DESC_CONFIGURATION {
        return Err(XhciError::MalformedDescriptor);
    }
    let total_length = usize::from(u16::from_le_bytes([bytes[2], bytes[3]]));
    if total_length < 9 || total_length > bytes.len() || total_length < usize::from(bytes[0]) {
        return Err(XhciError::MalformedDescriptor);
    }

    let mut info = ConfigurationInfo::EMPTY;
    info.total_length = total_length as u16;
    info.configuration_value = bytes[5];
    if info.configuration_value == 0 {
        return Err(XhciError::MalformedDescriptor);
    }

    let mut offset = 0usize;
    let mut current_interface: Option<PendingInterface> = None;
    while offset < total_length {
        if offset + 2 > total_length {
            return Err(XhciError::MalformedDescriptor);
        }
        let length = usize::from(bytes[offset]);
        let descriptor_type = bytes[offset + 1];
        if length < 2 || offset + length > total_length {
            return Err(XhciError::MalformedDescriptor);
        }
        match descriptor_type {
            USB_DESC_INTERFACE => {
                flush_hid_interface(&mut info, &mut current_interface)?;
                if length < 9 {
                    return Err(XhciError::MalformedDescriptor);
                }
                info.interfaces = info.interfaces.saturating_add(1);
                let interface_number = bytes[offset + 2];
                let class = bytes[offset + 5];
                let subclass = bytes[offset + 6];
                let protocol = bytes[offset + 7];
                if class == USB_CLASS_HID && subclass == USB_HID_SUBCLASS_BOOT {
                    let boot = match protocol {
                        USB_HID_PROTOCOL_KEYBOARD => Some(HidBootProtocol::Keyboard),
                        USB_HID_PROTOCOL_MOUSE => Some(HidBootProtocol::Mouse),
                        _ => None,
                    };
                    if let Some(boot) = boot {
                        current_interface = Some((interface_number, boot, None));
                    }
                }
            }
            USB_DESC_ENDPOINT => {
                if length < 7 {
                    return Err(XhciError::MalformedDescriptor);
                }
                let address = bytes[offset + 2];
                let attributes = bytes[offset + 3];
                let max_packet = u16::from_le_bytes([bytes[offset + 4], bytes[offset + 5]]);
                let interval = bytes[offset + 6];
                let transfer_type = attributes & 0x03;
                let is_interrupt_in =
                    transfer_type == 3 && address & 0x80 != 0 && address & 0x0f != 0;
                if let Some((_, _, endpoint)) = current_interface.as_mut()
                    && is_interrupt_in
                    && endpoint.is_none()
                {
                    if max_packet == 0 || max_packet > 1024 || interval == 0 {
                        return Err(XhciError::MalformedDescriptor);
                    }
                    *endpoint = Some((address, max_packet, interval));
                }
            }
            _ => {}
        }
        offset += length;
    }
    flush_hid_interface(&mut info, &mut current_interface)?;

    if info.interfaces == 0 {
        return Err(XhciError::MalformedDescriptor);
    }
    // A HID boot interface without an interrupt IN endpoint is unusable and
    // treated as malformed rather than silently ignored.
    if info.hid_boot_count > 0 && info.hid_boot.iter().flatten().count() == 0 {
        return Err(XhciError::MalformedDescriptor);
    }
    Ok(info)
}

fn flush_hid_interface(
    info: &mut ConfigurationInfo,
    current: &mut Option<PendingInterface>,
) -> Result<(), XhciError> {
    let Some((interface_number, protocol, endpoint)) = current.take() else {
        return Ok(());
    };
    let Some((interrupt_in_endpoint, max_packet_size, interval)) = endpoint else {
        return Err(XhciError::MalformedDescriptor);
    };
    let slot = usize::from(info.hid_boot_count);
    if slot >= info.hid_boot.len() {
        return Err(XhciError::MalformedDescriptor);
    }
    info.hid_boot[slot] = Some(HidBootInterface {
        configuration_value: info.configuration_value,
        interface_number,
        protocol,
        interrupt_in_endpoint,
        max_packet_size,
        interval,
    });
    info.hid_boot_count += 1;
    Ok(())
}

/// Builds one eight-byte USB setup packet.
pub const fn setup_packet(
    request_type: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
) -> [u8; 8] {
    [
        request_type,
        request,
        value as u8,
        (value >> 8) as u8,
        index as u8,
        (index >> 8) as u8,
        length as u8,
        (length >> 8) as u8,
    ]
}

/// Builds `GET_DESCRIPTOR` (device-to-host).
pub const fn setup_get_descriptor(
    descriptor_type: u8,
    descriptor_index: u8,
    length: u16,
) -> [u8; 8] {
    setup_packet(
        0x80,
        USB_REQ_GET_DESCRIPTOR,
        ((descriptor_type as u16) << 8) | descriptor_index as u16,
        0,
        length,
    )
}

/// Builds `SET_CONFIGURATION` (host-to-device, no data stage).
pub const fn setup_set_configuration(configuration_value: u8) -> [u8; 8] {
    setup_packet(
        0x00,
        USB_REQ_SET_CONFIGURATION,
        configuration_value as u16,
        0,
        0,
    )
}

/// Builds HID `SET_IDLE` (host-to-device, no data stage).
pub const fn setup_set_idle(interface: u8, duration: u8) -> [u8; 8] {
    setup_packet(
        0x21,
        USB_REQ_SET_IDLE,
        (duration as u16) << 8,
        interface as u16,
        0,
    )
}

/// Builds HID `SET_PROTOCOL` (host-to-device, no data stage).
pub const fn setup_set_protocol(interface: u8, boot_protocol: bool) -> [u8; 8] {
    setup_packet(
        0x21,
        USB_REQ_SET_PROTOCOL,
        if boot_protocol { 0 } else { 1 },
        interface as u16,
        0,
    )
}

/// Returns the xHCI doorbell target (DCI) for an endpoint number and direction.
pub const fn doorbell_target(endpoint_number: u8, direction_in: bool) -> u8 {
    let base = endpoint_number.saturating_mul(2);
    if direction_in {
        if base == 0 { 1 } else { base + 1 }
    } else if base == 0 {
        1
    } else {
        base
    }
}

/// Encodes one Setup Stage TRB.
pub fn setup_stage_trb(setup: &[u8; 8], has_data: bool, data_in: bool) -> Trb {
    let parameter = u64::from_le_bytes(*setup);
    let transfer_type = if !has_data {
        0u32
    } else if data_in {
        3u32
    } else {
        2u32
    };
    let control = TRB_IDT | TRB_CHAIN | ((transfer_type & 0x3) << TRB_TRT_SHIFT);
    Trb::new(parameter, 8, TRB_SETUP_STAGE, control)
}

/// Encodes one Data Stage TRB.
pub fn data_stage_trb(data_phys: u64, length: usize, data_in: bool) -> Result<Trb, XhciError> {
    if length == 0 || length > 0x1ffff {
        return Err(XhciError::MalformedDescriptor);
    }
    let mut control = TRB_CHAIN;
    if data_in {
        control |= TRB_DIR_IN | TRB_ISP;
    }
    Ok(Trb::new(
        data_phys,
        (length as u32) & 0x1ffff,
        TRB_DATA_STAGE,
        control,
    ))
}

/// Encodes one Status Stage TRB. Status direction is opposite the data stage
/// and IN when there is no data stage, per xHCI Table 4-7.
pub fn status_stage_trb(has_data: bool, data_in: bool) -> Trb {
    let status_in = !has_data || !data_in;
    let mut control = TRB_IOC;
    if status_in {
        control |= TRB_DIR_IN;
    }
    Trb::new(0, 0, TRB_STATUS_STAGE, control)
}

/// Encodes one Normal TRB for an interrupt-IN transfer.
pub fn interrupt_in_trb(buffer_phys: u64, length: usize) -> Result<Trb, XhciError> {
    if buffer_phys == 0 || length == 0 || length > 0x1ffff {
        return Err(XhciError::MalformedDescriptor);
    }
    Ok(Trb::new(
        buffer_phys,
        (length as u32) & 0x1ffff,
        TRB_NORMAL,
        TRB_IOC,
    ))
}

/// Encodes one Link TRB for a transfer ring.
pub fn link_trb() -> Trb {
    Trb::new(0, 0, TRB_LINK, 1 << 1)
}

/// Writes a 32-byte or 64-byte endpoint context.
#[allow(clippy::too_many_arguments)]
pub fn write_endpoint_context<D: DmaMemory>(
    dma: &mut D,
    address: u64,
    context_size: usize,
    endpoint_type: u8,
    max_packet_size: u16,
    interval: u8,
    tr_dequeue_phys: u64,
    max_burst: u8,
    error_count: u8,
) -> Result<(), XhciError> {
    if !matches!(context_size, 32 | 64) || !tr_dequeue_phys.is_multiple_of(16) {
        return Err(XhciError::InvalidRings);
    }
    let mut bytes = [0u8; 64];
    // DW0: endpoint state = Running (1) for endpoints after address/configure,
    // interval in bits 16..23.
    bytes[0..4].copy_from_slice(&(1u32 | (u32::from(interval) << 16)).to_le_bytes());
    // DW1: CErr bits 1..2, endpoint type bits 3..5, max burst 8..15,
    // max packet size 16..31.
    let dw1 = ((u32::from(error_count) & 0x3) << 1)
        | ((u32::from(endpoint_type) & 0x7) << 3)
        | (u32::from(max_burst) << 8)
        | (u32::from(max_packet_size) << 16);
    bytes[4..8].copy_from_slice(&dw1.to_le_bytes());
    let dequeue = tr_dequeue_phys | 1; // DCS = 1.
    bytes[8..16].copy_from_slice(&dequeue.to_le_bytes());
    // DW4: average TRB length (8 bytes for control/interrupt boot transfers).
    bytes[16..20].copy_from_slice(&8u32.to_le_bytes());
    if !dma.write_bytes(address, &bytes[..context_size]) {
        return Err(XhciError::DmaFault);
    }
    Ok(())
}

/// Writes the slot context and endpoint-zero context of an Input Context.
///
/// `input_context` points at the Input Control Context. The helper sets the
/// Add Context flags for Slot (bit 0) and EP0 (bit 1), initializes both
/// contexts, and returns without issuing a command.
#[allow(clippy::too_many_arguments)]
pub fn write_address_device_input_context<D: DmaMemory>(
    dma: &mut D,
    input_context: u64,
    context_size: usize,
    route_string: u32,
    speed: u8,
    root_port: u8,
    max_packet_size0: u16,
    ep0_ring_phys: u64,
) -> Result<(), XhciError> {
    if !matches!(context_size, 32 | 64)
        || !input_context.is_multiple_of(64)
        || !ep0_ring_phys.is_multiple_of(16)
        || route_string > 0x000f_ffff
        || root_port == 0
    {
        return Err(XhciError::InvalidRings);
    }
    let slot_offset = input_context + context_size as u64;
    let ep0_offset = slot_offset + context_size as u64;
    // Zero ICC, slot, and EP0 contexts.
    let clear_len = context_size * 2;
    if !dma.fill(input_context, clear_len, 0) {
        return Err(XhciError::DmaFault);
    }
    // Input Control Context: Add Context flags in DW1: A0 (slot) and A1 (EP0).
    if !dma.write_u32(input_context + 4, 0b11) {
        return Err(XhciError::DmaFault);
    }
    // Slot Context DW0: route string, speed, context entries = 1 (EP0 only).
    let slot_dw0 = (route_string & 0x000f_ffff) | (u32::from(speed) << 20) | (1u32 << 27);
    if !dma.write_u32(slot_offset, slot_dw0)
        || !dma.write_u32(slot_offset + 4, u32::from(root_port) << 16)
    {
        return Err(XhciError::DmaFault);
    }
    write_endpoint_context(
        dma,
        ep0_offset,
        context_size,
        EP_TYPE_CONTROL,
        max_packet_size0,
        0,
        ep0_ring_phys,
        0,
        3,
    )
}

/// Stateful xHCI controller driver facade.
#[derive(Clone, Copy, Debug)]
pub struct Xhci {
    caplength: u16,
    hciversion: u16,
    max_slots: u8,
    max_ports: u8,
    max_interrupters: u16,
    context_size: u8,
    ac64: bool,
    dboff: u32,
    rtsoff: u32,
    op_base: usize,
    rt_base: usize,
    db_base: usize,
    state: ControllerState,
    memory: Option<XhciMemory>,
    command_ring: Option<ProducerRing>,
    event_dequeue: u16,
    event_cycle: bool,
    port_cache: [u8; MAX_PORTS + 1],
    connect_events: u32,
    disconnect_events: u32,
    events_processed: u32,
    commands_submitted: u32,
}

impl Xhci {
    /// Probes the capability registers without changing controller state.
    pub fn probe<M: MmioAccess>(mmio: &mut M) -> Result<Self, XhciError> {
        let caplength = (mmio.read32(CAP_CAPLENGTH) & 0xff) as u16;
        let hciversion = (mmio.read32(CAP_CAPLENGTH) >> 16) as u16;
        let hcsparams1 = mmio.read32(CAP_HCSPARAMS1);
        let hccparams1 = mmio.read32(CAP_HCCPARAMS1);
        let dboff = mmio.read32(CAP_DBOFF);
        let rtsoff = mmio.read32(CAP_RTSOFF);

        if !(hciversion >> 8 == 1) {
            return Err(XhciError::UnsupportedVersion);
        }
        if caplength < 0x20 || !caplength.is_multiple_of(4) {
            return Err(XhciError::InvalidCapability);
        }
        let max_slots = (hcsparams1 & 0xff) as u8;
        let max_interrupters = ((hcsparams1 >> 8) & 0x7ff) as u16;
        let max_ports = ((hcsparams1 >> 24) & 0xff) as u8;
        if max_slots == 0 {
            return Err(XhciError::InvalidCapability);
        }
        if max_interrupters == 0 || max_ports == 0 {
            return Err(XhciError::MissingResource);
        }
        if dboff == 0 || rtsoff == 0 || !dboff.is_multiple_of(4) || !rtsoff.is_multiple_of(4) {
            return Err(XhciError::InvalidCapability);
        }
        if dboff < u32::from(caplength) || rtsoff < u32::from(caplength) {
            return Err(XhciError::InvalidCapability);
        }
        let op_base = usize::from(caplength);
        let rt_base = usize::try_from(rtsoff).map_err(|_| XhciError::InvalidCapability)?;
        let db_base = usize::try_from(dboff).map_err(|_| XhciError::InvalidCapability)?;
        let context_size = if hccparams1 & HCC_CSZ != 0 { 64 } else { 32 };

        Ok(Self {
            caplength,
            hciversion,
            max_slots,
            max_ports,
            max_interrupters,
            context_size,
            ac64: hccparams1 & HCC_AC64 != 0,
            dboff,
            rtsoff,
            op_base,
            rt_base,
            db_base,
            state: ControllerState::Probed,
            memory: None,
            command_ring: None,
            event_dequeue: 0,
            event_cycle: true,
            port_cache: [0; MAX_PORTS + 1],
            connect_events: 0,
            disconnect_events: 0,
            events_processed: 0,
            commands_submitted: 0,
        })
    }

    /// Returns the xHCI interface version word.
    pub const fn interface_version(&self) -> u16 {
        self.hciversion
    }

    /// Returns the capability-register length.
    pub const fn capability_length(&self) -> u16 {
        self.caplength
    }

    /// Returns the doorbell register offset from the BAR base.
    pub const fn doorbell_offset(&self) -> u32 {
        self.dboff
    }

    /// Returns the runtime register offset from the BAR base.
    pub const fn runtime_offset(&self) -> u32 {
        self.rtsoff
    }

    /// Returns the maximum slot count.
    pub const fn max_slots(&self) -> u8 {
        self.max_slots
    }

    /// Returns the root-hub port count.
    pub const fn max_ports(&self) -> u8 {
        self.max_ports
    }

    /// Returns the interrupter count.
    pub const fn max_interrupters(&self) -> u16 {
        self.max_interrupters
    }

    /// Returns the context size in bytes (32 or 64).
    pub const fn context_size(&self) -> u8 {
        self.context_size
    }

    /// Returns whether 64-bit DMA addresses are supported.
    pub const fn supports_64bit_dma(&self) -> bool {
        self.ac64
    }

    /// Returns the current controller lifecycle state.
    pub const fn state(&self) -> ControllerState {
        self.state
    }

    /// Returns the number of observed connection events.
    pub const fn connect_events(&self) -> u32 {
        self.connect_events
    }

    /// Returns the number of observed disconnection events.
    pub const fn disconnect_events(&self) -> u32 {
        self.disconnect_events
    }

    /// Returns the number of processed event TRBs.
    pub const fn events_processed(&self) -> u32 {
        self.events_processed
    }

    /// Returns the number of submitted commands.
    pub const fn commands_submitted(&self) -> u32 {
        self.commands_submitted
    }

    fn operational(&self, offset: usize) -> usize {
        self.op_base + offset
    }

    fn runtime(&self, offset: usize) -> usize {
        self.rt_base + offset
    }

    fn doorbell(&self, index: u32) -> usize {
        self.db_base + (index as usize) * 4
    }

    /// Takes ownership from a legacy BIOS if the capability is present.
    ///
    /// The capability walk is bounded to 64 entries and detects loops.
    pub fn take_legacy_handoff<M: MmioAccess>(
        &self,
        mmio: &mut M,
    ) -> Result<HandoffResult, XhciError> {
        let hccparams1 = mmio.read32(CAP_HCCPARAMS1);
        let mut offset = usize::try_from((hccparams1 >> 16) & 0xffff)
            .map_err(|_| XhciError::InvalidCapability)?
            * 4;
        if offset == 0 {
            return Ok(HandoffResult::NotPresent);
        }
        for _ in 0..64 {
            if offset % 4 != 0 || offset > 0x0010_0000 {
                return Err(XhciError::InvalidCapability);
            }
            let header = mmio.read32(offset);
            let id = header & 0xff;
            let next = ((header >> 8) & 0xff) as usize * 4;
            if id == EXT_CAP_LEGACY_SUPPORT {
                let support = mmio.read32(offset);
                let bios = support & (1 << 16) != 0;
                if !bios {
                    return Ok(HandoffResult::AlreadyOwned);
                }
                mmio.write32(offset, support | (1 << 24));
                for _ in 0..MMIO_POLL_LIMIT {
                    if mmio.read32(offset) & (1 << 16) == 0 {
                        return Ok(HandoffResult::Acquired);
                    }
                }
                return Err(XhciError::HandoffTimeout);
            }
            if next == 0 {
                break;
            }
            offset = offset
                .checked_add(next)
                .ok_or(XhciError::InvalidCapability)?;
        }
        Ok(HandoffResult::NotPresent)
    }

    fn wait_halted<M: MmioAccess>(&self, mmio: &mut M) -> Result<(), XhciError> {
        for _ in 0..MMIO_POLL_LIMIT {
            let status = mmio.read32(self.operational(OP_USBSTS));
            if status & USBSTS_HCE != 0 {
                return Err(XhciError::ControllerError);
            }
            if status & USBSTS_HCH != 0 {
                return Ok(());
            }
        }
        Err(XhciError::Timeout)
    }

    fn wait_running<M: MmioAccess>(&self, mmio: &mut M) -> Result<(), XhciError> {
        for _ in 0..MMIO_POLL_LIMIT {
            let status = mmio.read32(self.operational(OP_USBSTS));
            if status & USBSTS_HCE != 0 {
                return Err(XhciError::ControllerError);
            }
            if status & USBSTS_HCH == 0 && status & USBSTS_CNR == 0 {
                return Ok(());
            }
        }
        Err(XhciError::Timeout)
    }

    /// Resets the controller and verifies it becomes ready.
    pub fn reset<M: MmioAccess>(&mut self, mmio: &mut M) -> Result<(), XhciError> {
        if matches!(
            self.state,
            ControllerState::Probed
                | ControllerState::Reset
                | ControllerState::Running
                | ControllerState::Stopped
                | ControllerState::Faulted
        ) {
            // Stop first whenever the controller is running.
            mmio.write32(self.operational(OP_USBCMD), 0);
            if self.wait_halted(mmio).is_err() {
                self.state = ControllerState::Faulted;
                return Err(XhciError::Timeout);
            }
            mmio.write32(self.operational(OP_USBCMD), USBCMD_HCRST);
            let mut reset_done = false;
            for _ in 0..MMIO_POLL_LIMIT {
                if mmio.read32(self.operational(OP_USBCMD)) & USBCMD_HCRST == 0 {
                    reset_done = true;
                    break;
                }
            }
            if !reset_done {
                self.state = ControllerState::Faulted;
                return Err(XhciError::Timeout);
            }
            let mut ready = false;
            for _ in 0..MMIO_POLL_LIMIT {
                let status = mmio.read32(self.operational(OP_USBSTS));
                if status & USBSTS_HCE != 0 {
                    self.state = ControllerState::Faulted;
                    return Err(XhciError::ControllerError);
                }
                if status & USBSTS_CNR == 0 {
                    ready = true;
                    break;
                }
            }
            if !ready {
                self.state = ControllerState::Faulted;
                return Err(XhciError::NotReady);
            }
            mmio.write32(
                self.operational(OP_USBSTS),
                USBSTS_HSE
                    | USBSTS_EINT
                    | USBSTS_PCD
                    | USBSTS_SSS
                    | USBSTS_RSS
                    | USBSTS_SRE
                    | USBSTS_HCE,
            );
            mmio.write32(self.operational(OP_CONFIG), u32::from(self.max_slots));
            self.memory = None;
            self.command_ring = None;
            self.event_dequeue = 0;
            self.event_cycle = true;
            self.state = ControllerState::Reset;
            Ok(())
        } else {
            Err(XhciError::NotReady)
        }
    }

    /// Configures rings, starts the controller, and enters `Running`.
    pub fn configure<M: MmioAccess, D: DmaMemory>(
        &mut self,
        mmio: &mut M,
        dma: &mut D,
        memory: XhciMemory,
    ) -> Result<(), XhciError> {
        if self.state == ControllerState::Running {
            return Err(XhciError::AlreadyRunning);
        }
        if self.state != ControllerState::Reset {
            return Err(XhciError::NotReady);
        }
        memory.validate(!self.ac64)?;
        if !dma.fill(memory.dcbaa, (MAX_SLOTS + 1) * 8, 0) {
            return Err(XhciError::DmaFault);
        }
        let command_ring =
            ProducerRing::initialize(memory.command_ring, COMMAND_RING_TRBS as u16, dma, true)?;
        let erst = Trb::new(memory.event_ring, EVENT_RING_TRBS as u32, 0, 0);
        if !dma.write_bytes(memory.event_ring_segment_table, &erst.to_bytes()[..])
            || !dma.fill(memory.event_ring, EVENT_RING_TRBS * TRB_BYTES, 0)
        {
            return Err(XhciError::DmaFault);
        }
        mmio.write32(self.operational(OP_CONFIG), u32::from(self.max_slots));
        mmio.write64(self.operational(OP_DCBAAP), memory.dcbaa);
        mmio.write64(self.operational(OP_CRCR), memory.command_ring | 1);
        mmio.write32(self.runtime(RT_IR0_BASE + IR_ERSTSZ), 1);
        mmio.write64(
            self.runtime(RT_IR0_BASE + IR_ERSTBA),
            memory.event_ring_segment_table,
        );
        mmio.write64(self.runtime(RT_IR0_BASE + IR_ERDP), memory.event_ring);
        mmio.write32(self.runtime(RT_IR0_BASE + IR_IMOD), 0);
        mmio.write32(self.runtime(RT_IR0_BASE + IR_IMAN), IMAN_IE | IMAN_IP);
        mmio.write32(self.operational(OP_USBCMD), USBCMD_RS | USBCMD_INTE);
        if self.wait_running(mmio).is_err() {
            self.state = ControllerState::Faulted;
            return Err(XhciError::NotReady);
        }
        self.memory = Some(memory);
        self.command_ring = Some(command_ring);
        self.event_dequeue = 0;
        self.event_cycle = true;
        self.state = ControllerState::Running;
        Ok(())
    }

    /// Stops the controller and waits until it halts.
    pub fn stop<M: MmioAccess>(&mut self, mmio: &mut M) -> Result<(), XhciError> {
        if !matches!(
            self.state,
            ControllerState::Running | ControllerState::Faulted
        ) {
            return Err(XhciError::NotRunning);
        }
        mmio.write32(self.operational(OP_USBCMD), 0);
        if self.wait_halted(mmio).is_err() {
            self.state = ControllerState::Faulted;
            return Err(XhciError::Timeout);
        }
        self.state = ControllerState::Stopped;
        Ok(())
    }

    fn require_running(&self) -> Result<XhciMemory, XhciError> {
        if self.state != ControllerState::Running {
            return Err(XhciError::NotRunning);
        }
        self.memory.ok_or(XhciError::InvalidRings)
    }

    /// Submits one command TRB to the command ring and rings the host doorbell.
    pub fn submit_command<M: MmioAccess, D: DmaMemory>(
        &mut self,
        mmio: &mut M,
        dma: &mut D,
        trb: Trb,
    ) -> Result<u64, XhciError> {
        let _memory = self.require_running()?;
        let ring = self.command_ring.as_mut().ok_or(XhciError::InvalidRings)?;
        // At most `usable()` commands may be outstanding; a conservative
        // producer-only guard prevents overwriting unprocessed commands.
        if ring.enqueue >= ring.total_trbs.saturating_sub(1) {
            return Err(XhciError::RingFull);
        }
        let address = ring.push(dma, trb)?;
        self.commands_submitted = self.commands_submitted.saturating_add(1);
        mmio.write32(self.doorbell(0), 0);
        Ok(address)
    }

    /// Submits Enable Slot and returns the command ring address.
    pub fn submit_enable_slot<M: MmioAccess, D: DmaMemory>(
        &mut self,
        mmio: &mut M,
        dma: &mut D,
    ) -> Result<u64, XhciError> {
        let trb = Trb::new(0, 0, TRB_ENABLE_SLOT, 0);
        self.submit_command(mmio, dma, trb)
    }

    /// Submits Address Device for one slot.
    pub fn submit_address_device<M: MmioAccess, D: DmaMemory>(
        &mut self,
        mmio: &mut M,
        dma: &mut D,
        slot_id: u8,
        input_context: u64,
    ) -> Result<u64, XhciError> {
        if slot_id == 0 || slot_id > self.max_slots {
            return Err(XhciError::InvalidSlot);
        }
        if input_context == 0 || !input_context.is_multiple_of(64) {
            return Err(XhciError::InvalidRings);
        }
        let trb = Trb::new(
            input_context,
            0,
            TRB_ADDRESS_DEVICE,
            u32::from(slot_id) << 24,
        );
        self.submit_command(mmio, dma, trb)
    }

    /// Submits Configure Endpoint for one slot.
    pub fn submit_configure_endpoint<M: MmioAccess, D: DmaMemory>(
        &mut self,
        mmio: &mut M,
        dma: &mut D,
        slot_id: u8,
        input_context: u64,
    ) -> Result<u64, XhciError> {
        if slot_id == 0 || slot_id > self.max_slots {
            return Err(XhciError::InvalidSlot);
        }
        if input_context == 0 || !input_context.is_multiple_of(64) {
            return Err(XhciError::InvalidRings);
        }
        let trb = Trb::new(
            input_context,
            0,
            TRB_CONFIGURE_ENDPOINT,
            u32::from(slot_id) << 24,
        );
        self.submit_command(mmio, dma, trb)
    }

    /// Submits Disable Slot for one slot.
    pub fn submit_disable_slot<M: MmioAccess, D: DmaMemory>(
        &mut self,
        mmio: &mut M,
        dma: &mut D,
        slot_id: u8,
    ) -> Result<u64, XhciError> {
        if slot_id == 0 || slot_id > self.max_slots {
            return Err(XhciError::InvalidSlot);
        }
        let trb = Trb::new(0, 0, TRB_DISABLE_SLOT, u32::from(slot_id) << 24);
        self.submit_command(mmio, dma, trb)
    }

    /// Submits a No Op command (used for bounded controller liveness checks).
    pub fn submit_no_op<M: MmioAccess, D: DmaMemory>(
        &mut self,
        mmio: &mut M,
        dma: &mut D,
    ) -> Result<u64, XhciError> {
        self.submit_command(mmio, dma, Trb::new(0, 0, TRB_NO_OP_CMD, 0))
    }

    /// Consumes all currently ready events from the event ring.
    ///
    /// `output` receives at most its length events. The event ring dequeue
    /// pointer and EHB acknowledgement are written back to the controller.
    pub fn poll_events<M: MmioAccess, D: DmaMemory>(
        &mut self,
        mmio: &mut M,
        dma: &mut D,
        output: &mut [XhciEvent],
    ) -> Result<usize, XhciError> {
        let memory = self.require_running()?;
        let mut count = 0usize;
        while count < output.len() {
            let index = usize::from(self.event_dequeue);
            if index >= EVENT_RING_TRBS {
                return Err(XhciError::MalformedEvent);
            }
            let address = memory
                .event_ring
                .checked_add((index * TRB_BYTES) as u64)
                .ok_or(XhciError::DmaFault)?;
            let mut bytes = [0u8; TRB_BYTES];
            if !dma.read_bytes(address, &mut bytes) {
                return Err(XhciError::DmaFault);
            }
            let trb = Trb::from_bytes(&bytes);
            if trb.cycle() != self.event_cycle {
                break;
            }
            output[count] = decode_event(trb)?;
            count += 1;
            self.events_processed = self.events_processed.saturating_add(1);
            self.event_dequeue += 1;
            if usize::from(self.event_dequeue) >= EVENT_RING_TRBS {
                self.event_dequeue = 0;
                self.event_cycle = !self.event_cycle;
            }
        }
        if count > 0 {
            let dequeue = memory
                .event_ring
                .checked_add(u64::from(self.event_dequeue) * TRB_BYTES as u64)
                .ok_or(XhciError::DmaFault)?;
            mmio.write64(self.runtime(RT_IR0_BASE + IR_ERDP), dequeue);
            // Clear the Interrupt Pending bit (write-one-to-clear).
            let iman = mmio.read32(self.runtime(RT_IR0_BASE + IR_IMAN));
            mmio.write32(self.runtime(RT_IR0_BASE + IR_IMAN), iman | IMAN_IP);
            let status = mmio.read32(self.operational(OP_USBSTS));
            if status & USBSTS_HSE != 0 {
                self.state = ControllerState::Faulted;
                return Err(XhciError::ControllerError);
            }
        }
        Ok(count)
    }

    /// Reads and classifies one root-hub port.
    pub fn port_status<M: MmioAccess>(
        &self,
        mmio: &mut M,
        port: u8,
    ) -> Result<PortStatus, XhciError> {
        if port == 0 || port > self.max_ports {
            return Err(XhciError::InvalidPort);
        }
        let register =
            self.operational(OP_PORT_BASE + usize::from(port - 1) * OP_PORT_STRIDE + PORTSC);
        let raw = mmio.read32(register);
        Ok(port_status_from_raw(raw))
    }

    /// Observes one port and records connect/disconnect transitions.
    pub fn observe_port<M: MmioAccess>(
        &mut self,
        mmio: &mut M,
        port: u8,
    ) -> Result<(PortStatus, PortTransition), XhciError> {
        if port == 0 || port > self.max_ports {
            return Err(XhciError::InvalidPort);
        }
        let status = self.port_status(mmio, port)?;
        let bit = if status.connected { 1u8 } else { 0u8 };
        let previous = self.port_cache[usize::from(port)];
        self.port_cache[usize::from(port)] = bit;
        let transition = match (previous == 0, status.connected) {
            (true, true) => {
                self.connect_events = self.connect_events.saturating_add(1);
                PortTransition::Connected
            }
            (false, false) => {
                self.disconnect_events = self.disconnect_events.saturating_add(1);
                PortTransition::Disconnected
            }
            _ => PortTransition::Unchanged,
        };
        Ok((status, transition))
    }

    /// Clears write-one-to-clear change bits on one port.
    pub fn clear_port_changes<M: MmioAccess>(
        &self,
        mmio: &mut M,
        port: u8,
    ) -> Result<PortStatus, XhciError> {
        if port == 0 || port > self.max_ports {
            return Err(XhciError::InvalidPort);
        }
        let register =
            self.operational(OP_PORT_BASE + usize::from(port - 1) * OP_PORT_STRIDE + PORTSC);
        let raw = mmio.read32(register);
        let changes = raw & PORTSC_CHANGE_BITS;
        if changes != 0 {
            mmio.write32(register, raw | changes);
        }
        Ok(port_status_from_raw(mmio.read32(register)))
    }

    /// Starts a port reset by setting `PR`, preserving power and change bits.
    pub fn begin_port_reset<M: MmioAccess>(
        &self,
        mmio: &mut M,
        port: u8,
    ) -> Result<PortStatus, XhciError> {
        let status = self.port_status(mmio, port)?;
        if !status.connected {
            return Err(XhciError::NotConnected);
        }
        let register =
            self.operational(OP_PORT_BASE + usize::from(port - 1) * OP_PORT_STRIDE + PORTSC);
        let value = (status.raw & !PORTSC_CHANGE_BITS) | PORTSC_PR | PORTSC_PP;
        mmio.write32(register, value);
        self.port_status(mmio, port)
    }

    /// Polls one port reset to completion and clears change bits.
    pub fn finish_port_reset<M: MmioAccess>(
        &self,
        mmio: &mut M,
        port: u8,
    ) -> Result<PortStatus, XhciError> {
        if port == 0 || port > self.max_ports {
            return Err(XhciError::InvalidPort);
        }
        let register =
            self.operational(OP_PORT_BASE + usize::from(port - 1) * OP_PORT_STRIDE + PORTSC);
        for _ in 0..MMIO_POLL_LIMIT {
            let raw = mmio.read32(register);
            if raw & PORTSC_PR == 0 {
                if raw & PORTSC_PED == 0 {
                    return Err(XhciError::ResetFailed);
                }
                if raw & PORTSC_CHANGE_BITS != 0 {
                    mmio.write32(register, raw | (raw & PORTSC_CHANGE_BITS));
                }
                return Ok(port_status_from_raw(mmio.read32(register)));
            }
        }
        Err(XhciError::ResetFailed)
    }

    /// Writes one endpoint context into an input/output context area.
    pub fn write_ep_context<D: DmaMemory>(
        &self,
        dma: &mut D,
        address: u64,
        endpoint_type: u8,
        max_packet_size: u16,
        interval: u8,
        tr_dequeue_phys: u64,
    ) -> Result<(), XhciError> {
        write_endpoint_context(
            dma,
            address,
            usize::from(self.context_size),
            endpoint_type,
            max_packet_size,
            interval,
            tr_dequeue_phys,
            0,
            3,
        )
    }

    /// Writes an Address Device input context with this controller's context
    /// size.
    #[allow(clippy::too_many_arguments)]
    pub fn write_address_context<D: DmaMemory>(
        &self,
        dma: &mut D,
        input_context: u64,
        route_string: u32,
        speed: u8,
        root_port: u8,
        max_packet_size0: u16,
        ep0_ring_phys: u64,
    ) -> Result<(), XhciError> {
        write_address_device_input_context(
            dma,
            input_context,
            usize::from(self.context_size),
            route_string,
            speed,
            root_port,
            max_packet_size0,
            ep0_ring_phys,
        )
    }
}

impl PortStatus {
    /// Returns true when a device is connected and enabled.
    pub const fn ready(self) -> bool {
        self.connected && self.enabled
    }
}

fn port_status_from_raw(raw: u32) -> PortStatus {
    PortStatus {
        raw,
        connected: raw & PORTSC_CCS != 0,
        enabled: raw & PORTSC_PED != 0,
        resetting: raw & PORTSC_PR != 0,
        powered: raw & PORTSC_PP != 0,
        link_state: ((raw & PORTSC_PLS_MASK) >> 5) as u8,
        connect_changed: raw & PORTSC_CSC != 0,
        reset_changed: raw & PORTSC_PRC != 0,
        has_change: raw & PORTSC_CHANGE_BITS != 0,
    }
}

/// Writes a command-completion event into an event ring for host tests.
#[cfg(test)]
pub(crate) fn test_push_event<D: DmaMemory>(
    dma: &mut D,
    event_ring: u64,
    index: usize,
    cycle: bool,
    event: Trb,
) {
    let mut event = event;
    event.set_cycle(cycle);
    let address = event_ring + (index * TRB_BYTES) as u64;
    assert!(dma.write_bytes(address, &event.to_bytes()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dma_access::MmioAccess;
    use crate::dma_access::test_support::{TestDma, TestMmio};

    const MMIO_SIZE: usize = 0x4000;
    const DMA_BASE: u64 = 0x1000_0000;
    const DMA_SIZE: usize = 0x40_000;

    fn memory() -> XhciMemory {
        XhciMemory {
            dcbaa: DMA_BASE,
            command_ring: DMA_BASE + 0x1000,
            event_ring_segment_table: DMA_BASE + 0x2000,
            event_ring: DMA_BASE + 0x3000,
        }
    }

    /// Simulated controller MMIO with reset/halt and port RW1C semantics.
    struct CtrlMmio {
        inner: TestMmio<MMIO_SIZE>,
    }

    impl CtrlMmio {
        fn new() -> Self {
            let mut inner = TestMmio::<MMIO_SIZE>::new();
            inner.write32(CAP_CAPLENGTH, 0x40 | (0x0110 << 16));
            inner.write32(CAP_HCSPARAMS1, 32 | (4 << 8) | (4 << 24));
            inner.write32(CAP_HCCPARAMS1, HCC_AC64);
            inner.write32(CAP_DBOFF, 0x2000);
            inner.write32(CAP_RTSOFF, 0x1000);
            inner.write32(0x40 + OP_USBSTS, 0);
            Self { inner }
        }

        fn set_port(&mut self, port: u8, raw: u32) {
            let offset = 0x40 + OP_PORT_BASE + usize::from(port - 1) * OP_PORT_STRIDE;
            self.inner.write32(offset, raw);
        }
    }

    impl MmioAccess for CtrlMmio {
        fn read32(&mut self, offset: usize) -> u32 {
            self.inner.read32(offset)
        }

        fn write32(&mut self, offset: usize, value: u32) {
            let op = 0x40;
            if offset == op + OP_USBCMD {
                if value & USBCMD_HCRST != 0 {
                    self.inner.write32(offset, value & !USBCMD_HCRST);
                    let status = self.inner.read32(op + OP_USBSTS);
                    self.inner.write32(op + OP_USBSTS, status | USBSTS_HCH);
                } else {
                    self.inner.write32(offset, value);
                    let status = self.inner.read32(op + OP_USBSTS);
                    if value & USBCMD_RS != 0 {
                        self.inner.write32(op + OP_USBSTS, status & !USBSTS_HCH);
                    } else {
                        self.inner.write32(op + OP_USBSTS, status | USBSTS_HCH);
                    }
                }
                return;
            }
            if offset == op + OP_USBSTS {
                let old = self.inner.read32(offset);
                let clear = value
                    & (USBSTS_HSE
                        | USBSTS_EINT
                        | USBSTS_PCD
                        | USBSTS_SSS
                        | USBSTS_RSS
                        | USBSTS_SRE
                        | USBSTS_HCE);
                self.inner.write32(offset, old & !clear);
                return;
            }
            if offset >= op + OP_PORT_BASE
                && (offset - op - OP_PORT_BASE) % OP_PORT_STRIDE == PORTSC
            {
                let old = self.inner.read32(offset);
                let new = (value & !PORTSC_CHANGE_BITS) | (old & PORTSC_CHANGE_BITS & !value);
                self.inner.write32(offset, new);
                return;
            }
            self.inner.write32(offset, value);
        }
    }

    fn probed_mmio() -> CtrlMmio {
        CtrlMmio::new()
    }

    fn configured() -> (Xhci, CtrlMmio, TestDma) {
        let mut mmio = probed_mmio();
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let mut xhci = Xhci::probe(&mut mmio).expect("probe");
        xhci.reset(&mut mmio).expect("reset");
        xhci.configure(&mut mmio, &mut dma, memory())
            .expect("configure");
        (xhci, mmio, dma)
    }

    #[test]
    fn probe_parses_capability_registers() {
        let mut mmio = probed_mmio();
        let xhci = Xhci::probe(&mut mmio).expect("valid capabilities");
        assert_eq!(xhci.interface_version(), 0x0110);
        assert_eq!(xhci.capability_length(), 0x40);
        assert_eq!(xhci.max_slots(), 32);
        assert_eq!(xhci.max_ports(), 4);
        assert_eq!(xhci.max_interrupters(), 4);
        assert_eq!(xhci.context_size(), 32);
        assert!(xhci.supports_64bit_dma());
        assert_eq!(xhci.state(), ControllerState::Probed);
    }

    #[test]
    fn probe_selects_64_byte_contexts_and_rejects_bad_caps() {
        let mut mmio = probed_mmio();
        mmio.write32(CAP_HCCPARAMS1, HCC_AC64 | HCC_CSZ);
        assert_eq!(Xhci::probe(&mut mmio).unwrap().context_size(), 64);

        let mut mmio = probed_mmio();
        mmio.write32(CAP_CAPLENGTH, 0x40 | (0x0200 << 16));
        assert_eq!(
            Xhci::probe(&mut mmio).unwrap_err(),
            XhciError::UnsupportedVersion
        );

        let mut mmio = probed_mmio();
        mmio.write32(CAP_HCSPARAMS1, 32 | (4 << 8));
        assert_eq!(
            Xhci::probe(&mut mmio).unwrap_err(),
            XhciError::MissingResource
        );

        let mut mmio = probed_mmio();
        mmio.write32(CAP_HCSPARAMS1, (4 << 8) | (4 << 24));
        assert_eq!(
            Xhci::probe(&mut mmio).unwrap_err(),
            XhciError::InvalidCapability
        );
    }

    #[test]
    fn reset_clears_state_and_config_programs_running_registers() {
        let mut mmio = probed_mmio();
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let mut xhci = Xhci::probe(&mut mmio).unwrap();
        xhci.reset(&mut mmio).expect("reset");
        assert_eq!(xhci.state(), ControllerState::Reset);
        assert_eq!(mmio.read32(0x40 + OP_CONFIG), 32);
        xhci.configure(&mut mmio, &mut dma, memory())
            .expect("configure");
        assert_eq!(xhci.state(), ControllerState::Running);
        assert_eq!(mmio.read32(0x40 + OP_USBCMD) & USBCMD_RS, USBCMD_RS);
        assert_eq!(mmio.read64(0x40 + OP_DCBAAP), memory().dcbaa);
        assert_eq!(mmio.read64(0x40 + OP_CRCR), memory().command_ring | 1);
        assert_eq!(mmio.read32(0x1000 + RT_IR0_BASE + IR_ERSTSZ), 1);
        assert_eq!(
            mmio.read64(0x1000 + RT_IR0_BASE + IR_ERSTBA),
            memory().event_ring_segment_table
        );
        assert_eq!(
            mmio.read64(0x1000 + RT_IR0_BASE + IR_ERDP),
            memory().event_ring
        );
    }

    #[test]
    fn reset_times_out_when_hcrst_never_clears() {
        let mut mmio = TestMmio::<MMIO_SIZE>::new();
        mmio.write32(CAP_CAPLENGTH, 0x40 | (0x0110 << 16));
        mmio.write32(CAP_HCSPARAMS1, 32 | (4 << 8) | (4 << 24));
        mmio.write32(CAP_HCCPARAMS1, HCC_AC64);
        mmio.write32(CAP_DBOFF, 0x2000);
        mmio.write32(CAP_RTSOFF, 0x1000);
        // Validate timeout on HCRST using a wrapper MMIO that models an
        // already-halted controller whose HCRST bit never clears.
        struct StuckMmio(TestMmio<MMIO_SIZE>);
        impl MmioAccess for StuckMmio {
            fn read32(&mut self, offset: usize) -> u32 {
                if offset == 0x40 + OP_USBCMD {
                    USBCMD_HCRST
                } else if offset == 0x40 + OP_USBSTS {
                    USBSTS_HCH
                } else {
                    self.0.read32(offset)
                }
            }
            fn write32(&mut self, offset: usize, value: u32) {
                self.0.write32(offset, value);
            }
        }
        let mut stuck = StuckMmio(mmio);
        let mut xhci = Xhci::probe(&mut stuck).unwrap();
        assert_eq!(xhci.reset(&mut stuck), Err(XhciError::Timeout));
        assert_eq!(xhci.state(), ControllerState::Faulted);
    }

    #[test]
    fn configure_validates_alignment_and_overlap() {
        let mut xhci = Xhci::probe(&mut probed_mmio()).unwrap();
        let mut mmio = probed_mmio();
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        xhci.reset(&mut mmio).unwrap();
        let mut bad = memory();
        bad.command_ring += 8;
        assert_eq!(
            xhci.configure(&mut mmio, &mut dma, bad),
            Err(XhciError::InvalidRings)
        );
        let mut overlap = memory();
        overlap.event_ring = overlap.dcbaa;
        assert_eq!(
            xhci.configure(&mut mmio, &mut dma, overlap),
            Err(XhciError::InvalidRings)
        );
    }

    #[test]
    fn enable_slot_writes_command_trb_and_rings_doorbell() {
        let (mut xhci, mut mmio, mut dma) = configured();
        let address = xhci
            .submit_enable_slot(&mut mmio, &mut dma)
            .expect("command");
        assert_eq!(address, memory().command_ring);
        let mut bytes = [0u8; TRB_BYTES];
        assert!(dma.read_bytes(address, &mut bytes));
        let trb = Trb::from_bytes(&bytes);
        assert_eq!(trb.kind(), TRB_ENABLE_SLOT);
        assert!(trb.cycle());
        assert_eq!(mmio.read32(0x2000), 0);
        assert_eq!(xhci.commands_submitted(), 1);
    }

    #[test]
    fn command_ring_wraps_over_link_trb_and_toggles_cycle() {
        let (mut xhci, mut mmio, mut dma) = configured();
        let usable = COMMAND_RING_TRBS - 1;
        for _ in 0..usable {
            xhci.submit_no_op(&mut mmio, &mut dma).expect("command");
        }
        // Producer is at the Link TRB; a new submission wraps to slot 0 with
        // the toggled cycle bit.
        let mut trb = Trb::new(0, 0, TRB_NO_OP_CMD, 0);
        let ring = xhci.command_ring.as_mut().unwrap();
        let address = ring.push(&mut dma, trb).expect("wrap");
        assert_eq!(address, memory().command_ring);
        trb.set_cycle(false);
        let mut bytes = [0u8; TRB_BYTES];
        assert!(dma.read_bytes(address, &mut bytes));
        assert_eq!(Trb::from_bytes(&bytes), trb);
        let link = {
            let mut bytes = [0u8; TRB_BYTES];
            dma.read_bytes(memory().command_ring + 15 * TRB_BYTES as u64, &mut bytes);
            Trb::from_bytes(&bytes)
        };
        assert_eq!(link.kind(), TRB_LINK);
        assert!(link.cycle());
        assert_eq!(link.control & (1 << 1), 1 << 1);
    }

    #[test]
    fn address_and_configure_commands_carry_slot_and_context() {
        let (mut xhci, mut mmio, mut dma) = configured();
        let input = DMA_BASE + 0x8000;
        xhci.submit_address_device(&mut mmio, &mut dma, 3, input)
            .expect("address");
        xhci.submit_configure_endpoint(&mut mmio, &mut dma, 3, input)
            .expect("configure endpoint");
        let mut bytes = [0u8; TRB_BYTES];
        dma.read_bytes(memory().command_ring, &mut bytes);
        let address = Trb::from_bytes(&bytes);
        assert_eq!(address.kind(), TRB_ADDRESS_DEVICE);
        assert_eq!(address.parameter, input);
        assert_eq!(address.control >> 24, 3);
        dma.read_bytes(memory().command_ring + TRB_BYTES as u64, &mut bytes);
        let configure = Trb::from_bytes(&bytes);
        assert_eq!(configure.kind(), TRB_CONFIGURE_ENDPOINT);
        assert_eq!(configure.control >> 24, 3);
        assert_eq!(
            xhci.submit_address_device(&mut mmio, &mut dma, 0, input),
            Err(XhciError::InvalidSlot)
        );
        assert_eq!(
            xhci.submit_address_device(&mut mmio, &mut dma, 1, input + 8),
            Err(XhciError::InvalidRings)
        );
    }

    #[test]
    fn poll_events_decodes_events_and_advances_dequeue() {
        let (mut xhci, mut mmio, mut dma) = configured();
        for index in 0..3usize {
            let event = match index {
                0 => Trb::new(
                    memory().command_ring,
                    u32::from(COMPLETION_SUCCESS) << 24,
                    TRB_COMMAND_COMPLETION,
                    2 << 24,
                ),
                1 => Trb::new(
                    DMA_BASE + 0x9000,
                    (12 & 0x00ff_ffff) | (u32::from(COMPLETION_SHORT_PACKET) << 24),
                    TRB_TRANSFER_EVENT,
                    (3 << 16) | (2 << 24),
                ),
                _ => Trb::new(3 << 24, 0, TRB_PORT_STATUS_CHANGE, 0),
            };
            test_push_event(&mut dma, memory().event_ring, index, true, event);
        }
        let mut output = [XhciEvent::PortStatusChange { port_id: 0 }; 8];
        let count = xhci
            .poll_events(&mut mmio, &mut dma, &mut output)
            .expect("events");
        assert_eq!(count, 3);
        assert_eq!(
            output[0],
            XhciEvent::CommandCompletion {
                command_trb: memory().command_ring,
                completion_code: COMPLETION_SUCCESS,
                slot_id: 2
            }
        );
        assert_eq!(
            output[1],
            XhciEvent::Transfer {
                trb_pointer: DMA_BASE + 0x9000,
                residual_length: 12,
                completion_code: COMPLETION_SHORT_PACKET,
                endpoint_id: 3,
                slot_id: 2
            }
        );
        assert_eq!(output[2], XhciEvent::PortStatusChange { port_id: 3 });
        assert_eq!(xhci.events_processed(), 3);
        let erdp = mmio.read64(0x1000 + RT_IR0_BASE + IR_ERDP);
        assert_eq!(erdp, memory().event_ring + 3 * TRB_BYTES as u64);
        assert_eq!(
            mmio.read32(0x1000 + RT_IR0_BASE + IR_IMAN) & IMAN_IP,
            IMAN_IP
        );
        // No more cycle-matching events.
        let count = xhci.poll_events(&mut mmio, &mut dma, &mut output).unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn event_ring_wraps_and_toggles_consumer_cycle() {
        let (mut xhci, mut mmio, mut dma) = configured();
        xhci.poll_events(&mut mmio, &mut dma, &mut []).unwrap();
        // Simulate dequeuing all 32 events directly through repeated calls by
        // pre-filling 32 NOP host events.
        for index in 0..EVENT_RING_TRBS {
            let event = Trb::new(
                0,
                u32::from(COMPLETION_SUCCESS) << 24,
                TRB_HOST_CONTROLLER_EVENT,
                0,
            );
            test_push_event(&mut dma, memory().event_ring, index, true, event);
        }
        let mut output = [XhciEvent::Unknown { trb_type: 0 }; EVENT_RING_TRBS];
        let count = xhci.poll_events(&mut mmio, &mut dma, &mut output).unwrap();
        assert_eq!(count, EVENT_RING_TRBS);
        assert_eq!(xhci.event_dequeue, 0);

        let event = Trb::new(
            0,
            u32::from(COMPLETION_SUCCESS) << 24,
            TRB_HOST_CONTROLLER_EVENT,
            0,
        );
        test_push_event(&mut dma, memory().event_ring, 0, false, event);
        let count = xhci.poll_events(&mut mmio, &mut dma, &mut output).unwrap();
        assert_eq!(count, 1);
        assert_eq!(xhci.event_dequeue, 1);
    }

    #[test]
    fn malformed_event_type_is_rejected_without_advancing() {
        let (mut xhci, mut mmio, mut dma) = configured();
        test_push_event(
            &mut dma,
            memory().event_ring,
            0,
            true,
            Trb::new(0, 0, 55, 0),
        );
        let mut output = [XhciEvent::Unknown { trb_type: 0 }; 2];
        assert_eq!(
            xhci.poll_events(&mut mmio, &mut dma, &mut output),
            Err(XhciError::MalformedEvent)
        );
        assert_eq!(xhci.event_dequeue, 0);
    }

    struct HandoffMmio(TestMmio<MMIO_SIZE>);

    impl MmioAccess for HandoffMmio {
        fn read32(&mut self, offset: usize) -> u32 {
            self.0.read32(offset)
        }

        fn write32(&mut self, offset: usize, mut value: u32) {
            if value & (1 << 24) != 0 {
                // Model the BIOS clearing its semaphore once the OS claims it.
                value &= !(1 << 16);
            }
            self.0.write32(offset, value);
        }
    }

    #[test]
    fn legacy_handoff_walks_extended_capabilities() {
        let mut mmio = HandoffMmio(probed_mmio().inner);
        let xecp = 0x100usize;
        mmio.write32(CAP_HCCPARAMS1, HCC_AC64 | ((xecp as u32 / 4) << 16));
        // First capability points 0x40 bytes forward (16 dwords). Second is
        // legacy support with BIOS semaphore set; mock clears BIOS when OS
        // semaphore is written.
        mmio.write32(xecp, 0x0001 | (0x10 << 8));
        let legacy = xecp + 0x40;
        mmio.write32(legacy, EXT_CAP_LEGACY_SUPPORT | (1 << 16));
        let xhci = Xhci::probe(&mut mmio).unwrap();
        assert_eq!(
            xhci.take_legacy_handoff(&mut mmio),
            Ok(HandoffResult::Acquired)
        );
        assert_eq!(mmio.read32(legacy) & (1 << 24), 1 << 24);
        assert_eq!(mmio.read32(legacy) & (1 << 16), 0);

        mmio.write32(legacy, EXT_CAP_LEGACY_SUPPORT);
        assert_eq!(
            xhci.take_legacy_handoff(&mut mmio),
            Ok(HandoffResult::AlreadyOwned)
        );

        mmio.write32(CAP_HCCPARAMS1, HCC_AC64);
        assert_eq!(
            xhci.take_legacy_handoff(&mut mmio),
            Ok(HandoffResult::NotPresent)
        );
    }

    #[test]
    fn legacy_handoff_times_out_when_bios_stays_owned() {
        let mut mmio = probed_mmio();
        let legacy = 0x100usize;
        mmio.write32(CAP_HCCPARAMS1, HCC_AC64 | (((legacy as u32) / 4) << 16));
        mmio.write32(legacy, EXT_CAP_LEGACY_SUPPORT | (1 << 16));
        let xhci = Xhci::probe(&mut mmio).unwrap();
        assert_eq!(
            xhci.take_legacy_handoff(&mut mmio),
            Err(XhciError::HandoffTimeout)
        );
    }

    #[test]
    fn port_status_observe_and_change_clear_track_connections() {
        let mut mmio = probed_mmio();
        let mut xhci = Xhci::probe(&mut mmio).unwrap();
        assert_eq!(
            xhci.observe_port(&mut mmio, 1).unwrap().1,
            PortTransition::Unchanged
        );

        mmio.set_port(1, PORTSC_CCS | PORTSC_CSC | PORTSC_PP);
        let (status, transition) = xhci.observe_port(&mut mmio, 1).unwrap();
        assert!(status.connected);
        assert!(status.connect_changed);
        assert_eq!(transition, PortTransition::Connected);
        assert_eq!(xhci.connect_events(), 1);
        let cleared = xhci.clear_port_changes(&mut mmio, 1).unwrap();
        assert!(!cleared.has_change);

        mmio.set_port(1, 0);
        let (_, transition) = xhci.observe_port(&mut mmio, 1).unwrap();
        assert_eq!(transition, PortTransition::Disconnected);
        assert_eq!(xhci.disconnect_events(), 1);
        assert_eq!(
            xhci.observe_port(&mut mmio, 0).unwrap_err(),
            XhciError::InvalidPort
        );
        assert_eq!(
            xhci.observe_port(&mut mmio, 5).unwrap_err(),
            XhciError::InvalidPort
        );
    }

    #[test]
    fn port_reset_requests_and_finishes() {
        let mut mmio = probed_mmio();
        let xhci = Xhci::probe(&mut mmio).unwrap();
        assert_eq!(
            xhci.begin_port_reset(&mut mmio, 2).unwrap_err(),
            XhciError::NotConnected
        );
        mmio.set_port(2, PORTSC_CCS | PORTSC_PP | PORTSC_CSC);
        let requested = xhci.begin_port_reset(&mut mmio, 2).unwrap();
        assert!(requested.resetting);
        assert_eq!(
            xhci.finish_port_reset(&mut mmio, 2).unwrap_err(),
            XhciError::ResetFailed
        );
        mmio.set_port(2, PORTSC_CCS | PORTSC_PP | PORTSC_PED | PORTSC_PRC);
        let done = xhci.finish_port_reset(&mut mmio, 2).unwrap();
        assert!(done.ready());
        assert!(!done.has_change);
    }

    #[test]
    fn trb_roundtrip_and_control_stage_encoding() {
        let setup = setup_get_descriptor(USB_DESC_DEVICE, 0, 18);
        let setup_trb = setup_stage_trb(&setup, true, true);
        assert_eq!(setup_trb.kind(), TRB_SETUP_STAGE);
        assert_eq!(setup_trb.status, 8);
        assert_eq!(setup_trb.parameter, u64::from_le_bytes(setup));
        assert!(setup_trb.control & TRB_IDT != 0);
        assert_eq!((setup_trb.control >> TRB_TRT_SHIFT) & 0x3, 3);
        assert_eq!(Trb::from_bytes(&setup_trb.to_bytes()), setup_trb);

        let data = data_stage_trb(0x2000, 18, true).unwrap();
        assert_eq!(data.kind(), TRB_DATA_STAGE);
        assert_eq!(data.status, 18);
        assert!(data.control & TRB_DIR_IN != 0);
        assert!(data.control & TRB_CHAIN != 0);

        let status_in = status_stage_trb(true, true);
        assert_eq!(status_in.kind(), TRB_STATUS_STAGE);
        assert!(status_in.control & TRB_IOC != 0);
        assert_eq!(status_in.control & TRB_DIR_IN, 0);
        // OUT data stage has IN status, and no-data transfers use IN status.
        assert!(status_stage_trb(true, false).control & TRB_DIR_IN != 0);
        assert!(status_stage_trb(false, false).control & TRB_DIR_IN != 0);
        assert!(status_stage_trb(false, true).control & TRB_DIR_IN != 0);
    }

    #[test]
    fn setup_packets_match_usb_requests() {
        let set_config = setup_set_configuration(2);
        assert_eq!(set_config, [0x00, 0x09, 2, 0, 0, 0, 0, 0]);
        let set_idle = setup_set_idle(1, 0);
        assert_eq!(set_idle, [0x21, 0x0A, 0, 0, 1, 0, 0, 0]);
        let set_protocol = setup_set_protocol(1, true);
        assert_eq!(set_protocol, [0x21, 0x0B, 0, 0, 1, 0, 0, 0]);
        let get_device = setup_get_descriptor(1, 0, 18);
        assert_eq!(get_device, [0x80, 0x06, 0, 1, 0, 0, 18, 0]);
    }

    #[test]
    fn descriptor_parser_validates_and_finds_hid_boot_devices() {
        let device = [
            18, 1, 0x00, 0x02, 0, 0, 0, 64, 0x34, 0x12, 0x78, 0x56, 0x00, 0x01, 0, 0, 0, 1,
        ];
        let parsed = parse_device_descriptor(&device).unwrap();
        assert_eq!(parsed.vendor_id, 0x1234);
        assert_eq!(parsed.product_id, 0x5678);
        assert_eq!(parsed.max_packet_size0, 64);
        assert_eq!(parsed.num_configurations, 1);

        let mut short = device;
        short[17] = 0;
        assert_eq!(
            parse_device_descriptor(&short),
            Err(XhciError::MalformedDescriptor)
        );
        let mut bad_packet = device;
        bad_packet[7] = 12;
        assert_eq!(
            parse_device_descriptor(&bad_packet),
            Err(XhciError::MalformedDescriptor)
        );

        let config = [
            9, 2, 34, 0, 1, 1, 0, 0xa0, 50, 9, 4, 0, 0, 1, 3, 1, 1, 0, 9, 0x21, 0x11, 0x01, 0, 1,
            0x22, 63, 0, 7, 5, 0x81, 3, 8, 0, 10,
        ];
        let info = parse_configuration_descriptor(&config).unwrap();
        assert_eq!(info.configuration_value, 1);
        assert_eq!(info.interfaces, 1);
        assert_eq!(info.hid_boot_count, 1);
        let hid = info.hid_boot[0].unwrap();
        assert_eq!(hid.protocol, HidBootProtocol::Keyboard);
        assert_eq!(hid.interrupt_in_endpoint, 0x81);
        assert_eq!(hid.max_packet_size, 8);
        assert_eq!(hid.interval, 10);
    }

    #[test]
    fn descriptor_parser_rejects_truncated_and_missing_endpoint() {
        let config = [9, 2, 34, 0, 1, 1, 0, 0xa0, 50];
        assert_eq!(
            parse_configuration_descriptor(&config),
            Err(XhciError::MalformedDescriptor)
        );
        let no_endpoint = [9, 2, 18, 0, 1, 1, 0, 0xa0, 50, 9, 4, 0, 0, 1, 3, 1, 2, 0];
        let info = parse_configuration_descriptor(&no_endpoint);
        assert_eq!(info, Err(XhciError::MalformedDescriptor));
        // Bad descriptor length zero.
        let malformed = [9, 2, 18, 0, 1, 1, 0, 0, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            parse_configuration_descriptor(&malformed),
            Err(XhciError::MalformedDescriptor)
        );
    }

    #[test]
    fn descriptor_parser_finds_mouse_and_rejects_overflow_count() {
        let mut descriptors = [0u8; 140];
        let mut offset = 0usize;
        descriptors[offset..offset + 9].copy_from_slice(&[9, 2, 140, 0, 1, 1, 0, 0xa0, 50]);
        offset += 9;
        for index in 0..5u8 {
            descriptors[offset..offset + 9].copy_from_slice(&[9, 4, index, 0, 1, 3, 1, 2, 0]);
            offset += 9;
            descriptors[offset..offset + 7].copy_from_slice(&[7, 5, 0x81 + index, 3, 4, 0, 5]);
            offset += 7;
        }
        assert_eq!(
            parse_configuration_descriptor(&descriptors),
            Err(XhciError::MalformedDescriptor)
        );
        let mouse = [
            9, 2, 25, 0, 1, 1, 0, 0xa0, 50, 9, 4, 0, 0, 1, 3, 1, 2, 0, 7, 5, 0x81, 3, 4, 0, 5,
        ];
        let info = parse_configuration_descriptor(&mouse).unwrap();
        assert_eq!(info.hid_boot[0].unwrap().protocol, HidBootProtocol::Mouse);
    }

    #[test]
    fn endpoint_context_and_input_context_layout() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let input = DMA_BASE + 0x4000;
        write_address_device_input_context(
            &mut dma,
            input,
            32,
            0x1234,
            2,
            1,
            64,
            DMA_BASE + 0x6000,
        )
        .expect("input context");
        assert_eq!(dma.read_u32(input + 4), Some(0b11));
        let slot = input + 32;
        assert_eq!(dma.read_u32(slot), Some(0x1234 | (2 << 20) | (1 << 27)));
        assert_eq!(dma.read_u32(slot + 4), Some(1 << 16));
        let ep0 = input + 64;
        assert_eq!(dma.read_u32(ep0), Some(1));
        let dw1 = dma.read_u32(ep0 + 4).unwrap();
        assert_eq!((dw1 >> 3) & 7, u32::from(EP_TYPE_CONTROL));
        assert_eq!(dw1 >> 16, 64);
        assert_eq!(dma.read_u64(ep0 + 8), Some((DMA_BASE + 0x6000) | 1));
        // 64-byte context layout places EP0 at offset 128.
        let input64 = DMA_BASE + 0x5000;
        write_address_device_input_context(&mut dma, input64, 64, 0, 1, 1, 8, DMA_BASE + 0x6000)
            .expect("64-byte context");
        assert_eq!(dma.read_u32(input64 + 64), Some((1 << 20) | (1 << 27)));
        assert!(
            write_address_device_input_context(
                &mut dma,
                input + 1,
                32,
                0,
                0,
                1,
                64,
                DMA_BASE + 0x7000
            )
            .is_err()
        );
    }

    #[test]
    fn interrupt_in_trb_and_doorbell_targets() {
        let trb = interrupt_in_trb(0x4000, 8).unwrap();
        assert_eq!(trb.kind(), TRB_NORMAL);
        assert_eq!(trb.parameter, 0x4000);
        assert_eq!(trb.status, 8);
        assert!(trb.control & TRB_IOC != 0);
        assert!(interrupt_in_trb(0, 8).is_err());
        assert!(interrupt_in_trb(0x4000, 0).is_err());
        assert!(interrupt_in_trb(0x4000, 0x20000).is_err());
        assert_eq!(doorbell_target(0, true), 1);
        assert_eq!(doorbell_target(0, false), 1);
        assert_eq!(doorbell_target(1, true), 3);
        assert_eq!(doorbell_target(1, false), 2);
        assert_eq!(link_trb().kind(), TRB_LINK);
    }

    #[test]
    fn stop_and_state_machine_reject_invalid_transitions() {
        let (mut xhci, mut mmio, mut dma) = configured();
        assert_eq!(
            xhci.configure(&mut mmio, &mut dma, memory()),
            Err(XhciError::AlreadyRunning)
        );
        xhci.stop(&mut mmio).expect("stop");
        assert_eq!(xhci.state(), ControllerState::Stopped);
        assert_eq!(xhci.stop(&mut mmio), Err(XhciError::NotRunning));
        assert_eq!(
            xhci.submit_no_op(&mut mmio, &mut dma),
            Err(XhciError::NotRunning)
        );
    }
}
