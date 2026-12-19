//! NOVA-owned page-table frames and the HHDM-backed page-table store.
//!
//! The frame allocator owns physical frames. This module adds three layers on
//! top of it:
//!
//! - a reservation set for memory that must never become a page table;
//! - an ownership registry for frames that are page tables;
//! - a [`PageTableStore`] that allocates, zeroes, reads, writes and releases
//!   those frames through the Limine higher-half direct map.
//!
//! Every page-table access is checked before it happens:
//!
//! - the table must be 4 KiB aligned and fit the CPU physical width;
//! - the table must be recorded as owned by this store;
//! - the table must not be inside a reserved range;
//! - the HHDM addition must not overflow;
//! - the virtual address must be canonical for the active paging mode;
//! - the final entry pointer must be 8-byte aligned.
//!
//! The module creates no normal Rust reference to page-table memory. Reads and
//! writes use volatile raw-pointer operations.
//!
//! The store does not free mapped data pages. It releases only the table pages
//! that it allocated itself.

use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

use nova_boot_protocol::MemoryMapResponse;
use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::frame::{FrameAllocator, FrameAllocatorError};
use nova_memory::page::PageSize;
use nova_memory::paging::capabilities::{ActivePagingState, PagingCapabilities};
use nova_memory::paging::levels::PagingLevels;
use nova_memory::paging::ownership::{PageTableOwnership, PageTableOwnershipError};
use nova_memory::paging::reader::{PageTableEntryReader, PageTableIndex};
use nova_memory::paging::table::{OwnedPageTable, PageTableError, PageTableStore};
use nova_memory::paging::walker::translate;
use nova_memory::range::{PhysicalRange, PhysicalRangeSet};
use nova_memory::{HhdmSummary, MAX_MEMORY_MAP_ENTRIES, MemoryType, PAGE_SIZE};

/// Maximum number of page-table frames the store may own at one time.
///
/// One frame holds 512 entries. The kernel image and HHDM clone fit well
/// inside this limit. The limit is explicit: reaching it fails the allocation
/// instead of silently corrupting table metadata.
pub const MAX_OWNED_TABLES: usize = 256;

/// Maximum number of reserved physical ranges.
///
/// One reservation can be produced for every non-usable entry in a validated
/// memory map, so the capacity matches the memory-map entry limit. Limine
/// 12.11.3 caps its own map at 1024 entries, below this bound.
pub const MAX_RESERVED_RANGES: usize = MAX_MEMORY_MAP_ENTRIES;

/// Maximum number of frames retained for a deferred release retry.
///
/// The active-tree store shares one static pending list across short-lived
/// handles, so a failed release survives when an adopted-table handle drops.
pub(crate) const MAX_PENDING_RELEASES: usize = 8;

/// Number of 64-bit entries in one page-table page.
const PAGE_TABLE_ENTRY_COUNT: usize = 512;

/// Number of validated table virtual bases kept by one store.
const TABLE_CACHE_SLOTS: usize = 8;

/// Bytes per page-table entry.
const ENTRY_BYTES: u64 = 8;

/// Virtual address used by the boot-time store self-test.
///
/// The address is canonical in both 4-level and 5-level mode and is not part of
/// the HHDM.
const TEST_VIRTUAL_ADDRESS: u64 = 0xffff_ff80_0000_0000;

/// Page-table frame ownership used by the boot-time store self-test.
///
/// The kernel is single-core during early boot. The registry is initialized
/// before first use and is not accessed concurrently.
static mut OWNERSHIP: PageTableOwnership<MAX_OWNED_TABLES> = PageTableOwnership::empty();

/// Reservation set shared by the boot page-table stores.
///
/// It uses static storage because a full-capacity set is too large for the
/// bootloader-provided stack. It is filled exactly once before any store uses
/// it and is never mutated again, so shared references to it stay valid.
static mut RESERVATIONS: PhysicalRangeSet<MAX_RESERVED_RANGES> = PhysicalRangeSet::empty();

/// True after [`prepare_reservations`] has filled `RESERVATIONS` once.
static RESERVATIONS_READY: AtomicBool = AtomicBool::new(false);

