//! PCI Express Enhanced Configuration Access Mechanism (ECAM) access.
//!
//! The validated MCFG describes one or more ECAM regions. This module maps one
//! 1 MiB bus window at a fixed virtual address, reads real configuration space
//! through the uncacheable mapping, remaps the window for the next bus, and
//! unmaps it after the probe. It never maps the complete ECAM aperture and never
//! writes configuration space.
//!
//! The window is opened on the active NOVA-owned tree. It lives between two
//! guard pages and is unmapped after the probe. Legacy PCI Configuration
//! Mechanism #1 remains available as the fallback.

use core::cell::Cell;
use core::ptr;

use nova_acpi::mcfg::{EcamRegion, Mcfg};
use nova_boot_protocol::MemoryMapResponse;
use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::page::PageSize;
use nova_memory::paging::flags::{PageCacheMode, PagePermissions};
use nova_memory::paging::levels::PagingLevels;
use nova_memory::paging::reader::PageTableEntryReader;
use nova_memory::paging::table::OwnedPageTable;
use nova_memory::paging::walker::translate;
use nova_memory::{MemoryType, PAGE_SIZE};

use crate::drivers::pci::{ConfigAccess, MAX_PCI_DEVICES, PciDevice, PciScanSummary, scan_bus};

use super::paging::capabilities::PagingSnapshot;
use super::paging::store::{PageTableFrameStore, describe_table_error};
use super::paging::tlb;

/// Fixed virtual base for one ECAM bus window.
pub const WINDOW_BASE: u64 = 0xffff_b000_0000_0000;

/// Number of 4 KiB pages in one 1 MiB bus window.
pub const WINDOW_PAGES: usize = 256;

/// Size of one ECAM bus window in bytes.
pub const WINDOW_BYTES: u64 = WINDOW_PAGES as u64 * PAGE_SIZE;

/// Guard page below the window.
pub const GUARD_LOW: u64 = WINDOW_BASE - PAGE_SIZE;

/// Guard page above the window.
pub const GUARD_HIGH: u64 = WINDOW_BASE + WINDOW_BYTES;

/// ECAM inventory kept for the comparison with legacy enumeration.
static mut INVENTORY: [PciDevice; MAX_PCI_DEVICES] = [PciDevice::EMPTY; MAX_PCI_DEVICES];

/// Number of ECAM devices stored in the inventory.
static mut INVENTORY_COUNT: usize = 0;

/// Number of devices that ECAM reported, including a truncated tail.
static mut TOTAL_FOUND: usize = 0;

/// Number of 32-bit configuration reads issued through ECAM.
static mut READS: u64 = 0;

/// True when the probe completed and the inventory is valid.
static mut PROBED: bool = false;

