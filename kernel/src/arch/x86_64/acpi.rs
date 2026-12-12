//! ACPI RSDP and MADT discovery.
//!
//! Limine returns the RSDP as an HHDM virtual address at base revision 6. The
//! kernel converts it back to a physical address, checks every ACPI page
//! against the memory map, translates it through the live page tables, and
//! copies the table bytes into kernel storage.
//!
//! Discovery runs before the frame allocator and before the CR3 switch. It
//! reads only. It does not program the local APIC or an I/O APIC, does not
//! route an interrupt and does not enable maskable interrupts.

use core::ptr;

use nova_acpi::AcpiError;
use nova_acpi::madt::{Madt, SIGNATURE as MADT_SIGNATURE};
use nova_acpi::rsdp::Rsdp;
use nova_acpi::sdt::{HEADER_BYTES, RootTable, SdtHeader};
use nova_boot_protocol::{MemoryMapEntry, MemoryMapResponse};
use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::paging::capabilities::{ActivePagingState, PagingCapabilities};
use nova_memory::paging::levels::PagingLevels;
use nova_memory::paging::reader::PageTableEntryReader;
use nova_memory::paging::walker::translate;
use nova_memory::{HhdmSummary, MAX_MEMORY_MAP_ENTRIES, MemoryType, PAGE_SIZE};

use super::paging::capabilities::PagingSnapshot;
use super::paging::reader::HhdmPageTableReader;

/// Smallest RSDP: the ACPI 1.0 layout.
const RSDP_V1_BYTES: usize = 20;

/// Largest RSDP: the ACPI 2.0 or later layout.
const RSDP_V2_BYTES: usize = 36;

/// Maximum root table size copied into kernel storage.
const MAX_ROOT_BYTES: usize = 64 * 1024;

/// Maximum MADT size copied into kernel storage.
const MAX_MADT_BYTES: usize = 64 * 1024;

/// Storage for the copied RSDT or XSDT.
static mut ROOT_TABLE_BYTES: [u8; MAX_ROOT_BYTES] = [0; MAX_ROOT_BYTES];

/// Storage for the copied MADT.
static mut MADT_BYTES: [u8; MAX_MADT_BYTES] = [0; MAX_MADT_BYTES];

