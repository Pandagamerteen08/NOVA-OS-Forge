//! Portable Intel 82574/e1000e register and legacy-ring primitives.
//!
//! The driver models firmware-assigned MMIO registers, legacy 16-byte TX/RX
//! descriptors, bounded descriptor rings (8-64 entries) and link/MAC/status
//! handling. It does not perform PCI discovery, enable bus mastering, or map
//! registers; callers provide [`NetBus`].

use super::{LinkState, MacAddress, NetBus, NetError};

// Registers.
pub const CTRL: usize = 0x0000;
pub const STATUS: usize = 0x0008;
pub const EECD: usize = 0x0010;
pub const EERD: usize = 0x0014;
pub const CTRL_EXT: usize = 0x0018;
pub const MDIC: usize = 0x0020;
pub const ICR: usize = 0x00C0;
pub const ICS: usize = 0x00C8;
pub const IMS: usize = 0x00D0;
pub const IMC: usize = 0x00D8;
pub const RCTL: usize = 0x0100;
pub const TCTL: usize = 0x0400;
pub const TIPG: usize = 0x0410;
pub const RDBAL: usize = 0x2800;
pub const RDBAH: usize = 0x2804;
pub const RDLEN: usize = 0x2808;
pub const RDH: usize = 0x2810;
pub const RDT: usize = 0x2818;
pub const RDTR: usize = 0x2820;
pub const RXDCTL: usize = 0x2828;
pub const RADV: usize = 0x282C;
pub const TDBAL: usize = 0x3800;
pub const TDBAH: usize = 0x3804;
pub const TDLEN: usize = 0x3808;
pub const TDH: usize = 0x3810;
pub const TDT: usize = 0x3818;
pub const TIDV: usize = 0x3820;
pub const TADV: usize = 0x3828;
pub const RAL: usize = 0x5400;
pub const RAH: usize = 0x5404;

// CTRL bits.
pub const CTRL_SLU: u32 = 1 << 6;
pub const CTRL_RST: u32 = 1 << 26;
pub const CTRL_VME: u32 = 1 << 30;
// STATUS bits.
pub const STATUS_LU: u32 = 1 << 1;
pub const STATUS_LSC: u32 = 1 << 2;
// RCTL bits.
pub const RCTL_EN: u32 = 1 << 1;
pub const RCTL_SBP: u32 = 1 << 2;
pub const RCTL_UPE: u32 = 1 << 3;
pub const RCTL_MPE: u32 = 1 << 4;
pub const RCTL_LPE: u32 = 1 << 5;
pub const RCTL_BAM: u32 = 1 << 15;
pub const RCTL_SECRC: u32 = 1 << 26;
// TCTL bits.
pub const TCTL_EN: u32 = 1 << 1;
pub const TCTL_PSP: u32 = 1 << 3;
// TX command bits (upper byte of lower dword).
pub const TXD_CMD_EOP: u32 = 1 << 24;
pub const TXD_CMD_IFCS: u32 = 1 << 25;
pub const TXD_CMD_IC: u32 = 1 << 26;
pub const TXD_CMD_RS: u32 = 1 << 27;
// TX status bit in upper dword.
pub const TXD_STAT_DD: u32 = 1 << 0;
// RX status/error bits.
pub const RXD_STAT_DD: u8 = 1 << 0;
pub const RXD_STAT_EOP: u8 = 1 << 1;
pub const RXD_STAT_IXSM: u8 = 1 << 2;
pub const RXD_STAT_VP: u8 = 1 << 3;
pub const RXD_ERR_CE: u8 = 1 << 0;
pub const RXD_ERR_SE: u8 = 1 << 1;
pub const RXD_ERR_SEQ: u8 = 1 << 2;
pub const RXD_ERR_CXE: u8 = 1 << 3;
pub const RXD_ERR_RXE: u8 = 1 << 4;
pub const RXD_ERR_USE: u8 = 1 << 5;
pub const RXD_ERR_TCPE: u8 = 1 << 6;
pub const RXD_ERR_IPE: u8 = 1 << 7;

/// Receive buffer size for every RX descriptor.
pub const RX_BUFFER_BYTES: usize = 2048;
/// Minimum legacy ring size (RDLEN/TDLEN must be a multiple of 128 bytes).
pub const MIN_RING_DESCRIPTORS: usize = 8;
/// Maximum bounded legacy ring size.
pub const MAX_RING_DESCRIPTORS: usize = 64;
/// Largest frame accepted by the transmit path (without VLAN tag).
pub const MAX_TX_FRAME_BYTES: usize = 1518;
/// Minimum Ethernet frame length.
pub const MIN_TX_FRAME_BYTES: usize = 14;
/// Bounded reset polling limit.
pub const RESET_POLL_LIMIT: usize = 2000;

/// Legacy 16-byte transmit descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TxDescriptor {
    /// Buffer physical address.
    pub buffer_address: u64,
    /// Lower dword: length (bits 0..15), CSO (16..23), command (24..31).
    pub lower: u32,
    /// Upper dword: status (0..7), CSS (8..15), special (16..31).
    pub upper: u32,
}

