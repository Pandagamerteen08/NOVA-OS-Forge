//! Portable VirtIO-net modern and legacy controller primitives.
//!
//! The modern transport uses the VirtIO 1.x PCI common/device/ISR/notify
//! configuration layout (PCI capability types 1-4). The legacy transport uses
//! the 0x00-0x13 I/O register window and page-frame-number queue setup. Split
//! virtqueue descriptor/available/used rings are validated and manipulated
//! through [`DmaMemory`]; devices never supply trusted descriptor indices.

use super::{LinkState, MacAddress, NetError};
use crate::dma_access::DmaMemory;

// Modern common configuration register offsets.
pub const COMMON_DEVICE_FEATURE_SELECT: usize = 0x00;
pub const COMMON_DEVICE_FEATURE: usize = 0x04;
pub const COMMON_DRIVER_FEATURE_SELECT: usize = 0x08;
pub const COMMON_DRIVER_FEATURE: usize = 0x0C;
pub const COMMON_MSIX_CONFIG: usize = 0x10;
pub const COMMON_NUM_QUEUES: usize = 0x12;
pub const COMMON_DEVICE_STATUS: usize = 0x14;
pub const COMMON_CONFIG_GENERATION: usize = 0x15;
pub const COMMON_QUEUE_SELECT: usize = 0x16;
pub const COMMON_QUEUE_SIZE: usize = 0x18;
pub const COMMON_QUEUE_MSIX_VECTOR: usize = 0x1A;
pub const COMMON_QUEUE_ENABLE: usize = 0x1C;
pub const COMMON_QUEUE_NOTIFY_OFF: usize = 0x1E;
pub const COMMON_QUEUE_DESC: usize = 0x20;
pub const COMMON_QUEUE_DRIVER: usize = 0x28;
pub const COMMON_QUEUE_DEVICE: usize = 0x30;

// Legacy I/O register offsets.
pub const LEGACY_HOST_FEATURES: usize = 0x00;
pub const LEGACY_GUEST_FEATURES: usize = 0x04;
pub const LEGACY_QUEUE_ADDRESS: usize = 0x08;
pub const LEGACY_QUEUE_SIZE: usize = 0x0C;
pub const LEGACY_QUEUE_SELECT: usize = 0x0E;
pub const LEGACY_QUEUE_NOTIFY: usize = 0x10;
pub const LEGACY_DEVICE_STATUS: usize = 0x12;
pub const LEGACY_ISR: usize = 0x13;
pub const LEGACY_DEVICE_CONFIG: usize = 0x14;

// PCI capability configuration types.
pub const VIRTIO_PCI_CAP_COMMON_CFG: u8 = 1;
pub const VIRTIO_PCI_CAP_NOTIFY_CFG: u8 = 2;
pub const VIRTIO_PCI_CAP_ISR_CFG: u8 = 3;
pub const VIRTIO_PCI_CAP_DEVICE_CFG: u8 = 4;

// Device status bits.
pub const STATUS_ACKNOWLEDGE: u8 = 1;
pub const STATUS_DRIVER: u8 = 2;
pub const STATUS_DRIVER_OK: u8 = 4;
pub const STATUS_FEATURES_OK: u8 = 8;
pub const STATUS_NEEDS_RESET: u8 = 64;
pub const STATUS_FAILED: u8 = 128;

// Feature bits.
pub const VIRTIO_NET_F_MAC: u64 = 1 << 5;
pub const VIRTIO_NET_F_STATUS: u64 = 1 << 16;
pub const VIRTIO_NET_F_MRG_RXBUF: u64 = 1 << 15;
pub const VIRTIO_F_ANY_LAYOUT: u64 = 1 << 27;
pub const VIRTIO_RING_F_INDIRECT_DESC: u64 = 1 << 28;
pub const VIRTIO_F_VERSION_1: u64 = 1 << 32;
pub const VIRTIO_NET_FEATURES: u64 =
    VIRTIO_NET_F_MAC | VIRTIO_NET_F_STATUS | VIRTIO_F_VERSION_1 | VIRTIO_RING_F_INDIRECT_DESC;

// Virtqueue descriptor flags.
pub const VRING_DESC_F_NEXT: u16 = 1;
pub const VRING_DESC_F_WRITE: u16 = 2;
pub const VRING_DESC_F_INDIRECT: u16 = 4;

// VirtIO-net header lengths.
pub const VIRTIO_NET_HDR_LEGACY: usize = 10;
pub const VIRTIO_NET_HDR_MODERN: usize = 12;
/// Maximum descriptors in one bounded queue.
pub const MAX_QUEUE_SIZE: usize = 256;
/// Largest single Ethernet frame payload accepted.
pub const MAX_NET_FRAME_BYTES: usize = 1514;
/// Minimum Ethernet frame header bytes.
pub const MIN_NET_FRAME_BYTES: usize = 14;

// ISR bits.
pub const ISR_QUEUE_INTERRUPT: u8 = 1;
pub const ISR_CONFIG_CHANGE: u8 = 2;

/// One VirtIO PCI capability structure (16 bytes, 20 bytes for notify).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VirtioPciCapability {
    /// Capability configuration type (1 common, 2 notify, 3 ISR, 4 device).
    pub cfg_type: u8,
    /// PCI BAR index (0-5).
    pub bar: u8,
    /// Offset within the BAR.
    pub offset: u32,
    /// Length in bytes.
    pub length: u32,
    /// Notify queue-notify offset multiplier (notify capability only).
    pub notify_multiplier: u32,
}

impl VirtioPciCapability {
    /// Parses one VirtIO PCI capability from PCI config bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, NetError> {
        if bytes.len() < 16 || bytes[0] != 0x09 {
            return Err(NetError::MalformedCapability);
        }
        let cfg_type = bytes[3];
        if !(VIRTIO_PCI_CAP_COMMON_CFG..=VIRTIO_PCI_CAP_DEVICE_CFG).contains(&cfg_type) {
            return Err(NetError::MalformedCapability);
        }
        let bar = bytes[4];
        if bar > 5 || bytes[5] != 0 || bytes[6] != 0 || bytes[7] != 0 {
            return Err(NetError::MalformedCapability);
        }
        let offset = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let length = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        if length == 0 {
            return Err(NetError::MalformedCapability);
        }
        let notify_multiplier = if cfg_type == VIRTIO_PCI_CAP_NOTIFY_CFG {
            if bytes.len() < 20 {
                return Err(NetError::MalformedCapability);
            }
            u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]])
        } else {
            0
        };
        Ok(Self {
            cfg_type,
            bar,
            offset,
            length,
            notify_multiplier,
        })
    }
}

/// Byte-width register access required by the modern configuration layout.
pub trait VirtioModernTransport {
    /// Reads an 8-bit common configuration register.
    fn read_common8(&mut self, offset: usize) -> u8;
    /// Reads a 16-bit little-endian common configuration register.
    fn read_common16(&mut self, offset: usize) -> u16;
    /// Reads a 32-bit little-endian common configuration register.
    fn read_common32(&mut self, offset: usize) -> u32;
    /// Reads a 64-bit little-endian common configuration register.
    fn read_common64(&mut self, offset: usize) -> u64 {
        u64::from(self.read_common32(offset)) | (u64::from(self.read_common32(offset + 4)) << 32)
    }
    /// Writes an 8-bit common configuration register.
    fn write_common8(&mut self, offset: usize, value: u8);
    /// Writes a 16-bit common configuration register.
    fn write_common16(&mut self, offset: usize, value: u16);
    /// Writes a 32-bit common configuration register.
    fn write_common32(&mut self, offset: usize, value: u32);
    /// Writes a 64-bit common configuration register.
    fn write_common64(&mut self, offset: usize, value: u64) {
        self.write_common32(offset, value as u32);
        self.write_common32(offset + 4, (value >> 32) as u32);
    }
    /// Writes one queue notification using its device-provided notify offset.
    fn notify_queue(&mut self, queue_notify_off: u16, queue_index: u16);
    /// Reads and acknowledges the ISR status byte.
    fn read_and_ack_isr(&mut self) -> u8;
    /// Reads device-specific configuration bytes.
    fn read_device_config(&mut self, offset: usize, output: &mut [u8]) -> bool;
}

/// Byte-width register access required by legacy VirtIO PCI I/O.
pub trait VirtioLegacyTransport {
    /// Reads an 8-bit legacy I/O register.
    fn read_io8(&mut self, offset: usize) -> u8;
    /// Reads a 16-bit I/O register.
    fn read_io16(&mut self, offset: usize) -> u16;
    /// Reads a 32-bit I/O register.
    fn read_io32(&mut self, offset: usize) -> u32;
    /// Writes an 8-bit I/O register.
    fn write_io8(&mut self, offset: usize, value: u8);
    /// Writes a 16-bit I/O register.
    fn write_io16(&mut self, offset: usize, value: u16);
    /// Writes a 32-bit I/O register.
    fn write_io32(&mut self, offset: usize, value: u32);
    /// Notifies the device that a queue has new buffers.
    fn notify_legacy(&mut self, queue_index: u16);
}

