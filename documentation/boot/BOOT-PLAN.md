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

The tracked Limine and OVMF payloads are project inputs. Consult `../../tools/README.md` for versions, inventory and upstream notices. Do not remove, replace or modify protected third-party payloads without approval.

## 2. Current verified boot path

The repository baseline:
1. Boots through UEFI and Limine.
2. Enters the kernel at `_start`.
3. Initializes COM1 serial output and prints boot diagnostics.
4. Requests and validates Limine boot information, framebuffer, memory map and HHDM information.
5. Reports memory discovery results.
6. Builds and activates NOVA's GDT, TSS and IDT.
7. Initializes the physical frame allocator, allocates and releases a frame.
8. Enumerates PCI devices through the legacy configuration mechanism.
9. Initializes the framebuffer display through `nova-graphics`.
10. Renders the NOVA boot screen and halts.

The baseline QEMU/OVMF workflow has been recorded as passing. Re-run the current scripts when validating later local changes.

```mermaid
flowchart TD
    A[UEFI firmware] --> B[Limine bootloader]
    B --> C["Kernel entry: _start"]
    C --> D[COM1 serial diagnostics]
    D --> E[Validate Limine boot information, framebuffer, memory map and HHDM]
    E --> F[Load NOVA GDT, TSS and IDT]
    F --> G[Physical frame allocator: allocate and release a frame]
    G --> H[PCI enumeration: legacy configuration mechanism]
    H --> I["nova-graphics: framebuffer display"]
    I --> J[Boot screen and halt]
```

This diagram shows the verified baseline only. Steps that are planned, such as
ACPI discovery, interrupt controllers, timers, virtual memory and a scheduler,
are not in it.

## 3. CPU-state ownership work

K2 is the CPU foundation milestone. GDT, TSS and IDT are implemented, and QEMU shows their activation in the serial log. The milestone stays open until a controlled exception test verifies delivery, handler output and IST behaviour.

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
|---|---|---|
| B0 | Build a minimal kernel artifact | Verified baseline |
| B1 | Produce a UEFI ISO candidate | Verified baseline |
| B2 | Boot in QEMU with OVMF | Verified baseline |
| B3 | Confirm kernel entry and serial output | Verified baseline |
| B4 | Request and validate firmware/bootloader state | Verified baseline |
| B5 | Validate memory map and HHDM (K1) | Verified baseline |
| B6 | Prepare NOVA GDT, TSS, IDT and exception entry (K2) | Implemented; activation QEMU-verified |
| B7 | Validate controlled exceptions | Not yet verified |
| B8 | Add CPU feature detection | Planned |
| B9 | Add ACPI, interrupt-controller and timer foundations | Planned |
| B10 | Add virtual memory and page tables | Physical frame allocator done; paging planned |

## 5. Display handoff

The kernel requests the Limine framebuffer and draws through `nova-graphics`. This remains the initial display path and fallback even after native GPU work begins. A failed GPU initialization must not remove the fallback display path.

## 6. Validation workflow

Use the repository scripts from the project root:

```powershell
.\scripts\Check-Environment.ps1
.\scripts\Check-Workspace.ps1
cargo fmt --all -- --check
cargo check -p nova-kernel --target x86_64-unknown-none
.\scripts\Build-NOVA.ps1
.\scripts\Test-NOVA.ps1
```

Run the exact checks required by the current milestone. Do not infer that a successful `cargo check` proves runtime exception handling or safe descriptor-table activation.

## 7. Safety

- Use QEMU before physical hardware.
- Do not write experimental boot sectors, partition tables or disk images to the host's primary Windows disk.
- Preserve the known-good ISO and build reports.
- Physical tests require a dedicated test device and a verified recovery method.
- Do not change the host Windows boot configuration as part of kernel experimentation.

## 8. Future architecture ports

The x86-64 Limine workflow is not assumed to work unchanged on other architectures. Each future port needs its own boot and firmware plan, CPU initialization, memory management, exception and timer handling, device discovery, tests and recovery procedure.
