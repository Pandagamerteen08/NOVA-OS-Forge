//! Decoding for the x86-64 page-fault error code.
//!
//! The processor pushes one error code for vector 14. This module turns the
//! bits into named fields. It contains no privileged code, so every rule is
//! testable on the host.

/// One decoded page-fault error code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageFaultError {
    /// The raw error code that the processor pushed.
    pub raw: u64,
    /// The page was present and the access violated its permissions.
    pub protection_violation: bool,
    /// The access was a write.
    pub write: bool,
    /// The access came from user mode.
    pub user: bool,
    /// A reserved bit was set in a paging-structure entry.
    pub reserved_bit: bool,
    /// The fault happened during instruction fetch.
    pub instruction_fetch: bool,
    /// A protection key blocked the access.
    pub protection_key: bool,
    /// The fault was caused by a shadow-stack access.
    pub shadow_stack: bool,
}

impl PageFaultError {
    /// Bit 0: the page was present and protected.
    ///
    /// When this bit is clear, the page was not present.
    pub const PROTECTION: u64 = 1 << 0;
    /// Bit 1: the access was a write.
    pub const WRITE: u64 = 1 << 1;
    /// Bit 2: the access came from user mode.
    pub const USER: u64 = 1 << 2;
    /// Bit 3: a reserved bit was set.
    pub const RESERVED_BIT: u64 = 1 << 3;
    /// Bit 4: the fault happened during instruction fetch.
    pub const INSTRUCTION_FETCH: u64 = 1 << 4;
    /// Bit 5: a protection key blocked the access.
    pub const PROTECTION_KEY: u64 = 1 << 5;
    /// Bit 6: a shadow-stack access caused the fault.
    pub const SHADOW_STACK: u64 = 1 << 6;

    /// Decodes one error code.
    pub const fn decode(raw: u64) -> Self {
        Self {
            raw,
            protection_violation: (raw & Self::PROTECTION) != 0,
            write: (raw & Self::WRITE) != 0,
            user: (raw & Self::USER) != 0,
            reserved_bit: (raw & Self::RESERVED_BIT) != 0,
            instruction_fetch: (raw & Self::INSTRUCTION_FETCH) != 0,
            protection_key: (raw & Self::PROTECTION_KEY) != 0,
            shadow_stack: (raw & Self::SHADOW_STACK) != 0,
        }
    }

    /// True when the page was not present.
    ///
    /// This is the inverse of bit 0. The processor sets exactly one of the two
    /// meanings for a page fault.
    pub const fn not_present(self) -> bool {
        !self.protection_violation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_not_present_read() {
        let error = PageFaultError::decode(0);

        assert!(error.not_present());
        assert!(!error.protection_violation);
        assert!(!error.write);
        assert!(!error.user);
        assert!(!error.reserved_bit);
        assert!(!error.instruction_fetch);
        assert!(!error.protection_key);
        assert!(!error.shadow_stack);
    }

    #[test]
    fn decodes_a_present_write() {
        let error = PageFaultError::decode(PageFaultError::PROTECTION | PageFaultError::WRITE);

        assert!(error.protection_violation);
        assert!(!error.not_present());
        assert!(error.write);
        assert!(!error.user);
    }

    #[test]
    fn decodes_a_user_instruction_fetch() {
        let error =
            PageFaultError::decode(PageFaultError::USER | PageFaultError::INSTRUCTION_FETCH);

        assert!(error.not_present());
        assert!(error.user);
        assert!(error.instruction_fetch);
        assert!(!error.write);
    }

    #[test]
    fn decodes_reserved_bit_protection_key_and_shadow_stack() {
        let error = PageFaultError::decode(
            PageFaultError::PROTECTION
                | PageFaultError::RESERVED_BIT
                | PageFaultError::PROTECTION_KEY
                | PageFaultError::SHADOW_STACK,
        );

        assert!(error.protection_violation);
        assert!(!error.not_present());
        assert!(error.reserved_bit);
        assert!(error.protection_key);
        assert!(error.shadow_stack);
    }

    #[test]
    fn keeps_the_raw_value() {
        assert_eq!(PageFaultError::decode(0x1234).raw, 0x1234);
    }
}
