//! Constrained DMA address validation.
//!
//! A device-visible address is a physical address. This module checks the
//! limits a driver must enforce before it gives a buffer to a device. It does
//! not enable bus mastering, map an IOMMU or pin memory by itself.

/// One device's DMA limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaConstraints {
    /// Highest address the device can use, inclusive.
    pub max_address: u64,
    /// Largest single transfer in bytes.
    pub max_transfer: usize,
    /// Required start alignment in bytes.
    pub alignment: u64,
}

impl DmaConstraints {
    /// Constraints for a 32-bit, page-aligned device.
    pub const fn new(max_address: u64, max_transfer: usize, alignment: u64) -> Self {
        Self {
            max_address,
            max_transfer,
            alignment,
        }
    }
}

/// A validated device-visible buffer range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DmaRegion {
    physical: u64,
    length: usize,
}

/// Reasons a DMA range is rejected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaError {
    /// The length is zero.
    Empty,
    /// The length exceeds the device transfer limit.
    TooLarge,
    /// The physical address is zero.
    NullAddress,
    /// The address or length is not aligned.
    Unaligned,
    /// The range leaves the device address space.
    AddressLimit,
    /// The end address overflows.
    Overflow,
    /// The lease operation is not valid in its current state.
    InvalidState,
}

impl DmaError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Empty => "the DMA length is zero",
            Self::TooLarge => "the DMA length exceeds the device limit",
            Self::NullAddress => "the DMA address is zero",
            Self::Unaligned => "the DMA address or length is not aligned",
            Self::AddressLimit => "the DMA range leaves the device address space",
            Self::Overflow => "the DMA end address overflows",
            Self::InvalidState => "the DMA buffer state does not allow this operation",
        }
    }
}

/// State of one DMA lease.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DmaState {
    /// Validated but not yet handed to the device.
    Prepared,
    /// Handed to the device. The buffer must not be freed.
    InFlight,
    /// The device reports completion. The buffer may be released.
    Complete,
}

/// One validated DMA buffer lifetime.
///
/// The caller must call [`begin`](DmaLease::begin) before device access,
/// [`complete`](DmaLease::complete) after the device reports completion and
/// [`release`](DmaLease::release) before freeing the memory. A timeout leaves
/// the lease in `InFlight` and must not release it.
#[derive(Debug, Eq, PartialEq)]
pub struct DmaLease {
    region: DmaRegion,
    state: DmaState,
}

impl DmaLease {
    /// Creates a prepared lease for a validated region.
    pub const fn new(region: DmaRegion) -> Self {
        Self {
            region,
            state: DmaState::Prepared,
        }
    }

    /// Marks the buffer as handed to the device.
    pub fn begin(&mut self) -> Result<(), DmaError> {
        if self.state != DmaState::Prepared {
            return Err(DmaError::InvalidState);
        }

        self.state = DmaState::InFlight;
        Ok(())
    }

    /// Marks the buffer as no longer accessed by the device.
    pub fn complete(&mut self) -> Result<(), DmaError> {
        if self.state != DmaState::InFlight {
            return Err(DmaError::InvalidState);
        }

        self.state = DmaState::Complete;
        Ok(())
    }

    /// Releases the region after completion.
    pub fn release(self) -> Result<DmaRegion, DmaError> {
        if self.state != DmaState::Complete {
            return Err(DmaError::InvalidState);
        }

        Ok(self.region)
    }

    /// Returns the current state.
    pub const fn state(&self) -> DmaState {
        self.state
    }

    /// Returns the validated region.
    pub const fn region(&self) -> DmaRegion {
        self.region
    }
}

impl DmaRegion {
    /// Validates one buffer range.
    pub fn new(
        physical: u64,
        length: usize,
        constraints: DmaConstraints,
    ) -> Result<Self, DmaError> {
        if length == 0 {
            return Err(DmaError::Empty);
        }

        if length > constraints.max_transfer {
            return Err(DmaError::TooLarge);
        }

        if physical == 0 {
            return Err(DmaError::NullAddress);
        }

        if constraints.alignment == 0
            || !physical.is_multiple_of(constraints.alignment)
            || !(length as u64).is_multiple_of(constraints.alignment)
        {
            return Err(DmaError::Unaligned);
        }

        let length = length as u64;
        let end = physical.checked_add(length).ok_or(DmaError::Overflow)?;

        // `end` is exclusive. The last usable byte is `end - 1`.
        if end - 1 > constraints.max_address {
            return Err(DmaError::AddressLimit);
        }

        Ok(Self {
            physical,
            length: length as usize,
        })
    }

