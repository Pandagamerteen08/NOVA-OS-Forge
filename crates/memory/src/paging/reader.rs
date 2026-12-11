//! Host-testable access to one page-table page.
//!
//! A page-table page holds 512 64-bit entries. This module validates the entry
//! index and the 4 KiB table alignment before it asks a [`PageTableReader`] for
//! a raw entry. It never dereferences a physical address and never executes a
//! privileged instruction.
//!
//! The abstraction cannot prove that a physical page is readable. A reader
//! that accesses physical memory must check that the page is mapped before it
//! reads. This module only proves that the request is well formed.

use crate::address::PhysicalAddress;

/// Number of 64-bit entries in one x86-64 page-table page.
pub const PAGE_TABLE_ENTRY_COUNT: usize = 512;

/// A validated index into a page-table page.
///
/// The only way to construct a value is [`PageTableIndex::new`], which rejects
/// indices at or above [`PAGE_TABLE_ENTRY_COUNT`]. A reader can therefore index
/// its 512-entry storage without an unchecked bounds operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageTableIndex(u16);

impl PageTableIndex {
    /// Creates an index if it is below 512.
    pub const fn new(index: u16) -> Option<Self> {
        if (index as usize) < PAGE_TABLE_ENTRY_COUNT {
            Some(Self(index))
        } else {
            None
        }
    }

    /// Returns the index as a `usize` for slice access.
    pub const fn get(self) -> usize {
        self.0 as usize
    }
}

/// A reader's own failure while fetching a table entry.
///
/// The associated error type lets a synthetic test reader and a future
/// kernel-side reader report their own failures without a shared error enum.
pub trait PageTableReader {
    /// Failure reported by the reader.
    type Error;

    /// Reads one raw entry from the table at `table`.
    ///
    /// The index is already in the range 0..512 and `table` is already 4 KiB
    /// aligned. The implementation must still verify that the physical page is
    /// readable; this trait does not provide that guarantee.
    fn read_entry(
        &mut self,
        table: PhysicalAddress,
        index: PageTableIndex,
    ) -> Result<u64, Self::Error>;
}

/// A rejected entry request, or a failure reported by the reader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageTableReadError<E> {
    /// The table address is not aligned to a 4 KiB page.
    InvalidTableAddress {
        /// The rejected physical address.
        address: u64,
    },
    /// The entry index is not below 512.
    IndexOutOfRange {
        /// The rejected index.
        index: u16,
    },
    /// The underlying reader failed.
    Reader(E),
}

/// Validates a request and reads one raw page-table entry.
///
/// This wrapper checks the two rules that apply to every reader: the table
/// address must be 4 KiB aligned, and the index must be below 512. It then
/// delegates the physical read to `R`.
pub struct PageTableEntryReader<R> {
    reader: R,
}

impl<R> PageTableEntryReader<R> {
    /// Wraps a reader.
    pub const fn new(reader: R) -> Self {
        Self { reader }
    }
}

impl<R: PageTableReader> PageTableEntryReader<R> {
    /// Reads one raw entry from the table at `table`.
    ///
    /// The returned value is the entry exactly as the reader supplied it. No
    /// page-table memory is changed.
    pub fn read(
        &mut self,
        table: PhysicalAddress,
        index: u16,
    ) -> Result<u64, PageTableReadError<R::Error>> {
        if !table.is_aligned(4096) {
            return Err(PageTableReadError::InvalidTableAddress {
                address: table.get(),
            });
        }

        let index =
            PageTableIndex::new(index).ok_or(PageTableReadError::IndexOutOfRange { index })?;

        self.reader
            .read_entry(table, index)
            .map_err(PageTableReadError::Reader)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE_BASE: u64 = 0x20_0000;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum SyntheticError {
        MissingTable,
        ReadFault,
    }

    struct SyntheticReader<'a> {
        table: PhysicalAddress,
        entries: &'a [u64; PAGE_TABLE_ENTRY_COUNT],
        error: Option<SyntheticError>,
    }

    impl PageTableReader for SyntheticReader<'_> {
        type Error = SyntheticError;

