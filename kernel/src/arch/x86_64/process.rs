//! Per-process address space for the user test.
//!
//! One process root shares the kernel and HHDM mappings with the active kernel
//! tree and owns a private copy of the two user pages. The root lives in
//! frames from the physical allocator and is built with direct page-table
//! writes through the HHDM. It is not part of the general page-table store.
//!
//! This is deliberately small. It proves that a process can run on a separate
//! root while the kernel stays mapped, and that the exit path can return to
//! the kernel root. It is not a general mapping API and it does not free the
//! process tables.

use core::ptr;

use super::paging::switch;

/// Bytes in one page.
const PAGE_BYTES: u64 = 4096;

/// Present page-table entry.
const PRESENT: u64 = 1;

/// Writable page-table entry.
const WRITABLE: u64 = 1 << 1;

/// User-accessible page-table entry.
const USER: u64 = 1 << 2;

/// No-execute page-table entry.
const NO_EXECUTE: u64 = 1 << 63;

/// Root index of the user window (`0x0000_0060_0000_0000`).
const USER_ROOT_INDEX: usize = root_index(super::paging::layout::USER_CODE_BASE);

/// Page-directory-pointer index of the user window.
const USER_PDPT_INDEX: usize = ((super::paging::layout::USER_CODE_BASE >> 30) & 0x1ff) as usize;

/// Returns the 9-bit root index of one canonical address.
const fn root_index(address: u64) -> usize {
    ((address >> 39) & 0x1ff) as usize
}

/// One process address space.
#[derive(Clone, Copy)]
pub struct AddressSpace {
    /// Physical address of the process root.
    pub root: u64,
    /// Physical address of the user code frame.
    pub code_frame: u64,
    /// Physical address of the user stack frame.
    pub stack_frame: u64,
}

impl AddressSpace {
    /// An empty address space.
    pub const EMPTY: Self = Self {
        root: 0,
        code_frame: 0,
        stack_frame: 0,
    };
}

/// Returns a writable HHDM pointer for one physical frame.
fn frame_ptr(hhdm: u64, frame: u64) -> *mut u8 {
    (hhdm + frame) as *mut u8
}

/// Reads one page-table entry from an active table.
///
/// # Safety
///
/// `table` must be a page-aligned table frame and `index` must be below 512.
unsafe fn read_entry(hhdm: u64, table: u64, index: usize) -> u64 {
    unsafe { ptr::read_volatile(frame_ptr(hhdm, table).cast::<u64>().add(index)) }
}

/// Writes one page-table entry.
///
/// # Safety
///
/// `table` must be an owned, zeroed table frame and `index` must be below 512.
unsafe fn write_entry(hhdm: u64, table: u64, index: usize, value: u64) {
    unsafe {
        ptr::write_volatile(frame_ptr(hhdm, table).cast::<u64>().add(index), value);
    }
}

/// Allocates and zeroes one frame.
fn allocate_frame(hhdm: u64) -> Result<u64, &'static str> {
    // Safety: the allocator was initialized once and this early boot path has
    // exclusive access.
    let allocator =
        unsafe { (&mut *core::ptr::addr_of_mut!(crate::FRAME_ALLOCATOR)).assume_init_mut() };
    let frame = allocator
        .allocate_frame()
        .map_err(|_| "the frame allocator cannot back a process frame")?;

    // Safety: the allocator returned an owned frame, and the HHDM maps it.
    unsafe {
        ptr::write_bytes(frame_ptr(hhdm, frame), 0, PAGE_BYTES as usize);
    }

    Ok(frame)
}

/// Creates one process address space.
///
/// The root copies the kernel and HHDM root entries from the active tree, so
/// kernel code, data, stacks and the HHDM stay reachable after the CR3 switch.
/// The user window gets new code and stack frames at the same virtual
/// addresses that the ring-3 test uses.
pub fn create() -> Result<AddressSpace, &'static str> {
    let hhdm = switch::hhdm_offset();

    if hhdm == 0 {
        return Err("the HHDM offset is not recorded");
    }

    let active_root = switch::active_root_physical();

    if active_root == 0 {
        return Err("the kernel root is not active");
    }

    let kernel_index = root_index(crate::_start as *const () as u64);
    let hhdm_index = root_index(hhdm);

    let root = allocate_frame(hhdm)?;
    let pdpt = allocate_frame(hhdm)?;
    let pd = allocate_frame(hhdm)?;
    let pt = allocate_frame(hhdm)?;
    let code_frame = allocate_frame(hhdm)?;
    let stack_frame = allocate_frame(hhdm)?;

    // Share the kernel and HHDM root entries. The process cannot change them
    // because they need ring 0.
    // Safety: all frames are owned table frames and the active root is valid.
    unsafe {
        let kernel_entry = read_entry(hhdm, active_root, kernel_index);
        let hhdm_entry = read_entry(hhdm, active_root, hhdm_index);

        if kernel_entry == 0 || hhdm_entry == 0 {
            return Err("the active tree does not map the kernel and the HHDM");
        }

        write_entry(hhdm, root, kernel_index, kernel_entry);
        write_entry(hhdm, root, hhdm_index, hhdm_entry);

        // One low-half table chain for the two user pages.
        let flags = PRESENT | WRITABLE | USER;

        write_entry(hhdm, root, USER_ROOT_INDEX, pdpt | flags);
        write_entry(hhdm, pdpt, USER_PDPT_INDEX, pd | flags);
        write_entry(hhdm, pd, 0, pt | flags);
        write_entry(hhdm, pt, 0, code_frame | PRESENT | WRITABLE | USER);
        write_entry(
            hhdm,
            pt,
            1,
            stack_frame | PRESENT | WRITABLE | USER | NO_EXECUTE,
        );
    }

    let space = AddressSpace {
        root,
        code_frame,
        stack_frame,
    };

    if !verify(&space) {
        return Err("the process address space did not verify");
    }

    unsafe {
        crate::serial::write_string("[PROCESS] Address space root: ");
        crate::write_hex_u64(space.root);
        crate::serial::write_line("");

        crate::serial::write_string("[PROCESS] User code frame: ");
        crate::write_hex_u64(space.code_frame);
        crate::serial::write_string(", stack frame: ");
        crate::write_hex_u64(space.stack_frame);
        crate::serial::write_line("");

        crate::serial::write_line("[PROCESS] Kernel and HHDM mappings shared.");
    }

    Ok(space)
}

