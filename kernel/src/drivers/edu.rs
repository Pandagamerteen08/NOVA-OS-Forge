//! Bounded QEMU `edu` driver demonstration.
//!
//! The driver owns one claimed BAR while the test runs. It maps the BAR with
//! uncacheable read/write mappings, verifies the device ID and liveness
//! register, enables one MSI vector, triggers a real interrupt, acknowledges it
//! in the handler, restores the MSI capability and unmaps the BAR.
//!
//! This is a test driver for one QEMU device. It is not a general PCI driver
//! framework and it does not enable bus mastering.

use core::ptr;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use nova_boot_protocol::MemoryMapResponse;
use nova_memory::HhdmSummary;
use nova_memory::PAGE_SIZE;
use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::page::PageSize;
use nova_memory::paging::flags::{PageCacheMode, PagePermissions};
use nova_memory::paging::levels::PagingLevels;
use nova_memory::paging::reader::PageTableEntryReader;
use nova_memory::paging::table::OwnedPageTable;
use nova_memory::paging::walker::translate;

use crate::arch::x86_64::interrupts;
use crate::arch::x86_64::paging::capabilities::PagingSnapshot;
use crate::arch::x86_64::paging::store::{PageTableFrameStore, describe_table_error};
use crate::arch::x86_64::paging::tlb;
use crate::arch::x86_64::pci::LegacyPciConfig;
use crate::drivers::pci::{
    ConfigAccess, ConfigWrite, PciDevice, PciResource, ResourceType, disable_msi, enable_msi,
    find_msi_capability, restore_msi,
};
use nova_drivers::dma::{DmaConstraints, DmaLease, DmaRegion};

/// QEMU edu vendor ID.
pub const VENDOR_ID: u16 = 0x1234;

/// QEMU edu device ID.
pub const DEVICE_ID: u16 = 0x11e8;

/// Virtual base for the bounded mapping.
const WINDOW_BASE: u64 = 0xffff_d000_0000_0000;

/// Largest BAR this demonstration maps.
const MAX_BAR_BYTES: u64 = 16 * 1024 * 1024;

/// Bounded wait for one interrupt, in timestamp-counter cycles.
const INTERRUPT_TIMEOUT_CYCLES: u64 = 2_000_000_000;

/// Device identification register.
const REG_ID: u64 = 0x00;

/// Liveness register.
const REG_LIVENESS: u64 = 0x04;

/// Interrupt status register.
const REG_IRQ_STATUS: u64 = 0x24;

/// Interrupt raise register.
const REG_IRQ_RAISE: u64 = 0x60;

/// Interrupt acknowledge register.
const REG_IRQ_ACK: u64 = 0x64;

/// DMA source register.
const REG_DMA_SOURCE: u64 = 0x80;

/// DMA destination register.
const REG_DMA_DESTINATION: u64 = 0x88;

/// DMA count register.
const REG_DMA_COUNT: u64 = 0x90;

/// DMA command register.
const REG_DMA_COMMAND: u64 = 0x98;

/// Device-local DMA buffer offset.
const DMA_DEVICE_OFFSET: u64 = 0x40000;

/// Size of the device-local DMA buffer.
const DMA_BYTES: usize = 4096;

/// DMA command start bit.
const DMA_START: u32 = 0x1;

/// DMA command device-to-RAM bit.
const DMA_FROM_DEVICE: u32 = 0x2;

/// PCI command bus-master bit.
const PCI_COMMAND_BUS_MASTER: u16 = 0x4;

/// Expected low byte of the identification value (`edu`).
const ID_LOW_BYTE: u32 = 0xed;

/// Liveness test value.
const LIVENESS_VALUE: u32 = 0xa5a5_5a5a;

/// Device base published to the interrupt handler.
static EDU_BASE: AtomicU64 = AtomicU64::new(0);

/// Interrupt status observed by the handler.
static EDU_IRQ_STATUS: AtomicU32 = AtomicU32::new(0);

/// Interrupts observed by the handler.
static EDU_INTERRUPTS: AtomicU64 = AtomicU64::new(0);

/// Result of the bounded driver run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// The device passed every check.
    Passed,
    /// The device was detected but the test failed.
    Failed(&'static str),
}

