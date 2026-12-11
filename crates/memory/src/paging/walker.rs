// crates/memory/src/paging/walker.rs

//! Read-only x86-64 page-table walking and virtual-to-physical translation.
//!
//! The walker supports four-level and five-level paging, including 4 KiB,
//! 2 MiB, and 1 GiB leaf mappings. It validates every entry before following
//! it and combines effective permissions across the complete translation
//! path.
//!
//! This module does not access physical memory directly. The caller supplies
//! a validated root table address and a PageTableEntryReader backed by an
//! implementation of PageTableReader.
//!
//! No page-table entries are modified. No privileged instructions are used.

use crate::address::{AddressError, PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use crate::page::PageSize;

use super::capabilities::{ActivePagingState, PagingCapabilities, PagingStateError};
use super::entry::{PageTableEntry, PageTableEntryError};
use super::flags::PagePermissions;
use super::levels::{PageTableLevel, PagingLevels};
use super::reader::{PageTableEntryReader, PageTableReadError, PageTableReader};

/// Size of an x86-64 page-table page in bytes.
const PAGE_TABLE_BYTES: u64 = 4096;

/// Hardware writable bit.
const WRITABLE_BIT: u64 = 1 << 1;

/// Hardware user-accessible bit.
const USER_BIT: u64 = 1 << 2;

/// A successfully translated virtual address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageTranslation {
    /// Original virtual address.
    pub virtual_address: VirtualAddress,

    /// Resulting physical address, including the page offset.
    pub physical_address: PhysicalAddress,

    /// Size of the mapped page.
    pub page_size: PageSize,

    /// Page-table level containing the leaf entry.
    pub leaf_level: PageTableLevel,

    /// Raw validated leaf entry.
    pub leaf_entry: PageTableEntry,

    /// Effective permissions after combining every entry in the walk.
    pub permissions: PagePermissions,

    /// Whether the leaf entry has its PAT attribute set.
    pub pat: bool,

    /// Number of entries read during the walk.
    pub levels_walked: u8,
}

/// Errors returned by the page-table walker.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageTableWalkError<E> {
    /// Active paging state is invalid for the reported CPU capabilities.
    InvalidPagingState(PagingStateError),

    /// The root table address is invalid for the reported physical width.
    InvalidRootAddress(AddressError),

    /// The root table address is not 4 KiB aligned.
    UnalignedRootAddress {
        /// Rejected root address.
        address: u64,
    },

    /// The root address was validated using a different physical width.
    RootAddressWidthMismatch {
        /// Width attached to the supplied address.
        address_bits: u8,

        /// Width reported by the CPU.
        capabilities_bits: u8,
    },

    /// The virtual address is not canonical for the active paging mode.
    InvalidVirtualAddress(AddressError),

    /// An entry is not present.
    PageNotPresent {
        /// Level containing the absent entry.
        level: PageTableLevel,

        /// Index of the absent entry.
        index: u16,
    },

    /// An entry failed architectural validation.
    InvalidEntry {
        /// Level containing the invalid entry.
        level: PageTableLevel,

        /// Validation failure.
        error: PageTableEntryError,
    },

    /// An entry sets NX while EFER.NXE is disabled.
    NoExecuteDisabled {
        /// Level containing the NX bit.
        level: PageTableLevel,
    },

    /// Reading a page-table entry failed.
    Read(PageTableReadError<E>),

    /// The translated physical address exceeded the supported width.
    PhysicalAddressOutOfRange,

    /// The page offset could not be added to the physical page base.
    PhysicalAddressOverflow,
}

impl<E> PageTableWalkError<E> {
    /// Returns a short diagnostic suitable for serial output.
    ///
    /// The reader's own error type is not interpreted here. A caller that owns
    /// the reader can describe `Read(PageTableReadError::Reader(_))` in more
    /// detail.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::InvalidPagingState(_) => "the active paging state is invalid",
            Self::InvalidRootAddress(_) => "the root table address is invalid",
            Self::UnalignedRootAddress { .. } => "the root table address is not 4 KiB aligned",
            Self::RootAddressWidthMismatch { .. } => {
                "the root table address width does not match the CPU"
            }
            Self::InvalidVirtualAddress(_) => "the virtual address is not canonical",
            Self::PageNotPresent { .. } => "a page-table entry is not present",
            Self::InvalidEntry { .. } => "a page-table entry is invalid",
            Self::NoExecuteDisabled { .. } => "an entry sets NX while EFER.NXE is disabled",
            Self::Read(_) => "reading a page-table entry failed",
            Self::PhysicalAddressOutOfRange => {
                "the translated physical address exceeds the supported width"
            }
            Self::PhysicalAddressOverflow => "the page offset overflows the physical address",
        }
    }
}