impl TxDescriptor {
    /// Builds a simple single-buffer descriptor with EOP, IFCS and RS.
    pub fn single(buffer_address: u64, length: u16) -> Result<Self, NetError> {
        if buffer_address == 0 || length == 0 {
            return Err(NetError::InvalidFrame);
        }
        Ok(Self {
            buffer_address,
            lower: u32::from(length) | TXD_CMD_EOP | TXD_CMD_IFCS | TXD_CMD_RS,
            upper: 0,
        })
    }

    /// Decodes 16 bytes.
    pub fn from_bytes(bytes: &[u8; 16]) -> Self {
        Self {
            buffer_address: u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]),
            lower: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            upper: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
        }
    }

    /// Encodes 16 bytes.
    pub fn to_bytes(self) -> [u8; 16] {
        let mut bytes = [0u8; 16];
        bytes[0..8].copy_from_slice(&self.buffer_address.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.lower.to_le_bytes());
        bytes[12..16].copy_from_slice(&self.upper.to_le_bytes());
        bytes
    }

    /// Returns the descriptor buffer length.
    pub const fn length(&self) -> u16 {
        (self.lower & 0xffff) as u16
    }

    /// Returns true when the descriptor command requests report status.
    pub const fn report_status(&self) -> bool {
        self.lower & TXD_CMD_RS != 0
    }

    /// Returns true when the device marked the descriptor done.
    pub const fn done(&self) -> bool {
        self.upper & TXD_STAT_DD != 0
    }
}

/// Legacy 16-byte receive descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RxDescriptor {
    /// Buffer physical address.
    pub buffer_address: u64,
    /// Written frame length in bytes.
    pub length: u16,
    /// Packet checksum.
    pub checksum: u16,
    /// Status bits.
    pub status: u8,
    /// Error bits.
    pub errors: u8,
    /// Special field.
    pub special: u16,
}

impl RxDescriptor {
    /// Builds an empty receive descriptor for one buffer.
    pub fn empty(buffer_address: u64) -> Result<Self, NetError> {
        if buffer_address == 0 || !buffer_address.is_multiple_of(16) {
            return Err(NetError::InvalidFrame);
        }
        Ok(Self {
            buffer_address,
            length: 0,
            checksum: 0,
            status: 0,
            errors: 0,
            special: 0,
        })
    }

    /// Decodes 16 bytes.
    pub fn from_bytes(bytes: &[u8; 16]) -> Self {
        Self {
            buffer_address: u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]),
            length: u16::from_le_bytes([bytes[8], bytes[9]]),
            checksum: u16::from_le_bytes([bytes[10], bytes[11]]),
            status: bytes[12],
            errors: bytes[13],
            special: u16::from_le_bytes([bytes[14], bytes[15]]),
        }
    }

    /// Encodes 16 bytes.
    pub fn to_bytes(self) -> [u8; 16] {
        let mut bytes = [0u8; 16];
        bytes[0..8].copy_from_slice(&self.buffer_address.to_le_bytes());
        bytes[8..10].copy_from_slice(&self.length.to_le_bytes());
        bytes[10..12].copy_from_slice(&self.checksum.to_le_bytes());
        bytes[12] = self.status;
        bytes[13] = self.errors;
        bytes[14..16].copy_from_slice(&self.special.to_le_bytes());
        bytes
    }

    /// Returns true when the device marked the descriptor done.
    pub const fn done(&self) -> bool {
        self.status & RXD_STAT_DD != 0
    }
}

/// Controller lifecycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum E1000eState {
    /// Probed, not reset.
    Probed,
    /// Reset complete and ready for ring setup.
    Reset,
    /// Rings configured; RCTL/TCTL are enabled.
    Running,
    /// A fatal error contained operation.
    Faulted,
}

/// Received frame metadata; payload remains in the DMA receive buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct E1000eRxFrame {
    /// Receive buffer physical address holding the frame.
    pub buffer_address: u64,
    /// Frame length written by the device.
    pub length: u16,
    /// Packet checksum field.
    pub checksum: u16,
    /// Status bits.
    pub status: u8,
}

#[derive(Clone, Copy, Debug)]
struct RxRing {
    descriptor_base: u64,
    size: u16,
    buffers: [u64; MAX_RING_DESCRIPTORS],
    next_index: u16,
}

#[derive(Clone, Copy, Debug)]
struct TxRing {
    descriptor_base: u64,
    size: u16,
    next_index: u16,
    clean_index: u16,
    pending: [bool; MAX_RING_DESCRIPTORS],
}

/// Stateful e1000e controller.
#[derive(Clone, Copy, Debug)]
pub struct E1000e {
    state: E1000eState,
    mac: MacAddress,
    link: LinkState,
    rx: Option<RxRing>,
    tx: Option<TxRing>,
    rx_frames: u32,
    tx_frames: u32,
    rx_errors: u32,
    tx_errors: u32,
    resets: u32,
}

impl E1000e {
    /// Probes the device identity and returns an uninitialized object.
    pub fn probe(bus: &mut impl NetBus) -> Result<Self, NetError> {
        let status = bus.read32(STATUS);
        let ctrl = bus.read32(CTRL);
        if status == 0xffff_ffff || ctrl == 0xffff_ffff || status == 0 {
            return Err(NetError::DeviceFailed);
        }
        Ok(Self {
            state: E1000eState::Probed,
            mac: MacAddress([0; 6]),
            link: LinkState::Down,
            rx: None,
            tx: None,
            rx_frames: 0,
            tx_frames: 0,
            rx_errors: 0,
            tx_errors: 0,
            resets: 0,
        })
    }

