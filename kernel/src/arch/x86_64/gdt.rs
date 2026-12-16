// NOVA OS x86-64 Global Descriptor Table.

use core::mem::size_of;
use core::ptr::{addr_of, addr_of_mut, copy_nonoverlapping, write_unaligned};

use super::tss::{
    self, DOUBLE_FAULT_IST_INDEX, KERNEL_STACK_SIZE, MACHINE_CHECK_IST_INDEX, NMI_IST_INDEX,
    TaskStateSegment,
};

/// Number of 64-bit entries in the NOVA GDT.
///
/// The TSS descriptor occupies two entries. Two entries preserve Limine's
/// existing selectors during the descriptor-table transition. Two more
/// describe the ring-3 code and data segments.
pub const GDT_ENTRY_COUNT: usize = 9;

/// Kernel code segment selector.
pub const KERNEL_CODE_SELECTOR: u16 = 0x08;

/// Kernel data segment selector.
pub const KERNEL_DATA_SELECTOR: u16 = 0x10;

/// Task State Segment selector.
pub const TSS_SELECTOR: u16 = 0x18;

/// Limine's existing x86-64 code selector.
pub const LIMINE_CODE_SELECTOR: u16 = 0x28;

/// Ring-3 code selector.
pub const USER_CODE_SELECTOR: u16 = 0x38;

/// Ring-3 data selector.
pub const USER_DATA_SELECTOR: u16 = 0x40;

const NULL_DESCRIPTOR: u64 = 0;
const KERNEL_CODE_DESCRIPTOR: u64 = 0x00AF_9A00_0000_FFFF;
const KERNEL_DATA_DESCRIPTOR: u64 = 0x00CF_9200_0000_FFFF;
const USER_CODE_DESCRIPTOR: u64 = 0x00AF_FA00_0000_FFFF;
const USER_DATA_DESCRIPTOR: u64 = 0x00CF_F200_0000_FFFF;

/// Constructs a 64-bit available TSS descriptor.
///
/// The encoding lives in `nova-cpu`, where it is unit-tested together with
/// the matching decoder.
pub const fn build_tss_descriptor(base: u64, limit: u32) -> [u64; 2] {
    nova_cpu::descriptor::build_tss_descriptor(base, limit)
}

/// Returns the two live GDT entries for the task-state segment.
pub fn tss_descriptor() -> [u64; 2] {
    // Safety: entries 3 and 4 hold the TSS descriptor and are copied out of
    // the GDT with unaligned reads.
    unsafe {
        let entries = core::ptr::addr_of!(KERNEL_GDT).cast::<u64>();
        [
            core::ptr::read_unaligned(entries.add(3)),
            core::ptr::read_unaligned(entries.add(4)),
        ]
    }
}

/// Returns true when the static code, data and null descriptors in the live
/// GDT still match the configuration built at initialization.
///
/// The TSS pair is checked separately because `LTR` changes its busy bit.
pub fn static_entries_valid() -> bool {
    let entries = core::ptr::addr_of!(KERNEL_GDT).cast::<u64>();
    // The processor sets the accessed bit (bit 0 of the access byte, bit 40 of
    // the descriptor) when a segment selector is loaded. Mask it out so live
    // validation accepts the expected hardware update without accepting any
    // other descriptor change.
    const ACCESSED_BIT: u64 = 1 << 40;
    const COMPARE_MASK: u64 = !ACCESSED_BIT;
    let expected = [
        (0usize, NULL_DESCRIPTOR),
        (1, KERNEL_CODE_DESCRIPTOR),
        (2, KERNEL_DATA_DESCRIPTOR),
        (5, KERNEL_CODE_DESCRIPTOR),
        (6, KERNEL_DATA_DESCRIPTOR),
        (7, USER_CODE_DESCRIPTOR),
        (8, USER_DATA_DESCRIPTOR),
    ];

    for (index, value) in expected {
        // Safety: every index is inside the GDT and each entry is read without
        // creating a reference into the mutable static.
        let actual = unsafe { core::ptr::read_unaligned(entries.add(index)) };

        if (actual & COMPARE_MASK) != (value & COMPARE_MASK) {
            return false;
        }
    }

    true
}

/// Constructs the NOVA x86-64 Global Descriptor Table.
pub fn build(tss_base: u64) -> [u64; GDT_ENTRY_COUNT] {
    let limit = (TaskStateSegment::size() - 1) as u32;

    let [tss_low, tss_high] = build_tss_descriptor(tss_base, limit);

    [
        NULL_DESCRIPTOR,
        KERNEL_CODE_DESCRIPTOR,
        KERNEL_DATA_DESCRIPTOR,
        tss_low,
        tss_high,
        KERNEL_CODE_DESCRIPTOR,
        KERNEL_DATA_DESCRIPTOR,
        USER_CODE_DESCRIPTOR,
        USER_DATA_DESCRIPTOR,
    ]
}

/// The descriptor loaded into the GDTR register.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct GdtPointer {
    limit: u16,
    base: u64,
}

/// Permanently stored NOVA Global Descriptor Table.
pub static mut KERNEL_GDT: [u64; GDT_ENTRY_COUNT] = [0; GDT_ENTRY_COUNT];

/// Permanent GDTR descriptor.
static mut GDTR: GdtPointer = GdtPointer { limit: 0, base: 0 };