/// Discovers and reports the ACPI interrupt-controller topology.
///
/// Returns true when the RSDP, root table and MADT are all valid. A failure is
/// reported and does not stop boot.
pub fn report(
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> Option<Madt> {
    unsafe {
        crate::serial::write_line("[ACPI] Discovery started.");
    }

    match discover(memory_map, hhdm, paging) {
        Ok(madt) => {
            unsafe {
                crate::serial::write_line("[ACPI] Interrupt topology validated.");
                crate::serial::write_line("[ACPI] Interrupt controllers are not initialized.");
            }

            Some(madt)
        }

        Err(reason) => {
            fail(reason);
            None
        }
    }
}

/// Runs the discovery sequence.
fn discover(
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> Result<Madt, &'static str> {
    let capabilities = paging.capabilities;
    let state = paging.state;

    let width = match state.levels() {
        PagingLevels::Four => VirtualAddressWidth::FourLevel,
        PagingLevels::Five => VirtualAddressWidth::FiveLevel,
    };

    let root = state
        .root_table_address(capabilities)
        .map_err(|error| error.description())?;

    // Safety: the memory map was validated before this call and the frame
    // allocator has not run, so Limine still owns its page tables.
    let reader = unsafe { HhdmPageTableReader::new(memory_map, hhdm.offset, capabilities, width) }
        .map_err(|error| error.description())?;
    let mut walker = PageTableEntryReader::new(reader);

    // Safety: Limine filled this request during boot.
    let response = unsafe { ptr::read_volatile(ptr::addr_of!(crate::RSDP_REQUEST.response)) };

    if response.is_null() {
        return Err("Limine returned no RSDP response");
    }

    // Safety: the response is non-null and was filled by Limine.
    let address = unsafe { ptr::read_volatile(ptr::addr_of!((*response).address)) };

    if address < hhdm.offset {
        return Err("the RSDP address is not in the HHDM");
    }

    let rsdp_physical = address - hhdm.offset;

    PhysicalAddress::new(rsdp_physical, capabilities.physical_address_bits)
        .map_err(|_| "the RSDP address exceeds the physical width")?;

    let mut rsdp_bytes = [0u8; RSDP_V2_BYTES];

    read_acpi_bytes(
        rsdp_physical,
        RSDP_V1_BYTES,
        &mut rsdp_bytes[..RSDP_V1_BYTES],
        memory_map,
        hhdm,
        capabilities,
        state,
        root,
        width,
        &mut walker,
    )?;

    let rsdp_length = if rsdp_bytes[15] >= 2 {
        read_acpi_bytes(
            rsdp_physical,
            RSDP_V2_BYTES,
            &mut rsdp_bytes,
            memory_map,
            hhdm,
            capabilities,
            state,
            root,
            width,
            &mut walker,
        )?;

        RSDP_V2_BYTES
    } else {
        RSDP_V1_BYTES
    };

    let rsdp = Rsdp::parse(&rsdp_bytes[..rsdp_length]).map_err(AcpiError::description)?;

    unsafe {
        crate::serial::write_string("[ACPI] RSDP validated: revision ");
        crate::write_number(rsdp.revision as u64);
        crate::serial::write_line(".");
    }

    let (root_physical, wide) = if rsdp.has_xsdt() {
        (rsdp.xsdt_address, true)
    } else {
        (rsdp.rsdt_address as u64, false)
    };

    let mut header_bytes = [0u8; HEADER_BYTES];

    read_acpi_bytes(
        root_physical,
        HEADER_BYTES,
        &mut header_bytes,
        memory_map,
        hhdm,
        capabilities,
        state,
        root,
        width,
        &mut walker,
    )?;

    let root_header = SdtHeader::parse(&header_bytes).map_err(AcpiError::description)?;
    let root_length = root_header.length as usize;

    if root_length > MAX_ROOT_BYTES {
        return Err("the root table exceeds 64 KiB");
    }

    // Safety: early boot is single-core and this buffer is used only here.
    let root_bytes = unsafe { &mut *ptr::addr_of_mut!(ROOT_TABLE_BYTES) };

    read_acpi_bytes(
        root_physical,
        root_length,
        &mut root_bytes[..root_length],
        memory_map,
        hhdm,
        capabilities,
        state,
        root,
        width,
        &mut walker,
    )?;

    let root_table =
        RootTable::parse(&root_bytes[..root_length], wide).map_err(AcpiError::description)?;

    unsafe {
        crate::serial::write_string("[ACPI] Root table: ");
        crate::serial::write_line(if wide { "XSDT." } else { "RSDT." });

        crate::serial::write_string("[ACPI] Tables listed: ");
        crate::write_number(root_table.count() as u64);
        crate::serial::write_line(".");
    }

    let mut madt = None;
    let mut madt_length = 0usize;
    let mut table_count = 0u64;

    for index in 0..root_table.count() {
        let table_physical = root_table
            .address(index)
            .ok_or("a root table entry is missing")?;

        if table_physical == 0 {
            continue;
        }

        let mut table_header_bytes = [0u8; HEADER_BYTES];

        read_acpi_bytes(
            table_physical,
            HEADER_BYTES,
            &mut table_header_bytes,
            memory_map,
            hhdm,
            capabilities,
            state,
            root,
            width,
            &mut walker,
        )?;

        let table_header = SdtHeader::parse(&table_header_bytes).map_err(AcpiError::description)?;

        table_count += 1;

        if !table_header.has_signature(&MADT_SIGNATURE) {
            continue;
        }

        if madt.is_some() {
            return Err("the ACPI tables contain more than one MADT");
        }

        let length = table_header.length as usize;

        if length > MAX_MADT_BYTES {
            return Err("the MADT exceeds 64 KiB");
        }

        // Safety: early boot is single-core and this buffer is used only here.
        let madt_bytes = unsafe { &mut *ptr::addr_of_mut!(MADT_BYTES) };

        read_acpi_bytes(
            table_physical,
            length,
            &mut madt_bytes[..length],
            memory_map,
            hhdm,
            capabilities,
            state,
            root,
            width,
            &mut walker,
        )?;

        madt = Some(Madt::parse(&madt_bytes[..length]).map_err(AcpiError::description)?);
        madt_length = length;
    }

    let madt = madt.ok_or("the ACPI tables contain no MADT")?;
    let summary = madt.summary();

    PhysicalAddress::new(
        summary.local_apic_address,
        capabilities.physical_address_bits,
    )
    .map_err(|_| "the local APIC address exceeds the physical width")?;

    if summary.local_apic_count == 0 {
        return Err("the MADT has no local APIC entries");
    }

    unsafe {
        crate::serial::write_string("[ACPI] MADT found: ");
        crate::write_number(madt_length as u64);
        crate::serial::write_line(" bytes.");

        crate::serial::write_string("[ACPI] Local APIC base: ");
        crate::write_hex_u64(summary.local_apic_address);
        crate::serial::write_line(".");

        crate::serial::write_string("[ACPI] Local APIC entries: ");
        crate::write_number(summary.local_apic_count as u64);
        crate::serial::write_line(".");

        crate::serial::write_string("[ACPI] Enabled local APICs: ");
        crate::write_number(summary.enabled_local_apics as u64);
        crate::serial::write_line(".");

        crate::serial::write_string("[ACPI] I/O APIC entries: ");
        crate::write_number(summary.io_apic_count as u64);
        crate::serial::write_line(".");

        crate::serial::write_string("[ACPI] Interrupt source overrides: ");
        crate::write_number(summary.override_count as u64);
        crate::serial::write_line(".");

        crate::serial::write_string("[ACPI] Legacy 8259 pair: ");
        crate::serial::write_line(if madt.has_legacy_pic() { "yes." } else { "no." });

        for (index, io_apic) in madt.io_apics().iter().enumerate() {
            crate::serial::write_string("[ACPI] I/O APIC ");
            crate::write_number(index as u64);
            crate::serial::write_string(": id=");
            crate::write_number(io_apic.id as u64);
            crate::serial::write_string(" address=");
            crate::write_hex_u64(io_apic.address as u64);
            crate::serial::write_string(" gsi_base=");
            crate::write_number(io_apic.gsi_base as u64);
            crate::serial::write_line(".");
        }

        crate::serial::write_string("[ACPI] Tables parsed: ");
        crate::write_number(table_count);
        crate::serial::write_line(".");
    }

    Ok(madt)
}

/// Copies ACPI table bytes from the HHDM after validation.
///
/// Every page must belong to an ACPI or reserved-mapped memory-map region, and
/// the live page tables must map it directly.
#[allow(clippy::too_many_arguments)]
fn read_acpi_bytes(
    physical: u64,
    length: usize,
    out: &mut [u8],
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
    root: PhysicalAddress,
    width: VirtualAddressWidth,
    walker: &mut PageTableEntryReader<HhdmPageTableReader>,
) -> Result<(), &'static str> {
    if out.len() < length {
        return Err("the ACPI copy buffer is too small");
    }

    if length == 0 {
        return Ok(());
    }

    let end = physical
        .checked_add(length as u64)
        .ok_or("the ACPI table range overflows")?;
    let mut page = physical & !(PAGE_SIZE - 1);

    while page < end {
        let kind = page_kind(memory_map, page)?;

        if !is_acpi_memory(kind) {
            return Err("an ACPI page is not in ACPI or reserved-mapped memory");
        }

        let page_virtual = hhdm
            .offset
            .checked_add(page)
            .ok_or("the ACPI page alias overflows the HHDM")?;
        let address = VirtualAddress::new(page_virtual, width)
            .map_err(|_| "the ACPI page alias is not canonical")?;
        let translation = translate(root, address, capabilities, state, walker)
            .map_err(|_| "an ACPI page is not mapped in the HHDM")?;

        if translation.physical_address.get() != page {
            return Err("the HHDM does not map the ACPI page directly");
        }

        page += PAGE_SIZE;
    }

    let base = hhdm
        .offset
        .checked_add(physical)
        .ok_or("the ACPI table alias overflows the HHDM")?;

    for (offset, slot) in out[..length].iter_mut().enumerate() {
        // Safety: every page was checked against the memory map and the live
        // page tables above, and the HHDM guarantees a direct mapping.
        *slot = unsafe { ptr::read_volatile((base + offset as u64) as *const u8) };
    }

    Ok(())
}