    /// Returns the controller lifecycle state.
    pub const fn state(&self) -> E1000eState {
        self.state
    }

    /// Returns the MAC read from RAL/RAH after reset.
    pub const fn mac(&self) -> MacAddress {
        self.mac
    }

    /// Returns the last observed link state.
    pub const fn link(&self) -> LinkState {
        self.link
    }

    /// Returns the number of completed reset operations.
    pub const fn resets(&self) -> u32 {
        self.resets
    }

    /// Number of received frames returned to the caller.
    pub const fn received_frames(&self) -> u32 {
        self.rx_frames
    }

    /// Number of transmitted frame descriptors submitted.
    pub const fn transmitted_frames(&self) -> u32 {
        self.tx_frames
    }

    /// Number of malformed receive descriptors dropped.
    pub const fn receive_errors(&self) -> u32 {
        self.rx_errors
    }

    /// Number of transmit failures observed (reserved for link errors).
    pub const fn transmit_errors(&self) -> u32 {
        self.tx_errors
    }

    /// Resets the controller, disables interrupts and reads RAL/RAH.
    pub fn reset(&mut self, bus: &mut impl NetBus) -> Result<(), NetError> {
        let ctrl = bus.read32(CTRL);
        bus.write32(CTRL, ctrl | CTRL_RST);
        let mut reset_done = false;
        for _ in 0..RESET_POLL_LIMIT {
            if bus.read32(CTRL) & CTRL_RST == 0 {
                reset_done = true;
                break;
            }
        }
        if !reset_done {
            self.state = E1000eState::Faulted;
            return Err(NetError::Timeout);
        }
        bus.write32(IMC, 0xffff_ffff);
        // Acknowledge pending interrupts.
        let _ = bus.read32(ICR);
        let ral = bus.read32(RAL);
        let rah = bus.read32(RAH);
        let bytes = [
            (ral & 0xff) as u8,
            ((ral >> 8) & 0xff) as u8,
            ((ral >> 16) & 0xff) as u8,
            (ral >> 24) as u8,
            (rah & 0xff) as u8,
            ((rah >> 8) & 0xff) as u8,
        ];
        self.mac = MacAddress(bytes);
        self.link = if bus.read32(STATUS) & STATUS_LU != 0 {
            LinkState::Up
        } else {
            LinkState::Down
        };
        self.rx = None;
        self.tx = None;
        self.state = E1000eState::Reset;
        self.resets = self.resets.saturating_add(1);
        Ok(())
    }

    fn validate_ring(address: u64, size: u16) -> Result<(), NetError> {
        if !(MIN_RING_DESCRIPTORS..=MAX_RING_DESCRIPTORS).contains(&usize::from(size))
            || !size.is_power_of_two()
            || address == 0
            || !address.is_multiple_of(16)
        {
            return Err(NetError::InvalidQueue);
        }
        Ok(())
    }

    /// Programs the receive ring and its per-descriptor 2048-byte buffers.
    pub fn setup_rx_ring(
        &mut self,
        bus: &mut impl NetBus,
        descriptor_base: u64,
        size: u16,
        buffers: &[u64],
    ) -> Result<(), NetError> {
        if self.state != E1000eState::Reset && self.state != E1000eState::Running {
            return Err(NetError::NotReady);
        }
        Self::validate_ring(descriptor_base, size)?;
        if buffers.len() != usize::from(size) {
            return Err(NetError::InvalidQueue);
        }
        let bytes = usize::from(size) * 16;
        if buffers.iter().any(|address| {
            *address == 0
                || !address.is_multiple_of(16)
                || bus.read_u8(*address).is_none()
                || bus
                    .read_u8(address.saturating_add(RX_BUFFER_BYTES as u64 - 1))
                    .is_none()
        }) || bus.read_u8(descriptor_base).is_none()
            || bus.read_u8(descriptor_base + bytes as u64 - 1).is_none()
        {
            return Err(NetError::InvalidMemory);
        }
        bus.write32(RCTL, 0);
        for (index, buffer) in buffers.iter().copied().enumerate() {
            let descriptor = RxDescriptor::empty(buffer)?;
            let address = descriptor_base
                .checked_add((index as u64) * 16)
                .ok_or(NetError::InvalidMemory)?;
            if !bus.write_bytes(address, &descriptor.to_bytes()) {
                return Err(NetError::DmaFault);
            }
        }
        bus.write32(RDBAL, descriptor_base as u32);
        bus.write32(RDBAH, (descriptor_base >> 32) as u32);
        bus.write32(RDLEN, bytes as u32);
        bus.write32(RDH, 0);
        bus.write32(RDT, u32::from(size.saturating_sub(1)));
        bus.write32(RDTR, 0);
        bus.write32(RADV, 0);
        let mut stored = [0u64; MAX_RING_DESCRIPTORS];
        for (slot, value) in stored.iter_mut().zip(buffers.iter().copied()) {
            *slot = value;
        }
        self.rx = Some(RxRing {
            descriptor_base,
            size,
            buffers: stored,
            next_index: 0,
        });
        Ok(())
    }

