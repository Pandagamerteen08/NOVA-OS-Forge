//! Writable, owned page tables.
//!
//! The module owns a root table and builds mapping entries through a
//! [`PageTableStore`]. It never accesses physical memory itself: a host test
//! supplies an in-memory store, and the kernel supplies an HHDM-backed store.
//!
//! Every entry is built with [`PageTableEntry::new_intermediate`] or
//! [`PageTableEntry::new_leaf`], so the K3.1 and K3.2 encoding rules apply.
//! A partially built mapping is rolled back: newly created tables are released
//! and their parent entries are cleared.
//!
//! The table owns no virtual address space until its root is loaded into CR3.
//! Loading is the caller's responsibility.

use crate::address::{AddressError, PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use crate::page::PageSize;
use crate::paging::capabilities::PagingCapabilities;
use crate::paging::entry::{PageTableEntry, PageTableEntryError};
use crate::paging::flags::{PageCacheMode, PageFlagError, PageFlags, PagePermissions};
use crate::paging::levels::{PageTableLevel, PagingLevels};
use crate::paging::reader::{PAGE_TABLE_ENTRY_COUNT, PageTableIndex, PageTableReader};

/// Size of one page-table page in bytes.
const TABLE_BYTES: u64 = 4096;

/// Hardware writable bit.
const WRITABLE_BIT: u64 = 1 << 1;

/// Hardware user-accessible bit.
const USER_BIT: u64 = 1 << 2;

/// Hardware no-execute bit.
const NX_BIT: u64 = 1 << 63;

/// Returns the virtual-address index for one table level.
const fn index_at(virtual_address: VirtualAddress, level: PageTableLevel) -> u16 {
    ((virtual_address.get() >> level.index_shift()) & 0x1ff) as u16
}

/// Returns the next level toward the mapped page.
const fn next_level(level: PageTableLevel) -> Option<PageTableLevel> {
    match level {
        PageTableLevel::Pml5 => Some(PageTableLevel::Pml4),
        PageTableLevel::Pml4 => Some(PageTableLevel::Pdpt),
        PageTableLevel::Pdpt => Some(PageTableLevel::Pd),
        PageTableLevel::Pd => Some(PageTableLevel::Pt),
        PageTableLevel::Pt => None,
    }
}

/// Returns the level above `level`.
const fn previous_level(level: PageTableLevel) -> Option<PageTableLevel> {
    match level {
        PageTableLevel::Pml5 => None,
        PageTableLevel::Pml4 => Some(PageTableLevel::Pml5),
        PageTableLevel::Pdpt => Some(PageTableLevel::Pml4),
        PageTableLevel::Pd => Some(PageTableLevel::Pdpt),
        PageTableLevel::Pt => Some(PageTableLevel::Pd),
    }
}

/// Returns the leaf level that holds a page of this size.
const fn level_for_page_size(page_size: PageSize) -> Option<PageTableLevel> {
    match page_size {
        PageSize::Size4KiB => Some(PageTableLevel::Pt),
        PageSize::Size2MiB => Some(PageTableLevel::Pd),
        PageSize::Size1GiB => Some(PageTableLevel::Pdpt),
    }
}

/// Provides zeroed page-table pages and raw entry access.
///
/// `allocate_table` must return a zeroed 4 KiB page that the caller owns until
/// `release_table` is called. The store is the only component that touches
/// page-table memory.
pub trait PageTableStore {
    /// Failure reported by the store.
    type Error;

    /// Reads one raw entry.
    fn read_entry(
        &mut self,
        table: PhysicalAddress,
        index: PageTableIndex,
    ) -> Result<u64, Self::Error>;

    /// Writes one raw entry.
    fn write_entry(
        &mut self,
        table: PhysicalAddress,
        index: PageTableIndex,
        value: u64,
    ) -> Result<(), Self::Error>;

    /// Allocates one zeroed page-table page.
    fn allocate_table(&mut self) -> Result<PhysicalAddress, Self::Error>;

    /// Releases one page-table page previously returned by `allocate_table`.
    fn release_table(&mut self, table: PhysicalAddress) -> Result<(), Self::Error>;
}

/// Lets an owned store be read through the read-only walker abstraction.
impl<S: PageTableStore> PageTableReader for &mut S {
    type Error = S::Error;

    fn read_entry(
        &mut self,
        table: PhysicalAddress,
        index: PageTableIndex,
    ) -> Result<u64, Self::Error> {
        PageTableStore::read_entry(*self, table, index)
    }
}

/// A mapping removed by [`OwnedPageTable::unmap`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnmappedPage {
    /// Physical base address of the removed mapping.
    pub physical_address: PhysicalAddress,
    /// Size of the removed page.
    pub page_size: PageSize,
    /// Level that held the leaf entry.
    pub level: PageTableLevel,
}

/// A mapping changed by [`OwnedPageTable::protect`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProtectedPage {
    /// Physical base address of the mapping.
    pub physical_address: PhysicalAddress,
    /// Size of the page.
    pub page_size: PageSize,
    /// Level that holds the leaf entry.
    pub level: PageTableLevel,
}

/// Errors returned by owned page-table operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageTableError<E> {
    /// The store failed.
    Store(E),
    /// An adopted root cannot be destroyed.
    AdoptedTable,
    /// The CPU does not report a usable physical address width.
    InvalidPhysicalAddressWidth,
    /// The root address is invalid for the reported width.
    InvalidRootAddress(AddressError),
    /// A table address is invalid for the reported width.
    InvalidTableAddress(AddressError),
    /// A physical address does not match the reported width.
    PhysicalAddressWidthMismatch {
        /// Width reported by the CPU.
        expected: u8,
        /// Width attached to the supplied address.
        found: u8,
    },
    /// The physical address is invalid for the reported width.
    InvalidPhysicalAddress(AddressError),
    /// The virtual address is invalid for the active paging mode.
    InvalidVirtualAddress(AddressError),
    /// The page size cannot be a leaf at any level.
    UnsupportedPageSize,
    /// The physical address is not aligned to the page size.
    MisalignedPhysicalAddress {
        /// The rejected address.
        address: u64,
    },
    /// The virtual address is not aligned to the page size.
    MisalignedVirtualAddress {
        /// The rejected address.
        address: u64,
    },
    /// A table page is not 4 KiB aligned or does not fit the width.
    MisalignedTableAddress {
        /// The rejected address.
        address: u64,
    },
    /// An entry failed architectural validation.
    Entry(PageTableEntryError),
    /// A permission cannot be represented by the CPU.
    Permission(PageFlagError),
    /// An index is not below 512.
    IndexOutOfRange {
        /// The rejected index.
        index: u16,
    },
    /// The address is already mapped.
    AlreadyMapped {
        /// Level that holds the existing entry.
        level: PageTableLevel,
    },
    /// The address is not mapped.
    NotMapped {
        /// Level where the walk stopped.
        level: PageTableLevel,
    },
    /// A large-page leaf is in the path of a smaller mapping.
    HugePageInPath {
        /// Level that holds the large leaf.
        level: PageTableLevel,
    },
    /// The table path is deeper than the paging hierarchy.
    TableDepthExceeded,
}

impl<E> PageTableError<E> {
    /// Returns a short diagnostic suitable for serial output.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::Store(_) => "the page-table store failed",
            Self::AdoptedTable => "an adopted page table cannot be destroyed",
            Self::InvalidPhysicalAddressWidth => {
                "the CPU reports an unusable physical address width"
            }
            Self::InvalidRootAddress(_) => "the root table address is invalid",
            Self::InvalidTableAddress(_) => "a page-table address is invalid",
            Self::PhysicalAddressWidthMismatch { .. } => {
                "the physical address width does not match the CPU"
            }
            Self::InvalidPhysicalAddress(_) => "the physical address is invalid",
            Self::InvalidVirtualAddress(_) => "the virtual address is not canonical",
            Self::UnsupportedPageSize => "the page size is not supported",
            Self::MisalignedPhysicalAddress { .. } => {
                "the physical address is not aligned to the page size"
            }
            Self::MisalignedVirtualAddress { .. } => {
                "the virtual address is not aligned to the page size"
            }
            Self::MisalignedTableAddress { .. } => {
                "a page-table page is not aligned or is out of range"
            }
            Self::Entry(_) => "a page-table entry is invalid",
            Self::Permission(_) => "the permission cannot be represented",
            Self::IndexOutOfRange { .. } => "the page-table index is out of range",
            Self::AlreadyMapped { .. } => "the address is already mapped",
            Self::NotMapped { .. } => "the address is not mapped",
            Self::HugePageInPath { .. } => "a large-page leaf is in the path of a smaller mapping",
            Self::TableDepthExceeded => "the table path is deeper than the paging hierarchy",
        }
    }
}