/// Returns the memory-map type of the page that contains the address.
fn page_kind(memory_map: *mut MemoryMapResponse, page: u64) -> Result<MemoryType, &'static str> {
    if memory_map.is_null() {
        return Err("the memory-map response is null");
    }

    // Safety: the memory map was validated before this call.
    let count = unsafe { ptr::read_volatile(ptr::addr_of!((*memory_map).entry_count)) };

    if count == 0 || count > MAX_MEMORY_MAP_ENTRIES as u64 {
        return Err("the memory-map entry count is invalid");
    }

    // Safety: same guarantee as above.
    let entries = unsafe { ptr::read_volatile(ptr::addr_of!((*memory_map).entries)) };

    if entries.is_null() {
        return Err("the memory-map entry array is null");
    }

    for index in 0..count as usize {
        // Safety: the array holds `count` readable entry pointers.
        let entry: *mut MemoryMapEntry = unsafe { ptr::read_volatile(entries.add(index)) };

        if entry.is_null() {
            return Err("a memory-map entry is null");
        }

        // Safety: the entry pointer is non-null and readable.
        let base = unsafe { ptr::read_volatile(ptr::addr_of!((*entry).base)) };
        let length = unsafe { ptr::read_volatile(ptr::addr_of!((*entry).length)) };
        let raw_type = unsafe { ptr::read_volatile(ptr::addr_of!((*entry).entry_type)) };

        if length == 0 {
            continue;
        }

        if page >= base && page - base < length {
            return MemoryType::from_raw(raw_type)
                .ok_or("an ACPI page has an unknown memory-map type");
        }
    }

    Err("an ACPI page is not in the memory map")
}

/// Returns true for memory types that can hold ACPI tables.
const fn is_acpi_memory(kind: MemoryType) -> bool {
    matches!(
        kind,
        MemoryType::AcpiReclaimable | MemoryType::AcpiNvs | MemoryType::ReservedMapped
    )
}

/// Reports a discovery failure.
fn fail(reason: &str) {
    unsafe {
        crate::serial::write_string("[ACPI] Discovery failed: ");
        crate::serial::write_line(reason);
    }
}