/// Errors returned by the kernel page-table store.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KernelStoreError {
    /// The memory-map response pointer is null, empty or too large.
    InvalidMemoryMapResponse,
    /// The memory-map entry array pointer is null.
    NullMemoryMapEntries,
    /// A memory-map entry pointer is null.
    InvalidMemoryMapEntry {
        /// Index of the rejected entry.
        index: u64,
    },
    /// A memory-map entry has a type that NOVA does not know.
    UnknownMemoryType {
        /// Raw Limine entry type.
        entry_type: u64,
    },
    /// A reserved range has zero length or overflows.
    InvalidReservationRange,
    /// The reservation set is at capacity.
    ReservationsFull,
    /// The reservation set was not prepared before a store needed it.
    ReservationsNotPrepared,
    /// The HHDM offset is zero or not page aligned.
    InvalidHhdmOffset,
    /// The CPU physical width is unusable.
    InvalidPhysicalAddressWidth,
    /// The table address is not page aligned.
    UnalignedTableAddress {
        /// Rejected physical address.
        address: u64,
    },
    /// The table address does not fit the CPU physical width.
    PhysicalAddressOutOfRange {
        /// Rejected physical address.
        address: u64,
    },
    /// The allocator returned a frame inside a reserved range.
    ReservedFrame {
        /// Rejected physical address.
        address: u64,
    },
    /// The frame is not recorded as a page table that this store owns.
    TableNotOwned {
        /// Rejected physical address.
        address: u64,
    },
    /// The allocator returned a frame that is already recorded.
    FrameAlreadyOwned {
        /// Rejected physical address.
        address: u64,
    },
    /// The ownership registry is at capacity.
    OwnershipFull,
    /// The HHDM addition overflows.
    HhdmAddressOverflow {
        /// Physical address that could not be converted.
        address: u64,
    },
    /// The HHDM virtual address is not canonical.
    NonCanonicalVirtualAddress {
        /// Rejected virtual address.
        address: u64,
    },
    /// The final entry pointer is not valid.
    InvalidEntryPointer {
        /// Rejected virtual address.
        address: u64,
    },
    /// The frame allocator has no free frame.
    OutOfFrames,
    /// The allocator refused to release a page-table frame.
    FrameReleaseFailed(FrameAllocatorError),
    /// The pending-release list is full.
    PendingReleaseCapacity,
}

impl KernelStoreError {
    /// Returns a diagnostic suitable for kernel serial output.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::InvalidMemoryMapResponse => "the memory-map response is invalid",
            Self::NullMemoryMapEntries => "the memory-map entry array is null",
            Self::InvalidMemoryMapEntry { .. } => "a memory-map entry pointer is invalid",
            Self::UnknownMemoryType { .. } => "a memory-map entry has an unknown type",
            Self::InvalidReservationRange => "a reserved physical range is invalid",
            Self::ReservationsFull => "the reserved physical range set is full",
            Self::ReservationsNotPrepared => "the reserved physical range set was not prepared",
            Self::InvalidHhdmOffset => "the HHDM offset is invalid",
            Self::InvalidPhysicalAddressWidth => "the CPU physical address width is invalid",
            Self::UnalignedTableAddress { .. } => "a page-table frame is not page aligned",
            Self::PhysicalAddressOutOfRange { .. } => {
                "a page-table frame does not fit the CPU physical width"
            }
            Self::ReservedFrame { .. } => "the allocator returned a reserved frame",
            Self::TableNotOwned { .. } => "the page-table frame is not owned by this store",
            Self::FrameAlreadyOwned { .. } => "the page-table frame is already owned",
            Self::OwnershipFull => "the page-table ownership registry is full",
            Self::HhdmAddressOverflow { .. } => "the HHDM conversion overflowed",
            Self::NonCanonicalVirtualAddress { .. } => {
                "the HHDM address is not canonical for the active mode"
            }
            Self::InvalidEntryPointer { .. } => "a page-table entry pointer is invalid",
            Self::OutOfFrames => "no free physical frames are available",
            Self::FrameReleaseFailed(error) => error.description(),
            Self::PendingReleaseCapacity => "the pending page-table release list is full",
        }
    }
}