/// One page table that NOVA owns.
///
/// The table starts empty. It owns every table page that it allocates and
/// releases them on [`OwnedPageTable::destroy`]. It does not own the mapped
/// data pages.
pub struct OwnedPageTable<S> {
    store: S,
    root: PhysicalAddress,
    capabilities: PagingCapabilities,
    levels: PagingLevels,
    owns_root: bool,
}

/// One created intermediate table, kept for rollback.
#[derive(Clone, Copy)]
struct CreatedTable {
    parent: PhysicalAddress,
    index: u16,
    child: PhysicalAddress,
}

/// One step of a walk toward a leaf.
#[derive(Clone, Copy)]
struct PathStep {
    parent: PhysicalAddress,
    index: u16,
    child: PhysicalAddress,
}

/// Number of tables and leaves copied by a subtree clone.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CloneSummary {
    /// Destination tables allocated for the clone.
    pub tables: usize,
    /// Leaf entries copied unchanged.
    pub leaves: usize,
}

/// Errors returned by a subtree clone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloneError<S, R> {
    /// The destination table rejected the operation.
    Destination(PageTableError<S>),
    /// The source reader failed.
    Source(R),
}

impl<S, R> CloneError<S, R> {
    /// Returns a short diagnostic suitable for serial output.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::Destination(error) => error.description(),
            Self::Source(_) => "the source page-table read failed",
        }
    }
}

impl<S: PageTableStore> OwnedPageTable<S> {
    /// Creates an empty table with a new, zeroed root page.
    pub fn create(
        store: S,
        capabilities: PagingCapabilities,
        levels: PagingLevels,
    ) -> Result<Self, PageTableError<S::Error>> {
        if !capabilities.has_valid_physical_address_width() {
            return Err(PageTableError::InvalidPhysicalAddressWidth);
        }

        let mut store = store;
        let allocated = store.allocate_table().map_err(PageTableError::Store)?;

        let root = match PhysicalAddress::new(allocated.get(), capabilities.physical_address_bits) {
            Ok(root) => root,
            Err(error) => {
                let _ = store.release_table(allocated);
                return Err(PageTableError::InvalidRootAddress(error));
            }
        };

        if !root.is_aligned(TABLE_BYTES) {
            let _ = store.release_table(allocated);
            return Err(PageTableError::MisalignedTableAddress {
                address: root.get(),
            });
        }

        let mut table = Self {
            store,
            root,
            capabilities,
            levels,
            owns_root: true,
        };

        if let Err(error) = table.clear(table.root) {
            let _ = table.store.release_table(table.root);
            return Err(error);
        }

        Ok(table)
    }

    /// Adopts an existing, zeroed root that is already active or owned.
    ///
    /// The store must be able to read the root, which proves that it owns the
    /// page. The root is not cleared and its existing mappings are kept. The
    /// returned table cannot be destroyed: the root belongs to its existing
    /// address space.
    pub fn adopt(
        mut store: S,
        capabilities: PagingCapabilities,
        levels: PagingLevels,
        root: PhysicalAddress,
    ) -> Result<Self, PageTableError<S::Error>> {
        if !capabilities.has_valid_physical_address_width() {
            return Err(PageTableError::InvalidPhysicalAddressWidth);
        }

        if root.address_bits() != capabilities.physical_address_bits {
            return Err(PageTableError::PhysicalAddressWidthMismatch {
                expected: capabilities.physical_address_bits,
                found: root.address_bits(),
            });
        }

        if !root.is_aligned(TABLE_BYTES) {
            return Err(PageTableError::MisalignedTableAddress {
                address: root.get(),
            });
        }

        // A read proves that the store owns and can access the root.
        let index = PageTableIndex::new(0).ok_or(PageTableError::IndexOutOfRange { index: 0 })?;
        store
            .read_entry(root, index)
            .map_err(PageTableError::Store)?;

        Ok(Self {
            store,
            root,
            capabilities,
            levels,
            owns_root: false,
        })
    }

    /// Returns the physical address of the root table.
    pub const fn root(&self) -> PhysicalAddress {
        self.root
    }

    /// Returns the active paging levels of this table.
    pub const fn levels(&self) -> PagingLevels {
        self.levels
    }

    /// Returns the store for read-only checks.
    pub fn store(&self) -> &S {
        &self.store
    }

    /// Returns the store for translation checks.
    pub fn store_mut(&mut self) -> &mut S {
        &mut self.store
    }

    /// Creates a mapping for one page.
    pub fn map(
        &mut self,
        virtual_address: VirtualAddress,
        physical_address: PhysicalAddress,
        page_size: PageSize,
        permissions: PagePermissions,
    ) -> Result<(), PageTableError<S::Error>> {
        self.map_with_cache_mode(
            virtual_address,
            physical_address,
            page_size,
            permissions,
            PageCacheMode::WriteBack,
        )
    }

    /// Creates a mapping for one page with an explicit cache mode.
    ///
    /// A caller that selects [`PageCacheMode::Uncacheable`] must program the
    /// PAT entry that the mapping uses before it accesses the page.
    pub fn map_with_cache_mode(
        &mut self,
        virtual_address: VirtualAddress,
        physical_address: PhysicalAddress,
        page_size: PageSize,
        permissions: PagePermissions,
        cache_mode: PageCacheMode,
    ) -> Result<(), PageTableError<S::Error>> {
        let mut created: [Option<CreatedTable>; 4] = [None; 4];

        let result = self.map_inner(
            virtual_address,
            physical_address,
            page_size,
            permissions,
            cache_mode,
            &mut created,
        );

        if result.is_err() {
            self.rollback(&created);
        }

        result
    }

    /// Copies one present root entry from a source page table.
    ///
    /// The destination must have the same number of levels as the source.
    /// Leaf entries are copied unchanged, so caching, global, accessed and
    /// no-execute bits survive. Intermediate tables are new NOVA-owned pages
    /// with NOVA's standard intermediate flags; PWT and PCD on intermediate
    /// source entries are not copied.
    ///
    /// The source is not modified. On failure, every destination table that
    /// this call created is detached and released.
    pub fn clone_root_entry<R: PageTableReader>(
        &mut self,
        source_root: PhysicalAddress,
        root_index: u16,
        source: &mut R,
    ) -> Result<CloneSummary, CloneError<S::Error, R::Error>> {
        let root_level = self.levels.root();

        let Some(index) = PageTableIndex::new(root_index) else {
            return Err(CloneError::Destination(PageTableError::IndexOutOfRange {
                index: root_index,
            }));
        };

        let raw = source
            .read_entry(source_root, index)
            .map_err(CloneError::Source)?;
        let entry = PageTableEntry::from_raw(raw);

        if !entry.is_present() {
            return Err(CloneError::Destination(PageTableError::NotMapped {
                level: root_level,
            }));
        }

        entry
            .validate_intermediate(root_level, self.capabilities)
            .map_err(|error| CloneError::Destination(PageTableError::Entry(error)))?;

        let source_child = PhysicalAddress::new(
            entry.table_address(),
            self.capabilities.physical_address_bits,
        )
        .map_err(|error| CloneError::Destination(PageTableError::InvalidTableAddress(error)))?;

        if PageTableEntry::from_raw(
            self.read(self.root, root_index)
                .map_err(CloneError::Destination)?,
        )
        .is_present()
        {
            return Err(CloneError::Destination(PageTableError::AlreadyMapped {
                level: root_level,
            }));
        }

        let child_level = next_level(root_level)
            .ok_or(CloneError::Destination(PageTableError::TableDepthExceeded))?;

        match self.clone_source_table(source_child, self.root, root_index, child_level, source) {
            Ok(summary) => Ok(summary),
            Err(error) => {
                self.rollback_clone(root_index);
                Err(error)
            }
        }
    }

