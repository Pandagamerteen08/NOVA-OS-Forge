// NOVA OS x86-64 Interrupt Descriptor Table.

use core::arch::asm;
use core::mem::size_of;
use core::ptr::addr_of_mut;

use nova_cpu::descriptor::IdtGate;

use super::gdt::{KERNEL_CODE_SELECTOR, LIMINE_CODE_SELECTOR};
use super::tss::{DOUBLE_FAULT_IST_INDEX, MACHINE_CHECK_IST_INDEX, NMI_IST_INDEX};

/// Number of entries in the x86-64 IDT.
pub const IDT_ENTRY_COUNT: usize = 256;

/// Number of architecturally defined exception vectors.
pub const EXCEPTION_COUNT: usize = 32;

/// Alias kept for the existing kernel code. The encoding lives in `nova-cpu`
/// so the same code is unit-tested on the host.
pub use nova_cpu::descriptor::IdtGate as IdtEntry;

/// First software vector used by the controlled IST stack probes.
#[cfg(feature = "exception-test")]
pub const IST_PROBE_FIRST_VECTOR: u8 = 0x40;

/// Last software vector used by the controlled IST stack probes.
#[cfg(feature = "exception-test")]
pub const IST_PROBE_LAST_VECTOR: u8 = 0x42;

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
/// Other entries remain absent until their handlers are implemented. The
/// controlled exception test adds three software vectors.
pub static mut IDT: [IdtEntry; IDT_ENTRY_COUNT] = [IdtGate::ABSENT; IDT_ENTRY_COUNT];

/// Permanent IDTR descriptor.
static mut IDTR: IdtPointer = IdtPointer::empty();

/// Temporary IDT used while transitioning away from Limine's GDT.
static mut TRANSITION_IDT: [IdtEntry; IDT_ENTRY_COUNT] = [IdtGate::ABSENT; IDT_ENTRY_COUNT];

/// IDTR descriptor for the temporary transition IDT.
static mut TRANSITION_IDTR: IdtPointer = IdtPointer::empty();

const _: () = assert!(size_of::<IdtGate>() == 16);
const _: () = assert!(size_of::<IdtPointer>() == 10);

/// Returns the IDT gate for a vector.
///
/// The gate is read from the live IDT memory, not rebuilt from constants.
/// An out-of-range vector returns the absent gate sentinel instead of reading
/// outside the table.
pub fn gate(vector: usize) -> IdtGate {
    if vector >= IDT_ENTRY_COUNT {
        return IdtGate::ABSENT;
    }

    // Safety: the bounds check above keeps the index inside the IDT and the
    // gate is copied out of packed memory with an unaligned read.
    unsafe { core::ptr::read_unaligned(core::ptr::addr_of!(IDT[vector])) }
}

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
// INTERRUPT ENTRY ASSEMBLY
// ============================================================

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_irq_timer
    nova_irq_timer:
        push 0
        push 0x50
        jmp nova_interrupt_common

    .global nova_irq_ioapic
    nova_irq_ioapic:
        push 0
        push 0x51
        jmp nova_interrupt_common

    .global nova_irq_spurious
    nova_irq_spurious:
        push 0
        push 0xff
        jmp nova_interrupt_common

    // One dedicated device vector for the bounded edu driver test. The gate is
    // installed only while the test owns the vector.
    .global nova_irq_driver
    nova_irq_driver:
        push 0
        push 0x60
        jmp nova_interrupt_common

    // Dedicated PS/2 keyboard vector. The gate is installed only while the
    // keyboard driver owns the route.
    .global nova_irq_keyboard
    nova_irq_keyboard:
        push 0
        push 0x61
        jmp nova_interrupt_common

    // Interrupt gates have no CPU error code. Normalise the frame with a
    // zero error code, then share the register-save path.
    nova_interrupt_common:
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

        // rbx is saved above. Use it to recover the frame after the call.
        // rsi carries the frame pointer to the Rust dispatch path.
        mov rbx, rsp
        mov rsi, rsp
        mov rdi, [rsp + 120]
        and rsp, -16
        call nova_interrupt_handler
        mov rsp, rbx

        pop r15
        pop r14
        pop r13
        pop r12
        pop r11
        pop r10
        pop r9
        pop r8
        pop rbp
        pop rdi
        pop rsi
        pop rdx
        pop rcx
        pop rbx
        pop rax

        add rsp, 16
        iretq
"#
);

// ============================================================
// IST PROBE ASSEMBLY (controlled test build only)
// ============================================================

