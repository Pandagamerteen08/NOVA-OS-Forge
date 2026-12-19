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
use core::sync::atomic::{AtomicU32, Ordering};

use nova_acpi::AcpiError;
use nova_acpi::dsdt::Dsdt;
use nova_acpi::fadt::{Fadt, SIGNATURE as FADT_SIGNATURE};
use nova_acpi::madt::{Madt, SIGNATURE as MADT_SIGNATURE};
use nova_acpi::mcfg::{EcamRegion, Mcfg, SIGNATURE as MCFG_SIGNATURE};
use nova_acpi::rsdp::Rsdp;
use nova_acpi::sdt::{HEADER_BYTES, RootTable, SdtHeader};
use nova_boot_protocol::{MemoryMapEntry, MemoryMapResponse};
use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::paging::capabilities::{ActivePagingState, PagingCapabilities};
use nova_memory::paging::levels::PagingLevels;
use nova_memory::paging::reader::PageTableEntryReader;
use nova_memory::paging::walker::translate;
use nova_memory::{
    HhdmSummary, MAX_MEMORY_MAP_ENTRIES, MemoryType, PAGE_SIZE, region_contains_page,
};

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

/// Maximum FADT size copied into kernel storage.
const MAX_FADT_BYTES: usize = 4 * 1024;

/// Maximum MCFG size copied into kernel storage.
const MAX_MCFG_BYTES: usize = 64 * 1024;

/// Largest DSDT that the checksum pass accepts.
///
/// The DSDT is not copied. A larger table is reported as unsupported instead of
/// being summed with an unbounded walk.
const MAX_DSDT_BYTES: usize = 1024 * 1024;

/// Storage for the copied RSDT or XSDT.
static mut ROOT_TABLE_BYTES: [u8; MAX_ROOT_BYTES] = [0; MAX_ROOT_BYTES];

/// Storage for the copied MADT.
static mut MADT_BYTES: [u8; MAX_MADT_BYTES] = [0; MAX_MADT_BYTES];

/// Storage for the copied FADT.
static mut FADT_TABLE_BYTES: [u8; MAX_FADT_BYTES] = [0; MAX_FADT_BYTES];

/// PM1a control-block I/O port parsed from the validated FADT, or zero.
static PM1A_CONTROL_PORT: AtomicU32 = AtomicU32::new(0);

/// FADT PM1a control-block 32-bit I/O port offset (ACPI 1.0 layout).
const FADT_PM1A_CONTROL_OFFSET: usize = 64;

/// Returns the validated PM1a control-block I/O port, when available.
pub fn pm1a_control_port() -> Option<u16> {
    let port = PM1A_CONTROL_PORT.load(Ordering::Relaxed);
    if (0x0400..=0xfffc).contains(&port) {
        Some(port as u16)
    } else {
        None
    }
}

/// Storage for the copied MCFG.
static mut MCFG_TABLE_BYTES: [u8; MAX_MCFG_BYTES] = [0; MAX_MCFG_BYTES];

/// The validated ACPI tables that later boot stages reuse.
#[derive(Clone, Copy, Debug)]
pub struct AcpiTables {
    /// Interrupt-controller topology. Required by the APIC path.
    pub madt: Madt,
    /// Validated PCI Express ECAM regions, when the platform provides them.
    pub mcfg: Option<Mcfg>,
}

