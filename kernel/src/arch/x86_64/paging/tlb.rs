//! TLB invalidation on the live processor.
//!
//! The kernel changes a page-table entry, then invalidates the cached
//! translation. This module performs the privileged instructions; the rules
//! that decide what to invalidate live in `nova_memory::paging::tlb`.
//!
//! # Contract for mapping calls on an active tree
//!
//! - `OwnedPageTable::map`: no invalidation. The API only creates entries
//!   that were not present, and the processor does not cache translations
//!   for non-present entries.
//! - `unmap`: call `invalidate(TranslationChange::Replace(address))` before
//!   the call. `unmap` can release a table that became empty, so an
//!   invalidation after the call would be too late: the TLB could still hold
//!   a translation that points into the freed page.
//! - `protect`: call `invalidate(TranslationChange::Protect(address))` before
//!   the call. The invalidation is not needed before the write for
//!   correctness on one core with interrupts disabled, but it keeps one rule
//!   for every call that changes a present entry.
//! - A tree that is not active needs no invalidation at all.
//!
//! The K3.3-D switch performs no flush, because every leaf in the new tree is
//! an unchanged copy of Limine's leaf.
//!
//! Without PCID, a full flush is a CR3 reload, which discards every non-global
//! entry. Global entries survive it. NOVA marks no entry global yet; when it
//! does, K3.4 must define how a changed global entry is flushed. With PCID,
//! the kernel uses INVLPCID type 2, which discards every entry, including
//! global entries, for every PCID.

use core::arch::asm;
use core::arch::x86_64::__cpuid_count;

use nova_memory::address::{VirtualAddress, VirtualAddressWidth};
use nova_memory::paging::levels::PagingLevels;
use nova_memory::paging::tlb::{
    AddressSpaceFlush, TlbInvalidation, TranslationChange, full_flush, required,
};

use super::capabilities::PagingSnapshot;

/// Descriptor for INVLPCID. The instruction reads 128 bits from memory.
#[repr(C, align(16))]
#[allow(dead_code)]
struct InvpcidDescriptor {
    low: u64,
    high: u64,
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

/// Loads CR3.
///
/// # Safety
///
/// The value must be a valid, 4 KiB-aligned root that maps the running code.
unsafe fn write_cr3(value: u64) {
    // Safety: the caller guarantees a valid root.
    unsafe {
        asm!("mov cr3, {}", in(reg) value, options(nostack, preserves_flags));
    }
}

/// Returns true when the CPU reports INVLPCID (CPUID leaf 7, EBX bit 10).
fn invpcid_supported() -> bool {
    let basic = __cpuid_count(0, 0);

    if basic.eax < 7 {
        return false;
    }

    (__cpuid_count(7, 0).ebx & (1 << 10)) != 0
}

/// Returns true when CR4.PCIDE is set.
fn pcid_enabled() -> bool {
    let cr4: u64;

    // Safety: reading CR4 changes no state.
    unsafe {
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));
    }

    (cr4 & (1 << 17)) != 0
}

/// Invalidates one page. Works with and without PCID.
///
/// # Safety
///
/// The address must be canonical for the active paging mode. `VirtualAddress`
/// already guarantees that.
unsafe fn invlpg(address: u64) {
    // Safety: the address is canonical. `invlpg` accepts any page, mapped or
    // not, and does not change the page tables.
    unsafe {
        asm!(
            "invlpg [{}]",
            in(reg) address,
            options(nostack, preserves_flags),
        );
    }
}

/// Invalidates every translation for every PCID, including global entries.
///
/// # Safety
///
/// The caller must have completed every page-table write that the
/// invalidation covers.
unsafe fn invpcid_all_contexts() {
    let descriptor = InvpcidDescriptor { low: 0, high: 0 };

    // Safety: type 2 ignores the descriptor, but the instruction still reads
    // 128 bits from the address. The descriptor is aligned and zeroed.
    unsafe {
        asm!(
            "invpcid {kind}, [{descriptor}]",
            kind = in(reg) 2u64,
            descriptor = in(reg) core::ptr::addr_of!(descriptor),
            options(nostack, preserves_flags),
        );
    }
}

/// Invalidates one page on the active tree.
pub fn invalidate_page(address: VirtualAddress) {
    // Safety: `VirtualAddress` is canonical for the active mode.
    unsafe {
        invlpg(address.get());
    }
}

