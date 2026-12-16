//! Runtime validation of the active processor descriptor state.
//!
//! The kernel builds a GDT, a TSS and an IDT, loads them, and then reads the
//! state back from the processor. These checks do not trust the in-memory
//! structures alone: `SGDT`, `SIDT`, the segment registers and `STR` report
//! what the processor actually holds.

use core::arch::asm;
use core::mem::MaybeUninit;
use core::ptr::addr_of;

use nova_cpu::descriptor::{IdtGate, decode_tss_descriptor};
use nova_cpu::stack::{contains, is_aligned};

use super::gdt::{self, GDT_ENTRY_COUNT, KERNEL_CODE_SELECTOR, KERNEL_DATA_SELECTOR, TSS_SELECTOR};
use super::idt::{self, EXCEPTION_COUNT, IDT_ENTRY_COUNT};
use super::tss::{self, IST_ENTRY_COUNT, StackId, TaskStateSegment};

/// The pseudo-descriptor that `SGDT` and `SIDT` store.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct DescriptorTablePointer {
    /// Table limit in bytes.
    pub limit: u16,
    /// Linear base address.
    pub base: u64,
}

/// Reads the active GDTR with `SGDT`.
fn read_gdtr() -> DescriptorTablePointer {
    let mut pointer = MaybeUninit::<DescriptorTablePointer>::uninit();

    // Safety: SGDT writes exactly ten bytes to the supplied buffer.
    unsafe {
        asm!(
            "sgdt [{}]",
            in(reg) pointer.as_mut_ptr(),
            options(nostack, preserves_flags)
        );

        pointer.assume_init()
    }
}

/// Reads the active IDTR with `SIDT`.
fn read_idtr() -> DescriptorTablePointer {
    let mut pointer = MaybeUninit::<DescriptorTablePointer>::uninit();

    // Safety: SIDT writes exactly ten bytes to the supplied buffer.
    unsafe {
        asm!(
            "sidt [{}]",
            in(reg) pointer.as_mut_ptr(),
            options(nostack, preserves_flags)
        );

        pointer.assume_init()
    }
}

/// Reads a segment selector register.
macro_rules! read_segment {
    ($segment:literal) => {{
        let value: u16;

        // Safety: reading a segment register has no side effect.
        unsafe {
            asm!(
                concat!("mov {0:x}, ", $segment),
                out(reg) value,
                options(nomem, nostack, preserves_flags)
            );
        }

        value
    }};
}

/// Reads the active task register with `STR`.
fn read_task_register() -> u16 {
    let value: u16;

    // Safety: STR reads the task register without changing state.
    unsafe {
        asm!("str {0:x}", out(reg) value, options(nomem, nostack, preserves_flags));
    }

    value
}

/// Reports a validation failure over COM1.
fn fail(reason: &str) {
    unsafe {
        crate::serial::write_string("[CPU] Descriptor validation FAILED: ");
        crate::serial::write_line(reason);
    }
}

/// Returns the base address of the permanent GDT.
fn gdt_base() -> u64 {
    addr_of!(gdt::KERNEL_GDT) as u64
}

/// Returns the base address of the permanent IDT.
fn idt_base() -> u64 {
    addr_of!(idt::IDT) as u64
}