    /// Programs the transmit ring.
    pub fn setup_tx_ring(
        &mut self,
        bus: &mut impl NetBus,
        descriptor_base: u64,
        size: u16,
    ) -> Result<(), NetError> {
        if self.state != E1000eState::Reset && self.state != E1000eState::Running {
            return Err(NetError::NotReady);
        }
        Self::validate_ring(descriptor_base, size)?;
        let bytes = usize::from(size) * 16;
        if bus.read_u8(descriptor_base).is_none()
            || bus.read_u8(descriptor_base + bytes as u64 - 1).is_none()
            || !bus.fill(descriptor_base, bytes, 0)
        {
            return Err(NetError::InvalidMemory);
        }
        bus.write32(TCTL, 0);
        bus.write32(TDBAL, descriptor_base as u32);
        bus.write32(TDBAH, (descriptor_base >> 32) as u32);
        bus.write32(TDLEN, bytes as u32);
        bus.write32(TDH, 0);
        bus.write32(TDT, 0);
        bus.write32(TIDV, 0);
        bus.write32(TADV, 0);
        self.tx = Some(TxRing {
            descriptor_base,
            size,
            next_index: 0,
            clean_index: 0,
            pending: [false; MAX_RING_DESCRIPTORS],
        });
        Ok(())
    }

    /// Enables the RX/TX engines and link setup.
    pub fn start(&mut self, bus: &mut impl NetBus) -> Result<(), NetError> {
        if self.rx.is_none() || self.tx.is_none() {
            return Err(NetError::NotReady);
        }
        if self.state == E1000eState::Faulted {
            return Err(NetError::DeviceFailed);
        }
        let ctrl = bus.read32(CTRL);
        bus.write32(CTRL, ctrl | CTRL_SLU);
        // No promiscuous, no long-packet, no store-bad-packets modes.
        bus.write32(RCTL, RCTL_EN | RCTL_BAM | RCTL_SECRC);
        bus.write32(TCTL, TCTL_EN | TCTL_PSP | (0x10 << 4) | (0x40 << 12));
        bus.write32(TIPG, 10 | (8 << 10) | (6 << 20));
        self.link = if bus.read32(STATUS) & STATUS_LU != 0 {
            LinkState::Up
        } else {
            LinkState::Down
        };
        self.state = E1000eState::Running;
        Ok(())
    }

    /// Convenience sequence: reset, RX/TX ring setup, and start.
    #[allow(clippy::too_many_arguments)]
    pub fn initialize(
        &mut self,
        bus: &mut impl NetBus,
        rx_base: u64,
        rx_size: u16,
        rx_buffers: &[u64],
        tx_base: u64,
        tx_size: u16,
    ) -> Result<(), NetError> {
        self.reset(bus)?;
        self.setup_rx_ring(bus, rx_base, rx_size, rx_buffers)?;
        self.setup_tx_ring(bus, tx_base, tx_size)?;
        self.start(bus)
    }

    /// Refreshes link state from STATUS.LU.
    pub fn refresh_link(&mut self, bus: &mut impl NetBus) -> LinkState {
        self.link = if bus.read32(STATUS) & STATUS_LU != 0 {
            LinkState::Up
        } else {
            LinkState::Down
        };
        self.link
    }

    /// Reads and acknowledges the interrupt cause register.
    pub fn acknowledge_interrupt(&self, bus: &mut impl NetBus) -> u32 {
        bus.read32(ICR)
    }

    /// Inspects the next RX descriptor and returns one completed frame.
    pub fn receive(&mut self, bus: &mut impl NetBus) -> Result<Option<E1000eRxFrame>, NetError> {
        if self.state != E1000eState::Running {
            return Err(NetError::NotReady);
        }
        let Some(ring) = self.rx.as_ref() else {
            return Err(NetError::NotReady);
        };
        let index = ring.next_index % ring.size;
        let descriptor_base = ring.descriptor_base;
        let size = ring.size;
        let expected_buffer = ring.buffers[usize::from(index)];
        let address = descriptor_base + u64::from(index) * 16;
        let mut bytes = [0u8; 16];
        if !bus.read_bytes(address, &mut bytes) {
            return Err(NetError::DmaFault);
        }
        let descriptor = RxDescriptor::from_bytes(&bytes);
        if !descriptor.done() {
            return Ok(None);
        }
        // The buffer address is driver-owned; reject a device-modified value.
        if descriptor.buffer_address != expected_buffer {
            self.rx_errors = self.rx_errors.saturating_add(1);
            return Err(NetError::CorruptDescriptor);
        }
        let next = (index + 1) % size;
        if let Some(ring) = self.rx.as_mut() {
            ring.next_index = next;
        }
        let bad = descriptor.errors != 0
            || usize::from(descriptor.length) > RX_BUFFER_BYTES
            || usize::from(descriptor.length) < MIN_TX_FRAME_BYTES
            || descriptor.status & RXD_STAT_EOP == 0;
        if bad {
            self.rx_errors = self.rx_errors.saturating_add(1);
            // Reclaim the descriptor by clearing status/length/errors while
            // preserving its buffer address for reuse.
            let clean = RxDescriptor {
                buffer_address: expected_buffer,
                length: 0,
                checksum: 0,
                status: 0,
                errors: 0,
                special: 0,
            };
            if !bus.write_bytes(address, &clean.to_bytes()) {
                return Err(NetError::DmaFault);
            }
            bus.write32(RDT, u32::from(index));
            return Err(NetError::InvalidFrame);
        }
        let clean = RxDescriptor {
            buffer_address: expected_buffer,
            length: 0,
            checksum: 0,
            status: 0,
            errors: 0,
            special: 0,
        };
        if !bus.write_bytes(address, &clean.to_bytes()) {
            return Err(NetError::DmaFault);
        }
        bus.write32(RDT, u32::from(index));
        self.rx_frames = self.rx_frames.saturating_add(1);
        Ok(Some(E1000eRxFrame {
            buffer_address: descriptor.buffer_address,
            length: descriptor.length,
            checksum: descriptor.checksum,
            status: descriptor.status,
        }))
    }

