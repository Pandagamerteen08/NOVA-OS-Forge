//! Live, read-only page-table translation diagnostics.
//!
//! This module connects the host-tested `nova-memory` walker to the page
//! tables that Limine installed. It reads the live CR3 value, derives the
//! physical root table, reads entries through the HHDM reader and reports the
//! results over COM1.
//!
//! The diagnostic reads the kernel entry point and the HHDM address of the
//! CR3 root page. It changes no page table, no control register and no TLB
//! entry, and a failure is reported without stopping boot.

use nova_boot_protocol::{FramebufferResponse, LimineFramebuffer, MemoryMapResponse};
use nova_memory::HhdmSummary;
use nova_memory::address::{AddressError, PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::page::PageSize;
use nova_memory::paging::capabilities::{ActivePagingState, PagingCapabilities};
use nova_memory::paging::levels::{PageTableLevel, PagingLevels};
use nova_memory::paging::reader::{PageTableEntryReader, PageTableReadError};
use nova_memory::paging::walker::{PageTableWalkError, PageTranslation, translate};

use super::capabilities::PagingSnapshot;
use super::reader::{HhdmPageTableReader, HhdmReaderError};

/// Reports live translations of the kernel entry point and the CR3 root page.
///
/// The caller must pass the memory-map response and HHDM information that
/// `report_memory_discovery` already validated, plus the validated paging
/// snapshot and the Limine framebuffer response. The diagnostic runs before
/// the frame allocator can reclaim bootloader memory, so Limine's page tables
/// are still in place.
pub fn report(
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
    framebuffer: *mut FramebufferResponse,
) {
    let capabilities = paging.capabilities;
    let state = paging.state;

    unsafe {
        crate::serial::write_line("[MEMORY] Live page-table walking started.");
    }

    report_hex("[MEMORY] CR3 register: ", state.cr3);
    report_hex("[MEMORY] HHDM offset: ", hhdm.offset);

    // CR3 is not a physical address. Bits 0-11 hold the PCID or the PWT/PCD
    // control bits, so the root address is derived, not read directly.
    let root = match state.root_table_address(capabilities) {
        Ok(root) => root,
        Err(error) => {
            report_failure("CR3 root address rejected", error.description());
            return;
        }
    };

    report_hex("[MEMORY] CR3 root physical address: ", root.get());

    let width = match state.levels() {
        PagingLevels::Four => VirtualAddressWidth::FourLevel,
        PagingLevels::Five => VirtualAddressWidth::FiveLevel,
    };

    // Safety: the memory map was validated before this call and the frame
    // allocator has not run, so the response and its entries are readable and
    // Limine still owns its bootloader-reclaimable page tables.
    let reader =
        match unsafe { HhdmPageTableReader::new(memory_map, hhdm.offset, capabilities, width) } {
            Ok(reader) => reader,
            Err(error) => {
                report_failure("HHDM page-table reader rejected", error.description());
                return;
            }
        };

    let root_virtual = match reader.hhdm_virtual_address(root.get()) {
        Ok(address) => address,
        Err(error) => {
            report_failure("HHDM root address rejected", error.description());
            return;
        }
    };

    report_hex(
        "[MEMORY] HHDM CR3 root virtual address: ",
        root_virtual.get(),
    );

    let mut reader = PageTableEntryReader::new(reader);

    let entry_address = kernel_entry_address();

    report_hex("[MEMORY] Kernel entry virtual address: ", entry_address);

    let entry_virtual = match VirtualAddress::new(entry_address, width) {
        Ok(address) => address,
        Err(_) => {
            report_failure(
                "Kernel entry translation failed",
                "the entry point is not canonical for the active mode",
            );
            return;
        }
    };

    if let Some(translation) = translate_one(
        &mut reader,
        root,
        "Kernel entry",
        entry_virtual,
        capabilities,
        state,
    ) {
        report_translation("[MEMORY] Kernel entry", &translation);
    }

    if let Some(translation) = translate_one(
        &mut reader,
        root,
        "HHDM CR3 root",
        root_virtual,
        capabilities,
        state,
    ) {
        report_translation("[MEMORY] HHDM CR3 root", &translation);

        if translation.physical_address.get() == root.get() {
            unsafe {
                crate::serial::write_line("[MEMORY] HHDM self-translation verified.");
            }
        } else {
            report_mismatch(root.get(), translation.physical_address.get());
        }
    }

    match framebuffer_virtual(framebuffer) {
        Some(address) => match VirtualAddress::new(address, width) {
            Ok(framebuffer_virtual) => {
                if let Some(translation) = translate_one(
                    &mut reader,
                    root,
                    "Framebuffer",
                    framebuffer_virtual,
                    capabilities,
                    state,
                ) {
                    report_translation("[MEMORY] Framebuffer", &translation);
                }
            }

            Err(_) => {
                report_failure(
                    "Framebuffer translation failed",
                    "the framebuffer address is not canonical for the active mode",
                );
            }
        },

        None => unsafe {
            crate::serial::write_line(
                "[MEMORY] Framebuffer translation skipped: no framebuffer response.",
            );
        },
    }

    unsafe {
        crate::serial::write_line("[MEMORY] Live page-table walking complete.");
    }
}

/// Returns the virtual address of the first Limine framebuffer.
///
/// A null response, an empty list or a null address returns `None`. The
/// function only reads the response that Limine filled.
fn framebuffer_virtual(response: *mut FramebufferResponse) -> Option<u64> {
    if response.is_null() {
        return None;
    }

    // Safety: the response is non-null and was filled by Limine. The fields
    // are read with `read_volatile`, so no reference is created.
    let count =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*response).framebuffer_count)) };

    if count == 0 {
        return None;
    }

    // Safety: same guarantee as above.
    let framebuffers =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*response).framebuffers)) };

    if framebuffers.is_null() {
        return None;
    }

    // Safety: the array holds `count` valid pointers. Only the first one is
    // read, and only when the array pointer is non-null.
    let first: *mut LimineFramebuffer = unsafe { core::ptr::read_volatile(framebuffers) };

    if first.is_null() {
        return None;
    }

    // Safety: Limine filled this framebuffer structure.
    let address = unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*first).address)) };

    if address.is_null() {
        return None;
    }

    Some(address as u64)
}

