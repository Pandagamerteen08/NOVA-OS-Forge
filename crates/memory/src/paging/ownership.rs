//! Ownership registry for page-table frames.
//!
//! The frame allocator knows which frames are allocated. It does not know what
//! they are used for. This registry records the frames that a page-table store
//! allocated. A release can then prove that the store owns the frame before the
//! allocator is touched, and a second release is rejected without risk.

use crate::address::PhysicalAddress;

/// Errors returned by the page-table ownership registry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageTableOwnershipError {
    /// The frame is already recorded.
    AlreadyOwned,
    /// The frame is not recorded.
    NotOwned,
    /// The fixed capacity is reached.
    Full,
}

/// A fixed-capacity registry of physical frames owned as page tables.
///
/// The registry stores physical addresses only. It creates no reference to
/// page-table memory and needs no heap.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageTableOwnership<const N: usize> {
    frames: [Option<PhysicalAddress>; N],
    len: usize,
}

impl<const N: usize> PageTableOwnership<N> {
    /// Creates an empty registry.
    pub const fn empty() -> Self {
        Self {
            frames: [None; N],
            len: 0,
        }
    }

    /// Number of owned frames.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns `true` when no frame is owned.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns `true` when the frame is recorded.
    pub fn contains(&self, frame: PhysicalAddress) -> bool {
        self.frames[..self.len]
            .iter()
            .flatten()
            .any(|owned| *owned == frame)
    }

    /// Records one frame.
    pub fn insert(&mut self, frame: PhysicalAddress) -> Result<(), PageTableOwnershipError> {
        if self.contains(frame) {
            return Err(PageTableOwnershipError::AlreadyOwned);
        }

        if self.len == N {
            return Err(PageTableOwnershipError::Full);
        }

        self.frames[self.len] = Some(frame);
        self.len += 1;

        Ok(())
    }

    /// Removes one recorded frame.
    pub fn remove(&mut self, frame: PhysicalAddress) -> Result<(), PageTableOwnershipError> {
        let index = self.frames[..self.len]
            .iter()
            .position(|owned| *owned == Some(frame))
            .ok_or(PageTableOwnershipError::NotOwned)?;

        self.len -= 1;

        // Move the last entry into the gap. Order is not part of the contract.
        self.frames[index] = self.frames[self.len];
        self.frames[self.len] = None;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(value: u64) -> PhysicalAddress {
        PhysicalAddress::new(value, 40).expect("the frame fits the width")
    }

    #[test]
    fn records_and_finds_a_frame() {
        let mut ownership: PageTableOwnership<4> = PageTableOwnership::empty();

        assert!(ownership.is_empty());
        ownership
            .insert(frame(0x10_0000))
            .expect("the frame is new");

        assert_eq!(ownership.len(), 1);
        assert!(!ownership.is_empty());
        assert!(ownership.contains(frame(0x10_0000)));
        assert!(!ownership.contains(frame(0x20_0000)));
    }

    #[test]
    fn rejects_a_duplicate_frame() {
        let mut ownership: PageTableOwnership<4> = PageTableOwnership::empty();
        ownership
            .insert(frame(0x10_0000))
            .expect("the frame is new");

        assert_eq!(
            ownership.insert(frame(0x10_0000)),
            Err(PageTableOwnershipError::AlreadyOwned)
        );
        assert_eq!(ownership.len(), 1);
    }

    #[test]
    fn rejects_a_frame_at_capacity() {
        let mut ownership: PageTableOwnership<1> = PageTableOwnership::empty();

        ownership
            .insert(frame(0x10_0000))
            .expect("the frame is new");

        assert_eq!(
            ownership.insert(frame(0x20_0000)),
            Err(PageTableOwnershipError::Full)
        );
    }

    #[test]
    fn removes_a_frame_and_keeps_the_others() {
        let mut ownership: PageTableOwnership<4> = PageTableOwnership::empty();

        ownership
            .insert(frame(0x10_0000))
            .expect("the frame is new");
        ownership
            .insert(frame(0x20_0000))
            .expect("the frame is new");
        ownership
            .insert(frame(0x30_0000))
            .expect("the frame is new");

        ownership
            .remove(frame(0x20_0000))
            .expect("the frame is owned");

        assert_eq!(ownership.len(), 2);
        assert!(ownership.contains(frame(0x10_0000)));
        assert!(ownership.contains(frame(0x30_0000)));
        assert!(!ownership.contains(frame(0x20_0000)));
    }

    #[test]
    fn rejects_an_unowned_frame() {
        let mut ownership: PageTableOwnership<4> = PageTableOwnership::empty();

        assert_eq!(
            ownership.remove(frame(0x10_0000)),
            Err(PageTableOwnershipError::NotOwned)
        );
    }

    #[test]
    fn can_reinsert_a_removed_frame() {
        let mut ownership: PageTableOwnership<2> = PageTableOwnership::empty();

        ownership
            .insert(frame(0x10_0000))
            .expect("the frame is new");
        ownership
            .remove(frame(0x10_0000))
            .expect("the frame is owned");
        ownership
            .insert(frame(0x10_0000))
            .expect("the frame is free again");

        assert_eq!(ownership.len(), 1);
        assert!(ownership.contains(frame(0x10_0000)));
    }
}
