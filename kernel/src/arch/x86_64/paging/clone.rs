//! Clone the Limine mappings that NOVA needs into an owned page table.
//!
//! The live page tables belong to Limine. K3.3-C copies the kernel image root
//! entry and the HHDM root entry into a new tree whose table pages are owned by
//! the kernel's page-table store. Leaf entries are copied unchanged, so the
//! kernel text, read-only data, stacks, HHDM and framebuffer keep the exact
//! attributes that Limine installed.
//!
//! This module does not write CR3 and does not load the new tree. The tree is
//! built, translated through the same walker that the kernel uses, and then
//! destroyed. Loading happens in a later milestone.

use core::ptr;

use nova_boot_protocol::MemoryMapResponse;
use nova_memory::HhdmSummary;
use nova_memory::address::{VirtualAddress, VirtualAddressWidth};
use nova_memory::frame::FrameAllocator;
use nova_memory::paging::levels::{PageTableLevel, PagingLevels};
use nova_memory::paging::ownership::PageTableOwnership;
use nova_memory::paging::reader::PageTableEntryReader;
use nova_memory::paging::table::OwnedPageTable;
use nova_memory::paging::walker::translate;

use super::capabilities::PagingSnapshot;
use super::reader::HhdmPageTableReader;
use super::store::{
    MAX_OWNED_TABLES, MAX_PENDING_RELEASES, PageTableFrameStore, build_reservations,
    describe_table_error,
};

/// Ownership registry for the boot-time clone test.
///
/// Early boot is single-core with interrupts disabled. The registry is reset
/// before the store uses it.
static mut CLONE_OWNERSHIP: PageTableOwnership<MAX_OWNED_TABLES> = PageTableOwnership::empty();

/// Returns the root index of one canonical address.
fn root_index(address: u64, level: PageTableLevel) -> u16 {
    ((address >> level.index_shift()) & 0x1ff) as u16
}

/// Reports a clone failure and returns `false`.
fn fail(reason: &str) -> bool {
    unsafe {
        crate::serial::write_string("[MEMORY] Mapping clone failed: ");
        crate::serial::write_line(reason);
    }

    false
}