#[cfg(feature = "exception-test")]
core::arch::global_asm!(
    r#"
    .section .text

    .global nova_ist_probe_1
    nova_ist_probe_1:
        mov rdi, 1
        jmp nova_ist_probe_entry

    .global nova_ist_probe_2
    nova_ist_probe_2:
        mov rdi, 2
        jmp nova_ist_probe_entry

    .global nova_ist_probe_3
    nova_ist_probe_3:
        mov rdi, 3
        jmp nova_ist_probe_entry

    // Entry state: the processor switched to the stack selected by the gate
    // IST index. Five pushes keep the System V call alignment (16 bytes).
    nova_ist_probe_entry:
        cld
        push rax
        push rcx
        push rdx
        push rsi
        push rdi

        lea rsi, [rsp + 40]

        call nova_ist_probe_handler

        pop rdi
        pop rsi
        pop rdx
        pop rcx
        pop rax
        iretq
"#
);

// ============================================================
// HANDLER SYMBOLS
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

    fn nova_irq_timer();
    fn nova_irq_ioapic();
    fn nova_irq_spurious();
    fn nova_irq_driver();
    fn nova_irq_keyboard();

    #[cfg(feature = "exception-test")]
    fn nova_ist_probe_1();
    #[cfg(feature = "exception-test")]
    fn nova_ist_probe_2();
    #[cfg(feature = "exception-test")]
    fn nova_ist_probe_3();
}

/// Returns the timer interrupt stub address.
pub fn timer_stub_address() -> u64 {
    nova_irq_timer as *const () as u64
}

/// Returns the I/O APIC interrupt stub address.
pub fn ioapic_stub_address() -> u64 {
    nova_irq_ioapic as *const () as u64
}

/// Returns the spurious-interrupt stub address.
pub fn spurious_stub_address() -> u64 {
    nova_irq_spurious as *const () as u64
}

/// Returns the dedicated device-driver stub address (vector 0x60).
pub fn driver_stub_address() -> u64 {
    nova_irq_driver as *const () as u64
}

/// Returns the dedicated keyboard stub address (vector 0x61).
pub fn keyboard_stub_address() -> u64 {
    nova_irq_keyboard as *const () as u64
}

/// Clears one device interrupt gate.
///
/// # Safety
///
/// Maskable interrupts must be disabled and the vector must not be in use by
/// another route.
pub unsafe fn clear_interrupt_gate(vector: usize) -> Result<(), &'static str> {
    if !(EXCEPTION_COUNT..IDT_ENTRY_COUNT).contains(&vector) {
        return Err("the interrupt gate vector is invalid");
    }

    // Safety: the IDT is active and interrupts are disabled.
    unsafe {
        core::ptr::write_unaligned(core::ptr::addr_of_mut!(IDT[vector]), IdtGate::ABSENT);
    }

    Ok(())
}

/// Installs one present interrupt gate.
///
/// The caller must keep maskable interrupts disabled while the gate is
/// written and must not install a gate over an exception vector.
///
/// # Safety
///
/// The IDT must be initialized and active. The handler must use the same
/// interrupt frame that [`nova_interrupt_handler`] expects.
pub unsafe fn install_interrupt_gate(
    vector: u8,
    handler: u64,
    ist_index: u8,
) -> Result<(), &'static str> {
    if (vector as usize) < EXCEPTION_COUNT {
        return Err("an interrupt gate cannot replace an exception gate");
    }

    if handler == 0 {
        return Err("the interrupt handler address is zero");
    }

    if ist_index as usize > 7 {
        return Err("the interrupt IST index is invalid");
    }

    let entry = IdtGate::new(handler, KERNEL_CODE_SELECTOR, ist_index);

    // Safety: the IDT is active and the caller guarantees that interrupts are
    // disabled. The entry is written with an unaligned pointer operation.
    unsafe {
        core::ptr::write_unaligned(core::ptr::addr_of_mut!(IDT[vector as usize]), entry);
    }

    Ok(())
}

