
//! NOVA OS x86-64 Global Descriptor Table.

use core::ptr::{addr_of_mut, copy_nonoverlapping, write_unaligned};

use super::tss::{
    self, DOUBLE_FAULT_IST_INDEX, KERNEL_STACK_SIZE, MACHINE_CHECK_IST_INDEX, NMI_IST_INDEX,
    TaskStateSegment,
};

/// Number of 64-bit entries in the NOVA GDT.
///
/// The TSS descriptor occupies two consecutive entries.
pub const GDT_ENTRY_COUNT: usize = 5;

/// Kernel code segment selector.
pub const KERNEL_CODE_SELECTOR: u16 = 0x08;

/// Kernel data segment selector.
pub const KERNEL_DATA_SELECTOR: u16 = 0x10;

/// Task State Segment selector.
pub const TSS_SELECTOR: u16 = 0x18;

const NULL_DESCRIPTOR: u64 = 0;
const KERNEL_CODE_DESCRIPTOR: u64 = 0x00AF_9A00_0000_FFFF;
const KERNEL_DATA_DESCRIPTOR: u64 = 0x00CF_9200_0000_FFFF;

/// Constructs a 64-bit available TSS descriptor.
///
/// The descriptor occupies two consecutive GDT entries.
pub const fn build_tss_descriptor(base: u64, limit: u32) -> [u64; 2] {
    let low = (limit as u64 & 0xFFFF)
        | ((base & 0xFFFF) << 16)
        | (((base >> 16) & 0xFF) << 32)
        | (0x89u64 << 40)
        | (((limit as u64 >> 16) & 0x0F) << 48)
        | (((base >> 24) & 0xFF) << 56);

    let high = base >> 32;

    [low, high]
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
    ]
}

/// Permanently stored NOVA Global Descriptor Table.
pub static mut KERNEL_GDT: [u64; GDT_ENTRY_COUNT] = [0; GDT_ENTRY_COUNT];

/// Prepares the NOVA GDT and TSS in permanent kernel memory.
///
/// Configures:
/// - RSP0: kernel privilege-transition stack.
/// - IST 1: Non-Maskable Interrupt stack.
/// - IST 2: Double Fault stack.
/// - IST 3: Machine Check stack.
///
/// Constructs the TSS descriptor inside the GDT.
///
/// This function does not load the GDT into the CPU or activate
/// the TSS.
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
    }
}
