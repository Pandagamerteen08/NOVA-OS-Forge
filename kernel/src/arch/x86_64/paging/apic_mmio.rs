//! Map APIC register windows as uncacheable device memory.
//!
//! The local APIC and every I/O APIC reported by the MADT receive one 4 KiB
//! page in the fixed APIC virtual window. The pages use PAT entry 4, which
//! early boot programs as uncacheable. Guard pages below and above the window
//! must stay unmapped.
//!
//! The tree is inactive when this module runs, so no TLB invalidation is
//! needed.

use nova_acpi::madt::Madt;
use nova_apic::{
    MAX_IO_APIC_WINDOWS, MMIO_GUARD_HIGH, MMIO_GUARD_LOW, io_window, local_window,
    validate_mmio_window,
};
use nova_boot_protocol::MemoryMapResponse;
use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::page::PageSize;
use nova_memory::paging::capabilities::{ActivePagingState, PagingCapabilities};
use nova_memory::paging::flags::{PageCacheMode, PagePermissions};
use nova_memory::paging::reader::PageTableEntryReader;
use nova_memory::paging::table::OwnedPageTable;
use nova_memory::paging::walker::translate;

use super::store::{PageTableFrameStore, describe_table_error};

/// Maps the local APIC and all I/O APIC windows.
///
/// Returns an error when a topology entry has an invalid physical address or
/// when a mapping or guard-page check fails.
pub fn install(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    topology: &Madt,
    memory_map: *mut MemoryMapResponse,
    width: VirtualAddressWidth,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
) -> Result<(), &'static str> {
    if topology.io_apics().len() > MAX_IO_APIC_WINDOWS {
        return Err("the MADT reports more I/O APICs than the APIC window can hold");
    }

    map_window(
        table,
        topology.local_apic_address(),
        local_window(),
        memory_map,
        width,
        capabilities,
    )?;

    for (index, io_apic) in topology.io_apics().iter().enumerate() {
        let virtual_address =
            io_window(index).ok_or("an I/O APIC index is outside the APIC window")?;

        map_window(
            table,
            io_apic.address as u64,
            virtual_address,
            memory_map,
            width,
            capabilities,
        )?;
    }

    verify_window(
        table,
        topology.local_apic_address(),
        local_window(),
        width,
        capabilities,
        state,
    )?;

    for (index, io_apic) in topology.io_apics().iter().enumerate() {
        let virtual_address =
            io_window(index).ok_or("an I/O APIC index is outside the APIC window")?;

        verify_window(
            table,
            io_apic.address as u64,
            virtual_address,
            width,
            capabilities,
            state,
        )?;
    }

    verify_guard(table, MMIO_GUARD_LOW, width, capabilities, state)?;
    verify_guard(table, MMIO_GUARD_HIGH, width, capabilities, state)?;

    Ok(())
}

/// Maps one physical APIC window at one virtual address.
fn map_window(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    physical: u64,
    virtual_address: u64,
    memory_map: *mut MemoryMapResponse,
    width: VirtualAddressWidth,
    capabilities: PagingCapabilities,
) -> Result<(), &'static str> {
    validate_mmio_window(physical, capabilities.physical_address_bits)
        .map_err(|error| error.description())?;

    // An APIC MMIO address is often outside every memory-map entry, like a
    // PCI MMIO hole. Reject any overlap with RAM or firmware-owned state,
    // including a partial entry that intersects the page; a malformed map
    // pointer or overflowing entry is still an error.
    if crate::arch::x86_64::acpi::page_overlaps_protected_memory(memory_map, physical)
        .map_err(|_| "an APIC window memory-map check failed")?
    {
        return Err("an APIC window overlaps RAM or firmware-owned memory");
    }

    let virtual_address = VirtualAddress::new(virtual_address, width)
        .map_err(|_| "an APIC window is not canonical")?;
    let physical_address = PhysicalAddress::new(physical, capabilities.physical_address_bits)
        .map_err(|_| "an APIC window is outside the physical address range")?;

    table
        .map_with_cache_mode(
            virtual_address,
            physical_address,
            PageSize::Size4KiB,
            PagePermissions::KERNEL_READ_WRITE,
            PageCacheMode::Uncacheable,
        )
        .map_err(|error| describe_table_error(&error))?;

    Ok(())
}

/// Checks that one APIC window translates with the requested physical address
/// and the uncacheable PAT bit.
fn verify_window(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    physical: u64,
    virtual_address: u64,
    width: VirtualAddressWidth,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
) -> Result<(), &'static str> {
    let address = VirtualAddress::new(virtual_address, width)
        .map_err(|_| "an APIC window is not canonical")?;
    let root = table.root();
    let mut reader = PageTableEntryReader::new(table.store_mut());

    let translation = translate(root, address, capabilities, state, &mut reader)
        .map_err(|_| "an APIC window does not translate")?;

    if translation.physical_address.get() != physical {
        return Err("an APIC window translates to the wrong physical address");
    }

    if !translation.pat {
        return Err("an APIC window does not use the PAT bit");
    }

    if translation.leaf_entry.raw() & 0x18 != 0 {
        return Err("an APIC window has PWT or PCD set");
    }

    if !translation.permissions.writable {
        return Err("an APIC window is not writable");
    }

    if translation.page_size != PageSize::Size4KiB {
        return Err("an APIC window is not mapped with a 4 KiB page");
    }

    Ok(())
}

/// Checks that one guard page is absent.
fn verify_guard(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    virtual_address: u64,
    width: VirtualAddressWidth,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
) -> Result<(), &'static str> {
    let address = VirtualAddress::new(virtual_address, width)
        .map_err(|_| "an APIC guard is not canonical")?;
    let root = table.root();
    let mut reader = PageTableEntryReader::new(table.store_mut());

    if translate(root, address, capabilities, state, &mut reader).is_ok() {
        return Err("an APIC guard page is mapped");
    }

    Ok(())
}