/// Translates a virtual address using a caller-supplied page-table reader.
///
/// `root` must be the physical base address of the active root page table,
/// not the raw CR3 register value.
///
/// `virtual_address` is revalidated against the active paging mode.
///
/// The reader is borrowed mutably so callers can reuse it for subsequent
/// translations.
pub fn translate<R: PageTableReader>(
    root: PhysicalAddress,
    virtual_address: VirtualAddress,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
    reader: &mut PageTableEntryReader<R>,
) -> Result<PageTranslation, PageTableWalkError<R::Error>> {
    state
        .validate(capabilities)
        .map_err(PageTableWalkError::InvalidPagingState)?;

    if root.address_bits() != capabilities.physical_address_bits {
        return Err(PageTableWalkError::RootAddressWidthMismatch {
            address_bits: root.address_bits(),
            capabilities_bits: capabilities.physical_address_bits,
        });
    }

    if !root.is_aligned(PAGE_TABLE_BYTES) {
        return Err(PageTableWalkError::UnalignedRootAddress {
            address: root.get(),
        });
    }

    let levels = state.levels();

    let address_width = match levels {
        PagingLevels::Four => VirtualAddressWidth::FourLevel,
        PagingLevels::Five => VirtualAddressWidth::FiveLevel,
    };

    let virtual_address = VirtualAddress::new(virtual_address.get(), address_width)
        .map_err(PageTableWalkError::InvalidVirtualAddress)?;

    let mut table = root;
    let mut level = levels.root();

    let mut effective_writable = true;
    let mut effective_user = true;
    let mut effective_no_execute = false;

    let mut levels_walked = 0u8;

    loop {
        let index = ((virtual_address.get() >> level.index_shift()) & 0x1ff) as u16;

        let raw = reader
            .read(table, index)
            .map_err(PageTableWalkError::Read)?;

        let entry = PageTableEntry::from_raw(raw);

        levels_walked += 1;

        if !entry.is_present() {
            return Err(PageTableWalkError::PageNotPresent { level, index });
        }

        // NX is only architecturally effective when EFER.NXE is enabled.
        // Reject the entry rather than silently interpreting NX incorrectly.
        if entry.no_execute() && !state.no_execute_enabled {
            return Err(PageTableWalkError::NoExecuteDisabled { level });
        }

        effective_writable &= (raw & WRITABLE_BIT) != 0;
        effective_user &= (raw & USER_BIT) != 0;
        effective_no_execute |= entry.no_execute();

        // A 1 GiB leaf is represented by a PDPTE with PS=1.
        if level == PageTableLevel::Pdpt && entry.page_size_bit() {
            return finish_translation(
                virtual_address,
                entry,
                PageSize::Size1GiB,
                level,
                capabilities,
                effective_writable,
                effective_user,
                effective_no_execute,
                levels_walked,
            );
        }

        // A 2 MiB leaf is represented by a PDE with PS=1.
        if level == PageTableLevel::Pd && entry.page_size_bit() {
            return finish_translation(
                virtual_address,
                entry,
                PageSize::Size2MiB,
                level,
                capabilities,
                effective_writable,
                effective_user,
                effective_no_execute,
                levels_walked,
            );
        }

        // Every present PTE is a 4 KiB leaf. At this level bit 7 is PAT,
        // not a huge-page indicator.
        if level == PageTableLevel::Pt {
            return finish_translation(
                virtual_address,
                entry,
                PageSize::Size4KiB,
                level,
                capabilities,
                effective_writable,
                effective_user,
                effective_no_execute,
                levels_walked,
            );
        }

        entry
            .validate_intermediate(level, capabilities)
            .map_err(|error| PageTableWalkError::InvalidEntry { level, error })?;

        let next_table_address = entry.table_address();

        table = PhysicalAddress::new(next_table_address, capabilities.physical_address_bits)
            .map_err(PageTableWalkError::InvalidRootAddress)?;

        level = next_level(level).ok_or(PageTableWalkError::InvalidEntry {
            level,
            error: PageTableEntryError::IntermediateEntryAtLeafLevel,
        })?;
    }
}