/// Runs the bounded driver test for one claimed device resource.
///
/// The caller must have already matched the device and looked up BAR0. The
/// active page table must belong to the running address space and maskable
/// interrupts must be disabled on entry.
pub fn run(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    device: &PciDevice,
    resource: PciResource,
    memory_map: *mut MemoryMapResponse,
    paging: PagingSnapshot,
    hhdm: HhdmSummary,
    dma_physical: u64,
) -> Outcome {
    let size = match resource.mappable_size() {
        Ok(size) if size <= MAX_BAR_BYTES => size,
        Ok(_) => return Outcome::Failed("the BAR size is outside the supported range"),
        Err(error) => return Outcome::Failed(error.description()),
    };

    if resource.resource_type != ResourceType::Memory {
        return Outcome::Failed("BAR0 is not a memory BAR");
    }

    if !resource.base.is_multiple_of(PAGE_SIZE) || !size.is_multiple_of(PAGE_SIZE) {
        return Outcome::Failed("the BAR is not page aligned");
    }

    let pages = match usize::try_from(size / PAGE_SIZE) {
        Ok(pages) => pages,
        Err(_) => return Outcome::Failed("the BAR page count is invalid"),
    };

    if let Err(reason) = map_pages(table, resource.base, pages, memory_map, paging) {
        return Outcome::Failed(reason);
    }

    if let Err(reason) = verify_mapping(table, resource.base, pages, paging) {
        return fail_after_unmap(table, pages, paging, reason);
    }

    let base = WINDOW_BASE;

    // Safety: the pages are mapped uncacheable read/write and the offsets are
    // inside the claimed BAR.
    let id = unsafe { ptr::read_volatile((base + REG_ID) as *const u32) };

    if id & 0xff != ID_LOW_BYTE {
        return fail_after_unmap(
            table,
            pages,
            paging,
            "the edu identification register is invalid",
        );
    }

    unsafe {
        crate::serial::write_string("[DRIVER] edu ID: ");
        crate::write_hex_u64(u64::from(id));
        crate::serial::write_line("");
    }

    // Safety: same mapping and a writable device register.
    unsafe {
        ptr::write_volatile((base + REG_LIVENESS) as *mut u32, LIVENESS_VALUE);
        let value = ptr::read_volatile((base + REG_LIVENESS) as *const u32);

        if value != !LIVENESS_VALUE {
            return fail_after_unmap(table, pages, paging, "the edu liveness check failed");
        }

        crate::serial::write_string("[DRIVER] Liveness value: ");
        crate::write_hex_u64(u64::from(value));
        crate::serial::write_line("");
    }

    let Some(capability) = find_msi_capability(&LegacyPciConfig, device.address) else {
        return fail_after_unmap(table, pages, paging, "the device reports no MSI capability");
    };

    let vector = match interrupts::claim_driver_vector(edu_interrupt) {
        Ok(vector) => vector,
        Err(reason) => return fail_after_unmap(table, pages, paging, reason),
    };

    unsafe {
        crate::serial::write_string("[DRIVER] MSI vector: ");
        crate::write_hex_u64(u64::from(vector));
        crate::serial::write_line("");
    }

    // Publish the base before enabling MSI so the handler can acknowledge an
    // interrupt even when enable_msi fails partway through.
    EDU_BASE.store(base, Ordering::SeqCst);
    EDU_IRQ_STATUS.store(0, Ordering::SeqCst);
    EDU_INTERRUPTS.store(0, Ordering::SeqCst);

    let state = match unsafe {
        enable_msi(
            &LegacyPciConfig,
            device.address,
            capability,
            vector,
            interrupts::local_apic_id(),
        )
    } {
        Ok(state) => state,
        Err(reason) => {
            // A failed enable may still leave the source active. Retry the
            // mask and retain the vector and BAR if it cannot be proven off.
            let masked =
                unsafe { disable_msi(&LegacyPciConfig, device.address, capability) }.is_ok();

            if !masked {
                // Keep EDU_BASE, the handler and the mapping so an active
                // source can still be acknowledged.
                return Outcome::Failed("MSI enable failed and could not be masked; BAR retained");
            }

            EDU_BASE.store(0, Ordering::SeqCst);
            let release = interrupts::release_driver_vector();
            let cleanup = unmap_pages(table, pages, paging);

            if let Err(error) = release {
                return Outcome::Failed(error);
            }

            if cleanup.is_err() {
                return Outcome::Failed("MSI enable failed and the BAR could not be unmapped");
            }

            return Outcome::Failed(reason);
        }
    };

    // Safety: the device register accepts 4-byte writes and the handler is
    // installed. Interrupts are enabled only for the bounded wait.
    unsafe {
        ptr::write_volatile((base + REG_IRQ_RAISE) as *mut u32, 1);
        core::arch::asm!("sti", options(nomem, nostack));
    }

    let start = interrupts::read_tsc();
    let mut received = false;

    while interrupts::read_tsc().wrapping_sub(start) <= INTERRUPT_TIMEOUT_CYCLES {
        if EDU_INTERRUPTS.load(Ordering::SeqCst) != 0 {
            received = true;
            break;
        }

        core::hint::spin_loop();
    }

    unsafe {
        core::arch::asm!("cli", options(nomem, nostack));
    }

    let count = EDU_INTERRUPTS.load(Ordering::SeqCst);
    let status = EDU_IRQ_STATUS.load(Ordering::SeqCst);

    // Mask MSI before the vector and the mapping are released, even when the
    // wait timed out. A restore failure is followed by a forced disable.
    let restore = unsafe { restore_msi(&LegacyPciConfig, device.address, state) };

    // Always finish with the enable bit clear. Restoring the saved fields can
    // re-enable MSI when firmware left it enabled, which would point at a gate
    // that is about to be removed.
    let msi_masked = unsafe { disable_msi(&LegacyPciConfig, device.address, capability) }.is_ok();

    if !msi_masked {
        // The MSI source may still be active. Retain the handler and mapping
        // instead of unmapping memory that the device can still write to.
        return Outcome::Failed("MSI could not be masked; BAR and vector retained");
    }

    // Safety: the mapping is still present and the device source is masked.
    unsafe {
        ptr::write_volatile((base + REG_IRQ_ACK) as *mut u32, u32::MAX);
    }

    EDU_BASE.store(0, Ordering::SeqCst);

    let release = interrupts::release_driver_vector();

    unsafe {
        crate::serial::write_string("[DRIVER] Interrupts observed: ");
        crate::write_number(count);
        crate::serial::write_string(", IRQ status: ");
        crate::write_hex_u64(u64::from(status));
        crate::serial::write_line("");
    }

    if let Err(reason) = restore {
        return match unmap_pages(table, pages, paging) {
            Ok(()) => Outcome::Failed(reason),
            Err(_) => Outcome::Failed("the MSI restore failed and the BAR could not be unmapped"),
        };
    }

    if let Err(reason) = release {
        return match unmap_pages(table, pages, paging) {
            Ok(()) => Outcome::Failed(reason),
            Err(_) => Outcome::Failed("the IRQ release failed and the BAR could not be unmapped"),
        };
    }

    // The MSI source is masked and the mapping is still active. The bounded DMA
    // check runs with bus mastering enabled only for the two transfers.
    let dma = run_dma(device, base, dma_physical, hhdm);
    let unmap = unmap_pages(table, pages, paging);

    if let Err(reason) = unmap {
        return Outcome::Failed(reason);
    }

    if let Err(reason) = dma {
        return Outcome::Failed(reason);
    }

    if !received {
        return Outcome::Failed("no edu interrupt arrived before the timeout");
    }

    if status == 0 {
        return Outcome::Failed("the interrupt handler did not acknowledge the device");
    }

    Outcome::Passed
}