/// Invalidates every cached translation.
///
/// Returns the method that was used, or the reason it was refused. On a CPU
/// with PCIDE enabled and no INVLPCID, the kernel refuses instead of
/// pretending that a CR3 reload flushed the current PCID.
pub fn invalidate_all() -> Result<&'static str, &'static str> {
    match full_flush(pcid_enabled(), invpcid_supported()) {
        AddressSpaceFlush::ReloadCr3 => {
            let cr3 = read_cr3();

            // Safety: the value is the live root. Loading it again discards
            // every non-global entry.
            unsafe {
                write_cr3(cr3);
            }

            Ok("CR3 reload")
        }

        AddressSpaceFlush::InvpcidAllContexts => {
            // Safety: the caller completed every page-table write that this
            // flush covers.
            unsafe {
                invpcid_all_contexts();
            }

            Ok("INVLPCID type 2")
        }

        AddressSpaceFlush::Unsupported => {
            Err("PCIDE is enabled but the CPU does not report INVLPCID")
        }
    }
}

/// Applies the invalidation that one translation change requires.
pub fn invalidate(change: TranslationChange) -> bool {
    match required(change) {
        TlbInvalidation::None => true,

        TlbInvalidation::Page(address) => {
            invalidate_page(address);
            true
        }

        TlbInvalidation::All => invalidate_all().is_ok(),
    }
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

/// A stack probe that the compiler must not inline away.
#[inline(never)]
fn stack_probe(value: u64) -> u64 {
    let local = [value, !value, value.rotate_left(7), value >> 5];

    local[0]
        .wrapping_add(local[1])
        .wrapping_add(local[2])
        .wrapping_add(local[3])
}

/// Exercises page and full-address-space invalidation on the active tree.
///
/// The test runs after the K3.3-D switch. It invalidates the stack page, the
/// kernel entry page and then the whole address space. The kernel must keep
/// running, refill the TLB and use the stack normally.
pub fn self_test(paging: PagingSnapshot) -> bool {
    unsafe {
        crate::serial::write_line("[MEMORY] TLB self-test started.");
    }

    let width = match paging.state.levels() {
        PagingLevels::Four => VirtualAddressWidth::FourLevel,
        PagingLevels::Five => VirtualAddressWidth::FiveLevel,
    };

    let stack = stack_pointer() & !0xfff;
    let kernel_entry = crate::_start as *const () as u64;
    let probe_input = 0xfeed_face_dead_beefu64;
    let probe_expected = stack_probe(probe_input);

    for (label, address) in [
        ("stack page", stack),
        ("kernel entry page", kernel_entry & !0xfff),
    ] {
        let Some(virtual_address) = VirtualAddress::new(address, width).ok() else {
            unsafe {
                crate::serial::write_string("[MEMORY] TLB self-test failed: the ");
                crate::serial::write_string(label);
                crate::serial::write_line(" is not canonical.");
            }

            return false;
        };

        if !invalidate(TranslationChange::Replace(virtual_address)) {
            unsafe {
                crate::serial::write_string("[MEMORY] TLB self-test failed: the ");
                crate::serial::write_string(label);
                crate::serial::write_line(" invalidation was refused.");
            }

            return false;
        }

        unsafe {
            crate::serial::write_string("[MEMORY] Invalidated the ");
            crate::serial::write_string(label);
            crate::serial::write_line(".");
        }
    }

    match invalidate_all() {
        Ok(method) => unsafe {
            crate::serial::write_string("[MEMORY] Full address-space invalidation complete: ");
            crate::serial::write_string(method);
            crate::serial::write_line(".");
        },
        Err(reason) => {
            unsafe {
                crate::serial::write_string("[MEMORY] TLB self-test failed: ");
                crate::serial::write_line(reason);
            }

            return false;
        }
    }

    // The TLB must refill from the current root, and the stack must stay
    // usable after both kinds of invalidation.
    if stack_probe(probe_input) != probe_expected {
        unsafe {
            crate::serial::write_line("[MEMORY] TLB self-test failed: the stack probe changed.");
        }

        return false;
    }

    unsafe {
        crate::serial::write_string("[MEMORY] Active CR3 after TLB flush: ");
        crate::write_hex_u64(read_cr3());
        crate::serial::write_line("");

        crate::serial::write_line("[MEMORY] TLB self-test passed.");
    }

    true
}