        fn read_entry(
            &mut self,
            table: PhysicalAddress,
            index: PageTableIndex,
        ) -> Result<u64, Self::Error> {
            if let Some(error) = self.error {
                return Err(error);
            }

            if table != self.table {
                return Err(SyntheticError::MissingTable);
            }

            Ok(self.entries[index.get()])
        }
    }

    fn table_address() -> PhysicalAddress {
        PhysicalAddress::new(TABLE_BASE, 36).expect("the test address is in range")
    }

    fn other_table_address() -> PhysicalAddress {
        PhysicalAddress::new(TABLE_BASE + 0x1000, 36).expect("the test address is in range")
    }

    fn reader<'a>(
        entries: &'a [u64; PAGE_TABLE_ENTRY_COUNT],
    ) -> PageTableEntryReader<SyntheticReader<'a>> {
        PageTableEntryReader::new(SyntheticReader {
            table: table_address(),
            entries,
            error: None,
        })
    }

    #[test]
    fn reads_the_first_and_last_entry() {
        let mut entries = [0u64; PAGE_TABLE_ENTRY_COUNT];
        entries[0] = 0x1001;
        entries[PAGE_TABLE_ENTRY_COUNT - 1] = 0x8000_0000_0000_0001;

        let mut reader = reader(&entries);

        assert_eq!(reader.read(table_address(), 0), Ok(0x1001));
        assert_eq!(
            reader.read(table_address(), (PAGE_TABLE_ENTRY_COUNT - 1) as u16),
            Ok(0x8000_0000_0000_0001)
        );
    }

    #[test]
    fn rejects_index_512() {
        let entries = [0u64; PAGE_TABLE_ENTRY_COUNT];
        let mut reader = reader(&entries);

        assert_eq!(
            reader.read(table_address(), 512),
            Err(PageTableReadError::IndexOutOfRange { index: 512 })
        );
    }

    #[test]
    fn rejects_an_index_beyond_512() {
        let entries = [0u64; PAGE_TABLE_ENTRY_COUNT];
        let mut reader = reader(&entries);

        assert_eq!(
            reader.read(table_address(), 513),
            Err(PageTableReadError::IndexOutOfRange { index: 513 })
        );
        assert_eq!(
            reader.read(table_address(), u16::MAX),
            Err(PageTableReadError::IndexOutOfRange { index: u16::MAX })
        );
    }

    #[test]
    fn rejects_an_unaligned_table_address() {
        let entries = [0u64; PAGE_TABLE_ENTRY_COUNT];
        let mut reader = reader(&entries);
        let unaligned =
            PhysicalAddress::new(TABLE_BASE + 1, 36).expect("the test address is in range");

        assert_eq!(
            reader.read(unaligned, 0),
            Err(PageTableReadError::InvalidTableAddress {
                address: TABLE_BASE + 1
            })
        );
    }

    #[test]
    fn propagates_a_missing_synthetic_table() {
        let entries = [0u64; PAGE_TABLE_ENTRY_COUNT];
        let mut reader = reader(&entries);

        assert_eq!(
            reader.read(other_table_address(), 0),
            Err(PageTableReadError::Reader(SyntheticError::MissingTable))
        );
    }

    #[test]
    fn propagates_a_reader_error() {
        let entries = [0u64; PAGE_TABLE_ENTRY_COUNT];
        let mut reader = PageTableEntryReader::new(SyntheticReader {
            table: table_address(),
            entries: &entries,
            error: Some(SyntheticError::ReadFault),
        });

        assert_eq!(
            reader.read(table_address(), 0),
            Err(PageTableReadError::Reader(SyntheticError::ReadFault))
        );
    }

    #[test]
    fn does_not_change_the_synthetic_table() {
        let entries = [0x5a5a_5a5a_5a5a_5a5a; PAGE_TABLE_ENTRY_COUNT];
        let before = entries;
        let mut reader = reader(&entries);

        assert_eq!(reader.read(table_address(), 42), Ok(0x5a5a_5a5a_5a5a_5a5a));
        assert_eq!(entries, before);
    }

    #[test]
    fn index_rejects_values_at_or_above_512() {
        assert!(PageTableIndex::new(0).is_some());
        assert!(PageTableIndex::new(511).is_some());
        assert!(PageTableIndex::new(512).is_none());
        assert!(PageTableIndex::new(u16::MAX).is_none());
    }
}