/// Maps physical page-table frames through the HHDM.
pub struct PageTableFrameStore<'a> {
    allocator: &'a mut FrameAllocator<'static>,
    ownership: &'a mut PageTableOwnership<MAX_OWNED_TABLES>,
    reservations: &'a PhysicalRangeSet<MAX_RESERVED_RANGES>,
    hhdm_offset: u64,
    physical_bits: u8,
    virtual_width: VirtualAddressWidth,
    pending_release: &'a mut [Option<PhysicalAddress>; MAX_PENDING_RELEASES],
    table_cache: [Option<(PhysicalAddress, u64)>; TABLE_CACHE_SLOTS],
    cache_cursor: usize,
}

impl<'a> PageTableFrameStore<'a> {
    /// Creates a store after validating the HHDM offset and physical width.
    ///
    /// `pending_release` supplies the deferred-release slots. Active-tree
    /// handles pass one shared static list so a failed release is still
    /// retried by a later handle; temporary boot stores pass a local list.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        allocator: &'a mut FrameAllocator<'static>,
        ownership: &'a mut PageTableOwnership<MAX_OWNED_TABLES>,
        reservations: &'a PhysicalRangeSet<MAX_RESERVED_RANGES>,
        hhdm_offset: u64,
        capabilities: PagingCapabilities,
        virtual_width: VirtualAddressWidth,
        pending_release: &'a mut [Option<PhysicalAddress>; MAX_PENDING_RELEASES],
    ) -> Result<Self, KernelStoreError> {
        if hhdm_offset == 0 || !hhdm_offset.is_multiple_of(PAGE_SIZE) {
            return Err(KernelStoreError::InvalidHhdmOffset);
        }

        let physical_bits = capabilities.physical_address_bits;

        if !(32..=52).contains(&physical_bits) {
            return Err(KernelStoreError::InvalidPhysicalAddressWidth);
        }

        Ok(Self {
            allocator,
            ownership,
            reservations,
            hhdm_offset,
            physical_bits,
            virtual_width,
            pending_release,
            table_cache: [None; TABLE_CACHE_SLOTS],
            cache_cursor: 0,
        })
    }

    fn pending_release_slot_available(&self) -> bool {
        self.pending_release.iter().any(Option::is_none)
    }

    fn pending_release_index(&self, table: PhysicalAddress) -> Option<usize> {
        self.pending_release
            .iter()
            .position(|slot| *slot == Some(table))
    }

    /// Records one frame for a later release retry.
    ///
    /// A duplicate request keeps the existing slot so a frame can never be
    /// listed twice and released twice. Returns false only when the list is
    /// full and the frame is not already recorded.
    fn hold_pending_release(&mut self, table: PhysicalAddress) -> bool {
        if self.pending_release_index(table).is_some() {
            return true;
        }

        if let Some(slot) = self.pending_release.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(table);
            return true;
        }

        false
    }

    /// Retries releases that could not complete during an allocation failure.
    ///
    /// A frame stays in the pending list until the allocator confirms the
    /// release, so a failed retry never frees the same frame twice and never
    /// loses ownership of the frame.
    fn retry_pending_table_releases(&mut self) -> Result<(), KernelStoreError> {
        let mut first_error = None;

        for index in 0..MAX_PENDING_RELEASES {
            let Some(table) = self.pending_release[index] else {
                continue;
            };

            match <Self as PageTableStore>::release_table(self, table) {
                Ok(()) => self.pending_release[index] = None,
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }

        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Number of page-table frames that this store currently owns.
    pub fn owned_frames(&self) -> usize {
        self.ownership.len()
    }

    /// Removes one table from the validated virtual-base cache.
    fn invalidate_table_cache(&mut self, table: PhysicalAddress) {
        for slot in &mut self.table_cache {
            if matches!(slot, Some((cached, _)) if *cached == table) {
                *slot = None;
            }
        }
    }

    /// Remembers a table virtual base after every invariant was checked.
    fn cache_table_base(&mut self, table: PhysicalAddress, base: u64) {
        if let Some(slot) = self
            .table_cache
            .iter_mut()
            .find(|slot| matches!(slot, Some((cached, _)) if *cached == table))
        {
            *slot = Some((table, base));
            return;
        }

        if let Some(slot) = self.table_cache.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some((table, base));
            return;
        }

        self.table_cache[self.cache_cursor] = Some((table, base));
        self.cache_cursor = (self.cache_cursor + 1) % TABLE_CACHE_SLOTS;
    }

    /// Converts one table entry into a checked volatile pointer.
    ///
    /// A cache hit reuses an address whose alignment, ownership, reservation,
    /// HHDM range and canonicality were already checked. Release removes the
    /// entry before the frame can be reused, so a cached address is valid for
    /// the lifetime of its table.
    fn entry_pointer(
        &mut self,
        table: PhysicalAddress,
        index: PageTableIndex,
    ) -> Result<*mut u64, KernelStoreError> {
        if let Some(base) = self
            .table_cache
            .iter()
            .flatten()
            .find_map(|(cached, base)| (*cached == table).then_some(*base))
        {
            let offset = (index.get() as u64)
                .checked_mul(ENTRY_BYTES)
                .ok_or(KernelStoreError::InvalidEntryPointer { address: base })?;
            let entry = base
                .checked_add(offset)
                .ok_or(KernelStoreError::InvalidEntryPointer { address: base })?;
            VirtualAddress::new(entry, self.virtual_width)
                .map_err(|_| KernelStoreError::InvalidEntryPointer { address: entry })?;

            if !entry.is_multiple_of(ENTRY_BYTES) {
                return Err(KernelStoreError::InvalidEntryPointer { address: entry });
            }

            return Ok(entry as *mut u64);
        }

        if !table.get().is_multiple_of(PAGE_SIZE) {
            return Err(KernelStoreError::UnalignedTableAddress {
                address: table.get(),
            });
        }

        if table.get() >= 1u64 << self.physical_bits {
            return Err(KernelStoreError::PhysicalAddressOutOfRange {
                address: table.get(),
            });
        }

        if !self.ownership.contains(table) {
            return Err(KernelStoreError::TableNotOwned {
                address: table.get(),
            });
        }

        if self.reservations.contains(table.get()) {
            return Err(KernelStoreError::ReservedFrame {
                address: table.get(),
            });
        }

        let direct = table.get().checked_add(self.hhdm_offset).ok_or(
            KernelStoreError::HhdmAddressOverflow {
                address: table.get(),
            },
        )?;

        let direct = VirtualAddress::new(direct, self.virtual_width)
            .map_err(|_| KernelStoreError::NonCanonicalVirtualAddress { address: direct })?;

        let offset = (index.get() as u64).checked_mul(ENTRY_BYTES).ok_or(
            KernelStoreError::InvalidEntryPointer {
                address: direct.get(),
            },
        )?;

        let entry =
            direct
                .get()
                .checked_add(offset)
                .ok_or(KernelStoreError::InvalidEntryPointer {
                    address: direct.get(),
                })?;

        VirtualAddress::new(entry, self.virtual_width)
            .map_err(|_| KernelStoreError::InvalidEntryPointer { address: entry })?;

        if !entry.is_multiple_of(ENTRY_BYTES) {
            return Err(KernelStoreError::InvalidEntryPointer { address: entry });
        }

        self.cache_table_base(table, direct.get());

        Ok(entry as *mut u64)
    }

    /// Zeroes every entry of a newly allocated table.
    fn zero_table(&mut self, table: PhysicalAddress) -> Result<(), KernelStoreError> {
        for index in 0..PAGE_TABLE_ENTRY_COUNT as u16 {
            let Some(index) = PageTableIndex::new(index) else {
                return Err(KernelStoreError::InvalidEntryPointer {
                    address: table.get(),
                });
            };

            let pointer = self.entry_pointer(table, index)?;

            // Safety: the pointer is inside an owned, mapped table page and is
            // 8-byte aligned. The frame is not visible to any other user.
            unsafe {
                ptr::write_volatile(pointer, 0);
            }
        }

        Ok(())
    }
}