    /// Submits one Ethernet frame from a DMA buffer.
    pub fn transmit(
        &mut self,
        bus: &mut impl NetBus,
        buffer_address: u64,
        length: usize,
    ) -> Result<(), NetError> {
        if self.state != E1000eState::Running {
            return Err(NetError::NotReady);
        }
        if self.link != LinkState::Up {
            self.tx_errors = self.tx_errors.saturating_add(1);
            return Err(NetError::LinkDown);
        }
        if buffer_address == 0
            || !(MIN_TX_FRAME_BYTES..=MAX_TX_FRAME_BYTES).contains(&length)
            || bus.read_u8(buffer_address).is_none()
            || bus.read_u8(buffer_address + length as u64 - 1).is_none()
        {
            return Err(NetError::InvalidFrame);
        }
        let Some(ring) = self.tx.as_ref() else {
            return Err(NetError::NotReady);
        };
        let index = usize::from(ring.next_index % ring.size);
        if ring.pending[index] {
            return Err(NetError::RingFull);
        }
        let descriptor = TxDescriptor::single(buffer_address, length as u16)?;
        let address = ring.descriptor_base + (index as u64) * 16;
        if !bus.write_bytes(address, &descriptor.to_bytes()) {
            return Err(NetError::DmaFault);
        }
        let tail = ((index + 1) % usize::from(ring.size)) as u16;
        if let Some(ring) = self.tx.as_mut() {
            ring.pending[index] = true;
            ring.next_index = tail;
        }
        bus.write32(TDT, u32::from(tail));
        self.tx_frames = self.tx_frames.saturating_add(1);
        Ok(())
    }

    /// Reclaims completed TX descriptors in order.
    pub fn reap_transmit(&mut self, bus: &mut impl NetBus) -> Result<u32, NetError> {
        if self.tx.is_none() {
            return Err(NetError::NotReady);
        }
        let mut reclaimed = 0u32;
        loop {
            let (clean, pending, address, size) = {
                let Some(ring) = self.tx.as_ref() else {
                    return Err(NetError::NotReady);
                };
                let clean = usize::from(ring.clean_index) % usize::from(ring.size);
                (
                    clean,
                    ring.pending[clean],
                    ring.descriptor_base + (clean as u64) * 16,
                    usize::from(ring.size),
                )
            };
            if !pending {
                break;
            }
            let mut bytes = [0u8; 16];
            if !bus.read_bytes(address, &mut bytes) {
                return Err(NetError::DmaFault);
            }
            let descriptor = TxDescriptor::from_bytes(&bytes);
            if !descriptor.done() {
                break;
            }
            let next = ((clean + 1) % size) as u16;
            if let Some(ring) = self.tx.as_mut() {
                ring.pending[clean] = false;
                ring.clean_index = next;
            }
            reclaimed = reclaimed.saturating_add(1);
        }
        Ok(reclaimed)
    }