/// Builds and verifies the owned mapping tree without switching CR3.
///
/// The source is Limine's live tree. Only the kernel image root entry and the
/// HHDM root entry are cloned. The result is checked against the source with
/// the read-only walker, then destroyed so the frame accounting can be checked
/// against the start of the test.
pub fn self_test(
    allocator: &mut FrameAllocator<'static>,
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> bool {
    unsafe {
        crate::serial::write_line("[MEMORY] Mapping clone started.");
    }

    let reservations = match build_reservations(memory_map) {
        Ok(reservations) => reservations,
        Err(error) => return fail(error.description()),
    };

    let width = match paging.state.levels() {
        PagingLevels::Four => VirtualAddressWidth::FourLevel,
        PagingLevels::Five => VirtualAddressWidth::FiveLevel,
    };

    let source_root = match paging.state.root_table_address(paging.capabilities) {
        Ok(root) => root,
        Err(error) => return fail(error.description()),
    };

    // Safety: Limine's response and page tables stay valid until the kernel
    // reclaims bootloader memory, which has not happened at this point.
    let mut source = match unsafe {
        HhdmPageTableReader::new(memory_map, hhdm.offset, paging.capabilities, width)
    } {
        Ok(reader) => reader,
        Err(error) => return fail(error.description()),
    };

    let root_level = paging.state.levels().root();
    let kernel_entry = crate::_start as *const () as u64;
    let kernel_index = root_index(kernel_entry, root_level);
    let hhdm_index = root_index(hhdm.offset, root_level);

    if kernel_index == hhdm_index {
        return fail("the kernel and HHDM share one root entry");
    }

    // Safety: early boot is single-core with interrupts disabled.
    let ownership = unsafe { &mut *ptr::addr_of_mut!(CLONE_OWNERSHIP) };
    *ownership = PageTableOwnership::empty();

    let available_before = allocator.available_frames();

    let (owned_frames, kernel_summary, hhdm_summary, checked) = {
        let mut pending_release = [None; MAX_PENDING_RELEASES];
        let store = match PageTableFrameStore::new(
            allocator,
            ownership,
            &reservations,
            hhdm.offset,
            paging.capabilities,
            width,
            &mut pending_release,
        ) {
            Ok(store) => store,
            Err(error) => return fail(error.description()),
        };

        let mut destination =
            match OwnedPageTable::create(store, paging.capabilities, paging.state.levels()) {
                Ok(table) => table,
                Err(error) => return fail(describe_table_error(&error)),
            };

        let kernel_summary =
            match destination.clone_root_entry(source_root, kernel_index, &mut source) {
                Ok(summary) => summary,
                Err(error) => return fail(error.description()),
            };

        let hhdm_summary = match destination.clone_root_entry(source_root, hhdm_index, &mut source)
        {
            Ok(summary) => summary,
            Err(error) => return fail(error.description()),
        };

        let destination_root = destination.root();
        let mut checked = 0u64;

        for address in [kernel_entry, hhdm.offset, hhdm.offset + 0x10_0000] {
            let virtual_address = match VirtualAddress::new(address, width) {
                Ok(address) => address,
                Err(_) => return fail("a verification address is not canonical"),
            };

            let source_translation = {
                let reader = match unsafe {
                    HhdmPageTableReader::new(memory_map, hhdm.offset, paging.capabilities, width)
                } {
                    Ok(reader) => reader,
                    Err(error) => return fail(error.description()),
                };
                let mut reader = PageTableEntryReader::new(reader);

                translate(
                    source_root,
                    virtual_address,
                    paging.capabilities,
                    paging.state,
                    &mut reader,
                )
            };

            let source_translation = match source_translation {
                Ok(translation) => translation,
                Err(error) => return fail(error.description()),
            };

            let destination_translation = {
                let mut reader = PageTableEntryReader::new(destination.store_mut());

                translate(
                    destination_root,
                    virtual_address,
                    paging.capabilities,
                    paging.state,
                    &mut reader,
                )
            };

            let destination_translation = match destination_translation {
                Ok(translation) => translation,
                Err(error) => return fail(error.description()),
            };

            if destination_translation.physical_address != source_translation.physical_address
                || destination_translation.page_size != source_translation.page_size
                || destination_translation.permissions != source_translation.permissions
            {
                return fail("the cloned translation does not match the source");
            }

            checked += 1;
        }

        let owned_frames = destination.store().owned_frames();

        let store = match destination.destroy() {
            Ok(store) => store,
            Err(error) => return fail(describe_table_error(&error)),
        };

        if store.owned_frames() != 0 {
            return fail("the clone ownership registry was not released");
        }

        (owned_frames, kernel_summary, hhdm_summary, checked)
    };

    if allocator.available_frames() != available_before {
        return fail("the available frame count was not restored");
    }

    unsafe {
        crate::serial::write_string("[MEMORY] Kernel root entry cloned: ");
        crate::write_number(kernel_summary.tables as u64);
        crate::serial::write_string(" tables, ");
        crate::write_number(kernel_summary.leaves as u64);
        crate::serial::write_line(" leaves.");

        crate::serial::write_string("[MEMORY] HHDM root entry cloned: ");
        crate::write_number(hhdm_summary.tables as u64);
        crate::serial::write_string(" tables, ");
        crate::write_number(hhdm_summary.leaves as u64);
        crate::serial::write_line(" leaves.");

        crate::serial::write_string("[MEMORY] Owned clone frames: ");
        crate::write_number(owned_frames as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[MEMORY] Cloned translations verified: ");
        crate::write_number(checked);
        crate::serial::write_line("");

        crate::serial::write_line("[MEMORY] Mapping clone complete.");
    }

    true
}