/// Validates the active GDTR, segment selectors and task register.
fn validate_segment_state(gdtr: &DescriptorTablePointer) -> bool {
    let expected_limit = (GDT_ENTRY_COUNT * core::mem::size_of::<u64>() - 1) as u16;

    unsafe {
        crate::serial::write_string("[CPU] GDTR base: ");
    }
    crate::write_hex_u64(gdtr.base);

    unsafe {
        crate::serial::write_string(" limit: ");
    }
    crate::write_hex_u64(gdtr.limit as u64);

    unsafe {
        crate::serial::write_line("");
    }

    if gdtr.base != gdt_base() {
        fail("GDTR base does not match the NOVA GDT.");
        return false;
    }

    if gdtr.limit != expected_limit {
        fail("GDTR limit does not match the NOVA GDT size.");
        return false;
    }

    if !gdt::static_entries_valid() {
        fail("A static GDT descriptor does not match the NOVA configuration.");
        return false;
    }

    let cs = read_segment!("cs");
    let ds = read_segment!("ds");
    let es = read_segment!("es");
    let ss = read_segment!("ss");
    let fs = read_segment!("fs");
    let gs = read_segment!("gs");

    unsafe {
        crate::serial::write_string("[CPU] CS: ");
    }
    crate::write_hex_u64(cs as u64);

    unsafe {
        crate::serial::write_string(" DS: ");
    }
    crate::write_hex_u64(ds as u64);

    unsafe {
        crate::serial::write_string(" ES: ");
    }
    crate::write_hex_u64(es as u64);

    unsafe {
        crate::serial::write_string(" SS: ");
    }
    crate::write_hex_u64(ss as u64);

    unsafe {
        crate::serial::write_line("");
    }

    if cs != KERNEL_CODE_SELECTOR {
        fail("CS is not the NOVA kernel code selector.");
        return false;
    }

    if ds != KERNEL_DATA_SELECTOR || es != KERNEL_DATA_SELECTOR || ss != KERNEL_DATA_SELECTOR {
        fail("DS, ES or SS is not the NOVA kernel data selector.");
        return false;
    }

    if fs != 0 || gs != 0 {
        fail("FS or GS does not hold the cleared zero selector.");
        return false;
    }

    let task_register = read_task_register();

    unsafe {
        crate::serial::write_string("[CPU] Task register: ");
    }
    crate::write_hex_u64(task_register as u64);

    unsafe {
        crate::serial::write_line("");
    }

    if task_register & !0x7 != TSS_SELECTOR {
        fail("Task register does not select the NOVA TSS.");
        return false;
    }

    true
}