/// Discovers and reports the ACPI tables.
///
/// Returns the MADT and, when valid, the MCFG. A failure is reported and does
/// not stop boot. Only the MADT is required by the APIC path.
pub fn report(
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> Option<AcpiTables> {
    unsafe {
        crate::serial::write_line("[ACPI] Discovery started.");
    }

    match discover(memory_map, hhdm, paging) {
        Ok(tables) => {
            unsafe {
                crate::serial::write_line("[ACPI] Interrupt topology validated.");
                crate::serial::write_line("[ACPI] Interrupt controllers are not initialized.");
            }

            Some(tables)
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
) -> Result<AcpiTables, &'static str> {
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
    let acpi = AcpiReader {
        memory_map,
        hhdm,
        capabilities,
        state,
        root,
        width,
    };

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

        // One malformed or inaccessible non-MADT root-table entry must not
        // prevent discovery of the MADT. Skip entries whose header cannot be
        // read or validated. A necessary MADT is still required below.
        if read_acpi_bytes(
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
        )
        .is_err()
        {
            continue;
        }

        let Ok(table_header) = SdtHeader::parse(&table_header_bytes) else {
            continue;
        };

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

    // The FADT and DSDT are informational. The MCFG is kept for the ECAM
    // probe. A failure is reported and does not stop boot because only the
    // MADT is needed for the APIC path.
    let mcfg = report_platform_tables(acpi, &root_table, &mut walker);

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

    Ok(AcpiTables { madt, mcfg })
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

    validate_acpi_range(
        physical,
        length,
        memory_map,
        hhdm,
        capabilities,
        state,
        root,
        width,
        walker,
    )?;

    if length == 0 {
        return Ok(());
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

/// Checks that every byte of a physical range is covered by ACPI or
/// reserved-mapped memory-map entries and that every touched page is mapped
/// directly in the HHDM.
///
/// Non-usable Limine entries are not guaranteed alignment or non-overlap, so
/// coverage is checked as a byte-range union over every acceptable entry.
/// The page-table walk is read-only.
#[allow(clippy::too_many_arguments)]
fn validate_acpi_range(
    physical: u64,
    length: usize,
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
    root: PhysicalAddress,
    width: VirtualAddressWidth,
    walker: &mut PageTableEntryReader<HhdmPageTableReader>,
) -> Result<(), &'static str> {
    if length == 0 {
        return Ok(());
    }

    let end = physical
        .checked_add(length as u64)
        .ok_or("the ACPI table range overflows")?;

    validate_acpi_byte_range(memory_map, physical, end)?;

    let mut page = physical & !(PAGE_SIZE - 1);

    while page < end {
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

        page = page
            .checked_add(PAGE_SIZE)
            .ok_or("the ACPI page walk overflows")?;
    }

    Ok(())
}

/// Verifies that acceptable memory-map entries cover every byte of
/// `[start, end)`.
///
/// Overlapping entries are legal for non-usable Limine memory types. The walk
/// advances to the furthest acceptable entry end covering the current byte,
/// so partial-page and overlapping entries are handled without allocations.
fn validate_acpi_byte_range(
    memory_map: *mut MemoryMapResponse,
    start: u64,
    end: u64,
) -> Result<(), &'static str> {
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

    let mut cursor = start;

    while cursor < end {
        let mut furthest = cursor;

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

            if length == 0 || base > cursor {
                continue;
            }

            let Some(entry_end) = base.checked_add(length) else {
                return Err("a memory-map entry range overflows");
            };

            if cursor >= entry_end {
                continue;
            }

            let kind = MemoryType::from_raw(raw_type)
                .ok_or("an ACPI page has an unknown memory-map type")?;

            if is_acpi_memory(kind) && entry_end > furthest {
                furthest = entry_end;
            }
        }

        if furthest == cursor {
            return Err("an ACPI page is not in ACPI or reserved-mapped memory");
        }

        cursor = furthest.min(end);
    }

    Ok(())
}

// ============================================================
// PLATFORM TABLES: FADT, MCFG AND DSDT
// ============================================================

/// The validated read path shared by the platform table helpers.
#[derive(Clone, Copy)]
struct AcpiReader {
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
    root: PhysicalAddress,
    width: VirtualAddressWidth,
}

impl AcpiReader {
    /// Copies table bytes after the page and HHDM checks.
    fn read(
        self,
        physical: u64,
        out: &mut [u8],
        walker: &mut PageTableEntryReader<HhdmPageTableReader>,
    ) -> Result<(), &'static str> {
        read_acpi_bytes(
            physical,
            out.len(),
            out,
            self.memory_map,
            self.hhdm,
            self.capabilities,
            self.state,
            self.root,
            self.width,
            walker,
        )
    }
}

