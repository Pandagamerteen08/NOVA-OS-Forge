# NOVA OS Boot Plan

## 1. Current boot configuration

- CPU architecture: x86-64.
- Firmware: UEFI.
- Bootloader: Limine 12.11.3. The production ISO has one entry named
  `NOVA OS` (`default_entry: 1`, `timeout: 0`) that auto-boots
  `/boot/limine/nova-kernel` without a menu wait; diagnostic tests are not
  packaged in the production ISO. Installed systems get a generated two-entry
  A/B configuration on the ESP (see Section 2.2).
- Virtual machine: QEMU.
- Virtual firmware: OVMF.
- Kernel: Rust `no_std` where appropriate.
- Low-level CPU operations: x86-64 assembly where required.
- Serial diagnostics: COM1.
- Initial display: Limine-provided framebuffer.

![Genuine QEMU/OVMF boot screenshot showing the completed NOVA OS startup overlay with Storage Ready and no storage device detected](../../media/screenshots/boot/boot-normal.png)

*Genuine QEMU/OVMF framebuffer capture from the single `NOVA OS` production entry, showing the completed startup overlay (`Startup complete`, `Mode: Normal`, Storage, Display and Input Ready, Network and Audio Pending, `All required services ready.`). Storage Ready reports the real no-device state. QEMU/OVMF evidence only, not physical-hardware validation; capture provenance is in [EVIDENCE-INDEX](../reports/EVIDENCE-INDEX.md).*

The tracked Limine and OVMF payloads are project inputs. Consult `../../tools/README.md` for versions, inventory and upstream notices. Do not remove, replace or modify protected third-party payloads without approval.

## 2. Current verified boot path

The early repository baseline:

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
normal production entry continues after the boot screen with ACPI/PCI and
ECAM discovery, PAT/APIC and calibrated-timer setup, NOVA-owned page tables,
kernel heap, scheduler/process/security self-tests, PCI resource discovery,
keyboard and mouse service startup and the ring-3 supervisor. The supervisor
starts the native ring-3 startup overlay, starts the trusted storage service,
queries its real volume state over IPC (including no device) without failing
startup, sends progress and READY to the startup overlay, waits for the overlay
to exit cleanly, and then starts the neutral pre-desktop session. Terminal is
**not** launched automatically: Ctrl+Alt+T makes the neutral session exit with
status `42` to request explicit Terminal launch, and Ctrl+Alt+Q closes Terminal
and returns to the neutral session. A normal QEMU boot attaches no disk, so the
storage service reports no device and the startup overlay shows
`No storage device detected`.

The production ISO contains exactly one Limine entry `NOVA OS` and the normal
kernel only; `core/project.py` separates production metadata from diagnostic
metadata. The storage-probe, exception, page-fault and block tests build
isolated temporary single-entry diagnostic images outside the repository; the
driver and DMA tests boot the production ISO with an emulated QEMU `edu`
device. The full suite has eight sequential tests: `normal`, `storage_probe`,
`storage_write`, `exception`, `page_fault`, `block`, `driver` and `dma`. Current ABI `0x0410`
exposes 27 syscalls (0-26), including handles, object rights, IPC, read-only
block access, service start and read-only system/memory/process/uptime
information used by the Terminal; QEMU/OVMF remains the only tested platform.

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
keyboard service, the supervisor, startup overlay, storage service and the
Terminal. It is not the full current boot flow. The paging report described in
that baseline was read-only: it did not change Limine's page tables or any
mapping.

## 2.1 Measured startup timing and optimizations (2026-12-17)

These values were measured on the development host while booting the
production ISO under QEMU/OVMF. They are software-emulation timings (QEMU TCG),
not physical-hardware timings. Single runs can vary by about one second.

