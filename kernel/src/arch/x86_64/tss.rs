// NOVA OS x86-64 Task State Segment.

use core::mem::{align_of, size_of};
use core::ptr::addr_of;

/// Number of Interrupt Stack Table entries.
pub const IST_ENTRY_COUNT: usize = 7;

/// Dedicated kernel stack size: 256 KiB per stack.
///
/// The signed-container verifier parses a bounded manifest and validates an
/// ELF64 payload on the ring-0 syscall stack. Its bounded work needs about
/// 80 KiB of stack for the largest embedded payload, so the kernel stack is
/// 256 KiB to keep that work clear of the guard with headroom.
pub const KERNEL_STACK_SIZE: usize = 256 * 1024;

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

// Architectural invariants for the 64-bit TSS layout and the dedicated
// stacks. A change to the packed layout or stack alignment must fail the
// build before the processor can load a malformed TSS or IST entry.
const _: () = assert!(size_of::<TaskStateSegment>() == 104);
const _: () = assert!(size_of::<TaskStateSegment>().is_multiple_of(4));
const _: () = assert!(KERNEL_STACK_SIZE >= 4096);
const _: () = assert!(KERNEL_STACK_SIZE.is_multiple_of(16));
const _: () = assert!(align_of::<KernelStack>() >= 16);
const _: () = assert!(NMI_IST_INDEX == 1);
const _: () = assert!(DOUBLE_FAULT_IST_INDEX == 2);
const _: () = assert!(MACHINE_CHECK_IST_INDEX == 3);
const _: () = assert!(IST_ENTRY_COUNT == 7);

/// Identifies one of the four kernel stacks that the TSS describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackId {
    /// Ring-0 privilege-transition stack, loaded from `RSP0`.
    Kernel,
    /// Non-Maskable Interrupt stack, IST 1.
    Nmi,
    /// Double-fault stack, IST 2.
    DoubleFault,
    /// Machine-check stack, IST 3.
    MachineCheck,
}

impl StackId {
    /// Returns the report name of the stack.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Kernel => "kernel",
            Self::Nmi => "NMI",
            Self::DoubleFault => "double fault",
            Self::MachineCheck => "machine check",
        }
    }
}

/// Returns the `(base, top)` addresses of a kernel stack.
///
/// The top address is one byte past the last byte of the stack.
pub fn stack_bounds(id: StackId) -> (u64, u64) {
    // Safety: the expression takes addresses of static storage only. It
    // dereferences nothing.
    let base = unsafe {
        match id {
            StackId::Kernel => addr_of!(KERNEL_STACK.bytes) as u64,
            StackId::Nmi => addr_of!(NMI_STACK.bytes) as u64,
            StackId::DoubleFault => addr_of!(DOUBLE_FAULT_STACK.bytes) as u64,
            StackId::MachineCheck => addr_of!(MACHINE_CHECK_STACK.bytes) as u64,
        }
    };

    (base, base + KERNEL_STACK_SIZE as u64)
}

/// Returns the expected `RSP0` value.
pub fn expected_rsp0() -> u64 {
    stack_bounds(StackId::Kernel).1
}

/// Returns the expected top address for an IST index.
pub fn expected_ist(index: u8) -> Option<u64> {
    let id = match index {
        NMI_IST_INDEX => StackId::Nmi,
        DOUBLE_FAULT_IST_INDEX => StackId::DoubleFault,
        MACHINE_CHECK_IST_INDEX => StackId::MachineCheck,
        _ => return None,
    };

    Some(stack_bounds(id).1)
}

/// Reads one RSP field from the live TSS.
///
/// Index 0 is the ring-0 privilege-transition stack (`RSP0`). Indices 1 and 2
/// are unused because NOVA has no ring-1 or ring-2 execution, but validation
/// still requires them to stay zero.
///
/// # Safety
///
/// The TSS struct is packed, so the field is read unaligned. The caller must
/// run after TSS initialization and pass an index in 0..3.
pub unsafe fn read_rsp(index: usize) -> u64 {
    debug_assert!(index < 3);

    unsafe { core::ptr::read_unaligned(addr_of!(KERNEL_TSS.rsp[index])) }
}

/// Reads the `RSP0` field from the live TSS.
///
/// # Safety
///
/// The TSS struct is packed, so the field is read unaligned. The caller must
/// run after TSS initialization.
pub unsafe fn read_rsp0() -> u64 {
    unsafe { read_rsp(0) }
}

/// Reads one IST field from the live TSS.
///
/// `index` is the hardware IST index used by an interrupt gate: 1 selects
/// `IST1`, which is array element 0. Valid values are 1 through 7.
///
/// # Safety
///
/// The TSS struct is packed, so the field is read unaligned. The caller must
/// run after TSS initialization and pass an index in 1..=7.
pub unsafe fn read_ist(index: u8) -> u64 {
    debug_assert!((1..=7).contains(&index));

    unsafe { core::ptr::read_unaligned(addr_of!(KERNEL_TSS.ist[(index - 1) as usize])) }
}

/// Reads the I/O permission map base from the live TSS.
///
/// A value equal to the TSS size places the map one byte past the TSS limit and
/// therefore denies every port access from ring 3.
///
/// # Safety
///
/// The TSS struct is packed, so the field is read unaligned. The caller must
/// run after TSS initialization.
pub unsafe fn read_iomap_base() -> u16 {
    unsafe { core::ptr::read_unaligned(addr_of!(KERNEL_TSS.iomap_base)) }
}