/// Reports FADT, MCFG and DSDT validation.
///
/// A failure is reported and does not stop boot. The MCFG is returned when it
/// is valid so the ECAM probe can reuse it.
fn report_platform_tables(
    reader: AcpiReader,
    root_table: &RootTable<'_>,
    walker: &mut PageTableEntryReader<HhdmPageTableReader>,
) -> Option<Mcfg> {
    match report_fadt(reader, root_table, walker) {
        Some(fadt) => report_dsdt(fadt.dsdt_address(), reader, walker),
        None => unsafe {
            crate::serial::write_line("[ACPI] DSDT not checked: no valid FADT.");
        },
    }

    report_mcfg(reader, root_table, walker)
}

/// Finds the FADT, validates it and reports its fields.
fn report_fadt(
    reader: AcpiReader,
    root_table: &RootTable<'_>,
    walker: &mut PageTableEntryReader<HhdmPageTableReader>,
) -> Option<Fadt> {
    // Safety: early boot is single-core and this buffer is used only here.
    let buffer = unsafe { &mut *ptr::addr_of_mut!(FADT_TABLE_BYTES) };

    let length = match find_table(&FADT_SIGNATURE, buffer, reader, root_table, walker) {
        Ok(Some(length)) => length,
        Ok(None) => {
            unsafe {
                crate::serial::write_line("[ACPI] FADT not found.");
            }

            return None;
        }
        Err(reason) => {
            report_failure("[ACPI] FADT not available: ", reason);
            return None;
        }
    };

    match Fadt::parse(&buffer[..length]) {
        Ok(fadt) => {
            if length >= FADT_PM1A_CONTROL_OFFSET + 4 {
                let raw = u32::from_le_bytes([
                    buffer[FADT_PM1A_CONTROL_OFFSET],
                    buffer[FADT_PM1A_CONTROL_OFFSET + 1],
                    buffer[FADT_PM1A_CONTROL_OFFSET + 2],
                    buffer[FADT_PM1A_CONTROL_OFFSET + 3],
                ]);
                if (0x0400..=0xfffc).contains(&raw) {
                    PM1A_CONTROL_PORT.store(raw, Ordering::Relaxed);
                }
            }
            unsafe {
                crate::serial::write_string("[ACPI] FADT found: ");
                crate::write_number(length as u64);
                crate::serial::write_string(" bytes, revision ");
                crate::write_number(fadt.revision() as u64);
                crate::serial::write_line(".");

                crate::serial::write_string("[ACPI] FADT DSDT address: ");
                crate::write_hex_u64(fadt.dsdt_address());
                crate::serial::write_line(".");

                crate::serial::write_string("[ACPI] FADT SCI interrupt: ");
                crate::write_number(fadt.sci_interrupt() as u64);
                crate::serial::write_line(".");

                crate::serial::write_string("[ACPI] FADT hardware-reduced mode: ");
                crate::serial::write_line(if fadt.hardware_reduced_acpi() {
                    "yes."
                } else {
                    "no."
                });
            }

            Some(fadt)
        }

        Err(error) => {
            report_failure("[ACPI] FADT invalid: ", error.description());
            None
        }
    }
}