    /// Replaces the physical address of an existing 4 KiB leaf.
    ///
    /// Permissions and cache mode are applied exactly. The accessed and dirty
    /// bits are preserved. The caller must invalidate the TLB entry for the
    /// page after the change when this table is active.
    pub fn remap_4k(
        &mut self,
        virtual_address: VirtualAddress,
        physical_address: PhysicalAddress,
        permissions: PagePermissions,
        cache_mode: PageCacheMode,
    ) -> Result<ProtectedPage, PageTableError<S::Error>> {
        let virtual_address = self.validate_virtual(virtual_address)?;

        if physical_address.address_bits() != self.capabilities.physical_address_bits {
            return Err(PageTableError::PhysicalAddressWidthMismatch {
                expected: self.capabilities.physical_address_bits,
                found: physical_address.address_bits(),
            });
        }

        if !physical_address.get().is_multiple_of(TABLE_BYTES) {
            return Err(PageTableError::MisalignedPhysicalAddress {
                address: physical_address.get(),
            });
        }

        if !virtual_address.get().is_multiple_of(TABLE_BYTES) {
            return Err(PageTableError::MisalignedVirtualAddress {
                address: virtual_address.get(),
            });
        }

        let flags = permissions
            .to_flags(self.capabilities.nx_supported)
            .map_err(PageTableError::Permission)?
            .union(cache_mode.to_flags());

        let mut table = self.root;
        let mut level = self.levels.root();

        loop {
            let index = index_at(virtual_address, level);
            let raw = self.read(table, index)?;
            let entry = PageTableEntry::from_raw(raw);

            if !entry.is_present() {
                return Err(PageTableError::NotMapped { level });
            }

            if level == PageTableLevel::Pt {
                entry
                    .validate_leaf(PageSize::Size4KiB, level, self.capabilities)
                    .map_err(PageTableError::Entry)?;

                let preserved = PageFlags::from_bits_retain(
                    entry.raw() & (PageFlags::ACCESSED.bits() | PageFlags::DIRTY.bits()),
                );
                let updated = PageTableEntry::new_leaf(
                    physical_address.get(),
                    flags.union(preserved),
                    PageSize::Size4KiB,
                    level,
                    self.capabilities,
                )
                .map_err(PageTableError::Entry)?;

                self.write(table, index, updated.raw())?;

                return Ok(ProtectedPage {
                    physical_address,
                    page_size: PageSize::Size4KiB,
                    level,
                });
            }

            if entry.page_size_bit() {
                return Err(PageTableError::HugePageInPath { level });
            }

            entry
                .validate_intermediate(level, self.capabilities)
                .map_err(PageTableError::Entry)?;

            table = self.table_address(entry.table_address())?;
            level = next_level(level).ok_or(PageTableError::TableDepthExceeded)?;
        }
    }

    /// Removes the mapping at a virtual address.
    ///
    /// Empty intermediate tables are released. The caller must flush the TLB
    /// for the removed range before the old translation may be reused.
    pub fn unmap(
        &mut self,
        virtual_address: VirtualAddress,
    ) -> Result<UnmappedPage, PageTableError<S::Error>> {
        let virtual_address = self.validate_virtual(virtual_address)?;

        let mut path: [Option<PathStep>; 4] = [None; 4];
        let mut depth = 0usize;
        let mut table = self.root;
        let mut level = self.levels.root();

        loop {
            let index = index_at(virtual_address, level);
            let raw = self.read(table, index)?;
            let entry = PageTableEntry::from_raw(raw);

            if !entry.is_present() {
                return Err(PageTableError::NotMapped { level });
            }

            let page_size = match level {
                PageTableLevel::Pdpt if entry.page_size_bit() => Some(PageSize::Size1GiB),
                PageTableLevel::Pd if entry.page_size_bit() => Some(PageSize::Size2MiB),
                PageTableLevel::Pt => Some(PageSize::Size4KiB),
                _ => None,
            };

            if let Some(page_size) = page_size {
                let physical_address = PhysicalAddress::new(
                    entry.physical_address(page_size),
                    self.capabilities.physical_address_bits,
                )
                .map_err(PageTableError::InvalidPhysicalAddress)?;

                self.write(table, index, 0)?;
                self.release_empty_tables(&path, depth)?;

                return Ok(UnmappedPage {
                    physical_address,
                    page_size,
                    level,
                });
            }

            entry
                .validate_intermediate(level, self.capabilities)
                .map_err(PageTableError::Entry)?;

            let child = self.table_address(entry.table_address())?;

            path[depth] = Some(PathStep {
                parent: table,
                index,
                child,
            });
            depth += 1;

            table = child;
            level = next_level(level).ok_or(PageTableError::TableDepthExceeded)?;
        }
    }

    /// Replaces the permissions of an existing leaf.
    ///
    /// The requested permissions are applied exactly. Bits that are not
    /// permissions, such as the accessed, dirty and PAT bits, are preserved. A
    /// non-executable request on a CPU without NX is rejected.
    ///
    /// The caller must invalidate the TLB entry for the page after the change
    /// when this table is active. The table cannot do it itself because it may
    /// be inactive.
    pub fn protect(
        &mut self,
        virtual_address: VirtualAddress,
        permissions: PagePermissions,
    ) -> Result<ProtectedPage, PageTableError<S::Error>> {
        if !permissions.executable && !self.capabilities.nx_supported {
            return Err(PageTableError::Permission(
                PageFlagError::NoExecuteUnsupported,
            ));
        }

        let virtual_address = self.validate_virtual(virtual_address)?;

        let mut table = self.root;
        let mut level = self.levels.root();

        loop {
            let index = index_at(virtual_address, level);
            let raw = self.read(table, index)?;
            let entry = PageTableEntry::from_raw(raw);

            if !entry.is_present() {
                return Err(PageTableError::NotMapped { level });
            }

            let page_size = match level {
                PageTableLevel::Pdpt if entry.page_size_bit() => Some(PageSize::Size1GiB),
                PageTableLevel::Pd if entry.page_size_bit() => Some(PageSize::Size2MiB),
                PageTableLevel::Pt => Some(PageSize::Size4KiB),
                _ => None,
            };

            if let Some(page_size) = page_size {
                let mut updated = entry.raw() & !(WRITABLE_BIT | USER_BIT | NX_BIT);

                if permissions.writable {
                    updated |= WRITABLE_BIT;
                }

                if permissions.user_accessible {
                    updated |= USER_BIT;
                }

                if !permissions.executable {
                    updated |= NX_BIT;
                }

                let updated_entry = PageTableEntry::from_raw(updated);

                updated_entry
                    .validate_leaf(page_size, level, self.capabilities)
                    .map_err(PageTableError::Entry)?;

                let physical_address = PhysicalAddress::new(
                    updated_entry.physical_address(page_size),
                    self.capabilities.physical_address_bits,
                )
                .map_err(PageTableError::InvalidPhysicalAddress)?;

                self.write(table, index, updated)?;

                return Ok(ProtectedPage {
                    physical_address,
                    page_size,
                    level,
                });
            }

            entry
                .validate_intermediate(level, self.capabilities)
                .map_err(PageTableError::Entry)?;

            table = self.table_address(entry.table_address())?;
            level = next_level(level).ok_or(PageTableError::TableDepthExceeded)?;
        }
    }

