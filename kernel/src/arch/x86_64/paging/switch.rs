//! Load the NOVA-owned page-table tree into CR3.
//!
//! The tree is built from Limine's live tables by `clone_root_entry`, the same
//! code that K3.3-C verified. Before any control register is written, every
//! address that the kernel touches after the switch is translated through both
//! trees and the results are compared. That includes the live stack pointer,
//! which Limine owns and the linker script does not define.
//!
//! If one address is missing from the clone, the switch does not happen. If a
//! check fails after the switch, the saved Limine CR3 value is loaded again.
//! Limine's tables are never freed, so the saved value stays valid.

use core::arch::asm;
use core::ptr;

use nova_acpi::madt::Madt;
use nova_boot_protocol::{FramebufferResponse, LimineFramebuffer, MemoryMapResponse};
use nova_memory::HhdmSummary;
use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::frame::FrameAllocator;
use nova_memory::paging::capabilities::{ActivePagingState, PagingCapabilities};
use nova_memory::paging::layout::{HEAP_BYTES, PAGE_BYTES};
use nova_memory::paging::levels::{PageTableLevel, PagingLevels};
use nova_memory::paging::ownership::PageTableOwnership;
use nova_memory::paging::reader::{PageTableEntryReader, PageTableReader};
use nova_memory::paging::table::OwnedPageTable;
use nova_memory::paging::walker::{PageTranslation, translate};
use nova_memory::range::PhysicalRangeSet;

use super::capabilities::PagingSnapshot;
use super::reader::HhdmPageTableReader;
use super::store::{
    MAX_OWNED_TABLES, MAX_PENDING_RELEASES, MAX_RESERVED_RANGES, PageTableFrameStore,
    build_reservations, describe_table_error,
};

/// Ownership registry for the tree that the kernel runs on.
///
/// Early boot is single-core with interrupts disabled. The registry is reset
/// before the tree is built and keeps the frames after the switch, because the
/// tree stays active for the rest of the boot.
static mut ACTIVE_OWNERSHIP: PageTableOwnership<MAX_OWNED_TABLES> = PageTableOwnership::empty();

/// Deferred table releases for the active tree.
///
/// Short-lived adopted-table handles share this list. If an allocator release
/// fails while a window is unmapped, a later handle can retry it instead of
/// losing the frame when the earlier handle drops.
static mut ACTIVE_PENDING_RELEASES: [Option<PhysicalAddress>; MAX_PENDING_RELEASES] =
    [None; MAX_PENDING_RELEASES];

/// Physical address of the active NOVA-owned root, or zero before the switch.
static mut ACTIVE_ROOT: u64 = 0;

/// HHDM offset of the active tree. Zero before the switch.
static mut ACTIVE_HHDM: u64 = 0;

/// Reserved physical ranges captured before the switch.
///
/// The page-table store needs them after the switch when a later stage maps a
/// device window. The kernel is single-core at this point.
static mut ACTIVE_RESERVATIONS: PhysicalRangeSet<MAX_RESERVED_RANGES> = PhysicalRangeSet::empty();

/// Physical address width recorded for the active NOVA-owned tree.
static mut ACTIVE_PHYSICAL_BITS: u8 = 0;

/// Returns the active NOVA-owned root physical address.
pub fn active_root_physical() -> u64 {
    unsafe { ACTIVE_ROOT }
}

/// Returns true when a frame belongs to the active NOVA-owned page-table tree.
///
/// Shared kernel subtrees copied into a process root must be validated only
/// through frames that the kernel itself owns as page tables. This check
/// prevents a corrupted copied entry from making validation read an unrelated
/// physical frame through the HHDM.
pub fn owns_active_table(frame: u64) -> bool {
    if frame == 0 || !frame.is_multiple_of(PAGE_BYTES) {
        return false;
    }

    // Safety: early boot and the single-core process path use this read-only
    // registry without concurrent mutation.
    unsafe {
        let bits = ACTIVE_PHYSICAL_BITS;

        if bits == 0 {
            return false;
        }

        let Ok(address) = PhysicalAddress::new(frame, bits) else {
            return false;
        };

        (*ptr::addr_of!(ACTIVE_OWNERSHIP)).contains(address)
    }
}

/// Returns the HHDM offset of the active tree.
pub fn hhdm_offset() -> u64 {
    unsafe { ACTIVE_HHDM }
}