/// Runs two bounded DMA transfers through the device-local buffer.
///
/// The source/destination buffer is one allocated physical frame that the
/// caller keeps alive. Bus mastering is enabled only around the transfers and
/// the original command register is restored afterwards. A timeout halts: the
/// frame must never be freed while the device can still access it.
fn run_dma(
    device: &PciDevice,
    base: u64,
    physical: u64,
    hhdm: HhdmSummary,
) -> Result<(), &'static str> {
    let constraints = DmaConstraints::new(0xffff_ffff, DMA_BYTES, PAGE_SIZE);
    let region =
        DmaRegion::new(physical, DMA_BYTES, constraints).map_err(|error| error.description())?;
    let mut lease = DmaLease::new(region);
    let virtual_address = hhdm
        .offset
        .checked_add(region.physical())
        .ok_or("the DMA buffer HHDM address overflows")?;

    unsafe {
        crate::serial::write_string("[DMA] Buffer physical: ");
        crate::write_hex_u64(region.physical());
        crate::serial::write_line("");
    }

    // Fill the RAM buffer before the device reads it.
    for offset in 0..DMA_BYTES {
        let value = (offset as u8).wrapping_mul(37).wrapping_add(0x5a);

        // Safety: the HHDM maps the allocated frame read/write.
        unsafe {
            ptr::write_volatile((virtual_address + offset as u64) as *mut u8, value);
        }
    }

    core::sync::atomic::fence(Ordering::SeqCst);

    let command = (LegacyPciConfig.read_u32(
        device.address.bus,
        device.address.device,
        device.address.function,
        0x04,
    ) & 0xffff) as u16;
    let bus_master_already_enabled = command & PCI_COMMAND_BUS_MASTER != 0;

    // Start from a known masked state so the test proves its own controlled
    // enable. The original command value is restored at the end.
    if bus_master_already_enabled {
        // Safety: this test owns the device and restores the command register.
        unsafe {
            LegacyPciConfig.write_u16(
                device.address.bus,
                device.address.device,
                device.address.function,
                0x04,
                command & !PCI_COMMAND_BUS_MASTER,
            );
        }

        let after = (LegacyPciConfig.read_u32(
            device.address.bus,
            device.address.device,
            device.address.function,
            0x04,
        ) & 0xffff) as u16;

        if after & PCI_COMMAND_BUS_MASTER != 0 {
            return Err("the bus-master disable bit did not clear");
        }
    }

    // Safety: this test owns the device and restores the command register.
    unsafe {
        LegacyPciConfig.write_u16(
            device.address.bus,
            device.address.device,
            device.address.function,
            0x04,
            command | PCI_COMMAND_BUS_MASTER,
        );
    }

    let after = (LegacyPciConfig.read_u32(
        device.address.bus,
        device.address.device,
        device.address.function,
        0x04,
    ) & 0xffff) as u16;

    if after & PCI_COMMAND_BUS_MASTER == 0 {
        // Restore the saved command before reporting a failed enable.
        unsafe {
            LegacyPciConfig.write_u16(
                device.address.bus,
                device.address.device,
                device.address.function,
                0x04,
                command,
            );
        }

        return Err("the bus-master enable bit did not set");
    }

    if let Err(error) = lease.begin() {
        // No device command was issued. Restore the command register before
        // the caller can release the frame.
        unsafe {
            LegacyPciConfig.write_u16(
                device.address.bus,
                device.address.device,
                device.address.function,
                0x04,
                command,
            );
        }

        if (LegacyPciConfig.read_u32(
            device.address.bus,
            device.address.device,
            device.address.function,
            0x04,
        ) & 0xffff) as u16
            != command
        {
            unsafe {
                crate::serial::write_line("[DMA] Bus-master restore failed; halting.");
            }

            crate::halt();
        }

        return Err(error.description());
    }

    let result = dma_round_trip(base, region.physical(), virtual_address);

    // Both device commands have ended (a timeout halts before this point), so
    // the buffer may move to Complete even when the data check failed. Keep
    // the state transition independent of the transfer result so bus-master
    // restoration always follows it.
    let bookkeeping = match lease.complete() {
        Ok(()) => lease
            .release()
            .map(|_| ())
            .map_err(|error| error.description()),
        Err(error) => Err(error.description()),
    };
    let result = result.and(bookkeeping);

    // Safety: the device is quiescent after a completed or failed transfer.
    unsafe {
        LegacyPciConfig.write_u16(
            device.address.bus,
            device.address.device,
            device.address.function,
            0x04,
            command,
        );
    }

    let after = (LegacyPciConfig.read_u32(
        device.address.bus,
        device.address.device,
        device.address.function,
        0x04,
    ) & 0xffff) as u16;

    if after != command {
        unsafe {
            crate::serial::write_line("[DMA] Bus-master restore failed; halting.");
        }

        crate::halt();
    }

    unsafe {
        crate::serial::write_string("[DMA] Bus master restored: ");
        crate::serial::write_line(if bus_master_already_enabled {
            "original state retained."
        } else {
            "disabled."
        });
    }

    result
}