    /// Returns free transmit descriptors in the ring.
    pub fn free_tx_descriptors(&self) -> usize {
        match self.tx.as_ref() {
            Some(ring) => ring.pending[..usize::from(ring.size)]
                .iter()
                .filter(|pending| !**pending)
                .count(),
            None => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dma_access::test_support::TestMmio;
    use crate::dma_access::{DmaMemory, MmioAccess};
    use std::vec;
    use std::vec::Vec;

    const MMIO_SIZE: usize = 0x6000;
    const DMA_BASE: u64 = 0x4000_0000;
    const DMA_SIZE: usize = 0x20_000;
    const RX_BASE: u64 = DMA_BASE + 0x1000;
    const TX_BASE: u64 = DMA_BASE + 0x2000;
    const RX_BUFFER_BASE: u64 = DMA_BASE + 0x4000;

    struct MockE1000e {
        mmio: TestMmio<MMIO_SIZE>,
        dma: Vec<u8>,
        ctrl_rst_stuck: bool,
        tx_tail_writes: Vec<u32>,
    }

    impl MockE1000e {
        fn new() -> Self {
            let mut mmio = TestMmio::<MMIO_SIZE>::new();
            mmio.write32(CTRL, 0);
            mmio.write32(STATUS, STATUS_LU);
            mmio.write32(RAL, 0x0302_0100);
            mmio.write32(RAH, 0x0000_0504);
            Self {
                mmio,
                dma: vec![0; DMA_SIZE],
                ctrl_rst_stuck: false,
                tx_tail_writes: Vec::new(),
            }
        }

        fn dma_offset(&self, address: u64) -> Option<usize> {
            if address < DMA_BASE {
                return None;
            }
            usize::try_from(address - DMA_BASE)
                .ok()
                .filter(|offset| *offset < self.dma.len())
        }

        fn write_rx_descriptor(&mut self, index: u16, descriptor: RxDescriptor) {
            let offset = self.dma_offset(RX_BASE + u64::from(index) * 16).unwrap();
            self.dma[offset..offset + 16].copy_from_slice(&descriptor.to_bytes());
        }

        fn mark_tx_done(&mut self, index: u16) {
            let address = TX_BASE + u64::from(index) * 16;
            let offset = self.dma_offset(address).unwrap();
            let upper = u32::from_le_bytes([
                self.dma[offset + 12],
                self.dma[offset + 13],
                self.dma[offset + 14],
                self.dma[offset + 15],
            ]) | TXD_STAT_DD;
            self.dma[offset + 12..offset + 16].copy_from_slice(&upper.to_le_bytes());
        }
    }

    impl crate::dma_access::MmioAccess for MockE1000e {
        fn read32(&mut self, offset: usize) -> u32 {
            if offset == CTRL && self.ctrl_rst_stuck {
                return self.mmio.read32(offset) | CTRL_RST;
            }
            self.mmio.read32(offset)
        }

        fn write32(&mut self, offset: usize, value: u32) {
            if offset == TDT {
                self.tx_tail_writes.push(value);
            }
            if offset == CTRL && value & CTRL_RST != 0 && !self.ctrl_rst_stuck {
                // Model reset completion by clearing CTRL.RST immediately.
                self.mmio.write32(offset, value & !CTRL_RST);
            } else {
                self.mmio.write32(offset, value);
            }
        }
    }

    impl DmaMemory for MockE1000e {
        fn read_u8(&self, address: u64) -> Option<u8> {
            let offset = self.dma_offset(address)?;
            self.dma.get(offset).copied()
        }

        fn write_u8(&mut self, address: u64, value: u8) -> bool {
            let Some(offset) = self.dma_offset(address) else {
                return false;
            };
            let Some(slot) = self.dma.get_mut(offset) else {
                return false;
            };
            *slot = value;
            true
        }
    }

    fn buffers() -> [u64; 8] {
        let mut buffers = [0u64; 8];
        for (index, buffer) in buffers.iter_mut().enumerate() {
            *buffer = RX_BUFFER_BASE + (index as u64) * 0x1000;
        }
        buffers
    }

    fn running() -> (E1000e, MockE1000e) {
        let mut bus = MockE1000e::new();
        let mut nic = E1000e::probe(&mut bus).expect("probe");
        let rx_buffers = buffers();
        nic.initialize(&mut bus, RX_BASE, 8, &rx_buffers, TX_BASE, 8)
            .expect("initialize");
        (nic, bus)
    }

    #[test]
    fn probe_and_reset_read_mac_and_link() {
        let mut bus = MockE1000e::new();
        let mut nic = E1000e::probe(&mut bus).unwrap();
        assert_eq!(nic.state(), E1000eState::Probed);
        nic.reset(&mut bus).unwrap();
        assert_eq!(nic.state(), E1000eState::Reset);
        assert_eq!(nic.mac(), MacAddress([0x00, 0x01, 0x02, 0x03, 0x04, 0x05]));
        assert_eq!(nic.link(), LinkState::Up);
        assert_eq!(nic.resets(), 1);
        assert_eq!(bus.mmio.read32(IMC), 0xffff_ffff);

        let mut absent = MockE1000e::new();
        absent.mmio.write32(STATUS, 0xffff_ffff);
        assert_eq!(
            E1000e::probe(&mut absent).err(),
            Some(NetError::DeviceFailed)
        );
    }

    #[test]
    fn reset_times_out_when_ctrl_reset_sticks() {
        let mut bus = MockE1000e::new();
        bus.ctrl_rst_stuck = true;
        let mut nic = E1000e::probe(&mut bus).unwrap();
        assert_eq!(nic.reset(&mut bus), Err(NetError::Timeout));
        assert_eq!(nic.state(), E1000eState::Faulted);
    }

    #[test]
    fn initialize_programs_rings_and_enables_controller() {
        let (nic, mut bus) = running();
        assert_eq!(nic.state(), E1000eState::Running);
        assert_eq!(nic.link(), LinkState::Up);
        assert_eq!(bus.mmio.read32(RDBAL), RX_BASE as u32);
        assert_eq!(bus.mmio.read32(RDBAH), (RX_BASE >> 32) as u32);
        assert_eq!(bus.mmio.read32(RDLEN), 8 * 16);
        assert_eq!(bus.mmio.read32(RDH), 0);
        assert_eq!(bus.mmio.read32(RDT), 7);
        assert_eq!(bus.mmio.read32(TDBAL), TX_BASE as u32);
        assert_eq!(bus.mmio.read32(TDLEN), 8 * 16);
        assert_eq!(bus.mmio.read32(TDH), 0);
        assert_eq!(bus.mmio.read32(TDT), 0);
        assert_eq!(bus.mmio.read32(RCTL), RCTL_EN | RCTL_BAM | RCTL_SECRC);
        assert_eq!(bus.mmio.read32(RCTL) & (RCTL_UPE | RCTL_MPE | RCTL_SBP), 0);
        assert_eq!(bus.mmio.read32(TCTL) & TCTL_EN, TCTL_EN);
        assert_eq!(bus.mmio.read32(TCTL) & TCTL_PSP, TCTL_PSP);
        // First receive descriptor carries the first buffer address.
        let offset = bus.dma_offset(RX_BASE).unwrap();
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bus.dma[offset..offset + 16]);
        let descriptor = RxDescriptor::from_bytes(&raw);
        assert_eq!(descriptor.buffer_address, RX_BUFFER_BASE);
        assert!(!descriptor.done());
    }

    #[test]
    fn ring_setup_rejects_invalid_geometry_and_missing_buffers() {
        let mut bus = MockE1000e::new();
        let mut nic = E1000e::probe(&mut bus).unwrap();
        nic.reset(&mut bus).unwrap();
        let small = buffers();
        assert_eq!(
            nic.setup_rx_ring(&mut bus, RX_BASE, 4, &small[..4]),
            Err(NetError::InvalidQueue)
        );
        assert_eq!(
            nic.setup_rx_ring(&mut bus, RX_BASE, 8, &small[..7]),
            Err(NetError::InvalidQueue)
        );
        assert_eq!(
            nic.setup_rx_ring(&mut bus, RX_BASE + 1, 8, &small),
            Err(NetError::InvalidQueue)
        );
        let mut bad_buffers = buffers();
        bad_buffers[0] = 0;
        assert_eq!(
            nic.setup_rx_ring(&mut bus, RX_BASE, 8, &bad_buffers),
            Err(NetError::InvalidMemory)
        );
        assert_eq!(
            nic.setup_tx_ring(&mut bus, TX_BASE, 12),
            Err(NetError::InvalidQueue)
        );
        assert_eq!(nic.start(&mut bus), Err(NetError::NotReady));
    }

    #[test]
    fn receive_returns_done_frame_and_reclaims_descriptor() {
        let (mut nic, mut bus) = running();
        // Mark descriptor 0 done with a 60-byte frame.
        let mut descriptor = RxDescriptor::empty(RX_BUFFER_BASE).unwrap();
        descriptor.length = 60;
        descriptor.checksum = 0x1234;
        descriptor.status = RXD_STAT_DD | RXD_STAT_EOP;
        bus.write_rx_descriptor(0, descriptor);
        let frame = nic.receive(&mut bus).unwrap().expect("frame");
        assert_eq!(frame.buffer_address, RX_BUFFER_BASE);
        assert_eq!(frame.length, 60);
        assert_eq!(frame.checksum, 0x1234);
        assert_eq!(nic.received_frames(), 1);
        assert_eq!(bus.mmio.read32(RDT), 0);
        // The descriptor was cleared for reuse.
        let offset = bus.dma_offset(RX_BASE).unwrap();
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bus.dma[offset..offset + 16]);
        let cleaned = RxDescriptor::from_bytes(&raw);
        assert!(!cleaned.done());
        assert_eq!(cleaned.buffer_address, RX_BUFFER_BASE);
        // Second receive sees descriptor 1 with DD clear -> None.
        assert!(nic.receive(&mut bus).unwrap().is_none());
    }