| Item | Value |
| --- | --- |
| Host | Windows 11 Home AMD64; AMD Ryzen 7 7435HS, 8 cores / 16 logical processors; 16,849,264,640 bytes RAM (about 15.7 GiB) |
| Emulator and firmware | QEMU 11.1.0 with `-accel tcg,tb-size=128`, q35 machine, 512 MiB RAM, no disk for normal boot; tracked OVMF under `tools/ovmf/x64` |
| Toolchain | Python 3.14.10; Rust/cargo 1.100.1; GNU xorriso 1.5.8.pl02 |
| Method | Host monotonic clock stamps live serial lines; keyboard injections match the harness (`a`, `b`, `shift-x`, then the scheduler key) |
| Markers | OVMF `BdsDxe: starting Boot...` (firmware handoff), `[BOOT] Kernel entry point reached.`, `[STARTUP] Startup overlay ready, PID ...` (first frame presented), `[STARTUP] Startup READY received; completed state displayed.`, `[TERMINAL] Prompt ready.` |

Five measured stages (seconds):

| Stage | Baseline before optimization | Final clean stabilization run |
| --- | ---: | ---: |
| 1. QEMU launch -> firmware handoff (BdsDxe to Limine) | 1.952 | 2.631 |
| 2. Firmware handoff -> kernel entry | 0.782 | 0.744 |
| 3. Kernel entry -> startup first display | 30.277 | 12.797 |
| 4. Startup first display -> completed state | 7.440 | 1.662 |
| 5. Completed state -> Terminal prompt | 2.420 | 1.884 |
| Total QEMU launch -> Terminal prompt | 42.871 | 19.718 |

The baseline used the same single-entry, `timeout: 0` boot configuration before
the kernel and startup optimizations and had a 1.5 s completed-frame hold. The
final clean candidate run used the final hold of 1.0 s and `source_dirty: false`
at commit `606de54701898a11af4f5f0883afc753a04b5429`; its total was 19.718 s,
compared with 20.616 s on an intermediate optimized provisional run. Single runs
vary by about one second: stage 1 was 0.679 s slower than baseline in the final
run, while the total fell by 23.153 s (54.0%). The final clean candidate's serial
log also records the ECAM scan: 256 buses, 8,209 configuration reads, 5 devices
found and the 5-of-5 legacy comparison passed.

Measured bottlenecks and changes:

- **ECAM validation cost (QEMU TCG):** the PCI Express ECAM probe scanned 256
  buses and took about 19.5 s in stage 3. Internal TSC-cycle profiling showed
  that configuration reads took only about 0.02 s; page-table validation,
  remap and verification dominated. `PageTableFrameStore` now caches validated
  table virtual bases (invalidated on release), and
  `validate_reserved_window` checks each 1 MiB bus window against the memory
  map in one pass with the same per-page rules. The profile dropped from about
  17.2 s inside the probe to about 5.0 s; full-boot ECAM markers measured about
  4.85-5.27 s. The probe still checks every reserved page, maps one 1 MiB
  window at a time read-only and uncacheable, scans 256 buses with 8209 reads,
  finds 5 devices and passes the legacy comparison.
- **Startup renderer:** the overlay previously repainted all 1024x768 pixels for
  every progress message. It now renders dirty vertical bands for header, stage
  row and progress-bar updates while keeping full frames for the initial frame,
  errors and the completed READY frame. Stage 4 dropped from 7.440 s to 1.658 s
  in the first dirty-band measurement (1.484 s in the current run); startup
  first display to supervisor READY dropped from about 6.7 s to about 0.9 s.
- **Completed-frame hold:** `READY_HOLD_STEPS` changed from 3 to 2 (50-tick
  steps), so the completed screen is held for about 1.0 s instead of 1.5 s.
  Completed-state to handoff measured 1.515 s -> 0.996 s; stage 5 measured
  2.363 s -> 1.765 s.
- **Limine wait:** the former 15 s development menu wait is gone; `timeout: 0`
  and `default_entry: 1` auto-boot the single production entry without input.