/// Checks the process root, the shared entries and both user leaves.
pub fn verify(space: &AddressSpace) -> bool {
    let hhdm = switch::hhdm_offset();
    let active_root = switch::active_root_physical();

    if hhdm == 0 || active_root == 0 || space.root == 0 || space.root == active_root {
        report_failure("base addresses");
        return false;
    }

    let kernel_index = root_index(crate::_start as *const () as u64);
    let hhdm_index = root_index(hhdm);

    // Safety: the frames are owned and the indices are below 512.
    unsafe {
        if read_entry(hhdm, space.root, kernel_index) != read_entry(hhdm, active_root, kernel_index)
        {
            report_failure("shared kernel entry");
            return false;
        }

        if read_entry(hhdm, space.root, hhdm_index) != read_entry(hhdm, active_root, hhdm_index) {
            report_failure("shared HHDM entry");
            return false;
        }

        let pdpt = read_entry(hhdm, space.root, USER_ROOT_INDEX) & !0xfff;
        let pd = read_entry(hhdm, pdpt, USER_PDPT_INDEX) & !0xfff;
        let pt = read_entry(hhdm, pd, 0) & !0xfff;

        let code = read_entry(hhdm, pt, 0);
        let stack = read_entry(hhdm, pt, 1);

        if code & !0xfff != space.code_frame || code & USER == 0 {
            report_failure("code leaf");
            return false;
        }

        if stack & !(0xfff | NO_EXECUTE) != space.stack_frame || stack & USER == 0 {
            report_failure("stack leaf");
            return false;
        }

        if stack & NO_EXECUTE == 0 {
            report_failure("stack NX bit");
            return false;
        }
    }

    true
}

/// Writes one verification failure reason.
fn report_failure(reason: &'static str) {
    unsafe {
        crate::serial::write_string("[PROCESS] Verify failed: ");
        crate::serial::write_line(reason);
    }
}

/// Loads the process root and returns the previous CR3 value.
///
/// The low 12 CR3 bits hold the PCID when CR4.PCIDE is enabled. They stay the
/// same, so the process uses its own address-space tag.
///
/// # Safety
///
/// The process root must be valid and must map the running kernel code and
/// stack. Interrupts must be disabled.
pub unsafe fn enter(root: u64) -> u64 {
    let old: u64;

    // Safety: reading CR3 changes no state.
    unsafe {
        core::arch::asm!("mov {}, cr3", out(reg) old, options(nomem, nostack, preserves_flags));
    }

    let new = root | (old & 0x0fff);

    unsafe {
        crate::serial::write_string("[PROCESS] CR3 switched: ");
        crate::write_hex_u64(old);
        crate::serial::write_string(" -> ");
        crate::write_hex_u64(new);
        crate::serial::write_line("");
    }

    // Safety: the caller guarantees the new root maps all live kernel memory.
    unsafe {
        core::arch::asm!("mov cr3, {}", in(reg) new, options(nostack, preserves_flags));
    }

    old
}

/// Restores one saved CR3 value.
///
/// # Safety
///
/// The value must be a live root that maps the running code and stack.
pub unsafe fn restore(cr3: u64) {
    unsafe {
        core::arch::asm!("mov cr3, {}", in(reg) cr3, options(nostack, preserves_flags));
    }
}

/// Returns true when the saved kernel root is active again.
pub fn kernel_root_active() -> bool {
    let cr3: u64;

    // Safety: reading CR3 changes no state.
    unsafe {
        core::arch::asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
    }

    cr3 & !0x0fff == switch::active_root_physical()
}

/// Reports the user window addresses.
pub fn report_window() {
    unsafe {
        crate::serial::write_line("[PROCESS] User window: code and stack pages are private.");
    }
}