    #[test]
    fn receive_detects_errors_and_malformed_lengths() {
        let (mut nic, mut bus) = running();
        let mut descriptor = RxDescriptor::empty(RX_BUFFER_BASE).unwrap();
        descriptor.length = 60;
        descriptor.errors = RXD_ERR_RXE;
        descriptor.status = RXD_STAT_DD | RXD_STAT_EOP;
        bus.write_rx_descriptor(0, descriptor);
        assert_eq!(nic.receive(&mut bus), Err(NetError::InvalidFrame));
        assert_eq!(nic.receive_errors(), 1);
        assert_eq!(bus.mmio.read32(RDT), 0);

        let mut too_long = RxDescriptor::empty(RX_BUFFER_BASE + 0x1000).unwrap();
        too_long.length = 3000;
        too_long.status = RXD_STAT_DD | RXD_STAT_EOP;
        bus.write_rx_descriptor(1, too_long);
        assert_eq!(nic.receive(&mut bus), Err(NetError::InvalidFrame));
        assert_eq!(nic.receive_errors(), 2);

        let mut short = RxDescriptor::empty(RX_BUFFER_BASE + 0x2000).unwrap();
        short.length = 10;
        short.status = RXD_STAT_DD | RXD_STAT_EOP;
        bus.write_rx_descriptor(2, short);
        assert_eq!(nic.receive(&mut bus), Err(NetError::InvalidFrame));

        let mut no_eop = RxDescriptor::empty(RX_BUFFER_BASE + 0x3000).unwrap();
        no_eop.length = 60;
        no_eop.status = RXD_STAT_DD;
        bus.write_rx_descriptor(3, no_eop);
        assert_eq!(nic.receive(&mut bus), Err(NetError::InvalidFrame));
        assert_eq!(nic.receive_errors(), 4);
    }

