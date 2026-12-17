# NOVA OS Boot Plan

## 1. Current boot configuration

- CPU architecture: x86-64.
- Firmware: UEFI.
- Bootloader: Limine.
- Virtual machine: QEMU.
- Virtual firmware: OVMF.
- Kernel: Rust `no_std` where appropriate.
- Low-level CPU operations: x86-64 assembly where required.
- Serial diagnostics: COM1.
- Initial display: Limine-provided framebuffer.

![Genuine QEMU/OVMF boot screenshot showing the NOVA OS early boot screen with Limine, UEFI, x86-64, version 0.0.1 and NOVA KERNEL IS ALIVE](../../media/screenshots/boot/boot-normal.png)

*Genuine QEMU/OVMF framebuffer capture from the normal Limine entry, showing firmware/bootloader identity and the boot-screen liveness line. QEMU/OVMF evidence only, not physical-hardware validation; capture provenance is in [EVIDENCE-INDEX](../reports/EVIDENCE-INDEX.md).*

The tracked Limine and OVMF payloads are project inputs. Consult `../../tools/README.md` for versions, inventory and upstream notices. Do not remove, replace or modify protected third-party payloads without approval.

## 2. Current verified boot path

The repository baseline:

1. Boots through UEFI and Limine.
2. Enters the kernel at `_start`.
3. Initializes COM1 serial output and prints boot diagnostics.
4. Requests and validates Limine boot information, framebuffer, memory map and HHDM information.
5. Reports memory discovery results.
6. Builds and activates NOVA's GDT, TSS and IDT.
7. Reports paging capabilities and reads the active paging state without changing it (K3.1).
8. Initializes the physical frame allocator, allocates and releases a frame.
9. Enumerates PCI devices through the legacy configuration mechanism.
10. Initializes the framebuffer display through `nova-graphics`.
11. Renders the NOVA boot screen and halts.

The numbered list above describes the early K4 baseline boot path. The current
normal entry continues after the boot screen with ACPI/PCI discovery,
interrupt-controller and calibrated-timer setup, paging and locked-heap
initialization, scheduler and concurrent ring-3 self-tests, keyboard service
startup and the native ring-3 Terminal. The exception, page-fault, block,
driver and DMA entries isolate their specific tests. Current ABI `0x0410`
exposes 17 syscalls (0-16), including read-only system, memory, process and
uptime information used by the Terminal; QEMU/OVMF remains the only tested
platform.

The baseline QEMU/OVMF workflow has been recorded as passing. Re-run the current scripts when validating later local changes.

```mermaid
flowchart TD
    A[UEFI firmware] --> B[Limine bootloader]
    B --> C["Kernel entry: _start"]
    C --> D[COM1 serial diagnostics]
    D --> E[Validate Limine boot information, framebuffer, memory map and HHDM]
    E --> F[Load NOVA GDT, TSS and IDT]
    F --> G[Report paging capabilities and active state, read-only]
    G --> H[Physical frame allocator: allocate and release a frame]
    H --> I[PCI enumeration: legacy configuration mechanism]
    I --> J["nova-graphics: framebuffer display"]
    J --> K[Boot screen and halt]
```

This diagram records the early verified baseline only. Later work added ACPI
and PCI discovery, interrupt controllers, the calibrated timer, page-table
translation and mapping, the kernel heap, scheduler and ring-3 processes, the
keyboard service and the Terminal. It is not the full current boot flow. The
paging report described in that baseline was read-only: it did not change
Limine's page tables or any mapping.

## 3. CPU-state ownership work

K2 is the CPU foundation milestone. GDT, TSS and IDT are implemented, and QEMU shows their activation in the serial log. The milestone is complete: a controlled exception test verifies delivery, handler output and IST selection, and the kernel reads the live descriptor state back before boot continues.

### Controlled exception test build

A normal build never raises an exception. The dedicated test build adds the
`exception-test` Cargo feature and runs three steps after the liveness marker:

1. Three software interrupts use test gates at vectors `0x40`, `0x41` and
   `0x42`, each wired to IST 1, IST 2 and IST 3. The handler records the stack
   pointer and checks that it lies inside the expected stack.
2. The kernel executes `UD2`. The processor raises a real invalid-opcode
   exception, and the handler reports vector 6, error code 0, the code segment,
   the instruction pointer and the flags, then halts.
3. The build harness requires every one of those markers and fails when any is
   missing. The list is `core/boot_markers.json`; both the PowerShell
   and the Python harness read that one file.