/// Probes every validated ECAM region and reads real configuration space.
///
/// Failures are reported and do not stop boot. The legacy path remains the
/// fallback. Every page of a bus window is checked against the memory map
/// before it is mapped.
pub fn probe(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    mcfg: &Mcfg,
    memory_map: *mut MemoryMapResponse,
    paging: PagingSnapshot,
) {
    unsafe {
        crate::serial::write_line("[ECAM] PCI Express configuration probe started.");
        crate::serial::write_string("[ECAM] ECAM regions: ");
        crate::write_number(mcfg.regions().len() as u64);
        crate::serial::write_line(".");
    }

    let mut inventory = [PciDevice::EMPTY; MAX_PCI_DEVICES];
    let mut summary = PciScanSummary::default();
    let mut reads = 0u64;
    let mut buses = 0u64;
    let mut window_reported = false;
    let mut window_mapped = false;

    for (index, region) in mcfg.regions().iter().enumerate() {
        report_region(index, region);

        for bus in region.first_bus()..=region.last_bus() {
            if window_mapped {
                if let Err(reason) = remap_window(table, region, bus, memory_map, paging) {
                    if let Err(cleanup) = unmap_window(table, paging) {
                        fail("the ECAM remap failed and the window could not be unmapped");
                        fail(cleanup);
                    } else {
                        fail(reason);
                    }

                    return;
                }
            } else {
                if let Err(reason) = map_window(table, region, bus, memory_map, paging) {
                    fail(reason);
                    return;
                }

                window_mapped = true;
            }

            if !window_reported {
                unsafe {
                    crate::serial::write_string("[ECAM] Bus window mapped at ");
                    crate::write_hex_u64(WINDOW_BASE);
                    crate::serial::write_line(", 1 MiB, uncacheable.");
                }

                window_reported = true;
            }

            let access = WindowAccess {
                base: WINDOW_BASE,
                bus,
                reads: Cell::new(0),
            };

            scan_bus(&access, region.segment(), bus, &mut inventory, &mut summary);
            reads += access.reads.get();
            buses += 1;
        }
    }

    if window_mapped {
        if let Err(reason) = unmap_window(table, paging) {
            fail(reason);
            return;
        }

        unsafe {
            crate::serial::write_line("[ECAM] Window unmapped.");
        }
    }

    if let Err(reason) = verify_unmapped(table, paging) {
        fail(reason);
        return;
    }

    // Safety: early boot is single-core and these statics are written once.
    unsafe {
        let destination = &mut *ptr::addr_of_mut!(INVENTORY);
        destination.copy_from_slice(&inventory);
        INVENTORY_COUNT = summary.stored_count;
        TOTAL_FOUND = summary.total_found;
        READS = reads;
        PROBED = true;
    }

    unsafe {
        crate::serial::write_string("[ECAM] Buses scanned: ");
        crate::write_number(buses);
        crate::serial::write_line(".");

        crate::serial::write_string("[ECAM] Configuration reads: ");
        crate::write_number(reads);
        crate::serial::write_line(".");

        crate::serial::write_string("[ECAM] Devices discovered: ");
        crate::write_number(summary.total_found as u64);
        crate::serial::write_line(".");

        if summary.truncated {
            crate::serial::write_line("[ECAM] WARNING: ECAM inventory capacity reached.");
        }

        for device in &inventory[..summary.stored_count] {
            report_device(device);
        }

        crate::serial::write_line("[ECAM] Enumeration complete.");
        crate::serial::write_line("[ECAM] Legacy PCI access remains available.");
    }
}

/// Compares the ECAM inventory with the legacy inventory.
///
/// Both paths must see the same segment, bus, device, function and identity.
/// The comparison is reported and does not change either inventory.
pub fn report_comparison(legacy: &[PciDevice], legacy_count: usize) {
    // Safety: the probe writes these statics once before this call.
    let probed = unsafe { PROBED };

    if !probed {
        unsafe {
            crate::serial::write_line("[ECAM] Legacy comparison skipped: no validated ECAM probe.");
        }

        return;
    }

    // Safety: the inventory is valid after a completed probe.
    let inventory = unsafe { &*ptr::addr_of!(INVENTORY) };
    let count = unsafe { INVENTORY_COUNT };
    let mut matched = 0usize;
    let mut mismatched = 0usize;
    let mut only_legacy = 0usize;
    let mut only_ecam = 0usize;

    for legacy_device in &legacy[..legacy_count] {
        match inventory[..count]
            .iter()
            .find(|device| device.address == legacy_device.address)
        {
            Some(ecam_device) if ecam_device == legacy_device => matched += 1,
            Some(_) => {
                mismatched += 1;
                report_difference("mismatch", legacy_device);
            }
            None => {
                only_legacy += 1;
                report_difference("only in legacy", legacy_device);
            }
        }
    }

    for ecam_device in &inventory[..count] {
        if !legacy[..legacy_count]
            .iter()
            .any(|device| device.address == ecam_device.address)
        {
            only_ecam += 1;
            report_difference("only in ECAM", ecam_device);
        }
    }

    unsafe {
        crate::serial::write_string("[ECAM] Legacy comparison: ");
        crate::write_number(matched as u64);
        crate::serial::write_string(" matched, ");
        crate::write_number(mismatched as u64);
        crate::serial::write_string(" mismatched, ");
        crate::write_number(only_legacy as u64);
        crate::serial::write_string(" only in legacy, ");
        crate::write_number(only_ecam as u64);
        crate::serial::write_line(" only in ECAM.");

        crate::serial::write_string("[ECAM] Devices found by both paths: ");
        crate::write_number(matched as u64);
        crate::serial::write_string(" of ");
        crate::write_number(legacy_count as u64);
        crate::serial::write_line(" legacy devices.");

        if matched == legacy_count && mismatched == 0 && only_legacy == 0 && only_ecam == 0 {
            crate::serial::write_line("[ECAM] Legacy comparison passed.");
        } else {
            crate::serial::write_line("[ECAM] Legacy comparison failed.");
        }
    }
}