/// Performs the RAM-to-device and device-to-RAM transfers.
fn dma_round_trip(base: u64, physical: u64, virtual_address: u64) -> Result<(), &'static str> {
    // Safety: the BAR mapping is active and the DMA registers accept 64-bit
    // accesses. The RAM address was validated below 4 GiB and aligned.
    unsafe {
        ptr::write_volatile((base + REG_DMA_SOURCE) as *mut u64, physical);
        ptr::write_volatile((base + REG_DMA_DESTINATION) as *mut u64, DMA_DEVICE_OFFSET);
        ptr::write_volatile((base + REG_DMA_COUNT) as *mut u64, DMA_BYTES as u64);
        core::sync::atomic::fence(Ordering::SeqCst);
        ptr::write_volatile((base + REG_DMA_COMMAND) as *mut u32, DMA_START);
    }

    wait_for_dma(base)?;

    unsafe {
        crate::serial::write_line("[DMA] To-device completion: passed.");
    }

    // Clear the CPU buffer so the second transfer must fill it from the device.
    for offset in 0..DMA_BYTES {
        // Safety: the same HHDM frame remains allocated.
        unsafe {
            ptr::write_volatile((virtual_address + offset as u64) as *mut u8, 0);
        }
    }

    core::sync::atomic::fence(Ordering::SeqCst);

    // Safety: same validated buffer and device register widths.
    unsafe {
        ptr::write_volatile((base + REG_DMA_SOURCE) as *mut u64, DMA_DEVICE_OFFSET);
        ptr::write_volatile((base + REG_DMA_DESTINATION) as *mut u64, physical);
        ptr::write_volatile((base + REG_DMA_COUNT) as *mut u64, DMA_BYTES as u64);
        core::sync::atomic::fence(Ordering::SeqCst);
        ptr::write_volatile(
            (base + REG_DMA_COMMAND) as *mut u32,
            DMA_START | DMA_FROM_DEVICE,
        );
    }

    wait_for_dma(base)?;

    unsafe {
        crate::serial::write_line("[DMA] From-device completion: passed.");
    }

    for offset in 0..DMA_BYTES {
        let expected = (offset as u8).wrapping_mul(37).wrapping_add(0x5a);
        // Safety: the same HHDM frame remains allocated.
        let actual = unsafe { ptr::read_volatile((virtual_address + offset as u64) as *const u8) };

        if actual != expected {
            return Err("the DMA round-trip data does not match");
        }
    }

    unsafe {
        crate::serial::write_string("[DMA] Round-trip verified: ");
        crate::write_number(DMA_BYTES as u64);
        crate::serial::write_line(" bytes.");
    }

    Ok(())
}

