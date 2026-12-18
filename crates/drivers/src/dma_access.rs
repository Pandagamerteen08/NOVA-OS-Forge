//! Portable MMIO and DMA-memory access traits for host-testable drivers.
//!
//! Drivers in this crate encode register layouts and describe DMA structures
//! by physical address. The kernel supplies a real MMIO window and a DMA
//! allocator adapter; host tests supply simulated register files and memory.
//! No implementation here performs I/O or contains `unsafe` code.

/// Byte-addressable MMIO register window.
///
/// Offsets are relative to the window base and are always 4-byte aligned for
/// 32-bit accesses. Implementations must never index outside their window;
/// returning zero for an out-of-range read is acceptable because drivers
/// validate every offset they use.
pub trait MmioAccess {
    /// Reads one little-endian 32-bit register.
    fn read32(&mut self, offset: usize) -> u32;

    /// Writes one little-endian 32-bit register.
    fn write32(&mut self, offset: usize, value: u32);

    /// Reads one little-endian 8-bit register. Defaults to extraction from a
    /// 32-bit register; buses with byte-wide registers override it.
    fn read8(&mut self, offset: usize) -> u8 {
        (self.read32(offset & !3) >> ((offset & 3) * 8)) as u8
    }

    /// Writes one little-endian 8-bit register. Defaults to a read-modify-write
    /// of the containing 32-bit register; byte-wide buses override it.
    fn write8(&mut self, offset: usize, value: u8) {
        let aligned = offset & !3;
        let shift = (offset & 3) * 8;
        let old = self.read32(aligned);
        self.write32(
            aligned,
            (old & !(0xffu32 << shift)) | (u32::from(value) << shift),
        );
    }

    /// Reads one little-endian 16-bit register at a two-byte-aligned offset.
    /// Defaults to extraction from the containing 32-bit register.
    fn read16(&mut self, offset: usize) -> u16 {
        let shift = (offset & 3) * 8;
        (self.read32(offset & !3) >> shift) as u16
    }

    /// Writes one little-endian 16-bit register at a two-byte-aligned offset.
    /// Defaults to a read-modify-write of the containing 32-bit register.
    fn write16(&mut self, offset: usize, value: u16) {
        let aligned = offset & !3;
        let shift = (offset & 3) * 8;
        let old = self.read32(aligned);
        self.write32(
            aligned,
            (old & !(0xffffu32 << shift)) | (u32::from(value) << shift),
        );
    }

    /// Reads one little-endian 64-bit register pair.
    fn read64(&mut self, offset: usize) -> u64 {
        let low = u64::from(self.read32(offset));
        let high = u64::from(self.read32(offset.wrapping_add(4)));
        low | (high << 32)
    }

    /// Writes one little-endian 64-bit register pair.
    fn write64(&mut self, offset: usize, value: u64) {
        self.write32(offset, value as u32);
        self.write32(offset.wrapping_add(4), (value >> 32) as u32);
    }
}

/// Byte-addressable DMA memory addressed by device-visible physical address.
///
/// Implementations must reject out-of-range and overflowing accesses instead
/// of panicking. A real kernel adapter copies between physical frames and its
/// direct map; tests use a bounded simulation buffer.
pub trait DmaMemory {
    /// Reads one byte, or `None` when the address is outside owned DMA memory.
    fn read_u8(&self, address: u64) -> Option<u8>;

    /// Writes one byte, returning false when the address is not mapped.
    fn write_u8(&mut self, address: u64, value: u8) -> bool;

    /// Fills a range with one byte value.
    fn fill(&mut self, address: u64, length: usize, value: u8) -> bool {
        let mut offset = 0usize;
        while offset < length {
            let Some(current) = address.checked_add(offset as u64) else {
                return false;
            };
            if !self.write_u8(current, value) {
                return false;
            }
            offset += 1;
        }
        true
    }

    /// Reads a little-endian 16-bit value.
    fn read_u16(&self, address: u64) -> Option<u16> {
        let low = self.read_u8(address)?;
        let high = self.read_u8(address.checked_add(1)?)?;
        Some(u16::from(low) | (u16::from(high) << 8))
    }

    /// Writes a little-endian 16-bit value.
    fn write_u16(&mut self, address: u64, value: u16) -> bool {
        self.write_u8(address, value as u8)
            && self.write_u8(address.wrapping_add(1), (value >> 8) as u8)
    }

