// NOVA OS x86-64 Interrupt Descriptor Table.

use core::arch::asm;
use core::mem::size_of;
use core::ptr::addr_of_mut;

use super::gdt::{KERNEL_CODE_SELECTOR, LIMINE_CODE_SELECTOR};
use super::tss::{DOUBLE_FAULT_IST_INDEX, MACHINE_CHECK_IST_INDEX, NMI_IST_INDEX};

/// Number of entries in the x86-64 IDT.
pub const IDT_ENTRY_COUNT: usize = 256;

/// Number of architecturally defined exception vectors.
pub const EXCEPTION_COUNT: usize = 32;

/// Interrupt gate attributes: present, DPL 0, 64-bit interrupt gate.
const INTERRUPT_GATE_ATTRIBUTES: u8 = 0x8E;

/// A 64-bit x86-64 interrupt gate.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct IdtEntry {
    offset_low: u16,
    selector: u16,
    ist: u8,
    attributes: u8,
    offset_middle: u16,
    offset_high: u32,
    reserved: u32,
}

impl IdtEntry {
    /// Creates an absent IDT entry.
    pub const fn missing() -> Self {
        Self {
            offset_low: 0,
            selector: 0,
            ist: 0,
            attributes: 0,
            offset_middle: 0,
            offset_high: 0,
            reserved: 0,
        }
    }

    /// Creates a present 64-bit interrupt gate using the NOVA code selector.
    pub const fn new(handler: u64, ist_index: u8) -> Self {
        Self::new_with_selector(handler, KERNEL_CODE_SELECTOR, ist_index)
    }

    /// Creates a present 64-bit interrupt gate using a specified code selector.
    const fn new_with_selector(handler: u64, selector: u16, ist_index: u8) -> Self {
        Self {
            offset_low: handler as u16,
            selector,
            ist: ist_index & 0x07,
            attributes: INTERRUPT_GATE_ATTRIBUTES,
            offset_middle: (handler >> 16) as u16,
            offset_high: (handler >> 32) as u32,
            reserved: 0,
        }
    }
}

/// The IDT register descriptor loaded by the LIDT instruction.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct IdtPointer {
    limit: u16,
    base: u64,
}

impl IdtPointer {
    const fn empty() -> Self {
        Self { limit: 0, base: 0 }
    }
}

/// Permanent NOVA IDT storage.
///
/// Exception vectors 0 through 31 are populated during initialization.
/// Other entries remain absent until their handlers are implemented.
pub static mut IDT: [IdtEntry; IDT_ENTRY_COUNT] = [IdtEntry::missing(); IDT_ENTRY_COUNT];

/// Permanent IDTR descriptor.
static mut IDTR: IdtPointer = IdtPointer::empty();

/// Temporary IDT used while transitioning away from Limine's GDT.
static mut TRANSITION_IDT: [IdtEntry; IDT_ENTRY_COUNT] = [IdtEntry::missing(); IDT_ENTRY_COUNT];

/// IDTR descriptor for the temporary transition IDT.
static mut TRANSITION_IDTR: IdtPointer = IdtPointer::empty();

const _: () = assert!(size_of::<IdtEntry>() == 16);
const _: () = assert!(size_of::<IdtPointer>() == 10);

// ============================================================
// TRANSITION EXCEPTION HANDLER
// ============================================================

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_transition_exception
    nova_transition_exception:
        cli
    1:
        hlt
        jmp 1b
"#
);