/// Validates the live TSS descriptor in the GDT and the TSS contents.
fn validate_tss() -> bool {
    let [low, high] = gdt::tss_descriptor();
    let descriptor = decode_tss_descriptor(low, high);
    let expected_base = addr_of!(tss::KERNEL_TSS) as u64;
    let expected_limit = (TaskStateSegment::size() - 1) as u32;

    unsafe {
        crate::serial::write_string("[CPU] TSS descriptor base: ");
    }
    crate::write_hex_u64(descriptor.base);

    unsafe {
        crate::serial::write_string(" limit: ");
    }
    crate::write_hex_u64(descriptor.limit as u64);

    unsafe {
        crate::serial::write_string(" type: ");
    }
    crate::write_hex_u64(descriptor.descriptor_type() as u64);

    unsafe {
        crate::serial::write_line("");
    }

    if descriptor.base != expected_base {
        fail("TSS descriptor base does not match the live TSS.");
        return false;
    }

    if descriptor.limit != expected_limit {
        fail("TSS descriptor limit does not match the TSS size.");
        return false;
    }

    if !descriptor.is_present() {
        fail("TSS descriptor is not present.");
        return false;
    }

    if descriptor.descriptor_type() != 0x0b {
        fail("TSS descriptor is not busy after LTR.");
        return false;
    }

    if descriptor.flags != 0 {
        fail("TSS descriptor flags are unexpected.");
        return false;
    }

    if descriptor.access != 0x8b {
        fail("TSS descriptor access byte is not a busy ring-0 TSS.");
        return false;
    }

    // The TSS contents must match the configured stacks.
    let rsp0 = unsafe { tss::read_rsp0() };
    let (kernel_base, _kernel_top) = tss::stack_bounds(StackId::Kernel);

    unsafe {
        crate::serial::write_string("[CPU] RSP0: ");
    }
    crate::write_hex_u64(rsp0);

    unsafe {
        crate::serial::write_line("");
    }

    if rsp0 != tss::expected_rsp0() {
        fail("RSP0 does not point at the top of the kernel stack.");
        return false;
    }

    if !is_aligned(rsp0, 16) || !contains(kernel_base, tss::KERNEL_STACK_SIZE, rsp0) {
        fail("RSP0 alignment or stack range is invalid.");
        return false;
    }

    for (index, stack) in [
        (tss::NMI_IST_INDEX, StackId::Nmi),
        (tss::DOUBLE_FAULT_IST_INDEX, StackId::DoubleFault),
        (tss::MACHINE_CHECK_IST_INDEX, StackId::MachineCheck),
    ] {
        let value = unsafe { tss::read_ist(index) };
        let (base, _top) = tss::stack_bounds(stack);

        unsafe {
            crate::serial::write_string("[CPU] IST ");
            crate::write_number(index as u64);
            crate::serial::write_string(" (");
            crate::serial::write_string(stack.name());
            crate::serial::write_string("): ");
            crate::write_hex_u64(value);
            crate::serial::write_line("");
        }

        if Some(value) != tss::expected_ist(index) {
            fail("An IST entry does not point at the top of its stack.");
            return false;
        }

        if !is_aligned(value, 16) || !contains(base, tss::KERNEL_STACK_SIZE, value) {
            fail("An IST entry has invalid alignment or is outside its stack.");
            return false;
        }
    }

    for index in 4..=IST_ENTRY_COUNT {
        if unsafe { tss::read_ist(index as u8) } != 0 {
            fail("An unused IST entry is not zero.");
            return false;
        }
    }

    for index in 1..=2 {
        if unsafe { tss::read_rsp(index) } != 0 {
            fail("An unused TSS RSP slot is not zero.");
            return false;
        }
    }

    let iomap_base = unsafe { tss::read_iomap_base() };

    if usize::from(iomap_base) != TaskStateSegment::size() {
        fail("The TSS I/O map base does not disable the I/O permission bitmap.");
        return false;
    }

    true
}

/// Validates the live IDTR and every gate it points at.
fn validate_idt() -> bool {
    let idtr = read_idtr();
    let expected_limit = (IDT_ENTRY_COUNT * core::mem::size_of::<IdtGate>() - 1) as u16;

    unsafe {
        crate::serial::write_string("[CPU] IDTR base: ");
    }
    crate::write_hex_u64(idtr.base);

    unsafe {
        crate::serial::write_string(" limit: ");
    }
    crate::write_hex_u64(idtr.limit as u64);

    unsafe {
        crate::serial::write_line("");
    }

    if idtr.base != idt_base() {
        fail("IDTR base does not match the NOVA IDT.");
        return false;
    }

    if idtr.limit != expected_limit {
        fail("IDTR limit does not match the NOVA IDT size.");
        return false;
    }

    for vector in 0..EXCEPTION_COUNT {
        let gate = idt::gate(vector);

        if !gate.is_present() || !gate.is_interrupt_gate() {
            fail("An exception gate is not a present interrupt gate.");
            return false;
        }

        if gate.selector() != KERNEL_CODE_SELECTOR {
            fail("An exception gate does not use the kernel code selector.");
            return false;
        }

        if gate.attributes() != 0x8e {
            fail("An exception gate has unexpected attributes.");
            return false;
        }

        if gate.reserved() != 0 {
            fail("An exception gate has a non-zero reserved field.");
            return false;
        }

        if gate.handler() == 0 {
            fail("An exception gate has no handler address.");
            return false;
        }

        if Some(gate.handler()) != idt::exception_stub_address(vector) {
            fail("An exception gate points at the wrong handler stub.");
            return false;
        }

        if gate.ist_index() != idt::exception_ist_index(vector as u64) {
            fail("An exception gate has the wrong IST index.");
            return false;
        }
    }

    unsafe {
        crate::serial::write_string("[CPU] Exception gates: ");
        crate::write_number(EXCEPTION_COUNT as u64);
        crate::serial::write_line(" present with the kernel code selector.");
    }

    let mut absent = 0;
    for vector in EXCEPTION_COUNT..IDT_ENTRY_COUNT {
        #[cfg(feature = "exception-test")]
        if (idt::IST_PROBE_FIRST_VECTOR..=idt::IST_PROBE_LAST_VECTOR).contains(&(vector as u8)) {
            let gate = idt::gate(vector);
            let index = vector as u8 - idt::IST_PROBE_FIRST_VECTOR + 1;

            if !gate.is_present()
                || !gate.is_interrupt_gate()
                || gate.selector() != KERNEL_CODE_SELECTOR
                || gate.attributes() != 0x8e
                || gate.reserved() != 0
                || gate.ist_index() != index
                || Some(gate.handler()) != idt::ist_probe_stub_address(index)
            {
                fail("An IST probe gate is missing or does not match its configured stub.");
                return false;
            }

            continue;
        }

        let gate = idt::gate(vector);

        if gate.is_present() || gate.handler() != 0 {
            fail("An unused IDT entry is not absent.");
            return false;
        }

        absent += 1;
    }

    unsafe {
        crate::serial::write_string("[CPU] Unused IDT entries: ");
        crate::write_number(absent);
        crate::serial::write_line(" absent.");
    }

    true
}