impl PageTableStore for PageTableFrameStore<'_> {
    type Error = KernelStoreError;

    fn read_entry(
        &mut self,
        table: PhysicalAddress,
        index: PageTableIndex,
    ) -> Result<u64, Self::Error> {
        let pointer = self.entry_pointer(table, index)?;

        // Safety: `entry_pointer` validated ownership, alignment, HHDM
        // arithmetic and canonicality. Volatile access prevents the compiler
        // from assuming anything about page-table memory.
        Ok(unsafe { ptr::read_volatile(pointer) })
    }

    fn write_entry(
        &mut self,
        table: PhysicalAddress,
        index: PageTableIndex,
        value: u64,
    ) -> Result<(), Self::Error> {
        let pointer = self.entry_pointer(table, index)?;

        // Safety: as for `read_entry`. The frame is owned and mapped, and the
        // write is the only access that changes it.
        unsafe {
            ptr::write_volatile(pointer, value);
        }

        Ok(())
    }

    fn allocate_table(&mut self) -> Result<PhysicalAddress, Self::Error> {
        self.retry_pending_table_releases()?;

        if !self.pending_release_slot_available() {
            return Err(KernelStoreError::PendingReleaseCapacity);
        }

        let frame = self
            .allocator
            .allocate_frame()
            .map_err(|_| KernelStoreError::OutOfFrames)?;

        let address = match PhysicalAddress::new(frame, self.physical_bits) {
            Ok(address) => address,
            Err(_) => {
                let _ = self.allocator.free_frame(frame);
                return Err(KernelStoreError::PhysicalAddressOutOfRange { address: frame });
            }
        };

        if self.reservations.contains(frame) {
            let _ = self.allocator.free_frame(frame);

            return Err(KernelStoreError::ReservedFrame { address: frame });
        }

        match self.ownership.insert(address) {
            Ok(()) => {}

            Err(PageTableOwnershipError::Full) => {
                let _ = self.allocator.free_frame(frame);

                return Err(KernelStoreError::OwnershipFull);
            }

            Err(PageTableOwnershipError::AlreadyOwned) => {
                let _ = self.allocator.free_frame(frame);
                return Err(KernelStoreError::FrameAlreadyOwned { address: frame });
            }

            Err(PageTableOwnershipError::NotOwned) => {
                let _ = self.allocator.free_frame(frame);
                return Err(KernelStoreError::TableNotOwned { address: frame });
            }
        }

        if let Err(error) = self.zero_table(address) {
            // Use the ownership-aware release path. If the allocator refuses
            // the release, the frame is either restored to the ownership
            // registry or retained in the pending-release list. When it is
            // restored to the registry only, add it to the pending list so
            // `retry_pending_releases` retries it. The slot was checked free
            // before allocation, and the release path never consumes more
            // than one slot, so a checked failure here preserves ownership in
            // the registry and reports the capacity error explicitly.
            if <Self as PageTableStore>::release_table(self, address).is_err()
                && self.ownership.contains(address)
                && self.pending_release_index(address).is_none()
                && !self.hold_pending_release(address)
            {
                return Err(KernelStoreError::PendingReleaseCapacity);
            }

            return Err(error);
        }

        Ok(address)
    }

    fn retry_pending_releases(&mut self) -> Result<(), Self::Error> {
        self.retry_pending_table_releases()
    }

    fn release_table(&mut self, table: PhysicalAddress) -> Result<(), Self::Error> {
        self.invalidate_table_cache(table);
        let owned = self.ownership.contains(table);
        let pending_index = self.pending_release_index(table);

        if !owned && pending_index.is_none() {
            return Err(KernelStoreError::TableNotOwned {
                address: table.get(),
            });
        }

        // Reserve a pending-release slot before removing ownership. If the
        // allocator refuses the release and restoring ownership also fails,
        // this slot is guaranteed to exist so the still-allocated frame stays
        // tracked for retry instead of being leaked or freed twice.
        let keep_index = if let Some(index) = pending_index {
            index
        } else {
            match self.pending_release.iter().position(Option::is_none) {
                Some(index) => index,
                None => return Err(KernelStoreError::PendingReleaseCapacity),
            }
        };

        // Remove ownership before freeing so a successful free cannot leave a
        // stale ownership entry behind. A frame already in the pending list
        // may have lost its ownership entry on an earlier failed release.
        if owned {
            self.ownership
                .remove(table)
                .map_err(|_| KernelStoreError::TableNotOwned {
                    address: table.get(),
                })?;
        }

        match self.allocator.free_frame(table.get()) {
            Ok(()) => {
                // Release succeeded: clear every pending copy of this frame so
                // later retries can never free the same frame again.
                for slot in self.pending_release.iter_mut() {
                    if *slot == Some(table) {
                        *slot = None;
                    }
                }

                Ok(())
            }
            Err(error) => {
                if owned && self.ownership.insert(table).is_err() {
                    // Restoring ownership failed. Keep the still-allocated
                    // frame in the reserved pending slot for a later retry.
                    self.pending_release[keep_index] = Some(table);
                }

                Err(KernelStoreError::FrameReleaseFailed(error))
            }
        }
    }
}