/// Translates one address and reports a failure with its reason.
fn translate_one(
    reader: &mut PageTableEntryReader<HhdmPageTableReader>,
    root: PhysicalAddress,
    label: &str,
    virtual_address: VirtualAddress,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
) -> Option<PageTranslation> {
    match translate(root, virtual_address, capabilities, state, reader) {
        Ok(translation) => Some(translation),

        Err(error) => {
            let reason = describe_walk_error(&error);

            unsafe {
                crate::serial::write_string(label);
                crate::serial::write_string(" translation failed: ");
                crate::serial::write_line(reason);
            }

            None
        }
    }
}

/// Reports the level, page size, permissions and depth of a translation.
fn report_translation(label: &str, translation: &PageTranslation) {
    unsafe {
        crate::serial::write_string(label);
        crate::serial::write_string(" physical address: ");
        crate::write_hex_u64(translation.physical_address.get());
        crate::serial::write_line("");

        crate::serial::write_string(label);
        crate::serial::write_string(" mapping: ");
        crate::serial::write_string(page_size_name(translation.page_size));
        crate::serial::write_string(" page at leaf level ");
        crate::serial::write_string(level_name(translation.leaf_level));
        crate::serial::write_string(", levels walked: ");
        crate::write_number(translation.levels_walked as u64);
        crate::serial::write_line("");

        crate::serial::write_string(label);
        crate::serial::write_string(" permissions: writable ");
        crate::serial::write_string(yes_no(translation.permissions.writable));
        crate::serial::write_string(", user ");
        crate::serial::write_string(yes_no(translation.permissions.user_accessible));
        crate::serial::write_string(", executable ");
        crate::serial::write_string(yes_no(translation.permissions.executable));
        crate::serial::write_line("");
    }
}

/// Writes one hexadecimal value with a label.
fn report_hex(label: &str, value: u64) {
    unsafe {
        crate::serial::write_string(label);
        crate::write_hex_u64(value);
        crate::serial::write_line("");
    }
}

/// Writes a labelled failure with its reason.
fn report_failure(label: &str, reason: &str) {
    unsafe {
        crate::serial::write_string(label);
        crate::serial::write_string(": ");
        crate::serial::write_line(reason);
    }
}

/// Reports an HHDM self-translation mismatch.
fn report_mismatch(expected: u64, actual: u64) {
    unsafe {
        crate::serial::write_string("[MEMORY] HHDM self-translation mismatch: expected ");
        crate::write_hex_u64(expected);
        crate::serial::write_string(", translated ");
        crate::write_hex_u64(actual);
        crate::serial::write_line("");
    }
}

/// Returns the virtual address of the kernel entry point.
fn kernel_entry_address() -> u64 {
    let entry: extern "C" fn() -> ! = crate::_start;

    entry as usize as u64
}

/// Describes a walk failure with the most specific reason available.
fn describe_walk_error(error: &PageTableWalkError<HhdmReaderError>) -> &'static str {
    match error {
        PageTableWalkError::InvalidPagingState(state) => state.description(),
        PageTableWalkError::InvalidRootAddress(address) => describe_address_error(*address),
        PageTableWalkError::InvalidVirtualAddress(address) => describe_address_error(*address),
        PageTableWalkError::InvalidEntry { error, .. } => error.description(),
        PageTableWalkError::Read(PageTableReadError::Reader(error)) => error.description(),
        PageTableWalkError::Read(PageTableReadError::InvalidTableAddress { .. }) => {
            "the page-table reader rejected an unaligned table address"
        }
        PageTableWalkError::Read(PageTableReadError::IndexOutOfRange { .. }) => {
            "the page-table index is out of range"
        }
        other => other.description(),
    }
}

/// Describes an address error.
const fn describe_address_error(error: AddressError) -> &'static str {
    match error {
        AddressError::ZeroAddressWidth => "the address width is zero",
        AddressError::InvalidAddressWidth => "the address width is invalid",
        AddressError::AddressOutOfRange => "the address exceeds the supported width",
        AddressError::NonCanonicalAddress => "the address is not canonical",
        AddressError::UnalignedAddress => "the address is not aligned",
        AddressError::ArithmeticOverflow => "the address arithmetic overflows",
    }
}

/// Returns a short name for a page-table level.
const fn level_name(level: PageTableLevel) -> &'static str {
    match level {
        PageTableLevel::Pml5 => "PML5E",
        PageTableLevel::Pml4 => "PML4E",
        PageTableLevel::Pdpt => "PDPTE",
        PageTableLevel::Pd => "PDE",
        PageTableLevel::Pt => "PTE",
    }
}

/// Returns a short name for a page size.
const fn page_size_name(page_size: PageSize) -> &'static str {
    match page_size {
        PageSize::Size4KiB => "4 KiB",
        PageSize::Size2MiB => "2 MiB",
        PageSize::Size1GiB => "1 GiB",
    }
}

/// Returns a short yes or no word.
const fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}