/// Physical addresses of one split virtqueue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SplitQueueLayout {
    /// Descriptor table physical address (16-byte aligned).
    pub descriptors: u64,
    /// Available ring physical address (2-byte aligned).
    pub available: u64,
    /// Used ring physical address (4-byte aligned).
    pub used: u64,
    /// Number of descriptors (power of two, 1..=256).
    pub size: u16,
}

impl SplitQueueLayout {
    /// Validates a directly-addressed modern split queue layout.
    pub fn validate(&self, dma: &impl DmaMemory) -> Result<(), NetError> {
        if self.size == 0
            || usize::from(self.size) > MAX_QUEUE_SIZE
            || !self.size.is_power_of_two()
            || self.descriptors == 0
            || !self.descriptors.is_multiple_of(16)
            || self.available == 0
            || !self.available.is_multiple_of(2)
            || self.used == 0
            || !self.used.is_multiple_of(4)
        {
            return Err(NetError::InvalidQueue);
        }
        let sizes = [
            usize::from(self.size) * 16,
            usize::from(self.size) * 2 + 6,
            usize::from(self.size) * 8 + 6,
        ];
        let bases = [self.descriptors, self.available, self.used];
        for index in 0..3 {
            let end = bases[index]
                .checked_add(sizes[index] as u64)
                .ok_or(NetError::InvalidMemory)?;
            // Check that both ends are readable/writable by touching first and
            // last byte through read_u8.
            if dma.read_u8(bases[index]).is_none() || dma.read_u8(end - 1).is_none() {
                return Err(NetError::InvalidMemory);
            }
            for other in index + 1..3 {
                let other_end = bases[other]
                    .checked_add(sizes[other] as u64)
                    .ok_or(NetError::InvalidMemory)?;
                if bases[index] < other_end && bases[other] < end {
                    return Err(NetError::InvalidMemory);
                }
            }
        }
        Ok(())
    }

    /// Computes the legacy contiguous layout from one page-frame-number base.
    ///
    /// Descriptor table and available ring are contiguous; the used ring is
    /// aligned up to the next 4096-byte page per the legacy VirtIO layout.
    pub fn legacy_from_pfn(pfn: u32, size: u16) -> Result<Self, NetError> {
        if size == 0 || usize::from(size) > MAX_QUEUE_SIZE || !size.is_power_of_two() {
            return Err(NetError::InvalidQueue);
        }
        let base = u64::from(pfn) << 12;
        if base == 0 {
            return Err(NetError::InvalidQueue);
        }
        let desc = base;
        let avail = base + u64::from(size) * 16;
        let used_offset = align_up(u64::from(size) * 16 + u64::from(size) * 2 + 6, 4096)?;
        let used = base
            .checked_add(used_offset)
            .ok_or(NetError::InvalidMemory)?;
        Ok(Self {
            descriptors: desc,
            available: avail,
            used,
            size,
        })
    }

    /// Returns the legacy page-frame-number for an aligned layout base.
    pub fn legacy_pfn(base: u64) -> Result<u32, NetError> {
        if base == 0 || !base.is_multiple_of(4096) {
            return Err(NetError::InvalidQueue);
        }
        u32::try_from(base >> 12).map_err(|_| NetError::InvalidQueue)
    }
}

fn align_up(value: u64, alignment: u64) -> Result<u64, NetError> {
    if alignment == 0 || !alignment.is_power_of_two() {
        return Err(NetError::InvalidQueue);
    }
    value
        .checked_add(alignment - 1)
        .map(|v| v & !(alignment - 1))
        .ok_or(NetError::InvalidMemory)
}

/// One split virtqueue descriptor as stored in DMA memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Descriptor {
    /// Buffer physical address.
    pub address: u64,
    /// Buffer length in bytes.
    pub length: u32,
    /// Descriptor flags.
    pub flags: u16,
    /// Next descriptor index when `flags & VRING_DESC_F_NEXT` is set.
    pub next: u16,
}

impl Descriptor {
    /// Decodes one 16-byte descriptor.
    pub fn from_bytes(bytes: &[u8; 16]) -> Self {
        Self {
            address: u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]),
            length: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            flags: u16::from_le_bytes([bytes[12], bytes[13]]),
            next: u16::from_le_bytes([bytes[14], bytes[15]]),
        }
    }

    /// Encodes this descriptor into 16 bytes.
    pub fn to_bytes(self) -> [u8; 16] {
        let mut bytes = [0u8; 16];
        bytes[0..8].copy_from_slice(&self.address.to_le_bytes());
        bytes[8..12].copy_from_slice(&self.length.to_le_bytes());
        bytes[12..14].copy_from_slice(&self.flags.to_le_bytes());
        bytes[14..16].copy_from_slice(&self.next.to_le_bytes());
        bytes
    }
}

/// Completion popped from the used ring.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UsedCompletion {
    /// Head descriptor index.
    pub descriptor: u16,
    /// Number of bytes written by the device.
    pub written_length: u32,
}

/// Bounded split virtqueue driver state.
#[derive(Clone, Copy, Debug)]
pub struct VirtQueue {
    layout: SplitQueueLayout,
    available_index: u16,
    last_used_index: u16,
    free: [bool; MAX_QUEUE_SIZE],
    notify_offset: u16,
}

impl VirtQueue {
    /// Initializes a queue in zeroed DMA memory.
    pub fn new<D: DmaMemory>(
        dma: &mut D,
        layout: SplitQueueLayout,
        notify_offset: u16,
    ) -> Result<Self, NetError> {
        layout.validate(dma)?;
        let desc_bytes = usize::from(layout.size) * 16;
        let avail_bytes = usize::from(layout.size) * 2 + 6;
        let used_bytes = usize::from(layout.size) * 8 + 6;
        if !dma.fill(layout.descriptors, desc_bytes, 0)
            || !dma.fill(layout.available, avail_bytes, 0)
            || !dma.fill(layout.used, used_bytes, 0)
        {
            return Err(NetError::DmaFault);
        }
        let mut free = [false; MAX_QUEUE_SIZE];
        for slot in free.iter_mut().take(usize::from(layout.size)) {
            *slot = true;
        }
        Ok(Self {
            layout,
            available_index: 0,
            last_used_index: 0,
            free,
            notify_offset,
        })
    }

    /// Returns the queue layout.
    pub const fn layout(&self) -> SplitQueueLayout {
        self.layout
    }

    /// Returns the queue size.
    pub const fn size(&self) -> u16 {
        self.layout.size
    }

    /// Returns the next available-ring index.
    pub const fn available_index(&self) -> u16 {
        self.available_index
    }

    /// Returns the notify offset reported by the device.
    pub const fn notify_offset(&self) -> u16 {
        self.notify_offset
    }

    /// Returns the number of free descriptors.
    pub fn free_count(&self) -> u16 {
        self.free[..usize::from(self.layout.size)]
            .iter()
            .filter(|slot| **slot)
            .count() as u16
    }

    /// Reads a descriptor from the descriptor table.
    pub fn read_descriptor<D: DmaMemory>(
        &self,
        dma: &D,
        index: u16,
    ) -> Result<Descriptor, NetError> {
        if index >= self.layout.size {
            return Err(NetError::CorruptDescriptor);
        }
        let address = self.layout.descriptors + u64::from(index) * 16;
        let mut bytes = [0u8; 16];
        if !dma.read_bytes(address, &mut bytes) {
            return Err(NetError::DmaFault);
        }
        let descriptor = Descriptor::from_bytes(&bytes);
        if descriptor.flags & VRING_DESC_F_INDIRECT != 0 {
            return Err(NetError::UnsupportedFeature);
        }
        if descriptor.length == 0 || descriptor.address == 0 {
            return Err(NetError::CorruptDescriptor);
        }
        if descriptor.flags & VRING_DESC_F_NEXT != 0 && descriptor.next >= self.layout.size {
            return Err(NetError::CorruptDescriptor);
        }
        Ok(descriptor)
    }

    fn write_descriptor<D: DmaMemory>(
        &self,
        dma: &mut D,
        index: u16,
        descriptor: Descriptor,
    ) -> Result<(), NetError> {
        if index >= self.layout.size {
            return Err(NetError::CorruptDescriptor);
        }
        let address = self.layout.descriptors + u64::from(index) * 16;
        if dma.write_bytes(address, &descriptor.to_bytes()) {
            Ok(())
        } else {
            Err(NetError::DmaFault)
        }
    }

    fn allocate_descriptor(&mut self) -> Result<u16, NetError> {
        for index in 0..usize::from(self.layout.size) {
            if self.free[index] {
                self.free[index] = false;
                return Ok(index as u16);
            }
        }
        Err(NetError::RingFull)
    }