// ============================================================
// EXCEPTION ENTRY ASSEMBLY
// ============================================================

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_exception_0
    nova_exception_0:
        push 0
        push 0
        jmp nova_exception_common

    .global nova_exception_1
    nova_exception_1:
        push 0
        push 1
        jmp nova_exception_common

    .global nova_exception_2
    nova_exception_2:
        push 0
        push 2
        jmp nova_exception_common

    .global nova_exception_3
    nova_exception_3:
        push 0
        push 3
        jmp nova_exception_common

    .global nova_exception_4
    nova_exception_4:
        push 0
        push 4
        jmp nova_exception_common

    .global nova_exception_5
    nova_exception_5:
        push 0
        push 5
        jmp nova_exception_common

    .global nova_exception_6
    nova_exception_6:
        push 0
        push 6
        jmp nova_exception_common

    .global nova_exception_7
    nova_exception_7:
        push 0
        push 7
        jmp nova_exception_common

    .global nova_exception_8
    nova_exception_8:
        push 8
        jmp nova_exception_common

    .global nova_exception_9
    nova_exception_9:
        push 0
        push 9
        jmp nova_exception_common

    .global nova_exception_10
    nova_exception_10:
        push 10
        jmp nova_exception_common

    .global nova_exception_11
    nova_exception_11:
        push 11
        jmp nova_exception_common

    .global nova_exception_12
    nova_exception_12:
        push 12
        jmp nova_exception_common

    .global nova_exception_13
    nova_exception_13:
        push 13
        jmp nova_exception_common

    .global nova_exception_14
    nova_exception_14:
        push 14
        jmp nova_exception_common

    .global nova_exception_15
    nova_exception_15:
        push 0
        push 15
        jmp nova_exception_common

    .global nova_exception_16
    nova_exception_16:
        push 0
        push 16
        jmp nova_exception_common

    .global nova_exception_17
    nova_exception_17:
        push 17
        jmp nova_exception_common

    .global nova_exception_18
    nova_exception_18:
        push 0
        push 18
        jmp nova_exception_common

    .global nova_exception_19
    nova_exception_19:
        push 0
        push 19
        jmp nova_exception_common

    .global nova_exception_20
    nova_exception_20:
        push 0
        push 20
        jmp nova_exception_common

    .global nova_exception_21
    nova_exception_21:
        push 21
        jmp nova_exception_common

    .global nova_exception_22
    nova_exception_22:
        push 0
        push 22
        jmp nova_exception_common

    .global nova_exception_23
    nova_exception_23:
        push 0
        push 23
        jmp nova_exception_common

    .global nova_exception_24
    nova_exception_24:
        push 0
        push 24
        jmp nova_exception_common

    .global nova_exception_25
    nova_exception_25:
        push 0
        push 25
        jmp nova_exception_common

    .global nova_exception_26
    nova_exception_26:
        push 0
        push 26
        jmp nova_exception_common

    .global nova_exception_27
    nova_exception_27:
        push 0
        push 27
        jmp nova_exception_common

    .global nova_exception_28
    nova_exception_28:
        push 0
        push 28
        jmp nova_exception_common

    .global nova_exception_29
    nova_exception_29:
        push 29
        jmp nova_exception_common

    .global nova_exception_30
    nova_exception_30:
        push 30
        jmp nova_exception_common

    .global nova_exception_31
    nova_exception_31:
        push 0
        push 31
        jmp nova_exception_common

    // Shared exception entry routine.
    // Normalized stack layout before register saving:
    //   [rsp + 0]  Exception vector
    //   [rsp + 8]  Error code
    //   [rsp + 16] Instruction pointer (RIP)
    //   [rsp + 24] Code segment (CS)
    //   [rsp + 32] RFLAGS

    .global nova_exception_common
    nova_exception_common:
        cld

        push rax
        push rbx
        push rcx
        push rdx
        push rsi
        push rdi
        push rbp
        push r8
        push r9
        push r10
        push r11
        push r12
        push r13
        push r14
        push r15

        mov rdi, [rsp + 120]
        mov rsi, [rsp + 128]
        mov rdx, [rsp + 136]
        mov rcx, [rsp + 144]
        mov r8,  [rsp + 152]

        xor r9d, r9d
        cmp rdi, 14
        jne 1f
        mov r9, cr2

    1:
        and rsp, -16
        call nova_exception_handler
        ud2
"#
);

// ============================================================
// EXCEPTION HANDLER SYMBOLS
// ============================================================

unsafe extern "C" {
    fn nova_transition_exception();

    fn nova_exception_0();
    fn nova_exception_1();
    fn nova_exception_2();
    fn nova_exception_3();
    fn nova_exception_4();
    fn nova_exception_5();
    fn nova_exception_6();
    fn nova_exception_7();
    fn nova_exception_8();
    fn nova_exception_9();
    fn nova_exception_10();
    fn nova_exception_11();
    fn nova_exception_12();
    fn nova_exception_13();
    fn nova_exception_14();
    fn nova_exception_15();
    fn nova_exception_16();
    fn nova_exception_17();
    fn nova_exception_18();
    fn nova_exception_19();
    fn nova_exception_20();
    fn nova_exception_21();
    fn nova_exception_22();
    fn nova_exception_23();
    fn nova_exception_24();
    fn nova_exception_25();
    fn nova_exception_26();
    fn nova_exception_27();
    fn nova_exception_28();
    fn nova_exception_29();
    fn nova_exception_30();
    fn nova_exception_31();
}