/// Installs one present ring-3 interrupt gate.
///
/// A gate with DPL 3 can be called from user mode with the `int` instruction.
///
/// # Safety
///
/// The IDT must be initialized and active. The handler must use the same
/// interrupt frame that [`nova_interrupt_handler`] expects.
pub unsafe fn install_user_interrupt_gate(
    vector: u8,
    handler: u64,
    ist_index: u8,
) -> Result<(), &'static str> {
    if (vector as usize) < EXCEPTION_COUNT {
        return Err("an interrupt gate cannot replace an exception gate");
    }

    if handler == 0 {
        return Err("the interrupt handler address is zero");
    }

    if ist_index as usize > 7 {
        return Err("the interrupt IST index is invalid");
    }

    let entry = IdtEntry::new_user(handler, KERNEL_CODE_SELECTOR, ist_index);

    // Safety: the IDT is active and the caller guarantees that interrupts are
    // disabled. The entry is written with an unaligned pointer operation.
    unsafe {
        core::ptr::write_unaligned(core::ptr::addr_of_mut!(IDT[vector as usize]), entry);
    }

    Ok(())
}

/// Receives a device interrupt from assembly.
///
/// Every interrupt gate clears `IF` on entry. The dispatch function acknowledges
/// the controller before it returns. The assembly frame restores every
/// general-purpose register and executes `iretq`.
#[unsafe(no_mangle)]
pub extern "C" fn nova_interrupt_handler(vector: u64, frame: u64) {
    super::interrupts::dispatch_with_frame(vector, frame);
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

/// Returns the IST index that an exception vector must use.
pub fn exception_ist_index(vector: u64) -> u8 {
    match vector {
        2 => NMI_IST_INDEX,
        8 => DOUBLE_FAULT_IST_INDEX,
        18 => MACHINE_CHECK_IST_INDEX,
        _ => 0,
    }
}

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
            let ist_index = exception_ist_index(vector as u64);

            entries
                .add(vector)
                .write(IdtGate::new(handler, KERNEL_CODE_SELECTOR, ist_index));
        }

        #[cfg(feature = "exception-test")]
        {
            let probes: [(u64, u8); 3] = [
                (nova_ist_probe_1 as *const () as u64, NMI_IST_INDEX),
                (nova_ist_probe_2 as *const () as u64, DOUBLE_FAULT_IST_INDEX),
                (
                    nova_ist_probe_3 as *const () as u64,
                    MACHINE_CHECK_IST_INDEX,
                ),
            ];

            for (offset, (handler, ist_index)) in probes.into_iter().enumerate() {
                entries
                    .add(IST_PROBE_FIRST_VECTOR as usize + offset)
                    .write(IdtGate::new(handler, KERNEL_CODE_SELECTOR, ist_index));
            }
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
            entries
                .add(vector)
                .write(IdtGate::new(handler, LIMINE_CODE_SELECTOR, 0));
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
// CONTROLLED IST PROBES
// ============================================================

/// Runs three software interrupts through dedicated test gates.
///
/// Each gate selects one IST index. The handler records the stack pointer
/// that the processor used and checks it against the configured stack range.
/// This proves the stack-selection mechanism. It does not prove real NMI,
/// double-fault or machine-check delivery.
#[cfg(feature = "exception-test")]
pub fn run_ist_probes() {
    unsafe {
        asm!("int 0x40");
        asm!("int 0x41");
        asm!("int 0x42");
    }
}

/// Receives the processor stack pointer observed inside an IST probe gate.
#[cfg(feature = "exception-test")]
#[unsafe(no_mangle)]
pub extern "C" fn nova_ist_probe_handler(index: u64, stack_pointer: u64) {
    use nova_cpu::stack::{contains, is_aligned};
    use tss::{KERNEL_STACK_SIZE, StackId, stack_bounds};

    let id = match index {
        1 => StackId::Nmi,
        2 => StackId::DoubleFault,
        3 => StackId::MachineCheck,
        _ => {
            unsafe {
                crate::serial::write_line("[TEST] IST probe: unknown index.");
            }
            crate::halt();
        }
    };

    let (base, top) = stack_bounds(id);
    let inside = contains(base, KERNEL_STACK_SIZE, stack_pointer) && stack_pointer <= top;

    unsafe {
        crate::serial::write_string("[TEST] IST ");
        crate::write_number(index);
        crate::serial::write_string(" (");
        crate::serial::write_string(id.name());
        crate::serial::write_string(") stack pointer: ");
        crate::write_hex_u64(stack_pointer);
        crate::serial::write_line("");

        crate::serial::write_string("[TEST] IST ");
        crate::write_number(index);
        crate::serial::write_string(" stack range: ");
        crate::write_hex_u64(base);
        crate::serial::write_string(" - ");
        crate::write_hex_u64(top);
        crate::serial::write_line("");

        crate::serial::write_string("[TEST] IST ");
        crate::write_number(index);

        if inside && is_aligned(top, 16) {
            crate::serial::write_line(" stack check: PASS");
        } else {
            crate::serial::write_line(" stack check: FAIL");
        }
    }

    if !inside {
        crate::halt();
    }
}

// ============================================================
// RUST EXCEPTION HANDLER
// ============================================================

/// One canonical address that the NOVA page tables do not map.
///
/// PML4 entry 400 is unused: Limine maps the kernel at entry 511 and the
/// HHDM at entry 256. A read of this address must raise a not-present page
/// fault. The controlled fault test uses it.
#[cfg(feature = "page-fault-test")]
pub const CONTROLLED_FAULT_ADDRESS: u64 = 0xffff_c800_0000_0000;

/// Writes one named page-fault error-code flag to the serial port.
fn write_exception_flag(label: &str, set: bool) {
    unsafe {
        crate::serial::write_line("");
        crate::serial::write_string("[EXCEPTION] ");
        crate::serial::write_string(label);
        crate::serial::write_string(if set { ": yes" } else { ": no" });
    }
}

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

/// Reads the current stack pointer.
fn current_stack_pointer() -> u64 {
    let value: u64;

    // Safety: reading RSP has no side effect and does not touch memory.
    unsafe {
        asm!("mov {}, rsp", out(reg) value, options(nomem, nostack, preserves_flags));
    }

    value
}

/// Returns true when an exception vector can be caused by ordinary user code.
///
/// NMI (2), double fault (8), machine check (18) and reserved or system
/// vectors stay fatal even when the frame reports ring 3. They indicate
/// hardware or kernel state corruption and must never be contained as an
/// ordinary user-program fault.
fn is_user_fault_vector(vector: u64) -> bool {
    matches!(
        vector,
        0 | 1 | 3 | 4 | 5 | 6 | 7 | 11 | 12 | 13 | 14 | 16 | 17 | 19 | 20 | 21 | 28 | 29 | 30
    )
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
    // A genuine user-program fault raised by a loaded ring-3 process is
    // contained. It is recorded against that process and control returns to
    // the scheduler. NMI, double fault, machine check and system vectors keep
    // the fatal path below, as does every ring-0 fault, so kernel or hardware
    // corruption is never mistaken for an ordinary user error.
    if code_segment & 3 == 3 && is_user_fault_vector(vector) && crate::process::is_active() {
        crate::sched::user_fault(vector, error_code, instruction_pointer, fault_address);
    }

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

        let error = nova_cpu::page_fault::PageFaultError::decode(error_code);

        unsafe {
            crate::serial::write_line("");
            crate::serial::write_string("[EXCEPTION] Page-fault error: ");
        }

        crate::write_hex_u64(error.raw);

        write_exception_flag("Not present", error.not_present());
        write_exception_flag("Write access", error.write);
        write_exception_flag("User access", error.user);
        write_exception_flag("Reserved bit violation", error.reserved_bit);
        write_exception_flag("Instruction fetch", error.instruction_fetch);
        write_exception_flag("Protection violation", error.protection_violation);
    }

    let ist_index = exception_ist_index(vector);

    if ist_index != 0 {
        let id = match ist_index {
            NMI_IST_INDEX => tss::StackId::Nmi,
            DOUBLE_FAULT_IST_INDEX => tss::StackId::DoubleFault,
            _ => tss::StackId::MachineCheck,
        };

        let (base, top) = tss::stack_bounds(id);
        let stack_pointer = current_stack_pointer();
        let inside = nova_cpu::stack::contains(base, tss::KERNEL_STACK_SIZE, stack_pointer)
            && stack_pointer <= top;

        unsafe {
            crate::serial::write_line("");
            crate::serial::write_string("[EXCEPTION] Stack pointer: ");
        }

        crate::write_hex_u64(stack_pointer);

        unsafe {
            crate::serial::write_line("");
            crate::serial::write_string("[EXCEPTION] IST ");
            crate::write_number(ist_index as u64);
            crate::serial::write_string(" (");
            crate::serial::write_string(id.name());
            crate::serial::write_string(") stack check: ");

            if inside {
                crate::serial::write_line("PASS");
            } else {
                crate::serial::write_line("FAIL");
            }
        }
    } else {
        unsafe {
            crate::serial::write_line("");
            crate::serial::write_line("[EXCEPTION] IST: none (kernel stack)");
        }
    }

    unsafe {
        crate::serial::write_line("");
        crate::serial::write_line("[EXCEPTION] System halted.");
        crate::serial::write_line("========================================");
    }

    crate::halt();
}

use super::tss;