    fn free_descriptor_chain<D: DmaMemory>(&mut self, dma: &D, head: u16) -> Result<(), NetError> {
        let mut index = head;
        for _ in 0..=usize::from(self.layout.size) {
            if index >= self.layout.size {
                return Err(NetError::CorruptDescriptor);
            }
            if self.free[usize::from(index)] {
                return Err(NetError::CorruptDescriptor);
            }
            let descriptor = self.read_descriptor(dma, index)?;
            self.free[usize::from(index)] = true;
            if descriptor.flags & VRING_DESC_F_NEXT == 0 {
                return Ok(());
            }
            index = descriptor.next;
        }
        Err(NetError::CorruptDescriptor)
    }

    fn publish_available<D: DmaMemory>(&mut self, dma: &mut D, head: u16) -> Result<(), NetError> {
        let slot = usize::from(self.available_index % self.layout.size);
        let address = self
            .layout
            .available
            .checked_add(4 + (slot * 2) as u64)
            .ok_or(NetError::DmaFault)?;
        if !dma.write_u16(address, head) {
            return Err(NetError::DmaFault);
        }
        self.available_index = self.available_index.wrapping_add(1);
        let index_address = self
            .layout
            .available
            .checked_add(2)
            .ok_or(NetError::DmaFault)?;
        if !dma.write_u16(index_address, self.available_index) {
            return Err(NetError::DmaFault);
        }
        Ok(())
    }

    /// Posts one receive buffer descriptor with `VRING_DESC_F_WRITE`.
    pub fn post_receive<D: DmaMemory>(
        &mut self,
        dma: &mut D,
        buffer_address: u64,
        buffer_length: usize,
    ) -> Result<u16, NetError> {
        if buffer_address == 0
            || buffer_length == 0
            || buffer_length > u32::MAX as usize
            || !buffer_address.is_multiple_of(16)
        {
            return Err(NetError::InvalidFrame);
        }
        if dma.read_u8(buffer_address).is_none()
            || dma
                .read_u8(buffer_address + buffer_length as u64 - 1)
                .is_none()
        {
            return Err(NetError::InvalidFrame);
        }
        let descriptor_index = self.allocate_descriptor()?;
        let descriptor = Descriptor {
            address: buffer_address,
            length: buffer_length as u32,
            flags: VRING_DESC_F_WRITE,
            next: 0,
        };
        if let Err(error) = self.write_descriptor(dma, descriptor_index, descriptor) {
            self.free[usize::from(descriptor_index)] = true;
            return Err(error);
        }
        if let Err(error) = self.publish_available(dma, descriptor_index) {
            self.free[usize::from(descriptor_index)] = true;
            return Err(error);
        }
        Ok(descriptor_index)
    }

    /// Submits one transmit buffer or a header+payload two-descriptor chain.
    pub fn transmit<D: DmaMemory>(
        &mut self,
        dma: &mut D,
        header: Option<(u64, usize)>,
        payload_address: u64,
        payload_length: usize,
    ) -> Result<u16, NetError> {
        if payload_address == 0 || payload_length == 0 || payload_length > u32::MAX as usize {
            return Err(NetError::InvalidFrame);
        }
        let total = payload_length + header.map_or(0, |(_, len)| len);
        if !(MIN_NET_FRAME_BYTES..=MAX_NET_FRAME_BYTES + VIRTIO_NET_HDR_MODERN).contains(&total) {
            return Err(NetError::InvalidFrame);
        }
        if let Some((address, length)) = header
            && (address == 0 || length == 0 || length > 32)
        {
            return Err(NetError::InvalidFrame);
        }
        let head = self.allocate_descriptor()?;
        if let Some((address, length)) = header {
            let second = match self.allocate_descriptor() {
                Ok(index) => index,
                Err(error) => {
                    self.free[usize::from(head)] = true;
                    return Err(error);
                }
            };
            let first_descriptor = Descriptor {
                address,
                length: length as u32,
                flags: VRING_DESC_F_NEXT,
                next: second,
            };
            let second_descriptor = Descriptor {
                address: payload_address,
                length: payload_length as u32,
                flags: 0,
                next: 0,
            };
            if let Err(error) = self
                .write_descriptor(dma, head, first_descriptor)
                .and_then(|()| self.write_descriptor(dma, second, second_descriptor))
            {
                self.free[usize::from(head)] = true;
                self.free[usize::from(second)] = true;
                return Err(error);
            }
        } else {
            let descriptor = Descriptor {
                address: payload_address,
                length: payload_length as u32,
                flags: 0,
                next: 0,
            };
            if let Err(error) = self.write_descriptor(dma, head, descriptor) {
                self.free[usize::from(head)] = true;
                return Err(error);
            }
        }
        if let Err(error) = self.publish_available(dma, head) {
            let _ = self.free_descriptor_chain(dma, head);
            return Err(error);
        }
        Ok(head)
    }

    /// Returns the next used completion, if one is available.
    pub fn pop_used<D: DmaMemory>(
        &mut self,
        dma: &mut D,
    ) -> Result<Option<UsedCompletion>, NetError> {
        let used_index_address = self.layout.used.checked_add(2).ok_or(NetError::DmaFault)?;
        let used_index = dma.read_u16(used_index_address).ok_or(NetError::DmaFault)?;
        if used_index == self.last_used_index {
            return Ok(None);
        }
        let slot = usize::from(self.last_used_index % self.layout.size);
        let element = self
            .layout
            .used
            .checked_add(4 + (slot * 8) as u64)
            .ok_or(NetError::DmaFault)?;
        let head = dma.read_u32(element).ok_or(NetError::DmaFault)?;
        let written_length = dma.read_u32(element + 4).ok_or(NetError::DmaFault)?;
        if head >= u32::from(self.layout.size) {
            return Err(NetError::CorruptDescriptor);
        }
        let head = head as u16;
        self.free_descriptor_chain(dma, head)?;
        self.last_used_index = self.last_used_index.wrapping_add(1);
        Ok(Some(UsedCompletion {
            descriptor: head,
            written_length,
        }))
    }

    /// Returns a descriptor's buffer address and length after completion.
    pub fn completed_buffer<D: DmaMemory>(
        &self,
        dma: &D,
        descriptor: u16,
        written_length: u32,
    ) -> Result<(u64, usize), NetError> {
        let info = self.read_descriptor(dma, descriptor)?;
        let bounded = (written_length as usize).min(info.length as usize);
        Ok((info.address, bounded))
    }
}

/// Received VirtIO-net frame descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VirtioRxFrame {
    /// DMA buffer address holding the complete receive buffer.
    pub buffer_address: u64,
    /// Length written by the device (includes the VirtIO-net header).
    pub written_length: usize,
    /// Offset of the Ethernet frame within the buffer (10 or 12 bytes).
    pub frame_offset: usize,
    /// Ethernet frame length after removing the header.
    pub frame_length: usize,
}

/// Negotiated-link and feature state shared by modern and legacy operations.
#[derive(Clone, Copy, Debug)]
struct VirtioCommon {
    negotiated: u64,
    mac: MacAddress,
    link: LinkState,
    header_length: usize,
    rx: Option<VirtQueue>,
    tx: Option<VirtQueue>,
    isr_events: u8,
    completed_rx: u32,
    completed_tx: u32,
    rx_errors: u32,
}

impl VirtioCommon {
    const fn new(header_length: usize) -> Self {
        Self {
            negotiated: 0,
            mac: MacAddress([0; 6]),
            link: LinkState::Down,
            header_length,
            rx: None,
            tx: None,
            isr_events: 0,
            completed_rx: 0,
            completed_tx: 0,
            rx_errors: 0,
        }
    }

    fn receive<D: DmaMemory>(&mut self, dma: &mut D) -> Result<Option<VirtioRxFrame>, NetError> {
        let Some(queue) = self.rx.as_mut() else {
            return Err(NetError::NotReady);
        };
        let Some(used) = queue.pop_used(dma)? else {
            return Ok(None);
        };
        let (buffer_address, written_length) =
            queue.completed_buffer(dma, used.descriptor, used.written_length)?;
        self.completed_rx = self.completed_rx.saturating_add(1);
        if written_length < self.header_length {
            self.rx_errors = self.rx_errors.saturating_add(1);
            return Err(NetError::InvalidFrame);
        }
        let frame_length = written_length - self.header_length;
        if frame_length > MAX_NET_FRAME_BYTES {
            self.rx_errors = self.rx_errors.saturating_add(1);
            return Err(NetError::InvalidFrame);
        }
        Ok(Some(VirtioRxFrame {
            buffer_address,
            written_length,
            frame_offset: self.header_length,
            frame_length,
        }))
    }

    fn post_rx<D: DmaMemory>(
        &mut self,
        dma: &mut D,
        buffer_address: u64,
        buffer_length: usize,
    ) -> Result<u16, NetError> {
        let Some(queue) = self.rx.as_mut() else {
            return Err(NetError::NotReady);
        };
        if buffer_length < self.header_length + MIN_NET_FRAME_BYTES {
            return Err(NetError::InvalidFrame);
        }
        queue.post_receive(dma, buffer_address, buffer_length)
    }