    /// Reads a little-endian 32-bit value.
    fn read_u32(&self, address: u64) -> Option<u32> {
        let mut value = 0u32;
        for index in 0..4usize {
            let byte = self.read_u8(address.checked_add(index as u64)?)?;
            value |= u32::from(byte) << (index * 8);
        }
        Some(value)
    }

    /// Writes a little-endian 32-bit value.
    fn write_u32(&mut self, address: u64, value: u32) -> bool {
        for index in 0..4usize {
            let Some(current) = address.checked_add(index as u64) else {
                return false;
            };
            if !self.write_u8(current, (value >> (index * 8)) as u8) {
                return false;
            }
        }
        true
    }

    /// Reads a little-endian 64-bit value.
    fn read_u64(&self, address: u64) -> Option<u64> {
        let low = u64::from(self.read_u32(address)?);
        let high = u64::from(self.read_u32(address.checked_add(4)?)?);
        Some(low | (high << 32))
    }

    /// Writes a little-endian 64-bit value.
    fn write_u64(&mut self, address: u64, value: u64) -> bool {
        self.write_u32(address, value as u32)
            && self.write_u32(address.wrapping_add(4), (value >> 32) as u32)
    }

    /// Copies bytes into DMA memory.
    fn write_bytes(&mut self, address: u64, bytes: &[u8]) -> bool {
        for (index, byte) in bytes.iter().copied().enumerate() {
            let Some(current) = address.checked_add(index as u64) else {
                return false;
            };
            if !self.write_u8(current, byte) {
                return false;
            }
        }
        true
    }

    /// Copies bytes out of DMA memory.
    fn read_bytes(&self, address: u64, output: &mut [u8]) -> bool {
        for (index, slot) in output.iter_mut().enumerate() {
            let Some(current) = address.checked_add(index as u64) else {
                return false;
            };
            let Some(byte) = self.read_u8(current) else {
                return false;
            };
            *slot = byte;
        }
        true
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    /// Simulated MMIO register file for host tests.
    pub struct TestMmio<const N: usize> {
        pub registers: [u8; N],
        pub writes: usize,
    }

    impl<const N: usize> TestMmio<N> {
        pub fn new() -> Self {
            Self {
                registers: [0; N],
                writes: 0,
            }
        }
    }

    impl<const N: usize> Default for TestMmio<N> {
        fn default() -> Self {
            Self::new()
        }
    }

    impl<const N: usize> MmioAccess for TestMmio<N> {
        fn read32(&mut self, offset: usize) -> u32 {
            let mut bytes = [0u8; 4];
            for (index, byte) in bytes.iter_mut().enumerate() {
                let Some(current) = offset.checked_add(index) else {
                    return 0;
                };
                if let Some(value) = self.registers.get(current) {
                    *byte = *value;
                }
            }
            u32::from_le_bytes(bytes)
        }

        fn write32(&mut self, offset: usize, value: u32) {
            let bytes = value.to_le_bytes();
            for (index, byte) in bytes.iter().copied().enumerate() {
                let Some(current) = offset.checked_add(index) else {
                    return;
                };
                if let Some(slot) = self.registers.get_mut(current) {
                    *slot = byte;
                    self.writes = self.writes.saturating_add(1);
                }
            }
        }
    }

    /// Simulated physical memory for host tests.
    pub struct TestDma {
        pub base: u64,
        pub bytes: Vec<u8>,
    }

    impl TestDma {
        pub fn new(base: u64, size: usize) -> Self {
            Self {
                base,
                bytes: vec![0; size],
            }
        }

        fn offset(&self, address: u64) -> Option<usize> {
            if address < self.base {
                return None;
            }
            let offset = usize::try_from(address - self.base).ok()?;
            (offset < self.bytes.len()).then_some(offset)
        }
    }

    impl DmaMemory for TestDma {
        fn read_u8(&self, address: u64) -> Option<u8> {
            let offset = self.offset(address)?;
            self.bytes.get(offset).copied()
        }

        fn write_u8(&mut self, address: u64, value: u8) -> bool {
            let Some(offset) = self.offset(address) else {
                return false;
            };
            let Some(slot) = self.bytes.get_mut(offset) else {
                return false;
            };
            *slot = value;
            true
        }
    }
}