/// Reads one 32-bit register through the mapped bus window.
struct WindowAccess {
    base: u64,
    bus: u8,
    reads: Cell<u64>,
}

impl ConfigAccess for WindowAccess {
    fn read_u32(&self, bus: u8, device: u8, function: u8, offset: u8) -> u32 {
        self.reads.set(self.reads.get().saturating_add(1));

        if bus != self.bus || device >= 32 || function >= 8 || offset & 3 != 0 {
            return 0xffff_ffff;
        }

        let offset = ((device as u64) << 15) | ((function as u64) << 12) | (offset as u64 & 0xffc);

        let Some(address) = self.base.checked_add(offset) else {
            return 0xffff_ffff;
        };

        // Safety: the bus window is mapped read-only and uncacheable, the
        // device, function and alignment were checked, and the offset stays
        // inside the 1 MiB window. Volatile access keeps the compiler from
        // folding or reordering MMIO reads.
        unsafe { ptr::read_volatile(address as *const u32) }
    }
}

/// Maps the first 1 MiB bus window after checking every page.
fn map_window(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    region: &EcamRegion,
    bus: u8,
    memory_map: *mut MemoryMapResponse,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    let base = bus_base(region, bus)?;
    let width = virtual_width(paging)?;
    let bits = paging.capabilities.physical_address_bits;

    validate_bus_pages(base, memory_map, paging)?;

    for page in 0..WINDOW_PAGES {
        let virtual_address = window_page(page, width)?;
        let physical = base
            .checked_add(page as u64 * PAGE_SIZE)
            .ok_or("an ECAM bus range overflows")?;
        let physical_address = PhysicalAddress::new(physical, bits)
            .map_err(|_| "an ECAM page is outside the physical address range")?;

        if let Err(error) = table.map_with_cache_mode(
            virtual_address,
            physical_address,
            PageSize::Size4KiB,
            PagePermissions::KERNEL_READ_ONLY,
            PageCacheMode::Uncacheable,
        ) {
            let reason = describe_table_error(&error);

            return match unmap_pages(table, page, paging) {
                Ok(()) => Err(reason),
                Err(_) => Err("the ECAM mapping rollback failed"),
            };
        }
    }

    match verify_mapping(table, base, paging) {
        Ok(()) => Ok(()),
        Err(reason) => match unmap_window(table, paging) {
            Ok(()) => Err(reason),
            Err(_) => Err("ECAM verification failed and the window could not be unmapped"),
        },
    }
}