/// Opens the active NOVA-owned tree for controlled mappings.
///
/// The root is adopted, not created, so its existing mappings are kept. The
/// handle cannot be destroyed: the root belongs to the running address space.
/// The caller must be single-core with interrupts disabled and must drop the
/// handle before another component uses these statics.
pub fn open_active<'a>(
    allocator: &'a mut FrameAllocator<'static>,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
) -> Result<OwnedPageTable<PageTableFrameStore<'a>>, &'static str> {
    // Safety: `activate` stored the root before the tree became active.
    let root = unsafe { ACTIVE_ROOT };

    if root == 0 {
        return Err("the active page table is not recorded");
    }

    let width = match paging.state.levels() {
        PagingLevels::Four => VirtualAddressWidth::FourLevel,
        PagingLevels::Five => VirtualAddressWidth::FiveLevel,
    };

    let root = PhysicalAddress::new(root, paging.capabilities.physical_address_bits)
        .map_err(|_| "the active page table is outside the physical width")?;

    // Safety: early boot is single-core with interrupts disabled. The
    // ownership registry and reservations were filled before the switch and
    // are not used by another component while this handle exists.
    let ownership: &'static mut PageTableOwnership<MAX_OWNED_TABLES> =
        unsafe { &mut *ptr::addr_of_mut!(ACTIVE_OWNERSHIP) };
    let reservations: &'static PhysicalRangeSet<MAX_RESERVED_RANGES> =
        unsafe { &*ptr::addr_of!(ACTIVE_RESERVATIONS) };

    // Safety: early boot is single-core with interrupts disabled, like the
    // ownership registry above. The pending list is shared across handles so
    // a cleanup deferred by one active-window probe survives handle drop.
    let pending_release: &'static mut [Option<PhysicalAddress>; MAX_PENDING_RELEASES] =
        unsafe { &mut *ptr::addr_of_mut!(ACTIVE_PENDING_RELEASES) };
    let store = PageTableFrameStore::new(
        allocator,
        ownership,
        reservations,
        hhdm.offset,
        paging.capabilities,
        width,
        pending_release,
    )
    .map_err(|error| error.description())?;

    let mut table = OwnedPageTable::adopt(store, paging.capabilities, paging.state.levels(), root)
        .map_err(|error| describe_table_error(&error))?;

    // Sweep any cleanup left by an earlier adopted-table handle before this
    // handle is allowed to change the active tree.
    table
        .retry_adopted_cleanup()
        .map_err(|error| describe_table_error(&error))?;

    Ok(table)
}

/// CR3 value that Limine installed, kept for diagnostics and for recovery.
static mut LIMINE_CR3: u64 = 0;

/// Maximum number of addresses that the switch checks.
const MAX_CHECKS: usize = 16;

/// Number of 4 KiB frames that back the heap window.
const HEAP_PAGES: usize = (HEAP_BYTES / PAGE_BYTES) as usize;

/// One address that must stay mapped across the switch.
#[derive(Clone, Copy)]
struct Check {
    label: &'static str,
    address: u64,
    expected: u64,
}

/// An unused check slot.
const EMPTY_CHECK: Check = Check {
    label: "",
    address: 0,
    expected: 0,
};

/// Returns the root index of one canonical address.
fn root_index(address: u64, level: PageTableLevel) -> u16 {
    ((address >> level.index_shift()) & 0x1ff) as u16
}

/// Adds one check slot. Returns `false` when the list is full.
fn add_check(
    checks: &mut [Check; MAX_CHECKS],
    count: &mut usize,
    label: &'static str,
    address: u64,
) -> bool {
    if *count == MAX_CHECKS {
        return false;
    }

    checks[*count] = Check {
        label,
        address,
        expected: 0,
    };
    *count += 1;

    true
}

/// Reads the live stack pointer.
fn stack_pointer() -> u64 {
    let rsp: u64;

    // Safety: reading RSP changes no state.
    unsafe {
        asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack, preserves_flags));
    }

    rsp
}

/// Reads CR3.
fn read_cr3() -> u64 {
    let cr3: u64;

    // Safety: reading CR3 is a privileged read that changes no state.
    unsafe {
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
    }

    cr3
}