    fn transmit<D: DmaMemory>(
        &mut self,
        dma: &mut D,
        header: Option<(u64, usize)>,
        payload_address: u64,
        payload_length: usize,
    ) -> Result<u16, NetError> {
        if self.link != LinkState::Up {
            return Err(NetError::LinkDown);
        }
        let Some(queue) = self.tx.as_mut() else {
            return Err(NetError::NotReady);
        };
        let index = queue.transmit(dma, header, payload_address, payload_length)?;
        self.completed_tx = self.completed_tx.saturating_add(1);
        Ok(index)
    }

    fn reap_tx<D: DmaMemory>(&mut self, dma: &mut D) -> Result<u32, NetError> {
        let Some(queue) = self.tx.as_mut() else {
            return Err(NetError::NotReady);
        };
        let mut count = 0u32;
        while queue.pop_used(dma)?.is_some() {
            count = count.saturating_add(1);
        }
        Ok(count)
    }
}

/// Stateful modern (VirtIO 1.x PCI) network device.
#[derive(Clone, Copy, Debug)]
pub struct VirtioNet {
    common: VirtioCommon,
    device_status: u8,
    device_features: u64,
    rx_notify_offset: u16,
    tx_notify_offset: u16,
}

impl VirtioNet {
    /// Creates a modern device object before initialization.
    pub const fn new_modern() -> Self {
        Self {
            common: VirtioCommon::new(VIRTIO_NET_HDR_MODERN),
            device_status: 0,
            device_features: 0,
            rx_notify_offset: 0,
            tx_notify_offset: 0,
        }
    }

    /// Negotiated feature bitmap.
    pub const fn negotiated_features(&self) -> u64 {
        self.common.negotiated
    }

    /// Current MAC address reported by the device.
    pub const fn mac(&self) -> MacAddress {
        self.common.mac
    }

    /// Current link state.
    pub const fn link(&self) -> LinkState {
        self.common.link
    }

    /// Device status register.
    pub const fn status(&self) -> u8 {
        self.device_status
    }

    /// Number of received frames consumed.
    pub const fn received_frames(&self) -> u32 {
        self.common.completed_rx
    }

    /// Number of transmit completions submitted.
    pub const fn transmitted_frames(&self) -> u32 {
        self.common.completed_tx
    }

    /// Number of malformed/short receive buffers observed.
    pub const fn receive_errors(&self) -> u32 {
        self.common.rx_errors
    }

    /// Initializes a modern device with RX queue 0 and TX queue 1.
    pub fn initialize_modern<T: VirtioModernTransport, D: DmaMemory>(
        &mut self,
        transport: &mut T,
        dma: &mut D,
        rx_layout: SplitQueueLayout,
        tx_layout: SplitQueueLayout,
    ) -> Result<(), NetError> {
        transport.write_common8(COMMON_DEVICE_STATUS, 0);
        transport.write_common8(COMMON_DEVICE_STATUS, STATUS_ACKNOWLEDGE);
        transport.write_common8(COMMON_DEVICE_STATUS, STATUS_ACKNOWLEDGE | STATUS_DRIVER);
        transport.write_common32(COMMON_DEVICE_FEATURE_SELECT, 0);
        let low = transport.read_common32(COMMON_DEVICE_FEATURE);
        transport.write_common32(COMMON_DEVICE_FEATURE_SELECT, 1);
        let high = transport.read_common32(COMMON_DEVICE_FEATURE);
        let device_features = u64::from(low) | (u64::from(high) << 32);
        if device_features & VIRTIO_F_VERSION_1 == 0 {
            self.device_status = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FAILED;
            transport.write_common8(COMMON_DEVICE_STATUS, self.device_status);
            return Err(NetError::UnsupportedFeature);
        }
        let negotiated = device_features & VIRTIO_NET_FEATURES;
        // Do not negotiate mergeable RX buffers; the bounded path uses one
        // descriptor per receive frame and one header+payload TX chain.
        let negotiated = negotiated & !VIRTIO_NET_F_MRG_RXBUF;
        transport.write_common32(COMMON_DRIVER_FEATURE_SELECT, 0);
        transport.write_common32(COMMON_DRIVER_FEATURE, negotiated as u32);
        transport.write_common32(COMMON_DRIVER_FEATURE_SELECT, 1);
        transport.write_common32(COMMON_DRIVER_FEATURE, (negotiated >> 32) as u32);
        let status = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK;
        transport.write_common8(COMMON_DEVICE_STATUS, status);
        if transport.read_common8(COMMON_DEVICE_STATUS) & STATUS_FEATURES_OK == 0 {
            transport.write_common8(
                COMMON_DEVICE_STATUS,
                STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FAILED,
            );
            return Err(NetError::DeviceFailed);
        }

        let num_queues = transport.read_common16(COMMON_NUM_QUEUES);
        if num_queues < 2 {
            return Err(NetError::InvalidCapability);
        }
        let rx_notify = Self::setup_modern_queue(transport, dma, 0, rx_layout)?;
        let tx_notify = Self::setup_modern_queue(transport, dma, 1, tx_layout)?;

        let mut mac_bytes = [0u8; 6];
        if negotiated & VIRTIO_NET_F_MAC != 0 && !transport.read_device_config(0, &mut mac_bytes) {
            return Err(NetError::DeviceFailed);
        }
        let mac = if negotiated & VIRTIO_NET_F_MAC != 0 {
            MacAddress(mac_bytes)
        } else {
            MacAddress([0; 6])
        };
        let mut link = LinkState::Up;
        if negotiated & VIRTIO_NET_F_STATUS != 0 {
            let mut status_bytes = [0u8; 2];
            if transport.read_device_config(6, &mut status_bytes) {
                let raw = u16::from_le_bytes(status_bytes);
                link = if raw & 1 != 0 {
                    LinkState::Up
                } else {
                    LinkState::Down
                };
            }
        }
        let final_status = status | STATUS_DRIVER_OK;
        transport.write_common8(COMMON_DEVICE_STATUS, final_status);
        if transport.read_common8(COMMON_DEVICE_STATUS) & STATUS_FAILED != 0 {
            return Err(NetError::DeviceFailed);
        }

        let rx = self.common.rx.take();
        self.common = VirtioCommon::new(VIRTIO_NET_HDR_MODERN);
        self.common.negotiated = negotiated;
        self.common.mac = mac;
        self.common.link = link;
        self.common.rx = rx;
        self.common.tx = None;
        // Reuse already-created queues created in setup helper.
        let (rx_queue, tx_queue) = {
            // setup_modern_queue wrote queues into temporaries; recreate from
            // the DMA memory is unnecessary, so initialize them directly here.
            let rx_queue = VirtQueue::new(dma, rx_layout, rx_notify)?;
            let tx_queue = VirtQueue::new(dma, tx_layout, tx_notify)?;
            (rx_queue, tx_queue)
        };
        self.common.rx = Some(rx_queue);
        self.common.tx = Some(tx_queue);
        self.rx_notify_offset = rx_notify;
        self.tx_notify_offset = tx_notify;
        self.device_status = final_status;
        self.device_features = device_features;
        Ok(())
    }

    fn setup_modern_queue<T: VirtioModernTransport, D: DmaMemory>(
        transport: &mut T,
        dma: &mut D,
        queue_index: u16,
        layout: SplitQueueLayout,
    ) -> Result<u16, NetError> {
        layout.validate(dma)?;
        transport.write_common16(COMMON_QUEUE_SELECT, queue_index);
        let max_size = transport.read_common16(COMMON_QUEUE_SIZE);
        if max_size == 0 || layout.size > max_size {
            return Err(NetError::InvalidQueue);
        }
        transport.write_common16(COMMON_QUEUE_SIZE, layout.size);
        transport.write_common64(COMMON_QUEUE_DESC, layout.descriptors);
        transport.write_common64(COMMON_QUEUE_DRIVER, layout.available);
        transport.write_common64(COMMON_QUEUE_DEVICE, layout.used);
        transport.write_common16(COMMON_QUEUE_MSIX_VECTOR, 0xffff);
        transport.write_common16(COMMON_QUEUE_ENABLE, 1);
        if transport.read_common16(COMMON_QUEUE_ENABLE) & 1 == 0 {
            return Err(NetError::DeviceFailed);
        }
        Ok(transport.read_common16(COMMON_QUEUE_NOTIFY_OFF))
    }

    /// Posts one receive buffer and notifies RX queue 0.
    pub fn post_receive<T: VirtioModernTransport, D: DmaMemory>(
        &mut self,
        transport: &mut T,
        dma: &mut D,
        buffer_address: u64,
        buffer_length: usize,
    ) -> Result<u16, NetError> {
        let index = self.common.post_rx(dma, buffer_address, buffer_length)?;
        transport.notify_queue(self.rx_notify_offset, 0);
        Ok(index)
    }