/// Builds the reservation set from every non-usable memory-map entry.
///
/// Usable memory is the only memory that the frame allocator manages. The
/// reservations repeat that decision as a safety net: a table allocation that
/// points into reserved memory is rejected even if the allocator is wrong.
fn build_reservations_into(
    set: &mut PhysicalRangeSet<MAX_RESERVED_RANGES>,
    response: *mut MemoryMapResponse,
) -> Result<(), KernelStoreError> {
    if response.is_null() {
        return Err(KernelStoreError::InvalidMemoryMapResponse);
    }

    // Safety: Limine filled this response before the kernel entry point. The
    // pointer is checked for null and the entry count is bounded below.
    let entry_count = unsafe { ptr::read_volatile(ptr::addr_of!((*response).entry_count)) };

    if entry_count == 0 || entry_count > MAX_MEMORY_MAP_ENTRIES as u64 {
        return Err(KernelStoreError::InvalidMemoryMapResponse);
    }

    // Safety: as above. The entry array belongs to the bootloader response.
    let entries = unsafe { ptr::read_volatile(ptr::addr_of!((*response).entries)) };

    if entries.is_null() {
        return Err(KernelStoreError::NullMemoryMapEntries);
    }

    set.clear();

    for index in 0..entry_count as usize {
        // Safety: `index` is below the validated entry count.
        let entry_pointer = unsafe { ptr::read_volatile(entries.add(index)) };

        if entry_pointer.is_null() {
            return Err(KernelStoreError::InvalidMemoryMapEntry {
                index: index as u64,
            });
        }

        // Safety: Limine filled every entry and the pointer is not null.
        let entry = unsafe { ptr::read_volatile(entry_pointer) };

        let memory_type =
            MemoryType::from_raw(entry.entry_type).ok_or(KernelStoreError::UnknownMemoryType {
                entry_type: entry.entry_type,
            })?;

        if memory_type == MemoryType::Usable {
            continue;
        }

        let range = PhysicalRange::new(entry.base, entry.length)
            .map_err(|_| KernelStoreError::InvalidReservationRange)?;

        set.insert(range)
            .map_err(|_| KernelStoreError::ReservationsFull)?;
    }

    Ok(())
}