/// Loads CR3. This also flushes non-global TLB entries.
///
/// # Safety
///
/// The value must be a valid, 4 KiB-aligned page-table root that maps the code
/// which runs after the instruction, the stack, and every address in use.
unsafe fn write_cr3(value: u64) {
    // Safety: the caller guarantees a valid root. The instruction changes no
    // flag and uses no stack.
    unsafe {
        asm!("mov cr3, {}", in(reg) value, options(nostack, preserves_flags));
    }
}

/// Returns the virtual address of the first Limine framebuffer.
fn framebuffer_virtual(response: *mut FramebufferResponse) -> Option<u64> {
    if response.is_null() {
        return None;
    }

    // Safety: Limine filled the response. Every field is read with
    // `read_volatile`, so no reference to bootloader memory is created.
    let count = unsafe { ptr::read_volatile(ptr::addr_of!((*response).framebuffer_count)) };

    if count == 0 {
        return None;
    }

    let framebuffers = unsafe { ptr::read_volatile(ptr::addr_of!((*response).framebuffers)) };

    if framebuffers.is_null() {
        return None;
    }

    let first: *mut LimineFramebuffer = unsafe { ptr::read_volatile(framebuffers) };

    if first.is_null() {
        return None;
    }

    let address = unsafe { ptr::read_volatile(ptr::addr_of!((*first).address)) };

    if address.is_null() {
        return None;
    }

    Some(address as u64)
}

/// Translates one address through one root and returns its physical address.
fn physical_for<R: PageTableReader>(
    root: PhysicalAddress,
    address: u64,
    width: VirtualAddressWidth,
    capabilities: PagingCapabilities,
    state: ActivePagingState,
    reader: &mut PageTableEntryReader<R>,
) -> Option<u64> {
    let virtual_address = VirtualAddress::new(address, width).ok()?;
    let translation: PageTranslation =
        translate(root, virtual_address, capabilities, state, reader).ok()?;

    Some(translation.physical_address.get())
}

/// A stack probe that the compiler must not inline away.
#[inline(never)]
fn stack_probe(value: u64) -> u64 {
    let local = [
        value,
        value ^ 0x5a5a_5a5a,
        value.wrapping_add(0x1234),
        value >> 3,
    ];

    local[0]
        .wrapping_add(local[1])
        .wrapping_add(local[2])
        .wrapping_add(local[3])
}

/// Reports a failed precondition and returns `false`.
fn fail(reason: &str) -> bool {
    unsafe {
        crate::serial::write_string("[MEMORY] CR3 switch refused: ");
        crate::serial::write_line(reason);
    }

    false
}

/// Releases the tree after a failed switch and reports the reason.
fn abort(destination: OwnedPageTable<PageTableFrameStore<'_>>, reason: &str) -> bool {
    let released = destination.destroy().is_ok();

    unsafe {
        crate::serial::write_string("[MEMORY] CR3 switch failed: ");
        crate::serial::write_line(reason);

        if released {
            crate::serial::write_line("[MEMORY] Owned page-table tree released.");
        } else {
            crate::serial::write_line("[MEMORY] Owned page-table tree could not be released.");
        }
    }

    false
}

/// Loads Limine's CR3 value again and reports the failed check.
fn restore(reason: &str) -> bool {
    let saved = unsafe { LIMINE_CR3 };

    // Safety: the saved value is the CR3 value that was active before the
    // switch. Limine's tables were never freed, so the root stays valid.
    unsafe {
        write_cr3(saved);
    }

    let active = read_cr3();

    unsafe {
        crate::serial::write_string("[MEMORY] CR3 switch failed: ");
        crate::serial::write_line(reason);

        crate::serial::write_line("[MEMORY] Limine page tables restored.");

        crate::serial::write_string("[MEMORY] Restored CR3: ");
        crate::write_hex_u64(active);
        crate::serial::write_line("");
    }

    active == saved
}

