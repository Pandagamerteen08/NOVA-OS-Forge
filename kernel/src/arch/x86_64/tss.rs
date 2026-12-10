// NOVA OS x86-64 Task State Segment.

use core::mem::size_of;

/// Number of Interrupt Stack Table entries.
pub const IST_ENTRY_COUNT: usize = 7;

/// Dedicated kernel stack size: 32 KiB per stack.
pub const KERNEL_STACK_SIZE: usize = 32 * 1024;

/// IST index for the Non-Maskable Interrupt handler.
pub const NMI_IST_INDEX: u8 = 1;

/// IST index for the Double Fault handler.
pub const DOUBLE_FAULT_IST_INDEX: u8 = 2;

/// IST index for the Machine Check handler.
pub const MACHINE_CHECK_IST_INDEX: u8 = 3;

/// 64-bit x86 Task State Segment.
#[repr(C, packed(4))]
pub struct TaskStateSegment {
    reserved0: u32,
    pub rsp: [u64; 3],
    reserved1: u64,
    pub ist: [u64; IST_ENTRY_COUNT],
    reserved2: u64,
    reserved3: u16,
    pub iomap_base: u16,
}

impl TaskStateSegment {
    pub const fn new() -> Self {
        Self {
            reserved0: 0,
            rsp: [0; 3],
            reserved1: 0,
            ist: [0; IST_ENTRY_COUNT],
            reserved2: 0,
            reserved3: 0,
            iomap_base: size_of::<Self>() as u16,
        }
    }

    pub const fn size() -> usize {
        size_of::<Self>()
    }
}

impl Default for TaskStateSegment {
    fn default() -> Self {
        Self::new()
    }
}

/// Statically allocated, 16-byte-aligned kernel stack.
#[repr(C, align(16))]
pub struct KernelStack {
    pub bytes: [u8; KERNEL_STACK_SIZE],
}

impl KernelStack {
    pub const fn new() -> Self {
        Self {
            bytes: [0; KERNEL_STACK_SIZE],
        }
    }
}

/// Permanent NOVA kernel TSS.
pub static mut KERNEL_TSS: TaskStateSegment = TaskStateSegment::new();

/// Kernel privilege-transition stack (RSP0).
pub static mut KERNEL_STACK: KernelStack = KernelStack::new();

/// Dedicated Non-Maskable Interrupt stack (IST 1).
pub static mut NMI_STACK: KernelStack = KernelStack::new();

/// Dedicated Double Fault stack (IST 2).
pub static mut DOUBLE_FAULT_STACK: KernelStack = KernelStack::new();

/// Dedicated Machine Check stack (IST 3).
pub static mut MACHINE_CHECK_STACK: KernelStack = KernelStack::new();