/// Fills the shared reservation set once during single-core early boot.
///
/// Must be called after memory-map validation and before the first page-table
/// store. Calling it again while a store exists would invalidate shared
/// references, so later calls fail closed.
pub fn prepare_reservations(response: *mut MemoryMapResponse) -> Result<(), KernelStoreError> {
    // Safety: early boot is single-core and the flag is checked before any
    // shared reference to the static can exist.
    if RESERVATIONS_READY.load(Ordering::Acquire) {
        return Ok(());
    }

    // Safety: single-core early boot and no store has been created yet, so no
    // shared reference to the static exists while it is being filled.
    let set = unsafe { &mut *ptr::addr_of_mut!(RESERVATIONS) };
    build_reservations_into(set, response)?;
    RESERVATIONS_READY.store(true, Ordering::Release);
    Ok(())
}

/// Returns the prepared boot reservation set.
///
/// The set is immutable after [`prepare_reservations`] succeeds, so the
/// returned shared reference is valid for the rest of the boot.
pub fn reservations() -> Result<&'static PhysicalRangeSet<MAX_RESERVED_RANGES>, KernelStoreError> {
    if !RESERVATIONS_READY.load(Ordering::Acquire) {
        return Err(KernelStoreError::ReservationsNotPrepared);
    }

    // Safety: the ready flag is set only after the one-time fill, and the
    // static is never mutated again.
    Ok(unsafe { &*ptr::addr_of!(RESERVATIONS) })
}