    /// Submits one transmit frame from a single buffer (which includes the
    /// VirtIO-net header) and notifies TX queue 1.
    pub fn transmit<T: VirtioModernTransport, D: DmaMemory>(
        &mut self,
        transport: &mut T,
        dma: &mut D,
        frame_address: u64,
        frame_length: usize,
    ) -> Result<u16, NetError> {
        let index = self
            .common
            .transmit(dma, None, frame_address, frame_length)?;
        transport.notify_queue(self.tx_notify_offset, 1);
        Ok(index)
    }

    /// Submits a transmit header and payload as a two-descriptor chain.
    pub fn transmit_chain<T: VirtioModernTransport, D: DmaMemory>(
        &mut self,
        transport: &mut T,
        dma: &mut D,
        header_address: u64,
        header_length: usize,
        payload_address: u64,
        payload_length: usize,
    ) -> Result<u16, NetError> {
        let index = self.common.transmit(
            dma,
            Some((header_address, header_length)),
            payload_address,
            payload_length,
        )?;
        transport.notify_queue(self.tx_notify_offset, 1);
        Ok(index)
    }

    /// Polls the receive used ring.
    pub fn poll_receive<D: DmaMemory>(
        &mut self,
        dma: &mut D,
    ) -> Result<Option<VirtioRxFrame>, NetError> {
        self.common.receive(dma)
    }

    /// Reaps completed transmit buffers.
    pub fn reap_transmit<D: DmaMemory>(&mut self, dma: &mut D) -> Result<u32, NetError> {
        self.common.reap_tx(dma)
    }

    /// Reads and acknowledges the ISR status byte.
    pub fn service_interrupt<T: VirtioModernTransport>(&mut self, transport: &mut T) -> u8 {
        let isr = transport.read_and_ack_isr();
        self.common.isr_events |= isr;
        isr
    }

    /// Refreshes link state from the device-specific status field.
    pub fn refresh_link<T: VirtioModernTransport>(&mut self, transport: &mut T) -> LinkState {
        if self.common.negotiated & VIRTIO_NET_F_STATUS == 0 {
            return self.common.link;
        }
        let mut bytes = [0u8; 2];
        if transport.read_device_config(6, &mut bytes) {
            self.common.link = if u16::from_le_bytes(bytes) & 1 != 0 {
                LinkState::Up
            } else {
                LinkState::Down
            };
        }
        self.common.link
    }

    /// Resets the device through the common status register.
    pub fn reset<T: VirtioModernTransport>(&mut self, transport: &mut T) {
        transport.write_common8(COMMON_DEVICE_STATUS, 0);
        self.device_status = 0;
        self.common.rx = None;
        self.common.tx = None;
        self.common.link = LinkState::Down;
    }

    /// Returns the RX queue reference for diagnostics.
    pub const fn rx_queue(&self) -> Option<&VirtQueue> {
        self.common.rx.as_ref()
    }

    /// Returns the TX queue reference for diagnostics.
    pub const fn tx_queue(&self) -> Option<&VirtQueue> {
        self.common.tx.as_ref()
    }
}

/// Stateful legacy (transitional VirtIO PCI) network device.
#[derive(Clone, Copy, Debug)]
pub struct LegacyVirtioNet {
    common: VirtioCommon,
    device_status: u8,
}

impl LegacyVirtioNet {
    /// Creates a legacy device object before initialization.
    pub const fn new() -> Self {
        Self {
            common: VirtioCommon::new(VIRTIO_NET_HDR_LEGACY),
            device_status: 0,
        }
    }

    /// Negotiated feature bitmap.
    pub const fn negotiated_features(&self) -> u64 {
        self.common.negotiated
    }

    /// Returns the current MAC address.
    pub const fn mac(&self) -> MacAddress {
        self.common.mac
    }

    /// Returns the current link state (legacy devices may not report one).
    pub const fn link(&self) -> LinkState {
        self.common.link
    }

    /// Initializes the legacy device with queue PFNs and the legacy register
    /// window. The MAC is read from device configuration at offset 0x14.
    pub fn initialize<T: VirtioLegacyTransport, D: DmaMemory>(
        &mut self,
        transport: &mut T,
        dma: &mut D,
        rx_layout: SplitQueueLayout,
        tx_layout: SplitQueueLayout,
    ) -> Result<(), NetError> {
        if rx_layout.descriptors == 0
            || !rx_layout.descriptors.is_multiple_of(4096)
            || tx_layout.descriptors == 0
            || !tx_layout.descriptors.is_multiple_of(4096)
        {
            return Err(NetError::InvalidQueue);
        }
        let rx_pfn = SplitQueueLayout::legacy_pfn(rx_layout.descriptors)?;
        let tx_pfn = SplitQueueLayout::legacy_pfn(tx_layout.descriptors)?;
        transport.write_io8(LEGACY_DEVICE_STATUS, 0);
        transport.write_io8(LEGACY_DEVICE_STATUS, STATUS_ACKNOWLEDGE);
        transport.write_io8(LEGACY_DEVICE_STATUS, STATUS_ACKNOWLEDGE | STATUS_DRIVER);
        let host_features = u64::from(transport.read_io32(LEGACY_HOST_FEATURES));
        let negotiated = host_features & (VIRTIO_NET_F_MAC | VIRTIO_F_ANY_LAYOUT);
        transport.write_io32(LEGACY_GUEST_FEATURES, negotiated as u32);

        if rx_pfn == 0 || tx_pfn == 0 {
            return Err(NetError::InvalidQueue);
        }
        let rx_queue = Self::setup_legacy_queue(transport, dma, 0, rx_layout, rx_pfn)?;
        let tx_queue = Self::setup_legacy_queue(transport, dma, 1, tx_layout, tx_pfn)?;

        let mut mac_bytes = [0u8; 6];
        for (index, byte) in mac_bytes.iter_mut().enumerate() {
            *byte = transport.read_io8(LEGACY_DEVICE_CONFIG + index);
        }
        let mac = if negotiated & VIRTIO_NET_F_MAC != 0 {
            MacAddress(mac_bytes)
        } else {
            MacAddress([0; 6])
        };
        let status = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_DRIVER_OK;
        transport.write_io8(LEGACY_DEVICE_STATUS, status);
        self.common = VirtioCommon::new(VIRTIO_NET_HDR_LEGACY);
        self.common.negotiated = negotiated;
        self.common.mac = mac;
        // Legacy virtio-net has no link-status feature; treat a configured
        // device with DRIVER_OK as link-up unless the caller observes carrier
        // loss out of band.
        self.common.link = LinkState::Up;
        self.common.rx = Some(rx_queue);
        self.common.tx = Some(tx_queue);
        self.device_status = status;
        Ok(())
    }

    fn setup_legacy_queue<T: VirtioLegacyTransport, D: DmaMemory>(
        transport: &mut T,
        dma: &mut D,
        queue_index: u16,
        layout: SplitQueueLayout,
        pfn: u32,
    ) -> Result<VirtQueue, NetError> {
        transport.write_io16(LEGACY_QUEUE_SELECT, queue_index);
        let max = transport.read_io16(LEGACY_QUEUE_SIZE);
        if max == 0 || layout.size > max {
            return Err(NetError::InvalidQueue);
        }
        transport.write_io32(LEGACY_QUEUE_ADDRESS, pfn);
        // Validate the DMA regions before accepting the device state.
        let queue = VirtQueue::new(dma, layout, 0)?;
        Ok(queue)
    }

    /// Posts one receive buffer and notifies legacy queue 0.
    pub fn post_receive<T: VirtioLegacyTransport, D: DmaMemory>(
        &mut self,
        transport: &mut T,
        dma: &mut D,
        buffer_address: u64,
        buffer_length: usize,
    ) -> Result<u16, NetError> {
        let index = self.common.post_rx(dma, buffer_address, buffer_length)?;
        transport.notify_legacy(0);
        Ok(index)
    }

    /// Submits one transmit buffer and notifies legacy queue 1.
    pub fn transmit<T: VirtioLegacyTransport, D: DmaMemory>(
        &mut self,
        transport: &mut T,
        dma: &mut D,
        frame_address: u64,
        frame_length: usize,
    ) -> Result<u16, NetError> {
        let index = self
            .common
            .transmit(dma, None, frame_address, frame_length)?;
        transport.notify_legacy(1);
        Ok(index)
    }

    /// Polls the legacy RX used ring.
    pub fn poll_receive<D: DmaMemory>(
        &mut self,
        dma: &mut D,
    ) -> Result<Option<VirtioRxFrame>, NetError> {
        self.common.receive(dma)
    }

    /// Reaps legacy TX completions.
    pub fn reap_transmit<D: DmaMemory>(&mut self, dma: &mut D) -> Result<u32, NetError> {
        self.common.reap_tx(dma)
    }

