//! Physical address ranges and fixed-capacity range sets.
//!
//! Boot-time memory decisions happen before a heap exists. These types keep the
//! bookkeeping explicit: a range is a half-open `[start, end)` pair and a range
//! set is a fixed-capacity array. No allocation is needed.

/// A half-open physical address range `[start, end)`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PhysicalRange {
    start: u64,
    end: u64,
}

/// Errors returned when a physical range cannot be built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RangeError {
    /// The range length is zero.
    ZeroLength,
    /// The range end does not fit in 64 bits.
    Overflow,
}

impl PhysicalRange {
    /// Builds a range from a start address and a length.
    pub const fn new(start: u64, length: u64) -> Result<Self, RangeError> {
        if length == 0 {
            return Err(RangeError::ZeroLength);
        }

        match start.checked_add(length) {
            Some(end) => Ok(Self { start, end }),
            None => Err(RangeError::Overflow),
        }
    }

    /// First address inside the range.
    pub const fn start(self) -> u64 {
        self.start
    }

    /// First address after the range.
    pub const fn end(self) -> u64 {
        self.end
    }

    /// Number of bytes in the range.
    pub const fn length(self) -> u64 {
        self.end - self.start
    }

    /// Returns `true` when `address` is inside the range.
    pub const fn contains(self, address: u64) -> bool {
        address >= self.start && address < self.end
    }

    /// Returns `true` when the two ranges share at least one address.
    pub const fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

/// Errors returned when a range set cannot accept a range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RangeSetError {
    /// The fixed capacity is reached.
    Full,
}

/// A fixed-capacity set of physical ranges.
///
/// Overlaps are allowed. Reservations are a safety net, so a range that is
/// already covered is harmless. Unused slots are zero-length ranges, which
/// keeps the per-slot footprint at 16 bytes instead of an `Option` tag.
pub struct PhysicalRangeSet<const N: usize> {
    ranges: [PhysicalRange; N],
    len: usize,
}

impl<const N: usize> PartialEq for PhysicalRangeSet<N> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.ranges[..self.len] == other.ranges[..other.len]
    }
}

impl<const N: usize> Eq for PhysicalRangeSet<N> {}

impl<const N: usize> core::fmt::Debug for PhysicalRangeSet<N> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_list()
            .entries(self.ranges[..self.len].iter())
            .finish()
    }
}

/// Empty slot marker. A zero-length range is never valid and contains no
/// address.
const EMPTY_RANGE: PhysicalRange = PhysicalRange { start: 0, end: 0 };

impl<const N: usize> PhysicalRangeSet<N> {
    /// Creates an empty set.
    pub const fn empty() -> Self {
        Self {
            ranges: [EMPTY_RANGE; N],
            len: 0,
        }
    }

    /// Removes every stored range.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Number of stored ranges.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when no range is stored.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Adds one range. Returns [`RangeSetError::Full`] at capacity.
    pub fn insert(&mut self, range: PhysicalRange) -> Result<(), RangeSetError> {
        if self.len == N {
            return Err(RangeSetError::Full);
        }

        self.ranges[self.len] = range;
        self.len += 1;

        Ok(())
    }

    /// Returns `true` when any stored range contains `address`.
    pub fn contains(&self, address: u64) -> bool {
        self.ranges[..self.len]
            .iter()
            .any(|range| range.contains(address))
    }

    /// Iterates over the stored ranges in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = PhysicalRange> + '_ {
        self.ranges[..self.len].iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_rejects_zero_length() {
        assert_eq!(PhysicalRange::new(0x1000, 0), Err(RangeError::ZeroLength));
    }

    #[test]
    fn range_rejects_overflow() {
        assert_eq!(
            PhysicalRange::new(u64::MAX - 3, 8),
            Err(RangeError::Overflow)
        );
    }

    #[test]
    fn range_contains_the_start_but_not_the_end() {
        let range = PhysicalRange::new(0x1000, 0x2000).expect("the range is valid");

        assert_eq!(range.start(), 0x1000);
        assert_eq!(range.end(), 0x3000);
        assert_eq!(range.length(), 0x2000);
        assert!(range.contains(0x1000));
        assert!(range.contains(0x2fff));
        assert!(!range.contains(0x3000));
        assert!(!range.contains(0x0fff));
    }

    #[test]
    fn ranges_overlap_only_when_they_share_an_address() {
        let first = PhysicalRange::new(0x1000, 0x1000).expect("the range is valid");
        let touching = PhysicalRange::new(0x2000, 0x1000).expect("the range is valid");
        let overlapping = PhysicalRange::new(0x1800, 0x1000).expect("the range is valid");
        let separate = PhysicalRange::new(0x4000, 0x1000).expect("the range is valid");

        assert!(!first.overlaps(touching));
        assert!(first.overlaps(overlapping));
        assert!(!first.overlaps(separate));
    }

    #[test]
    fn set_stores_and_finds_ranges() {
        let mut set: PhysicalRangeSet<4> = PhysicalRangeSet::empty();

        set.insert(PhysicalRange::new(0x1000, 0x1000).expect("the range is valid"))
            .expect("there is capacity");
        set.insert(PhysicalRange::new(0x5000, 0x1000).expect("the range is valid"))
            .expect("there is capacity");

        assert_eq!(set.len(), 2);
        assert!(!set.is_empty());
        assert!(set.contains(0x1000));
        assert!(set.contains(0x5fff));
        assert!(!set.contains(0x2000));
        assert!(!set.contains(0x6000));

        let starts: [u64; 2] = [0x1000, 0x5000];
        let collected: [u64; 2] = [
            set.iter().next().unwrap().start(),
            set.iter().nth(1).unwrap().start(),
        ];

        assert_eq!(starts, collected);
    }

    #[test]
    fn set_reports_when_full() {
        let mut set: PhysicalRangeSet<1> = PhysicalRangeSet::empty();
        let range = PhysicalRange::new(0x1000, 0x1000).expect("the range is valid");

        set.insert(range).expect("there is capacity");

        assert_eq!(set.insert(range), Err(RangeSetError::Full));
        assert_eq!(set.len(), 1);
    }

    #[test]
    fn set_clear_releases_capacity_and_hides_old_ranges() {
        let mut set: PhysicalRangeSet<1> = PhysicalRangeSet::empty();
        let range = PhysicalRange::new(0x1000, 0x1000).expect("the range is valid");

        set.insert(range).expect("there is capacity");
        set.clear();

        assert!(set.is_empty());
        assert!(!set.contains(0x1000));
        assert_eq!(set.iter().count(), 0);
        set.insert(range).expect("capacity was released");
        assert!(set.contains(0x1000));

        let mut other: PhysicalRangeSet<1> = PhysicalRangeSet::empty();
        other.insert(range).expect("there is capacity");
        assert_eq!(set, other);
    }

    #[test]
    fn set_slots_are_compact() {
        assert_eq!(
            core::mem::size_of::<PhysicalRangeSet<4096>>(),
            4096 * 16 + core::mem::size_of::<usize>()
        );
    }
}