/// Waits for the device to clear the DMA start bit.
fn wait_for_dma(base: u64) -> Result<(), &'static str> {
    let start = interrupts::read_tsc();

    loop {
        // Safety: the BAR mapping is active and the command register is
        // readable while the transfer runs.
        let command = unsafe { ptr::read_volatile((base + REG_DMA_COMMAND) as *const u32) };

        if command & DMA_START == 0 {
            return Ok(());
        }

        if interrupts::read_tsc().wrapping_sub(start) > INTERRUPT_TIMEOUT_CYCLES {
            // The device may still write to the frame. Never free it.
            unsafe {
                crate::serial::write_line("[DMA] Timeout; halting without releasing the buffer.");
            }

            crate::halt();
        }

        core::hint::spin_loop();
    }
}

/// Interrupt handler. Reads the device status and clears the raised bit.
fn edu_interrupt() {
    let base = EDU_BASE.load(Ordering::SeqCst);

    if base == 0 {
        return;
    }

    // Safety: the mapping lives until the handler is released and the base is
    // cleared before unmapping.
    let status = unsafe { ptr::read_volatile((base + REG_IRQ_STATUS) as *const u32) };

    if status != 0 {
        // Safety: the acknowledge register accepts 4-byte writes.
        unsafe {
            ptr::write_volatile((base + REG_IRQ_ACK) as *mut u32, status);
        }

        EDU_IRQ_STATUS.store(status, Ordering::SeqCst);
    }

    EDU_INTERRUPTS.fetch_add(1, Ordering::SeqCst);
}

/// Checks every page against the physical width and memory map.
fn validate_pages(
    base: u64,
    pages: usize,
    memory_map: *mut MemoryMapResponse,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    for page in 0..pages {
        let offset = (page as u64)
            .checked_mul(PAGE_SIZE)
            .ok_or("the BAR offset overflows")?;
        let physical = base
            .checked_add(offset)
            .ok_or("the BAR address overflows")?;

        PhysicalAddress::new(physical, paging.capabilities.physical_address_bits)
            .map_err(|_| "the BAR is outside the physical address range")?;

        if crate::arch::x86_64::acpi::page_overlaps_protected_memory(memory_map, physical)? {
            return Err("the BAR overlaps RAM or firmware-owned data");
        }
    }

    Ok(())
}