    /// Releases every table page that this table owns and returns the store.
    ///
    /// The caller must ensure that this tree is not loaded in CR3 and that no
    /// other component still uses it. This type cannot detect an active root
    /// or a borrowed subtree. Destroying an active tree corrupts execution.
    pub fn destroy(mut self) -> Result<S, PageTableError<S::Error>> {
        if !self.owns_root {
            return Err(PageTableError::AdoptedTable);
        }

        let root = self.root;

        self.release_tree(root, self.levels.root())?;
        self.store
            .release_table(root)
            .map_err(PageTableError::Store)?;

        Ok(self.store)
    }

    /// Creates the mapping and records every created table for rollback.
    fn map_inner(
        &mut self,
        virtual_address: VirtualAddress,
        physical_address: PhysicalAddress,
        page_size: PageSize,
        permissions: PagePermissions,
        cache_mode: PageCacheMode,
        created: &mut [Option<CreatedTable>; 4],
    ) -> Result<(), PageTableError<S::Error>> {
        let virtual_address = self.validate_virtual(virtual_address)?;

        if physical_address.address_bits() != self.capabilities.physical_address_bits {
            return Err(PageTableError::PhysicalAddressWidthMismatch {
                expected: self.capabilities.physical_address_bits,
                found: physical_address.address_bits(),
            });
        }

        if !page_size.is_aligned(physical_address.get()) {
            return Err(PageTableError::MisalignedPhysicalAddress {
                address: physical_address.get(),
            });
        }

        if !page_size.is_aligned(virtual_address.get()) {
            return Err(PageTableError::MisalignedVirtualAddress {
                address: virtual_address.get(),
            });
        }

        if page_size == PageSize::Size2MiB && !self.capabilities.page_2m_supported {
            return Err(PageTableError::Entry(
                PageTableEntryError::UnsupportedPageSize,
            ));
        }

        if page_size == PageSize::Size1GiB && !self.capabilities.page_1g_supported {
            return Err(PageTableError::Entry(
                PageTableEntryError::UnsupportedPageSize,
            ));
        }

        let flags = permissions
            .to_flags(self.capabilities.nx_supported)
            .map_err(PageTableError::Permission)?
            .union(cache_mode.to_flags());

        let leaf_level =
            level_for_page_size(page_size).ok_or(PageTableError::UnsupportedPageSize)?;

        let mut table = self.root;
        let mut level = self.levels.root();

        while level != leaf_level {
            let index = index_at(virtual_address, level);
            let raw = self.read(table, index)?;
            let entry = PageTableEntry::from_raw(raw);

            let next = if entry.is_present() {
                if entry.page_size_bit()
                    && matches!(level, PageTableLevel::Pdpt | PageTableLevel::Pd)
                {
                    return Err(PageTableError::HugePageInPath { level });
                }

                entry
                    .validate_intermediate(level, self.capabilities)
                    .map_err(PageTableError::Entry)?;

                self.table_address(entry.table_address())?
            } else {
                self.allocate_child(table, index, level, created)?
            };

            table = next;
            level = next_level(level).ok_or(PageTableError::UnsupportedPageSize)?;
        }

        let index = index_at(virtual_address, level);

        if PageTableEntry::from_raw(self.read(table, index)?).is_present() {
            return Err(PageTableError::AlreadyMapped { level });
        }

        let leaf = PageTableEntry::new_leaf(
            physical_address.get(),
            flags,
            page_size,
            level,
            self.capabilities,
        )
        .map_err(PageTableError::Entry)?;

        self.write(table, index, leaf.raw())
    }

    /// Copies every present entry of a source table into a new owned table.
    ///
    /// The destination table and its parent entry are created first. Leaves
    /// are copied raw; intermediate entries are rebuilt and followed.
    fn clone_source_table<R: PageTableReader>(
        &mut self,
        source_table: PhysicalAddress,
        destination_parent: PhysicalAddress,
        destination_index: u16,
        child_level: PageTableLevel,
        source: &mut R,
    ) -> Result<CloneSummary, CloneError<S::Error, R::Error>> {
        let parent_level = previous_level(child_level)
            .ok_or(CloneError::Destination(PageTableError::TableDepthExceeded))?;

        let destination_table = self
            .allocate_clone_child(destination_parent, destination_index, parent_level)
            .map_err(CloneError::Destination)?;

        let mut summary = CloneSummary {
            tables: 1,
            leaves: 0,
        };

        for index in 0..PAGE_TABLE_ENTRY_COUNT {
            let index = index as u16;
            let entry_index = PageTableIndex::new(index).ok_or(CloneError::Destination(
                PageTableError::IndexOutOfRange { index },
            ))?;

            let raw = source
                .read_entry(source_table, entry_index)
                .map_err(CloneError::Source)?;
            let entry = PageTableEntry::from_raw(raw);

            if !entry.is_present() {
                continue;
            }

            let leaf = child_level == PageTableLevel::Pt
                || (matches!(child_level, PageTableLevel::Pdpt | PageTableLevel::Pd)
                    && entry.page_size_bit());

            if leaf {
                let page_size = match (child_level, entry.page_size_bit()) {
                    (PageTableLevel::Pt, _) => PageSize::Size4KiB,
                    (PageTableLevel::Pd, true) => PageSize::Size2MiB,
                    (PageTableLevel::Pdpt, true) => PageSize::Size1GiB,
                    _ => {
                        return Err(CloneError::Destination(PageTableError::Entry(
                            PageTableEntryError::InvalidPageTableLevel,
                        )));
                    }
                };

                entry
                    .validate_leaf(page_size, child_level, self.capabilities)
                    .map_err(|error| CloneError::Destination(PageTableError::Entry(error)))?;

                self.write(destination_table, index, raw)
                    .map_err(CloneError::Destination)?;
                summary.leaves += 1;
                continue;
            }

            entry
                .validate_intermediate(child_level, self.capabilities)
                .map_err(|error| CloneError::Destination(PageTableError::Entry(error)))?;

            let source_child = PhysicalAddress::new(
                entry.table_address(),
                self.capabilities.physical_address_bits,
            )
            .map_err(|error| CloneError::Destination(PageTableError::InvalidTableAddress(error)))?;

            let child_level_next = next_level(child_level)
                .ok_or(CloneError::Destination(PageTableError::TableDepthExceeded))?;

            let child_summary = self.clone_source_table(
                source_child,
                destination_table,
                index,
                child_level_next,
                source,
            )?;

            summary.tables += child_summary.tables;
            summary.leaves += child_summary.leaves;
        }

        Ok(summary)
    }

    /// Allocates one clone table and links it to its parent.
    ///
    /// Unlike the map path, the clone does not keep a per-table rollback list.
    /// A failed clone is removed from its root entry in one step, so the list
    /// would grow with the subtree for no benefit.
    fn allocate_clone_child(
        &mut self,
        parent: PhysicalAddress,
        index: u16,
        level: PageTableLevel,
    ) -> Result<PhysicalAddress, PageTableError<S::Error>> {
        let allocated = self.store.allocate_table().map_err(PageTableError::Store)?;

        let child =
            match PhysicalAddress::new(allocated.get(), self.capabilities.physical_address_bits) {
                Ok(child) if child.is_aligned(TABLE_BYTES) => child,

                _ => {
                    let _ = self.store.release_table(allocated);
                    return Err(PageTableError::MisalignedTableAddress {
                        address: allocated.get(),
                    });
                }
            };

        let flags = PageFlags::PRESENT | PageFlags::WRITABLE | PageFlags::USER;

        let entry =
            match PageTableEntry::new_intermediate(child.get(), flags, level, self.capabilities) {
                Ok(entry) => entry,

                Err(error) => {
                    let _ = self.store.release_table(child);
                    return Err(PageTableError::Entry(error));
                }
            };

        if let Err(error) = self.write(parent, index, entry.raw()) {
            let _ = self.store.release_table(child);
            return Err(error);
        }

        Ok(child)
    }