/// CR4 bit 6 enables machine-check exception delivery.
const CR4_MCE: u64 = 1 << 6;

/// CPUID leaf 1 EDX bit 7 reports machine-check exception support.
const CPUID_EDX_MCE: u32 = 1 << 7;

/// Reads CR4 at CPL0.
fn read_cr4() -> u64 {
    let value: u64;

    // Safety: reading CR4 at CPL0 has no side effects.
    unsafe {
        asm!("mov {}, cr4", out(reg) value, options(nomem, nostack, preserves_flags));
    }

    value
}

/// Validates the machine-check control bit against CPUID and reports policy.
///
/// Machine checks are enabled only when CPUID reports support. Delivery of a
/// real NMI, double fault or machine check is not tested by the software IST
/// probes, so this function only verifies the programmed control state.
fn validate_machine_check_delivery() -> bool {
    let supported = core::arch::x86_64::__cpuid(1).edx & CPUID_EDX_MCE != 0;
    let cr4 = read_cr4();

    if supported {
        if cr4 & CR4_MCE == 0 {
            fail("CR4.MCE is clear even though CPUID reports machine-check support.");
            return false;
        }

        unsafe {
            crate::serial::write_line(
                "[CPU] Machine-check delivery: enabled (CR4.MCE=1); delivery is not tested by IST probes.",
            );
        }
    } else {
        if cr4 & CR4_MCE != 0 {
            fail("CR4.MCE is set although CPUID does not report machine-check support.");
            return false;
        }

        unsafe {
            crate::serial::write_line(
                "[CPU] Machine-check delivery: not supported by CPU (CR4.MCE=0); platform policy applies.",
            );
        }
    }

    true
}

/// Validates the descriptor state that the processor reports.
///
/// Returns `true` when every check passes. On failure the reason is printed
/// over COM1 and the caller must stop the boot.
pub fn validate_descriptors() -> bool {
    let gdtr = read_gdtr();

    if !validate_segment_state(&gdtr) {
        return false;
    }

    if !validate_tss() {
        return false;
    }

    if !validate_idt() {
        return false;
    }

    if !validate_machine_check_delivery() {
        return false;
    }

    unsafe {
        crate::serial::write_line("[CPU] Runtime descriptor validation passed.");
        crate::serial::write_line(
            "[CPU] Exception policy: eligible ring-3 faults contained; kernel faults, NMI, double fault, machine check and system vectors are fatal.",
        );
    }

    true
}