/// Maps every BAR page, then rolls back on failure.
fn map_pages(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    base: u64,
    pages: usize,
    memory_map: *mut MemoryMapResponse,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    let width = virtual_width(paging)?;

    validate_pages(base, pages, memory_map, paging)?;

    for page in 0..pages {
        let virtual_address = window_page(page, width)?;
        let offset = (page as u64)
            .checked_mul(PAGE_SIZE)
            .ok_or("the BAR offset overflows")?;
        let physical = base
            .checked_add(offset)
            .ok_or("the BAR address overflows")?;

        if let Err(error) = table.map_with_cache_mode(
            virtual_address,
            PhysicalAddress::new(physical, paging.capabilities.physical_address_bits)
                .map_err(|_| "the BAR page is outside the physical address range")?,
            PageSize::Size4KiB,
            PagePermissions::KERNEL_READ_WRITE,
            PageCacheMode::Uncacheable,
        ) {
            let reason = describe_table_error(&error);
            return match unmap_pages(table, page, paging) {
                Ok(()) => Err(reason),
                Err(_) => {
                    Err("the BAR mapping failed and the rollback could not unmap mapped pages")
                }
            };
        }
    }

    Ok(())
}

/// Checks every BAR page and both guard pages.
fn verify_mapping(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    base: u64,
    pages: usize,
    paging: PagingSnapshot,
) -> Result<(), &'static str> {
    let width = virtual_width(paging)?;

    for page in 0..pages {
        let address = window_page(page, width)?;
        let offset = (page as u64)
            .checked_mul(PAGE_SIZE)
            .ok_or("the BAR window length overflows")?;
        let expected = base
            .checked_add(offset)
            .ok_or("the BAR window address overflows")?;
        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());
        let translation = translate(
            root,
            address,
            paging.capabilities,
            paging.state,
            &mut reader,
        )
        .map_err(|_| "the BAR window does not translate")?;

        if translation.physical_address.get() != expected {
            return Err("the BAR window maps the wrong physical page");
        }

        if !translation.pat {
            return Err("the BAR window is not uncacheable");
        }

        if !translation.permissions.writable {
            return Err("the BAR window is not writable");
        }

        if translation.permissions.executable {
            return Err("the BAR window is executable");
        }

        if translation.page_size != PageSize::Size4KiB {
            return Err("the BAR window is not a 4 KiB mapping");
        }
    }

    let high = WINDOW_BASE
        .checked_add(
            (pages as u64)
                .checked_mul(PAGE_SIZE)
                .ok_or("the BAR window length overflows")?,
        )
        .ok_or("the BAR window address overflows")?;

    for address in [WINDOW_BASE - PAGE_SIZE, high] {
        let guard =
            VirtualAddress::new(address, width).map_err(|_| "a BAR guard page is not canonical")?;
        let root = table.root();
        let mut reader = PageTableEntryReader::new(table.store_mut());

        if translate(root, guard, paging.capabilities, paging.state, &mut reader).is_ok() {
            return Err("a BAR guard page is mapped");
        }
    }

    Ok(())
}

/// Attempts every unmap and returns the first error.
///
/// The page-table entry always changes before its TLB entry is invalidated.
/// Continuing after an error prevents later pages from remaining silently
/// mapped while preserving the first diagnostic.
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
        first_error = Some("the EDU page-table cleanup remains pending");
    }

    match first_error {
        Some(reason) => Err(reason),
        None => Ok(()),
    }
}

/// Unmaps the BAR after a failure and reports a cleanup error explicitly.
fn fail_after_unmap(
    table: &mut OwnedPageTable<PageTableFrameStore<'_>>,
    pages: usize,
    paging: PagingSnapshot,
    reason: &'static str,
) -> Outcome {
    match unmap_pages(table, pages, paging) {
        Ok(()) => Outcome::Failed(reason),
        Err(_) => Outcome::Failed("the BAR could not be unmapped during failure cleanup"),
    }
}

/// Returns the virtual address of one page.
fn window_page(page: usize, width: VirtualAddressWidth) -> Result<VirtualAddress, &'static str> {
    let offset = (page as u64)
        .checked_mul(PAGE_SIZE)
        .ok_or("the BAR window offset overflows")?;
    let address = WINDOW_BASE
        .checked_add(offset)
        .ok_or("the BAR window address overflows")?;

    VirtualAddress::new(address, width).map_err(|_| "the BAR window is not canonical")
}

/// Returns the active paging width.
fn virtual_width(paging: PagingSnapshot) -> Result<VirtualAddressWidth, &'static str> {
    match paging.state.levels() {
        PagingLevels::Four => Ok(VirtualAddressWidth::FourLevel),
        PagingLevels::Five => Ok(VirtualAddressWidth::FiveLevel),
    }
}