    /// Removes a partially cloned root subtree.
    ///
    /// The root entry is cleared first, so the whole subtree becomes
    /// unreachable even if releasing a table fails. A failure then leaks
    /// frames; it cannot leave a dangling entry.
    fn rollback_clone(&mut self, root_index: u16) {
        let Some(index) = PageTableIndex::new(root_index) else {
            return;
        };

        let raw = match self.store.read_entry(self.root, index) {
            Ok(raw) => raw,
            Err(_) => return,
        };
        let entry = PageTableEntry::from_raw(raw);

        if !entry.is_present() {
            return;
        }

        let child = match self.table_address(entry.table_address()) {
            Ok(child) => child,
            Err(_) => return,
        };
        let child_level = match next_level(self.levels.root()) {
            Some(level) => level,
            None => return,
        };

        if self.write(self.root, root_index, 0).is_ok()
            && self.release_tree(child, child_level).is_ok()
        {
            let _ = self.store.release_table(child);
        }
    }

    /// Allocates one intermediate table and links it to its parent.
    ///
    /// Intermediate entries are created writable and user-accessible. The
    /// hardware combines these bits with the leaf, so a read-only or
    /// kernel-only leaf stays read-only or kernel-only. This lets
    /// [`Self::protect`] change a leaf without walking its ancestors.
    fn allocate_child(
        &mut self,
        parent: PhysicalAddress,
        index: u16,
        level: PageTableLevel,
        created: &mut [Option<CreatedTable>; 4],
    ) -> Result<PhysicalAddress, PageTableError<S::Error>> {
        let allocated = self.store.allocate_table().map_err(PageTableError::Store)?;

        let child =
            match PhysicalAddress::new(allocated.get(), self.capabilities.physical_address_bits) {
                Ok(child) if child.is_aligned(TABLE_BYTES) => child,

                _ => {
                    let _ = self.store.release_table(allocated);
                    return Err(PageTableError::MisalignedTableAddress {
                        address: allocated.get(),
                    });
                }
            };

        let flags = PageFlags::PRESENT | PageFlags::WRITABLE | PageFlags::USER;

        let entry =
            match PageTableEntry::new_intermediate(child.get(), flags, level, self.capabilities) {
                Ok(entry) => entry,

                Err(error) => {
                    let _ = self.store.release_table(child);
                    return Err(PageTableError::Entry(error));
                }
            };

        let Some(slot) = created.iter().position(|slot| slot.is_none()) else {
            let _ = self.store.release_table(child);
            return Err(PageTableError::TableDepthExceeded);
        };

        if let Err(error) = self.write(parent, index, entry.raw()) {
            let _ = self.store.release_table(child);
            return Err(error);
        }

        created[slot] = Some(CreatedTable {
            parent,
            index,
            child,
        });

        Ok(child)
    }

    /// Releases every intermediate table created by a failed map call.
    ///
    /// The parent entry is cleared before the child is released. If the clear
    /// fails, the tree still references the child, so the child must stay
    /// allocated. A leak is safe; a dangling entry is not.
    fn rollback(&mut self, created: &[Option<CreatedTable>; 4]) {
        for entry in created.iter().rev().flatten() {
            let Some(index) = PageTableIndex::new(entry.index) else {
                continue;
            };

            if self.store.write_entry(entry.parent, index, 0).is_ok() {
                let _ = self.store.release_table(entry.child);
            }
        }
    }

    /// Releases intermediate tables that became empty after an unmap.
    fn release_empty_tables(
        &mut self,
        path: &[Option<PathStep>; 4],
        depth: usize,
    ) -> Result<(), PageTableError<S::Error>> {
        for step in path[..depth].iter().rev() {
            let Some(step) = step else {
                break;
            };

            if step.child == self.root || !self.table_is_empty(step.child)? {
                break;
            }

            // Detach the child before releasing it. If the write fails, the
            // parent still references the child, so the child must stay
            // allocated.
            self.write(step.parent, step.index, 0)?;

            self.store
                .release_table(step.child)
                .map_err(PageTableError::Store)?;
        }

        Ok(())
    }

    /// Returns whether every entry in a table is zero.
    fn table_is_empty(&mut self, table: PhysicalAddress) -> Result<bool, PageTableError<S::Error>> {
        for index in 0..PAGE_TABLE_ENTRY_COUNT {
            if self.read(table, index as u16)? != 0 {
                return Ok(false);
            }
        }

        Ok(true)
    }

    /// Releases every table below `table`.
    fn release_tree(
        &mut self,
        table: PhysicalAddress,
        level: PageTableLevel,
    ) -> Result<(), PageTableError<S::Error>> {
        if level == PageTableLevel::Pt {
            return Ok(());
        }

        for index in 0..PAGE_TABLE_ENTRY_COUNT {
            let raw = self.read(table, index as u16)?;
            let entry = PageTableEntry::from_raw(raw);

            if !entry.is_present() {
                continue;
            }

            if matches!(level, PageTableLevel::Pdpt | PageTableLevel::Pd) && entry.page_size_bit() {
                continue;
            }

            let child = self.table_address(entry.table_address())?;
            let child_level = next_level(level).ok_or(PageTableError::TableDepthExceeded)?;

            // Detach the child before freeing it, so a failure part-way
            // through destruction cannot leave a dangling entry.
            self.write(table, index as u16, 0)?;

            self.release_tree(child, child_level)?;
            self.store
                .release_table(child)
                .map_err(PageTableError::Store)?;
        }

        Ok(())
    }

    /// Zeroes every entry in a table.
    fn clear(&mut self, table: PhysicalAddress) -> Result<(), PageTableError<S::Error>> {
        for index in 0..PAGE_TABLE_ENTRY_COUNT {
            self.write(table, index as u16, 0)?;
        }

        Ok(())
    }

    /// Validates a virtual address for the table's paging mode.
    fn validate_virtual(
        &self,
        virtual_address: VirtualAddress,
    ) -> Result<VirtualAddress, PageTableError<S::Error>> {
        VirtualAddress::new(virtual_address.get(), self.address_width())
            .map_err(PageTableError::InvalidVirtualAddress)
    }

    /// Returns the virtual-address width of the table.
    const fn address_width(&self) -> VirtualAddressWidth {
        match self.levels {
            PagingLevels::Four => VirtualAddressWidth::FourLevel,
            PagingLevels::Five => VirtualAddressWidth::FiveLevel,
        }
    }

    /// Validates a table address returned by an entry.
    fn table_address(&self, raw: u64) -> Result<PhysicalAddress, PageTableError<S::Error>> {
        PhysicalAddress::new(raw, self.capabilities.physical_address_bits)
            .map_err(PageTableError::InvalidTableAddress)
    }

    /// Reads one entry through the store.
    fn read(
        &mut self,
        table: PhysicalAddress,
        index: u16,
    ) -> Result<u64, PageTableError<S::Error>> {
        let index = PageTableIndex::new(index).ok_or(PageTableError::IndexOutOfRange { index })?;

        self.store
            .read_entry(table, index)
            .map_err(PageTableError::Store)
    }