/// Returns the assembly entry address for an exception vector.
fn exception_handler_address(vector: usize) -> u64 {
    let handler: unsafe extern "C" fn() = match vector {
        0 => nova_exception_0,
        1 => nova_exception_1,
        2 => nova_exception_2,
        3 => nova_exception_3,
        4 => nova_exception_4,
        5 => nova_exception_5,
        6 => nova_exception_6,
        7 => nova_exception_7,
        8 => nova_exception_8,
        9 => nova_exception_9,
        10 => nova_exception_10,
        11 => nova_exception_11,
        12 => nova_exception_12,
        13 => nova_exception_13,
        14 => nova_exception_14,
        15 => nova_exception_15,
        16 => nova_exception_16,
        17 => nova_exception_17,
        18 => nova_exception_18,
        19 => nova_exception_19,
        20 => nova_exception_20,
        21 => nova_exception_21,
        22 => nova_exception_22,
        23 => nova_exception_23,
        24 => nova_exception_24,
        25 => nova_exception_25,
        26 => nova_exception_26,
        27 => nova_exception_27,
        28 => nova_exception_28,
        29 => nova_exception_29,
        30 => nova_exception_30,
        31 => nova_exception_31,
        _ => unreachable!(),
    };

    handler as usize as u64
}

// ============================================================
// IDT INITIALIZATION
// ============================================================

/// Prepares the NOVA IDT and IDTR in permanent kernel memory.
///
/// This function does not execute LIDT and does not enable interrupts.
///
/// # Safety
///
/// Must be called during single-core kernel initialization, before
/// another execution context accesses or modifies the IDT.
pub unsafe fn initialize() {
    unsafe {
        let idt_ptr = addr_of_mut!(IDT);
        let entries = idt_ptr.cast::<IdtEntry>();

        for vector in 0..EXCEPTION_COUNT {
            let handler = exception_handler_address(vector);

            let ist_index = match vector {
                2 => NMI_IST_INDEX,
                8 => DOUBLE_FAULT_IST_INDEX,
                18 => MACHINE_CHECK_IST_INDEX,
                _ => 0,
            };

            entries.add(vector).write(IdtEntry::new(handler, ist_index));
        }

        addr_of_mut!(IDTR).write(IdtPointer {
            limit: (size_of::<[IdtEntry; IDT_ENTRY_COUNT]>() - 1) as u16,
            base: idt_ptr as u64,
        });
    }
}

// ============================================================
// IDT ACTIVATION
// ============================================================

/// Installs a temporary IDT while Limine's GDT is still active.
///
/// Every vector points to a minimal emergency handler using Limine's
/// existing code selector. This protects the GDT transition from an
/// unexpected exception before the permanent NOVA IDT is installed.
///
/// # Safety
///
/// - Must run before the NOVA GDT is loaded.
/// - Limine's code selector must still be valid.
/// - Interrupts must remain disabled.
pub unsafe fn activate_transition() {
    unsafe {
        asm!("cli", options(nomem, nostack));

        let handler = nova_transition_exception as *const () as usize as u64;
        let idt_ptr = addr_of_mut!(TRANSITION_IDT);
        let entries = idt_ptr.cast::<IdtEntry>();

        for vector in 0..IDT_ENTRY_COUNT {
            entries.add(vector).write(IdtEntry::new_with_selector(
                handler,
                LIMINE_CODE_SELECTOR,
                0,
            ));
        }

        addr_of_mut!(TRANSITION_IDTR).write(IdtPointer {
            limit: (size_of::<[IdtEntry; IDT_ENTRY_COUNT]>() - 1) as u16,
            base: idt_ptr as u64,
        });

        let idtr_ptr = addr_of_mut!(TRANSITION_IDTR);

        asm!(
            "lidt [{}]",
            in(reg) idtr_ptr,
            options(nostack, preserves_flags)
        );
    }
}