    /// Reads and acknowledges the legacy ISR byte.
    pub fn service_interrupt<T: VirtioLegacyTransport>(&mut self, transport: &mut T) -> u8 {
        let isr = transport.read_io8(LEGACY_ISR);
        if isr != 0 {
            transport.write_io8(LEGACY_ISR, isr);
        }
        self.common.isr_events |= isr;
        isr
    }

    /// Resets the legacy device.
    pub fn reset<T: VirtioLegacyTransport>(&mut self, transport: &mut T) {
        transport.write_io8(LEGACY_DEVICE_STATUS, 0);
        self.device_status = 0;
        self.common.rx = None;
        self.common.tx = None;
        self.common.link = LinkState::Down;
    }

    /// Returns the current status register value.
    pub const fn status(&self) -> u8 {
        self.device_status
    }
}

impl Default for LegacyVirtioNet {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dma_access::DmaMemory;
    use crate::dma_access::test_support::TestDma;
    use std::vec;
    use std::vec::Vec;

    const DMA_BASE: u64 = 0x3000_0000;
    const DMA_SIZE: usize = 0x40_000;

    fn layout(offset: u64, size: u16) -> SplitQueueLayout {
        SplitQueueLayout {
            descriptors: DMA_BASE + offset,
            available: DMA_BASE + offset + 0x1000,
            used: DMA_BASE + offset + 0x2000,
            size,
        }
    }

    struct MockModern {
        common: [u8; 0x40],
        device_config: [u8; 16],
        device_features: u64,
        queue_max: u16,
        queue_size: [u16; 4],
        queue_desc: [u64; 4],
        queue_avail: [u64; 4],
        queue_used: [u64; 4],
        queue_enabled: [u16; 4],
        notify_offsets: [u16; 4],
        notified: Vec<(u16, u16)>,
        isr: u8,
        device_status: u8,
    }

    impl MockModern {
        fn new(device_features: u64) -> Self {
            let mut common = [0u8; 0x40];
            common[COMMON_NUM_QUEUES..COMMON_NUM_QUEUES + 2].copy_from_slice(&2u16.to_le_bytes());
            Self {
                common,
                device_config: [0; 16],
                device_features,
                queue_max: 16,
                queue_size: [0; 4],
                queue_desc: [0; 4],
                queue_avail: [0; 4],
                queue_used: [0; 4],
                queue_enabled: [0; 4],
                notify_offsets: [1, 2, 3, 4],
                notified: Vec::new(),
                isr: 0,
                device_status: 0,
            }
        }

        fn queue_select(&self) -> usize {
            usize::from(u16::from_le_bytes([
                self.common[COMMON_QUEUE_SELECT],
                self.common[COMMON_QUEUE_SELECT + 1],
            ]))
            .min(3)
        }

        fn set_device_config_u16(&mut self, offset: usize, value: u16) {
            self.device_config[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
    }

    impl VirtioModernTransport for MockModern {
        fn read_common8(&mut self, offset: usize) -> u8 {
            if offset == COMMON_DEVICE_STATUS {
                return self.device_status;
            }
            self.common.get(offset).copied().unwrap_or(0)
        }

        fn read_common16(&mut self, offset: usize) -> u16 {
            let index = self.queue_select();
            if offset == COMMON_QUEUE_SIZE {
                return self.queue_max;
            }
            if offset == COMMON_QUEUE_ENABLE {
                return self.queue_enabled[index];
            }
            if offset == COMMON_QUEUE_NOTIFY_OFF {
                return self.notify_offsets[index];
            }
            if offset == COMMON_NUM_QUEUES {
                return 2;
            }
            let low = self.read_common8(offset);
            let high = self.read_common8(offset + 1);
            u16::from(low) | (u16::from(high) << 8)
        }

        fn read_common32(&mut self, offset: usize) -> u32 {
            if offset == COMMON_DEVICE_FEATURE {
                let selector = u32::from_le_bytes([
                    self.common[0],
                    self.common[1],
                    self.common[2],
                    self.common[3],
                ]);
                return if selector == 0 {
                    self.device_features as u32
                } else {
                    (self.device_features >> 32) as u32
                };
            }
            let mut bytes = [0u8; 4];
            for (index, slot) in bytes.iter_mut().enumerate() {
                *slot = self.read_common8(offset + index);
            }
            u32::from_le_bytes(bytes)
        }

        fn read_common64(&mut self, offset: usize) -> u64 {
            let low = u64::from(self.read_common32(offset));
            let high = u64::from(self.read_common32(offset + 4));
            low | (high << 32)
        }

        fn write_common8(&mut self, offset: usize, value: u8) {
            if offset == COMMON_DEVICE_STATUS {
                self.device_status = value;
            }
            if let Some(slot) = self.common.get_mut(offset) {
                *slot = value;
            }
        }

        fn write_common16(&mut self, offset: usize, value: u16) {
            let index = self.queue_select();
            if offset == COMMON_QUEUE_SIZE {
                self.queue_size[index] = value;
            } else if offset == COMMON_QUEUE_ENABLE {
                self.queue_enabled[index] = value;
            } else if offset == COMMON_QUEUE_MSIX_VECTOR {
                // Accepted.
            } else if let Some(slot) = self.common.get_mut(offset) {
                *slot = value as u8;
            }
            if let Some(slot) = self.common.get_mut(offset + 1) {
                *slot = (value >> 8) as u8;
            }
        }

        fn write_common32(&mut self, offset: usize, value: u32) {
            if offset == COMMON_DEVICE_FEATURE_SELECT
                || offset == COMMON_DRIVER_FEATURE_SELECT
                || offset == COMMON_DRIVER_FEATURE
            {
                if let Some(slot) = self.common.get_mut(offset) {
                    *slot = value as u8;
                }
                let _ = offset;
            }
            let bytes = value.to_le_bytes();
            for (index, byte) in bytes.iter().enumerate() {
                if *byte != 0 && offset == COMMON_QUEUE_DESC && index < 4 {
                    // presized below
                }
                if let Some(slot) = self.common.get_mut(offset + index) {
                    *slot = *byte;
                }
            }
        }

        fn write_common64(&mut self, offset: usize, value: u64) {
            let index = self.queue_select();
            match offset {
                COMMON_QUEUE_DESC => self.queue_desc[index] = value,
                COMMON_QUEUE_DRIVER => self.queue_avail[index] = value,
                COMMON_QUEUE_DEVICE => self.queue_used[index] = value,
                _ => {}
            }
        }

        fn notify_queue(&mut self, queue_notify_off: u16, queue_index: u16) {
            self.notified.push((queue_notify_off, queue_index));
        }

        fn read_and_ack_isr(&mut self) -> u8 {
            let value = self.isr;
            self.isr = 0;
            value
        }

        fn read_device_config(&mut self, offset: usize, output: &mut [u8]) -> bool {
            let Some(slice) = self.device_config.get(offset..offset + output.len()) else {
                return false;
            };
            output.copy_from_slice(slice);
            true
        }
    }

    struct MockLegacy {
        host_features: u32,
        device_status: u8,
        queue_select: u16,
        queue_size: u16,
        queue_pfn: u32,
        mac: [u8; 6],
        isr: u8,
        notified: Vec<u16>,
    }

    impl MockLegacy {
        fn new(host_features: u32) -> Self {
            Self {
                host_features,
                device_status: 0,
                queue_select: 0,
                queue_size: 16,
                queue_pfn: 0,
                mac: [0x52, 0x54, 0, 0x12, 0x34, 0x56],
                isr: 0,
                notified: Vec::new(),
            }
        }
    }

    impl VirtioLegacyTransport for MockLegacy {
        fn read_io8(&mut self, offset: usize) -> u8 {
            match offset {
                LEGACY_DEVICE_STATUS => self.device_status,
                LEGACY_ISR => self.isr,
                LEGACY_DEVICE_CONFIG..=0x19 => self.mac[offset - LEGACY_DEVICE_CONFIG],
                _ => 0,
            }
        }

        fn read_io16(&mut self, offset: usize) -> u16 {
            match offset {
                LEGACY_QUEUE_SIZE => self.queue_size,
                LEGACY_QUEUE_SELECT => self.queue_select,
                _ => 0,
            }
        }

        fn read_io32(&mut self, offset: usize) -> u32 {
            match offset {
                LEGACY_HOST_FEATURES => self.host_features,
                LEGACY_QUEUE_ADDRESS => self.queue_pfn,
                _ => 0,
            }
        }

        fn write_io8(&mut self, offset: usize, value: u8) {
            if offset == LEGACY_DEVICE_STATUS {
                self.device_status = value;
            } else if offset == LEGACY_ISR {
                self.isr &= !value;
            }
        }

        fn write_io16(&mut self, offset: usize, value: u16) {
            if offset == LEGACY_QUEUE_SELECT {
                self.queue_select = value;
            }
        }

        fn write_io32(&mut self, offset: usize, value: u32) {
            if offset == LEGACY_QUEUE_ADDRESS {
                self.queue_pfn = value;
            }
        }

        fn notify_legacy(&mut self, queue_index: u16) {
            self.notified.push(queue_index);
        }
    }

    fn fill_completion(
        dma: &mut TestDma,
        layout: SplitQueueLayout,
        used_index: u16,
        head: u16,
        len: u32,
    ) {
        dma.write_u16(layout.used + 2, used_index)
            .then_some(())
            .unwrap();
        let slot = usize::from((used_index - 1) % layout.size);
        let entry = layout.used + 4 + (slot * 8) as u64;
        dma.write_u32(entry, u32::from(head)).then_some(()).unwrap();
        dma.write_u32(entry + 4, len).then_some(()).unwrap();
    }

    #[test]
    fn modern_initialization_negotiates_features_and_queues() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let mut transport =
            MockModern::new(VIRTIO_NET_F_MAC | VIRTIO_NET_F_STATUS | VIRTIO_F_VERSION_1);
        transport.device_config[..6].copy_from_slice(&[0x02, 0, 0, 0, 0, 1]);
        transport.set_device_config_u16(6, 1);
        let mut net = VirtioNet::new_modern();
        let rx = layout(0x1000, 8);
        let tx = layout(0x4000, 8);
        net.initialize_modern(&mut transport, &mut dma, rx, tx)
            .expect("initialize");
        assert_eq!(net.link(), LinkState::Up);
        assert_eq!(net.mac(), MacAddress([0x02, 0, 0, 0, 0, 1]));
        assert_eq!(
            net.negotiated_features() & VIRTIO_F_VERSION_1,
            VIRTIO_F_VERSION_1
        );
        assert_eq!(transport.device_status & STATUS_DRIVER_OK, STATUS_DRIVER_OK);
        assert_eq!(transport.queue_size[0], 8);
        assert_eq!(transport.queue_desc[0], rx.descriptors);
        assert_eq!(transport.queue_avail[0], rx.available);
        assert_eq!(transport.queue_used[0], rx.used);
        assert_eq!(transport.queue_desc[1], tx.descriptors);
        assert!(net.rx_queue().is_some());
        assert!(net.tx_queue().is_some());
    }