Remaining limits: QEMU TCG is software emulation; kernel boot self-tests and the
full 256-bus ECAM validation still dominate stage 3; physical hardware has not
been tested. The startup overlay uses the same real service states and its
first and completed frames remain full-screen renders.

## 2.2 Installed A/B boot entries and kernel switching (2026-12-20)

The production ISO keeps its single `NOVA OS` entry. The native installer
validates the source Limine configuration and kernel, then writes a generated
two-entry configuration to `/boot/limine/limine.conf` on the target ESP and
copies the source kernel to both `/boot/limine/nova-kernel` (slot A) and
`/boot/limine/nova-kernel-b` (slot B). The generated configuration is:

- `timeout: 0`, `default_entry: 1` (slot A) or `default_entry: 2` (slot B),
  `verbose: yes`, `graphics: yes`, `serial: yes`;
- `/NOVA OS` with `protocol: limine`, `path: boot():/boot/limine/nova-kernel`;
- `/NOVA OS Slot B` with `protocol: limine`,
  `path: boot():/boot/limine/nova-kernel-b`;
- both entries keep `resolution: 1024x768x32`, `paging_mode: 4level`,
  `kaslr: no` and `randomise_hhdm_base: no`.

The shared host-tested module `crates/updates/src/bootentry.rs` renders this
configuration, validates the complete two-entry layout and rewrites only the
`default_entry` digit. The update and recovery services share
`ensure_boot_entry` in `services/update/src/runtime_storage.rs`, which reads
the whole file into a bounded 1024-byte buffer, validates it, rewrites it when
the default differs, flushes and reads it back for verification.

Boot-cycle behaviour:

1. On update staging, the update service verifies the staged files in the
   inactive slot, then switches `default_entry` to the candidate slot. A
   missing, invalid or unwritable boot configuration fails closed: staged
   files are removed and metadata and the active slot are untouched. If
   activation then fails, the service restores the previous entry.
2. Limine loads the kernel file named by the selected entry. The kernel asks
   Limine's executable-file request which file it loaded, logs
   `[BOOT] Kernel image: <path>` and `[BOOT] Boot slot: A|B`, and prefers
   `/slots/a` or `/slots/b` when loading a disk-backed `.nexe` before the base
   path.
3. On the candidate boot, the update service records the boot attempt and, if
   the candidate is healthy, marks it active and keeps the candidate entry. If
   the candidate fails its health check, the next boot rolls back to the
   previous slot and restores the previous `default_entry`. Recovery keeps the
   entry aligned with the repaired or restored slot.

**Limitation:** Limine 12.11.3 has no boot-attempt counter or automatic
fallback entry. A candidate kernel that fails before the update service runs
cannot be switched back automatically; the operator uses the Limine boot menu
or recovery to select the previous entry. Service-level failure detection and
health rollback work automatically.

**Kernel-image limit:** the installer writes the same current kernel bytes to
both `/boot/limine/nova-kernel` and `/boot/limine/nova-kernel-b` because the
ISO produces one kernel image. Limine loads the file named by the selected
entry and the kernel reports the booted slot, but update bundles stage only
files under `/slots/<slot>` (bounded to 8 files and a 16 KiB pool) and never
write either kernel file on the ESP. Staging a different kernel image through
updates is therefore not implemented yet. Slot-preferred `.nexe` lookup under
`/slots/<slot>` is implemented in the kernel, but no runtime scenario has
staged a `.nexe` there yet (the smallest signed application exceeds the
current bundle size limit).