/// Installs the permanent NOVA IDT.
///
/// This must be called after the NOVA GDT is active and the TSS has
/// been loaded. The permanent IDT uses the NOVA kernel code selector
/// and the configured IST stacks.
///
/// Interrupts remain disabled.
///
/// # Safety
///
/// - The permanent IDT must have been initialized.
/// - The NOVA GDT must be active.
/// - The TSS must have been loaded with LTR.
/// - Interrupts must remain disabled.
pub unsafe fn activate() {
    unsafe {
        asm!("cli", options(nomem, nostack));

        let idtr_ptr = addr_of_mut!(IDTR);

        asm!(
            "lidt [{}]",
            in(reg) idtr_ptr,
            options(nostack, preserves_flags)
        );
    }
}

// ============================================================
// RUST EXCEPTION HANDLER
// ============================================================

/// Returns a readable name for an x86-64 CPU exception.
fn exception_name(vector: u64) -> &'static str {
    match vector {
        0 => "DIVIDE ERROR",
        1 => "DEBUG",
        2 => "NON-MASKABLE INTERRUPT",
        3 => "BREAKPOINT",
        4 => "OVERFLOW",
        5 => "BOUND RANGE EXCEEDED",
        6 => "INVALID OPCODE",
        7 => "DEVICE NOT AVAILABLE",
        8 => "DOUBLE FAULT",
        9 => "RESERVED",
        10 => "INVALID TSS",
        11 => "SEGMENT NOT PRESENT",
        12 => "STACK SEGMENT FAULT",
        13 => "GENERAL PROTECTION FAULT",
        14 => "PAGE FAULT",
        15 => "RESERVED",
        16 => "X87 FLOATING-POINT EXCEPTION",
        17 => "ALIGNMENT CHECK",
        18 => "MACHINE CHECK",
        19 => "SIMD FLOATING-POINT EXCEPTION",
        20 => "VIRTUALIZATION EXCEPTION",
        21 => "CONTROL PROTECTION EXCEPTION",
        22..=27 => "RESERVED",
        28 => "HYPERVISOR INJECTION EXCEPTION",
        29 => "VMM COMMUNICATION EXCEPTION",
        30 => "SECURITY EXCEPTION",
        31 => "RESERVED",
        _ => "UNKNOWN EXCEPTION",
    }
}

/// Receives normalized CPU exception information from assembly.
///
/// Arguments:
/// - vector: CPU exception vector.
/// - error_code: CPU-provided error code or zero.
/// - instruction_pointer: interrupted instruction address.
/// - code_segment: active code segment selector.
/// - processor_flags: saved RFLAGS register.
/// - fault_address: CR2 for page faults, otherwise zero.
///
/// This initial handler reports the exception and halts the processor.
#[unsafe(no_mangle)]
pub extern "C" fn nova_exception_handler(
    vector: u64,
    error_code: u64,
    instruction_pointer: u64,
    code_segment: u64,
    processor_flags: u64,
    fault_address: u64,
) -> ! {
    unsafe {
        crate::serial::write_line("");
        crate::serial::write_line("========================================");
        crate::serial::write_line("[EXCEPTION] NOVA CPU EXCEPTION");
        crate::serial::write_string("[EXCEPTION] Type: ");
        crate::serial::write_line(exception_name(vector));

        crate::serial::write_string("[EXCEPTION] Vector: ");
    }

    crate::write_hex_u64(vector);

    unsafe {
        crate::serial::write_line("");
        crate::serial::write_string("[EXCEPTION] Error code: ");
    }

    crate::write_hex_u64(error_code);

    unsafe {
        crate::serial::write_line("");
        crate::serial::write_string("[EXCEPTION] Instruction pointer: ");
    }

    crate::write_hex_u64(instruction_pointer);

    unsafe {
        crate::serial::write_line("");
        crate::serial::write_string("[EXCEPTION] Code segment: ");
    }

    crate::write_hex_u64(code_segment);

    unsafe {
        crate::serial::write_line("");
        crate::serial::write_string("[EXCEPTION] Processor flags: ");
    }

    crate::write_hex_u64(processor_flags);

    if vector == 14 {
        unsafe {
            crate::serial::write_line("");
            crate::serial::write_string("[EXCEPTION] Page fault address: ");
        }

        crate::write_hex_u64(fault_address);
    }

    unsafe {
        crate::serial::write_line("");
        crate::serial::write_line("[EXCEPTION] System halted.");
        crate::serial::write_line("========================================");
    }

    crate::halt();
}