Build the consolidated ISO with `nova build`, then run
`nova boot-test --exception-test` on every host. The exception kernel is a
separate Limine menu entry in the same ISO; the normal entry does not contain
the exception test.

These tests prove the IST stack-selection mechanism. They do not prove real
NMI, double-fault or machine-check delivery.

### Controlled page-fault test build

A normal build never touches an unmapped address. The dedicated test build
adds the `page-fault-test` Cargo feature and reads the canonical address
`0xffffc80000000000`, whose PML4 entry 400 no active table uses. The page-fault
handler must report CR2, the raw error code and every decoded bit: not present,
write, user, reserved bit, instruction fetch and protection violation.

Build the consolidated ISO with `nova build`, then run
`nova boot-test --page-fault-test` on every host. The page-fault kernel is a
separate Limine menu entry in the same ISO; the normal entry does not contain
the fault. The harness fails when the fault does not happen or when CR2 and
the error code do not match.

Required sequence:

1. Disable maskable interrupts before descriptor-table changes.
2. Initialize and validate the TSS and dedicated exception stacks.
3. Build and validate the GDT, including the 64-bit TSS descriptor.
4. Build the IDT and exception stubs.
5. Review the transition from the bootloader's active descriptor state to NOVA's GDT. Do not assume the bootloader's active CS selector without checking the boot contract and current state.
6. Load the GDT and reload code/data segment state safely.
7. Load the TSS with `LTR`.
8. Load the IDT after its selectors and handlers are valid.
9. Keep maskable interrupts disabled until interrupt controllers and IRQ handlers are ready.
10. Run controlled exception tests in QEMU and verify serial diagnostics.

NMI is not blocked by `CLI`. The GDT transition and NMI path must be considered explicitly. Do not activate a partially prepared IDT or enable interrupts merely because the structures compile.

## 4. Boot milestones

| Milestone | Scope | Status |
| --- | --- | --- |
| B0 | Build a minimal kernel artifact | Verified baseline |
| B1 | Produce a UEFI ISO candidate | Verified baseline |
| B2 | Boot in QEMU with OVMF | Verified baseline |
| B3 | Confirm kernel entry and serial output | Verified baseline |
| B4 | Request and validate firmware/bootloader state | Verified baseline |
| B5 | Validate memory map and HHDM (K1) | Verified baseline |
| B6 | Prepare NOVA GDT, TSS, IDT and exception entry (K2) | Implemented; activation and read-back validation QEMU-verified |
| B7 | Validate controlled exceptions | Verified in QEMU: real #UD (vector 6) and IST stack probes |
| B8 | Add CPU feature detection | Implemented and QEMU-verified: basic CPUID report, plus K3.1 paging capabilities |
| B9 | Add ACPI, interrupt-controller and timer foundations | Implemented and QEMU-verified: ACPI tables, local/IO APIC routing, calibrated 100 Hz timer, scheduler and interrupt tests |
| B10 | Add paging foundations (K3.1) | Complete; read-only capability and active-state report verified in QEMU |
| B11 | Add read-only page-table walking and translation (K3.2) | Complete; live walk QEMU-verified for the kernel, HHDM root and framebuffer |

## 5. Display handoff

The kernel requests the Limine framebuffer and draws through `nova-graphics`. This remains the initial display path and fallback even after native GPU work begins. A failed GPU initialization must not remove the fallback display path.

## 6. Validation workflow

Use the repository scripts from the project root:

```powershell
.\scripts\windows\Check-Environment.ps1
.\scripts\windows\Check-Workspace.ps1
cargo fmt --all -- --check
cargo check -p nova-kernel --target x86_64-unknown-none
.\scripts\windows\Build-NOVA.ps1
.\scripts\windows\Test-NOVA.ps1 -All
```

Run the exact checks required by the current milestone. Do not infer that a successful `cargo check` proves runtime exception handling or safe descriptor-table activation.

## 7. Safety

- Use QEMU before physical hardware.
- Do not write experimental boot sectors, partition tables or disk images to the host's primary Windows disk.
- Preserve the known-good ISO. Routine builds and boots do not leave persistent
  build reports or logs in the repository; use explicit report/log paths only
  for deliberate evidence capture.
- Physical tests require a dedicated test device and a verified recovery method.
- Do not change the host Windows boot configuration as part of kernel experimentation.

## 8. Future architecture ports

The x86-64 Limine workflow is not assumed to work unchanged on other architectures. Each future port needs its own boot and firmware plan, CPU initialization, memory management, exception and timer handling, device discovery, tests and recovery procedure.

[Back to top](#nova-os-boot-plan)