const _: () = assert!(GDT_ENTRY_COUNT == 9);

// ============================================================
// GDT ACTIVATION ASSEMBLY
// ============================================================

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_load_gdt
    nova_load_gdt:
        // RDI points to the new GDTR descriptor.
        lgdt [rdi]

        // Reload CS using a far return.
        push {code_selector}
        lea rax, [rip + .Lnova_gdt_reloaded]
        push rax
        retfq

    .Lnova_gdt_reloaded:
        // Reload kernel data segments.
        mov ax, {data_selector}
        mov ds, ax
        mov es, ax
        mov ss, ax

        // Clear the FS and GS selectors.
        xor eax, eax
        mov fs, ax
        mov gs, ax

        // Activate the Task State Segment.
        mov ax, {tss_selector}
        ltr ax

        ret
    "#,
    code_selector = const KERNEL_CODE_SELECTOR,
    data_selector = const KERNEL_DATA_SELECTOR,
    tss_selector = const TSS_SELECTOR,
);

unsafe extern "C" {
    fn nova_load_gdt(gdt_pointer: *const GdtPointer);
}

// ============================================================
// GDT AND TSS INITIALIZATION
// ============================================================

/// Prepares the NOVA GDT and TSS in permanent kernel memory.
///
/// Configures:
/// - RSP0: kernel privilege-transition stack.
/// - IST 1: Non-Maskable Interrupt stack.
/// - IST 2: Double Fault stack.
/// - IST 3: Machine Check stack.
///
/// Constructs the GDT and GDTR descriptors.
///
/// This function does not activate the GDT or TSS.
///
/// # Safety
///
/// Must be called during single-core kernel initialization, before
/// other code accesses or modifies these static structures.
pub unsafe fn initialize() {
    unsafe {
        // Obtain raw pointers to permanent kernel storage.
        let stack_ptr = addr_of_mut!(tss::KERNEL_STACK);
        let nmi_stack_ptr = addr_of_mut!(tss::NMI_STACK);
        let double_fault_stack_ptr = addr_of_mut!(tss::DOUBLE_FAULT_STACK);
        let machine_check_stack_ptr = addr_of_mut!(tss::MACHINE_CHECK_STACK);
        let tss_ptr = addr_of_mut!(tss::KERNEL_TSS);

        // Calculate the top of the normal kernel stack.
        let stack_bytes = addr_of_mut!((*stack_ptr).bytes).cast::<u8>();
        let stack_top = stack_bytes.add(KERNEL_STACK_SIZE) as u64;

        // Calculate the top of each dedicated IST stack.
        let nmi_bytes = addr_of_mut!((*nmi_stack_ptr).bytes).cast::<u8>();
        let nmi_stack_top = nmi_bytes.add(KERNEL_STACK_SIZE) as u64;

        let double_fault_bytes = addr_of_mut!((*double_fault_stack_ptr).bytes).cast::<u8>();
        let double_fault_stack_top = double_fault_bytes.add(KERNEL_STACK_SIZE) as u64;

        let machine_check_bytes = addr_of_mut!((*machine_check_stack_ptr).bytes).cast::<u8>();
        let machine_check_stack_top = machine_check_bytes.add(KERNEL_STACK_SIZE) as u64;

        // Obtain a raw pointer to the packed TSS IST array.
        let ist_ptr = addr_of_mut!((*tss_ptr).ist).cast::<u64>();

        // Configure the TSS ring-0 privilege-transition stack.
        write_unaligned(addr_of_mut!((*tss_ptr).rsp[0]), stack_top);

        // Configure IST 1: Non-Maskable Interrupt.
        write_unaligned(ist_ptr.add((NMI_IST_INDEX - 1) as usize), nmi_stack_top);

        // Configure IST 2: Double Fault.
        write_unaligned(
            ist_ptr.add((DOUBLE_FAULT_IST_INDEX - 1) as usize),
            double_fault_stack_top,
        );

        // Configure IST 3: Machine Check.
        write_unaligned(
            ist_ptr.add((MACHINE_CHECK_IST_INDEX - 1) as usize),
            machine_check_stack_top,
        );

        // Construct the GDT using the permanent TSS address.
        let descriptors = build(tss_ptr as u64);

        // Copy the descriptors into permanent GDT storage.
        copy_nonoverlapping(
            descriptors.as_ptr(),
            addr_of_mut!(KERNEL_GDT).cast::<u64>(),
            GDT_ENTRY_COUNT,
        );

        // Prepare the GDTR descriptor.
        addr_of_mut!(GDTR).write(GdtPointer {
            limit: (size_of::<[u64; GDT_ENTRY_COUNT]>() - 1) as u16,
            base: addr_of!(KERNEL_GDT) as u64,
        });
    }
}

/// Loads the NOVA GDT, reloads the segment registers and activates the TSS.
///
/// A temporary IDT must already be installed before calling this function.
///
/// # Safety
///
/// - GDT and TSS initialization must have completed.
/// - The temporary IDT must be active.
/// - Must execute during single-core initialization.
/// - Interrupts must remain disabled.
pub unsafe fn activate() {
    unsafe {
        // Ensure maskable interrupts remain disabled during activation.
        core::arch::asm!("cli", options(nomem, nostack));

        // Load the GDT, reload segment registers and execute LTR.
        nova_load_gdt(addr_of!(GDTR));
    }
}