/// Points the existing window at a different bus by remapping its leaves.
///
/// The window stays mapped, so the page-table structure is reused. Each leaf
/// is changed in place and its cached translation is invalidated.
fn remap_window(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    region: &EcamRegion,
    bus: u8,
    memory_map: *mut MemoryMapResponse,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    let base = bus_base(region, bus)?;
    let width = virtual_width(paging)?;
    let bits = paging.capabilities.physical_address_bits;

    validate_bus_pages(base, memory_map, paging)?;

    for page in 0..WINDOW_PAGES {
        let virtual_address = window_page(page, width)?;
        let physical = base
            .checked_add(page as u64 * PAGE_SIZE)
            .ok_or("an ECAM bus range overflows")?;
        let physical_address = PhysicalAddress::new(physical, bits)
            .map_err(|_| "an ECAM page is outside the physical address range")?;

        table
            .remap_4k(
                virtual_address,
                physical_address,
                PagePermissions::KERNEL_READ_ONLY,
                PageCacheMode::Uncacheable,
            )
            .map_err(|error| describe_table_error(&error))?;

        // The tree is active. The leaf changed after the previous bus scan.
        tlb::invalidate_page(virtual_address);
    }

    verify_mapping(table, base, paging)
}

/// Returns the physical base of one bus window.
fn bus_base(region: &EcamRegion, bus: u8) -> Result<u64, &'static str> {
    region
        .bus_base(bus)
        .ok_or("a bus is outside its ECAM region")
}

/// Checks every page of one bus window against the physical width and map.
fn validate_bus_pages(
    base: u64,
    memory_map: *mut MemoryMapResponse,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    let bits = paging.capabilities.physical_address_bits;

    for page in 0..WINDOW_PAGES {
        let physical = base
            .checked_add(page as u64 * PAGE_SIZE)
            .ok_or("an ECAM bus range overflows")?;

        PhysicalAddress::new(physical, bits)
            .map_err(|_| "an ECAM page is outside the physical address range")?;

        let kind = super::acpi::page_kind(memory_map, physical)?;

        if !matches!(kind, MemoryType::Reserved | MemoryType::ReservedMapped) {
            return Err("an ECAM page is not reserved memory");
        }
    }

    Ok(())
}

/// Checks every window page: physical address, PAT, read-only and 4 KiB.
fn verify_mapping(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    base: u64,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    let width = virtual_width(paging)?;

    for page in 0..WINDOW_PAGES {
        let address = window_page(page, width)?;
        let expected = base
            .checked_add(page as u64 * PAGE_SIZE)
            .ok_or("an ECAM page address overflows")?;
        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());

        let translation = translate(
            root,
            address,
            paging.capabilities,
            paging.state,
            &mut reader,
        )
        .map_err(|_| "the ECAM window does not translate")?;

        if translation.physical_address.get() != expected {
            return Err("the ECAM window maps the wrong physical page");
        }

        if !translation.pat {
            return Err("the ECAM window is not uncacheable");
        }

        if translation.permissions.writable {
            return Err("the ECAM window is writable");
        }

        if translation.permissions.executable {
            return Err("the ECAM window is executable");
        }

        if translation.page_size != PageSize::Size4KiB {
            return Err("the ECAM window is not a 4 KiB mapping");
        }
    }

    Ok(())
}

/// Unmaps the complete bus window and invalidates each cached translation.
fn unmap_window(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    unmap_pages(table, WINDOW_PAGES, paging)
}

/// Unmaps the first `count` window pages and invalidates them.
///
/// Every page is attempted even when one unmap fails, so a cleanup error does
/// not leave later window pages silently mapped. Each invalidation follows the
/// page-table change as required by the TLB contract.
fn unmap_pages(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    count: usize,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    let width = virtual_width(paging)?;
    let mut first_error = None;

    for page in 0..count {
        let address = window_page(page, width)?;

        match table.unmap(address) {
            Ok(_) => {
                tlb::invalidate_page(address);

                if table.has_pending_cleanup()
                    && let Err(error) = table.retry_pending_cleanup()
                    && first_error.is_none()
                {
                    first_error = Some(describe_table_error(&error));
                }
            }
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(describe_table_error(&error));
                }
            }
        }
    }

    if table.has_pending_cleanup() && first_error.is_none() {
        first_error = Some("the ECAM page-table cleanup remains pending");
    }

    match first_error {
        Some(reason) => Err(reason),
        None => Ok(()),
    }
}