/// Validates the DSDT that the FADT names and reports its size.
///
/// The table is not copied. The header is read into a small buffer, every page
/// of the declared length is checked, and the bytes are summed through the
/// validated HHDM alias.
fn report_dsdt(
    address: u64,
    reader: AcpiReader,
    walker: &mut PageTableEntryReader<HhdmPageTableReader>,
) {
    let physical = match PhysicalAddress::new(address, reader.capabilities.physical_address_bits) {
        Ok(physical) => physical.get(),
        Err(_) => {
            report_failure(
                "[ACPI] DSDT not available: ",
                "the address exceeds the physical width",
            );
            return;
        }
    };

    let mut header_bytes = [0u8; HEADER_BYTES];

    if let Err(reason) = reader.read(physical, &mut header_bytes, walker) {
        report_failure("[ACPI] DSDT not available: ", reason);
        return;
    }

    let dsdt = match Dsdt::parse_header(&header_bytes) {
        Ok(dsdt) => dsdt,
        Err(error) => {
            report_failure("[ACPI] DSDT invalid: ", error.description());
            return;
        }
    };

    let length = dsdt.length() as usize;

    if length > MAX_DSDT_BYTES {
        report_failure("[ACPI] DSDT not available: ", "the table exceeds 1 MiB");
        return;
    }

    if let Err(reason) = validate_acpi_range(
        physical,
        length,
        reader.memory_map,
        reader.hhdm,
        reader.capabilities,
        reader.state,
        reader.root,
        reader.width,
        walker,
    ) {
        report_failure("[ACPI] DSDT not available: ", reason);
        return;
    }

    match acpi_checksum(physical, length, reader.hhdm) {
        Ok(0) => {}
        Ok(_) => {
            report_failure("[ACPI] DSDT invalid: ", "the checksum is wrong");
            return;
        }
        Err(reason) => {
            report_failure("[ACPI] DSDT not available: ", reason);
            return;
        }
    }

    unsafe {
        crate::serial::write_string("[ACPI] DSDT found: ");
        crate::write_number(length as u64);
        crate::serial::write_string(" bytes, ");
        crate::write_number(dsdt.aml_len() as u64);
        crate::serial::write_line(" AML bytes.");

        crate::serial::write_line(
            "[ACPI] AML evaluation is not implemented; the namespace is not parsed.",
        );
    }
}

/// Sums the bytes of a validated ACPI range through the HHDM alias.
fn acpi_checksum(physical: u64, length: usize, hhdm: HhdmSummary) -> Result<u8, &'static str> {
    let base = hhdm
        .offset
        .checked_add(physical)
        .ok_or("the ACPI table alias overflows the HHDM")?;
    let mut sum = 0u8;

    for offset in 0..length {
        // Safety: the caller checked every page of the range against the
        // memory map and the live page tables.
        sum = sum.wrapping_add(unsafe { ptr::read_volatile((base + offset as u64) as *const u8) });
    }

    Ok(sum)
}