    #[test]
    fn receive_rejects_modified_buffer_address() {
        let (mut nic, mut bus) = running();
        let mut descriptor = RxDescriptor::empty(RX_BUFFER_BASE + 0x1000).unwrap();
        descriptor.length = 60;
        descriptor.status = RXD_STAT_DD | RXD_STAT_EOP;
        bus.write_rx_descriptor(0, descriptor);
        assert_eq!(nic.receive(&mut bus), Err(NetError::CorruptDescriptor));
        assert_eq!(nic.receive_errors(), 1);
    }

    #[test]
    fn transmit_writes_descriptor_and_reaps_in_order() {
        let (mut nic, mut bus) = running();
        let frame = DMA_BASE + 0x8000;
        nic.transmit(&mut bus, frame, 60).expect("tx");
        assert_eq!(nic.transmitted_frames(), 1);
        assert_eq!(bus.tx_tail_writes, vec![0, 1]);
        assert_eq!(bus.mmio.read32(TDT), 1);
        let offset = bus.dma_offset(TX_BASE).unwrap();
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&bus.dma[offset..offset + 16]);
        let descriptor = TxDescriptor::from_bytes(&raw);
        assert_eq!(descriptor.buffer_address, frame);
        assert_eq!(descriptor.length(), 60);
        assert!(descriptor.report_status());
        assert_eq!(
            descriptor.lower & (TXD_CMD_EOP | TXD_CMD_IFCS | TXD_CMD_RS),
            TXD_CMD_EOP | TXD_CMD_IFCS | TXD_CMD_RS
        );
        assert_eq!(nic.free_tx_descriptors(), 7);
        assert_eq!(nic.reap_transmit(&mut bus), Ok(0));

        bus.mark_tx_done(0);
        assert_eq!(nic.reap_transmit(&mut bus), Ok(1));
        assert_eq!(nic.free_tx_descriptors(), 8);

        // Submit another frame after reaping.
        nic.transmit(&mut bus, frame, 64).unwrap();
        assert_eq!(bus.tx_tail_writes, vec![0, 1, 2]);
        assert_eq!(nic.free_tx_descriptors(), 7);
    }

    #[test]
    fn transmit_wraps_ring_and_reports_full() {
        let (mut nic, mut bus) = running();
        let frame = DMA_BASE + 0x8000;
        for _ in 0..8 {
            nic.transmit(&mut bus, frame, 60).unwrap();
        }
        assert_eq!(nic.free_tx_descriptors(), 0);
        assert_eq!(bus.mmio.read32(TDT), 0);
        assert_eq!(nic.transmit(&mut bus, frame, 60), Err(NetError::RingFull));
        // Reclaim descriptor 0 and wrap around to reuse it last.
        bus.mark_tx_done(0);
        assert_eq!(nic.reap_transmit(&mut bus), Ok(1));
        nic.transmit(&mut bus, frame, 60).unwrap();
        assert_eq!(bus.tx_tail_writes.last(), Some(&1));
        assert_eq!(nic.free_tx_descriptors(), 0);
    }

    #[test]
    fn transmit_validates_length_link_and_buffers() {
        let (mut nic, mut bus) = running();
        let frame = DMA_BASE + 0x8000;
        assert_eq!(
            nic.transmit(&mut bus, frame, 13),
            Err(NetError::InvalidFrame)
        );
        assert_eq!(
            nic.transmit(&mut bus, frame, 1519),
            Err(NetError::InvalidFrame)
        );
        assert_eq!(nic.transmit(&mut bus, 0, 60), Err(NetError::InvalidFrame));
        assert_eq!(
            nic.transmit(&mut bus, DMA_BASE + DMA_SIZE as u64, 60),
            Err(NetError::InvalidFrame)
        );

        bus.mmio.write32(STATUS, 0);
        assert_eq!(nic.refresh_link(&mut bus), LinkState::Down);
        assert_eq!(nic.transmit(&mut bus, frame, 60), Err(NetError::LinkDown));
        assert_eq!(nic.transmit_errors(), 1);
        bus.mmio.write32(STATUS, STATUS_LU | STATUS_LSC);
        assert_eq!(nic.refresh_link(&mut bus), LinkState::Up);
        nic.transmit(&mut bus, frame, 60).expect("tx after link up");
    }

    #[test]
    fn interrupts_and_descriptor_roundtrips() {
        let (nic, mut bus) = running();
        bus.mmio.write32(ICR, 0x80);
        assert_eq!(nic.acknowledge_interrupt(&mut bus), 0x80);
        let enabled = bus.mmio.read32(RCTL);
        assert_eq!(enabled & RCTL_LPE, 0);
        let rx = RxDescriptor::empty(0x2000).unwrap();
        assert_eq!(RxDescriptor::from_bytes(&rx.to_bytes()), rx);
        let tx = TxDescriptor::single(0x2000, 64).unwrap();
        assert_eq!(TxDescriptor::from_bytes(&tx.to_bytes()), tx);
        assert!(TxDescriptor::single(0, 64).is_err());
        assert!(RxDescriptor::empty(0x2004).is_err());
    }
}