/// Returns a diagnostic for an owned page-table failure.
pub fn describe_table_error(error: &PageTableError<KernelStoreError>) -> &'static str {
    match error {
        PageTableError::Store(store) => store.description(),
        other => other.description(),
    }
}

/// Reports a self-test failure and returns `false`.
fn fail(reason: &str) -> bool {
    unsafe {
        crate::serial::write_string("[MEMORY] Page-table store self-test failed: ");
        crate::serial::write_line(reason);
    }

    false
}

/// Exercises the store against the live memory map without switching CR3.
///
/// The test creates an empty page table, maps one 4 KiB page, translates it
/// through the same walker that the kernel uses, unmaps it and destroys the
/// table. It then verifies that every table frame was released and that the
/// allocator frame count is restored.
pub fn self_test(
    allocator: &mut FrameAllocator<'static>,
    _response: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
) -> bool {
    unsafe {
        crate::serial::write_line("[MEMORY] Page-table store self-test started.");
    }

    let reservations = match reservations() {
        Ok(reservations) => reservations,
        Err(error) => return fail(error.description()),
    };

    let width = match state.levels() {
        PagingLevels::Four => VirtualAddressWidth::FourLevel,
        PagingLevels::Five => VirtualAddressWidth::FiveLevel,
    };

    // Safety: early boot is single-core with interrupts disabled. The registry
    // is reset before the store uses it.
    let ownership = unsafe { &mut *ptr::addr_of_mut!(OWNERSHIP) };
    *ownership = PageTableOwnership::empty();

    let available_before = allocator.available_frames();

    let (owned_frames, levels) = {
        let mut pending_release = [None; MAX_PENDING_RELEASES];
        let store = match PageTableFrameStore::new(
            allocator,
            ownership,
            reservations,
            hhdm.offset,
            capabilities,
            width,
            &mut pending_release,
        ) {
            Ok(store) => store,
            Err(error) => return fail(error.description()),
        };

        let mut table = match OwnedPageTable::create(store, capabilities, state.levels()) {
            Ok(table) => table,
            Err(error) => return fail(describe_table_error(&error)),
        };

        let root = table.root();

        let test_address = match VirtualAddress::new(TEST_VIRTUAL_ADDRESS, width) {
            Ok(address) => address,
            Err(_) => return fail("the test virtual address is not canonical"),
        };

        if let Err(error) = table.map(
            test_address,
            root,
            PageSize::Size4KiB,
            nova_memory::paging::flags::PagePermissions::KERNEL_READ_EXECUTE,
        ) {
            return fail(describe_table_error(&error));
        }

        let owned_frames = table.store().owned_frames();

        let translation = {
            let mut reader = PageTableEntryReader::new(table.store_mut());

            translate(root, test_address, capabilities, state, &mut reader)
        };

        let translation = match translation {
            Ok(translation) => translation,
            Err(error) => return fail(error.description()),
        };

        if translation.physical_address.get() != root.get() {
            return fail("the translated address does not match the mapped frame");
        }

        if let Err(error) = table.unmap(test_address) {
            return fail(describe_table_error(&error));
        }

        let store = match table.destroy() {
            Ok(store) => store,
            Err(error) => return fail(describe_table_error(&error)),
        };

        if store.owned_frames() != 0 {
            return fail("the page-table ownership registry was not released");
        }

        (owned_frames, translation.levels_walked)
    };

    if allocator.available_frames() != available_before {
        return fail("the available frame count was not restored");
    }

    unsafe {
        crate::serial::write_string("[MEMORY] Owned page-table frames: ");
        crate::write_number(owned_frames as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[MEMORY] Page-table mapping levels: ");
        crate::write_number(levels as u64);
        crate::serial::write_line("");

        crate::serial::write_line("[MEMORY] Page-table store self-test passed.");
    }

    true
}