    /// Writes one entry through the store.
    fn write(
        &mut self,
        table: PhysicalAddress,
        index: u16,
        value: u64,
    ) -> Result<(), PageTableError<S::Error>> {
        let index = PageTableIndex::new(index).ok_or(PageTableError::IndexOutOfRange { index })?;

        self.store
            .write_entry(table, index, value)
            .map_err(PageTableError::Store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeMap;

    use crate::paging::capabilities::ActivePagingState;
    use crate::paging::reader::PageTableEntryReader;
    use crate::paging::walker::translate;

    const PHYSICAL_BITS: u8 = 40;
    const FIRST_TABLE: u64 = 0x10_0000;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum StoreError {
        MissingTable,
        OutOfFrames,
        WriteFailed,
        ReleaseFailed,
    }

    struct TestStore {
        tables: BTreeMap<u64, [u64; PAGE_TABLE_ENTRY_COUNT]>,
        next: u64,
        live: usize,
        released: usize,
        writes_until_failure: Option<usize>,
        fail_write_table: Option<u64>,
        fail_release: bool,
        limit: Option<u64>,
    }

    impl TestStore {
        fn new() -> Self {
            Self {
                tables: BTreeMap::new(),
                next: FIRST_TABLE,
                live: 0,
                released: 0,
                writes_until_failure: None,
                fail_write_table: None,
                fail_release: false,
                limit: None,
            }
        }

        fn entry(&self, table: u64, index: usize) -> u64 {
            self.tables.get(&table).expect("the table must exist")[index]
        }

        fn live_tables(&self) -> usize {
            self.live
        }

        fn released_tables(&self) -> usize {
            self.released
        }
    }

    impl PageTableStore for TestStore {
        type Error = StoreError;

        fn read_entry(
            &mut self,
            table: PhysicalAddress,
            index: PageTableIndex,
        ) -> Result<u64, Self::Error> {
            self.tables
                .get(&table.get())
                .map(|entries| entries[index.get()])
                .ok_or(StoreError::MissingTable)
        }

        fn write_entry(
            &mut self,
            table: PhysicalAddress,
            index: PageTableIndex,
            value: u64,
        ) -> Result<(), Self::Error> {
            if let Some(remaining) = self.writes_until_failure {
                if remaining == 0 {
                    return Err(StoreError::WriteFailed);
                }

                self.writes_until_failure = Some(remaining - 1);
            }

            if self.fail_write_table == Some(table.get()) {
                return Err(StoreError::WriteFailed);
            }

            let entries = self
                .tables
                .get_mut(&table.get())
                .ok_or(StoreError::MissingTable)?;

            entries[index.get()] = value;

            Ok(())
        }

        fn allocate_table(&mut self) -> Result<PhysicalAddress, Self::Error> {
            if let Some(limit) = self.limit
                && self.next >= limit
            {
                return Err(StoreError::OutOfFrames);
            }

            if self.next >= 1 << PHYSICAL_BITS {
                return Err(StoreError::OutOfFrames);
            }

            let address = self.next;
            self.next += TABLE_BYTES;

            self.tables.insert(address, [0; PAGE_TABLE_ENTRY_COUNT]);
            self.live += 1;

            PhysicalAddress::new(address, PHYSICAL_BITS).map_err(|_| StoreError::OutOfFrames)
        }

        fn release_table(&mut self, table: PhysicalAddress) -> Result<(), Self::Error> {
            if self.fail_release {
                return Err(StoreError::ReleaseFailed);
            }

            if self.tables.remove(&table.get()).is_none() {
                return Err(StoreError::MissingTable);
            }

            self.live -= 1;
            self.released += 1;

            Ok(())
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

    fn physical(address: u64, bits: u8) -> PhysicalAddress {
        PhysicalAddress::new(address, bits).expect("the test physical address must be in range")
    }

    fn virtual_address(address: u64) -> VirtualAddress {
        VirtualAddress::new(address, VirtualAddressWidth::FourLevel)
            .expect("the test virtual address must be canonical")
    }

    fn table() -> OwnedPageTable<TestStore> {
        OwnedPageTable::create(TestStore::new(), capabilities(), PagingLevels::Four)
            .expect("the empty table must be created")
    }

    fn state(root: u64) -> ActivePagingState {
        // CR0.PG, CR4.PAE, EFER.LME, EFER.LMA and EFER.NXE.
        ActivePagingState::from_registers(1 << 31, root, 1 << 5, (1 << 10) | (1 << 11))
    }

    #[test]
    fn maps_an_uncacheable_4k_page() {
        let page = virtual_address(0x0000_1234_5680_0000);
        let mut table = table();

        table
            .map_with_cache_mode(
                page,
                physical(0xfee0_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_WRITE,
                PageCacheMode::Uncacheable,
            )
            .expect("the uncacheable mapping must succeed");

        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());
        let translation = translate(root, page, capabilities(), state(root.get()), &mut reader)
            .expect("the uncacheable mapping must translate");

        assert!(translation.pat);
        assert_eq!(translation.leaf_entry.raw() & 0x80, 0x80);
        assert_eq!(translation.leaf_entry.raw() & 0x18, 0);
    }

    #[test]
    fn remaps_a_4k_leaf_and_changes_its_attributes() {
        let mut table = table();
        let page = virtual_address(0x0000_1234_5678_9000);

        table
            .map(
                page,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            )
            .expect("the initial mapping must succeed");

        let replaced = table
            .remap_4k(
                page,
                physical(0x30_0000, PHYSICAL_BITS),
                PagePermissions::KERNEL_READ_WRITE,
                PageCacheMode::Uncacheable,
            )
            .expect("the remap must succeed");

        assert_eq!(replaced.physical_address.get(), 0x30_0000);

        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());
        let translation = translate(root, page, capabilities(), state(root.get()), &mut reader)
            .expect("the remapped page must translate");

        assert_eq!(translation.physical_address.get(), 0x30_0000);
        assert!(translation.pat);
        assert!(translation.permissions.writable);
        assert_eq!(table.store().live_tables(), 4);
    }

    #[test]
    fn rejects_a_remap_of_an_unmapped_page() {
        let mut table = table();
        let page = virtual_address(0x0000_1234_5678_9000);

        assert!(matches!(
            table.remap_4k(
                page,
                physical(0x20_0000, PHYSICAL_BITS),
                PagePermissions::KERNEL_READ_ONLY,
                PageCacheMode::WriteBack,
            ),
            Err(PageTableError::NotMapped { .. })
        ));
    }

    #[test]
    fn adopts_an_existing_root_and_keeps_its_mappings() {
        let mut store = TestStore::new();
        let root = store
            .allocate_table()
            .expect("the test store must allocate a root");
        let mut table = OwnedPageTable::adopt(store, capabilities(), PagingLevels::Four, root)
            .expect("the existing root must be adopted");
        let page = virtual_address(0x0000_1234_5678_9000);

        table
            .map(
                page,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            )
            .expect("the adopted table must accept a mapping");

        assert_eq!(table.root(), root);
        assert_eq!(table.store().live_tables(), 4);

        let root_address = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());
        let translation = translate(
            root_address,
            page,
            capabilities(),
            state(root_address.get()),
            &mut reader,
        )
        .expect("the new mapping must translate");

        assert_eq!(translation.physical_address.get(), 0x20_0000);
        assert!(matches!(table.destroy(), Err(PageTableError::AdoptedTable)));
    }

    #[test]
    fn rejects_a_misaligned_adopted_root() {
        let mut store = TestStore::new();
        let root = store
            .allocate_table()
            .expect("the test store must allocate a root");
        let misaligned = physical(root.get() + 4, PHYSICAL_BITS);

        assert!(matches!(
            OwnedPageTable::adopt(store, capabilities(), PagingLevels::Four, misaligned),
            Err(PageTableError::MisalignedTableAddress { .. })
        ));
    }

    #[test]
    fn create_zeroes_the_root() {
        let table = table();

        assert_eq!(table.root(), physical(FIRST_TABLE, PHYSICAL_BITS));
        assert_eq!(table.store().live_tables(), 1);

        for index in 0..PAGE_TABLE_ENTRY_COUNT {
            assert_eq!(table.store().entry(FIRST_TABLE, index), 0);
        }
    }

    #[test]
    fn maps_and_translates_a_4k_page() {
        let page_base = virtual_address(0x0000_1234_5678_9000);
        let inside_page =
            VirtualAddress::new(0x0000_1234_5678_9abc, VirtualAddressWidth::FourLevel)
                .expect("the address must be canonical");
        let mut table = table();

        table
            .map(
                page_base,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_EXECUTE,
            )
            .expect("the mapping must succeed");

        assert_eq!(table.store().live_tables(), 4);

        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());

        let translation = translate(
            root,
            inside_page,
            capabilities(),
            state(root.get()),
            &mut reader,
        )
        .expect("the new mapping must translate");

        assert_eq!(translation.physical_address.get(), 0x20_0abc);
        assert_eq!(translation.page_size, PageSize::Size4KiB);
        assert_eq!(translation.levels_walked, 4);
        assert!(translation.permissions.executable);
        assert!(!translation.permissions.writable);
    }

    #[test]
    fn rejects_a_duplicate_mapping() {
        let virtual_address = virtual_address(0x0000_1234_5678_9000);
        let mut table = table();

        table
            .map(
                virtual_address,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            )
            .expect("the first mapping must succeed");

        assert_eq!(
            table.map(
                virtual_address,
                physical(0x30_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            ),
            Err(PageTableError::AlreadyMapped {
                level: PageTableLevel::Pt,
            })
        );
    }

    #[test]
    fn unmaps_and_releases_empty_tables() {
        let virtual_address = virtual_address(0x0000_1234_5678_9000);
        let mut table = table();

        table
            .map(
                virtual_address,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_EXECUTE,
            )
            .expect("the mapping must succeed");

        assert_eq!(table.store().live_tables(), 4);

        let unmapped = table
            .unmap(virtual_address)
            .expect("the mapping must be removed");

        assert_eq!(unmapped.physical_address.get(), 0x20_0000);
        assert_eq!(unmapped.page_size, PageSize::Size4KiB);
        assert_eq!(table.store().live_tables(), 1);
        assert_eq!(table.store().released_tables(), 3);

        assert_eq!(
            table.unmap(virtual_address),
            Err(PageTableError::NotMapped {
                level: PageTableLevel::Pml4,
            })
        );
    }

    #[test]
    fn protect_changes_permissions_and_keeps_the_address() {
        let virtual_address = virtual_address(0x0000_1234_5678_9000);
        let mut table = table();

        table
            .map(
                virtual_address,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            )
            .expect("the mapping must succeed");

        let changed = table
            .protect(
                virtual_address,
                PagePermissions {
                    writable: true,
                    user_accessible: false,
                    executable: false,
                },
            )
            .expect("the protection must change");

        assert_eq!(changed.physical_address.get(), 0x20_0000);

        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());

        let translation = translate(
            root,
            virtual_address,
            capabilities(),
            state(root.get()),
            &mut reader,
        )
        .expect("the mapping must translate");

        assert!(translation.permissions.writable);
        assert!(!translation.permissions.user_accessible);
        assert!(!translation.permissions.executable);
    }

    #[test]
    fn maps_a_2m_page() {
        let page_base = virtual_address(0x0000_1234_5680_0000);
        let inside_page =
            VirtualAddress::new(0x0000_1234_5680_1234, VirtualAddressWidth::FourLevel)
                .expect("the address must be canonical");
        let mut table = table();

        table
            .map(
                page_base,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size2MiB,
                PagePermissions::KERNEL_READ_EXECUTE,
            )
            .expect("the 2 MiB mapping must succeed");

        assert_eq!(table.store().live_tables(), 3);

        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());

        let translation = translate(
            root,
            inside_page,
            capabilities(),
            state(root.get()),
            &mut reader,
        )
        .expect("the new mapping must translate");

        assert_eq!(translation.physical_address.get(), 0x20_1234);
        assert_eq!(translation.page_size, PageSize::Size2MiB);
        assert_eq!(translation.leaf_level, PageTableLevel::Pd);
        assert_eq!(translation.levels_walked, 3);

        let unmapped = table.unmap(page_base).expect("the mapping must be removed");

        assert_eq!(unmapped.page_size, PageSize::Size2MiB);
        assert_eq!(table.store().live_tables(), 1);
    }

