//! Architecture-independent physical and virtual address types.

/// Address validation errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AddressError {
    ZeroAddressWidth,
    InvalidAddressWidth,
    AddressOutOfRange,
    NonCanonicalAddress,
    UnalignedAddress,
    ArithmeticOverflow,
}
/// A physical memory address with its validated address width.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct PhysicalAddress {
    value: u64,
    address_bits: u8,
}

impl PhysicalAddress {
    /// Creates a physical address after checking the CPU-supported width.
    pub const fn new(value: u64, address_bits: u8) -> Result<Self, AddressError> {
        if address_bits == 0 {
            return Err(AddressError::ZeroAddressWidth);
        }

        if address_bits > 63 {
            return Err(AddressError::InvalidAddressWidth);
        }

        if value >= (1u64 << address_bits) {
            return Err(AddressError::AddressOutOfRange);
        }

        Ok(Self {
            value,
            address_bits,
        })
    }

    /// Returns the underlying address.
    pub const fn get(self) -> u64 {
        self.value
    }

    /// Returns the validated physical address width.
    pub const fn address_bits(self) -> u8 {
        self.address_bits
    }

    /// Returns whether the address is aligned to the supplied boundary.
    pub const fn is_aligned(self, alignment: u64) -> bool {
        alignment != 0 && self.value.is_multiple_of(alignment)
    }

    /// Adds an offset without exceeding the validated physical address width.
    pub const fn checked_add(self, offset: u64) -> Option<Self> {
        match self.value.checked_add(offset) {
            Some(value) if value < (1u64 << self.address_bits) => Some(Self {
                value,
                address_bits: self.address_bits,
            }),
            _ => None,
        }
    }
}

/// The canonical virtual-address width used by x86-64 paging.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VirtualAddressWidth {
    /// Four-level paging, 48-bit canonical addresses.
    FourLevel,
    /// Five-level paging, 57-bit canonical addresses.
    FiveLevel,
}

impl VirtualAddressWidth {
    pub const fn bits(self) -> u8 {
        match self {
            Self::FourLevel => 48,
            Self::FiveLevel => 57,
        }
    }
}

/// A virtual memory address.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[repr(transparent)]
pub struct VirtualAddress(u64);

impl VirtualAddress {
    /// Creates a virtual address if it is canonical for the active paging mode.
    pub const fn new(value: u64, width: VirtualAddressWidth) -> Result<Self, AddressError> {
        if !Self::is_canonical_value(value, width.bits()) {
            return Err(AddressError::NonCanonicalAddress);
        }

        Ok(Self(value))
    }

    /// Returns the underlying address.
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Checks canonicality for a 48-bit or 57-bit address width.
    pub const fn is_canonical_value(value: u64, address_bits: u8) -> bool {
        if address_bits == 0 || address_bits >= 64 {
            return false;
        }

        let sign_bit = address_bits - 1;
        let upper_mask = !((1u64 << address_bits) - 1);
        let sign_is_set = (value & (1u64 << sign_bit)) != 0;

        if sign_is_set {
            (value & upper_mask) == upper_mask
        } else {
            (value & upper_mask) == 0
        }
    }

    /// Adds an offset while preserving canonicality.
    pub const fn checked_add(self, offset: u64, width: VirtualAddressWidth) -> Option<Self> {
        match self.0.checked_add(offset) {
            Some(value) if Self::is_canonical_value(value, width.bits()) => Some(Self(value)),
            _ => None,
        }
    }

    /// Returns whether the address is aligned to the supplied boundary.
    pub const fn is_aligned(self, alignment: u64) -> bool {
        alignment != 0 && self.0.is_multiple_of(alignment)
    }
}

/// A physical frame represented by its 4 KiB-aligned physical base address.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[repr(transparent)]
pub struct PhysicalFrame(PhysicalAddress);

impl PhysicalFrame {
    /// Creates a frame from a physical address.
    pub const fn new(address: PhysicalAddress) -> Result<Self, AddressError> {
        if !address.is_aligned(4096) {
            return Err(AddressError::UnalignedAddress);
        }

        Ok(Self(address))
    }

    /// Creates a frame directly from an address and physical width.
    pub const fn from_raw(address: u64, address_bits: u8) -> Result<Self, AddressError> {
        let physical = match PhysicalAddress::new(address, address_bits) {
            Ok(value) => value,
            Err(error) => return Err(error),
        };

        Self::new(physical)
    }

    /// Returns the physical base address of the frame.
    pub const fn address(self) -> PhysicalAddress {
        self.0
    }

    /// Returns the raw physical base address.
    pub const fn get(self) -> u64 {
        self.0.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_address_respects_width() {
        assert!(PhysicalAddress::new(0x1234, 36).is_ok());
        assert_eq!(
            PhysicalAddress::new(1u64 << 36, 36),
            Err(AddressError::AddressOutOfRange)
        );
    }

    #[test]
    fn physical_frame_requires_alignment() {
        assert!(PhysicalFrame::from_raw(0x2000, 36).is_ok());
        assert_eq!(
            PhysicalFrame::from_raw(0x2001, 36),
            Err(AddressError::UnalignedAddress)
        );
    }

    #[test]
    fn four_level_canonical_boundaries() {
        assert!(VirtualAddress::new(0x0000_7fff_ffff_ffff, VirtualAddressWidth::FourLevel).is_ok());
        assert!(VirtualAddress::new(0xffff_8000_0000_0000, VirtualAddressWidth::FourLevel).is_ok());

        assert_eq!(
            VirtualAddress::new(0x0000_8000_0000_0000, VirtualAddressWidth::FourLevel),
            Err(AddressError::NonCanonicalAddress)
        );
    }

    #[test]
    fn five_level_canonical_boundaries() {
        assert!(VirtualAddress::new(0x00ff_ffff_ffff_ffff, VirtualAddressWidth::FiveLevel).is_ok());
        assert!(VirtualAddress::new(0xff00_0000_0000_0000, VirtualAddressWidth::FiveLevel).is_ok());

        assert_eq!(
            VirtualAddress::new(0x0100_0000_0000_0000, VirtualAddressWidth::FiveLevel),
            Err(AddressError::NonCanonicalAddress)
        );
    }

    #[test]
    fn checked_address_arithmetic_detects_overflow() {
        let address = PhysicalAddress::new((1u64 << 63) - 11, 63).unwrap();
        assert!(address.checked_add(20).is_none());
    }

    #[test]
    fn virtual_address_arithmetic_rejects_non_canonical_results() {
        let four_level =
            VirtualAddress::new(0x0000_7fff_ffff_f000, VirtualAddressWidth::FourLevel).unwrap();

        assert!(
            four_level
                .checked_add(0x2000, VirtualAddressWidth::FourLevel)
                .is_none()
        );

        let five_level =
            VirtualAddress::new(0x00ff_ffff_ffff_f000, VirtualAddressWidth::FiveLevel).unwrap();

        assert!(
            five_level
                .checked_add(0x2000, VirtualAddressWidth::FiveLevel)
                .is_none()
        );
    }
}