/// Finds the MCFG, validates every ECAM region and returns the kept copy.
fn report_mcfg(
    reader: AcpiReader,
    root_table: &RootTable<'_>,
    walker: &mut PageTableEntryReader<HhdmPageTableReader>,
) -> Option<Mcfg> {
    // Safety: early boot is single-core and this buffer is used only here.
    let buffer = unsafe { &mut *ptr::addr_of_mut!(MCFG_TABLE_BYTES) };

    let length = match find_table(&MCFG_SIGNATURE, buffer, reader, root_table, walker) {
        Ok(Some(length)) => length,
        Ok(None) => {
            unsafe {
                crate::serial::write_line("[ACPI] MCFG not found.");
            }

            return None;
        }
        Err(reason) => {
            report_failure("[ACPI] MCFG not available: ", reason);
            return None;
        }
    };

    let mcfg = match Mcfg::parse(&buffer[..length]) {
        Ok(mcfg) => mcfg,
        Err(error) => {
            report_failure("[ACPI] MCFG invalid: ", error.description());
            return None;
        }
    };

    for region in mcfg.regions() {
        if let Err(reason) = validate_ecam_region(region, reader) {
            report_failure("[ACPI] MCFG invalid: ", reason);
            return None;
        }
    }

    unsafe {
        crate::serial::write_string("[ACPI] MCFG found: ");
        crate::write_number(length as u64);
        crate::serial::write_string(" bytes, ");
        crate::write_number(mcfg.regions().len() as u64);
        crate::serial::write_line(if mcfg.regions().len() == 1 {
            " ECAM region."
        } else {
            " ECAM regions."
        });
    }

    for (index, region) in mcfg.regions().iter().enumerate() {
        unsafe {
            crate::serial::write_string("[ACPI] ECAM ");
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

    Some(mcfg)
}

/// Checks one ECAM region against the physical width and the memory map.
fn validate_ecam_region(region: &EcamRegion, reader: AcpiReader) -> Result<(), &'static str> {
    let end = region.end().ok_or("an ECAM range overflows")?;

    PhysicalAddress::new(region.base(), reader.capabilities.physical_address_bits)
        .map_err(|_| "an ECAM base exceeds the physical address width")?;
    PhysicalAddress::new(end - 1, reader.capabilities.physical_address_bits)
        .map_err(|_| "an ECAM end exceeds the physical address width")?;

    for address in [region.base(), end - 1] {
        let page = address & !(PAGE_SIZE - 1);
        let kind = page_kind(reader.memory_map, page)?;

        if !is_mmio_memory(kind) {
            return Err("an ECAM page is not reserved memory");
        }
    }

    Ok(())
}

/// Copies the first table with the requested signature into `out`.
///
/// Returns `None` when no table has the signature and an error for a duplicate
/// table, a bad header or a table that exceeds the copy limit.
fn find_table(
    signature: &[u8; 4],
    out: &mut [u8],
    reader: AcpiReader,
    root_table: &RootTable<'_>,
    walker: &mut PageTableEntryReader<HhdmPageTableReader>,
) -> Result<Option<usize>, &'static str> {
    let mut found = None;

    for index in 0..root_table.count() {
        let physical = root_table
            .address(index)
            .ok_or("a root table entry is missing")?;

        if physical == 0 {
            continue;
        }

        let mut header_bytes = [0u8; HEADER_BYTES];

        reader.read(physical, &mut header_bytes, walker)?;

        let header = SdtHeader::parse(&header_bytes).map_err(AcpiError::description)?;

        if !header.has_signature(signature) {
            continue;
        }

        if found.is_some() {
            return Err("the ACPI tables contain more than one copy of a table");
        }

        let length = header.length as usize;

        if length > out.len() {
            return Err("an ACPI table exceeds its copy limit");
        }

        reader.read(physical, &mut out[..length], walker)?;
        found = Some(length);
    }

    Ok(found)
}

/// Writes one failure line: a prefix and a reason.
fn report_failure(prefix: &str, reason: &str) {
    unsafe {
        crate::serial::write_string(prefix);
        crate::serial::write_line(reason);
    }
}

/// Returns true for memory types that can hold an ECAM window.
const fn is_mmio_memory(kind: MemoryType) -> bool {
    matches!(kind, MemoryType::Reserved | MemoryType::ReservedMapped)
}

/// Returns the memory-map type of the region that fully contains the page.
///
/// `Ok(None)` means that no single memory-map entry covers the complete page.
/// That is normal for a PCI MMIO hole, but callers must not treat it as RAM.
pub(crate) fn page_kind_optional(
    memory_map: *mut MemoryMapResponse,
    page: u64,
) -> Result<Option<MemoryType>, &'static str> {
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

        if region_contains_page(base, length, page) {
            return MemoryType::from_raw(raw_type)
                .ok_or("an ACPI page has an unknown memory-map type")
                .map(Some);
        }
    }

    Ok(None)
}

/// Returns true when any part of the page overlaps RAM or firmware-owned
/// memory-map state rather than a reserved MMIO range.
///
/// Unlike [`page_kind_optional`], this checks every overlapping entry, so a
/// non-page-aligned or partial RAM entry that intersects the page cannot be
/// mistaken for an uncovered MMIO hole. Unknown types and overflowing entries
/// fail closed. Pages completely outside the map are valid MMIO holes.
pub(crate) fn page_overlaps_protected_memory(
    memory_map: *mut MemoryMapResponse,
    page: u64,
) -> Result<bool, &'static str> {
    if memory_map.is_null() {
        return Err("the memory-map response is null");
    }

    if !page.is_multiple_of(PAGE_SIZE) {
        return Err("a memory-map page check is not 4 KiB aligned");
    }

    let page_end = page
        .checked_add(PAGE_SIZE)
        .ok_or("a memory-map page range overflows")?;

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

        let end = base
            .checked_add(length)
            .ok_or("a memory-map entry range overflows")?;

        if base < page_end && page < end {
            let memory_type =
                MemoryType::from_raw(raw_type).ok_or("a memory-map entry has an unknown type")?;

            if !is_mmio_memory(memory_type) {
                return Ok(true);
            }
        }
    }

    Ok(false)
}