/// Checks that the window and both guard pages are absent.
fn verify_unmapped(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    let width = virtual_width(paging)?;

    for address in [GUARD_LOW, WINDOW_BASE, GUARD_HIGH] {
        let virtual_address = VirtualAddress::new(address, width)
            .map_err(|_| "an ECAM guard page is not canonical")?;
        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());

        if translate(
            root,
            virtual_address,
            paging.capabilities,
            paging.state,
            &mut reader,
        )
        .is_ok()
        {
            return Err("an ECAM window or guard page is still mapped");
        }
    }

    Ok(())
}

/// Returns the virtual-address width for the active paging mode.
fn virtual_width(paging: PagingSnapshot) -> Result<VirtualAddressWidth, &'static str> {
    match paging.state.levels() {
        PagingLevels::Four => Ok(VirtualAddressWidth::FourLevel),
        PagingLevels::Five => Ok(VirtualAddressWidth::FiveLevel),
    }
}

/// Returns the virtual address of one window page.
fn window_page(page: usize, width: VirtualAddressWidth) -> Result<VirtualAddress, &'static str> {
    let offset = (page as u64)
        .checked_mul(PAGE_SIZE)
        .ok_or("the ECAM window offset overflows")?;
    let address = WINDOW_BASE
        .checked_add(offset)
        .ok_or("the ECAM window address overflows")?;

    VirtualAddress::new(address, width).map_err(|_| "the ECAM window is not canonical")
}

/// Prints one region description.
fn report_region(index: usize, region: &EcamRegion) {
    unsafe {
        crate::serial::write_string("[ECAM] Region ");
        crate::write_number(index as u64);
        crate::serial::write_string(": segment ");
        crate::write_number(region.segment() as u64);
        crate::serial::write_string(" buses ");
        crate::write_number(region.first_bus() as u64);
        crate::serial::write_string("..");
        crate::write_number(region.last_bus() as u64);
        crate::serial::write_string(" base ");
        crate::write_hex_u64(region.base());
        crate::serial::write_line(".");
    }
}

/// Prints one discovered ECAM device.
fn report_device(device: &PciDevice) {
    unsafe {
        crate::serial::write_string("[ECAM] ");
        write_address(device);
        crate::serial::write_string(" vendor=");
        crate::write_hex_u64(device.vendor_id as u64);
        crate::serial::write_string(" device=");
        crate::write_hex_u64(device.device_id as u64);
        crate::serial::write_string(" class=");
        crate::write_hex_u64(device.class_code as u64);
        crate::serial::write_string(" subclass=");
        crate::write_hex_u64(device.subclass as u64);
        crate::serial::write_string(" prog_if=");
        crate::write_hex_u64(device.programming_interface as u64);
        crate::serial::write_line(".");
    }
}

/// Prints one comparison difference.
fn report_difference(kind: &str, device: &PciDevice) {
    unsafe {
        crate::serial::write_string("[ECAM] ");
        crate::serial::write_string(kind);
        crate::serial::write_string(": ");
        write_address(device);
        crate::serial::write_string(" vendor=");
        crate::write_hex_u64(device.vendor_id as u64);
        crate::serial::write_string(" device=");
        crate::write_hex_u64(device.device_id as u64);
        crate::serial::write_line(".");
    }
}

/// Prints segment, bus, device and function.
fn write_address(device: &PciDevice) {
    unsafe {
        crate::write_number(device.address.segment as u64);
        crate::serial::write_string(":");
        crate::write_number(device.address.bus as u64);
        crate::serial::write_string(":");
        crate::write_number(device.address.device as u64);
        crate::serial::write_string(".");
        crate::write_number(device.address.function as u64);
    }
}

/// Reports a probe failure.
fn fail(reason: &str) {
    unsafe {
        crate::serial::write_string("[ECAM] Probe failed: ");
        crate::serial::write_line(reason);
    }
}