    #[test]
    fn modern_requires_version_1_and_valid_queue_size() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let mut transport = MockModern::new(VIRTIO_NET_F_MAC);
        let mut net = VirtioNet::new_modern();
        assert_eq!(
            net.initialize_modern(
                &mut transport,
                &mut dma,
                layout(0x1000, 8),
                layout(0x4000, 8)
            ),
            Err(NetError::UnsupportedFeature)
        );
        assert_eq!(transport.device_status & STATUS_FAILED, STATUS_FAILED);

        let mut transport = MockModern::new(VIRTIO_F_VERSION_1);
        transport.queue_max = 4;
        let mut net = VirtioNet::new_modern();
        assert_eq!(
            net.initialize_modern(
                &mut transport,
                &mut dma,
                layout(0x1000, 8),
                layout(0x4000, 8)
            ),
            Err(NetError::InvalidQueue)
        );
    }

    #[test]
    fn modern_receive_posts_buffer_and_consumes_used_entry() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let mut transport = MockModern::new(VIRTIO_NET_F_MAC | VIRTIO_F_VERSION_1);
        let mut net = VirtioNet::new_modern();
        let rx = layout(0x1000, 8);
        let tx = layout(0x4000, 8);
        net.initialize_modern(&mut transport, &mut dma, rx, tx)
            .unwrap();
        let buffer = DMA_BASE + 0x8000;
        let index = net
            .post_receive(&mut transport, &mut dma, buffer, 2048)
            .unwrap();
        assert_eq!(index, 0);
        assert_eq!(transport.notified.last(), Some(&(1, 0)));
        assert_eq!(dma.read_u16(rx.available + 2), Some(1));
        assert_eq!(dma.read_u16(rx.available + 4), Some(0));
        let desc = Descriptor::from_bytes(&{
            let mut bytes = [0u8; 16];
            dma.read_bytes(rx.descriptors, &mut bytes);
            bytes
        });
        assert_eq!(
            desc,
            Descriptor {
                address: buffer,
                length: 2048,
                flags: VRING_DESC_F_WRITE,
                next: 0
            }
        );