/// Validates that every page of a small window is covered by reserved memory.
///
/// The rules are identical to calling [`page_kind`] for each page in order:
/// the first memory-map entry that fully contains a page selects its type; an
/// unknown type fails closed; every page must be present and reserved. The
/// memory map is read once instead of once per page.
pub(crate) fn validate_reserved_window(
    memory_map: *mut MemoryMapResponse,
    base: u64,
    page_count: usize,
) -> Result<(), &'static str> {
    if page_count == 0 || page_count > 256 {
        return Err("the ECAM window page count is invalid");
    }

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

    let window_bytes = (page_count as u64)
        .checked_mul(PAGE_SIZE)
        .ok_or("an ECAM bus range overflows")?;
    let window_end = base
        .checked_add(window_bytes)
        .ok_or("an ECAM bus range overflows")?;
    let mut covered = [0u64; 4];
    let mut reserved = [0u64; 4];
    let mut covered_count = 0usize;
    let mut reserved_count = 0usize;

    for index in 0..count as usize {
        // Safety: the array holds `count` readable entry pointers.
        let entry_pointer: *mut MemoryMapEntry = unsafe { ptr::read_volatile(entries.add(index)) };

        if entry_pointer.is_null() {
            return Err("a memory-map entry is null");
        }

        // Safety: the entry pointer is non-null and readable.
        let entry_base = unsafe { ptr::read_volatile(ptr::addr_of!((*entry_pointer).base)) };
        let length = unsafe { ptr::read_volatile(ptr::addr_of!((*entry_pointer).length)) };
        let raw_type = unsafe { ptr::read_volatile(ptr::addr_of!((*entry_pointer).entry_type)) };

        if length == 0 {
            continue;
        }

        let Some(entry_end) = entry_base.checked_add(length) else {
            continue;
        };

        // Fully contained pages start at the first page boundary at or above
        // the entry start and end at the last complete page inside the entry.
        let lower = if entry_base <= base {
            base
        } else {
            let Some(rounded) = entry_base.checked_add(PAGE_SIZE - 1) else {
                continue;
            };
            (rounded & !(PAGE_SIZE - 1)).max(base)
        };
        let upper = (entry_end & !(PAGE_SIZE - 1)).min(window_end);

        if lower >= upper {
            continue;
        }

        let first = ((lower - base) / PAGE_SIZE) as usize;
        let last = ((upper - base) / PAGE_SIZE) as usize;

        for page in first..last.min(page_count) {
            let word = page / 64;
            let bit = 1u64 << (page % 64);

            if covered[word] & bit != 0 {
                continue;
            }

            let kind = MemoryType::from_raw(raw_type)
                .ok_or("an ACPI page has an unknown memory-map type")?;
            covered[word] |= bit;
            covered_count += 1;

            if is_mmio_memory(kind) {
                reserved[word] |= bit;
                reserved_count += 1;
            }
        }
    }

    if covered_count != page_count {
        return Err("an ACPI page is not in the memory map");
    }

    if reserved_count != page_count {
        return Err("an ECAM page is not reserved memory");
    }

    Ok(())
}

/// Returns the memory-map type of the page that contains the address.
///
/// An address outside every memory-map entry is an error. Callers that accept
/// a PCI MMIO hole must use [`page_kind_optional`].
pub(crate) fn page_kind(
    memory_map: *mut MemoryMapResponse,
    page: u64,
) -> Result<MemoryType, &'static str> {
    page_kind_optional(memory_map, page)?.ok_or("an ACPI page is not in the memory map")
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