    /// Returns the device-visible physical address.
    pub const fn physical(&self) -> u64 {
        self.physical
    }

    /// Returns the length in bytes.
    pub const fn length(&self) -> usize {
        self.length
    }

    /// Returns the exclusive end address.
    pub fn end(&self) -> u64 {
        self.physical + self.length as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONSTRAINTS: DmaConstraints = DmaConstraints::new(0xffff_ffff, 4096, 4096);

    #[test]
    fn accepts_a_page_aligned_32bit_buffer() {
        let region = DmaRegion::new(0x1000_0000, 4096, CONSTRAINTS).expect("range is valid");

        assert_eq!(region.physical(), 0x1000_0000);
        assert_eq!(region.length(), 4096);
        assert_eq!(region.end(), 0x1000_1000);
    }

    #[test]
    fn rejects_a_zero_length() {
        assert_eq!(
            DmaRegion::new(0x1000_0000, 0, CONSTRAINTS),
            Err(DmaError::Empty)
        );
    }

    #[test]
    fn rejects_a_transfer_above_the_device_limit() {
        assert_eq!(
            DmaRegion::new(0x1000_0000, 8192, CONSTRAINTS),
            Err(DmaError::TooLarge)
        );
    }

    #[test]
    fn rejects_a_null_address() {
        assert_eq!(
            DmaRegion::new(0, 4096, CONSTRAINTS),
            Err(DmaError::NullAddress)
        );
    }

    #[test]
    fn rejects_a_misaligned_address() {
        assert_eq!(
            DmaRegion::new(0x1000_0800, 4096, CONSTRAINTS),
            Err(DmaError::Unaligned)
        );
    }

    #[test]
    fn rejects_a_misaligned_length() {
        assert_eq!(
            DmaRegion::new(0x1000_0000, 512, CONSTRAINTS),
            Err(DmaError::Unaligned)
        );
    }

    #[test]
    fn rejects_a_range_above_the_address_limit() {
        assert_eq!(
            DmaRegion::new(0x1_0000_0000, 4096, CONSTRAINTS),
            Err(DmaError::AddressLimit)
        );
    }

    #[test]
    fn rejects_an_end_address_overflow() {
        assert_eq!(
            DmaRegion::new(!0xfffu64, 4096, CONSTRAINTS),
            Err(DmaError::Overflow)
        );
    }

    #[test]
    fn releases_a_buffer_only_after_completion() {
        let region = DmaRegion::new(0x1000_0000, 4096, CONSTRAINTS).expect("range is valid");
        let prepared = DmaLease::new(region);

        assert_eq!(prepared.state(), DmaState::Prepared);
        assert_eq!(prepared.release(), Err(DmaError::InvalidState));

        let mut in_flight = DmaLease::new(region);
        in_flight.begin().expect("a prepared lease starts");
        assert_eq!(in_flight.state(), DmaState::InFlight);
        assert_eq!(in_flight.release(), Err(DmaError::InvalidState));

        let mut complete = DmaLease::new(region);
        complete.begin().expect("a prepared lease starts");
        complete.complete().expect("an in-flight lease completes");
        assert_eq!(complete.release(), Ok(region));
    }

    #[test]
    fn rejects_repeated_state_transitions() {
        let region = DmaRegion::new(0x1000_0000, 4096, CONSTRAINTS).expect("range is valid");
        let mut lease = DmaLease::new(region);

        assert_eq!(lease.complete(), Err(DmaError::InvalidState));
        lease.begin().expect("the lease starts");
        assert_eq!(lease.begin(), Err(DmaError::InvalidState));
        lease.complete().expect("the lease completes");
        assert_eq!(lease.complete(), Err(DmaError::InvalidState));
    }

    #[test]
    fn reports_clear_descriptions() {
        assert_eq!(DmaError::Empty.description(), "the DMA length is zero");
        assert_eq!(
            DmaError::AddressLimit.description(),
            "the DMA range leaves the device address space"
        );
    }
}
