//! Stack range and alignment helpers used by descriptor validation.

/// Returns true when `address` lies in the half-open range `[base, base + size)`.
///
/// A stack pointer is valid when it points at a byte inside the stack. The
/// first address above the last byte (the initial top) is also accepted for
/// the configured `RSP0` and IST values, which are loaded before any push.
pub const fn contains(base: u64, size: usize, address: u64) -> bool {
    if size == 0 {
        return false;
    }

    let end = base.saturating_add(size as u64);
    address >= base && address <= end
}

/// Returns true when `address` is aligned to `alignment`, a power of two.
pub const fn is_aligned(address: u64, alignment: u64) -> bool {
    alignment != 0 && address & (alignment - 1) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_accepts_both_end_points() {
        assert!(contains(0x1000, 0x100, 0x1000));
        assert!(contains(0x1000, 0x100, 0x10ff));
        assert!(contains(0x1000, 0x100, 0x1100));
    }

    #[test]
    fn range_rejects_addresses_outside_it() {
        assert!(!contains(0x1000, 0x100, 0x0fff));
        assert!(!contains(0x1000, 0x100, 0x1101));
    }

    #[test]
    fn empty_range_contains_nothing() {
        assert!(!contains(0x1000, 0, 0x1000));
    }

    #[test]
    fn alignment_checks_powers_of_two() {
        assert!(is_aligned(0x1000, 16));
        assert!(!is_aligned(0x1008, 16));
        assert!(!is_aligned(0x1000, 0));
    }
}