/// Builds, verifies and activates the NOVA-owned page-table tree.
///
/// Returns `true` when the kernel now runs on the owned tree. Returns `false`
/// when the switch was refused or failed and Limine's tree is active again.
pub fn activate(
    allocator: &mut FrameAllocator<'static>,
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: PagingSnapshot,
    topology: Option<&Madt>,
    framebuffer_response: *mut FramebufferResponse,
) -> bool {
    unsafe {
        crate::serial::write_line("[MEMORY] CR3 switch started.");
    }

    let reservations = match build_reservations(memory_map) {
        Ok(reservations) => reservations,
        Err(error) => return fail(error.description()),
    };

    // Keep the reservations for mappings that a later stage adds to the
    // active tree. The store reads the same copy.
    unsafe {
        ptr::write(ptr::addr_of_mut!(ACTIVE_RESERVATIONS), reservations);
    }

    // Safety: the static was just filled and is not mutated again.
    let reservations = unsafe { &*ptr::addr_of!(ACTIVE_RESERVATIONS) };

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

    // Back the heap window before the store borrows the allocator. The frames
    // are zeroed through the HHDM. A failure stops boot before the switch.
    let mut heap_frames = [0u64; HEAP_PAGES];

    for slot in heap_frames.iter_mut() {
        let frame = match allocator.allocate_frame() {
            Ok(frame) => frame,
            Err(_) => return fail("the frame allocator cannot back the kernel heap"),
        };

        let alias = match hhdm.offset.checked_add(frame) {
            Some(alias) => alias,
            None => return fail("a heap frame alias overflows the HHDM"),
        };

        // Safety: the frame is allocated and the HHDM maps it for writing.
        unsafe {
            ptr::write_bytes(alias as *mut u8, 0, PAGE_BYTES as usize);
        }

        *slot = frame;
    }

    // Back the ring-3 test window. The frames stay mapped for the rest of the
    // boot; the user test copies its program into the code page.
    let mut user_frames = [0u64; super::layout::USER_PAGES];

    for slot in user_frames.iter_mut() {
        let frame = match allocator.allocate_frame() {
            Ok(frame) => frame,
            Err(_) => return fail("the frame allocator cannot back the user test window"),
        };

        *slot = frame;
    }

    let root_level = paging.state.levels().root();
    let kernel_entry = crate::_start as *const () as u64;
    let kernel_index = root_index(kernel_entry, root_level);
    let hhdm_index = root_index(hhdm.offset, root_level);

    if kernel_index == hhdm_index {
        return fail("the kernel and HHDM share one root entry");
    }

    // Safety: early boot is single-core with interrupts disabled.
    let ownership = unsafe { &mut *ptr::addr_of_mut!(ACTIVE_OWNERSHIP) };
    *ownership = PageTableOwnership::empty();
    // Safety: single-core early boot; no active-tree handle exists yet.
    unsafe {
        *ptr::addr_of_mut!(ACTIVE_PENDING_RELEASES) = [None; MAX_PENDING_RELEASES];
    }

    let mut pending_release = [None; MAX_PENDING_RELEASES];
    let store = match PageTableFrameStore::new(
        allocator,
        ownership,
        reservations,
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

    let kernel_summary = match destination.clone_root_entry(source_root, kernel_index, &mut source)
    {
        Ok(summary) => summary,
        Err(error) => return abort(destination, error.description()),
    };

    let hhdm_summary = match destination.clone_root_entry(source_root, hhdm_index, &mut source) {
        Ok(summary) => summary,
        Err(error) => return abort(destination, error.description()),
    };

    // Apply the kernel layout policy and map the heap before any control
    // register changes. A failure releases the tree and stops boot.
    let mut source_reader = PageTableEntryReader::new(source);

    if let Err(reason) = super::layout::install(
        &mut destination,
        source_root,
        &mut source_reader,
        width,
        paging.capabilities,
        paging.state,
        &heap_frames,
        &user_frames,
    ) {
        return abort(destination, reason);
    }

    // APIC register windows are device memory. Map them with the uncacheable
    // PAT entry after the heap and before the switch. A topology without an
    // APIC is reported later and does not map the window.
    if let Some(topology) = topology
        && let Err(reason) = super::apic_mmio::install(
            &mut destination,
            topology,
            memory_map,
            width,
            paging.capabilities,
            paging.state,
        )
    {
        return abort(destination, reason);
    }

    let destination_root = destination.root();
    let owned_frames = destination.store().owned_frames();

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

        crate::serial::write_string("[MEMORY] Owned switch frames: ");
        crate::write_number(owned_frames as u64);
        crate::serial::write_line("");
    }

    // Every address that the kernel uses after the switch goes in this list.
    // The live stack pointer and the page below it are included because
    // Limine owns the stack and the linker script defines no stack section.
    let mut checks = [EMPTY_CHECK; MAX_CHECKS];
    let mut count = 0usize;
    let rsp = stack_pointer();
    let stack_page = rsp & !0xfff;

    let added = [
        add_check(&mut checks, &mut count, "kernel entry", kernel_entry),
        add_check(&mut checks, &mut count, "live stack pointer", rsp),
        add_check(&mut checks, &mut count, "live stack page", stack_page),
        add_check(
            &mut checks,
            &mut count,
            "stack page below",
            stack_page.wrapping_sub(4096),
        ),
        add_check(
            &mut checks,
            &mut count,
            "switch routine",
            activate as *const () as u64,
        ),
        add_check(
            &mut checks,
            &mut count,
            "serial transmit routine",
            crate::serial::write_string as *const () as u64,
        ),
        add_check(
            &mut checks,
            &mut count,
            "ownership registry",
            ptr::addr_of!(ACTIVE_OWNERSHIP) as u64,
        ),
        add_check(&mut checks, &mut count, "HHDM base", hhdm.offset),
        add_check(
            &mut checks,
            &mut count,
            "new root via HHDM",
            match hhdm.offset.checked_add(destination_root.get()) {
                Some(address) => address,
                None => return abort(destination, "the HHDM root alias overflows"),
            },
        ),
    ];

    if added.iter().any(|ok| !ok) {
        return abort(destination, "the switch check list is full");
    }

    if let Some(address) = framebuffer_virtual(framebuffer_response) {
        if !add_check(&mut checks, &mut count, "framebuffer", address) {
            return abort(destination, "the switch check list is full");
        }
    } else {
        unsafe {
            crate::serial::write_line("[MEMORY] Framebuffer check skipped: no framebuffer.");
        }
    }

    let mut destination_reader = PageTableEntryReader::new(destination.store_mut());
    let mut verified = 0u64;

    for check in checks[..count].iter_mut() {
        let label = check.label;
        let address = check.address;

        let source_physical = match physical_for(
            source_root,
            address,
            width,
            paging.capabilities,
            paging.state,
            &mut source_reader,
        ) {
            Some(physical) => physical,
            None => {
                unsafe {
                    crate::serial::write_string("[MEMORY] Limine does not map the ");
                    crate::serial::write_string(label);
                    crate::serial::write_line(".");
                }

                return abort(destination, "a required address is not mapped by Limine");
            }
        };

        let cloned_physical = match physical_for(
            destination_root,
            address,
            width,
            paging.capabilities,
            paging.state,
            &mut destination_reader,
        ) {
            Some(physical) => physical,
            None => {
                unsafe {
                    crate::serial::write_string("[MEMORY] The clone does not map the ");
                    crate::serial::write_string(label);
                    crate::serial::write_line(".");
                }

                return abort(destination, "a required address is missing from the clone");
            }
        };

        if source_physical != cloned_physical {
            unsafe {
                crate::serial::write_string("[MEMORY] The clone differs at the ");
                crate::serial::write_string(label);
                crate::serial::write_line(".");
            }

            return abort(destination, "a cloned translation does not match Limine");
        }

        check.expected = source_physical;
        verified += 1;
    }

    // The HHDM alias of the kernel image is a distinct address that the HHDM
    // reader needs after the switch.
    let kernel_physical = checks[0].expected;
    if let Some(alias) = hhdm
        .offset
        .checked_add(kernel_physical)
        .filter(|_| count < MAX_CHECKS)
    {
        checks[count] = Check {
            label: "HHDM kernel alias",
            address: alias,
            expected: 0,
        };
        count += 1;

        let alias_physical = match physical_for(
            destination_root,
            alias,
            width,
            paging.capabilities,
            paging.state,
            &mut destination_reader,
        ) {
            Some(physical) => physical,
            None => {
                return abort(
                    destination,
                    "the HHDM kernel alias is missing from the clone",
                );
            }
        };

        if alias_physical != kernel_physical {
            return abort(destination, "the HHDM kernel alias is wrong in the clone");
        }

        checks[count - 1].expected = alias_physical;
        verified += 1;
    }

    if destination_root == source_root {
        return abort(destination, "the new root is Limine's root");
    }

    if owned_frames == 0 {
        return abort(destination, "the owned tree has no table frames");
    }

    if !paging.state.paging_enabled {
        return abort(destination, "paging is not enabled");
    }

    let old_cr3 = read_cr3();

    if old_cr3 != paging.state.cr3 {
        return abort(destination, "CR3 changed during the switch checks");
    }

    unsafe {
        LIMINE_CR3 = old_cr3;
    }

    // With PCIDE enabled, keep the current PCID so the switch stays in the
    // same address-space tag. Without PCIDE the low bits are control bits and
    // are zero for a new root.
    let new_cr3 = if paging.state.pcid_enabled {
        destination_root.get() | (old_cr3 & 0x0fff)
    } else {
        destination_root.get()
    };

    unsafe {
        crate::serial::write_string("[MEMORY] Addresses verified before the switch: ");
        crate::write_number(verified);
        crate::serial::write_line("");

        crate::serial::write_string("[MEMORY] Loading CR3: ");
        crate::write_hex_u64(new_cr3);
        crate::serial::write_line("");
    }

    // Safety: every address that the code below touches was translated in
    // both trees and matched. The root is owned, aligned and validated by the
    // page-table store.
    unsafe {
        write_cr3(new_cr3);
    }

    let active_cr3 = read_cr3();

    unsafe {
        crate::serial::write_string("[MEMORY] Active CR3 after switch: ");
        crate::write_hex_u64(active_cr3);
        crate::serial::write_line("");
    }

    if active_cr3 != new_cr3 {
        return restore("CR3 did not keep the value that was written");
    }

    unsafe {
        crate::serial::write_line("[MEMORY] Serial output on the owned tree works.");
    }

    let probe_input = 0x1234_5678_9abc_def0u64;
    let probe_expected = stack_probe(probe_input);

    unsafe {
        crate::serial::write_string("[MEMORY] Stack probe expected: ");
        crate::write_hex_u64(probe_expected);
        crate::serial::write_line("");
    }

    if stack_probe(probe_input) != probe_expected {
        return restore("the stack probe returned a wrong value");
    }

    // The Limine HHDM reader accepts only bootloader-reclaimable table pages,
    // so it cannot read NOVA-owned frames. The store validates ownership of
    // every table it reads, which is the correct source after the switch.
    let mut post_reader = PageTableEntryReader::new(destination.store_mut());

    let mut post_verified = 0u64;

    for check in &checks[..count] {
        let physical = match physical_for(
            destination_root,
            check.address,
            width,
            paging.capabilities,
            paging.state,
            &mut post_reader,
        ) {
            Some(physical) => physical,
            None => {
                unsafe {
                    crate::serial::write_string("[MEMORY] Not translated after the switch: ");
                    crate::serial::write_string(check.label);
                    crate::serial::write_line("");
                }

                return restore("an address is not translated on the owned tree");
            }
        };

        if physical != check.expected {
            unsafe {
                crate::serial::write_string("[MEMORY] Translation changed after the switch: ");
                crate::serial::write_string(check.label);
                crate::serial::write_line("");
            }

            return restore("a translation changed after the switch");
        }

        post_verified += 1;
    }

    if let Some(address) = framebuffer_virtual(framebuffer_response) {
        // Safety: the framebuffer address was translated on the owned tree in
        // the loop above. One volatile byte read proves the mapping is usable.
        let byte = unsafe { ptr::read_volatile(address as *const u8) };

        unsafe {
            crate::serial::write_string("[MEMORY] Framebuffer read on the owned tree: ");
            crate::write_hex_u64(byte as u64);
            crate::serial::write_line("");
        }
    }

    if read_cr3() != new_cr3 {
        return restore("CR3 changed while the kernel ran on the owned tree");
    }

    unsafe {
        ACTIVE_ROOT = destination_root.get();
        ACTIVE_HHDM = hhdm.offset;
        ACTIVE_PHYSICAL_BITS = paging.capabilities.physical_address_bits;
    }

    // The tree is the active address space, so it must not be destroyed and
    // its frames must stay allocated. `OwnedPageTable` has no `Drop`
    // implementation, so releasing the handle here frees nothing. Destroying
    // it would release the root that the CPU is using.
    let _ = destination;

    unsafe {
        crate::serial::write_string("[MEMORY] Addresses verified before the switch: ");
        crate::write_number(verified);
        crate::serial::write_line("");

        crate::serial::write_string("[MEMORY] Addresses verified after the switch: ");
        crate::write_number(post_verified);
        crate::serial::write_line("");

        crate::serial::write_line("[MEMORY] NOVA-owned page tables are active.");
        crate::serial::write_line("[MEMORY] CR3 switch complete.");
    }

    true
}