/// Validates a leaf and produces the final physical translation.
#[allow(clippy::too_many_arguments)]
fn finish_translation<E>(
    virtual_address: VirtualAddress,
    entry: PageTableEntry,
    page_size: PageSize,
    level: PageTableLevel,
    capabilities: PagingCapabilities,
    effective_writable: bool,
    effective_user: bool,
    effective_no_execute: bool,
    levels_walked: u8,
) -> Result<PageTranslation, PageTableWalkError<E>> {
    entry
        .validate_leaf(page_size, level, capabilities)
        .map_err(|error| PageTableWalkError::InvalidEntry { level, error })?;

    let physical_base = entry.physical_address(page_size);

    let physical_base = PhysicalAddress::new(physical_base, capabilities.physical_address_bits)
        .map_err(|_| PageTableWalkError::PhysicalAddressOutOfRange)?;

    let offset = virtual_address.get() & page_size.alignment_mask();

    let physical_address = physical_base
        .checked_add(offset)
        .ok_or(PageTableWalkError::PhysicalAddressOverflow)?;

    Ok(PageTranslation {
        virtual_address,
        physical_address,
        page_size,
        leaf_level: level,
        leaf_entry: entry,
        permissions: PagePermissions {
            writable: effective_writable,
            user_accessible: effective_user,
            executable: !effective_no_execute,
        },
        pat: entry.pat(page_size),
        levels_walked,
    })
}