        fill_completion(&mut dma, rx, 1, 0, 12 + 60);
        let frame = net.poll_receive(&mut dma).unwrap().expect("frame");
        assert_eq!(frame.buffer_address, buffer);
        assert_eq!(frame.written_length, 72);
        assert_eq!(frame.frame_offset, 12);
        assert_eq!(frame.frame_length, 60);
        assert_eq!(net.received_frames(), 1);
        assert!(net.poll_receive(&mut dma).unwrap().is_none());
        assert_eq!(net.rx_queue().unwrap().free_count(), 8);
    }

    #[test]
    fn modern_short_receive_is_rejected_and_reclaims_descriptor() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let mut transport = MockModern::new(VIRTIO_F_VERSION_1);
        let mut net = VirtioNet::new_modern();
        let rx = layout(0x1000, 8);
        net.initialize_modern(&mut transport, &mut dma, rx, layout(0x4000, 8))
            .unwrap();
        net.post_receive(&mut transport, &mut dma, DMA_BASE + 0x8000, 2048)
            .unwrap();
        fill_completion(&mut dma, rx, 1, 0, 5);
        assert_eq!(net.poll_receive(&mut dma), Err(NetError::InvalidFrame));
        assert_eq!(net.receive_errors(), 1);
        assert_eq!(net.rx_queue().unwrap().free_count(), 8);
    }

    #[test]
    fn modern_transmit_requires_link_and_notifies() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let mut transport =
            MockModern::new(VIRTIO_NET_F_MAC | VIRTIO_NET_F_STATUS | VIRTIO_F_VERSION_1);
        transport.set_device_config_u16(6, 1);
        let mut net = VirtioNet::new_modern();
        let tx = layout(0x4000, 8);
        net.initialize_modern(&mut transport, &mut dma, layout(0x1000, 8), tx)
            .unwrap();
        assert_eq!(net.link(), LinkState::Up);
        let buffer = DMA_BASE + 0x9000;
        // Header + minimum Ethernet frame.
        let frame_length = 12 + 14;
        let index = net
            .transmit(&mut transport, &mut dma, buffer, frame_length)
            .unwrap();
        assert_eq!(index, 0);
        assert_eq!(transport.notified.last(), Some(&(2, 1)));
        assert_eq!(dma.read_u16(tx.available + 4), Some(0));
        // Mark completion and reap.
        fill_completion(&mut dma, tx, 1, 0, 0);
        assert_eq!(net.reap_transmit(&mut dma), Ok(1));
        assert_eq!(net.tx_queue().unwrap().free_count(), 8);

        // Link down blocks transmit.
        transport.set_device_config_u16(6, 0);
        assert_eq!(net.refresh_link(&mut transport), LinkState::Down);
        assert_eq!(
            net.transmit(&mut transport, &mut dma, buffer, frame_length),
            Err(NetError::LinkDown)
        );
    }

    #[test]
    fn modern_transmit_chain_uses_two_descriptors() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let mut transport = MockModern::new(VIRTIO_F_VERSION_1);
        let mut net = VirtioNet::new_modern();
        let tx = layout(0x4000, 8);
        net.initialize_modern(&mut transport, &mut dma, layout(0x1000, 8), tx)
            .unwrap();
        let header = DMA_BASE + 0x9000;
        let payload = DMA_BASE + 0xA000;
        let index = net
            .transmit_chain(&mut transport, &mut dma, header, 12, payload, 64)
            .unwrap();
        assert_eq!(index, 0);
        let first = {
            let mut bytes = [0u8; 16];
            dma.read_bytes(tx.descriptors, &mut bytes);
            Descriptor::from_bytes(&bytes)
        };
        assert_eq!(first.flags & VRING_DESC_F_NEXT, VRING_DESC_F_NEXT);
        assert_eq!(first.next, 1);
        assert_eq!(first.address, header);
        let second = {
            let mut bytes = [0u8; 16];
            dma.read_bytes(tx.descriptors + 16, &mut bytes);
            Descriptor::from_bytes(&bytes)
        };
        assert_eq!(second.address, payload);
        assert_eq!(second.length, 64);
        assert_eq!(second.flags & VRING_DESC_F_NEXT, 0);
        assert_eq!(net.tx_queue().unwrap().free_count(), 6);
        fill_completion(&mut dma, tx, 1, 0, 0);
        assert_eq!(net.reap_transmit(&mut dma), Ok(1));
        assert_eq!(net.tx_queue().unwrap().free_count(), 8);
    }

    #[test]
    fn queue_ring_full_and_frame_validation() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let mut transport = MockModern::new(VIRTIO_F_VERSION_1);
        let mut net = VirtioNet::new_modern();
        let rx = layout(0x1000, 2);
        net.initialize_modern(&mut transport, &mut dma, rx, layout(0x4000, 8))
            .unwrap();
        net.post_receive(&mut transport, &mut dma, DMA_BASE + 0x8000, 2048)
            .unwrap();
        net.post_receive(&mut transport, &mut dma, DMA_BASE + 0x9000, 2048)
            .unwrap();
        assert_eq!(
            net.post_receive(&mut transport, &mut dma, DMA_BASE + 0xA000, 2048),
            Err(NetError::RingFull)
        );
        assert_eq!(
            net.post_receive(&mut transport, &mut dma, DMA_BASE + 0x8001, 2048),
            Err(NetError::InvalidFrame)
        );
        assert_eq!(
            net.post_receive(&mut transport, &mut dma, DMA_BASE + 0x8000, 10),
            Err(NetError::InvalidFrame)
        );
        assert_eq!(
            net.transmit(&mut transport, &mut dma, DMA_BASE + 0x8000, 4),
            Err(NetError::InvalidFrame)
        );
    }

    #[test]
    fn queue_handles_wraparound_and_rejects_corrupt_used_index() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let rx = layout(0x1000, 4);
        let mut queue = VirtQueue::new(&mut dma, rx, 1).unwrap();
        for index in 0..4u64 {
            queue
                .post_receive(&mut dma, DMA_BASE + 0x8000 + index * 0x1000, 2048)
                .unwrap();
        }
        assert_eq!(queue.free_count(), 0);
        // Complete three entries, freeing descriptors; then post a wrapped
        // entry and verify avail ring index modulo size.
        for used in 1..=3u16 {
            fill_completion(&mut dma, rx, used, used - 1, 64);
            assert_eq!(
                queue.pop_used(&mut dma).unwrap().unwrap().descriptor,
                used - 1
            );
        }
        queue
            .post_receive(&mut dma, DMA_BASE + 0xC000, 2048)
            .unwrap();
        let desc = hidden_avail_head(&dma, rx, 5);
        assert_eq!(desc, 0);

        // Out-of-range descriptor id in used ring is rejected.
        fill_completion(&mut dma, rx, 4, 99, 64);
        assert_eq!(queue.pop_used(&mut dma), Err(NetError::CorruptDescriptor));
    }

    fn hidden_avail_head(dma: &TestDma, layout: SplitQueueLayout, published: u16) -> u16 {
        let slot = usize::from((published - 1) % layout.size);
        dma.read_u16(layout.available + 4 + (slot * 2) as u64)
            .unwrap()
    }

    #[test]
    fn queue_layout_rejects_overlap_alignment_and_small_rings() {
        let dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let good = layout(0x1000, 8);
        assert_eq!(good.validate(&dma), Ok(()));
        assert_eq!(
            SplitQueueLayout { size: 3, ..good }.validate(&dma),
            Err(NetError::InvalidQueue)
        );
        assert_eq!(
            SplitQueueLayout { size: 0, ..good }.validate(&dma),
            Err(NetError::InvalidQueue)
        );
        assert_eq!(
            SplitQueueLayout {
                descriptors: good.descriptors + 4,
                ..good
            }
            .validate(&dma),
            Err(NetError::InvalidQueue)
        );
        assert_eq!(
            SplitQueueLayout {
                used: good.available,
                ..good
            }
            .validate(&dma),
            Err(NetError::InvalidMemory)
        );
    }

    #[test]
    fn isr_and_reset_update_state() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        let mut transport = MockModern::new(VIRTIO_F_VERSION_1);
        transport.isr = ISR_QUEUE_INTERRUPT | ISR_CONFIG_CHANGE;
        let mut net = VirtioNet::new_modern();
        net.initialize_modern(
            &mut transport,
            &mut dma,
            layout(0x1000, 8),
            layout(0x4000, 8),
        )
        .unwrap();
        assert_eq!(net.service_interrupt(&mut transport), 3);
        assert_eq!(net.service_interrupt(&mut transport), 0);
        net.reset(&mut transport);
        assert_eq!(net.status(), 0);
        assert!(net.rx_queue().is_none());
        assert!(net.poll_receive(&mut dma).is_err());
    }

    #[test]
    fn capability_parser_accepts_valid_and_rejects_malformed() {
        let common = [
            0x09, 0x10, 16, 1, 0, 0, 0, 0, 0x00, 0x10, 0, 0, 0x40, 0, 0, 0,
        ];
        let cap = VirtioPciCapability::parse(&common).unwrap();
        assert_eq!(cap.cfg_type, VIRTIO_PCI_CAP_COMMON_CFG);
        assert_eq!(cap.offset, 0x1000);
        assert_eq!(cap.length, 0x40);
        let mut notify = [0u8; 20];
        notify[..16]
            .copy_from_slice(&[0x09, 0x14, 20, 2, 1, 0, 0, 0, 0, 0x20, 0, 0, 0x10, 0, 0, 0]);
        notify[16..20].copy_from_slice(&4u32.to_le_bytes());
        let cap = VirtioPciCapability::parse(&notify).unwrap();
        assert_eq!(cap.cfg_type, VIRTIO_PCI_CAP_NOTIFY_CFG);
        assert_eq!(cap.notify_multiplier, 4);
        assert_eq!(
            VirtioPciCapability::parse(&[0x09, 0, 16, 2, 0]),
            Err(NetError::MalformedCapability)
        );
        assert_eq!(
            VirtioPciCapability::parse(&notify[..16]),
            Err(NetError::MalformedCapability)
        );
        let mut bad_bar = common;
        bad_bar[4] = 6;
        assert_eq!(
            VirtioPciCapability::parse(&bad_bar),
            Err(NetError::MalformedCapability)
        );
        let mut zero_len = common;
        zero_len[12] = 0;
        zero_len[13] = 0;
        zero_len[14] = 0;
        zero_len[15] = 0;
        assert_eq!(
            VirtioPciCapability::parse(&zero_len),
            Err(NetError::MalformedCapability)
        );
    }

    #[test]
    fn legacy_layout_and_pfn_helpers() {
        let layout = SplitQueueLayout::legacy_from_pfn(0x100, 8).unwrap();
        assert_eq!(layout.descriptors, 0x10_0000);
        assert_eq!(layout.available, 0x10_0080);
        assert_eq!(layout.used, 0x10_1000);
        assert_eq!(SplitQueueLayout::legacy_pfn(0x10_0000), Ok(0x100));
        assert_eq!(
            SplitQueueLayout::legacy_pfn(0x10_0001),
            Err(NetError::InvalidQueue)
        );
        assert_eq!(
            SplitQueueLayout::legacy_from_pfn(0, 8),
            Err(NetError::InvalidQueue)
        );
        assert_eq!(
            SplitQueueLayout::legacy_from_pfn(0x100, 3),
            Err(NetError::InvalidQueue)
        );
    }

    #[test]
    fn legacy_initialization_and_io_work() {
        let mut dma = TestDma::new(DMA_BASE, DMA_SIZE);
        // Pick a physical address whose PFN is available for the legacy layout.
        let rx = SplitQueueLayout::legacy_from_pfn((DMA_BASE >> 12) as u32 + 1, 8).unwrap();
        let tx = SplitQueueLayout::legacy_from_pfn((DMA_BASE >> 12) as u32 + 4, 8).unwrap();
        let mut transport = MockLegacy::new((VIRTIO_NET_F_MAC | VIRTIO_F_ANY_LAYOUT) as u32);
        let mut net = LegacyVirtioNet::new();
        net.initialize(&mut transport, &mut dma, rx, tx)
            .expect("legacy init");
        assert_eq!(net.mac(), MacAddress([0x52, 0x54, 0, 0x12, 0x34, 0x56]));
        assert_eq!(net.status() & STATUS_DRIVER_OK, STATUS_DRIVER_OK);
        assert_eq!(transport.queue_pfn, (tx.descriptors >> 12) as u32);

        let buffer = DMA_BASE + 0x8000;
        net.post_receive(&mut transport, &mut dma, buffer, 2048)
            .unwrap();
        assert_eq!(transport.notified, vec![0]);
        fill_completion(&mut dma, rx, 1, 0, 10 + 60);
        let frame = net.poll_receive(&mut dma).unwrap().unwrap();
        assert_eq!(frame.frame_offset, 10);
        assert_eq!(frame.frame_length, 60);
        net.transmit(&mut transport, &mut dma, DMA_BASE + 0x9000, 10 + 64)
            .unwrap();
        assert_eq!(transport.notified, vec![0, 1]);
        transport.isr = ISR_CONFIG_CHANGE;
        assert_eq!(net.service_interrupt(&mut transport), ISR_CONFIG_CHANGE);
        net.reset(&mut transport);
        assert_eq!(transport.device_status, 0);
    }
}
