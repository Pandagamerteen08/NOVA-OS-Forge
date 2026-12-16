//! Validation for shared kernel page-table subtrees.
//!
//! Process address spaces copy a few root entries from the kernel tree (the
//! kernel image, the HHDM and the APIC MMIO window). A malformed copied entry
//! could point at an arbitrary physical table, and a leaf reachable with the
//! user bit set at every level would expose kernel memory to ring 3. This
//! module walks a copied subtree through a [`PageTableReader`] and rejects
//! reserved bits, invalid huge-page placements, zero table pointers and any
//! effectively user-accessible leaf before the destination root is trusted.

use crate::address::PhysicalAddress;
use crate::page::PageSize;
use crate::paging::capabilities::PagingCapabilities;
use crate::paging::entry::{PageTableEntry, PageTableEntryError};
use crate::paging::levels::PageTableLevel;
use crate::paging::reader::{PAGE_TABLE_ENTRY_COUNT, PageTableIndex, PageTableReader};

/// Maximum number of child tables one shared subtree validation may visit.
///
/// A real bootloader tree is sparse in the shared root entries. The bound
/// stops a malformed or hostile tree from turning creation into an unbounded
/// walk. Depth is already bounded by the four paging levels; this limit also
/// bounds breadth. One 512 GiB root entry mapped with 2 MiB leaves needs at
/// most 513 tables. The larger budget also accepts a 4 KiB-mapped subtree up
/// to 16 GiB (8192 page tables) without making the walk unbounded.
pub const MAX_SHARED_TABLES: usize = 8192;

/// Hardware user-accessible bit.
const USER_BIT: u64 = 1 << 2;

/// Present bit.
const PRESENT_BIT: u64 = 1;

/// A rejected shared mapping.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SupervisorMappingError<E> {
    /// The root entry is not present.
    MissingEntry,
    /// The underlying reader failed.
    Read(E),
    /// The entry failed architectural validation.
    Entry(PageTableEntryError),
    /// A copied table pointer is zero or otherwise not a valid table frame.
    InvalidTableAddress,
    /// A leaf is effectively accessible from ring 3.
    UserAccessible {
        /// Level that holds the user-accessible leaf.
        level: PageTableLevel,
    },
    /// The bounded traversal limit was reached.
    TableBudgetExceeded,
}

impl<E> SupervisorMappingError<E> {
    /// Returns a short diagnostic suitable for serial output.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::MissingEntry => "a shared root entry is not present",
            Self::Read(_) => "a shared page-table entry could not be read",
            Self::Entry(error) => error.description(),
            Self::InvalidTableAddress => "a shared table pointer is invalid",
            Self::UserAccessible { .. } => "a shared mapping is accessible from ring 3",
            Self::TableBudgetExceeded => "a shared page-table subtree is too large",
        }
    }
}

/// Validates one present shared root entry and its complete subtree.
///
/// `root_level` is the level of the entry itself (normally
/// [`PageTableLevel::Pml4`]). Every present leaf must be supervisor-only in
/// effect: the leaf's user bit is ignored when an ancestor clears the user
/// bit, but any leaf reachable with user permission at every level is
/// rejected. Every present intermediate entry and leaf is also validated
/// against `capabilities` so reserved bits, invalid huge-page placements and
/// table addresses outside the physical width cannot pass.
pub fn validate_supervisor_subtree<R: PageTableReader>(
    root_entry_raw: u64,
    root_level: PageTableLevel,
    capabilities: PagingCapabilities,
    reader: &mut R,
) -> Result<(), SupervisorMappingError<R::Error>> {
    if root_entry_raw & PRESENT_BIT == 0 {
        return Err(SupervisorMappingError::MissingEntry);
    }

    let mut remaining_tables = MAX_SHARED_TABLES;

    validate_entry(
        root_entry_raw,
        root_level,
        true,
        capabilities,
        reader,
        &mut remaining_tables,
    )
}