    #[test]
    fn rejects_unaligned_and_out_of_width_addresses() {
        let virtual_address = virtual_address(0x0000_1234_5678_9000);
        let mut table = table();

        assert_eq!(
            table.map(
                virtual_address,
                physical(0x20_0001, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            ),
            Err(PageTableError::MisalignedPhysicalAddress { address: 0x20_0001 })
        );

        assert_eq!(
            table.map(
                virtual_address,
                physical(0x20_0000, 36),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            ),
            Err(PageTableError::PhysicalAddressWidthMismatch {
                expected: PHYSICAL_BITS,
                found: 36,
            })
        );

        assert_eq!(table.store().live_tables(), 1);
    }

    #[test]
    fn destroy_releases_every_owned_table() {
        let mut table = table();

        for offset in 0..4u64 {
            table
                .map(
                    virtual_address(0x0000_1234_5678_9000 + offset * 0x1000),
                    physical(0x20_0000 + offset * 0x1000, PHYSICAL_BITS),
                    PageSize::Size4KiB,
                    PagePermissions::KERNEL_READ_ONLY,
                )
                .expect("the mapping must succeed");
        }

        let live = table.store().live_tables();
        assert!(live > 1);

        let store = table.destroy().expect("the table must be destroyed");

        assert_eq!(store.live_tables(), 0);
        assert_eq!(store.released_tables(), live);
    }

    #[test]
    fn a_failed_leaf_write_rolls_back_created_tables() {
        let virtual_address = virtual_address(0x0000_1234_5678_9000);
        let mut table = table();

        // Only the leaf write fails. The rollback writes target the parent
        // tables and succeed, so every created table is released.
        table.store_mut().fail_write_table = Some(FIRST_TABLE + 3 * TABLE_BYTES);

        assert_eq!(
            table.map(
                virtual_address,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            ),
            Err(PageTableError::Store(StoreError::WriteFailed))
        );

        assert_eq!(table.store().live_tables(), 1);
    }

    #[test]
    fn fails_cleanly_when_the_root_cannot_be_allocated() {
        let mut store = TestStore::new();
        store.limit = Some(FIRST_TABLE);

        let result = OwnedPageTable::create(store, capabilities(), PagingLevels::Four);

        assert!(matches!(
            result,
            Err(PageTableError::Store(StoreError::OutOfFrames))
        ));
    }

    #[test]
    fn fails_cleanly_when_an_intermediate_cannot_be_allocated() {
        let mut table = table();

        // Only the root and one intermediate table may be allocated.
        table.store_mut().limit = Some(FIRST_TABLE + 2 * TABLE_BYTES);

        assert_eq!(
            table.map(
                virtual_address(0x0000_1234_5678_9000),
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            ),
            Err(PageTableError::Store(StoreError::OutOfFrames))
        );

        assert_eq!(table.store().live_tables(), 1);
    }

    #[test]
    fn an_intermediate_write_failure_releases_the_child() {
        let mut table = table();
        table.store_mut().writes_until_failure = Some(0);

        assert_eq!(
            table.map(
                virtual_address(0x0000_1234_5678_9000),
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            ),
            Err(PageTableError::Store(StoreError::WriteFailed))
        );

        assert_eq!(table.store().live_tables(), 1);
    }

    #[test]
    fn a_failed_rollback_keeps_the_child_reachable() {
        let mut table = table();

        // The three intermediate writes succeed and the leaf write fails.
        // Every rollback clear also fails, so the children stay allocated.
        table.store_mut().writes_until_failure = Some(3);

        assert_eq!(
            table.map(
                virtual_address(0x0000_1234_5678_9000),
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            ),
            Err(PageTableError::Store(StoreError::WriteFailed))
        );

        assert_eq!(table.store().live_tables(), 4);
    }

    #[test]
    fn a_failed_cleanup_keeps_the_table_allocated() {
        let address = virtual_address(0x0000_1234_5678_9000);
        let mut table = table();

        table
            .map(
                address,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_EXECUTE,
            )
            .expect("the mapping must succeed");

        assert_eq!(table.store().live_tables(), 4);

        // The PDPT is the parent of the PD. Failing its write must stop the
        // cleanup before the PD is released.
        table.store_mut().fail_write_table = Some(FIRST_TABLE + TABLE_BYTES);

        assert_eq!(
            table.unmap(address),
            Err(PageTableError::Store(StoreError::WriteFailed))
        );

        // The PT was detached from the PD and released. The PD is still
        // referenced by the PDPT, so it stays allocated.
        assert_eq!(table.store().live_tables(), 3);

        table.store_mut().fail_write_table = None;
        table.destroy().expect("the table must be destroyed");
    }

    #[test]
    fn destroy_reports_a_release_failure() {
        let mut table = table();
        table.store_mut().fail_release = true;

        assert!(matches!(
            table.destroy(),
            Err(PageTableError::Store(StoreError::ReleaseFailed))
        ));
    }

    #[test]
    fn the_store_rejects_releasing_an_unowned_table() {
        let mut table = table();

        assert_eq!(
            table
                .store_mut()
                .release_table(physical(0x99_9000, PHYSICAL_BITS)),
            Err(StoreError::MissingTable)
        );

        assert_eq!(table.store().live_tables(), 1);
    }

    #[test]
    fn rejects_a_smaller_mapping_inside_a_large_page() {
        let base = virtual_address(0x0000_1234_5680_0000);
        let mut table = table();

        table
            .map(
                base,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size2MiB,
                PagePermissions::KERNEL_READ_EXECUTE,
            )
            .expect("the large mapping must succeed");

        assert_eq!(
            table.map(
                virtual_address(0x0000_1234_5680_1000),
                physical(0x30_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            ),
            Err(PageTableError::HugePageInPath {
                level: PageTableLevel::Pd,
            })
        );
    }

    #[test]
    fn maps_and_translates_a_five_level_page() {
        let base = VirtualAddress::new(0x0001_2345_6789_0000, VirtualAddressWidth::FiveLevel)
            .expect("the address must be canonical");

        let mut table =
            OwnedPageTable::create(TestStore::new(), capabilities(), PagingLevels::Five)
                .expect("the empty table must be created");

        table
            .map(
                base,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_EXECUTE,
            )
            .expect("the mapping must succeed");

        assert_eq!(table.store().live_tables(), 5);

        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());

        let five_level_state = ActivePagingState::from_registers(
            1 << 31,
            root.get(),
            (1 << 5) | (1 << 12),
            (1 << 10) | (1 << 11),
        );

        let translation = translate(root, base, capabilities(), five_level_state, &mut reader)
            .expect("the five-level mapping must translate");

        assert_eq!(translation.physical_address.get(), 0x20_0000);
        assert_eq!(translation.levels_walked, 5);
    }

    #[test]
    fn rejects_a_non_executable_mapping_without_nx() {
        let capabilities = PagingCapabilities {
            nx_supported: false,
            ..capabilities()
        };

        let mut table = OwnedPageTable::create(TestStore::new(), capabilities, PagingLevels::Four)
            .expect("the empty table must be created");

        assert_eq!(
            table.map(
                virtual_address(0x0000_1234_5678_9000),
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_ONLY,
            ),
            Err(PageTableError::Permission(
                PageFlagError::NoExecuteUnsupported
            ))
        );

        assert_eq!(table.store().live_tables(), 1);
    }

    #[test]
    fn rejects_an_unsupported_large_page() {
        let capabilities = PagingCapabilities {
            page_2m_supported: false,
            ..capabilities()
        };

        let mut table = OwnedPageTable::create(TestStore::new(), capabilities, PagingLevels::Four)
            .expect("the empty table must be created");

        assert_eq!(
            table.map(
                virtual_address(0x0000_1234_5680_0000),
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size2MiB,
                PagePermissions::KERNEL_READ_EXECUTE,
            ),
            Err(PageTableError::Entry(
                PageTableEntryError::UnsupportedPageSize
            ))
        );

        assert_eq!(table.store().live_tables(), 1);
    }

    #[test]
    fn protect_rejects_an_unmapped_page() {
        let mut table = table();

        assert_eq!(
            table.protect(
                virtual_address(0x0000_1234_5678_9000),
                PagePermissions::KERNEL_READ_ONLY,
            ),
            Err(PageTableError::NotMapped {
                level: PageTableLevel::Pml4,
            })
        );
    }

    #[test]
    fn clones_a_root_entry_into_owned_tables() {
        let small = virtual_address(0x0000_0000_0010_0000);
        let large = virtual_address(0x0000_0040_0000_0000);

        let mut source = table();
        source
            .map(
                small,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_WRITE,
            )
            .expect("the small mapping must succeed");
        source
            .map(
                large,
                physical(0x40_0000, PHYSICAL_BITS),
                PageSize::Size2MiB,
                PagePermissions::KERNEL_READ_EXECUTE,
            )
            .expect("the large mapping must succeed");

        let mut destination = table();
        let root_index = index_at(small, PageTableLevel::Pml4);
        let source_root = source.root();

        let summary = {
            let mut reader = source.store_mut();

            destination
                .clone_root_entry(source_root, root_index, &mut reader)
                .expect("the root entry must clone")
        };

        assert_eq!(summary.leaves, 2);
        assert!(summary.tables > 0);

        let destination_root = destination.root();

        for address in [small, large] {
            let source_translation = {
                let mut reader = PageTableEntryReader::new(source.store_mut());

                translate(
                    source_root,
                    address,
                    capabilities(),
                    state(source_root.get()),
                    &mut reader,
                )
                .expect("the source must translate")
            };

            let destination_translation = {
                let mut reader = PageTableEntryReader::new(destination.store_mut());

                translate(
                    destination_root,
                    address,
                    capabilities(),
                    state(destination_root.get()),
                    &mut reader,
                )
                .expect("the clone must translate")
            };

            assert_eq!(
                destination_translation.physical_address,
                source_translation.physical_address
            );
            assert_eq!(
                destination_translation.page_size,
                source_translation.page_size
            );
            assert_eq!(
                destination_translation.permissions,
                source_translation.permissions
            );
            assert_eq!(destination_translation.pat, source_translation.pat);
        }
    }

    #[test]
    fn clone_rejects_an_absent_root_entry() {
        let mut source = table();
        let mut destination = table();
        let source_root = source.root();
        let mut reader = source.store_mut();

        let result = destination.clone_root_entry(source_root, 0, &mut reader);

        assert!(matches!(
            result,
            Err(CloneError::Destination(PageTableError::NotMapped { .. }))
        ));
        assert_eq!(destination.store().live_tables(), 1);
    }

    #[test]
    fn clone_rolls_back_when_the_destination_runs_out() {
        let address = virtual_address(0x0000_0000_0010_0000);
        let mut source = table();

        source
            .map(
                address,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_WRITE,
            )
            .expect("the mapping must succeed");

        let mut destination = table();

        // Only the destination root may be allocated.
        destination.store_mut().limit = Some(FIRST_TABLE + TABLE_BYTES);

        let source_root = source.root();
        let root_index = index_at(address, PageTableLevel::Pml4);
        let mut reader = source.store_mut();

        let result = destination.clone_root_entry(source_root, root_index, &mut reader);

        assert!(matches!(
            result,
            Err(CloneError::Destination(PageTableError::Store(
                StoreError::OutOfFrames
            )))
        ));
        assert_eq!(destination.store().live_tables(), 1);
    }

    #[test]
    fn clone_rejects_an_already_mapped_root_entry() {
        let address = virtual_address(0x0000_0000_0010_0000);
        let mut source = table();

        source
            .map(
                address,
                physical(0x20_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_WRITE,
            )
            .expect("the source mapping must succeed");

        let mut destination = table();

        destination
            .map(
                address,
                physical(0x30_0000, PHYSICAL_BITS),
                PageSize::Size4KiB,
                PagePermissions::KERNEL_READ_WRITE,
            )
            .expect("the destination mapping must succeed");

        let source_root = source.root();
        let root_index = index_at(address, PageTableLevel::Pml4);
        let mut reader = source.store_mut();

        let result = destination.clone_root_entry(source_root, root_index, &mut reader);

        assert!(matches!(
            result,
            Err(CloneError::Destination(
                PageTableError::AlreadyMapped { .. }
            ))
        ));
    }

    #[test]
    fn clone_rejects_an_index_above_511() {
        let mut source = table();
        let mut destination = table();
        let source_root = source.root();
        let mut reader = source.store_mut();

        let result = destination.clone_root_entry(source_root, 512, &mut reader);

        assert!(matches!(
            result,
            Err(CloneError::Destination(PageTableError::IndexOutOfRange {
                index: 512
            }))
        ));
        assert_eq!(destination.store().live_tables(), 1);
    }
}