/// Returns the next level in the x86-64 page-table hierarchy.
const fn next_level(level: PageTableLevel) -> Option<PageTableLevel> {
    match level {
        PageTableLevel::Pml5 => Some(PageTableLevel::Pml4),
        PageTableLevel::Pml4 => Some(PageTableLevel::Pdpt),
        PageTableLevel::Pdpt => Some(PageTableLevel::Pd),
        PageTableLevel::Pd => Some(PageTableLevel::Pt),
        PageTableLevel::Pt => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::paging::reader::{PAGE_TABLE_ENTRY_COUNT, PageTableIndex};

    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;

    const PHYSICAL_BITS: u8 = 40;

    const ROOT: u64 = 0x1000;
    const PML4: u64 = 0x2000;
    const PDPT: u64 = 0x3000;
    const PD: u64 = 0x4000;
    const PT: u64 = 0x5000;

    #[derive(Clone, Default)]
    struct SyntheticReader {
        entries: Rc<RefCell<BTreeMap<(u64, u16), u64>>>,
    }

    impl SyntheticReader {
        fn insert(&mut self, table: u64, index: u16, raw: u64) {
            self.entries.borrow_mut().insert((table, index), raw);
        }
    }

    impl PageTableReader for SyntheticReader {
        type Error = ();

        fn read_entry(
            &mut self,
            table: PhysicalAddress,
            index: PageTableIndex,
        ) -> Result<u64, Self::Error> {
            self.entries
                .borrow()
                .get(&(table.get(), index.get() as u16))
                .copied()
                .ok_or(())
        }
    }

    struct TestReader {
        writer: SyntheticReader,
        reader: PageTableEntryReader<SyntheticReader>,
    }

    impl TestReader {
        fn reader_mut(&mut self) -> &mut SyntheticReader {
            &mut self.writer
        }
    }

    impl std::ops::Deref for TestReader {
        type Target = PageTableEntryReader<SyntheticReader>;

        fn deref(&self) -> &Self::Target {
            &self.reader
        }
    }

    impl std::ops::DerefMut for TestReader {
        fn deref_mut(&mut self) -> &mut Self::Target {
            &mut self.reader
        }
    }

    fn capabilities() -> PagingCapabilities {
        PagingCapabilities {
            physical_address_bits: PHYSICAL_BITS,
            nx_supported: true,
            page_2m_supported: true,
            page_1g_supported: true,
            five_level_supported: true,
            pcid_supported: false,
        }
    }

    fn state(five_level: bool, nxe: bool) -> ActivePagingState {
        let mut cr4 = 1 << 5;

        if five_level {
            cr4 |= 1 << 12;
        }

        let mut efer = 1 << 10;

        if nxe {
            efer |= 1 << 11;
        }

        ActivePagingState::from_registers(1 << 31, ROOT, cr4, efer)
    }

    fn physical(address: u64) -> PhysicalAddress {
        PhysicalAddress::new(address, PHYSICAL_BITS)
            .expect("test physical address must be in range")
    }

    fn virtual_address(address: u64, five_level: bool) -> VirtualAddress {
        VirtualAddress::new(
            address,
            if five_level {
                VirtualAddressWidth::FiveLevel
            } else {
                VirtualAddressWidth::FourLevel
            },
        )
        .expect("test virtual address must be canonical")
    }

    fn intermediate(address: u64, writable: bool, user: bool, nx: bool) -> u64 {
        address | 1 | ((writable as u64) << 1) | ((user as u64) << 2) | ((nx as u64) << 63)
    }

    fn leaf(address: u64, writable: bool, user: bool, nx: bool, huge: bool) -> u64 {
        address
            | 1
            | ((writable as u64) << 1)
            | ((user as u64) << 2)
            | ((huge as u64) << 7)
            | ((nx as u64) << 63)
    }

    fn reader() -> TestReader {
        let writer = SyntheticReader::default();
        TestReader {
            reader: PageTableEntryReader::new(writer.clone()),
            writer,
        }
    }

    fn four_level_tables(reader: &mut TestReader, virtual_address: u64, leaf_entry: u64) {
        let pml4_index = ((virtual_address >> 39) & 0x1ff) as u16;
        let pdpt_index = ((virtual_address >> 30) & 0x1ff) as u16;
        let pd_index = ((virtual_address >> 21) & 0x1ff) as u16;
        let pt_index = ((virtual_address >> 12) & 0x1ff) as u16;

        reader
            .reader_mut()
            .insert(ROOT, pml4_index, intermediate(PML4, true, true, false));
        reader
            .reader_mut()
            .insert(PML4, pdpt_index, intermediate(PDPT, true, true, false));
        reader
            .reader_mut()
            .insert(PDPT, pd_index, intermediate(PD, true, true, false));
        reader.reader_mut().insert(PD, pt_index, leaf_entry);
    }

    #[test]
    fn translates_a_four_level_4k_page() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        four_level_tables(&mut reader, address, leaf(0x8000, true, true, false, false));

        let result = translate(
            physical(ROOT),
            virtual_address(address, false),
            capabilities(),
            state(false, true),
            &mut reader,
        )
        .expect("translation should succeed");

        assert_eq!(result.physical_address.get(), 0x8abc);
        assert_eq!(result.page_size, PageSize::Size4KiB);
        assert_eq!(result.leaf_level, PageTableLevel::Pt);
        assert_eq!(result.levels_walked, 4);
        assert_eq!(
            result.permissions,
            PagePermissions {
                writable: true,
                user_accessible: true,
                executable: true,
            }
        );
    }

    #[test]
    fn translates_a_five_level_4k_page() {
        let address = 0x0001_2345_6789_abcd;
        let mut reader = reader();

        let pml5_index = ((address >> 48) & 0x1ff) as u16;
        let pml4_index = ((address >> 39) & 0x1ff) as u16;
        let pdpt_index = ((address >> 30) & 0x1ff) as u16;
        let pd_index = ((address >> 21) & 0x1ff) as u16;
        let pt_index = ((address >> 12) & 0x1ff) as u16;

        reader
            .reader_mut()
            .insert(ROOT, pml5_index, intermediate(PML4, true, true, false));
        reader
            .reader_mut()
            .insert(PML4, pml4_index, intermediate(PDPT, true, true, false));
        reader
            .reader_mut()
            .insert(PDPT, pdpt_index, intermediate(PD, true, true, false));
        reader
            .reader_mut()
            .insert(PD, pd_index, intermediate(PT, true, true, false));
        reader
            .reader_mut()
            .insert(PT, pt_index, leaf(0x9000, true, true, false, false));

        let result = translate(
            physical(ROOT),
            virtual_address(address, true),
            capabilities(),
            state(true, true),
            &mut reader,
        )
        .expect("translation should succeed");

        assert_eq!(result.physical_address.get(), 0x9bcd);
        assert_eq!(result.page_size, PageSize::Size4KiB);
        assert_eq!(result.levels_walked, 5);
    }

    #[test]
    fn translates_a_2m_page() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        let pml4_index = ((address >> 39) & 0x1ff) as u16;
        let pdpt_index = ((address >> 30) & 0x1ff) as u16;
        let pd_index = ((address >> 21) & 0x1ff) as u16;

        reader
            .reader_mut()
            .insert(ROOT, pml4_index, intermediate(PML4, true, true, false));
        reader
            .reader_mut()
            .insert(PML4, pdpt_index, intermediate(PDPT, true, true, false));
        reader
            .reader_mut()
            .insert(PDPT, pd_index, leaf(0x20_0000, true, true, false, true));

        let result = translate(
            physical(ROOT),
            virtual_address(address, false),
            capabilities(),
            state(false, true),
            &mut reader,
        )
        .expect("2 MiB translation should succeed");

        assert_eq!(
            result.physical_address.get(),
            0x20_0000 + (address & PageSize::Size2MiB.alignment_mask())
        );
        assert_eq!(result.page_size, PageSize::Size2MiB);
        assert_eq!(result.leaf_level, PageTableLevel::Pd);
        assert_eq!(result.levels_walked, 3);
    }

    #[test]
    fn translates_a_1g_page() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        let pml4_index = ((address >> 39) & 0x1ff) as u16;
        let pdpt_index = ((address >> 30) & 0x1ff) as u16;

        reader
            .reader_mut()
            .insert(ROOT, pml4_index, intermediate(PML4, true, true, false));
        reader
            .reader_mut()
            .insert(PML4, pdpt_index, leaf(0x4000_0000, true, true, false, true));

        let result = translate(
            physical(ROOT),
            virtual_address(address, false),
            capabilities(),
            state(false, true),
            &mut reader,
        )
        .expect("1 GiB translation should succeed");

        assert_eq!(
            result.physical_address.get(),
            0x4000_0000 + (address & PageSize::Size1GiB.alignment_mask())
        );
        assert_eq!(result.page_size, PageSize::Size1GiB);
        assert_eq!(result.leaf_level, PageTableLevel::Pdpt);
        assert_eq!(result.levels_walked, 2);
    }

    #[test]
    fn ancestor_permissions_restrict_leaf_permissions() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        let pml4_index = ((address >> 39) & 0x1ff) as u16;
        let pdpt_index = ((address >> 30) & 0x1ff) as u16;
        let pd_index = ((address >> 21) & 0x1ff) as u16;
        let pt_index = ((address >> 12) & 0x1ff) as u16;

        reader
            .reader_mut()
            .insert(ROOT, pml4_index, intermediate(PML4, false, true, false));
        reader
            .reader_mut()
            .insert(PML4, pdpt_index, intermediate(PDPT, true, true, false));
        reader
            .reader_mut()
            .insert(PDPT, pd_index, intermediate(PD, true, true, false));
        reader
            .reader_mut()
            .insert(PD, pt_index, leaf(0x8000, true, true, false, false));

        let result = translate(
            physical(ROOT),
            virtual_address(address, false),
            capabilities(),
            state(false, true),
            &mut reader,
        )
        .expect("translation should succeed");

        assert!(!result.permissions.writable);
        assert!(result.permissions.user_accessible);
    }

    #[test]
    fn nx_is_accumulated_from_intermediate_entries() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        let pml4_index = ((address >> 39) & 0x1ff) as u16;
        let pdpt_index = ((address >> 30) & 0x1ff) as u16;
        let pd_index = ((address >> 21) & 0x1ff) as u16;
        let pt_index = ((address >> 12) & 0x1ff) as u16;

        reader
            .reader_mut()
            .insert(ROOT, pml4_index, intermediate(PML4, true, true, true));
        reader
            .reader_mut()
            .insert(PML4, pdpt_index, intermediate(PDPT, true, true, false));
        reader
            .reader_mut()
            .insert(PDPT, pd_index, intermediate(PD, true, true, false));
        reader
            .reader_mut()
            .insert(PD, pt_index, leaf(0x8000, true, true, false, false));

        let result = translate(
            physical(ROOT),
            virtual_address(address, false),
            capabilities(),
            state(false, true),
            &mut reader,
        )
        .expect("translation should succeed");

        assert!(!result.permissions.executable);
    }

    #[test]
    fn rejects_nx_when_nxe_is_disabled() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        four_level_tables(&mut reader, address, leaf(0x8000, true, true, true, false));

        assert_eq!(
            translate(
                physical(ROOT),
                virtual_address(address, false),
                capabilities(),
                state(false, false),
                &mut reader,
            ),
            Err(PageTableWalkError::NoExecuteDisabled {
                level: PageTableLevel::Pt,
            })
        );
    }

    #[test]
    fn rejects_a_non_present_entry() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        let pml4_index = ((address >> 39) & 0x1ff) as u16;
        reader.reader_mut().insert(ROOT, pml4_index, 0);

        assert_eq!(
            translate(
                physical(ROOT),
                virtual_address(address, false),
                capabilities(),
                state(false, true),
                &mut reader,
            ),
            Err(PageTableWalkError::PageNotPresent {
                level: PageTableLevel::Pml4,
                index: pml4_index,
            })
        );
    }

    #[test]
    fn rejects_a_reserved_leaf_entry_bit() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        four_level_tables(
            &mut reader,
            address,
            leaf(0x8000, true, true, false, false) | (1 << 55),
        );

        assert_eq!(
            translate(
                physical(ROOT),
                virtual_address(address, false),
                capabilities(),
                state(false, true),
                &mut reader,
            ),
            Err(PageTableWalkError::InvalidEntry {
                level: PageTableLevel::Pt,
                error: PageTableEntryError::ReservedBitsSet,
            })
        );
    }

    #[test]
    fn rejects_an_unaligned_root_table() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        let unaligned = physical(ROOT + 1);

        assert_eq!(
            translate(
                unaligned,
                virtual_address(address, false),
                capabilities(),
                state(false, true),
                &mut reader,
            ),
            Err(PageTableWalkError::UnalignedRootAddress { address: ROOT + 1 })
        );
    }

    #[test]
    fn rejects_a_root_address_width_mismatch() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        let root = PhysicalAddress::new(ROOT, 36).unwrap();

        assert_eq!(
            translate(
                root,
                virtual_address(address, false),
                capabilities(),
                state(false, true),
                &mut reader,
            ),
            Err(PageTableWalkError::RootAddressWidthMismatch {
                address_bits: 36,
                capabilities_bits: PHYSICAL_BITS,
            })
        );
    }

    #[test]
    fn rejects_a_five_level_address_when_four_level_paging_is_active() {
        let address = 0x0001_0000_0000_0000;
        let mut reader = reader();

        let virtual_address = VirtualAddress::new(address, VirtualAddressWidth::FiveLevel).unwrap();

        assert_eq!(
            translate(
                physical(ROOT),
                virtual_address,
                capabilities(),
                state(false, true),
                &mut reader,
            ),
            Err(PageTableWalkError::InvalidVirtualAddress(
                AddressError::NonCanonicalAddress,
            ))
        );
    }

    #[test]
    fn propagates_a_reader_failure() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        assert_eq!(
            translate(
                physical(ROOT),
                virtual_address(address, false),
                capabilities(),
                state(false, true),
                &mut reader,
            ),
            Err(PageTableWalkError::Read(PageTableReadError::Reader(()),))
        );
    }

    #[test]
    fn four_level_walk_uses_exactly_four_entries() {
        let address = 0x0000_1234_5678_9abc;
        let mut reader = reader();

        four_level_tables(&mut reader, address, leaf(0x8000, true, true, false, false));

        let result = translate(
            physical(ROOT),
            virtual_address(address, false),
            capabilities(),
            state(false, true),
            &mut reader,
        )
        .unwrap();

        assert_eq!(result.levels_walked, 4);
    }

    #[test]
    fn page_table_entry_count_remains_512() {
        assert_eq!(PAGE_TABLE_ENTRY_COUNT, 512);
    }

    #[test]
    fn every_walk_error_has_a_description() {
        let errors: [PageTableWalkError<()>; 7] = [
            PageTableWalkError::PageNotPresent {
                level: PageTableLevel::Pml4,
                index: 0,
            },
            PageTableWalkError::UnalignedRootAddress { address: 0x1001 },
            PageTableWalkError::NoExecuteDisabled {
                level: PageTableLevel::Pt,
            },
            PageTableWalkError::Read(PageTableReadError::Reader(())),
            PageTableWalkError::PhysicalAddressOutOfRange,
            PageTableWalkError::PhysicalAddressOverflow,
            PageTableWalkError::InvalidRootAddress(AddressError::AddressOutOfRange),
        ];

        for error in errors {
            assert!(!error.description().is_empty());
        }
    }
}