fn validate_entry<R: PageTableReader>(
    raw: u64,
    level: PageTableLevel,
    ancestor_user: bool,
    capabilities: PagingCapabilities,
    reader: &mut R,
    remaining_tables: &mut usize,
) -> Result<(), SupervisorMappingError<R::Error>> {
    let entry = PageTableEntry::from_raw(raw);

    if !entry.is_present() {
        return Err(SupervisorMappingError::Entry(
            PageTableEntryError::MissingPresentFlag,
        ));
    }

    let effective_user = ancestor_user && (raw & USER_BIT) != 0;

    // `validate_intermediate` below applies the architectural entry contract:
    // bits 52..62 are ignored by hardware in non-leaf entries, while bits
    // above the supported physical width are rejected. Keeping that single
    // contract avoids rejecting entries the rest of the paging code accepts.

    let leaf_page_size = match level {
        PageTableLevel::Pt => Some(PageSize::Size4KiB),
        PageTableLevel::Pd if entry.page_size_bit() => Some(PageSize::Size2MiB),
        PageTableLevel::Pdpt if entry.page_size_bit() => Some(PageSize::Size1GiB),
        _ => None,
    };

    if let Some(page_size) = leaf_page_size {
        entry
            .validate_leaf(page_size, level, capabilities)
            .map_err(SupervisorMappingError::Entry)?;

        if effective_user {
            return Err(SupervisorMappingError::UserAccessible { level });
        }

        return Ok(());
    }

    entry
        .validate_intermediate(level, capabilities)
        .map_err(SupervisorMappingError::Entry)?;

    let child_level = match level {
        PageTableLevel::Pml5 => PageTableLevel::Pml4,
        PageTableLevel::Pml4 => PageTableLevel::Pdpt,
        PageTableLevel::Pdpt => PageTableLevel::Pd,
        PageTableLevel::Pd => PageTableLevel::Pt,
        PageTableLevel::Pt => {
            return Err(SupervisorMappingError::Entry(
                PageTableEntryError::IntermediateEntryAtLeafLevel,
            ));
        }
    };

    let child_address = entry.table_address();

    if child_address == 0 {
        return Err(SupervisorMappingError::InvalidTableAddress);
    }

    let child = PhysicalAddress::new(child_address, capabilities.physical_address_bits)
        .map_err(|_| SupervisorMappingError::InvalidTableAddress)?;

    if *remaining_tables == 0 {
        return Err(SupervisorMappingError::TableBudgetExceeded);
    }
    *remaining_tables -= 1;

    for index in 0..PAGE_TABLE_ENTRY_COUNT {
        let Some(index) = PageTableIndex::new(index as u16) else {
            break;
        };
        let raw = reader
            .read_entry(child, index)
            .map_err(SupervisorMappingError::Read)?;

        if raw & PRESENT_BIT == 0 {
            continue;
        }

        validate_entry(
            raw,
            child_level,
            effective_user,
            capabilities,
            reader,
            remaining_tables,
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeMap;

    const PHYSICAL_BITS: u8 = 40;
    const PRESENT: u64 = 1;
    const WRITABLE: u64 = 1 << 1;
    const USER: u64 = 1 << 2;
    const PAGE_SIZE: u64 = 1 << 7;

    struct MapReader {
        tables: BTreeMap<u64, [u64; PAGE_TABLE_ENTRY_COUNT]>,
    }

    impl PageTableReader for MapReader {
        type Error = ();

        fn read_entry(
            &mut self,
            table: PhysicalAddress,
            index: PageTableIndex,
        ) -> Result<u64, Self::Error> {
            Ok(self
                .tables
                .get(&table.get())
                .map(|entries| entries[index.get()])
                .unwrap_or(0))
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

    fn reader_with_table(table: u64, index: usize, raw: u64) -> MapReader {
        let mut tables = BTreeMap::new();
        let mut entries = [0u64; PAGE_TABLE_ENTRY_COUNT];
        entries[index] = raw;
        tables.insert(table, entries);
        MapReader { tables }
    }

    fn root_entry(table: u64, flags: u64) -> u64 {
        table | PRESENT | flags
    }

    fn validate_with(
        root_entry: u64,
        table: u64,
        entry_index: usize,
        entry: u64,
    ) -> Result<(), SupervisorMappingError<()>> {
        let mut reader = reader_with_table(table, entry_index, entry);
        validate_supervisor_subtree(
            root_entry,
            PageTableLevel::Pml4,
            capabilities(),
            &mut reader,
        )
    }

    #[test]
    fn accepts_a_supervisor_only_huge_leaf() {
        let result = validate_with(
            root_entry(0x1000, 0),
            0x1000,
            0,
            0x4000_0000 | PRESENT | PAGE_SIZE,
        );
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn rejects_a_user_accessible_leaf_reachable_from_user_ancestors() {
        let result = validate_with(
            root_entry(0x1000, USER),
            0x1000,
            0,
            0x4000_0000 | PRESENT | PAGE_SIZE | USER | WRITABLE,
        );

        assert_eq!(
            result,
            Err(SupervisorMappingError::UserAccessible {
                level: PageTableLevel::Pdpt
            })
        );
    }

    #[test]
    fn accepts_user_intermediate_flags_when_the_leaf_is_supervisor_only() {
        let result = validate_with(
            root_entry(0x1000, USER),
            0x1000,
            0,
            0x4000_0000 | PRESENT | PAGE_SIZE,
        );

        assert_eq!(result, Ok(()));
    }

    #[test]
    fn rejects_missing_and_out_of_width_root_entries() {
        assert_eq!(
            validate_with(0, 0x1000, 0, 0),
            Err(SupervisorMappingError::MissingEntry)
        );

        // Bit 40 is above the 40-bit physical width used by this test.
        let out_of_width = root_entry(0x1000, 0) | (1u64 << 40);
        assert_eq!(
            validate_with(out_of_width, 0x1000, 0, 0),
            Err(SupervisorMappingError::Entry(
                PageTableEntryError::PhysicalAddressOutOfRange
            ))
        );

        let page_size_in_pml4 = root_entry(0x1000, 0) | PAGE_SIZE;
        assert_eq!(
            validate_with(page_size_in_pml4, 0x1000, 0, 0),
            Err(SupervisorMappingError::Entry(
                PageTableEntryError::ReservedPageSizeBit
            ))
        );
    }

    #[test]
    fn accepts_hardware_ignored_intermediate_bits() {
        // The entry contract treats bits 52..62 as ignored in non-leaf
        // entries. Validation must agree with `validate_intermediate`.
        let entry = root_entry(0x1000, 0) | (1u64 << 52);
        assert_eq!(validate_with(entry, 0x1000, 0, 0), Ok(()));
    }

    #[test]
    fn accepts_a_large_sparse_shared_subtree() {
        // Build 1 PDPT + 2 PD + 1024 PT tables: 1027 child tables, more
        // than the old 1024-table budget.
        let pdpt_table = 0x10_0000u64;
        let pd_tables = [0x20_0000u64, 0x30_0000u64];
        let first_pt = 0x40_0000u64;
        let mut tables = BTreeMap::new();

        let mut pdpt = [0u64; PAGE_TABLE_ENTRY_COUNT];
        for (pd_index, pd_table) in pd_tables.iter().enumerate() {
            pdpt[pd_index] = *pd_table | PRESENT | WRITABLE;

            let mut pd = [0u64; PAGE_TABLE_ENTRY_COUNT];
            for (pt_index, entry) in pd.iter_mut().enumerate() {
                let pt_table =
                    first_pt + ((pd_index * PAGE_TABLE_ENTRY_COUNT + pt_index) as u64) * 0x1000;
                *entry = pt_table | PRESENT | WRITABLE;
                tables.insert(pt_table, [0u64; PAGE_TABLE_ENTRY_COUNT]);
            }
            tables.insert(*pd_table, pd);
        }
        tables.insert(pdpt_table, pdpt);

        let mut reader = MapReader { tables };
        let result = validate_supervisor_subtree(
            pdpt_table | PRESENT | WRITABLE,
            PageTableLevel::Pml4,
            capabilities(),
            &mut reader,
        );

        assert_eq!(result, Ok(()));
    }

    #[test]
    fn rejects_zero_child_table_address() {
        assert_eq!(
            validate_with(PRESENT, 0x1000, 0, 0),
            Err(SupervisorMappingError::InvalidTableAddress)
        );
    }

    #[test]
    fn rejects_user_leaf_in_a_three_level_subtree() {
        let mut tables = BTreeMap::new();
        let mut root_table = [0u64; PAGE_TABLE_ENTRY_COUNT];
        let mut pdpt_table = [0u64; PAGE_TABLE_ENTRY_COUNT];
        let mut pd_table = [0u64; PAGE_TABLE_ENTRY_COUNT];
        let mut pt_table = [0u64; PAGE_TABLE_ENTRY_COUNT];

        root_table[0] = 0x1000 | PRESENT | USER;
        pdpt_table[0] = 0x2000 | PRESENT | USER | WRITABLE;
        pd_table[0] = 0x3000 | PRESENT | USER | WRITABLE;
        pt_table[0] = 0x4000 | PRESENT | USER | WRITABLE;

        tables.insert(0x1000, pdpt_table);
        tables.insert(0x2000, pd_table);
        tables.insert(0x3000, pt_table);
        tables.insert(0x4000, [0u64; PAGE_TABLE_ENTRY_COUNT]);

        let mut reader = MapReader { tables };
        let result = validate_supervisor_subtree(
            root_table[0],
            PageTableLevel::Pml4,
            capabilities(),
            &mut reader,
        );

        assert_eq!(
            result,
            Err(SupervisorMappingError::UserAccessible {
                level: PageTableLevel::Pt
            })
        );
    }
}