The `boot-switch` runtime acceptance scenario boots a disk-only GPT/EFI-system
FAT32 image under OVMF. It confirms staging switches the entry to slot B, the
next boot loads `/boot/limine/nova-kernel-b` and reports `[BOOT] Boot slot: B`,
a healthy candidate stays on slot B across an idle reboot, and with a failed
candidate the rollback boot restores `default_entry: 1` and the next boot
loads `/boot/limine/nova-kernel` with `[BOOT] Boot slot: A`, with user data
preserved throughout. The `update` scenario also checks that staging with an
invalid `default_entry: 7` configuration fails closed: no activation or
boot-attempt marker appears, the staged file is removed, the boot-slot and
known-good markers stay at slot A, and the configuration bytes are unchanged.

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

Run `python core/cli.py boot-test --exception-test` (or the platform launcher)
on every host. The harness builds an isolated temporary single-entry diagnostic
image outside the repository from the `exception-test` kernel feature, boots
it, and removes the image. The production ISO does not contain the exception
kernel or entry.

These tests prove the IST stack-selection mechanism. They do not prove real
NMI, double-fault or machine-check delivery.

### Controlled page-fault test build

A normal build never touches an unmapped address. The dedicated test build
adds the `page-fault-test` Cargo feature and reads the canonical address
`0xffffc80000000000`, whose PML4 entry 400 no active table uses. The page-fault
handler must report CR2, the raw error code and every decoded bit: not present,
write, user, reserved bit, instruction fetch and protection violation.

Run `python core/cli.py boot-test --page-fault-test` (or the platform launcher)
on every host. The harness builds an isolated temporary single-entry diagnostic
image outside the repository from the `page-fault-test` kernel feature, boots
it, and removes the image. The production ISO does not contain the page-fault
kernel or fault. The harness fails when the fault does not happen or when CR2
and the error code do not match.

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
| B12 | Single production entry, automatic boot, startup overlay and neutral session | Implemented and QEMU-verified: one `NOVA OS` entry, Limine `timeout: 0`, one normal kernel, allowlisted audio/font runtime assets, native startup overlay, no-device storage reporting, neutral session, PS/2 mouse cursor and explicit Terminal launch via Ctrl+Alt+T (no automatic Terminal) |
| B13 | Isolated storage-probe and diagnostic tests | Implemented and QEMU-tested in the eight-test suite: production normal/driver/DMA boots; temporary `storage_probe`, `storage_write`, `exception`, `page_fault` and `block` images outside the repository with disposable disks for storage probe, storage write and block tests |
| B14 | Installed A/B Limine entries and kernel switching | Implemented and QEMU-verified: generated two-entry ESP configuration, slot A/slot B kernel files, update-service entry switch and rollback, recovery entry sync, kernel slot detection from the Limine executable-file request, and the disk-only `boot-switch` runtime scenario (service-level rollback only; Limine has no boot counter or fallback entry) |

## 5. Display handoff

The kernel requests the Limine framebuffer and draws through `nova-graphics`. This remains the initial display path and fallback even after native GPU work begins. A failed GPU initialization must not remove the fallback display path.

The normal boot launches the native ring-3 startup overlay through the
supervisor. The overlay owns the display surface, presents real startup stages,
shows the completed state for about 1.0 s and exits cleanly; the supervisor
waits for that exit and then starts the neutral session with the display
ownership released. Ctrl+Alt+T requests Terminal; Terminal closes on
Ctrl+Alt+Q and returns to the neutral session. The original NOVA startup WAV is packaged at
`/assets/audio/startup/startup-chime.wav` and the Spleen BDF with licence and
attribution files is packaged under `/assets/fonts/spleen/`. Startup sound is
disabled by default and settings policy is preserved. There is no production
HDA playback service yet; the audio asset is validated by the host-tested
audio core, not by audible playback in QEMU.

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

The shared equivalent of the QEMU suite is `python core/cli.py boot-test --all`
(eight sequential tests). Diagnostic modes build temporary images outside the
repository; the production ISO is checked to remain unchanged. `python
core/cli.py clean` removes disposable staging and Python bytecode caches, and
`python core/cli.py clean --include-target` also removes `target/` and
`devtools/target/` while preserving candidate and known-good artifacts.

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
